//! The parts a drum is made of: an envelope, a swept oscillator, a bank of
//! ringing modes, a cluster of squares, and a filtered band of noise.
//!
//! Each is plain inline state with a per-sample step, so a voice holding one of
//! everything is a value that can be overwritten on the audio thread. None of
//! them knows what a drum is; [`super::models`] puts them together.
//!
//! They work a tick (sixteen samples) at a time, in passes: what depends on the
//! sample before goes in a loop of its own, and what does not — a sine, a
//! square, a gain — in a loop with no branches over a fixed sixteen, which the
//! compiler turns into four at a time.

use super::voice::TICK;
use crate::{poly_blep, square_blep};
use std::f32::consts::TAU;

/// One tick of a signal, or of a level.
pub type Tick = [f32; TICK];

/// A fall, a tick of it at once: four samples abreast, each four on from the
/// last. Leaves `x` where the next tick takes it up.
#[inline]
fn falling(x: &mut f32, k: f32) -> Tick {
    let mut out = [0.0; TICK];
    if *x == 0.0 {
        return out;
    }
    let (k2, k4) = (k * k, k * k * k * k);
    let mut four = [*x, *x * k, *x * k2, *x * k2 * k];
    for o in out.as_chunks_mut::<4>().0 {
        *o = four;
        four = four.map(|x| x * k4);
    }
    *x = four[0];
    out
}

/// Below this a part is over (-90 dB).
pub const SILENCE: f32 = 3.2e-5;

/// What has faded past all hearing (-300 dB), and may as well be nothing. Left
/// to fade, a sweep that was over in milliseconds would spend the rest of a
/// long note among the denormals, where arithmetic is slow.
#[inline]
fn done(x: &mut f32) {
    if x.abs() < 1e-15 {
        *x = 0.0;
    }
}

/// `ln(1000)`: an exponential decay is given as the time it takes to fall
/// 60 dB, the way a room or a drum is measured.
const LN_60DB: f32 = 6.907_755;

/// The per-sample factor of a decay that falls 60 dB in `secs`.
pub fn fall(secs: f32, sr: f32) -> f32 {
    (-LN_60DB / (secs.max(1e-4) * sr)).exp()
}

/// The per-sample factor of a decay with time constant `secs` — for a pitch
/// sweep, where "how long until 60 dB" means nothing.
pub fn relax(secs: f32, sr: f32) -> f32 {
    (-1.0 / (secs.max(1e-5) * sr)).exp()
}

/// How far `x` is from the nearest whole number: `-0.5..=0.5`. Adding something
/// too big to have a fraction, and taking it away again, rounds.
#[inline]
fn off_whole(x: f32) -> f32 {
    x - ((x + BIG) - BIG)
}
pub const BIG: f32 = 12_582_912.0;

/// `sin(2π·phase)`, for any phase a drum will get to. A ninth-order
/// polynomial: its error is 110 dB down, it costs a fraction of the library's
/// sine, and it has no branches, so four can be had at once.
#[inline]
pub fn sine(phase: f32) -> f32 {
    let x = off_whole(phase);
    // Folded about the quarter turn, where a sine is the same either side.
    let (up, over) = (x.abs(), 0.5 - x.abs());
    let z = (if up < over { up } else { over }).copysign(x) * TAU;
    let q = z * z;
    z * (1.0 + q * (-1.0 / 6.0 + q * (1.0 / 120.0 + q * (-1.0 / 5040.0 + q / 362_880.0))))
}

/// Small, fast and repeatable. Never zero, so it never sticks.
#[derive(Clone, Copy)]
pub struct Rng(u32);

impl Rng {
    pub const ZERO: Rng = Rng(1);
    pub fn new(seed: u32) -> Self {
        // Scrambled, because consecutive hits have consecutive seeds and
        // xorshift takes a while to pull those apart.
        let mut x = seed.wrapping_add(0x9e37_79b9).wrapping_mul(0x85eb_ca6b);
        x ^= x >> 13;
        x = x.wrapping_mul(0xc2b2_ae35);
        x ^= x >> 16;
        Self(x | 1)
    }
    #[inline]
    pub fn draw(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    /// `-1..1`.
    #[inline]
    pub fn white(&mut self) -> f32 {
        self.draw() as i32 as f32 * (1.0 / 2_147_483_648.0)
    }
    /// `0..1`.
    pub fn unit(&mut self) -> f32 {
        self.white() * 0.5 + 0.5
    }
}

// ---------------------------------------------------------------------------

/// **A drum's envelope**: an optional rise and hold, then a fall that may have
/// a slower tail under it. Cymbals and rooms fall in two stages, skins in one.
#[derive(Clone, Copy)]
pub struct Env {
    rise: f32,
    step: f32,
    hold: u32,
    body: f32,
    body_k: f32,
    tail: f32,
    tail_k: f32,
}

impl Env {
    pub const OFF: Env = Env {
        rise: 1.0,
        step: 0.0,
        hold: 0,
        body: 0.0,
        body_k: 0.0,
        tail: 0.0,
        tail_k: 0.0,
    };

    /// Full at once, 60 dB down after `secs`.
    pub fn fall(secs: f32, sr: f32) -> Env {
        Env {
            body: 1.0,
            body_k: fall(secs, sr),
            ..Env::OFF
        }
    }
    /// Give `share` of the level to a tail that takes `secs` to fall.
    pub fn tail(mut self, share: f32, secs: f32, sr: f32) -> Env {
        self.tail = share;
        self.tail_k = fall(secs, sr);
        self.body = 1.0 - share;
        self
    }
    /// Come up over `secs` rather than at once.
    pub fn rise(mut self, secs: f32, sr: f32) -> Env {
        self.rise = 0.0;
        self.step = 1.0 / (secs * sr).max(1.0);
        self
    }
    /// Stay up for `secs` before falling.
    pub fn hold(mut self, secs: f32, sr: f32) -> Env {
        self.hold = (secs * sr) as u32;
        self
    }
    #[inline]
    pub fn step(&mut self) -> f32 {
        let v = (self.body + self.tail) * self.rise;
        if self.rise < 1.0 {
            self.rise = (self.rise + self.step).min(1.0);
        }
        if self.hold > 0 {
            self.hold -= 1;
        } else {
            self.body *= self.body_k;
            self.tail *= self.tail_k;
        }
        v
    }
    /// The next tick's worth of steps at once.
    #[inline]
    pub fn fill(&mut self) -> Tick {
        if self.rise < 1.0 || self.hold > 0 {
            return std::array::from_fn(|_| self.step());
        }
        let mut out = falling(&mut self.body, self.body_k);
        if self.tail != 0.0 {
            let tail = falling(&mut self.tail, self.tail_k);
            out.iter_mut().zip(tail).for_each(|(o, t)| *o += t);
        }
        out
    }
    /// Once per control tick: let go of what has faded for good.
    pub fn tick(&mut self) {
        done(&mut self.body);
        done(&mut self.tail);
    }
    /// What is left to fall from, whether or not it has risen yet.
    pub fn left(&self) -> f32 {
        self.body + self.tail
    }
}

// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Wave {
    Sine,
    Triangle,
    Square,
    /// The triangle of an 8-bit console: sixteen levels, climbed in steps.
    Steps,
}

/// **An oscillator falling in pitch** — the analogue drum voice. Two sweeps
/// run at once, a fast one for the attack and a slow one for the drop, and a
/// sine may bend its phase (FM).
#[derive(Clone, Copy)]
pub struct Osc {
    pub wave: Wave,
    phase: f32,
    inc: f32,
    sweep: [(f32, f32); 2],
    mod_phase: f32,
    ratio: f32,
    index: f32,
    index_k: f32,
    index_floor: f32,
    pub env: Env,
    pub gain: f32,
}

impl Osc {
    pub const OFF: Osc = Osc {
        wave: Wave::Sine,
        phase: 0.0,
        inc: 0.0,
        sweep: [(0.0, 0.0); 2],
        mod_phase: 0.0,
        ratio: 0.0,
        index: 0.0,
        index_k: 0.0,
        index_floor: 0.0,
        env: Env::OFF,
        gain: 0.0,
    };

    pub fn new(hz: f32, gain: f32, env: Env, sr: f32) -> Osc {
        Osc {
            inc: (hz / sr).min(0.45),
            gain,
            env,
            ..Osc::OFF
        }
    }
    pub fn wave(&mut self, wave: Wave) -> &mut Self {
        self.wave = wave;
        self
    }
    /// Start `above` times the pitch *over* the pitch, and relax onto it with
    /// time constant `secs`. Two of these may run together.
    pub fn sweep(&mut self, above: f32, secs: f32, sr: f32) -> &mut Self {
        let n = (self.sweep[0].0 != 0.0) as usize;
        self.sweep[n] = (above, relax(secs, sr));
        self
    }
    /// Frequency modulation: a sine at `ratio` times the pitch, bending the
    /// phase by `index` radians at first and `floor` of that in the end.
    ///
    /// The index is held to what keeps the sidebands (Carson's rule) below
    /// Nyquist, or below hearing if that is lower, so the sound is band-limited by construction rather than by
    /// oversampling.
    pub fn fm(&mut self, ratio: f32, index: f32, secs: f32, floor: f32, sr: f32) -> &mut Self {
        let fm = (self.inc * ratio).max(1e-6);
        let top = (21_000.0 / sr).min(0.47);
        let most = ((top - self.inc) / fm - 1.0).max(0.0);
        let index = index.min(most);
        self.ratio = ratio;
        self.index = index * (1.0 - floor) / TAU;
        self.index_floor = index * floor / TAU;
        self.index_k = relax(secs, sr);
        self
    }
    /// How loud it can still be.
    pub fn left(&self) -> f32 {
        self.gain * self.env.left()
    }
    /// Once per control tick: let go of what has faded for good.
    pub fn tick(&mut self) {
        self.env.tick();
        done(&mut self.sweep[0].0);
        done(&mut self.sweep[1].0);
        done(&mut self.index);
    }
    /// Add this oscillator to `out`. `rate` is the pitch bend, a ratio.
    pub fn add(&mut self, out: &mut Tick, rate: f32) {
        let inc = self.inc * rate;
        // How far it goes in its cycle sample by sample, and so where it is.
        let [(s0, k0), (s1, k1)] = &mut self.sweep;
        let (fast, slow) = (falling(s0, *k0), falling(s1, *k1));
        let mut by = [0.0f32; TICK];
        for i in 0..TICK {
            let dt = inc * (1.0 + fast[i] + slow[i]);
            by[i] = if dt < 0.45 { dt } else { 0.45 };
        }
        let mut at = [0.0f32; TICK];
        let mut phase = self.phase;
        for (at, by) in at.iter_mut().zip(&by) {
            *at = phase;
            phase += by;
        }
        let turn = |phase: f32| phase - (phase as i32) as f32;

        let mut v = [0.0f32; TICK];
        match self.wave {
            Wave::Sine => {
                if self.ratio > 0.0 {
                    let index = falling(&mut self.index, self.index_k);
                    for i in 0..TICK {
                        let gone = (at[i] - self.phase) * self.ratio;
                        at[i] += (index[i] + self.index_floor) * sine(self.mod_phase + gone);
                    }
                    self.mod_phase = turn(self.mod_phase + (phase - self.phase) * self.ratio);
                }
                for i in 0..TICK {
                    v[i] = sine(at[i]);
                }
            }
            // Harmonics fall as their square, so at a drum's pitch the corner
            // needs no help.
            Wave::Triangle => {
                for i in 0..TICK {
                    v[i] = 4.0 * off_whole(at[i] + 0.25).abs() - 1.0;
                }
            }
            Wave::Square => {
                (0..TICK).for_each(|i| v[i] = square_blep(turn(at[i]), by[i], 0.5));
            }
            Wave::Steps => (0..TICK).for_each(|i| v[i] = steps(turn(at[i]), by[i])),
        }
        self.phase = turn(phase);
        let amp = self.env.fill();
        for i in 0..TICK {
            out[i] += v[i] * self.gain * amp[i];
        }
    }
}

/// A triangle in sixteen levels, each step rounded off so it does not alias.
#[inline]
fn steps(phase: f32, dt: f32) -> f32 {
    let level = |i: i32| {
        let i = (i & 31) as f32;
        let l = if i < 16.0 { i } else { 31.0 - i };
        l * (2.0 / 15.0) - 1.0
    };
    // Started halfway up, so a drum's first sample is near zero.
    let at = (phase + 0.25) * 32.0;
    let i = at as i32;
    let (t, dt) = (at - i as f32, (dt * 32.0).min(0.5));
    let here = level(i);
    let edge = if t < dt {
        here - level(i - 1)
    } else {
        level(i + 1) - here
    };
    here + edge * 0.5 * poly_blep(t, dt)
}

// ---------------------------------------------------------------------------

/// How many modes one drum may ring at.
pub const MODES: usize = GROUPS * 4;
/// They are worked out in fours.
const GROUPS: usize = 5;
type Four = [f32; 4];

/// `a·x + b·y + c·z`, four at once: a step of a ringing mode and of a filter
/// are both this and little else.
#[inline]
fn blend(a: &Four, x: &Four, b: &Four, y: &Four, c: &Four, z: &Four) -> Four {
    [
        a[0] * x[0] + b[0] * y[0] + c[0] * z[0],
        a[1] * x[1] + b[1] * y[1] + c[1] * z[1],
        a[2] * x[2] + b[2] * y[2] + c[2] * z[2],
        a[3] * x[3] + b[3] * y[3] + c[3] * z[3],
    ]
}

/// **A struck object**: a set of frequencies, each ringing down at its own
/// rate. A skin has a handful, a cymbal as many as there is room for. Each
/// mode is a phasor turned a little and shrunk a little every sample.
#[derive(Clone, Copy)]
pub struct Modes {
    n: usize,
    /// How many groups of four still have something in them.
    awake: usize,
    re: [Four; GROUPS],
    im: [Four; GROUPS],
    cos: [Four; GROUPS],
    sin: [Four; GROUPS],
    inc: [f32; MODES],
    fall: [f32; MODES],
    /// How far above its pitch a hard-struck skin starts, and how it relaxes.
    glide: f32,
    glide_k: f32,
    rate: f32,
    /// How much of the voice's noise is fed *into* the modes, for something
    /// that is scraped or rattled rather than struck once.
    pub excite: f32,
}

impl Modes {
    pub const OFF: Modes = Modes {
        n: 0,
        awake: 0,
        re: [[0.0; 4]; GROUPS],
        im: [[0.0; 4]; GROUPS],
        cos: [[0.0; 4]; GROUPS],
        sin: [[0.0; 4]; GROUPS],
        inc: [0.0; MODES],
        fall: [0.0; MODES],
        glide: 0.0,
        glide_k: 0.0,
        rate: 1.0,
        excite: 0.0,
    };

    /// One more mode. Silently left out above Nyquist, or past the last place.
    /// `turn` is where in its cycle it starts: 0 for a skin, whose modes all
    /// leave from rest; anything for a cymbal, whose modes would otherwise add
    /// up to a click.
    pub fn push(&mut self, hz: f32, gain: f32, secs: f32, turn: f32, sr: f32) {
        let inc = hz / sr;
        if self.n == MODES || inc >= 0.46 {
            return;
        }
        let i = self.n;
        self.n += 1;
        self.inc[i] = inc;
        self.fall[i] = fall(secs, sr);
        self.awake = i / 4 + 1;
        self.re[i / 4][i % 4] = gain * sine(turn + 0.25);
        self.im[i / 4][i % 4] = gain * sine(turn);
        self.tune(i);
    }
    /// Start `above` over the pitch and relax onto it.
    pub fn glide(&mut self, above: f32, secs: f32, sr: f32) {
        self.glide = above;
        self.glide_k = relax(secs, sr / super::voice::TICK as f32);
        (0..self.n).for_each(|i| self.tune(i));
    }
    fn tune(&mut self, i: usize) {
        let at = (self.inc[i] * self.rate * (1.0 + self.glide)).min(0.48);
        self.cos[i / 4][i % 4] = sine(at + 0.25) * self.fall[i];
        self.sin[i / 4][i % 4] = sine(at) * self.fall[i];
    }
    /// Once per control tick: follow the glide and the pitch bend.
    pub fn tick(&mut self, rate: f32) {
        for x in self.re[..self.awake].iter_mut().flatten() {
            done(x);
        }
        for x in self.im[..self.awake].iter_mut().flatten() {
            done(x);
        }
        // One being rattled may be woken again.
        while self.excite == 0.0 && self.awake > 0 && {
            let last = self.awake - 1;
            self.re[last] == [0.0; 4] && self.im[last] == [0.0; 4]
        } {
            self.awake -= 1;
        }
        if self.awake == 0 || (self.glide == 0.0 && rate == self.rate) {
            return;
        }
        self.rate = rate;
        self.glide *= self.glide_k;
        if self.glide.abs() < 1e-4 {
            self.glide = 0.0;
        }
        (0..self.n).for_each(|i| self.tune(i));
    }
    /// How loud it can still be.
    pub fn left(&self) -> f32 {
        let re = self.re[..self.awake].iter().flatten();
        let im = self.im[..self.awake].iter().flatten();
        re.zip(im)
            .fold(0.0, |m, (re, im)| m.max(re.abs() + im.abs()))
    }
    /// Add the ringing to `out`, driven by `hit` (the voice's noise).
    pub fn add(&mut self, out: &mut Tick, hit: &Tick) {
        let awake = self.awake;
        if awake == 0 {
            return;
        }
        for (o, h) in out.iter_mut().zip(hit) {
            let push = h * self.excite;
            let push = [push; 4];
            let mut sum = [0.0f32; 4];
            for g in 0..awake {
                let (re, im) = (self.re[g], self.im[g]);
                let (cos, sin) = (&self.cos[g], &self.sin[g]);
                let back = [-sin[0], -sin[1], -sin[2], -sin[3]];
                sum = [
                    sum[0] + im[0],
                    sum[1] + im[1],
                    sum[2] + im[2],
                    sum[3] + im[3],
                ];
                self.re[g] = blend(&re, cos, &im, &back, &push, cos);
                self.im[g] = blend(&re, sin, &im, cos, &push, sin);
            }
            *o += (sum[0] + sum[2]) + (sum[1] + sum[3]);
        }
    }
}

// ---------------------------------------------------------------------------

/// **Six square waves** at unrelated pitches: what an analogue machine makes
/// its metal from. Raw here; a [`Band`] filters out the part that is wanted.
///
/// Eight places, of which six are used, because eight are two fours.
#[derive(Clone, Copy)]
pub struct Metal {
    phase: [f32; 8],
    inc: [f32; 8],
    gain: [f32; 8],
}

impl Metal {
    pub const OFF: Metal = Metal {
        phase: [0.0; 8],
        inc: [0.1; 8],
        gain: [0.0; 8],
    };
    pub fn new(hz: &[f32], tune: f32, sr: f32, rng: &mut Rng) -> Metal {
        let mut m = Metal::OFF;
        for (i, f) in hz.iter().take(6).enumerate() {
            m.inc[i] = (f * tune / sr).min(0.4);
            // The oscillators of a real one never stop, so a hit lands
            // anywhere in their cycles.
            m.phase[i] = rng.unit().min(0.999);
            m.gain[i] = 0.4;
        }
        m
    }
    pub fn on(&self) -> bool {
        self.gain[0] > 0.0
    }
    pub fn fill(&mut self, out: &mut Tick, rate: f32) {
        let mut phase = self.phase;
        let dt = self.inc.map(|inc| (inc * rate).min(0.45));
        let per = dt.map(|dt| 1.0 / dt);
        for o in out {
            let mut v = [0.0f32; 8];
            for i in 0..8 {
                // Both halves of the cycle are the same but for the sign, so
                // ask only how far it is from the edge before and the edge
                // after. Within a sample of one, the step is rounded off
                // (PolyBLEP), or it would alias.
                let p = phase[i];
                let late = p >= 0.5;
                let q = if late { p - 0.5 } else { p };
                let sign = if late { -self.gain[i] } else { self.gain[i] };
                let before = 1.0 - q * per[i];
                let after = 1.0 - (0.5 - q) * per[i];
                let before = if before > 0.0 { before } else { 0.0 };
                let after = if after > 0.0 { after } else { 0.0 };
                v[i] = sign * (1.0 - before * before - after * after);
                let p = p + dt[i];
                phase[i] = if p >= 1.0 { p - 1.0 } else { p };
            }
            let four = [v[0] + v[4], v[1] + v[5], v[2] + v[6], v[3] + v[7]];
            *o += (four[0] + four[2]) + (four[1] + four[3]);
        }
        self.phase = phase;
    }
}

// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum Pass {
    Low,
    Band,
    High,
}

/// A two-pole state-variable filter (the trapezoidal one, which keeps its
/// tuning near Nyquist and stays put whatever it is asked).
///
/// Multiplied out: what it holds next and what it gives now are each so much
/// of `[first state, second state, input]`. That is the shortest way from one
/// sample to the next, and the next is what it would otherwise wait for.
#[derive(Clone, Copy)]
pub struct Svf {
    held: [f32; 2],
    next: [[f32; 3]; 2],
    gives: [f32; 3],
}

impl Svf {
    pub fn new(pass: Pass, hz: f32, q: f32, sr: f32) -> Svf {
        let g = (std::f32::consts::PI * (hz / sr).clamp(1e-5, 0.48)).tan();
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * g * a1);
        // How much of the input, of the band and of the low part is heard.
        let [x, band, low] = match pass {
            Pass::Low => [0.0, 0.0, 1.0],
            // Unity at the peak, whatever the width.
            Pass::Band => [0.0, k, 0.0],
            Pass::High => [1.0, -k, -1.0],
        };
        Svf {
            held: [0.0; 2],
            next: [
                [2.0 * a1 - 1.0, -2.0 * a2, 2.0 * a2],
                [2.0 * a2, 1.0 - 2.0 * a3, 2.0 * a3],
            ],
            gives: [
                band * a1 + low * a2,
                low * (1.0 - a3) - band * a2,
                x + band * a2 + low * a3,
            ],
        }
    }
    #[inline]
    pub fn step(&mut self, x: f32) -> f32 {
        let [a, b] = self.held;
        let of = |w: &[f32; 3]| (a * w[0] + b * w[1]) + x * w[2];
        self.held = [of(&self.next[0]), of(&self.next[1])];
        of(&self.gives)
    }
    /// Let go of what is too little to matter, for a filter that is left on.
    #[inline]
    pub fn settle(&mut self) {
        self.held = self.held.map(crate::fd);
    }
}

/// Two filters in series, either of which may not be there.
pub fn filter(pair: &mut [Option<Svf>; 2], buf: &mut Tick) {
    match pair {
        [Some(a), Some(b)] => {
            let (mut f, mut g) = (*a, *b);
            buf.iter_mut().for_each(|x| *x = g.step(f.step(*x)));
            (*a, *b) = (f, g);
        }
        [Some(a), None] | [None, Some(a)] => {
            let mut f = *a;
            buf.iter_mut().for_each(|x| *x = f.step(*x));
            *a = f;
        }
        [None, None] => {}
    }
}

/// **Four filters side by side**, one for each band of a voice, for the price
/// of one.
#[derive(Clone, Copy)]
pub struct Filters {
    held: [Four; 2],
    next: [[Four; 3]; 2],
    gives: [Four; 3],
}

impl Filters {
    pub const OFF: Filters = Filters {
        held: [[0.0; 4]; 2],
        next: [[[0.0; 4]; 3]; 2],
        // All of the input and nothing else.
        gives: [[0.0; 4], [0.0; 4], [1.0; 4]],
    };
    pub fn new(four: [Option<Svf>; 4]) -> Filters {
        let mut all = Filters::OFF;
        for (i, f) in four.iter().enumerate() {
            let Some(f) = f else { continue };
            for w in 0..3 {
                all.next[0][w][i] = f.next[0][w];
                all.next[1][w][i] = f.next[1][w];
                all.gives[w][i] = f.gives[w];
            }
        }
        all
    }
    #[inline]
    fn step(&mut self, x: Four) -> Four {
        let [a, b] = self.held;
        let [p, q] = &self.next;
        let g = &self.gives;
        self.held = [
            blend(&a, &p[0], &b, &p[1], &x, &p[2]),
            blend(&a, &q[0], &b, &q[1], &x, &q[2]),
        ];
        blend(&a, &g[0], &b, &g[1], &x, &g[2])
    }
    /// Once per control tick: let go of what has faded for good.
    pub fn tick(&mut self) {
        self.held.iter_mut().flatten().for_each(done);
    }
}

/// How a band's level moves *within* its envelope.
#[derive(Clone, Copy)]
pub enum Grain {
    Smooth,
    /// A few short bursts before the envelope proper starts: many hands.
    Bursts {
        left: u32,
        every: u32,
        at: u32,
        level: f32,
        k: f32,
    },
    /// A tooth every so often, speeding up or slowing down: a scraper.
    Teeth {
        every: f32,
        stretch: f32,
        at: f32,
        level: f32,
        k: f32,
    },
    /// Beads landing at random, `odds` of one each sample.
    Beads {
        odds: f32,
        level: f32,
        k: f32,
    },
}

/// **A band of noise** (or of [`Metal`]): filtered, shaped, and perhaps broken
/// into grains. Snares, claps, hats, shakers and sticks are mostly these.
#[derive(Clone, Copy)]
pub struct Band {
    pub noise: f32,
    pub metal: f32,
    pub f: [Option<Svf>; 2],
    pub grain: Grain,
    pub env: Env,
    pub gain: f32,
    /// What its beads fall by: its own, so that nothing depends on whose turn
    /// it is.
    pub rng: Rng,
}

impl Band {
    pub const OFF: Band = Band {
        noise: 1.0,
        metal: 0.0,
        f: [None; 2],
        grain: Grain::Smooth,
        env: Env::OFF,
        gain: 0.0,
        rng: Rng::ZERO,
    };
    pub fn new(gain: f32, env: Env) -> Band {
        Band {
            gain,
            env,
            ..Band::OFF
        }
    }
    /// One more filter in series (there is room for two).
    pub fn through(&mut self, f: Svf) -> &mut Self {
        let n = self.f[0].is_some() as usize;
        self.f[n] = Some(f);
        self
    }
    /// How much of the squares, rather than of the noise, is in it.
    pub fn metal(&mut self, share: f32) -> &mut Self {
        self.metal = share;
        self.noise = 1.0 - share;
        self
    }
    pub fn grain(&mut self, g: Grain) -> &mut Self {
        self.grain = g;
        self
    }
    /// How loud it can still be.
    pub fn left(&self) -> f32 {
        self.gain * self.env.left()
    }
    /// What goes into its filters: its noise and its metal, at its level.
    ///
    /// Shaped *before* the filters, because a filter rings a little, and what
    /// it rings with is what makes an edge sound struck.
    pub fn raw(&mut self, hiss: &Tick, metal: &Tick) -> Tick {
        let mut out = self.level();
        for i in 0..TICK {
            out[i] *= (hiss[i] * self.noise + metal[i] * self.metal) * self.gain;
        }
        out
    }
    /// Its envelope, broken up by its grain.
    fn level(&mut self) -> Tick {
        let env = &mut self.env;
        match &mut self.grain {
            Grain::Smooth | Grain::Bursts { left: 0, .. } => env.fill(),
            Grain::Bursts {
                left,
                every,
                at,
                level,
                k,
            } => std::array::from_fn(|_| {
                if *left == 0 {
                    return env.step();
                }
                let v = *level;
                *level *= *k;
                *at += 1;
                if *at >= *every {
                    (*at, *level) = (0, 1.0);
                    *left -= 1;
                }
                v
            }),
            Grain::Teeth {
                every,
                stretch,
                at,
                level,
                k,
            } => {
                let mut out = env.fill();
                for o in &mut out {
                    *o *= *level;
                    *level *= *k;
                    *at += 1.0;
                    if *at >= *every {
                        *at -= *every;
                        *every *= *stretch;
                        *level = 1.0;
                    }
                }
                out
            }
            Grain::Beads { odds, level, k } => {
                let mut out = env.fill();
                for o in &mut out {
                    *o *= *level;
                    *level *= *k;
                    if self.rng.unit() < *odds {
                        *level = (*level + 0.35 + 0.65 * self.rng.unit()).min(1.5);
                    }
                }
                out
            }
        }
    }
}

/// Add a voice's bands to `out`, through both rows of their filters.
pub fn band_sum(out: &mut Tick, raw: &[Tick; 4], rows: &mut [Filters; 2]) {
    let [mut f, mut g] = *rows;
    for (i, o) in out.iter_mut().enumerate() {
        let v = g.step(f.step([raw[0][i], raw[1][i], raw[2][i], raw[3][i]]));
        *o += (v[0] + v[2]) + (v[1] + v[3]);
    }
    *rows = [f, g];
}

/// **The noise itself.** White, or held at a lower rate, or held and either
/// up or down — the shift register of an 8-bit console. A step that lands
/// between two samples is averaged across them, which is what keeps the held
/// kinds from aliasing.
#[derive(Clone, Copy)]
pub struct Hiss {
    /// Steps per sample. 1 or more is plain white.
    pub rate: f32,
    pub bits: bool,
    at: f32,
    value: f32,
    gain: f32,
}

impl Hiss {
    pub const OFF: Hiss = Hiss {
        rate: 1.0,
        bits: false,
        at: 0.0,
        value: 0.0,
        gain: 1.0,
    };
    pub fn new(sr: f32) -> Hiss {
        Hiss {
            // White noise spreads the same power up to Nyquist, so the part of
            // it a given filter lets through shrinks as the sample rate grows.
            gain: (sr / 48_000.0).sqrt(),
            ..Hiss::OFF
        }
    }
    pub fn held(&mut self, hz: f32, bits: bool, sr: f32) {
        self.rate = (hz / sr).min(1.0);
        self.bits = bits;
        self.gain = if self.rate >= 1.0 { self.gain } else { 1.0 };
    }
    pub fn fill(&mut self, out: &mut Tick, rng: &mut Rng) {
        if self.rate >= 1.0 && !self.bits {
            for o in out {
                *o = rng.white() * self.gain;
            }
            return;
        }
        for o in out {
            self.at += self.rate;
            if self.at >= 1.0 {
                self.at -= 1.0;
                let next = match self.bits {
                    true => (rng.draw() >> 31) as f32 * 1.2 - 0.6,
                    false => rng.white(),
                };
                let late = self.at / self.rate;
                *o = (self.value * (1.0 - late) + next * late) * self.gain;
                self.value = next;
            } else {
                *o = self.value * self.gain;
            }
        }
    }
}
