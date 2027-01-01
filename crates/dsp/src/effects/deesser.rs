//! **The de-esser**: what is sharp in a voice turned down for as long as it is sharp.
//!
//! An "s" is not loud, it is *high*: nearly all of it is over some 5 kHz, where a vowel
//! has next to nothing. So it does not go by a level, which would have to be set again
//! for every line that is sung softer. It goes by how much there is over the split
//! beside how much there is under it, and a soft "s" is found as a loud one is.
//!
//! What is turned down is a [`shelf`] from the split up, which is not there at all, to the
//! bit, while nothing is turned.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use super::common::{Glide, Pace};
use super::level::lin;

mod presets;
pub use presets::presets;

/// Readings a second told to whoever is watching.
pub const READINGS: f32 = 250.0;
/// What is in one, in order: how much higher the high is than the low, the most there
/// was of it; the loudest sample; and how far it is turned down. All in dB.
pub const WIDTH: usize = 3;
/// The quietest level told and the least of the high beside the low, in dB.
pub const FLOOR: f32 = -90.0;
pub const DULL: f32 = -60.0;

/// The most that is taken, in dB.
pub const MOST: f32 = 24.0;
/// How far over where it begins it is turned down by half of what it goes over by, and
/// a decibel for each past that.
const KNEE: f32 = 6.0;
/// Where the middle of the shelf is beside the split, by which it is to be most of the way
/// down.
const UNDER: f32 = 0.75;
/// Under this it is a room that is heard, and not a voice.
const SILENT: f32 = -66.0;
/// Samples between one look and the next.
const STEP: usize = 8;
/// How long the levels are listened to for, and how fast it is turned down, in seconds.
const EAR: f32 = 0.003;
const ATTACK: f32 = 0.001;

pub fn make() -> Box<dyn Plugin> {
    Box::new(DeEsser::new())
}

/// How much of it is held back at the frequency itself: as sharp as it gets with no bump.
const K: f32 = std::f32::consts::SQRT_2;

/// What one filter remembers of the two sides, and how high it is set.
#[derive(Clone, Copy, Default)]
struct Two {
    tan: f32,
    s: [[f32; 2]; 2],
}

impl Two {
    fn tune(&mut self, hz: f32, sr: f32) {
        self.tan = (std::f32::consts::PI * (hz / sr).min(0.47)).tan();
    }

    /// What is in the middle of `x` and what is low, of each side, `up` times as high as
    /// it is set.
    #[inline(always)]
    fn step(&mut self, x: [f32; 2], up: f32) -> [[f32; 2]; 2] {
        let g = self.tan * up;
        let a = 1.0 / (1.0 + g * (g + K));
        let mut out = [[0.0; 2]; 2];
        for (side, s) in self.s.iter_mut().enumerate() {
            let band = a * (s[0] + g * (x[side] - s[1]));
            let low = s[1] + g * band;
            *s = [2.0 * band - s[0], 2.0 * low - s[1]];
            (out[0][side], out[1][side]) = (band, low);
        }
        out
    }

    fn left(&self) -> f32 {
        self.s.iter().flatten().fold(0.0, |m, x| m.max(x.abs()))
    }
}

/// A shelf that turns what is high by `a` times `a`: what of the sound itself, of its
/// middle and of its low goes into it. With nothing turned that is the sound and nothing
/// else.
fn shelf(a: f32) -> [f32; 3] {
    [a * a, K * (1.0 - a) * a, 1.0 - a * a]
}

pub struct DeEsser {
    sr: f32,
    split_hz: f32,
    /// How sharp is too sharp, in dB of the high over the low.
    from_db: f32,
    most_db: f32,
    release_ms: f32,
    whole: bool,
    listen: bool,

    pace: Pace,
    split: Glide,
    /// How much of what is turned is all of it and not what is high, and how much of
    /// what is heard is what was taken.
    all: Glide,
    taken: Glide,

    shelf: Two,
    /// What it listens to.
    ear: Two,
    /// The energy over and under the split.
    energy: [f32; 2],
    /// What has come together of it since the last look.
    sum: [f32; 2],
    done: usize,
    turned_db: f32,
    /// What the shelf is made of now, and what each of it moves by in a sample; and the
    /// square root of how far all of it is turned, by which the shelf moves up.
    mix: [f32; 3],
    by: [f32; 3],
    root: f32,
    asleep: bool,
    report: Report,
}

struct Report {
    watch: Arc<Watch>,
    on: bool,
    every: usize,
    looks: usize,
    told: [f32; WIDTH],
}

const NOTHING: [f32; WIDTH] = [DULL, FLOOR, 0.0];

fn db_of_energy(x: f32) -> f32 {
    10.0 * (x + 1e-12).log10()
}

impl DeEsser {
    pub const SPLIT: u32 = 0;
    pub const FROM: u32 = 1;
    pub const MOST: u32 = 2;
    pub const RELEASE: u32 = 3;
    pub const TURNS: u32 = 4;
    pub const LISTEN: u32 = 5;

    pub fn new() -> Self {
        let mut out = Self {
            sr: 48_000.0,
            split_hz: 5_500.0,
            from_db: -6.0,
            most_db: 8.0,
            release_ms: 40.0,
            whole: false,
            listen: false,
            pace: Pace::default(),
            split: Glide::at(0.0),
            all: Glide::at(0.0),
            taken: Glide::at(0.0),
            shelf: Two::default(),
            ear: Two::default(),
            energy: [0.0; 2],
            sum: [0.0; 2],
            done: 0,
            turned_db: 0.0,
            mix: shelf(1.0),
            by: [0.0; 3],
            root: 1.0,
            asleep: true,
            report: Report {
                watch: Watch::new(WIDTH),
                on: false,
                every: 24,
                looks: 0,
                told: NOTHING,
            },
        };
        out.aim();
        out.tune();
        out
    }

    fn aim(&mut self) {
        let over = if self.asleep { 0 } else { self.pace.over() };
        self.split.go(self.split_hz.ln(), over);
        self.all.go(f32::from(self.whole), over);
        self.taken.go(f32::from(self.listen), over);
        if over == 0 {
            self.tune();
        }
    }

    fn tune(&mut self) {
        let hz = self.split.now().exp();
        self.shelf.tune(hz * UNDER, self.sr);
        self.ear.tune(hz, self.sr);
    }

    /// How far to turn what is `sharp` dB higher than it is low.
    fn wanted(&self, sharp: f32) -> f32 {
        let over = sharp - self.from_db;
        let soft = match over {
            o if o <= 0.0 => 0.0,
            o if o < KNEE => o * o / (2.0 * KNEE),
            o => o - KNEE / 2.0,
        };
        soft.min(self.most_db)
    }

    /// What the last few samples came to, and how far to have turned by the end of the
    /// next few.
    fn look(&mut self) {
        if !self.split.still() {
            self.split.skip(STEP as u32);
            self.tune();
        }
        let fall = (-(STEP as f32) / (EAR * self.sr)).exp();
        for (e, sum) in self.energy.iter_mut().zip(&mut self.sum) {
            *e = *e * fall + (1.0 - fall) * std::mem::take(sum) / STEP as f32;
        }
        let [high, low] = self.energy.map(db_of_energy);
        let heard = high.max(low) > SILENT;
        let sharp = if heard { (high - low).max(DULL) } else { DULL };
        let to = self.wanted(sharp);
        let time = if to > self.turned_db { ATTACK } else { self.release_ms / 1_000.0 };
        let near = 1.0 - (-(STEP as f32) / (time * self.sr)).exp();
        self.turned_db += (to - self.turned_db) * near;
        if self.turned_db < 1e-3 && to == 0.0 {
            self.turned_db = 0.0;
        }
        // Where the last few samples were to end, without what was rounded off.
        self.mix = shelf(self.root);
        self.root = if self.turned_db == 0.0 { 1.0 } else { lin(-self.turned_db / 2.0) };
        let to = shelf(self.root);
        self.by = [0, 1, 2].map(|k| (to[k] - self.mix[k]) / STEP as f32);
        if self.report.on {
            let told = &mut self.report.told;
            told[0] = told[0].max(sharp);
            told[2] = told[2].max(self.turned_db);
            self.report.looks += 1;
            if self.report.looks >= self.report.every {
                told[1] = told[1].max(FLOOR);
                self.report.watch.tell(&self.report.told);
                (self.report.looks, self.report.told) = (0, NOTHING);
            }
        }
    }

    fn sleep(&mut self) {
        self.shelf.s = Default::default();
        self.ear.s = Default::default();
        (self.energy, self.sum) = ([0.0; 2], [0.0; 2]);
        (self.turned_db, self.root) = (0.0, 1.0);
        (self.mix, self.by) = (shelf(1.0), [0.0; 3]);
        self.asleep = true;
        for glide in [&mut self.split, &mut self.all, &mut self.taken] {
            glide.arrive();
        }
        self.tune();
    }
}

impl Default for DeEsser {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for DeEsser {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "De-esser"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(8_000.0);
        self.pace.prepare(self.sr);
        self.done = 0;
        self.sleep();
        self.report.every = ((self.sr / READINGS) as usize / STEP).max(1);
        (self.report.looks, self.report.told) = (0, NOTHING);
        self.aim();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        self.report.on = self.report.watch.on();
        let mut loud = 0.0f32;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let x = [*l, *r].map(|x| if x.abs() < 1e9 { x } else { 0.0 });
            let most = x[0].abs().max(x[1].abs());
            loud = loud.max(most);
            if self.asleep && most > 0.0 {
                self.asleep = false;
            }
            if !self.asleep {
                let [band, low] = self.ear.step(x, 1.0);
                for side in 0..2 {
                    let high = x[side] - K * band[side] - low[side];
                    self.sum[0] += high * high;
                    self.sum[1] += low[side] * low[side];
                }
                let [band, low] = self.shelf.step(x, self.root.sqrt());
                let (all, taken) = (self.all.next(), self.taken.next());
                for (m, by) in self.mix.iter_mut().zip(self.by) {
                    *m += by;
                }
                let [m0, m1, m2] = self.mix;
                let out = [0, 1].map(|s| {
                    let shelved = m0 * x[s] + m1 * band[s] + m2 * low[s];
                    let kept = shelved + (m0 * x[s] - shelved) * all;
                    kept + (x[s] - 2.0 * kept) * taken
                });
                (*l, *r) = (out[0], out[1]);
            }
            self.done += 1;
            if self.done == STEP {
                self.done = 0;
                if self.report.on && loud > 0.0 {
                    let db = 20.0 * loud.log10();
                    self.report.told[1] = self.report.told[1].max(db);
                }
                let quiet = std::mem::take(&mut loud) == 0.0;
                self.look();
                let left = self.ear.left().max(self.shelf.left());
                if quiet && !self.asleep && left < 1e-8 && self.turned_db == 0.0 {
                    self.sleep();
                }
            }
        }
        self.pace.begun();
    }

    fn params(&self) -> Vec<ParamInfo> {
        let rest = Self::new();
        let new = |id, name: &str, min, max, value, default| ParamInfo::new(id, name, min, max, value).with_default(default);
        let of = |on: bool| f32::from(on);
        vec![
            new(Self::SPLIT, "from Hz", 2_000.0, 12_000.0, self.split_hz, rest.split_hz).log(),
            new(Self::FROM, "sharper than dB", -30.0, 20.0, self.from_db, rest.from_db),
            new(Self::MOST, "takes at most dB", 0.0, MOST, self.most_db, rest.most_db),
            new(Self::RELEASE, "lets go ms", 10.0, 300.0, self.release_ms, rest.release_ms).log(),
            ParamInfo::choice(Self::TURNS, "turns down", &["What is high", "All of it"], of(self.whole)).with_default(0.0),
            ParamInfo::choice(Self::LISTEN, "hear", &["The voice", "What is taken"], of(self.listen)).with_default(0.0),
        ]
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        match id {
            Self::SPLIT => self.split_hz = value.clamp(2_000.0, 12_000.0),
            Self::FROM => self.from_db = value.clamp(-30.0, 20.0),
            Self::MOST => self.most_db = value.clamp(0.0, MOST),
            Self::RELEASE => self.release_ms = value.clamp(10.0, 300.0),
            Self::TURNS => self.whole = value >= 0.5,
            Self::LISTEN => self.listen = value >= 0.5,
            _ => return,
        }
        self.aim();
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.report.watch))
    }
}
