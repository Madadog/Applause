//! Playing it: a few notes written down, and what comes out.

use applause_plugin::{mark_events, NoteEvent, Plugin};

use crate::strings::instruments::Instrument;
use crate::strings::params::{param as p, Hands, Values};
use crate::strings::StringPlayer;

pub const RATE: f64 = 48_000.0;

/// As `i` sets them.
pub fn values(i: &Instrument) -> Values {
    let mut v = Values::default();
    for (id, x) in i.params() {
        v.set(id, x);
    }
    v
}

pub fn named(name: &str) -> &'static Instrument {
    Instrument::named(name).unwrap_or_else(|| panic!("no {name}"))
}

/// The lowest and highest notes it is for.
pub fn range(v: &Values) -> (u8, u8) {
    match v.hands() {
        Hands::Neck => {
            let top = v.strings().played().iter().fold(0.0f32, |a, b| a.max(*b));
            (v.lowest(), top as u8 + 12)
        }
        _ => (v.get(p::LOWEST) as u8, v.get(p::HIGHEST) as u8),
    }
}

/// Everything that makes an instrument's string no more than itself: nobody
/// uneven, no vibrato, no body, nothing ringing along, no amplifier, one of it.
pub const PLAIN: &[(u32, f32)] = &[
    (p::HUMAN, 0.0),
    (p::VIBRATO, 0.0),
    (p::STRETCH, 0.0),
    (p::GIVE, 0.0),
    (p::BODY, 0.0),
    (p::TILT, 0.0),
    (p::SYMPATHY, 0.0),
    (p::EXTRA, 0.0),
    (p::SPLIT, 0.0),
    (p::SWING, 0.0),
    (p::PLAYERS, 1.0),
    (p::KIND, 0.0),
    (p::EACH, 1.0),
    (p::DRONES, 0.0),
    (p::DRIVE, 0.0),
    (p::AMP, 0.0),
    (p::DIRT, 0.0),
    (p::BOOST, 0.0),
    (p::GATE, 0.0),
    (p::CLEAN, 0.0),
    (p::CHUG, 0.0),
    (p::ONE_KEY, 0.0),
    (p::OTHERS, 0.0),
    (p::FEEDBACK, 0.0),
    (p::SCRAPE, 0.0),
    (p::CLATTER, 0.0),
];

/// An instrument and what it is to play.
pub struct Song {
    pub s: StringPlayer,
    pub rate: f64,
    events: Vec<(f64, u8, NoteEvent)>,
}

impl Song {
    pub fn of(i: &Instrument, sets: &[(u32, f32)]) -> Self {
        let mut all = i.params();
        all.extend(sets);
        let mut s = StringPlayer::new();
        s.load(&all);
        Song {
            s,
            rate: RATE,
            events: Vec::new(),
        }
    }

    pub fn plain(name: &str, sets: &[(u32, f32)]) -> Self {
        Self::of(named(name), &[PLAIN, sets].concat())
    }

    pub fn at_rate(mut self, rate: f64) -> Self {
        self.rate = rate;
        self
    }

    pub fn event(&mut self, at: f64, e: NoteEvent) -> &mut Self {
        self.events.push((at, 1, e));
        self
    }

    pub fn note(&mut self, at: f64, pitch: u8, velocity: f32, seconds: f64) -> &mut Self {
        self.marked(at, pitch, velocity, seconds, "")
    }

    pub fn chord(&mut self, at: f64, keys: &[u8], velocity: f32, seconds: f64) -> &mut Self {
        for k in keys {
            self.note(at, *k, velocity, seconds);
        }
        self
    }

    pub fn marked(
        &mut self,
        at: f64,
        pitch: u8,
        velocity: f32,
        seconds: f64,
        mark: &str,
    ) -> &mut Self {
        for m in mark_events(pitch, mark) {
            self.events.push((at, 1, m));
        }
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity,
            channel: 0,
        };
        self.events.push((at, 1, on));
        let off = NoteEvent::Off { frame: 0, pitch, channel: 0 };
        self.events.push((at + seconds, 0, off));
        self
    }

    pub fn cc(&mut self, at: f64, controller: u8, value: u8) -> &mut Self {
        self.event(
            at,
            NoteEvent::Cc {
                frame: 0,
                controller,
                value,
                channel: 0,
            },
        )
    }

    /// The two sides of it for so many seconds, in blocks of 256.
    pub fn play(&mut self, seconds: f64) -> [Vec<f32>; 2] {
        self.watched(seconds, 256, |_, _| {})
    }

    /// The same in blocks of another size, and a look at whoever plays it after
    /// each of them, with how many samples there have been.
    pub fn watched(
        &mut self,
        seconds: f64,
        block: usize,
        mut look: impl FnMut(usize, &StringPlayer),
    ) -> [Vec<f32>; 2] {
        self.s.prepare(self.rate as f32, block);
        self.events
            .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let n = (seconds * self.rate) as usize;
        let mut out = [vec![0.0f32; n], vec![0.0f32; n]];
        let [l, r] = &mut out;
        let mut events = self.events.iter().peekable();
        for (b, (l, r)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
            let mut due = Vec::new();
            let end = (b * block + l.len()) as f64 / self.rate;
            while let Some((at, _, e)) = events.next_if(|e| e.0 < end) {
                let frame = ((at * self.rate) as usize).saturating_sub(b * block);
                due.push(at_frame(e, frame.min(l.len() - 1) as u32));
            }
            self.s.process(l, r, &due);
            look(b * block + l.len(), &self.s);
        }
        out
    }

    /// Both sides together.
    pub fn heard(&mut self, seconds: f64) -> Vec<f32> {
        let [l, r] = self.play(seconds);
        l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect()
    }
}

pub fn at_frame(e: &NoteEvent, to: u32) -> NoteEvent {
    let mut e = *e;
    match &mut e {
        NoteEvent::On { frame, .. }
        | NoteEvent::Off { frame, .. }
        | NoteEvent::Cc { frame, .. }
        | NoteEvent::PitchBend { frame, .. }
        | NoteEvent::ChannelPressure { frame, .. }
        | NoteEvent::ProgramChange { frame, .. }
        | NoteEvent::Expression { frame, .. }
        | NoteEvent::Mark { frame, .. }
        | NoteEvent::Slur { frame, .. }
        | NoteEvent::Length { frame, .. }
        | NoteEvent::Lift { frame, .. } => *frame = to,
    }
    e
}

pub fn hertz(pitch: f64) -> f64 {
    440.0 * ((pitch - 69.0) / 12.0).exp2()
}
