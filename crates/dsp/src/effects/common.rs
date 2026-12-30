//! What the effects share: decibels, the cookbook filters, a sine, a read
//! between two samples, and [`Glide`], which is how a knob that is turned does
//! not click.

use std::f32::consts::TAU;

/// How long a turned knob takes to arrive, in seconds.
pub(crate) const GLIDE: f32 = 0.02;

/// A value on its way to where it was last put, in a straight line. At rest it
/// is *exactly* where it was put, so a setting nobody moves sounds the same as
/// one that cannot glide.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glide {
    now: f32,
    to: f32,
    step: f32,
    left: u32,
}

impl Glide {
    pub(crate) const fn at(v: f32) -> Self {
        Self {
            now: v,
            to: v,
            step: 0.0,
            left: 0,
        }
    }

    /// Go to `to` in `over` samples; at once for none, also if it is on its way
    /// there already.
    pub(crate) fn go(&mut self, to: f32, over: u32) {
        if over == 0 {
            *self = Self::at(to);
        } else if to != self.to {
            self.to = to;
            self.left = over;
            self.step = (to - self.now) / over as f32;
        }
    }

    /// Be where it is going.
    pub(crate) fn arrive(&mut self) {
        *self = Self::at(self.to);
    }

    /// Where it is going.
    pub(crate) fn to(&self) -> f32 {
        self.to
    }

    pub(crate) fn now(&self) -> f32 {
        self.now
    }

    pub(crate) fn still(&self) -> bool {
        self.left == 0
    }

    /// The next sample's value.
    #[inline]
    pub(crate) fn next(&mut self) -> f32 {
        if self.left > 0 {
            self.left -= 1;
            self.now = match self.left {
                0 => self.to,
                _ => self.now + self.step,
            };
        }
        self.now
    }

    /// The value `n` samples on.
    pub(crate) fn skip(&mut self, n: u32) -> f32 {
        match n < self.left {
            true => {
                self.left -= n;
                self.now += self.step * n as f32;
            }
            false => {
                self.left = 0;
                self.now = self.to;
            }
        }
        self.now
    }
}

/// A fade without corners: from 0 to 1 with both ends level.
#[inline]
pub(crate) fn ease(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

/// Where every setting of a processor is kept gliding: at once until the first
/// block, because a project being opened is not a knob being turned.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pace {
    over: u32,
    going: bool,
    /// Whether what is being set is to land as it always did, at once.
    pub(crate) at_once: bool,
}

impl Pace {
    pub(crate) fn prepare(&mut self, sr: f32) {
        self.over = (sr * GLIDE) as u32;
        self.going = false;
    }

    /// A block has been processed.
    pub(crate) fn begun(&mut self) {
        self.going = true;
    }

    /// How many samples a change takes now.
    pub(crate) fn over(&self) -> u32 {
        match self.going && !self.at_once {
            true => self.over,
            false => 0,
        }
    }
}

/// [`Plugin::set_param`](applause_plugin::Plugin::set_param) for an effect whose
/// `turn` glides: a parameter it always had, up to `$last`, lands at once while
/// nothing newer is in use, which is how every project made before there was
/// anything newer was rendered.
macro_rules! lands_as_it_did {
    ($last:expr) => {
        fn set_param(&mut self, id: u32, value: f32) {
            self.pace.at_once = id <= $last && self.is_plain();
            self.turn(id, value);
            self.pace.at_once = false;
        }
    };
}
pub(crate) use lands_as_it_did;

pub(crate) fn db2lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Flush denormals to zero — recirculating feedback paths (reverb/flanger) can
/// otherwise decay into denormal numbers that stall the FPU.
#[inline]
pub(crate) fn fd(x: f32) -> f32 {
    if x.abs() < 1e-20 {
        0.0
    } else {
        x
    }
}

/// Whether there is nothing in it at all.
#[inline]
pub(crate) fn is_silent(sound: &[f32]) -> bool {
    sound.iter().fold(0, |any, x| any | x.to_bits()) << 1 == 0
}

/// RBJ-cookbook biquad filter modes (also the `Filter` MODE param's enum order).
#[derive(Clone, Copy)]
pub(crate) enum FilterMode {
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
    pub(crate) fn from_index(i: u32) -> Self {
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
pub(crate) fn biquad_coeffs(
    mode: FilterMode,
    sr: f32,
    freq: f32,
    q: f32,
    gain_db: f32,
) -> [f32; 5] {
    let w0 = biquad_turn(sr, freq);
    biquad_from(mode, (w0.sin(), w0.cos()), q, 10f32.powf(gain_db / 40.0))
}

/// How far a sound of `freq` goes round from one sample to the next.
pub(crate) fn biquad_turn(sr: f32, freq: f32) -> f32 {
    TAU * (freq / sr.max(1.0)).clamp(1e-5, 0.49)
}

/// The same, of the sine and the cosine of [`biquad_turn`], and of the root of
/// the gain.
pub(crate) fn biquad_from(mode: FilterMode, (sn, cs): (f32, f32), q: f32, a: f32) -> [f32; 5] {
    let alpha = sn / (2.0 * q.max(1e-3));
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
pub(crate) struct Biquad {
    c: [f32; 5],
    pub(crate) l: BiquadState,
    pub(crate) r: BiquadState,
}
impl Biquad {
    pub(crate) fn set(&mut self, c: [f32; 5]) {
        self.c = c;
    }
    pub(crate) fn reset(&mut self) {
        self.l = BiquadState::default();
        self.r = BiquadState::default();
    }
    /// Both channels a sample at a time, so that two filters go through in the
    /// time of one. The sums are added up in the order they always were, which
    /// is what keeps an old project's last bit where it was.
    pub(crate) fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        Self::together([self], l, r);
    }

    /// What comes of [`process`](Self::process) with one of `list` after
    /// another, to the bit, in less than half the time. A filter waits for its
    /// own last output, which is most of what it costs; several of them, a
    /// sample through all before the next, wait at the same time.
    pub(crate) fn chain(mut list: &mut [Biquad], l: &mut [f32], r: &mut [f32]) {
        while let [a, b, c, d, rest @ ..] = list {
            Self::together([a, b, c, d], l, r);
            list = rest;
        }
        match list {
            [a, b, c] => Self::together([a, b, c], l, r),
            [a, b] => Self::together([a, b], l, r),
            [a] => Self::together([a], l, r),
            _ => {}
        }
    }

    #[inline(always)]
    fn together<const N: usize>(mut all: [&mut Biquad; N], l: &mut [f32], r: &mut [f32]) {
        let c = all.each_ref().map(|f| f.c);
        // `[x1, x2, y1, y2]` of each, left and right.
        let mut past = all.each_ref().map(|f| {
            [
                [f.l.x1, f.r.x1],
                [f.l.x2, f.r.x2],
                [f.l.y1, f.r.y1],
                [f.l.y2, f.r.y2],
            ]
        });
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let mut x = [*l, *r];
            for (&[b0, b1, b2, a1, a2], [x1, x2, y1, y2]) in c.iter().zip(&mut past) {
                let mut y = [0.0f32; 2];
                for k in 0..2 {
                    let out = b0 * x[k] + b1 * x1[k] + b2 * x2[k] - a1 * y1[k] - a2 * y2[k];
                    // Flush the recursive state to zero on denormals so a
                    // decaying IIR tail doesn't stall the FPU.
                    y[k] = fd(out);
                }
                (*x2, *x1) = (*x1, x);
                (*y2, *y1) = (*y1, y);
                x = y;
            }
            [*l, *r] = x;
        }
        for (f, [x1, x2, y1, y2]) in all.iter_mut().zip(past) {
            for (k, side) in [&mut f.l, &mut f.r].into_iter().enumerate() {
                *side = BiquadState {
                    x1: x1[k],
                    x2: x2[k],
                    y1: y1[k],
                    y2: y2[k],
                };
            }
        }
    }
}

/// One channel through one filter, for a test's own measuring.
#[cfg(test)]
pub(crate) fn run_biquad(c: &[f32; 5], st: &mut BiquadState, ch: &mut [f32]) {
    let mut both = Biquad::default();
    both.set(*c);
    both.l = *st;
    both.process(ch, &mut vec![0.0; ch.len()]);
    *st = both.l;
}

/// Both sides, further apart or nearer.
#[inline]
pub(crate) fn spread([l, r]: [f32; 2], width: f32) -> [f32; 2] {
    let (middle, side) = ((l + r) * 0.5, (l - r) * 0.5 * width);
    [middle + side, middle - side]
}

/// What to add within a sample of a jump from 1 to −1 so that it is not as
/// sharp: the first of the two samples a polynomial long. `t` is the phase,
/// `dt` how far it goes in a sample.
#[inline]
pub(crate) fn poly_blep(mut t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        return 0.0;
    }
    if t < dt {
        t /= dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// A pulse that is up for `duty` of the turn, less what that leaves it standing
/// off the middle, or every note would begin with a thump.
#[inline]
pub(crate) fn square_blep(phase: f32, dt: f32, duty: f32) -> f32 {
    let mut v = if phase < duty { 1.0 } else { -1.0 };
    v += poly_blep(phase, dt);
    let t2 = (phase - duty).rem_euclid(1.0);
    v -= poly_blep(t2, dt);
    v - (2.0 * duty - 1.0)
}

/// A sine LFO in [-1, 1], advanced per sample.
#[derive(Clone, Copy)]
pub(crate) struct Lfo {
    pub(crate) phase: f32,
}
impl Lfo {
    pub(crate) fn new(phase: f32) -> Self {
        Self { phase }
    }
    pub(crate) fn next(&mut self, rate_hz: f32, sr: f32) -> f32 {
        let v = (self.phase * TAU).sin();
        self.phase += (rate_hz / sr.max(1.0)).max(0.0);
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        v
    }
}

/// Linear-interpolated read from a ring buffer `delay` samples behind `write`.
pub(crate) fn read_frac(buf: &[f32], write: usize, delay: f32) -> f32 {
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

#[derive(Clone, Copy, Default)]
pub(crate) struct BiquadState {
    pub(crate) x1: f32,
    pub(crate) x2: f32,
    pub(crate) y1: f32,
    pub(crate) y2: f32,
}

/// One pole pair of a cut, 12 dB an octave without a hump, that can be moved
/// while it runs: the trapezoidal state-variable filter, both sides at once.
/// All the way open it is not there at all.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cut {
    high_pass: bool,
    /// Where it is all the way open, in Hz.
    open: f32,
    /// The corner, as its logarithm, so that it glides as it is heard.
    at: Glide,
    sr: f32,
    a: [f32; 3],
    memory: [[f32; 2]; 2],
    /// How much of it is heard: none while it is open, and all of it once it
    /// has gone anywhere.
    there: Glide,
    running: bool,
}

impl Cut {
    pub(crate) fn new(high_pass: bool, open: f32) -> Self {
        Self {
            high_pass,
            open,
            at: Glide::at(open.ln()),
            sr: 48_000.0,
            a: [0.0; 3],
            memory: [[0.0; 2]; 2],
            there: Glide::at(0.0),
            running: false,
        }
    }

    pub(crate) fn prepare(&mut self, sr: f32) {
        self.sr = sr;
        self.memory = [[0.0; 2]; 2];
        self.at = Glide::at(self.at.to());
        self.there = Glide::at(self.there.to());
        self.running = false;
        self.tune();
    }

    /// Put the corner at `hz`, `over` samples from now.
    pub(crate) fn go(&mut self, hz: f32, over: u32) {
        self.at.go(hz.ln(), over);
        self.there.go((hz != self.open) as u8 as f32, over);
        if self.at.still() {
            self.tune();
        }
    }

    /// Whether it lets everything by.
    pub(crate) fn is_open(&self) -> bool {
        self.there.still() && self.there.now() == 0.0
    }

    /// Whether it is where it was sent.
    pub(crate) fn is_still(&self) -> bool {
        self.there.still() && self.at.still()
    }

    fn tune(&mut self) {
        let hz = self.at.now().exp().min(self.sr * 0.49);
        let g = (std::f32::consts::PI * hz / self.sr).tan();
        let k = std::f32::consts::SQRT_2;
        let a1 = 1.0 / (1.0 + g * (g + k));
        self.a = [a1, g * a1, g * g * a1];
    }

    #[inline]
    pub(crate) fn step(&mut self, x: [f32; 2]) -> [f32; 2] {
        if self.is_open() {
            self.running = false;
            return x;
        }
        if !self.running {
            // As if it had been open all along.
            self.running = true;
            self.memory = match self.high_pass {
                true => [[0.0; 2]; 2],
                false => [[0.0; 2], x],
            };
            self.tune();
        }
        if !self.at.still() {
            self.at.next();
            self.tune();
        }
        let [a1, a2, a3] = self.a;
        let [band, low] = &mut self.memory;
        let mut out = [0.0; 2];
        for s in 0..2 {
            let v3 = x[s] - low[s];
            let v1 = a1 * band[s] + a2 * v3;
            let v2 = low[s] + a2 * band[s] + a3 * v3;
            band[s] = fd(2.0 * v1 - band[s]);
            low[s] = fd(2.0 * v2 - low[s]);
            out[s] = match self.high_pass {
                true => x[s] - std::f32::consts::SQRT_2 * v1 - v2,
                false => v2,
            };
        }
        let there = self.there.next();
        match there < 1.0 {
            true => [0, 1].map(|s| x[s] + (out[s] - x[s]) * ease(there)),
            false => out,
        }
    }
}

/// A soft limit on both sides that folds nothing back down: the mean of
/// `tanh` between one sample and the next, rather than its value at each.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Soft {
    last: [f64; 2],
    sum: [f64; 2],
}

impl Soft {
    /// `x` through `tanh(x · g) / g`: for `g` near nothing, `x`.
    #[inline]
    pub(crate) fn step(&mut self, x: [f32; 2], g: f32) -> [f32; 2] {
        let mut out = [0.0; 2];
        for s in 0..2 {
            let now = f64::from(x[s] * g);
            // ln cosh, without overflowing for what is loud.
            let a = now.abs();
            let sum = a + (-2.0 * a).exp().ln_1p() - std::f64::consts::LN_2;
            let by = now - self.last[s];
            let y = match by.abs() > 1e-4 {
                true => (sum - self.sum[s]) / by,
                false => (0.5 * (now + self.last[s])).tanh(),
            };
            (self.last[s], self.sum[s]) = (now, sum);
            out[s] = y as f32 / g;
        }
        out
    }
}

/// A read between samples from a ring buffer, `delay` behind `write`, by the
/// cubic through the four nearest: what a moving delay needs to stay bright.
/// `delay` is at least 2 and at most three short of the buffer.
#[inline]
pub(crate) fn read_cubic(buf: &[f32], write: usize, delay: f32) -> f32 {
    let len = buf.len();
    let whole = delay as usize;
    let f = delay - whole as f32;
    // Never more than once round, so no division.
    let wrap = |i: usize| if i >= len { i - len } else { i };
    let first = wrap(write + len + 1 - whole);
    let at = |older: usize| buf[wrap(first + len - older)];
    if f == 0.0 {
        return at(1);
    }
    // One newer, the two it is between, and one older.
    let (a, b, c, d) = (at(0), at(1), at(2), at(3));
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * f + c2) * f + c1) * f + b
}

/// One that stops when there is nothing left in it sounds as one that does not.
///
/// `work` makes one that stops go on for a block, and `is_empty` says whether
/// it would.
#[cfg(test)]
pub(crate) fn resting_is_not_heard<P: applause_plugin::Plugin>(
    of: &str,
    make: impl Fn() -> P,
    seconds: usize,
    work: impl Fn(&mut P),
    is_empty: impl Fn(&P) -> bool,
) {
    const RATE: usize = 48_000;
    let mut both = [make(), make()];
    let mut seed = 1u32;
    let (mut at, mut rested) = (0, 0);
    let noise = |at: usize| at < RATE / 4 || at >= (seconds + 1) * RATE;
    for block in [256, 64, 1, 300, 31].into_iter().cycle() {
        if at > (seconds + 2) * RATE {
            break;
        }
        let into: Vec<[f32; 2]> = (at..at + block)
            .map(|at| {
                let mut next = || {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    seed as f32 / u32::MAX as f32 - 0.5
                };
                if noise(at) {
                    [next(), next()]
                } else {
                    [0.0; 2]
                }
            })
            .collect();
        let out = both.each_mut().map(|p| {
            let mut l: Vec<f32> = into.iter().map(|x| x[0]).collect();
            let mut r: Vec<f32> = into.iter().map(|x| x[1]).collect();
            p.process(&mut l, &mut r, &[]);
            [l, r]
        });
        assert!(out[0] == out[1], "{of}: at {at}");
        rested += usize::from(is_empty(&both[0]));
        work(&mut both[1]);
        at += block;
    }
    assert!(rested > 100, "{of}: it rests for {rested} blocks");
}
