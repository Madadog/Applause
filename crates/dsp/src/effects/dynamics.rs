//! **The compressor and the gate**: a level is read off the sound, or off
//! another track's, and the gain follows from it.
//!
//! Both sides share one detector and are turned down together, so the picture
//! does not lean. What either hears can be narrowed first ([`Key`]): a low cut
//! keeps a kick from pumping a mix, and it can be listened to.
//!
//! As they come, both take the short way through, which is the arithmetic they
//! always did. Anything new that is switched on, or a knob that is moving, goes
//! the long way; the two share one memory, so changing over is not heard.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use super::common::*;

/// Readings a second told to whoever is watching.
pub const READINGS: f32 = 375.0;
/// What is in one, in order: the level the detector read, the loudest sample
/// in and out, all three in dB, and the gain at its lowest, in dB under none.
pub const WIDTH: usize = 4;
/// The quietest level told, in dB.
pub const FLOOR: f32 = -90.0;

const LOW_OPEN: f32 = 20.0;
const HIGH_OPEN: f32 = 20_000.0;

/// What a compressor does to a level: the change in dB, never above 0. Inside
/// the knee it bends from one line to the other.
#[inline]
pub fn squeeze(level: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    bend(level - threshold, 1.0 / ratio - 1.0, knee)
}

#[inline]
fn bend(over: f32, slope: f32, knee: f32) -> f32 {
    let half = knee * 0.5;
    if over <= -half {
        0.0
    } else if over < half {
        let into = over + half;
        slope * into * into / (2.0 * knee)
    } else {
        over * slope
    }
}

/// What a compressor adds by itself to give back the loudness it takes: half of
/// what it takes off a full-scale sound.
pub fn give_back(threshold: f32, ratio: f32, knee: f32) -> f32 {
    -0.5 * squeeze(0.0, threshold, ratio, knee)
}

/// What the detector hears: the sound itself or a key from elsewhere, with its
/// bottom and top cut off if asked.
struct Key {
    sr: f32,
    /// The key for the next block, if it was given one.
    fed: Vec<f32>,
    is_fed: bool,
    low: f32,
    high: f32,
    cuts: [Biquad; 2],
    /// What the detector hears of each side, in the long way through.
    l: Vec<f32>,
    r: Vec<f32>,
    /// Whether it is listened to in place of the result, and how far over to
    /// it the sound is.
    listen: bool,
    alone: Glide,
    /// Whether a block has been heard since it was prepared: until then nothing
    /// fades.
    begun: bool,
}

impl Key {
    fn new() -> Self {
        Self {
            sr: 48_000.0,
            fed: Vec::new(),
            is_fed: false,
            low: LOW_OPEN,
            high: HIGH_OPEN,
            cuts: Default::default(),
            l: Vec::new(),
            r: Vec::new(),
            listen: false,
            alone: Glide::at(0.0),
            begun: false,
        }
    }

    fn prepare(&mut self, sr: f32, block: usize) {
        self.sr = sr;
        // So that nothing copied here on the audio thread has to make room.
        for buf in [&mut self.fed, &mut self.l, &mut self.r] {
            buf.clear();
            buf.reserve(block);
        }
        (self.is_fed, self.begun) = (false, false);
        self.cuts.iter_mut().for_each(Biquad::reset);
        self.alone = Glide::at(self.listen as u8 as f32);
        self.tune();
    }

    fn tune(&mut self) {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let [low, high] = &mut self.cuts;
        low.set(biquad_coeffs(
            FilterMode::HighPass,
            self.sr,
            self.low,
            q,
            0.0,
        ));
        high.set(biquad_coeffs(
            FilterMode::LowPass,
            self.sr,
            self.high,
            q,
            0.0,
        ));
    }

    fn feed(&mut self, detector: &[f32]) {
        self.fed.clear();
        self.fed.extend_from_slice(detector);
        self.is_fed = true;
    }

    /// The block is over, and the key was that block's.
    fn done(&mut self) {
        (self.is_fed, self.begun) = (false, true);
    }

    /// Whether it hears the sound as it is.
    fn is_plain(&self) -> bool {
        self.low <= LOW_OPEN
            && self.high >= HIGH_OPEN
            && !self.listen
            && self.alone.still()
            && self.alone.now() == 0.0
    }

    /// Fill `l` and `r` with what the detector hears of samples `from..` of the
    /// block.
    fn hear(&mut self, from: usize, l: &[f32], r: &[f32]) {
        self.l.clear();
        self.r.clear();
        if self.is_fed {
            let fed = (from..from + l.len()).map(|i| self.fed.get(i).copied().unwrap_or(0.0));
            self.l.extend(fed);
            self.r.extend_from_slice(&self.l);
        } else {
            self.l.extend_from_slice(l);
            self.r.extend_from_slice(r);
        }
        let [low, high] = &mut self.cuts;
        if self.low > LOW_OPEN {
            low.process(&mut self.l, &mut self.r);
        }
        if self.high < HIGH_OPEN {
            high.process(&mut self.l, &mut self.r);
        }
    }

    /// Put what the detector hears in place of the sound, as far as it is
    /// listened to.
    fn lay_over(&mut self, l: &mut [f32], r: &mut [f32]) {
        let over = match self.begun {
            true => (self.sr * 0.01) as u32,
            false => 0,
        };
        self.alone.go(self.listen as u8 as f32, over);
        if self.alone.still() && self.alone.now() == 0.0 {
            return;
        }
        for i in 0..l.len() {
            let a = ease(self.alone.next());
            l[i] += (self.l[i] - l[i]) * a;
            r[i] += (self.r[i] - r[i]) * a;
        }
    }

    fn params(&self, ids: [u32; 3]) -> [ParamInfo; 3] {
        [
            ParamInfo::new(ids[0], "key low cut", LOW_OPEN, 2_000.0, self.low).log(),
            ParamInfo::new(ids[1], "key high cut", 200.0, HIGH_OPEN, self.high).log(),
            ParamInfo::choice(
                ids[2],
                "listen to key",
                &["Off", "On"],
                self.listen as u8 as f32,
            ),
        ]
        .map(|p| p.in_section("Key"))
    }

    fn set(&mut self, which: u32, value: f32) {
        let was = (self.low, self.high);
        match which {
            0 => self.low = value.clamp(LOW_OPEN, 2_000.0),
            1 => self.high = value.clamp(200.0, HIGH_OPEN),
            _ => self.listen = value >= 0.5,
        }
        if was != (self.low, self.high) {
            self.tune();
        }
    }
}

/// Tells a watcher what is going on, a few hundred times a second whatever the
/// block is.
struct Report {
    watch: Arc<Watch>,
    step: usize,
    left: usize,
    peaks: [f32; 2],
    least: f32,
}

impl Report {
    fn new() -> Self {
        Self {
            watch: Watch::new(WIDTH),
            step: 128,
            left: 128,
            peaks: [0.0; 2],
            least: f32::MAX,
        }
    }

    fn prepare(&mut self, sr: f32) {
        self.step = ((sr / READINGS) as usize).max(1);
        self.begin();
    }

    fn begin(&mut self) {
        self.left = self.step;
        self.peaks = [0.0; 2];
        self.least = f32::MAX;
    }

    /// How much of `n` more samples belongs to the reading being made.
    fn take(&self, n: usize) -> usize {
        n.min(self.left)
    }

    fn peak(&mut self, side: usize, l: &[f32], r: &[f32]) {
        let most = |m: f32, x: &f32| m.max(x.abs());
        let m = l.iter().fold(self.peaks[side], most);
        self.peaks[side] = r.iter().fold(m, most);
    }

    fn done(&mut self, n: usize, level: f32, least: f32) {
        self.least = self.least.min(least);
        self.left -= n;
        if self.left == 0 {
            let db = |x: f32| (20.0 * x.max(1e-9).log10()).max(FLOOR);
            let [i, o] = self.peaks.map(db);
            self.watch.tell(&[db(level), i, o, db(self.least)]);
            self.begin();
        }
    }
}

/// How long a level of this many milliseconds takes a sample.
fn pole(ms: f32, sr: f32) -> f32 {
    (-1.0 / (ms * 0.001 * sr).max(1.0)).exp()
}

/// Feed-forward, both sides linked, reading peaks or an average.
pub struct Compressor {
    sr: f32,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
    knee_db: f32,
    mix: f32,
    auto: bool,
    average: bool,
    env: f32,
    /// The mean square, while that is what is read.
    square: f32,
    atk: f32,
    rel: f32,
    /// Threshold, slope over it, knee, make-up gain, mix: where each is now.
    at: [Glide; 5],
    pace: Pace,
    key: Key,
    report: Report,
}

impl Compressor {
    pub const THRESHOLD: u32 = 0;
    pub const RATIO: u32 = 1;
    pub const ATTACK: u32 = 2;
    pub const RELEASE: u32 = 3;
    pub const MAKEUP: u32 = 4;
    pub const KNEE: u32 = 5;
    pub const MIX: u32 = 6;
    pub const AUTO_MAKEUP: u32 = 7;
    pub const DETECTOR: u32 = 8;
    pub const KEY_LOW: u32 = 9;
    pub const KEY_HIGH: u32 = 10;
    pub const LISTEN: u32 = 11;

    pub fn new() -> Self {
        let mut c = Self {
            sr: 48_000.0,
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            makeup_db: 0.0,
            knee_db: 0.0,
            mix: 1.0,
            auto: false,
            average: false,
            env: 0.0,
            square: 0.0,
            atk: 0.0,
            rel: 0.0,
            at: [Glide::at(0.0); 5],
            pace: Pace::default(),
            key: Key::new(),
            report: Report::new(),
        };
        c.time();
        c.aim();
        c
    }

    fn time(&mut self) {
        self.atk = pole(self.attack_ms, self.sr);
        self.rel = pole(self.release_ms, self.sr);
    }

    /// Send every gliding setting to where it was put.
    fn aim(&mut self) {
        let over = self.pace.over();
        let auto = match self.auto {
            true => give_back(self.threshold_db, self.ratio, self.knee_db),
            false => 0.0,
        };
        let to = [
            self.threshold_db,
            1.0 / self.ratio - 1.0,
            self.knee_db,
            db2lin(self.makeup_db + auto),
            self.mix,
        ];
        for (at, to) in self.at.iter_mut().zip(to) {
            at.go(to, over);
        }
    }

    fn is_plain(&self) -> bool {
        self.knee_db == 0.0
            && self.mix == 1.0
            && !self.average
            && self.key.is_plain()
            && self.at.iter().all(Glide::still)
    }

    /// The way it always went. Returns the lowest gain there was.
    fn run_plain(&mut self, from: usize, l: &mut [f32], r: &mut [f32]) -> f32 {
        let [threshold, inv, _, makeup, _] = self.at.map(|g| g.now());
        // Well under the threshold there is nothing to work out.
        let quiet = db2lin(threshold) * 0.999;
        let mut least = 1.0f32;
        for i in 0..l.len() {
            let side = if self.key.is_fed {
                self.key.fed.get(from + i).copied().unwrap_or(0.0).abs()
            } else {
                l[i].abs().max(r[i].abs())
            };
            let coef = if side > self.env { self.atk } else { self.rel };
            self.env = side + coef * (self.env - side);
            let mut g = 1.0;
            if self.env >= quiet {
                let env_db = 20.0 * (self.env.max(1e-9)).log10();
                let over = env_db - threshold;
                g = db2lin(if over > 0.0 { over * inv } else { 0.0 });
                least = least.min(g);
            }
            let g = g * makeup;
            l[i] *= g;
            r[i] *= g;
        }
        least
    }

    fn run_full(&mut self, from: usize, l: &mut [f32], r: &mut [f32]) -> f32 {
        self.key.hear(from, l, r);
        let window = pole(10.0, self.sr);
        let mut least = 1.0f32;
        for i in 0..l.len() {
            let [threshold, inv, knee, makeup, mix] = self.at.each_mut().map(Glide::next);
            let (a, b) = (self.key.l[i], self.key.r[i]);
            let side = if self.average {
                // Twice the mean square, so that a tone reads its own peak
                // either way and the threshold means the same.
                let now = a * a + b * b;
                self.square = fd(now + window * (self.square - now));
                self.square.sqrt()
            } else {
                a.abs().max(b.abs())
            };
            let coef = if side > self.env { self.atk } else { self.rel };
            self.env = side + coef * (self.env - side);
            let env_db = 20.0 * (self.env.max(1e-9)).log10();
            let g = db2lin(bend(env_db - threshold, inv, knee));
            least = least.min(g);
            let g = 1.0 + (g * makeup - 1.0) * mix;
            l[i] *= g;
            r[i] *= g;
        }
        self.key.lay_over(l, r);
        least
    }
}

impl Default for Compressor {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Compressor {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Compressor"
    }
    fn prepare(&mut self, sr: f32, block: usize) {
        self.sr = sr.max(1.0);
        (self.env, self.square) = (0.0, 0.0);
        self.pace.prepare(self.sr);
        self.key.prepare(self.sr, block);
        self.report.prepare(self.sr);
        self.time();
        self.aim();
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.key.feed(detector);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let told = self.report.watch.on();
        let mut from = 0;
        while from < n {
            let len = match told {
                true => self.report.take(n - from),
                false => n - from,
            };
            let (l, r) = (&mut l[from..from + len], &mut r[from..from + len]);
            if told {
                self.report.peak(0, l, r);
            }
            let least = match self.is_plain() {
                true => self.run_plain(from, l, r),
                false => self.run_full(from, l, r),
            };
            if told {
                self.report.peak(1, l, r);
                self.report.done(len, self.env, least);
            }
            from += len;
        }
        // The key is one block's: the engine feeds it again while there is one.
        self.key.done();
        self.pace.begun();
    }
    fn params(&self) -> Vec<ParamInfo> {
        let mut out = vec![
            ParamInfo::new(
                Self::THRESHOLD,
                "threshold dB",
                -60.0,
                0.0,
                self.threshold_db,
            ),
            ParamInfo::new(Self::RATIO, "ratio", 1.0, 20.0, self.ratio).log(),
            ParamInfo::new(Self::ATTACK, "attack ms", 0.1, 200.0, self.attack_ms).log(),
            ParamInfo::new(Self::RELEASE, "release ms", 5.0, 1_000.0, self.release_ms).log(),
            ParamInfo::new(Self::MAKEUP, "makeup dB", 0.0, 24.0, self.makeup_db),
            ParamInfo::new(Self::KNEE, "knee dB", 0.0, 24.0, self.knee_db),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix),
            ParamInfo::choice(
                Self::AUTO_MAKEUP,
                "auto makeup",
                &["Off", "On"],
                self.auto as u8 as f32,
            ),
            ParamInfo::choice(
                Self::DETECTOR,
                "reads",
                &["Peaks", "Average"],
                self.average as u8 as f32,
            ),
        ];
        out.extend(
            self.key
                .params([Self::KEY_LOW, Self::KEY_HIGH, Self::LISTEN]),
        );
        out
    }
    lands_as_it_did!(Self::MAKEUP);
    fn turn(&mut self, id: u32, value: f32) {
        match id {
            Self::THRESHOLD => self.threshold_db = value.clamp(-60.0, 0.0),
            Self::RATIO => self.ratio = value.clamp(1.0, 100.0),
            Self::ATTACK => self.attack_ms = value.clamp(0.05, 500.0),
            Self::RELEASE => self.release_ms = value.clamp(1.0, 3_000.0),
            Self::MAKEUP => self.makeup_db = value.clamp(0.0, 36.0),
            Self::KNEE => self.knee_db = value.clamp(0.0, 24.0),
            Self::MIX => self.mix = value.clamp(0.0, 1.0),
            Self::AUTO_MAKEUP => self.auto = value >= 0.5,
            Self::DETECTOR => {
                let average = value >= 0.5;
                if average != self.average {
                    // Carried over, so that the gain does not jump.
                    self.square = self.env * self.env;
                    self.average = average;
                }
            }
            Self::KEY_LOW..=Self::LISTEN => return self.key.set(id - Self::KEY_LOW, value),
            _ => return,
        }
        if matches!(id, Self::ATTACK | Self::RELEASE) {
            self.time();
        }
        self.aim();
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.report.watch))
    }
}

/// A level to be over or under.
#[derive(Clone, Copy)]
struct Line {
    db: f32,
    lin: f32,
}

impl Line {
    fn at(db: f32) -> Self {
        let lin = db2lin(db);
        Self { db, lin }
    }

    /// Whether `level` is over it. Only what is near it has to be measured
    /// exactly.
    #[inline]
    fn is_under(self, level: f32) -> bool {
        match () {
            _ if level > self.lin * 1.0001 => true,
            _ if level < self.lin * 0.9999 => false,
            _ => 20.0 * level.max(1e-9).log10() > self.db,
        }
    }
}

/// Opens for what is louder than the threshold, and closes behind it.
pub struct Gate {
    sr: f32,
    threshold_db: f32,
    attack_ms: f32,
    release_ms: f32,
    range_db: f32,
    /// How far under the threshold it must fall before the gate closes, in dB.
    hysteresis_db: f32,
    hold_ms: f32,
    env: f32,
    gain: f32,
    open: bool,
    /// Samples it stays open yet.
    held: u32,
    atk: f32,
    rel: f32,
    key: Key,
    report: Report,
}

impl Gate {
    pub const THRESHOLD: u32 = 0;
    pub const ATTACK: u32 = 1;
    pub const RELEASE: u32 = 2;
    pub const RANGE: u32 = 3;
    pub const HYSTERESIS: u32 = 4;
    pub const HOLD: u32 = 5;
    pub const KEY_LOW: u32 = 6;
    pub const KEY_HIGH: u32 = 7;
    pub const LISTEN: u32 = 8;

    pub fn new() -> Self {
        let mut g = Self {
            sr: 48_000.0,
            threshold_db: -40.0,
            attack_ms: 1.0,
            release_ms: 100.0,
            range_db: -60.0,
            hysteresis_db: 0.0,
            hold_ms: 0.0,
            env: 0.0,
            gain: 1.0,
            open: false,
            held: 0,
            atk: 0.0,
            rel: 0.0,
            key: Key::new(),
            report: Report::new(),
        };
        g.time();
        g
    }

    fn time(&mut self) {
        self.atk = pole(self.attack_ms, self.sr);
        self.rel = pole(self.release_ms, self.sr);
    }

    /// What is heard one sample on, at the level `side`.
    #[inline]
    fn step(&mut self, side: f32, opens: Line, shuts: Line, floor: f32, hold: u32) -> f32 {
        // It falls by itself, slowly: the gate is about what was just heard.
        self.env = side.max(self.env * 0.9995);
        if opens.is_under(self.env) || (self.open && shuts.is_under(self.env)) {
            self.open = true;
            self.held = hold;
        } else if self.held > 0 {
            self.held -= 1;
        } else {
            self.open = false;
        }
        let target = if self.open { 1.0 } else { floor };
        let coef = if target > self.gain {
            self.atk
        } else {
            self.rel
        };
        self.gain = target + coef * (self.gain - target);
        self.gain
    }

    fn run(&mut self, from: usize, l: &mut [f32], r: &mut [f32]) -> f32 {
        let plain = self.key.is_plain();
        if !plain {
            self.key.hear(from, l, r);
        }
        let opens = Line::at(self.threshold_db);
        let shuts = Line::at(self.threshold_db - self.hysteresis_db);
        let floor = db2lin(self.range_db);
        let hold = (self.hold_ms * 0.001 * self.sr) as u32;
        let mut least = 1.0f32;
        for i in 0..l.len() {
            let side = match plain {
                true if self.key.is_fed => self.key.fed.get(from + i).copied().unwrap_or(0.0).abs(),
                true => l[i].abs().max(r[i].abs()),
                false => self.key.l[i].abs().max(self.key.r[i].abs()),
            };
            let g = self.step(side, opens, shuts, floor, hold);
            least = least.min(g);
            l[i] *= g;
            r[i] *= g;
        }
        if !plain {
            self.key.lay_over(l, r);
        }
        least
    }
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Gate {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Gate"
    }
    fn prepare(&mut self, sr: f32, block: usize) {
        self.sr = sr.max(1.0);
        self.env = 0.0;
        self.gain = 1.0;
        (self.open, self.held) = (false, 0);
        self.key.prepare(self.sr, block);
        self.report.prepare(self.sr);
        self.time();
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.key.feed(detector);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let told = self.report.watch.on();
        let mut from = 0;
        while from < n {
            let len = match told {
                true => self.report.take(n - from),
                false => n - from,
            };
            let (l, r) = (&mut l[from..from + len], &mut r[from..from + len]);
            if told {
                self.report.peak(0, l, r);
            }
            let least = self.run(from, l, r);
            if told {
                self.report.peak(1, l, r);
                self.report.done(len, self.env, least);
            }
            from += len;
        }
        self.key.done();
    }
    fn params(&self) -> Vec<ParamInfo> {
        let mut out = vec![
            ParamInfo::new(
                Self::THRESHOLD,
                "threshold dB",
                -80.0,
                0.0,
                self.threshold_db,
            ),
            ParamInfo::new(Self::ATTACK, "attack ms", 0.1, 100.0, self.attack_ms).log(),
            ParamInfo::new(Self::RELEASE, "release ms", 5.0, 1_000.0, self.release_ms).log(),
            ParamInfo::new(Self::RANGE, "range dB", -90.0, 0.0, self.range_db),
            ParamInfo::new(
                Self::HYSTERESIS,
                "hysteresis dB",
                0.0,
                24.0,
                self.hysteresis_db,
            ),
            ParamInfo::new(Self::HOLD, "hold ms", 0.0, 500.0, self.hold_ms),
        ];
        out.extend(
            self.key
                .params([Self::KEY_LOW, Self::KEY_HIGH, Self::LISTEN]),
        );
        out
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::THRESHOLD => self.threshold_db = value.clamp(-90.0, 0.0),
            Self::ATTACK => self.attack_ms = value.clamp(0.05, 200.0),
            Self::RELEASE => self.release_ms = value.clamp(1.0, 2_000.0),
            Self::RANGE => self.range_db = value.clamp(-90.0, 0.0),
            Self::HYSTERESIS => self.hysteresis_db = value.clamp(0.0, 24.0),
            Self::HOLD => self.hold_ms = value.clamp(0.0, 500.0),
            Self::KEY_LOW..=Self::LISTEN => return self.key.set(id - Self::KEY_LOW, value),
            _ => return,
        }
        self.time();
    }
    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.report.watch))
    }
}
