//! **From what is known about a string to what makes one**: how long it rings,
//! how much sooner its highs go and how stiff it is, worked out as the filters
//! that go round with the wave.
//!
//! * **Losses.** A string's partial at `f` dies at a rate of about
//!   `a + b f + c f³` (air, friction inside, bending: Woodhouse, *Plucked
//!   guitar transients*, 2004, after Cuesta and Valette). A filter of one pole
//!   follows that closely where it matters, and has one answer for two times:
//!   how long the fundamental takes, and how long a partial at
//!   [`HIGH`] takes (Välimäki, Huopaniemi, Karjalainen and Jánosy 1996).
//!   Above that it is too strict with a steel string over a pickup, where a
//!   partial at 8 kHz was measured to last half as long as one at 4 kHz and not
//!   a quarter. For those only some of the wave goes through the filter
//!   ([`Wants::knee`]), and what is lost stops growing.
//! * **Stiffness.** The partials of a stiff string are at
//!   `n f √(1 + B n²)` (Fletcher 1964), so the high ones must go round sooner.
//!   A few identical sections of allpass do that (Van Duyne and Smith 1994);
//!   which, is found here by halving, from where partial number `n` belongs.
//! * **Tuning.** What is left of a period when both have had their share is
//!   the length of the delay, so a string is in tune whatever it is made of.

use std::f64::consts::{PI, TAU};

/// Where a string's second decay time is given, in hertz.
pub const HIGH: f64 = 4000.0;
/// The most sections of allpass a string has.
pub const SECTIONS: usize = 8;
/// And the most the bass strings of a piano have: see [`Wants::allpass`].
pub const MANY: usize = 32;
/// The shortest delay the reading can make.
pub const SHORTEST: f64 = 3.0;

/// How a string is to behave.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wants {
    /// Samples a second.
    pub rate: f64,
    /// Hertz, of the first partial.
    pub pitch: f64,
    /// Fletcher's `B`.
    pub stiff: f64,
    /// Seconds for the first partial to fall by 60 dB.
    pub ring: f64,
    /// The same at [`HIGH`], for a string much lower than that.
    pub high: f64,
    /// Where the losses stop growing, in hertz; 0 for nowhere.
    pub knee: f64,
    /// Sections of allpass to spend on it.
    pub sections: usize,
}

/// What does it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Fit {
    /// Samples of delay, with a fraction.
    pub delay: f64,
    /// The loss: `y = g ((1 - m) x + m l)`, with `l = (1 - p) x + p l`.
    pub g: f32,
    pub p: f32,
    pub m: f32,
    /// The allpass, `sections` times over.
    pub c: f32,
    pub sections: usize,
    /// Samples a wave at the string's pitch spends in the filters.
    pub inside: f64,
}

/// What one section of allpass delays a wave of `w` radians a sample by.
fn bend(c: f64, sin: f64, cos: f64, w: f64) -> f64 {
    1.0 - 2.0 / w * (c * sin / (1.0 + c * cos)).atan()
}

/// The loss for two gains a period: `low` at `w0`, `high` at `wh`.
fn loss(low: f64, high: f64, w0: f64, wh: f64) -> (f64, f64) {
    let (c0, ch) = (w0.cos(), wh.cos());
    let r = (high / low).powi(2).min(0.999_999);
    let q = ((c0 - r * ch) / (1.0 - r)).max(1.0);
    let p = (q - (q * q - 1.0).sqrt()).clamp(0.0, 0.98);
    let g = |p: f64| low * (1.0 - 2.0 * p * c0 + p * p).sqrt() / (1.0 - p);
    // At no frequency at all the gain is `g`: more than one would grow, and
    // hardly less would leave whatever a bow has pushed the string aside by
    // going round for minutes after it is silent. A high string that is to lose
    // its highs faster than that allows keeps some of them, and its pitch lasts
    // as long as it should.
    let most = low.powf(0.15).min(0.999_995);
    if g(p) <= most {
        return (g(p), p);
    }
    let k = (low / most).powi(2);
    let b = (1.0 - k * c0) / (1.0 - k);
    let p = (b - (b * b - 1.0).max(0.0).sqrt()).clamp(0.0, p);
    (g(p).min(most), p)
}

/// What a filter of one pole takes away from a wave of `w`: both parts of
/// `1 - (1 - p) / (1 - p z)`, and their squares.
fn takes(p: f64, w: f64) -> (f64, f64, f64) {
    let (re, im) = (1.0 - p * w.cos(), p * w.sin());
    let by = (1.0 - p) / (re * re + im * im);
    let (a, b) = (1.0 - by * re, by * im);
    (a, b, a * a + b * b)
}

/// The same two gains with the pole at `p`, and how much goes through it. Only
/// for a `p` higher than [`loss`] would have: with everything through it, that
/// loses more than it should, so there is an answer between that and nothing.
fn shelf(low: f64, high: f64, w0: f64, wh: f64, p: f64) -> (f64, f64) {
    let (a0, _, s0) = takes(p, w0);
    let (ah, _, sh) = takes(p, wh);
    // |1 - m D|² = 1 - 2 m a + m² s
    let part = |a: f64, s: f64, r: f64| (a - (a * a - s * (1.0 - r)).max(0.0).sqrt()) / s;
    let r = (high / low).powi(2).min(0.999_999);
    let m = part(ah - r * a0, sh - r * s0, r).clamp(0.0, 1.0);
    let g = |m: f64| low / (1.0 - 2.0 * m * a0 + m * m * s0).sqrt();
    let most = low.powf(0.15).min(0.999_995);
    if g(m) <= most {
        return (g(m), m);
    }
    let m = part(a0, s0, (low / most).powi(2)).clamp(0.0, m);
    (g(m).min(most), m)
}

impl Wants {
    /// Seconds to fall by 60 dB at `f`.
    fn ring_at(&self, f: f64) -> f64 {
        let (slow, fast) = (1.0 / self.ring, 1.0 / self.high.min(self.ring));
        let x = (f * f - self.pitch * self.pitch) / (HIGH * HIGH);
        1.0 / (slow + (fast - slow) * x.max(0.0))
    }

    /// Where partial `n` belongs.
    fn partial(&self, n: f64) -> f64 {
        n * self.pitch * ((1.0 + self.stiff * n * n) / (1.0 + self.stiff)).sqrt()
    }

    pub fn fit(&self) -> Fit {
        let period = self.rate / self.pitch;
        let w0 = (TAU * self.pitch / self.rate).min(0.9 * PI);
        let gain = |t: f64| 10f64.powf(-3.0 * period / (self.rate * t.max(1e-3)));
        // Asked at `HIGH`, or two octaves up for a string that is there itself.
        let top = HIGH.max(3.0 * self.pitch).min(0.42 * self.rate);
        let top = top.max(1.2 * self.pitch);
        let (low, high) = (gain(self.ring), gain(self.ring_at(top)));
        let wh = TAU * top / self.rate;
        let (mut g, mut p) = loss(low, high, w0, wh);
        let (sin, cos) = w0.sin_cos();
        let mut in_loss = (p * sin / (1.0 - p * cos)).atan() / w0;
        let mut m = 1.0;
        // Past the knee one pole is what it takes to lose that much.
        let knee = (-TAU * self.knee / self.rate).exp();
        if self.knee > 0.0 && p < knee {
            p = knee;
            (g, m) = shelf(low, high, w0, wh, p);
            let (a, b, _) = takes(p, w0);
            in_loss = (m * b).atan2(1.0 - m * a) / w0;
        }

        let mut fit = Fit {
            g: g as f32,
            p: p as f32,
            m: m as f32,
            inside: in_loss,
            ..Fit::default()
        };
        let room = period - in_loss - SHORTEST.max(0.6 * period);
        if self.stiff > 1e-7 && self.sections > 0 {
            let sections = self.sections.next_power_of_two().min(MANY);
            let c = self.allpass(sections, room);
            if c < -1e-4 {
                fit.c = c as f32;
                fit.sections = sections;
                fit.inside += sections as f64 * bend(c, sin, cos, w0);
            }
        }
        fit.delay = (period - fit.inside).max(SHORTEST);
        fit
    }

    /// The allpass that puts the sixteenth partial where it belongs, or a lower
    /// one if the string is high or very stiff: the ones below it are then
    /// within a few cents, and those above lag behind, where nobody follows
    /// them one by one. None of it if there is no `room`.
    ///
    /// That will not do for the lowest strings of a piano. Their fortieth
    /// partial is a tone sharp and is as loud as any, and a wave made of
    /// partials that all go round together is one sharp bend passing the bridge
    /// thirty times a second, which is a buzz; on the string the high ones run
    /// ahead until the bend is spread over the whole of it, and that is the
    /// sound of a bass string. More sections, with the partial that is put
    /// right further up, do it: sixteen put the thirty-second right, thirty-two
    /// the forty-eighth.
    fn allpass(&self, sections: usize, room: f64) -> f64 {
        let n = match sections > SECTIONS {
            true => (4000.0 / self.pitch)
                .min((0.5 / self.stiff).sqrt())
                .clamp(3.0, 1.5 * sections as f64),
            false => (4000.0 / self.pitch)
                .min((0.06 / self.stiff).sqrt())
                .clamp(3.0, 16.0),
        };
        let at = self.partial(n).min(0.4 * self.rate);
        if at <= 1.5 * self.pitch {
            return 0.0;
        }
        // How much sooner than the first it has to be round, in samples.
        let sooner = self.rate * (1.0 / self.pitch - n / self.partial(n));
        let (w1, wn) = (TAU * self.pitch / self.rate, TAU * at / self.rate);
        let ((s1, c1), (sn, cn)) = (w1.sin_cos(), wn.sin_cos());
        let each = sooner / sections as f64;
        let most = room / sections as f64;
        let (mut lo, mut hi) = (-0.992, 0.0);
        for _ in 0..26 {
            let c = 0.5 * (lo + hi);
            let first = bend(c, s1, c1, w1);
            match first - bend(c, sn, cn, wn) > each || first > most {
                true => lo = c,
                false => hi = c,
            }
        }
        match hi {
            c if bend(c, s1, c1, w1) > most => 0.0,
            c => c,
        }
    }
}
