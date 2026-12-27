//! **The reverb**: the one there always was, and three better ones beside it.
//!
//! [`Mode::Classic`] is Freeverb: eight combs in parallel a side, whose echoes
//! stay where they are and ring when they are long. The others are a network
//! of eight lines that all feed one another, behind four steps that smear each
//! sound into thousands of echoes before it gets there, so that a tail is
//! smooth from its first moment. The lines wander a little, so that no pitch
//! rings on, and each loses just as much each time round as makes the whole
//! die away in the time asked for, at the bottom, in the middle and at the top.

use std::f32::consts::TAU;
use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use super::common::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Classic,
    Room,
    Hall,
    Plate,
}

impl Mode {
    pub const ALL: [Self; 4] = [Self::Classic, Self::Room, Self::Hall, Self::Plate];
    pub const NAMES: [&'static str; 4] = ["Classic", "Room", "Hall", "Plate"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(3)]
    }

    fn shape(self) -> &'static Shape {
        match self {
            Mode::Classic | Mode::Room => &ROOM,
            Mode::Hall => &HALL,
            Mode::Plate => &PLATE,
        }
    }
}

/// How one of the networks is laid out, in milliseconds.
struct Shape {
    /// The eight lines, in the middle of the size knob.
    lines: [f32; 8],
    /// How far each step of the smearing reaches.
    smear: [f32; 4],
    /// The first echoes, off the nearest walls.
    early: [f32; 10],
}

static ROOM: Shape = Shape {
    lines: [19.3, 23.1, 27.7, 31.9, 35.3, 40.9, 45.1, 50.3],
    smear: [5.0, 9.0, 17.0, 29.0],
    early: [4.3, 7.9, 11.3, 15.7, 19.1, 23.9, 29.3, 37.1, 43.7, 52.1],
};
static HALL: Shape = Shape {
    lines: [43.7, 52.9, 61.3, 71.1, 79.9, 90.1, 101.9, 113.3],
    smear: [11.0, 23.0, 41.0, 73.0],
    early: [13.7, 21.1, 28.3, 37.9, 45.7, 56.3, 68.9, 79.1, 94.3, 109.9],
};
static PLATE: Shape = Shape {
    lines: [17.9, 22.3, 29.1, 33.7, 41.3, 47.7, 53.9, 61.7],
    smear: [7.0, 13.0, 21.0, 34.0],
    early: [0.7, 1.9, 2.9, 4.1, 5.3, 6.7, 8.3, 9.7, 11.9, 13.7],
};

/// The longest wait before it starts, in seconds.
const PRE: f32 = 0.25;
/// Where the bottom and the top begin, in Hz.
const SPLITS: [f32; 2] = [220.0, 4_500.0];
/// How far a line wanders at most, in seconds either way.
const WANDER: f32 = 0.0006;

/// What a reverb is set to, so far as its decay goes.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub mode: Mode,
    /// 0 to 1: how big it is, and in the classic one how long it rings.
    pub room: f32,
    pub damp: f32,
    pub decay: f32,
    pub bass: f32,
}

impl Settings {
    pub fn read(value: impl Fn(u32) -> f32) -> Self {
        Self {
            mode: Mode::at(value(Reverb::MODE)),
            room: value(Reverb::ROOM),
            damp: value(Reverb::DAMP),
            decay: value(Reverb::DECAY),
            bass: value(Reverb::BASS),
        }
    }

    /// Seconds until it is 60 dB down, at the bottom, in the middle and at the
    /// top.
    pub fn decays(&self) -> [f32; 3] {
        if self.mode != Mode::Classic {
            return [self.decay * self.bass, self.decay, self.decay * self.high()];
        }
        // A comb loses this much each time round, and its damping more of the
        // higher it is.
        let (g, d) = (self.room * 0.28 + 0.7, self.damp * 0.4);
        [100.0f32, 1_000.0, 8_000.0].map(|hz| {
            let w = TAU * hz / 44_100.0;
            let by = (1.0 - d) / (1.0 - 2.0 * d * w.cos() + d * d).sqrt();
            -3.0 * CLASSIC_ROUND / (g * by).log10()
        })
    }

    /// How much of the decay the top has.
    fn high(&self) -> f32 {
        1.0 - 0.92 * self.damp
    }

    /// The room that makes a classic one ring for `seconds` in the middle.
    pub fn room_for(seconds: f32) -> f32 {
        let g = 10f32.powf(-3.0 * CLASSIC_ROUND / seconds.max(0.05));
        ((g - 0.7) / 0.28).clamp(0.0, 1.0)
    }

    /// When the first echoes come back and how loud they are against one
    /// another, in seconds.
    pub fn early(&self) -> [(f32, f32); 10] {
        let shape = self.mode.shape();
        shape.early.map(|ms| {
            let at = ms * 0.001 * size(self.room);
            (at, (shape.early[0] / ms).powf(0.6))
        })
    }
}

/// How long once round the classic one's combs is, on average.
const CLASSIC_ROUND: f32 = 1_366.0 / 44_100.0;

/// How much bigger than its middle a network is with the knob here.
fn size(room: f32) -> f32 {
    0.4 + 1.2 * room
}

const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD: usize = 23;

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    store: f32,
}
impl Comb {
    fn new(size: usize) -> Self {
        Self {
            buf: vec![0.0; size.max(1)],
            idx: 0,
            store: 0.0,
        }
    }
    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.idx];
        self.store = fd(out * (1.0 - damp) + self.store * damp);
        self.buf[self.idx] = fd(input + self.store * feedback);
        self.idx = (self.idx + 1) % self.buf.len();
        out
    }
}
struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}
impl Allpass {
    fn new(size: usize) -> Self {
        Self {
            buf: vec![0.0; size.max(1)],
            idx: 0,
        }
    }
    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let buffered = self.buf[self.idx];
        let out = -input + buffered;
        self.buf[self.idx] = fd(input + buffered * 0.5);
        self.idx = (self.idx + 1) % self.buf.len();
        out
    }
}

/// The combs and what follows them, a side at a time.
#[derive(Default)]
struct Classic {
    combs: [Vec<Comb>; 2],
    aps: [Vec<Allpass>; 2],
}

impl Classic {
    fn new(sr: f32) -> Self {
        let scale = (sr / 44_100.0).max(0.1);
        let s = |n: usize| ((n as f32) * scale) as usize;
        let side = [0, STEREO_SPREAD];
        Self {
            combs: side.map(|by| COMB_TUNING.iter().map(|&t| Comb::new(s(t + by))).collect()),
            aps: side.map(|by| {
                ALLPASS_TUNING
                    .iter()
                    .map(|&t| Allpass::new(s(t + by)))
                    .collect()
            }),
        }
    }

    #[inline]
    fn step(&mut self, input: f32, feedback: f32, damp: f32) -> [f32; 2] {
        let mut out = [0.0; 2];
        for (out, combs) in out.iter_mut().zip(&mut self.combs) {
            for c in combs {
                *out += c.process(input, feedback, damp);
            }
        }
        for (out, aps) in out.iter_mut().zip(&mut self.aps) {
            for ap in aps {
                *out = ap.process(*out);
            }
        }
        out
    }
}

type Eight = [f32; 8];

/// Memory for eight lines at once, as long as a power of two.
#[derive(Default)]
struct Lines {
    buf: Vec<Eight>,
    mask: usize,
}

impl Lines {
    fn new(seconds: f32, sr: f32) -> Self {
        let n = ((seconds * sr) as usize + 8).next_power_of_two();
        Self {
            buf: vec![[0.0; 8]; n],
            mask: n - 1,
        }
    }

    #[inline]
    fn at(&self, k: usize, write: usize, delay: usize) -> f32 {
        self.buf[write.wrapping_sub(delay) & self.mask][k]
    }
}

/// Every line into every other, as loud as before.
#[inline]
fn hadamard(mut x: Eight) -> Eight {
    for step in [4, 2, 1] {
        let was = x;
        for k in 0..8 {
            let other = was[k ^ step];
            x[k] = match k & step {
                0 => was[k] + other,
                _ => other - was[k],
            };
        }
    }
    x.map(|x| x * 0.353_553_4)
}

/// Where in its eighth of a step each line falls, and which are turned over:
/// picked so that no two land together.
const SCATTER: [Eight; 4] = [
    [0.31, 0.77, 0.12, 0.93, 0.55, 0.24, 0.68, 0.87],
    [0.83, 0.19, 0.61, 0.38, 0.97, 0.45, 0.08, 0.72],
    [0.14, 0.58, 0.91, 0.27, 0.41, 0.79, 0.52, 0.96],
    [0.66, 0.35, 0.22, 0.81, 0.17, 0.94, 0.48, 0.73],
];
const TURNED: [u8; 4] = [0b0110_1001, 0b1010_0110, 0b0011_1010, 0b1100_0101];

/// Eight lines that feed one another, behind the smearing.
#[derive(Default)]
struct Network {
    sr: f32,
    smear: [Lines; 4],
    smears: [[usize; 8]; 4],
    lines: Lines,
    write: usize,
    /// How long each line is now and is to be, in samples; whole ones at rest.
    at: Eight,
    to: Eight,
    at_by: Eight,
    phase: Eight,
    sway: Eight,
    sway_by: Eight,
    /// What each line keeps each time round: of its middle, and more or less
    /// of its bottom and top.
    keep: [Eight; 3],
    keep_to: [Eight; 3],
    keep_by: [Eight; 3],
    low: Eight,
    high: Eight,
    poles: [f32; 2],
    level: f32,
    level_to: f32,
    level_by: f32,
}

impl Network {
    fn new(sr: f32) -> Self {
        let pole = |hz: f32| 1.0 - (-TAU * hz / sr).exp();
        Self {
            sr,
            smear: HALL.smear.map(|ms| Lines::new(ms * 0.001, sr)),
            lines: Lines::new(HALL.lines[7] * 0.001 * size(1.0) + 2.0 * WANDER, sr),
            poles: SPLITS.map(pole),
            phase: [0.0, 0.37, 0.71, 0.13, 0.59, 0.89, 0.23, 0.47],
            ..Self::default()
        }
    }

    /// Lay it out for `set`; `jump` is for when nothing is sounding in it.
    fn lay(&mut self, set: &Settings, jump: bool) {
        let shape = set.mode.shape();
        let samples = |ms: f32| ms * 0.001 * self.sr;
        self.to = shape
            .lines
            .map(|ms| samples(ms * size(set.room)).round().max(8.0));
        if jump {
            (self.at, self.at_by) = (self.to, [0.0; 8]);
            for (s, at) in self.smears.iter_mut().enumerate() {
                let wide = samples(shape.smear[s]) / 8.0;
                *at = std::array::from_fn(|k| ((k as f32 + SCATTER[s][k]) * wide) as usize + 1);
            }
        }
    }

    /// What is kept each time round, for a decay of so many seconds in each
    /// band, and everything while it is `held`.
    fn time(&mut self, decays: [f32; 3], held: f32) {
        let keep = |seconds: f32| {
            self.at.map(|n| {
                let g = 10f32.powf(-3.0 * n / self.sr / seconds.max(0.02));
                // A breath under one, so that nothing can ever grow.
                g + (0.999_999 - g) * held
            })
        };
        let [low, middle, high] = decays.map(keep);
        // The longer it rings the more of it is sounding at once: as loud for
        // something that goes on, however long it lasts.
        let mean = middle.iter().map(|g| g * g).sum::<f32>() / 8.0;
        if held == 0.0 {
            self.level_to = 0.8 * (1.0 - mean).max(1e-4).sqrt();
        }
        self.keep_to = [
            middle,
            std::array::from_fn(|k| low[k] - middle[k]),
            std::array::from_fn(|k| high[k] - middle[k]),
        ];
    }

    /// The most samples from something going in to the last of it coming out,
    /// or going round again.
    fn longest(&self) -> usize {
        let smears = self.smear.iter().map(|s| s.buf.len());
        smears.sum::<usize>() + self.lines.buf.len()
    }

    /// `n` samples with nothing in it: only what wanders goes on wandering.
    fn wait(&mut self, n: usize) {
        for _ in 0..n {
            for k in 0..8 {
                self.sway[k] += self.sway_by[k];
            }
        }
    }

    /// Where everything goes in the next `n` samples.
    fn wander(&mut self, n: f32, depth: f32) {
        const RATES: Eight = [0.31, 0.43, 0.53, 0.61, 0.73, 0.83, 0.97, 1.09];
        self.level_by = (self.level_to - self.level) / n;
        for b in 0..3 {
            for k in 0..8 {
                self.keep_by[b][k] = (self.keep_to[b][k] - self.keep[b][k]) / n;
            }
        }
        for k in 0..8 {
            self.phase[k] = (self.phase[k] + RATES[k] * n / self.sr).fract();
            let to = match depth > 0.0 {
                true => depth * WANDER * self.sr * (self.phase[k] * TAU).sin(),
                false => 0.0,
            };
            self.sway_by[k] = (to - self.sway[k]) / n;
            // A line that is to be longer gets there like tape, slowly enough
            // to be a slide and not a click.
            let by = self.to[k] - self.at[k];
            self.at_by[k] = match by.abs() < 1.0 {
                true => by / n,
                false => {
                    let want = (by * 0.0005).clamp(-0.2, 0.2);
                    self.at_by[k] + (want - self.at_by[k]) * 0.1
                }
            };
        }
    }

    /// The end of a stretch of wandering: exactly where it was going, so that
    /// a line at rest is read at a whole sample.
    fn arrive(&mut self, depth: f32) {
        (self.keep, self.level) = (self.keep_to, self.level_to);
        if depth <= 0.0 {
            self.sway = [0.0; 8];
        }
        for k in 0..8 {
            if (self.to[k] - self.at[k]).abs() < 0.01 {
                self.at[k] = self.to[k];
            }
        }
    }

    #[inline]
    fn step(&mut self, input: [f32; 2]) -> [f32; 2] {
        let w = self.write;
        self.write = w.wrapping_add(1);
        let mut x: Eight = std::array::from_fn(|k| 0.5 * input[k & 1]);
        for s in 0..4 {
            let lines = &mut self.smear[s];
            lines.buf[w & lines.mask] = x;
            let out = std::array::from_fn(|k| lines.at(k, w, self.smears[s][k]));
            x = hadamard(out);
            for (k, x) in x.iter_mut().enumerate() {
                if TURNED[s] >> k & 1 == 1 {
                    *x = -*x;
                }
            }
        }

        let mut out: Eight = [0.0; 8];
        for k in 0..8 {
            self.sway[k] += self.sway_by[k];
            self.at[k] += self.at_by[k];
            let d = self.at[k] + self.sway[k];
            let whole = d as usize;
            let f = d - whole as f32;
            let at = |by: usize| self.lines.at(k, w, whole.wrapping_add(by));
            out[k] = match f == 0.0 {
                true => at(0),
                false => {
                    let (a, b, c, d) = (at(0usize.wrapping_sub(1)), at(0), at(1), at(2));
                    let c1 = 0.5 * (c - a);
                    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
                    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
                    ((c3 * f + c2) * f + c1) * f + b
                }
            };
        }
        for (keep, by) in self.keep.iter_mut().zip(&self.keep_by) {
            for k in 0..8 {
                keep[k] += by[k];
            }
        }
        self.level += self.level_by;
        let [low, high] = self.poles;
        let mut kept: Eight = [0.0; 8];
        for k in 0..8 {
            self.low[k] += (out[k] - self.low[k]) * low;
            self.high[k] += (out[k] - self.high[k]) * high;
            kept[k] = out[k] * self.keep[0][k]
                + self.low[k] * self.keep[1][k]
                + (out[k] - self.high[k]) * self.keep[2][k];
        }
        let mean = kept.iter().sum::<f32>() * 0.25;
        let mut into: Eight = [0.0; 8];
        for k in 0..8 {
            into[k] = fd(kept[k] - mean + x[k]);
        }
        self.lines.buf[w & self.lines.mask] = into;
        let side = |s: usize| (out[s] - out[s + 2] + out[s + 4] - out[s + 6]) * 0.5 * self.level;
        [side(0), side(1)]
    }
}

type Walls = [(usize, [f32; 2]); 10];

pub struct Reverb {
    sr: f32,
    set: [f32; Reverb::COUNT],
    pace: Pace,
    classic: Classic,
    network: Network,
    /// The mode that is sounding: another one is gone over to through silence.
    mode: Mode,
    open: Glide,
    /// How much of the memory of what is to sound has been emptied, while it
    /// is being.
    emptied: Option<usize>,
    /// What went in, for the wait before it and the first echoes.
    past: [Vec<f32>; 2],
    write: usize,
    /// How much of that there is: after a while unused, it is out of date.
    fresh: usize,
    pre: usize,
    pre_was: usize,
    pre_fade: Glide,
    /// The first echoes: how late each is and how loud a side. The ones there
    /// were go out as these come in, and others wait their turn.
    early: Walls,
    early_was: Walls,
    early_fade: Glide,
    early_due: bool,
    mix: Glide,
    width: Glide,
    balance: [Glide; 2],
    /// Decay, as its logarithm, bass, damping and how far it is held.
    times: [Glide; 4],
    /// The classic one's feedback and damping.
    rings: [Glide; 2],
    sway: Glide,
    cuts: [Cut; 2],
    /// For how many samples nothing has gone in and nothing come back.
    empty: usize,
    watch: Arc<Watch>,
    loudest: [f32; 2],
    since: usize,
}

/// What is in a reading: how loud the sound is, and how loud its reverb, at
/// their loudest since the last.
pub const WIDTH: usize = 2;

/// Samples between one look at what is moving and the next.
const EVERY: usize = 32;

impl Reverb {
    pub const ROOM: u32 = 0;
    pub const DAMP: u32 = 1;
    pub const WIDTH: u32 = 2;
    pub const MIX: u32 = 3;
    pub const MODE: u32 = 4;
    pub const PRE_DELAY: u32 = 5;
    pub const DECAY: u32 = 6;
    pub const BASS: u32 = 7;
    pub const EARLY: u32 = 8;
    pub const SWAY: u32 = 9;
    pub const FREEZE: u32 = 10;
    pub const LOW_CUT: u32 = 11;
    pub const HIGH_CUT: u32 = 12;
    const COUNT: usize = 13;

    /// In order of their numbers.
    const DEFAULTS: [f32; Self::COUNT] = [
        0.7, 0.4, 1.0, 0.3, 0.0, 0.0, 2.0, 1.0, 0.4, 0.4, 0.0, 20.0, 20_000.0,
    ];

    pub fn new() -> Self {
        let mut rv = Self {
            sr: 48_000.0,
            set: Self::DEFAULTS,
            pace: Pace::default(),
            classic: Classic::default(),
            network: Network::default(),
            mode: Mode::Classic,
            open: Glide::at(1.0),
            emptied: None,
            past: Default::default(),
            write: 0,
            fresh: 0,
            pre: 0,
            pre_was: 0,
            pre_fade: Glide::at(1.0),
            early: [(1, [0.0; 2]); 10],
            early_was: [(1, [0.0; 2]); 10],
            early_fade: Glide::at(1.0),
            early_due: false,
            mix: Glide::at(0.3),
            width: Glide::at(1.0),
            balance: [Glide::at(1.0); 2],
            times: [Glide::at(0.0); 4],
            rings: [Glide::at(0.0); 2],
            sway: Glide::at(0.0),
            cuts: [Cut::new(true, 20.0), Cut::new(false, 20_000.0)],
            empty: 0,
            watch: Watch::new(WIDTH),
            loudest: [0.0; 2],
            since: 0,
        };
        rv.build();
        rv
    }

    fn build(&mut self) {
        self.classic = Classic::new(self.sr);
        self.network = Network::new(self.sr);
        let room = (PRE + HALL.early[9] * 0.001 * size(1.0)) * self.sr;
        let n = (room as usize + 8).next_power_of_two();
        self.past = [vec![0.0; n], vec![0.0; n]];
        (self.write, self.fresh, self.empty) = (0, 0, 0);
        self.emptied = None;
        self.open = Glide::at(1.0);
        self.pre_fade.arrive();
        self.mode = Mode::at(self.get(Self::MODE));
        self.aim();
        self.lay(true);
    }

    fn get(&self, id: u32) -> f32 {
        self.set[id as usize]
    }

    fn settings(&self) -> Settings {
        Settings {
            mode: self.mode,
            ..Settings::read(|id| self.get(id))
        }
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        let get = |id: u32| self.set[id as usize];
        self.mix.go(get(Self::MIX), over);
        self.width.go(get(Self::WIDTH), over);
        let early = get(Self::EARLY);
        self.balance[0].go((2.0 * early).min(1.0), over);
        self.balance[1].go((2.0 - 2.0 * early).min(1.0), over);
        let held = (get(Self::FREEZE) >= 0.5) as u8 as f32;
        let damp = 1.0 - 0.92 * get(Self::DAMP);
        for (at, to) in
            self.times
                .iter_mut()
                .zip([get(Self::DECAY).ln(), get(Self::BASS), damp, held])
        {
            at.go(to, over);
        }
        // Freeverb scaling: feedback in ~[0.7, 0.98], damping in [0, 0.4].
        self.rings[0].go(get(Self::ROOM) * 0.28 + 0.7, over);
        self.rings[1].go(get(Self::DAMP) * 0.4, over);
        self.sway.go(get(Self::SWAY), over);
        self.cuts[0].go(get(Self::LOW_CUT), over);
        self.cuts[1].go(get(Self::HIGH_CUT), over);
        let pre = (get(Self::PRE_DELAY) * 0.001 * self.sr) as usize;
        if pre != self.pre && self.pre_fade.still() {
            (self.pre_was, self.pre) = (self.pre, pre);
            self.pre_fade = Glide::at(0.0);
            self.pre_fade.go(1.0, over);
        }
    }

    /// Lay the network and its first echoes out for how big it is.
    fn lay(&mut self, jump: bool) {
        let set = self.settings();
        self.network.lay(&set, jump);
        self.time();
        if jump {
            (self.network.keep, self.network.level) = (self.network.keep_to, self.network.level_to);
        }
        self.early_due = !jump && !self.early_fade.still();
        if self.early_due {
            return;
        }
        self.early_was = self.early;
        self.early_fade = Glide::at(0.0);
        self.early_fade
            .go(1.0, if jump { 0 } else { self.pace.over() });
        let walls = set.early();
        for (k, (at, level)) in walls.into_iter().enumerate() {
            // From one side and then the other, every other one turned over.
            let level = 0.5 * level * if k % 3 == 1 { -1.0 } else { 1.0 };
            let near = [level, level * 0.35];
            let sides = if k % 2 == 0 { near } else { [near[1], near[0]] };
            self.early[k] = ((at * self.sr) as usize, sides);
        }
    }

    /// Take the decay from where its knobs are now.
    fn time(&mut self) {
        let [decay, bass, high, held] = self.times.map(|g| g.now());
        let decay = decay.exp();
        self.network
            .time([decay * bass, decay, decay * high], ease(held));
    }

    /// Whether it is the old one and nothing else.
    fn is_plain(&self) -> bool {
        self.mode == Mode::Classic
            && self.get(Self::MODE) < 0.5
            && self.open.still()
            && self.emptied.is_none()
            && self.pre == 0
            && self.pre_fade.still()
            && self.times[3].still()
            && self.times[3].now() == 0.0
            && [&self.mix, &self.width]
                .into_iter()
                .chain(&self.rings)
                .all(Glide::still)
            && self.cuts.iter().all(Cut::is_open)
    }

    /// Whether nothing is on its way anywhere.
    fn is_still(&self) -> bool {
        // What the mode that sounds has no use for stays where it is.
        let classic = self.mode == Mode::Classic;
        let own: &[Glide] = if classic { &self.rings } else { &self.times };
        let rest = [&self.sway, &self.early_fade];
        let network = classic
            || (rest.into_iter().chain(&self.balance)).all(Glide::still)
                && self.network.at == self.network.to
                && !self.early_due;
        network
            && self.mode == Mode::at(self.get(Self::MODE))
            && self.emptied.is_none()
            && [&self.mix, &self.width, &self.open, &self.pre_fade]
                .into_iter()
                .chain(own)
                .chain([&self.times[3]])
                .all(Glide::still)
            && self.cuts.iter().all(Cut::is_still)
    }

    /// Whether there is nothing left in it, and with nothing going in there
    /// will be nothing.
    fn is_empty(&self) -> bool {
        let kept = self.past[0].len();
        self.empty > kept + self.network.longest()
            // Not while what goes in is still being kept softly.
            && (self.is_plain() || self.fresh + 1 == kept)
            && self.is_still()
    }

    /// Silence for as long as this, which is all there is in it.
    fn rest(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.mode != Mode::Classic {
            let depth = self.sway.now() * (1.0 - self.times[3].now());
            self.network.wander(l.len() as f32, depth);
            self.network.wait(l.len());
            self.network.arrive(depth);
        }
        l.fill(0.0);
        r.fill(0.0);
    }

    /// And whether anything came of it. So does the other.
    fn run_plain(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        let mut any = 0;
        let [feedback, damp] = self.rings.map(|g| g.now());
        let (mix, width) = (self.mix.now(), self.width.now());
        let input_gain = 0.015;
        let wet1 = mix * (width * 0.5 + 0.5);
        let wet2 = mix * ((1.0 - width) * 0.5);
        let dry = 1.0 - mix;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let [wl, wr] = self.classic.step((*l + *r) * input_gain, feedback, damp);
            any |= wl.to_bits() | wr.to_bits();
            *l = *l * dry + wl * wet1 + wr * wet2;
            *r = *r * dry + wr * wet1 + wl * wet2;
        }
        self.fresh = 0;
        any << 1 != 0
    }

    /// Go over to another mode: down to silence, the memory emptied a stretch
    /// at a time, and up again.
    fn change_over(&mut self) {
        /// How much one call empties: little enough to be nothing.
        const STRETCH: usize = 1 << 13;
        let to = Mode::at(self.get(Self::MODE));
        if let Some(done) = self.emptied {
            let mut left = STRETCH;
            let mut seen = 0;
            let mut empty = |buf: &mut [f32]| {
                let from = done.saturating_sub(seen).min(buf.len());
                let until = (from + left).min(buf.len());
                buf[from..until].fill(0.0);
                left -= until - from;
                seen += buf.len();
            };
            match self.mode {
                Mode::Classic => {
                    for s in 0..2 {
                        self.classic.combs[s].iter_mut().for_each(|c| {
                            c.store = 0.0;
                            empty(&mut c.buf);
                        });
                        self.classic.aps[s]
                            .iter_mut()
                            .for_each(|a| empty(&mut a.buf));
                    }
                }
                _ => {
                    for lines in self
                        .network
                        .smear
                        .iter_mut()
                        .chain([&mut self.network.lines])
                    {
                        empty(lines.buf.as_flattened_mut());
                    }
                    (self.network.low, self.network.high) = ([0.0; 8], [0.0; 8]);
                }
            }
            self.emptied = match done + STRETCH < seen {
                true => Some(done + STRETCH),
                false => {
                    self.open.go(1.0, self.pace.over());
                    None
                }
            };
        } else if to != self.mode {
            let over = self.pace.over();
            self.open.go(0.0, over);
            if self.open.now() == 0.0 {
                self.mode = to;
                self.lay(true);
                self.emptied = Some(0);
                if over == 0 {
                    // Before the first block there is nothing in it.
                    self.emptied = None;
                    self.open = Glide::at(1.0);
                }
            }
        }
    }

    fn run_full(&mut self, l: &mut [f32], r: &mut [f32]) -> bool {
        let mut any = 0;
        let mask = self.past[0].len() - 1;
        let classic = self.mode == Mode::Classic;
        let silent = self.emptied.is_some();
        // From the very first block it is not softened: nothing came before.
        let rise = self.pace.over() as f32;
        let walls = self.balance[0].now() > 0.0 || !self.balance[0].still();
        if self.early_due && self.early_fade.still() {
            self.lay(false);
        }
        // Not for a network that is not sounding.
        if !classic {
            let sliding = self.network.at != self.network.to;
            if sliding || self.times.iter().any(|g| !g.still()) {
                self.times.iter_mut().for_each(|g| {
                    g.skip(l.len() as u32);
                });
                self.time();
            }
            let depth = self.sway.skip(l.len() as u32) * (1.0 - self.times[3].now());
            self.network.wander(l.len() as f32, depth);
        }
        for i in 0..l.len() {
            let dry = [l[i], r[i]];
            let w = self.write;
            self.write = w.wrapping_add(1);
            // What went in before anybody kept it is silence, and what comes
            // after that begins softly.
            let soft = match (self.fresh as f32) < rise {
                true => ease(self.fresh as f32 / rise),
                false => 1.0,
            };
            self.past[0][w & mask] = dry[0] * soft;
            self.past[1][w & mask] = dry[1] * soft;
            self.fresh = (self.fresh + 1).min(mask);
            let fresh = self.fresh;
            let past = &self.past;
            let before = |s: usize, d: usize| match d {
                0 => dry[s],
                d if d < fresh => past[s][w.wrapping_sub(d) & mask],
                _ => 0.0,
            };
            let mut x = [before(0, self.pre), before(1, self.pre)];
            if !self.pre_fade.still() {
                let f = ease(self.pre_fade.next());
                x = [0, 1].map(|s| {
                    let was = before(s, self.pre_was);
                    was + (x[s] - was) * f
                });
            }

            // Opening, it is let in as it is let out: a sound that began in the
            // middle of a wave would ring in it as a click.
            let open = ease(self.open.next());
            x = x.map(|x| x * open);
            let mut wet = [0.0; 2];
            if !silent && classic {
                let held = self.times[3].next();
                let [feedback, damp] = self.rings.each_mut().map(Glide::next);
                let input = (x[0] + x[1]) * 0.015 * (1.0 - held);
                wet = self.classic.step(
                    input,
                    feedback + (1.0 - feedback) * held,
                    damp * (1.0 - held),
                );
            } else if !silent {
                let held = self.times[3].now();
                let late = self.balance[1].next();
                wet = self
                    .network
                    .step(x.map(|x| x * (1.0 - held)))
                    .map(|x| x * late);
                let near = self.balance[0].next();
                if walls {
                    let off = |walls: &Walls| {
                        let mut first = [0.0; 2];
                        for &(at, [a, b]) in walls {
                            let d = self.pre + at;
                            let (l, r) = (before(0, d), before(1, d));
                            first[0] += l * a + r * b * 0.3;
                            first[1] += r * b + l * a * 0.3;
                        }
                        first
                    };
                    let mut first = off(&self.early);
                    if !self.early_fade.still() {
                        let f = ease(self.early_fade.next());
                        let was = off(&self.early_was);
                        first = [0, 1].map(|s| was[s] + (first[s] - was[s]) * f);
                    }
                    wet = [wet[0] + first[0] * near, wet[1] + first[1] * near];
                }
            }
            any |= wet[0].to_bits() | wet[1].to_bits();
            for cut in &mut self.cuts {
                wet = cut.step(wet);
            }
            any |= wet[0].to_bits() | wet[1].to_bits();
            let (mix, width) = (self.mix.next(), self.width.next());
            let wet1 = mix * (width * 0.5 + 0.5) * open;
            let wet2 = mix * ((1.0 - width) * 0.5) * open;
            let keep = 1.0 - mix;
            l[i] = dry[0] * keep + wet[0] * wet1 + wet[1] * wet2;
            r[i] = dry[1] * keep + wet[1] * wet1 + wet[0] * wet2;
            let loud = wet[0].abs().max(wet[1].abs());
            self.loudest[1] = self.loudest[1].max(loud);
        }
        if !classic {
            let depth = self.sway.now() * (1.0 - self.times[3].now());
            self.network.arrive(depth);
        }
        any << 1 != 0
    }
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Reverb {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Reverb"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(1.0);
        self.pace.prepare(self.sr);
        self.cuts.iter_mut().for_each(|c| c.prepare(self.sr));
        self.build();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let told = self.watch.on();
        // The old one has nothing to look at on the way.
        let every = if self.is_plain() { n.max(1) } else { EVERY };
        for (l, r) in l[..n].chunks_mut(every).zip(r[..n].chunks_mut(every)) {
            if told {
                let most = |m: f32, x: &f32| m.max(x.abs());
                let m = l.iter().fold(self.loudest[0], most);
                self.loudest[0] = r.iter().fold(m, most);
            }
            let silent = is_silent(l) && is_silent(r);
            if silent && self.is_empty() {
                self.rest(l, r);
                continue;
            }
            let any = match self.is_plain() {
                true => self.run_plain(l, r),
                false => {
                    self.change_over();
                    self.run_full(l, r)
                }
            };
            self.empty = match silent && !any {
                true => self.empty.saturating_add(l.len()),
                false => 0,
            };
        }
        self.pace.begun();
        if told {
            self.since += n;
            if self.since as f32 >= self.sr / 90.0 {
                self.watch.tell(&self.loudest);
                (self.loudest, self.since) = ([0.0; 2], 0);
            }
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        let v = |id: u32| self.get(id);
        vec![
            ParamInfo::new(Self::ROOM, "room", 0.0, 1.0, v(Self::ROOM)),
            ParamInfo::new(Self::DAMP, "damping", 0.0, 1.0, v(Self::DAMP)),
            ParamInfo::new(Self::WIDTH, "width", 0.0, 1.0, v(Self::WIDTH)),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, v(Self::MIX)).with_default(0.3),
            ParamInfo::choice(Self::MODE, "mode", &Mode::NAMES, v(Self::MODE)),
            ParamInfo::new(
                Self::PRE_DELAY,
                "pre-delay ms",
                0.0,
                250.0,
                v(Self::PRE_DELAY),
            ),
            ParamInfo::new(Self::DECAY, "decay", 0.1, 20.0, v(Self::DECAY)).log(),
            ParamInfo::new(Self::BASS, "bass decay", 0.25, 2.5, v(Self::BASS)).log(),
            ParamInfo::new(Self::EARLY, "early", 0.0, 1.0, v(Self::EARLY)),
            ParamInfo::new(Self::SWAY, "sway", 0.0, 1.0, v(Self::SWAY)),
            ParamInfo::choice(Self::FREEZE, "freeze", &["Off", "On"], v(Self::FREEZE)),
            ParamInfo::new(Self::LOW_CUT, "low cut", 20.0, 1_000.0, v(Self::LOW_CUT)).log(),
            ParamInfo::new(
                Self::HIGH_CUT,
                "high cut",
                500.0,
                20_000.0,
                v(Self::HIGH_CUT),
            )
            .log(),
        ]
    }
    lands_as_it_did!(Self::MIX);
    fn turn(&mut self, id: u32, value: f32) {
        let (min, max) = match id {
            Self::MODE => (0.0, 3.0),
            Self::PRE_DELAY => (0.0, 1_000.0 * PRE),
            Self::DECAY => (0.1, 20.0),
            Self::BASS => (0.25, 2.5),
            Self::LOW_CUT => (20.0, 1_000.0),
            Self::HIGH_CUT => (500.0, 20_000.0),
            _ => (0.0, 1.0),
        };
        let Some(set) = self.set.get_mut(id as usize) else {
            return;
        };
        let value = value.clamp(min, max);
        if *set == value {
            return;
        }
        *set = value;
        self.aim();
        if self.pace.over() == 0 {
            self.mode = Mode::at(self.get(Self::MODE));
            self.lay(true);
        } else if id == Self::ROOM {
            self.lay(false);
        }
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_is_empty_rests_and_is_not_heard_to() {
        // By mode, with everything else in use, and with nothing in use.
        for mode in [-1.0, 0.0, 1.0, 2.0, 3.0] {
            let make = || {
                let mut rv = Reverb::new();
                rv.set_param(Reverb::ROOM, 0.3);
                if mode >= 0.0 {
                    let sets = [
                        (Reverb::MODE, mode),
                        (Reverb::DECAY, 0.2),
                        (Reverb::PRE_DELAY, 40.0),
                        (Reverb::SWAY, 0.8),
                        (Reverb::LOW_CUT, 150.0),
                        (Reverb::HIGH_CUT, 6_000.0),
                    ];
                    sets.into_iter().for_each(|(id, v)| rv.set_param(id, v));
                }
                rv.prepare(48_000.0, 512);
                rv
            };
            let of = format!("mode {mode}");
            resting_is_not_heard(&of, make, 14, |rv| rv.empty = 0, Reverb::is_empty);
        }
    }
}
