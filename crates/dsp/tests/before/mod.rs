//! **The effects as they were** before they learned anything new: a copy of the
//! code, not of its output, so that "old projects sound the same" is checked on
//! whatever machine and maths library runs the test. Nothing here is to be
//! improved.

#![allow(dead_code)]

use std::f32::consts::TAU;

use applause_plugin::{BuiltinId, NoteEvent, ParamInfo, Plugin, PluginKind};

pub mod synth;

pub type Old = fn() -> Box<dyn Plugin>;

/// Every effect, and the code it had before.
pub const ALL: [(BuiltinId, Old); 12] = [
    (BuiltinId::Gain, || Box::new(Gain::new())),
    (BuiltinId::StereoUtil, || Box::new(StereoUtil::new())),
    (BuiltinId::Chorus, || Box::new(Chorus::new())),
    (BuiltinId::Flanger, || Box::new(Flanger::new())),
    (BuiltinId::Filter, || Box::new(Filter::new())),
    (BuiltinId::LowPass, || Box::new(LowPass::new())),
    (BuiltinId::Saturator, || Box::new(Saturator::new())),
    (BuiltinId::Reverb, || Box::new(Reverb::new())),
    (BuiltinId::Delay, || Box::new(Delay::new())),
    (BuiltinId::Eq, || Box::new(Equalizer::new())),
    (BuiltinId::Compressor, || Box::new(Compressor::new())),
    (BuiltinId::Gate, || Box::new(Gate::new())),
];

/// The synth, apart from them because it does nothing without notes.
pub const SYNTH: (BuiltinId, Old) = (BuiltinId::PolySynth, || Box::new(synth::PolySynth::new()));

pub struct Gain {
    db: f32,
    lin: f32,
}

impl Gain {
    pub const DB: u32 = 0;
    pub fn new() -> Self {
        Self { db: 0.0, lin: 1.0 }
    }
}
impl Default for Gain {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Gain {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Gain"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        for s in l.iter_mut().chain(r.iter_mut()) {
            *s *= self.lin;
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![ParamInfo::new(Self::DB, "gain dB", -60.0, 24.0, self.db)]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        if id == Self::DB {
            self.db = value.clamp(-60.0, 24.0);
            self.lin = 10f32.powf(self.db / 20.0);
        }
    }
}

// ---------------------------------------------------------------------------
// LowPass — a stereo RBJ biquad
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Default)]
struct BiquadState {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

pub struct LowPass {
    sr: f32,
    cutoff: f32,
    q: f32,
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    sl: BiquadState,
    sr_state: BiquadState,
}

impl LowPass {
    pub const CUTOFF: u32 = 0;
    pub const Q: u32 = 1;
    pub fn new() -> Self {
        let mut lp = Self {
            sr: 48_000.0,
            cutoff: 2_000.0,
            q: 0.707,
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            sl: BiquadState::default(),
            sr_state: BiquadState::default(),
        };
        lp.recompute();
        lp
    }

    fn recompute(&mut self) {
        let w0 = TAU * (self.cutoff / self.sr).clamp(1e-4, 0.49);
        let (sin, cos) = (w0.sin(), w0.cos());
        let alpha = sin / (2.0 * self.q.max(0.1));
        let a0 = 1.0 + alpha;
        self.b0 = (1.0 - cos) / 2.0 / a0;
        self.b1 = (1.0 - cos) / a0;
        self.b2 = self.b0;
        self.a1 = -2.0 * cos / a0;
        self.a2 = (1.0 - alpha) / a0;
    }

    fn run(&self, st: &mut BiquadState, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * st.x1 + self.b2 * st.x2 - self.a1 * st.y1 - self.a2 * st.y2;
        st.x2 = st.x1;
        st.x1 = x;
        st.y2 = st.y1;
        st.y1 = y;
        y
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
    fn prepare(&mut self, sr: f32, _b: usize) {
        self.sr = sr.max(1.0);
        self.sl = BiquadState::default();
        self.sr_state = BiquadState::default();
        self.recompute();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let mut sl = self.sl;
        let mut sr = self.sr_state;
        for s in l.iter_mut() {
            *s = self.run(&mut sl, *s);
        }
        for s in r.iter_mut() {
            *s = self.run(&mut sr, *s);
        }
        self.sl = sl;
        self.sr_state = sr;
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::CUTOFF, "cutoff", 50.0, 18_000.0, self.cutoff).log(),
            ParamInfo::new(Self::Q, "Q", 0.1, 8.0, self.q).log(),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::CUTOFF => self.cutoff = value.clamp(20.0, 20_000.0),
            Self::Q => self.q = value.clamp(0.1, 12.0),
            _ => {}
        }
        self.recompute();
    }
}

// ---------------------------------------------------------------------------
// Delay — stereo, with feedback and dry/wet
// ---------------------------------------------------------------------------

pub struct Delay {
    sr: f32,
    time: f32,     // seconds
    feedback: f32, // 0..1
    mix: f32,      // 0..1
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
}

impl Delay {
    pub const TIME: u32 = 0;
    pub const FEEDBACK: u32 = 1;
    pub const MIX: u32 = 2;
    pub fn new() -> Self {
        Self {
            sr: 48_000.0,
            time: 0.3,
            feedback: 0.35,
            mix: 0.3,
            buf_l: vec![0.0; 1],
            buf_r: vec![0.0; 1],
            write: 0,
        }
    }
    fn delay_samples(&self) -> usize {
        ((self.time * self.sr) as usize).clamp(1, self.buf_l.len().saturating_sub(1).max(1))
    }
}
impl Default for Delay {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Delay {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Delay"
    }
    fn prepare(&mut self, sr: f32, _b: usize) {
        self.sr = sr.max(1.0);
        let max = (self.sr * 2.0) as usize + 4; // up to 2 s
        self.buf_l = vec![0.0; max];
        self.buf_r = vec![0.0; max];
        self.write = 0;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let d = self.delay_samples();
        let len = self.buf_l.len();
        for i in 0..l.len() {
            let read = (self.write + len - d) % len;
            let dl = self.buf_l[read];
            let dr = self.buf_r[read];
            let inl = l[i];
            let inr = r[i];
            self.buf_l[self.write] = inl + dl * self.feedback;
            self.buf_r[self.write] = inr + dr * self.feedback;
            l[i] = inl * (1.0 - self.mix) + dl * self.mix;
            r[i] = inr * (1.0 - self.mix) + dr * self.mix;
            self.write = (self.write + 1) % len;
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::TIME, "time", 0.01, 2.0, self.time).log(),
            ParamInfo::new(Self::FEEDBACK, "feedback", 0.0, 0.95, self.feedback),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::TIME => self.time = value.clamp(0.001, 2.0),
            Self::FEEDBACK => self.feedback = value.clamp(0.0, 0.95),
            Self::MIX => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }
}

// ===========================================================================
// Composable "stock effects" shelf
//
// Each is a single primitive: a multi-mode biquad filter, a 3-band parametric
// EQ built from it, dynamics (compressor + gate), a Freeverb-style reverb, a
// tanh saturator, modulated-delay chorus/flanger, and a stereo utility. They
// share the small DSP helpers below. Built-ins are a baseline, not a suite.
// ===========================================================================

fn db2lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Flush denormals to zero — recirculating feedback paths (reverb/flanger) can
/// otherwise decay into denormal numbers that stall the FPU.
#[inline]
fn fd(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

/// RBJ-cookbook biquad filter modes (also the `Filter` MODE param's enum order).
#[derive(Clone, Copy)]
enum FilterMode {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    LowShelf,
    HighShelf,
    Peak,
}
impl FilterMode {
    /// Map a stepped 0..=6 param index to a mode (out-of-range → LowPass).
    fn from_index(i: u32) -> Self {
        match i {
            1 => FilterMode::HighPass,
            2 => FilterMode::BandPass,
            3 => FilterMode::Notch,
            4 => FilterMode::LowShelf,
            5 => FilterMode::HighShelf,
            6 => FilterMode::Peak,
            _ => FilterMode::LowPass,
        }
    }
}

/// Normalized biquad coefficients (divided by a0) for `mode` at `freq`/`q`
/// (+`gain_db` for peaking/shelf), per the RBJ audio-EQ cookbook. The difference
/// equation is `y = b0·x + b1·x1 + b2·x2 − a1·y1 − a2·y2`.
fn biquad_coeffs(mode: FilterMode, sr: f32, freq: f32, q: f32, gain_db: f32) -> [f32; 5] {
    let f0 = (freq / sr.max(1.0)).clamp(1e-5, 0.49);
    let w0 = TAU * f0;
    let (sn, cs) = (w0.sin(), w0.cos());
    let alpha = sn / (2.0 * q.max(1e-3));
    let a = 10f32.powf(gain_db / 40.0);
    let (b0, b1, b2, a0, a1, a2) = match mode {
        FilterMode::LowPass => {
            let k = (1.0 - cs) * 0.5;
            (k, 1.0 - cs, k, 1.0 + alpha, -2.0 * cs, 1.0 - alpha)
        }
        FilterMode::HighPass => {
            let k = (1.0 + cs) * 0.5;
            (k, -(1.0 + cs), k, 1.0 + alpha, -2.0 * cs, 1.0 - alpha)
        }
        FilterMode::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
        FilterMode::Notch => (1.0, -2.0 * cs, 1.0, 1.0 + alpha, -2.0 * cs, 1.0 - alpha),
        FilterMode::Peak => (
            1.0 + alpha * a,
            -2.0 * cs,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cs,
            1.0 - alpha / a,
        ),
        FilterMode::LowShelf => {
            let s = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) - (a - 1.0) * cs + s),
                2.0 * a * ((a - 1.0) - (a + 1.0) * cs),
                a * ((a + 1.0) - (a - 1.0) * cs - s),
                (a + 1.0) + (a - 1.0) * cs + s,
                -2.0 * ((a - 1.0) + (a + 1.0) * cs),
                (a + 1.0) + (a - 1.0) * cs - s,
            )
        }
        FilterMode::HighShelf => {
            let s = 2.0 * a.sqrt() * alpha;
            (
                a * ((a + 1.0) + (a - 1.0) * cs + s),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * cs),
                a * ((a + 1.0) + (a - 1.0) * cs - s),
                (a + 1.0) - (a - 1.0) * cs + s,
                2.0 * ((a - 1.0) - (a + 1.0) * cs),
                (a + 1.0) - (a - 1.0) * cs - s,
            )
        }
    };
    [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0]
}

/// A stereo biquad section: coefficients + per-channel state.
#[derive(Clone, Copy, Default)]
struct Biquad {
    c: [f32; 5],
    l: BiquadState,
    r: BiquadState,
}
impl Biquad {
    fn set(&mut self, c: [f32; 5]) {
        self.c = c;
    }
    fn reset(&mut self) {
        self.l = BiquadState::default();
        self.r = BiquadState::default();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        run_biquad(&self.c, &mut self.l, l);
        run_biquad(&self.c, &mut self.r, r);
    }
}
fn run_biquad(c: &[f32; 5], st: &mut BiquadState, ch: &mut [f32]) {
    let [b0, b1, b2, a1, a2] = *c;
    for x in ch.iter_mut() {
        let xn = *x;
        let y = b0 * xn + b1 * st.x1 + b2 * st.x2 - a1 * st.y1 - a2 * st.y2;
        st.x2 = st.x1;
        st.x1 = xn;
        st.y2 = st.y1;
        // Flush the recursive state to zero on denormals so a decaying IIR tail
        // doesn't stall the FPU.
        st.y1 = fd(y);
        *x = st.y1;
    }
}

/// A sine LFO in [-1, 1], advanced per sample.
#[derive(Clone, Copy)]
struct Lfo {
    phase: f32,
}
impl Lfo {
    fn new(phase: f32) -> Self {
        Self { phase }
    }
    fn next(&mut self, rate_hz: f32, sr: f32) -> f32 {
        let v = (self.phase * TAU).sin();
        self.phase += (rate_hz / sr.max(1.0)).max(0.0);
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        v
    }
}

/// Linear-interpolated read from a ring buffer `delay` samples behind `write`.
fn read_frac(buf: &[f32], write: usize, delay: f32) -> f32 {
    let len = buf.len();
    if len <= 1 {
        // Not enough room for a delayed read (buffer not sized yet) — avoid the
        // `clamp(1.0, 0.0)` (min > max) panic and just return the only sample.
        return buf.first().copied().unwrap_or(0.0);
    }
    let d = delay.clamp(1.0, (len - 1) as f32);
    let read = (write as f32 - d).rem_euclid(len as f32);
    let i0 = read.floor() as usize % len;
    let i1 = (i0 + 1) % len;
    let frac = read - read.floor();
    buf[i0] * (1.0 - frac) + buf[i1] * frac
}

// --- Filter: multi-mode biquad ---------------------------------------------

pub struct Filter {
    sr: f32,
    mode: u32,
    cutoff: f32,
    q: f32,
    gain_db: f32,
    bq: Biquad,
}
impl Filter {
    pub const MODE: u32 = 0; // 0 LP, 1 HP, 2 BP, 3 notch, 4 low-shelf, 5 high-shelf, 6 peak
    pub const CUTOFF: u32 = 1;
    pub const Q: u32 = 2;
    pub const GAIN: u32 = 3;
    pub fn new() -> Self {
        let mut f = Self {
            sr: 48_000.0,
            mode: 0,
            cutoff: 1_000.0,
            q: 0.707,
            gain_db: 0.0,
            bq: Biquad::default(),
        };
        f.recompute();
        f
    }
    fn recompute(&mut self) {
        let c = biquad_coeffs(
            FilterMode::from_index(self.mode),
            self.sr,
            self.cutoff,
            self.q,
            self.gain_db,
        );
        self.bq.set(c);
    }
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
    fn prepare(&mut self, sr: f32, _b: usize) {
        self.sr = sr.max(1.0);
        self.bq.reset();
        self.recompute();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        self.bq.process(l, r);
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::stepped(Self::MODE, "mode", 0.0, 6.0, self.mode as f32),
            ParamInfo::new(Self::CUTOFF, "cutoff", 20.0, 20_000.0, self.cutoff).log(),
            ParamInfo::new(Self::Q, "Q", 0.1, 18.0, self.q).log(),
            ParamInfo::new(Self::GAIN, "gain dB", -24.0, 24.0, self.gain_db),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::MODE => self.mode = (value.round() as u32).min(6),
            Self::CUTOFF => self.cutoff = value.clamp(20.0, 20_000.0),
            Self::Q => self.q = value.clamp(0.1, 18.0),
            Self::GAIN => self.gain_db = value.clamp(-24.0, 24.0),
            _ => {}
        }
        self.recompute();
    }
}

// --- EQ: low-shelf + peak + high-shelf -------------------------------------

pub struct Equalizer {
    sr: f32,
    low_freq: f32,
    low_gain: f32,
    mid_freq: f32,
    mid_gain: f32,
    mid_q: f32,
    high_freq: f32,
    high_gain: f32,
    low: Biquad,
    mid: Biquad,
    high: Biquad,
}
impl Equalizer {
    pub const LOW_FREQ: u32 = 0;
    pub const LOW_GAIN: u32 = 1;
    pub const MID_FREQ: u32 = 2;
    pub const MID_GAIN: u32 = 3;
    pub const MID_Q: u32 = 4;
    pub const HIGH_FREQ: u32 = 5;
    pub const HIGH_GAIN: u32 = 6;
    pub fn new() -> Self {
        let mut e = Self {
            sr: 48_000.0,
            low_freq: 120.0,
            low_gain: 0.0,
            mid_freq: 1_000.0,
            mid_gain: 0.0,
            mid_q: 0.7,
            high_freq: 8_000.0,
            high_gain: 0.0,
            low: Biquad::default(),
            mid: Biquad::default(),
            high: Biquad::default(),
        };
        e.recompute();
        e
    }
    fn recompute(&mut self) {
        self.low.set(biquad_coeffs(
            FilterMode::LowShelf,
            self.sr,
            self.low_freq,
            0.707,
            self.low_gain,
        ));
        self.mid.set(biquad_coeffs(
            FilterMode::Peak,
            self.sr,
            self.mid_freq,
            self.mid_q,
            self.mid_gain,
        ));
        self.high.set(biquad_coeffs(
            FilterMode::HighShelf,
            self.sr,
            self.high_freq,
            0.707,
            self.high_gain,
        ));
    }
}
impl Default for Equalizer {
    fn default() -> Self {
        Self::new()
    }
}
impl Plugin for Equalizer {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "EQ"
    }
    fn prepare(&mut self, sr: f32, _b: usize) {
        self.sr = sr.max(1.0);
        self.low.reset();
        self.mid.reset();
        self.high.reset();
        self.recompute();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        self.low.process(l, r);
        self.mid.process(l, r);
        self.high.process(l, r);
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::LOW_FREQ, "low freq", 20.0, 2_000.0, self.low_freq).log(),
            ParamInfo::new(Self::LOW_GAIN, "low gain", -24.0, 24.0, self.low_gain),
            ParamInfo::new(Self::MID_FREQ, "mid freq", 50.0, 18_000.0, self.mid_freq).log(),
            ParamInfo::new(Self::MID_GAIN, "mid gain", -24.0, 24.0, self.mid_gain),
            ParamInfo::new(Self::MID_Q, "mid Q", 0.1, 12.0, self.mid_q).log(),
            ParamInfo::new(
                Self::HIGH_FREQ,
                "high freq",
                500.0,
                20_000.0,
                self.high_freq,
            )
            .log(),
            ParamInfo::new(Self::HIGH_GAIN, "high gain", -24.0, 24.0, self.high_gain),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::LOW_FREQ => self.low_freq = value.clamp(20.0, 2_000.0),
            Self::LOW_GAIN => self.low_gain = value.clamp(-24.0, 24.0),
            Self::MID_FREQ => self.mid_freq = value.clamp(50.0, 18_000.0),
            Self::MID_GAIN => self.mid_gain = value.clamp(-24.0, 24.0),
            Self::MID_Q => self.mid_q = value.clamp(0.1, 12.0),
            Self::HIGH_FREQ => self.high_freq = value.clamp(500.0, 20_000.0),
            Self::HIGH_GAIN => self.high_gain = value.clamp(-24.0, 24.0),
            _ => {}
        }
        self.recompute();
    }
}

// --- Compressor: feed-forward, stereo-linked peak detector -----------------

pub struct Compressor {
    sr: f32,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    makeup_db: f32,
    env: f32,
    atk: f32,
    rel: f32,
    /// External side-chain detector for the next block (empty = use own input).
    sc: Vec<f32>,
    sc_active: bool,
}
impl Compressor {
    pub const THRESHOLD: u32 = 0;
    pub const RATIO: u32 = 1;
    pub const ATTACK: u32 = 2;
    pub const RELEASE: u32 = 3;
    pub const MAKEUP: u32 = 4;
    pub fn new() -> Self {
        let mut c = Self {
            sr: 48_000.0,
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            makeup_db: 0.0,
            env: 0.0,
            atk: 0.0,
            rel: 0.0,
            sc: Vec::new(),
            sc_active: false,
        };
        c.recompute();
        c
    }
    fn recompute(&mut self) {
        self.atk = (-1.0 / (self.attack_ms * 0.001 * self.sr).max(1.0)).exp();
        self.rel = (-1.0 / (self.release_ms * 0.001 * self.sr).max(1.0)).exp();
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
    fn prepare(&mut self, sr: f32, b: usize) {
        self.sr = sr.max(1.0);
        self.env = 0.0;
        self.sc.clear();
        self.sc.reserve(b); // so set_sidechain's copy never allocates on the audio thread
        self.sc_active = false;
        self.recompute();
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.sc.clear();
        self.sc.extend_from_slice(detector);
        self.sc_active = true;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let makeup = db2lin(self.makeup_db);
        let inv = 1.0 / self.ratio - 1.0; // <= 0
        for i in 0..l.len().min(r.len()) {
            // Detector: the side-chain signal when fed this block, else own input.
            let side = if self.sc_active {
                self.sc.get(i).copied().unwrap_or(0.0).abs()
            } else {
                l[i].abs().max(r[i].abs())
            };
            let coef = if side > self.env { self.atk } else { self.rel };
            self.env = side + coef * (self.env - side);
            let env_db = 20.0 * (self.env.max(1e-9)).log10();
            let over = env_db - self.threshold_db;
            let gr_db = if over > 0.0 { over * inv } else { 0.0 };
            let g = db2lin(gr_db) * makeup;
            l[i] *= g;
            r[i] *= g;
        }
        // The detector is one-shot: the engine re-feeds it each block it's active.
        self.sc_active = false;
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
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
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::THRESHOLD => self.threshold_db = value.clamp(-60.0, 0.0),
            Self::RATIO => self.ratio = value.clamp(1.0, 100.0),
            Self::ATTACK => self.attack_ms = value.clamp(0.05, 500.0),
            Self::RELEASE => self.release_ms = value.clamp(1.0, 3_000.0),
            Self::MAKEUP => self.makeup_db = value.clamp(0.0, 36.0),
            _ => {}
        }
        self.recompute();
    }
}

// --- Gate: downward expander with attack/release ---------------------------

pub struct Gate {
    sr: f32,
    threshold_db: f32,
    attack_ms: f32,
    release_ms: f32,
    range_db: f32,
    env: f32,
    gain: f32,
    atk: f32,
    rel: f32,
    /// External side-chain detector for the next block (empty = use own input).
    sc: Vec<f32>,
    sc_active: bool,
}
impl Gate {
    pub const THRESHOLD: u32 = 0;
    pub const ATTACK: u32 = 1;
    pub const RELEASE: u32 = 2;
    pub const RANGE: u32 = 3;
    pub fn new() -> Self {
        let mut g = Self {
            sr: 48_000.0,
            threshold_db: -40.0,
            attack_ms: 1.0,
            release_ms: 100.0,
            range_db: -60.0,
            env: 0.0,
            gain: 1.0,
            atk: 0.0,
            rel: 0.0,
            sc: Vec::new(),
            sc_active: false,
        };
        g.recompute();
        g
    }
    fn recompute(&mut self) {
        self.atk = (-1.0 / (self.attack_ms * 0.001 * self.sr).max(1.0)).exp();
        self.rel = (-1.0 / (self.release_ms * 0.001 * self.sr).max(1.0)).exp();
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
    fn prepare(&mut self, sr: f32, b: usize) {
        self.sr = sr.max(1.0);
        self.env = 0.0;
        self.gain = 1.0;
        self.sc.clear();
        self.sc.reserve(b); // so set_sidechain's copy never allocates on the audio thread
        self.sc_active = false;
        self.recompute();
    }
    fn set_sidechain(&mut self, detector: &[f32]) {
        self.sc.clear();
        self.sc.extend_from_slice(detector);
        self.sc_active = true;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let floor = db2lin(self.range_db);
        for i in 0..l.len().min(r.len()) {
            // Detector: the side-chain signal when fed this block, else own input.
            let side = if self.sc_active {
                self.sc.get(i).copied().unwrap_or(0.0).abs()
            } else {
                l[i].abs().max(r[i].abs())
            };
            // fast detector follow (envelope tracks the signal level)
            self.env = side.max(self.env * 0.9995);
            let open = 20.0 * (self.env.max(1e-9)).log10() > self.threshold_db;
            let target = if open { 1.0 } else { floor };
            let coef = if target > self.gain {
                self.atk
            } else {
                self.rel
            };
            self.gain = target + coef * (self.gain - target);
            l[i] *= self.gain;
            r[i] *= self.gain;
        }
        // The detector is one-shot: the engine re-feeds it each block it's active.
        self.sc_active = false;
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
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
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::THRESHOLD => self.threshold_db = value.clamp(-90.0, 0.0),
            Self::ATTACK => self.attack_ms = value.clamp(0.05, 200.0),
            Self::RELEASE => self.release_ms = value.clamp(1.0, 2_000.0),
            Self::RANGE => self.range_db = value.clamp(-90.0, 0.0),
            _ => {}
        }
        self.recompute();
    }
}

// --- Reverb: Freeverb (8 comb + 4 allpass per channel) ---------------------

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
    fn process(&mut self, input: f32) -> f32 {
        let buffered = self.buf[self.idx];
        let out = -input + buffered;
        self.buf[self.idx] = fd(input + buffered * 0.5);
        self.idx = (self.idx + 1) % self.buf.len();
        out
    }
}
pub struct Reverb {
    sr: f32,
    room: f32,
    damp: f32,
    width: f32,
    mix: f32,
    combs_l: Vec<Comb>,
    combs_r: Vec<Comb>,
    aps_l: Vec<Allpass>,
    aps_r: Vec<Allpass>,
}
impl Reverb {
    pub const ROOM: u32 = 0;
    pub const DAMP: u32 = 1;
    pub const WIDTH: u32 = 2;
    pub const MIX: u32 = 3;
    pub fn new() -> Self {
        let mut rv = Self {
            sr: 48_000.0,
            room: 0.7,
            damp: 0.4,
            width: 1.0,
            mix: 0.3,
            combs_l: Vec::new(),
            combs_r: Vec::new(),
            aps_l: Vec::new(),
            aps_r: Vec::new(),
        };
        rv.rebuild();
        rv
    }
    fn rebuild(&mut self) {
        let scale = (self.sr / 44_100.0).max(0.1);
        let s = |n: usize| ((n as f32) * scale) as usize;
        self.combs_l = COMB_TUNING.iter().map(|&t| Comb::new(s(t))).collect();
        self.combs_r = COMB_TUNING
            .iter()
            .map(|&t| Comb::new(s(t + STEREO_SPREAD)))
            .collect();
        self.aps_l = ALLPASS_TUNING.iter().map(|&t| Allpass::new(s(t))).collect();
        self.aps_r = ALLPASS_TUNING
            .iter()
            .map(|&t| Allpass::new(s(t + STEREO_SPREAD)))
            .collect();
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
    fn prepare(&mut self, sr: f32, _b: usize) {
        self.sr = sr.max(1.0);
        self.rebuild();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        // Freeverb scaling: feedback in ~[0.7, 0.98], damping in [0, 0.4].
        let feedback = self.room * 0.28 + 0.7;
        let damp = self.damp * 0.4;
        let input_gain = 0.015;
        let wet1 = self.mix * (self.width * 0.5 + 0.5);
        let wet2 = self.mix * ((1.0 - self.width) * 0.5);
        let dry = 1.0 - self.mix;
        for i in 0..l.len().min(r.len()) {
            let input = (l[i] + r[i]) * input_gain;
            let mut wl = 0.0;
            let mut wr = 0.0;
            for c in &mut self.combs_l {
                wl += c.process(input, feedback, damp);
            }
            for c in &mut self.combs_r {
                wr += c.process(input, feedback, damp);
            }
            for ap in &mut self.aps_l {
                wl = ap.process(wl);
            }
            for ap in &mut self.aps_r {
                wr = ap.process(wr);
            }
            l[i] = l[i] * dry + wl * wet1 + wr * wet2;
            r[i] = r[i] * dry + wr * wet1 + wl * wet2;
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::ROOM, "room", 0.0, 1.0, self.room),
            ParamInfo::new(Self::DAMP, "damping", 0.0, 1.0, self.damp),
            ParamInfo::new(Self::WIDTH, "width", 0.0, 1.0, self.width),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix).with_default(0.3),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::ROOM => self.room = value.clamp(0.0, 1.0),
            Self::DAMP => self.damp = value.clamp(0.0, 1.0),
            Self::WIDTH => self.width = value.clamp(0.0, 1.0),
            Self::MIX => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }
}

// --- Saturator: memoryless tanh waveshaper ---------------------------------

pub struct Saturator {
    drive: f32,
    mix: f32,
    out_db: f32,
}
impl Saturator {
    pub const DRIVE: u32 = 0;
    pub const MIX: u32 = 1;
    pub const OUTPUT: u32 = 2;
    pub fn new() -> Self {
        Self {
            drive: 2.0,
            mix: 1.0,
            out_db: 0.0,
        }
    }
    fn shape(&self, x: f32) -> f32 {
        (x * self.drive).tanh()
    }
}
impl Default for Saturator {
    fn default() -> Self {
        Self::new()
    }
}
impl Plugin for Saturator {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Saturator"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let out = db2lin(self.out_db);
        let (dry, wet) = (1.0 - self.mix, self.mix);
        for s in l.iter_mut().chain(r.iter_mut()) {
            *s = (dry * *s + wet * Self::shape(self, *s)) * out;
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::DRIVE, "drive", 1.0, 20.0, self.drive).log(),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix),
            ParamInfo::new(Self::OUTPUT, "output dB", -24.0, 24.0, self.out_db),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::DRIVE => self.drive = value.clamp(0.1, 50.0),
            Self::MIX => self.mix = value.clamp(0.0, 1.0),
            Self::OUTPUT => self.out_db = value.clamp(-24.0, 24.0),
            _ => {}
        }
    }
}

// --- Chorus: dual-voice modulated fractional delay -------------------------

pub struct Chorus {
    sr: f32,
    rate: f32,
    depth_ms: f32,
    mix: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    lfo_l: Lfo,
    lfo_r: Lfo,
}
impl Chorus {
    pub const RATE: u32 = 0;
    pub const DEPTH: u32 = 1;
    pub const MIX: u32 = 2;
    const BASE_MS: f32 = 12.0;
    pub fn new() -> Self {
        Self {
            sr: 48_000.0,
            rate: 0.8,
            depth_ms: 4.0,
            mix: 0.4,
            buf_l: vec![0.0; 1],
            buf_r: vec![0.0; 1],
            write: 0,
            lfo_l: Lfo::new(0.0),
            lfo_r: Lfo::new(0.25), // quarter-cycle offset for stereo width
        }
    }
}
impl Default for Chorus {
    fn default() -> Self {
        Self::new()
    }
}
impl Plugin for Chorus {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Chorus"
    }
    fn prepare(&mut self, sr: f32, _b: usize) {
        self.sr = sr.max(1.0);
        let max = (self.sr * 0.06) as usize + 4; // up to ~60 ms
        self.buf_l = vec![0.0; max];
        self.buf_r = vec![0.0; max];
        self.write = 0;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let base = Self::BASE_MS * 0.001 * self.sr;
        let depth = self.depth_ms * 0.001 * self.sr;
        let (dry, wet) = (1.0 - self.mix, self.mix);
        for i in 0..l.len().min(r.len()) {
            self.buf_l[self.write] = l[i];
            self.buf_r[self.write] = r[i];
            let dl = base + depth * (self.lfo_l.next(self.rate, self.sr) * 0.5 + 0.5);
            let dr = base + depth * (self.lfo_r.next(self.rate, self.sr) * 0.5 + 0.5);
            let wl = read_frac(&self.buf_l, self.write, dl);
            let wr = read_frac(&self.buf_r, self.write, dr);
            l[i] = dry * l[i] + wet * wl;
            r[i] = dry * r[i] + wet * wr;
            self.write = (self.write + 1) % self.buf_l.len();
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::RATE, "rate Hz", 0.05, 5.0, self.rate).log(),
            ParamInfo::new(Self::DEPTH, "depth ms", 0.0, 10.0, self.depth_ms),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix).with_default(0.4),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::RATE => self.rate = value.clamp(0.01, 10.0),
            Self::DEPTH => self.depth_ms = value.clamp(0.0, 20.0),
            Self::MIX => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }
}

// --- Flanger: short modulated delay with feedback --------------------------

pub struct Flanger {
    sr: f32,
    rate: f32,
    depth_ms: f32,
    feedback: f32,
    mix: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    lfo_l: Lfo,
    lfo_r: Lfo,
}
impl Flanger {
    pub const RATE: u32 = 0;
    pub const DEPTH: u32 = 1;
    pub const FEEDBACK: u32 = 2;
    pub const MIX: u32 = 3;
    const BASE_MS: f32 = 1.0;
    pub fn new() -> Self {
        Self {
            sr: 48_000.0,
            rate: 0.3,
            depth_ms: 3.0,
            feedback: 0.5,
            mix: 0.5,
            buf_l: vec![0.0; 1],
            buf_r: vec![0.0; 1],
            write: 0,
            lfo_l: Lfo::new(0.0),
            lfo_r: Lfo::new(0.5), // anti-phase for a wide sweep
        }
    }
}
impl Default for Flanger {
    fn default() -> Self {
        Self::new()
    }
}
impl Plugin for Flanger {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Flanger"
    }
    fn prepare(&mut self, sr: f32, _b: usize) {
        self.sr = sr.max(1.0);
        let max = (self.sr * 0.03) as usize + 4; // up to ~30 ms
        self.buf_l = vec![0.0; max];
        self.buf_r = vec![0.0; max];
        self.write = 0;
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let base = Self::BASE_MS * 0.001 * self.sr;
        let depth = self.depth_ms * 0.001 * self.sr;
        let (dry, wet) = (1.0 - self.mix, self.mix);
        for i in 0..l.len().min(r.len()) {
            let dl = base + depth * (self.lfo_l.next(self.rate, self.sr) * 0.5 + 0.5);
            let dr = base + depth * (self.lfo_r.next(self.rate, self.sr) * 0.5 + 0.5);
            let wl = read_frac(&self.buf_l, self.write, dl);
            let wr = read_frac(&self.buf_r, self.write, dr);
            self.buf_l[self.write] = fd(l[i] + wl * self.feedback);
            self.buf_r[self.write] = fd(r[i] + wr * self.feedback);
            l[i] = dry * l[i] + wet * wl;
            r[i] = dry * r[i] + wet * wr;
            self.write = (self.write + 1) % self.buf_l.len();
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::RATE, "rate Hz", 0.05, 5.0, self.rate).log(),
            ParamInfo::new(Self::DEPTH, "depth ms", 0.0, 10.0, self.depth_ms),
            ParamInfo::new(Self::FEEDBACK, "feedback", 0.0, 0.95, self.feedback),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix).with_default(0.5),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::RATE => self.rate = value.clamp(0.01, 10.0),
            Self::DEPTH => self.depth_ms = value.clamp(0.0, 15.0),
            Self::FEEDBACK => self.feedback = value.clamp(0.0, 0.95),
            Self::MIX => self.mix = value.clamp(0.0, 1.0),
            _ => {}
        }
    }
}

// --- Stereo utility: width / balance / mono --------------------------------

pub struct StereoUtil {
    width: f32,
    balance: f32,
    mono: u32,
}
impl StereoUtil {
    pub const WIDTH: u32 = 0;
    pub const BALANCE: u32 = 1;
    pub const MONO: u32 = 2;
    pub fn new() -> Self {
        Self {
            width: 1.0,
            balance: 0.0,
            mono: 0,
        }
    }
}
impl Default for StereoUtil {
    fn default() -> Self {
        Self::new()
    }
}
impl Plugin for StereoUtil {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Stereo Util"
    }
    fn prepare(&mut self, _sr: f32, _b: usize) {}
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let mono = self.mono != 0;
        // linear balance: attenuate the opposite side as it pans.
        let lg = if self.balance > 0.0 {
            1.0 - self.balance
        } else {
            1.0
        };
        let rg = if self.balance < 0.0 {
            1.0 + self.balance
        } else {
            1.0
        };
        for i in 0..l.len().min(r.len()) {
            let (lv, rv) = (l[i], r[i]);
            let mid = (lv + rv) * 0.5;
            let side = (lv - rv) * 0.5 * self.width;
            let (mut nl, mut nr) = if mono {
                (mid, mid)
            } else {
                (mid + side, mid - side)
            };
            nl *= lg;
            nr *= rg;
            l[i] = nl;
            r[i] = nr;
        }
    }
    fn params(&self) -> Vec<ParamInfo> {
        vec![
            ParamInfo::new(Self::WIDTH, "width", 0.0, 2.0, self.width).with_default(1.0),
            ParamInfo::new(Self::BALANCE, "balance", -1.0, 1.0, self.balance),
            ParamInfo::stepped(Self::MONO, "mono", 0.0, 1.0, self.mono as f32),
        ]
    }
    fn set_param(&mut self, id: u32, value: f32) {
        match id {
            Self::WIDTH => self.width = value.clamp(0.0, 2.0),
            Self::BALANCE => self.balance = value.clamp(-1.0, 1.0),
            Self::MONO => self.mono = (value.round() as u32).min(1),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
