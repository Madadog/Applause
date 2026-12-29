//! **A SoundFont written for a test**: known samples and zones, so that what is
//! read can be held to what was written.

use std::io;
use std::path::Path;

/// A zone of an instrument or of a preset: its settings by their numbers, what
/// moves them (from, to, amount, times), and what it is for.
#[derive(Clone, Debug, Default)]
pub struct Zone {
    pub settings: Vec<(u16, i16)>,
    pub mods: Vec<[u16; 4]>,
    /// The instrument or the sample. Nothing is for the zones after it.
    pub of: Option<u16>,
}

impl Zone {
    pub fn of(n: u16, settings: &[(u16, i16)]) -> Self {
        Self {
            settings: settings.to_vec(),
            mods: Vec::new(),
            of: Some(n),
        }
    }

    pub fn all(settings: &[(u16, i16)]) -> Self {
        Self {
            settings: settings.to_vec(),
            ..Self::default()
        }
    }
}

/// A setting that is two numbers, as the keys and the velocities are.
pub fn two(low: u8, high: u8) -> i16 {
    i16::from_le_bytes([low, high])
}

#[derive(Clone, Debug)]
pub struct Sample {
    pub name: &'static str,
    /// Of 24 bits; the lower eight are only written for a bank that has them.
    pub samples: Vec<i32>,
    pub rate: u32,
    pub root: u8,
    pub cents: i8,
    pub turn: (u32, u32),
    /// 1 for one by itself, 2 for a right side and 4 for a left.
    pub kind: u16,
    pub other: u16,
}

impl Sample {
    /// A sine, `long` samples of it, going round once in every `period`.
    pub fn sine(name: &'static str, long: usize, period: f64) -> Self {
        let at = |n: usize| (n as f64 / period * std::f64::consts::TAU).sin();
        Self {
            name,
            samples: (0..long).map(|n| (at(n) * 5_000_000.0) as i32).collect(),
            rate: 44_100,
            root: 60,
            cents: 0,
            turn: (0, 0),
            kind: 1,
            other: 0,
        }
    }

    /// Its row in the list of them.
    fn row(&self, places: [u32; 4], kind: u16) -> Vec<u8> {
        let mut row = named(self.name, &[]);
        let numbers = places.into_iter().chain([self.rate]);
        row.extend(numbers.flat_map(u32::to_le_bytes));
        row.extend([self.root, self.cents as u8]);
        row.extend(self.other.to_le_bytes());
        row.extend(kind.to_le_bytes());
        row
    }
}

#[derive(Clone, Debug, Default)]
pub struct Bank {
    pub name: &'static str,
    pub samples: Vec<Sample>,
    pub instruments: Vec<(&'static str, Vec<Zone>)>,
    /// Bank, program, name and zones.
    pub presets: Vec<(u16, u16, &'static str, Vec<Zone>)>,
    pub is_24: bool,
    /// An Ogg Vorbis file that is what every sample is, instead of its own.
    pub packed: Option<Vec<u8>>,
}

/// A small bank to try things with: strings of a cello in stereo and a violin
/// above it, both going round, the violin by itself, and two drums.
pub fn small() -> Bank {
    const KEYS: u16 = 43;
    const ROUND: u16 = 54;
    const PAN: u16 = 17;
    // An octave under middle C, and the A over it.
    let string = |name, turns: f64, root| Sample {
        turn: (22_050, 44_100),
        root,
        ..Sample::sine(name, 44_100, 44_100.0 / turns)
    };
    let side = |name, kind, other| Sample {
        kind,
        other,
        ..string(name, 131.0, 48)
    };
    let drum = |name, long, period| Sample::sine(name, long, period);
    Bank {
        name: "A small bank",
        samples: vec![
            side("Cello C3(L)", 4, 1),
            side("Cello C3(R)", 2, 0),
            string("Violin A4", 440.0, 69),
            drum("Kick", 9_000, 800.0),
            drum("Snare", 6_000, 90.0),
        ],
        instruments: vec![
            (
                "Strings",
                vec![
                    Zone::all(&[(ROUND, 1), (34, -4_000), (38, -2_400)]),
                    Zone::of(0, &[(KEYS, two(0, 59)), (PAN, -500)]),
                    Zone::of(1, &[(KEYS, two(0, 59)), (PAN, 500)]),
                    Zone::of(2, &[(KEYS, two(60, 127)), (16, 200)]),
                ],
            ),
            ("Violin", vec![Zone::of(2, &[(ROUND, 1)])]),
            (
                "Drums",
                vec![
                    Zone::of(3, &[(KEYS, two(36, 36)), (58, 36)]),
                    Zone::of(4, &[(KEYS, two(38, 38)), (58, 38)]),
                ],
            ),
        ],
        presets: vec![
            (0, 48, "String Ensemble", vec![Zone::of(0, &[])]),
            (0, 40, "Solo Violin", vec![Zone::of(1, &[])]),
            (128, 0, "Small Kit", vec![Zone::of(2, &[])]),
        ],
        is_24: false,
        packed: None,
    }
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out.resize(out.len() + out.len() % 2, 0);
    out
}

fn list(kind: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut body = kind.to_vec();
    chunks.iter().for_each(|c| body.extend(c));
    chunk(b"LIST", &body)
}

fn named(name: &str, rest: &[u16]) -> Vec<u8> {
    let mut row = name.as_bytes().to_vec();
    row.resize(20, 0);
    row.extend(rest.iter().flat_map(|w| w.to_le_bytes()));
    row
}

/// The three lists zones are kept in.
#[derive(Default)]
struct Lists {
    bags: Vec<u8>,
    settings: Vec<u8>,
    mods: Vec<u8>,
}

impl Lists {
    fn here(&self) -> u16 {
        (self.bags.len() / 4) as u16
    }

    fn begin(&mut self) {
        let at = [self.settings.len() / 4, self.mods.len() / 10];
        self.bags
            .extend(at.iter().flat_map(|n| (*n as u16).to_le_bytes()));
    }

    fn put(&mut self, zone: &Zone, what: u16) {
        self.begin();
        let of = zone.of.map(|n| (what, n as i16));
        for (number, value) in zone.settings.iter().copied().chain(of) {
            self.settings.extend(number.to_le_bytes());
            self.settings.extend(value.to_le_bytes());
        }
        for [from, to, amount, times] in &zone.mods {
            let words = [*from, *to, *amount, *times, 0];
            self.mods.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        }
    }

    fn end(&mut self) {
        self.begin();
        self.settings.extend([0; 4]);
        self.mods.extend([0; 10]);
    }
}

impl Bank {
    pub fn write(&self, path: &Path) -> io::Result<()> {
        std::fs::write(path, self.bytes())
    }

    pub fn bytes(&self) -> Vec<u8> {
        let (mut high, mut low, mut shdr) = (Vec::new(), Vec::new(), Vec::new());
        if let Some(ogg) = &self.packed {
            for s in &self.samples {
                let (at, to) = (high.len() as u32, (high.len() + ogg.len()) as u32);
                high.extend(ogg);
                shdr.extend(s.row([at, to, s.turn.0, s.turn.1], s.kind | 0x10));
            }
            return self.whole(&high, &low, shdr);
        }
        for s in &self.samples {
            let at = low.len() as u32;
            // The nothing that is to be after each.
            for x in s.samples.iter().copied().chain([0; 46]) {
                let [bottom, middle, top, _] = x.to_le_bytes();
                high.extend([middle, top]);
                low.push(bottom);
            }
            let to = at + s.samples.len() as u32;
            shdr.extend(s.row([at, to, at + s.turn.0, at + s.turn.1], s.kind));
        }
        self.whole(&high, &low, shdr)
    }

    /// The file, of its audio and the list of where each sample is in that.
    fn whole(&self, high: &[u8], low: &[u8], mut shdr: Vec<u8>) -> Vec<u8> {
        shdr.extend([0; 46]);
        let (mut inner, mut inst) = (Lists::default(), Vec::new());
        for (name, zones) in &self.instruments {
            inst.extend(named(name, &[inner.here()]));
            zones.iter().for_each(|z| inner.put(z, 53));
        }
        inst.extend(named("EOI", &[inner.here()]));
        inner.end();
        let (mut outer, mut phdr) = (Lists::default(), Vec::new());
        for (bank, program, name, zones) in &self.presets {
            let row = [*program, *bank, outer.here(), 0, 0, 0, 0, 0, 0];
            phdr.extend(named(name, &row));
            zones.iter().for_each(|z| outer.put(z, 41));
        }
        phdr.extend(named("EOP", &[0, 0, outer.here(), 0, 0, 0, 0, 0, 0]));
        outer.end();
        let mut audio = vec![chunk(b"smpl", high)];
        if self.is_24 {
            audio.push(chunk(b"sm24", low));
        }
        // A text is made even by a nought that counts.
        let mut called = self.name.as_bytes().to_vec();
        called.resize(called.len() + called.len() % 2, 0);
        let info = [chunk(b"ifil", &[2, 0, 4, 0]), chunk(b"INAM", &called)];
        let lists = [
            chunk(b"phdr", &phdr),
            chunk(b"pbag", &outer.bags),
            chunk(b"pmod", &outer.mods),
            chunk(b"pgen", &outer.settings),
            chunk(b"inst", &inst),
            chunk(b"ibag", &inner.bags),
            chunk(b"imod", &inner.mods),
            chunk(b"igen", &inner.settings),
            chunk(b"shdr", &shdr),
        ];
        let mut body = b"sfbk".to_vec();
        body.extend(list(b"INFO", &info));
        body.extend(list(b"sdta", &audio));
        body.extend(list(b"pdta", &lists));
        chunk(b"RIFF", &body)
    }
}
