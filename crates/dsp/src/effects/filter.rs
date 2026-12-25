//! **The filter**, which moves: by hand, with how loud the sound is, and round
//! and round in time with the song. And the plain low pass it grew out of,
//! which old projects still have.
//!
//! Standing still, with nothing but what it always had, it is the biquad it
//! always was, to the last bit. Moving, the same response is made by two
//! integrators instead, which stay calm while their tuning changes under them;
//! going from one to the other, each is handed what the other remembers.

use std::f64::consts::PI;
use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, SongPosition, Watch, MAX_BLOCK};

use super::common::*;
use super::lfo::{round_beats, round_names, Round, Shape};

/// What it does to the sound, in the order of its first parameter.
pub const MODES: [&str; 7] = [
    "Low Pass",
    "High Pass",
    "Band Pass",
    "Notch",
    "Low Shelf",
    "High Shelf",
    "Peak",
];

/// Numbers in a reading: where each side is tuned, in Hz, and how far the
/// envelope is open, from 0 to 1.
pub const WIDTH: usize = 3;

/// How often the tuning is worked out again, in samples.
const EVERY: usize = 16;

/// A two-pole filter as two integrators have it: how it is tuned, how much it
/// is held back, and how much of the sound, the band and the bottom is heard.
#[derive(Clone, Copy, Debug)]
struct Tuning {
    g: f64,
    k: f64,
    m: [f64; 3],
}

impl Tuning {
    /// The very response [`biquad_coeffs`] has.
    fn of(mode: FilterMode, rate: f64, hz: f64, q: f64, db: f64) -> Self {
        let g = (PI * (hz / rate).clamp(1e-5, 0.49)).tan();
        let k = 1.0 / q.max(1e-3);
        let a = 10f64.powf(db / 40.0);
        let (g, k, m) = match mode {
            FilterMode::LowPass => (g, k, [0.0, 0.0, 1.0]),
            FilterMode::HighPass => (g, k, [1.0, -k, -1.0]),
            FilterMode::BandPass => (g, k, [0.0, k, 0.0]),
            FilterMode::Notch => (g, k, [1.0, -k, 0.0]),
            FilterMode::Peak => (g, k / a, [1.0, k / a * (a * a - 1.0), 0.0]),
            FilterMode::LowShelf => (g / a.sqrt(), k, [1.0, k * (a - 1.0), a * a - 1.0]),
            FilterMode::HighShelf => (g * a.sqrt(), k, [a * a, k * (1.0 - a) * a, 1.0 - a * a]),
        };
        Self { g, k, m }
    }

    fn lerp(self, to: Self, f: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * f;
        Self {
            g: mix(self.g, to.g),
            k: mix(self.k, to.k),
            m: [0, 1, 2].map(|i| mix(self.m[i], to.m[i])),
        }
    }

    /// As the audio wants it.
    fn run(&self) -> Run {
        let a1 = 1.0 / (1.0 + self.g * (self.g + self.k));
        let a2 = self.g * a1;
        Run([a1, a2, self.g * a2, self.m[0], self.m[1], self.m[2]].map(|x| x as f32))
    }

    /// The level at `hz`, as a factor.
    fn at(&self, hz: f64, rate: f64) -> f64 {
        let w = (PI * (hz / rate).clamp(0.0, 0.4999)).tan() / self.g;
        let [m0, m1, m2] = self.m;
        let (re, im) = (1.0 - w * w, self.k * w);
        let (a, b) = (m0 * re + m2, m0 * im + m1 * w);
        ((a * a + b * b) / (re * re + im * im)).sqrt()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Run([f32; 6]);

/// The two integrators.
#[derive(Clone, Copy, Debug, Default)]
struct Pole {
    a: f32,
    b: f32,
}

impl Pole {
    #[inline]
    fn step(&mut self, c: &[f32; 6], x: f32) -> f32 {
        let [a1, a2, a3, m0, m1, m2] = *c;
        let v3 = x - self.b;
        let v1 = a1 * self.a + a2 * v3;
        let v2 = self.b + a2 * self.a + a3 * v3;
        self.a = fd(2.0 * v1 - self.a);
        self.b = fd(2.0 * v2 - self.b);
        m0 * x + m1 * v1 + m2 * v2
    }

    /// What it must remember to go on just as a biquad that remembers `was`
    /// would: the two are the same filter, so the next two samples of silence
    /// settle it.
    fn after(was: &BiquadState, c: &[f32; 5], t: &Tuning) -> Self {
        let c = c.map(f64::from);
        let [x1, x2, y1, y2] = [was.x1, was.x2, was.y1, was.y2].map(f64::from);
        let first = c[1] * x1 + c[2] * x2 - c[3] * y1 - c[4] * y2;
        let second = c[2] * x1 - c[3] * first - c[4] * y1;
        // What one of each integrator comes to over the same two samples.
        let a1 = 1.0 / (1.0 + t.g * (t.g + t.k));
        let (a2, a3) = (t.g * a1, t.g * t.g * a1);
        let quiet = |mut a: f64, mut b: f64| {
            [0; 2].map(|_| {
                let v1 = a1 * a - a2 * b;
                let v2 = b + a2 * a - a3 * b;
                (a, b) = (2.0 * v1 - a, 2.0 * v2 - b);
                t.m[1] * v1 + t.m[2] * v2
            })
        };
        let ([p, r], [q, s]) = (quiet(1.0, 0.0), quiet(0.0, 1.0));
        let det = p * s - q * r;
        if det.abs() < 1e-14 {
            return Self::default();
        }
        Self {
            a: ((first * s - q * second) / det) as f32,
            b: ((p * second - first * r) / det) as f32,
        }
    }
}

/// What a filter is set to, for a picture of it.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub mode: u32,
    pub hz: f32,
    pub q: f32,
    pub db: f32,
    /// 24 dB an octave and not 12.
    pub steep: bool,
}

impl Settings {
    pub fn read(value: impl Fn(u32) -> f32) -> Self {
        Self {
            mode: value(Filter::MODE) as u32,
            hz: value(Filter::CUTOFF),
            q: value(Filter::Q),
            db: value(Filter::GAIN),
            steep: value(Filter::SLOPE) >= 0.5,
        }
    }

    /// Whether the slope means anything to this mode.
    pub fn has_slope(&self) -> bool {
        self.mode < 3
    }

    /// Whether the gain does.
    pub fn has_gain(&self) -> bool {
        self.mode > 3
    }

    /// What it does to each of `at`, in dB, tuned to `tuned` Hz.
    pub fn response<'a>(
        &self,
        tuned: f32,
        rate: f32,
        at: impl Iterator<Item = f32> + 'a,
    ) -> impl Iterator<Item = f32> + 'a {
        let stages = self.stages(f64::from(rate), f64::from(tuned));
        let twice = self.steep && self.has_slope();
        at.map(move |hz| {
            let level = |t: &Tuning| t.at(f64::from(hz), f64::from(rate));
            let mut all = level(&stages[0]);
            if twice {
                all *= level(&stages[1]);
            }
            20.0 * all.max(1e-9).log10() as f32
        })
    }

    /// The first filter, and the second that only a steep one has.
    fn stages(&self, rate: f64, hz: f64) -> [Tuning; 2] {
        let mode = FilterMode::from_index(self.mode);
        let (q, db) = (f64::from(self.q), f64::from(self.db));
        // The two poles of a level fourth-order one, with all the ringing in
        // the second.
        let (near, far) = match self.steep && self.mode < 2 {
            true => (0.541_196_1, 1.306_563 * q * std::f64::consts::SQRT_2),
            false => (q, q),
        };
        [near, far].map(|q| Tuning::of(mode, rate, hz, q, db))
    }
}

/// The whole of the moving part, which both filters here share.
struct Moving {
    sr: f32,
    /// The natural logarithm of where it is tuned, so that it moves as it is
    /// heard to.
    hz: Glide,
    q: Glide,
    db: Glide,
    mode: u32,
    mode_was: u32,
    mode_fade: Glide,
    steep: Glide,
    /// How much of the second filter is heard.
    fourth: f32,
    poles: [[Pole; 2]; 2],
    /// Where the tuning has got to: each side's, for each of the two.
    now: [[Run; 2]; 2],
    /// What went in and came out last, for a biquad to go on from.
    last: [BiquadState; 2],
    /// How many samples it has stood still.
    rest: u32,
    running: bool,
}

impl Moving {
    fn new(hz: f32, q: f32) -> Self {
        Self {
            sr: 48_000.0,
            hz: Glide::at(hz.ln()),
            q: Glide::at(q),
            db: Glide::at(0.0),
            mode: 0,
            mode_was: 0,
            mode_fade: Glide::at(1.0),
            steep: Glide::at(0.0),
            fourth: 0.0,
            poles: Default::default(),
            now: Default::default(),
            last: Default::default(),
            rest: 0,
            running: false,
        }
    }

    /// Nothing heard yet, and everything where it is to be.
    fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.running = false;
        let all = [
            &mut self.hz,
            &mut self.q,
            &mut self.db,
            &mut self.mode_fade,
            &mut self.steep,
        ];
        all.into_iter().for_each(Glide::arrive);
    }

    fn still(&self) -> bool {
        let all = [&self.hz, &self.q, &self.db, &self.mode_fade, &self.steep];
        all.iter().all(|g| g.still())
    }

    /// Whether a biquad can go on from here.
    fn rested(&self) -> bool {
        self.still() && self.steep.now() == 0.0 && (!self.running || self.rest > 2)
    }

    fn mode(&mut self, mode: u32, over: u32) {
        if mode != self.mode {
            self.mode_was = self.mode;
            self.mode = mode;
            self.mode_fade = Glide::at(0.0);
            self.mode_fade.go(1.0, over);
        }
    }

    /// Both filters tuned `off` octaves from where the knob is.
    fn tunings(&self, off: f32) -> [Tuning; 2] {
        let hz = (self.hz.now() + off * std::f32::consts::LN_2).exp();
        let steep = f64::from(self.steep.now());
        let of = |mode: u32| {
            let set = Settings {
                mode,
                hz,
                q: self.q.now(),
                db: self.db.now(),
                steep: false,
            };
            let (rate, hz) = (f64::from(self.sr), f64::from(hz.clamp(20.0, 20_000.0)));
            let plain = set.stages(rate, hz);
            match steep > 0.0 {
                true => {
                    let full = Settings { steep: true, ..set }.stages(rate, hz);
                    [0, 1].map(|k| plain[k].lerp(full[k], steep))
                }
                false => plain,
            }
        };
        let is = of(self.mode);
        match self.mode_fade.now() {
            f if f < 1.0 => {
                let was = of(self.mode_was);
                [0, 1].map(|k| was[k].lerp(is[k], f64::from(f)))
            }
            _ => is,
        }
    }

    /// Take over from a biquad with these coefficients.
    fn begin(&mut self, c: &[f32; 5], was: [BiquadState; 2]) {
        let [near, far] = self.tunings(0.0);
        self.now = [[near.run(); 2], [far.run(); 2]];
        self.poles = [was.map(|w| Pole::after(&w, c, &near)), Default::default()];
        self.last = was;
        // Set before anything was played, it is there already.
        self.fourth = if self.mode < 3 { self.steep.now() } else { 0.0 };
        (self.running, self.rest) = (true, 0);
    }

    /// Up to [`EVERY`] samples, with each side tuned so many octaves away by
    /// the end of them.
    fn run(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        off: [f32; 2],
        more: &mut impl FnMut([f32; 2]) -> [f32; 2],
    ) {
        let n = l.len();
        self.rest = match self.still() && off == [0.0; 2] {
            true => self.rest.saturating_add(n as u32),
            false => 0,
        };
        for g in [
            &mut self.hz,
            &mut self.q,
            &mut self.db,
            &mut self.mode_fade,
            &mut self.steep,
        ] {
            g.skip(n as u32);
        }
        let left = self.tunings(off[0]);
        let right = match off[0] == off[1] {
            true => left,
            false => self.tunings(off[1]),
        };
        let to = [0, 1].map(|k| [left[k].run(), right[k].run()]);
        let by = |from: &Run, to: &Run| {
            let mut by = [0.0f32; 6];
            for (i, by) in by.iter_mut().enumerate() {
                *by = (to.0[i] - from.0[i]) / n as f32;
            }
            by
        };
        let step = [0, 1].map(|k| [0, 1].map(|s| by(&self.now[k][s], &to[k][s])));
        // Only three of the modes are ever steep, and none is at once.
        let want = match self.mode < 3 {
            true => self.steep.now(),
            false => 0.0,
        };
        let more_by = (want - self.fourth) / n as f32;
        let second = want > 0.0 || self.fourth > 0.0;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let x = more([*l, *r]);
            let mut y = [0.0; 2];
            for s in 0..2 {
                let c = &mut self.now[0][s].0;
                for i in 0..6 {
                    c[i] += step[0][s][i];
                }
                y[s] = self.poles[0][s].step(c, x[s]);
                let last = &mut self.last[s];
                (last.x2, last.x1) = (last.x1, x[s]);
                (last.y2, last.y1) = (last.y1, fd(y[s]));
            }
            if second {
                self.fourth += more_by;
                for s in 0..2 {
                    let c = &mut self.now[1][s].0;
                    for i in 0..6 {
                        c[i] += step[1][s][i];
                    }
                    let twice = self.poles[1][s].step(c, y[s]);
                    y[s] += (twice - y[s]) * self.fourth;
                }
            }
            [*l, *r] = y;
        }
        self.fourth = want;
        if want == 0.0 {
            self.poles[1] = Default::default();
        }
        self.now = to;
    }
}

pub struct Filter {
    sr: f32,
    mode: u32,
    cutoff: f32,
    q: f32,
    gain_db: f32,
    bq: Biquad,
    c: [f32; 5],
    moving: Moving,
    pace: Pace,
    drive: Glide,
    soft: Soft,
    mix: Glide,
    /// Octaves the envelope opens it by, and how fast.
    follow: Glide,
    attack: f32,
    release: f32,
    env: f32,
    heard: Vec<f32>,
    keyed: usize,
    sweep: Glide,
    rate: f32,
    sync: bool,
    division: f32,
    shape: Shape,
    spread: Glide,
    round: Round,
    /// Where the sweep is on each side, rounded off: nothing jumps.
    swept: [f32; 2],
    watch: Arc<Watch>,
    since: u32,
    said: [f32; WIDTH],
}

impl Filter {
    pub const MODE: u32 = 0; // 0 LP, 1 HP, 2 BP, 3 notch, 4 low-shelf, 5 high-shelf, 6 peak
    pub const CUTOFF: u32 = 1;
    pub const Q: u32 = 2;
    pub const GAIN: u32 = 3;
    pub const SLOPE: u32 = 4;
    pub const DRIVE: u32 = 5;
    pub const FOLLOW: u32 = 6;
    pub const ATTACK: u32 = 7;
    pub const RELEASE: u32 = 8;
    pub const SWEEP: u32 = 9;
    pub const RATE: u32 = 10;
    pub const SYNC: u32 = 11;
    pub const DIVISION: u32 = 12;
    pub const SHAPE: u32 = 13;
    pub const SPREAD: u32 = 14;
    pub const MIX: u32 = 15;

    pub fn new() -> Self {
        let mut f = Self {
            sr: 48_000.0,
            mode: 0,
            cutoff: 1_000.0,
            q: 0.707,
            gain_db: 0.0,
            bq: Biquad::default(),
            c: [0.0; 5],
            moving: Moving::new(1_000.0, 0.707),
            pace: Pace::default(),
            drive: Glide::at(0.0),
            soft: Soft::default(),
            mix: Glide::at(1.0),
            follow: Glide::at(0.0),
            attack: 5.0,
            release: 150.0,
            env: 0.0,
            heard: Vec::new(),
            keyed: 0,
            sweep: Glide::at(0.0),
            rate: 1.0,
            sync: false,
            division: 8.0,
            shape: Shape::Sine,
            spread: Glide::at(0.0),
            round: Round::new(),
            swept: [0.0; 2],
            watch: Watch::new(WIDTH),
            since: 0,
            said: [1_000.0, 1_000.0, 0.0],
        };
        f.recompute();
        f
    }

    fn recompute(&mut self) {
        self.c = biquad_coeffs(
            FilterMode::from_index(self.mode),
            self.sr,
            self.cutoff,
            self.q,
            self.gain_db,
        );
        self.bq.set(self.c);
    }

    fn is_plain(&self) -> bool {
        let off = [&self.drive, &self.follow, &self.sweep];
        self.moving.rested()
            && off.iter().all(|g| g.still() && g.now() == 0.0)
            && self.mix.still()
            && self.mix.now() == 1.0
            && self.swept == [0.0; 2]
    }

    fn run_full(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.moving.running {
            self.moving.begin(&self.c, [self.bq.l, self.bq.r]);
        }
        let pole = |ms: f32| 1.0 - (-1_000.0 / (ms.max(0.05) * self.sr)).exp();
        let (rise, fall) = (pole(self.attack), pole(self.release));
        let calm = 1.0 - (-(EVERY as f32) / (0.002 * self.sr)).exp();
        let beats = self.sync.then(|| round_beats(self.division));
        let keyed = std::mem::take(&mut self.keyed);

        for (k, (l, r)) in l.chunks_mut(EVERY).zip(r.chunks_mut(EVERY)).enumerate() {
            let (at, n) = (k * EVERY, l.len());
            for i in 0..n {
                let x = match at + i < keyed {
                    true => self.heard[at + i].abs(),
                    false if keyed > 0 => 0.0,
                    false => l[i].abs().max(r[i].abs()),
                };
                let pole = if x > self.env { rise } else { fall };
                self.env = fd(self.env + (x - self.env) * pole);
            }
            let follow = self.follow.skip(n as u32);
            let opened = match follow != 0.0 {
                true => follow * open(self.env),
                false => 0.0,
            };
            let (sweep, spread) = (self.sweep.skip(n as u32), self.spread.skip(n as u32));
            let turns = self.round.next(at, n, beats, self.rate, self.sr);
            for (s, swept) in self.swept.iter_mut().enumerate() {
                let to = match sweep != 0.0 {
                    true => {
                        sweep
                            * self
                                .shape
                                .after(turns + f64::from(spread / 360.0 * s as f32))
                    }
                    false => 0.0,
                };
                *swept += (to - *swept) * calm;
                if to == 0.0 && swept.abs() < 1e-4 {
                    *swept = 0.0;
                }
            }
            let off = self.swept.map(|s| s + opened);

            let (drive, mix, soft) = (&mut self.drive, &mut self.mix, &mut self.soft);
            let driven = drive.now() > 0.0 || !drive.still();
            let mut dry = [[0.0f32; EVERY]; 2];
            let mixed = mix.now() < 1.0 || !mix.still();
            if mixed {
                dry[0][..n].copy_from_slice(l);
                dry[1][..n].copy_from_slice(r);
            }
            let mut g = db2lin(drive.now());
            self.moving.run(l, r, off, &mut |x| {
                if !driven {
                    return x;
                }
                let turned = !drive.still();
                let db = drive.next();
                if turned {
                    g = db2lin(db);
                }
                // Half of what it would be louder by is let through, and the
                // first of the knob is it coming in.
                let y = soft.step(x, g).map(|y| y * g.sqrt());
                let there = (db / 1.5).min(1.0);
                [0, 1].map(|s| x[s] + (y[s] - x[s]) * there)
            });
            if mixed {
                for i in 0..n {
                    let mix = mix.next();
                    l[i] = dry[0][i] + (l[i] - dry[0][i]) * mix;
                    r[i] = dry[1][i] + (r[i] - dry[1][i]) * mix;
                }
            }
        }
    }

    /// Say where it is. In silence, where it was: a sweep that nobody hears
    /// is not worth drawing.
    fn report(&mut self, l: &[f32], r: &[f32]) {
        self.since += l.len() as u32;
        if (self.since as f32) < self.sr / 120.0 {
            return;
        }
        self.since = 0;
        let both = l.iter().chain(r).step_by(4);
        if both.fold(0.0f32, |m, x| m.max(x.abs())) > 1e-5 {
            let opened = self.follow.now() * open(self.env);
            let hz = self.swept.map(|s| {
                let octaves = (s + opened) * std::f32::consts::LN_2;
                (self.moving.hz.now() + octaves).exp().clamp(20.0, 20_000.0)
            });
            self.said = [hz[0], hz[1], open(self.env)];
        }
        self.watch.tell(&self.said);
    }
}

/// How far a level opens the filter: not at all at −48 dB, all the way at full
/// scale, and evenly in between, so that a note that dies away closes it
/// evenly too.
fn open(level: f32) -> f32 {
    (1.0 + 20.0 * level.max(1e-6).log10() / 48.0).clamp(0.0, 1.0)
}

impl Default for Filter {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Filter {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Filter"
    }
    fn prepare(&mut self, sr: f32, block: usize) {
        self.sr = sr.max(1.0);
        self.pace.prepare(self.sr);
        self.bq.reset();
        self.recompute();
        self.moving.prepare(self.sr);
        let own = [
            &mut self.drive,
            &mut self.mix,
            &mut self.follow,
            &mut self.sweep,
            &mut self.spread,
        ];
        own.into_iter().for_each(Glide::arrive);
        self.heard = vec![0.0; block.max(MAX_BLOCK)];
        self.keyed = 0;
        (self.env, self.swept) = (0.0, [0.0; 2]);
        self.round = Round::new();
        self.soft = Soft::default();
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.keyed = detector.len().min(self.heard.len());
        self.heard[..self.keyed].copy_from_slice(&detector[..self.keyed]);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        if self.is_plain() {
            if self.moving.running {
                [self.bq.l, self.bq.r] = self.moving.last;
                self.moving.running = false;
            }
            self.bq.process(l, r);
            self.keyed = 0;
        } else {
            self.run_full(l, r);
        }
        self.round.done();
        self.pace.begun();
        if self.watch.on() {
            self.report(l, r);
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        let on = |v: bool| v as u8 as f32;
        vec![
            ParamInfo::choice(Self::MODE, "mode", &MODES, self.mode as f32),
            ParamInfo::new(Self::CUTOFF, "cutoff", 20.0, 20_000.0, self.cutoff).log(),
            ParamInfo::new(Self::Q, "Q", 0.1, 18.0, self.q).log(),
            ParamInfo::new(Self::GAIN, "gain dB", -24.0, 24.0, self.gain_db),
            ParamInfo::choice(
                Self::SLOPE,
                "slope",
                &["12 dB", "24 dB"],
                on(self.moving.steep.to() > 0.5),
            ),
            ParamInfo::new(Self::DRIVE, "drive dB", 0.0, 30.0, self.drive.to()),
            ParamInfo::new(Self::FOLLOW, "follow octaves", -5.0, 5.0, self.follow.to()),
            ParamInfo::new(Self::ATTACK, "attack ms", 0.1, 200.0, self.attack).log(),
            ParamInfo::new(Self::RELEASE, "release ms", 5.0, 2_000.0, self.release).log(),
            ParamInfo::new(Self::SWEEP, "sweep octaves", 0.0, 4.0, self.sweep.to()),
            ParamInfo::new(Self::RATE, "rate Hz", 0.02, 20.0, self.rate).log(),
            ParamInfo::choice(Self::SYNC, "sync", &["Off", "On"], on(self.sync)),
            ParamInfo::choice(Self::DIVISION, "division", &round_names(), self.division),
            ParamInfo::choice(Self::SHAPE, "shape", &Shape::NAMES, self.shape as u8 as f32),
            ParamInfo::new(Self::SPREAD, "sides apart", 0.0, 180.0, self.spread.to()),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix.to()),
        ]
    }
    lands_as_it_did!(Self::GAIN);
    fn turn(&mut self, id: u32, value: f32) {
        let over = self.pace.over();
        match id {
            Self::MODE => {
                self.mode = (value.round() as u32).min(6);
                self.moving.mode(self.mode, over);
            }
            Self::CUTOFF => {
                self.cutoff = value.clamp(20.0, 20_000.0);
                self.moving.hz.go(self.cutoff.ln(), over);
            }
            Self::Q => {
                self.q = value.clamp(0.1, 18.0);
                self.moving.q.go(self.q, over);
            }
            Self::GAIN => {
                self.gain_db = value.clamp(-24.0, 24.0);
                self.moving.db.go(self.gain_db, over);
            }
            Self::SLOPE => self.moving.steep.go((value >= 0.5) as u8 as f32, over),
            Self::DRIVE => self.drive.go(value.clamp(0.0, 30.0), over),
            Self::FOLLOW => self.follow.go(value.clamp(-5.0, 5.0), over),
            Self::ATTACK => self.attack = value.clamp(0.1, 200.0),
            Self::RELEASE => self.release = value.clamp(5.0, 2_000.0),
            Self::SWEEP => self.sweep.go(value.clamp(0.0, 4.0), over),
            Self::RATE => self.rate = value.clamp(0.02, 20.0),
            Self::SYNC => self.sync = value >= 0.5,
            Self::DIVISION => self.division = value.max(0.0),
            Self::SHAPE => self.shape = Shape::at(value),
            Self::SPREAD => self.spread.go(value.clamp(0.0, 180.0), over),
            Self::MIX => self.mix.go(value.clamp(0.0, 1.0), over),
            _ => return,
        }
        // Not before the biquad has handed over what it remembers of the old.
        if id <= Self::GAIN {
            if over > 0 && !self.moving.running {
                self.moving.begin(&self.c, [self.bq.l, self.bq.r]);
            }
            self.recompute();
        }
    }
    fn follows_song(&self) -> bool {
        true
    }
    fn set_song(&mut self, song: &[SongPosition]) {
        self.round.song(song);
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }
}

/// The low pass old projects have: two knobs, and nothing that moves but them.
pub struct LowPass {
    sr: f32,
    cutoff: f32,
    q: f32,
    c: [f32; 5],
    sides: [BiquadState; 2],
    moving: Moving,
    pace: Pace,
}

impl LowPass {
    pub const CUTOFF: u32 = 0;
    pub const Q: u32 = 1;

    pub fn new() -> Self {
        let mut lp = Self {
            sr: 48_000.0,
            cutoff: 2_000.0,
            q: 0.707,
            c: [1.0, 0.0, 0.0, 0.0, 0.0],
            sides: Default::default(),
            moving: Moving::new(2_000.0, 0.707),
            pace: Pace::default(),
        };
        lp.recompute();
        lp
    }

    fn recompute(&mut self) {
        let w0 = std::f32::consts::TAU * (self.cutoff / self.sr).clamp(1e-4, 0.49);
        let (sin, cos) = (w0.sin(), w0.cos());
        let alpha = sin / (2.0 * self.q.max(0.1));
        let a0 = 1.0 + alpha;
        let b0 = (1.0 - cos) / 2.0 / a0;
        self.c = [
            b0,
            (1.0 - cos) / a0,
            b0,
            -2.0 * cos / a0,
            (1.0 - alpha) / a0,
        ];
    }

    fn run_plain(&mut self, x: &mut [f32], side: usize) {
        let [b0, b1, b2, a1, a2] = self.c;
        let mut st = self.sides[side];
        for x in x {
            let y = b0 * *x + b1 * st.x1 + b2 * st.x2 - a1 * st.y1 - a2 * st.y2;
            (st.x2, st.x1) = (st.x1, *x);
            (st.y2, st.y1) = (st.y1, y);
            *x = y;
        }
        self.sides[side] = st;
    }
}

impl Default for LowPass {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for LowPass {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "LowPass"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(1.0);
        self.pace.prepare(self.sr);
        self.sides = Default::default();
        self.moving.prepare(self.sr);
        self.recompute();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        if self.moving.rested() {
            if self.moving.running {
                self.sides = self.moving.last;
                self.moving.running = false;
            }
            self.run_plain(l, 0);
            self.run_plain(r, 1);
        } else {
            for (l, r) in l.chunks_mut(EVERY).zip(r.chunks_mut(EVERY)) {
                self.moving.run(l, r, [0.0; 2], &mut |x| x);
            }
        }
        self.pace.begun();
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::CUTOFF, "cutoff", 50.0, 18_000.0, self.cutoff).log(),
            ParamInfo::new(Self::Q, "Q", 0.1, 8.0, self.q).log(),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        self.pace.at_once = self.moving.rested();
        self.turn(id, value);
        self.pace.at_once = false;
    }
    fn turn(&mut self, id: u32, value: f32) {
        let over = self.pace.over();
        match id {
            Self::CUTOFF => {
                self.cutoff = value.clamp(20.0, 20_000.0);
                self.moving.hz.go(self.cutoff.ln(), over);
            }
            Self::Q => {
                self.q = value.clamp(0.1, 12.0);
                self.moving.q.go(self.q, over);
            }
            _ => return,
        }
        if over > 0 && !self.moving.running {
            self.moving.begin(&self.c, self.sides);
        }
        self.recompute();
    }
}
