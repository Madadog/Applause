//! **The multiband compressor**: the sound in three or four bands, each held
//! between two lines. What is louder than the upper is turned down, and what is
//! quieter than the lower is turned *up*, which is the half that makes a sound
//! dense and near.
//!
//! The bands come from [`split`] and add up to the sound again, flat, so what
//! is not turned either way is only a little later at some frequencies than at
//! others. That is also why the dry sound of [`Multiband::MIX`] is the bands
//! added up and not the input: the two mix without a comb.
//!
//! How loud a band is, is read so that a steady note is one level ([`law`]), the
//! gain follows from it by the two lines, and it is the *gain*, in decibels, that
//! the attack and the release are the times of: 63% of the way in the time that
//! is written on the knob.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use self::law::{gains, octaves, Follow, Lanes, Law, Loud};
use self::split::{Eight, Split, BANDS, LANES};
use super::common::{Glide, Pace};
use super::level::{self, lin, DB};

pub mod law;
mod presets;
pub mod split;
pub use presets::presets;

/// Readings a second told to whoever is watching.
pub const READINGS: f32 = 100.0;
/// What is in one, in order: how loud each band is and how far it is turned,
/// and the loudest sample in and out. All in dB.
pub const WIDTH: usize = 2 * BANDS + 2;
/// The quietest level told, in dB.
pub const FLOOR: f32 = -120.0;

/// The lowest note that is held for half a turn, in Hz.
const LOWEST: f32 = 35.0;
/// The least two crossovers are apart: a third of an octave.
pub const APART: f32 = 1.26;
/// Where the third crossover is when there is no fourth band, as a share of the
/// rate.
const AWAY: f32 = 0.49;
/// Samples between one place of a crossover on its way and the next.
const STEP: usize = 16;
/// Samples between one look at whether there is anything left and the next.
const CHUNK: usize = 64;

pub fn make() -> Box<dyn Plugin> {
    Box::new(Multiband::new())
}

/// What a parameter of a band is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    DownFrom,
    DownRatio,
    UpFrom,
    UpRatio,
    Attack,
    Release,
    Gain,
    Muted,
    Alone,
    Bypassed,
}

const FIELDS: [Field; 10] = [
    Field::DownFrom,
    Field::DownRatio,
    Field::UpFrom,
    Field::UpRatio,
    Field::Attack,
    Field::Release,
    Field::Gain,
    Field::Muted,
    Field::Alone,
    Field::Bypassed,
];

/// The number of a band's parameter, the lowest band being 0.
pub const fn param(band: usize, field: Field) -> u32 {
    20 + 20 * band as u32 + field as u32
}

/// Where a parameter of a band starts, and between what it can be.
fn range(band: usize, field: Field) -> (f32, f32, f32) {
    let by = |values: [f32; BANDS]| values[band];
    match field {
        Field::DownFrom => (-24.0, -60.0, 0.0),
        Field::DownRatio => (2.0, 1.0, 100.0),
        Field::UpFrom => (-42.0, -80.0, 0.0),
        Field::UpRatio => (1.0, 1.0, 20.0),
        Field::Attack => (by([25.0, 15.0, 8.0, 4.0]), 0.1, 300.0),
        Field::Release => (by([220.0, 160.0, 110.0, 80.0]), 5.0, 2_000.0),
        Field::Gain => (0.0, -24.0, 24.0),
        Field::Muted | Field::Alone | Field::Bypassed => (0.0, 0.0, 1.0),
    }
}

/// The crossovers as they are used: in order, and apart, and out of the way
/// where there is no fourth band.
pub fn crossovers(set: [f32; 3], four: bool, sr: f32) -> [f32; 3] {
    let top = sr * 0.45;
    let one = set[0].min(top / (APART * APART));
    let two = set[1].max(one * APART).min(top / APART);
    let three = match four {
        true => set[2].max(two * APART).min(top),
        false => sr * AWAY,
    };
    [one, two, three]
}

/// Two lines moving from where they were to where they were put.
#[derive(Clone, Copy, Default)]
struct Moving {
    now: Lanes,
    to: Lanes,
    left: u32,
}

impl Moving {
    fn go(&mut self, to: Lanes, over: u32) {
        (self.to, self.left) = (to, over);
        if over == 0 {
            self.now = to;
        }
    }

    /// Every level as how far it is to be turned.
    #[inline(always)]
    fn run(&mut self, level: &mut [Eight]) {
        let moving = level.len().min(self.left as usize);
        let (moving, still) = level.split_at_mut(moving);
        for to in moving {
            self.now.nearer(&self.to, 1.0 / self.left as f32);
            self.left -= 1;
            if self.left == 0 {
                self.now = self.to;
            }
            *to = self.now.change(to);
        }
        let now = self.now;
        for to in still {
            *to = now.change(to);
        }
    }
}

pub struct Multiband {
    sr: f32,
    input_db: f32,
    output_db: f32,
    depth_pc: f32,
    mix_pc: f32,
    time: f32,
    knee: f32,
    average: bool,
    link_pc: f32,
    four: bool,
    cross: [f32; 3],
    most: f32,
    floor: f32,
    /// By band and [`Field`].
    bands: [[f32; FIELDS.len()]; BANDS],

    /// Gain in, how much is dry, how much is wet, the link: where each is now.
    at: [Glide; 4],
    /// Each band's gain, how much of its turning counts, and whether it is
    /// heard.
    band_at: [[Glide; 3]; BANDS],
    /// The crossovers on their way, as logarithms.
    cross_at: [Glide; 3],
    laws: Moving,
    falls: Eight,
    rises: Eight,
    pace: Pace,

    split: Split,
    loud: Loud,
    follow: Follow,
    /// The key for this block, if it was given one, and the bands of it.
    key: Vec<f32>,
    is_fed: bool,
    was_fed: bool,
    key_split: Split,
    /// Samples since the crossovers on their way were last looked at.
    steps: usize,
    /// Samples of this chunk that are done, and whether all were silence.
    done: usize,
    quiet: bool,
    asleep: bool,
    /// Whether there are eight at a time to be had.
    wide: bool,
    report: Report,
}

impl Multiband {
    pub const INPUT: u32 = 0;
    pub const OUTPUT: u32 = 1;
    pub const DEPTH: u32 = 2;
    pub const MIX: u32 = 3;
    pub const TIME: u32 = 4;
    pub const KNEE: u32 = 5;
    pub const READS: u32 = 6;
    pub const LINK: u32 = 7;
    pub const BANDS: u32 = 8;
    pub const CROSS: [u32; 3] = [10, 11, 12];
    pub const MOST: u32 = 15;
    pub const QUIET: u32 = 16;

    pub fn new() -> Self {
        let bands = std::array::from_fn(|b| FIELDS.map(|f| range(b, f).0));
        let mut out = Self {
            sr: 48_000.0,
            input_db: 0.0,
            output_db: 0.0,
            depth_pc: 100.0,
            mix_pc: 100.0,
            time: 1.0,
            knee: 6.0,
            average: false,
            link_pc: 100.0,
            four: false,
            cross: [150.0, 2_500.0, 8_000.0],
            most: 24.0,
            floor: -66.0,
            bands,
            at: [Glide::at(0.0); 4],
            band_at: [[Glide::at(0.0); 3]; BANDS],
            cross_at: [Glide::at(0.0); 3],
            laws: Moving::default(),
            falls: [0.0; LANES],
            rises: [0.0; LANES],
            pace: Pace::default(),
            split: Split::default(),
            loud: Loud::new(),
            follow: Follow::default(),
            key: Vec::new(),
            is_fed: false,
            was_fed: false,
            key_split: Split::default(),
            steps: 0,
            done: 0,
            quiet: true,
            asleep: true,
            wide: false,
            report: Report::new(),
        };
        out.aim();
        out
    }

    fn of(&self, band: usize, field: Field) -> f32 {
        self.bands[band][field as usize]
    }

    /// Send everything to where it was put.
    fn aim(&mut self) {
        let over = if self.asleep { 0 } else { self.pace.over() };
        let on = |x: f32| x >= 0.5;
        let mix = self.mix_pc / 100.0;
        let to = [
            lin(self.input_db),
            (1.0 - mix) * lin(-self.input_db),
            mix * lin(self.output_db),
            self.link_pc / 100.0,
        ];
        for (at, to) in self.at.iter_mut().zip(to) {
            at.go(to, over);
        }

        let bands = if self.four { 4 } else { 3 };
        let any = (0..bands).any(|b| on(self.of(b, Field::Alone)));
        let mut lanes = Lanes::default();
        for band in 0..BANDS {
            // What little there is over the top of three goes with the third.
            let like = band.min(bands - 1);
            let heard =
                !on(self.of(like, Field::Muted)) && (!any || on(self.of(like, Field::Alone)));
            let turns = band < bands && !on(self.of(band, Field::Bypassed));
            let to = [
                lin(self.of(like, Field::Gain)),
                turns as u8 as f32 * self.depth_pc / 100.0,
                heard as u8 as f32,
            ];
            for (at, to) in self.band_at[band].iter_mut().zip(to) {
                at.go(to, over);
            }
            let law = Law {
                down_from: self.of(band, Field::DownFrom),
                down_ratio: self.of(band, Field::DownRatio),
                up_from: self.of(band, Field::UpFrom),
                up_ratio: self.of(band, Field::UpRatio),
                knee: self.knee,
                most: self.most,
                floor: self.floor,
            };
            let part = |ms: f32| 1.0 - (-1.0 / (ms * self.time * 0.001 * self.sr).max(1.0)).exp();
            let falls = part(self.of(band, Field::Attack));
            let rises = part(self.of(band, Field::Release));
            for lane in [band, band + BANDS] {
                lanes.set(lane, &law);
                (self.falls[lane], self.rises[lane]) = (falls, rises);
            }
        }
        self.laws.go(lanes, over);

        let cross = crossovers(self.cross, self.four, self.sr);
        for (at, hz) in self.cross_at.iter_mut().zip(cross) {
            at.go(hz.ln(), over);
        }
        for band in 0..BANDS {
            let lowest = match band {
                0 => LOWEST,
                _ => 0.7 * cross[band - 1],
            };
            let half = (0.5 / lowest).max(0.000_5) * self.sr;
            self.loud.tune(band, half);
            self.loud.tune(band + BANDS, half);
        }
        if over == 0 {
            self.tune();
        }
    }

    /// The filters for where the crossovers are now.
    fn tune(&mut self) {
        let at = self.cross_at.map(|g| g.now().exp());
        self.split.tune(at, self.sr);
        self.key_split.tune(at, self.sr);
    }

    /// The crossovers `n` samples on, which is not past the next [`STEP`].
    fn move_over(&mut self, n: usize) {
        if self.still() {
            return;
        }
        for _ in 0..n {
            self.cross_at.iter_mut().for_each(|g| _ = g.next());
        }
        self.steps += n;
        if self.steps >= STEP || self.still() {
            self.steps = 0;
            self.tune();
        }
    }

    /// Whether the crossovers are where they were put.
    fn still(&self) -> bool {
        self.cross_at.iter().all(Glide::still)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn run_wide(&mut self, from: usize, l: &mut [f32], r: &mut [f32]) {
        self.run_by(from, l, r);
    }

    /// Up to [`CHUNK`] samples, one thing after another over all of them.
    #[inline(always)]
    fn run_by(&mut self, from: usize, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(CHUNK);
        let mut room = [[[0.0; LANES]; CHUNK]; 3];
        let [x, level, rest] = room.each_mut().map(|x| &mut x[..n]);
        // The key and the two sides, a lane for every band.
        if self.is_fed {
            let key = self.key.get(from..).unwrap_or(&[]);
            for (x, key) in level.iter_mut().zip(key) {
                *x = [if key.abs() < 1e9 { *key } else { 0.0 }; LANES];
            }
            self.key_split.run(level);
        }
        let mut dry = [0.0; CHUNK];
        let mut wet = [0.0; CHUNK];
        let mut link = [0.0; CHUNK];
        for i in 0..n {
            let input;
            [input, dry[i], wet[i], link[i]] = self.at.each_mut().map(Glide::next);
            // What is not a number would never leave.
            let [l, r] = [l[i], r[i]].map(|x| if x.abs() < 1e9 { x * input } else { 0.0 });
            x[i] = [l, l, l, l, r, r, r, r];
        }
        self.split.run(x);
        if !self.is_fed {
            level.copy_from_slice(x);
        }

        // How loud, and how far that is to be turned.
        self.loud.read(level, self.average);
        for (level, link) in level.iter_mut().zip(link) {
            *level = octaves(level, link);
        }
        self.report.loudest(level);
        self.laws.run(level);
        // The knobs of the bands: how loud, how far it counts, whether at all.
        let mut knobs = [[0.0; BANDS]; 3];
        for i in 0..n {
            for (band, at) in self.band_at.iter_mut().enumerate() {
                for (knob, at) in knobs.iter_mut().zip(at) {
                    knob[band] = at.next();
                }
            }
            for lane in 0..LANES {
                rest[i][lane] = knobs[0][lane % BANDS];
                level[i][lane] *= knobs[1][lane % BANDS];
                x[i][lane] *= knobs[2][lane % BANDS];
            }
        }
        self.follow.run(level, &self.falls, &self.rises);
        for i in 0..n {
            let turned = gains(&level[i]);
            let mut out = [0.0; LANES];
            for lane in 0..LANES {
                out[lane] = x[i][lane] * (dry[i] + wet[i] * rest[i][lane] * turned[lane]);
            }
            l[i] = (out[0] + out[1]) + (out[2] + out[3]);
            r[i] = (out[4] + out[5]) + (out[6] + out[7]);
        }
    }

    /// The next few samples: no more than [`Self::until`] says.
    fn run(&mut self, from: usize, l: &mut [f32], r: &mut [f32]) {
        let silent = !self.is_fed && level::peak(l) == 0.0 && level::peak(r) == 0.0;
        if self.asleep && silent {
            self.done = (self.done + l.len()) % CHUNK;
            return;
        }
        self.asleep = false;
        self.quiet &= silent;
        #[cfg(target_arch = "x86_64")]
        if self.wide {
            // SAFETY: only where the processor was found to have it.
            unsafe { self.run_wide(from, l, r) };
            return self.ran(l.len());
        }
        self.run_by(from, l, r);
        self.ran(l.len());
    }

    /// How many of these samples there are until something has to be looked at
    /// again, which is at the same samples whatever the blocks are.
    fn until(&self, l: &[f32], r: &[f32]) -> usize {
        let n = l.len().min(CHUNK - self.done);
        let n = match self.still() {
            true => n,
            false => n.min(STEP - self.steps),
        };
        // It wakes at the first sample there is, wherever the block began.
        let n = match self.asleep && !self.is_fed {
            true => match level::silent(l, r) {
                0 => n,
                quiet => quiet,
            },
            false => n,
        };
        match self.report.on {
            true => n.min(self.report.left),
            false => n,
        }
    }

    /// It ran for `n` samples: move the crossovers, and at the end of a chunk
    /// go to sleep if there is nothing left to hear.
    fn ran(&mut self, n: usize) {
        self.move_over(n);
        self.done += n;
        if self.done < CHUNK {
            return;
        }
        self.done = 0;
        let left = self.split.tidy().max(self.key_split.tidy());
        let quiet = std::mem::replace(&mut self.quiet, true);
        if quiet && left < 1e-9 && self.follow.rests() {
            self.sleep();
        }
    }

    /// Nothing is going on, and whatever was on its way has arrived.
    fn sleep(&mut self) {
        self.split.clear();
        self.key_split.clear();
        self.loud.clear();
        self.follow.clear();
        (self.asleep, self.steps) = (true, 0);
        let glides = self.at.iter_mut().chain(&mut self.cross_at);
        for g in glides.chain(self.band_at.iter_mut().flatten()) {
            g.arrive();
        }
        self.laws.go(self.laws.to, 0);
        self.tune();
    }
}

impl Default for Multiband {
    fn default() -> Self {
        Self::new()
    }
}

/// What is told to a watcher.
struct Report {
    watch: Arc<Watch>,
    on: bool,
    step: usize,
    left: usize,
    loudest: Eight,
    peaks: [f32; 2],
}

impl Report {
    fn new() -> Self {
        Self {
            watch: Watch::new(WIDTH),
            on: false,
            step: 480,
            left: 480,
            loudest: [FLOOR; LANES],
            peaks: [0.0; 2],
        }
    }

    fn begin(&mut self) {
        self.left = self.step;
        self.loudest = [FLOOR; LANES];
        self.peaks = [0.0; 2];
    }

    #[inline(always)]
    fn loudest(&mut self, level: &[Eight]) {
        if self.on {
            for level in level {
                for (most, x) in self.loudest.iter_mut().zip(level) {
                    *most = if *x > *most { *x } else { *most };
                }
            }
        }
    }

    fn peak(&mut self, side: usize, l: &[f32], r: &[f32]) {
        if self.on {
            self.peaks[side] = self.peaks[side].max(level::peak(l)).max(level::peak(r));
        }
    }

    fn done(&mut self, n: usize, turned: &Eight) {
        if !self.on {
            return;
        }
        self.left -= n;
        if self.left == 0 {
            let mut told = [0.0; WIDTH];
            for band in 0..BANDS {
                let most = self.loudest[band].max(self.loudest[band + BANDS]);
                told[band] = (DB * most).max(FLOOR);
                // Whichever side is turned further.
                let (l, r) = (turned[band], turned[band + BANDS]);
                told[BANDS + band] = DB * if l.abs() > r.abs() { l } else { r };
            }
            told[2 * BANDS] = level::db(self.peaks[0]).max(FLOOR);
            told[2 * BANDS + 1] = level::db(self.peaks[1]).max(FLOOR);
            self.watch.tell(&told);
            self.begin();
        }
    }
}

impl Plugin for Multiband {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Multiband Compressor"
    }

    fn prepare(&mut self, sr: f32, block: usize) {
        self.sr = sr.max(8_000.0);
        self.pace.prepare(self.sr);
        self.key.clear();
        self.key.reserve(block);
        (self.is_fed, self.was_fed) = (false, false);
        (self.quiet, self.done) = (true, 0);
        self.sleep();
        #[cfg(target_arch = "x86_64")]
        {
            self.wide = is_x86_feature_detected!("avx2");
        }
        self.report.step = ((self.sr / READINGS) as usize).max(1);
        self.report.begin();
        self.aim();
    }

    fn set_sidechain(&mut self, detector: &[f32]) {
        self.key.clear();
        let room = self.key.capacity();
        self.key
            .extend_from_slice(&detector[..detector.len().min(room)]);
        self.is_fed = true;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        self.report.on = self.report.watch.on();
        if self.was_fed && !self.is_fed {
            self.key_split.clear();
        }
        let n = l.len().min(r.len());
        let mut from = 0;
        while from < n {
            let len = self.until(&l[from..n], &r[from..n]);
            let (l, r) = (&mut l[from..from + len], &mut r[from..from + len]);
            self.report.peak(0, l, r);
            self.run(from, l, r);
            self.report.peak(1, l, r);
            self.report.done(len, &self.follow.now);
            from += len;
        }
        // The key is one block's: the engine feeds it again while there is one.
        self.was_fed = std::mem::take(&mut self.is_fed);
        self.pace.begun();
    }

    fn params(&self) -> Vec<ParamInfo> {
        let new = |id, name: &str, min, max, value, default| {
            ParamInfo::new(id, name, min, max, value).with_default(default)
        };
        let choice = |id, name: &str, names: &[&str], value: bool| {
            ParamInfo::choice(id, name, names, value as u8 as f32).with_default(0.0)
        };
        let rest = Self::new();
        let mut out = vec![
            new(Self::INPUT, "input dB", -24.0, 24.0, self.input_db, 0.0),
            new(Self::OUTPUT, "output dB", -24.0, 24.0, self.output_db, 0.0),
            new(Self::DEPTH, "depth %", 0.0, 100.0, self.depth_pc, 100.0),
            new(Self::MIX, "mix %", 0.0, 100.0, self.mix_pc, 100.0),
            new(Self::TIME, "time ×", 0.1, 10.0, self.time, 1.0).log(),
            new(Self::KNEE, "knee dB", 0.0, 24.0, self.knee, rest.knee),
            choice(Self::READS, "reads", &["Peaks", "Average"], self.average),
            new(Self::LINK, "stereo link %", 0.0, 100.0, self.link_pc, 100.0),
            new(Self::MOST, "up at most dB", 0.0, 40.0, self.most, rest.most),
            new(
                Self::QUIET,
                "lets be under dB",
                -90.0,
                -20.0,
                self.floor,
                rest.floor,
            ),
        ];
        out.iter_mut()
            .for_each(|p| p.section = Some("All bands".into()));
        let mut cross = vec![choice(Self::BANDS, "bands", &["Three", "Four"], self.four)];
        for (k, id) in Self::CROSS.into_iter().enumerate() {
            let name = format!("crossover {} Hz", k + 1);
            cross.push(new(id, &name, 30.0, 16_000.0, self.cross[k], rest.cross[k]).log());
        }
        out.extend(cross.into_iter().map(|p| p.in_section("Crossovers")));
        for band in 0..BANDS {
            for field in FIELDS {
                let (default, min, max) = range(band, field);
                let value = self.of(band, field);
                let (id, n) = (param(band, field), band + 1);
                let knob = |name: &str| new(id, &format!("{n} {name}"), min, max, value, default);
                let switch = |name: &str| {
                    ParamInfo::choice(id, format!("{n} {name}"), &["Off", "On"], value)
                        .with_default(0.0)
                };
                let info = match field {
                    Field::DownFrom => knob("down above dB"),
                    Field::DownRatio => knob("down ratio").log(),
                    Field::UpFrom => knob("up below dB"),
                    Field::UpRatio => knob("up ratio").log(),
                    Field::Attack => knob("attack ms").log(),
                    Field::Release => knob("release ms").log(),
                    Field::Gain => knob("gain dB"),
                    Field::Muted => switch("muted"),
                    Field::Alone => switch("alone"),
                    Field::Bypassed => switch("bypassed"),
                };
                out.push(info.in_section(format!("Band {n}")));
            }
        }
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        match id {
            Self::INPUT => self.input_db = value.clamp(-24.0, 24.0),
            Self::OUTPUT => self.output_db = value.clamp(-24.0, 24.0),
            Self::DEPTH => self.depth_pc = value.clamp(0.0, 100.0),
            Self::MIX => self.mix_pc = value.clamp(0.0, 100.0),
            Self::TIME => self.time = value.clamp(0.1, 10.0),
            Self::KNEE => self.knee = value.clamp(0.0, 24.0),
            Self::READS => {
                let average = value >= 0.5;
                if average != self.average {
                    self.average = average;
                    self.loud.carry(average);
                }
            }
            Self::LINK => self.link_pc = value.clamp(0.0, 100.0),
            Self::BANDS => self.four = value >= 0.5,
            Self::MOST => self.most = value.clamp(0.0, 40.0),
            Self::QUIET => self.floor = value.clamp(-90.0, -20.0),
            10..=12 => self.cross[id as usize - 10] = value.clamp(30.0, 16_000.0),
            20.. => {
                let (band, field) = ((id as usize - 20) / 20, (id as usize - 20) % 20);
                if band >= BANDS || field >= FIELDS.len() {
                    return;
                }
                let (_, min, max) = range(band, FIELDS[field]);
                self.bands[band][field] = value.clamp(min, max);
            }
            _ => return,
        }
        self.aim();
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.report.watch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_at_a_time_or_eight_it_is_the_same_to_the_bit() {
        let [a, b] = [true, false].map(|wide| {
            let mut p = Multiband::new();
            p.prepare(48_000.0, 256);
            p.wide &= wide;
            let mut out = Vec::new();
            for block in 0..200u32 {
                let x = |k: u32| ((block * 256 + k) as f32 * 0.03).sin() * (k as f32 / 256.0);
                let mut l: Vec<f32> = (0..256).map(x).collect();
                let mut r: Vec<f32> = l.iter().map(|x| 0.3 - x).collect();
                if block % 10 == 0 {
                    p.turn(Multiband::CROSS[1], 400.0 + 20.0 * block as f32);
                    p.turn(Multiband::READS, (block / 50 % 2) as f32);
                    p.turn(param(1, Field::UpRatio), 1.0 + block as f32 * 0.05);
                }
                if block / 40 == 2 {
                    p.set_sidechain(&r);
                }
                p.process(&mut l, &mut r, &[]);
                out.extend(l.iter().chain(&r).map(|x| x.to_bits()));
            }
            out
        });
        assert!(a == b);
    }
}
