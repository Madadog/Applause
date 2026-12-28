//! **The filter**: six of them, solved so that they can be swept as fast as a
//! note can move them.
//!
//! All but the ladder are the same two integrators, read in different places
//! (a state-variable filter; twice over for the steep one). *Low 12* has
//! exactly the response of the filter the synth always had. The ladder is four
//! integrators in a row with the end of it fed back to the beginning through a
//! soft limit, so at the top of its resonance it sings by itself and does not
//! run away.
//!
//! The drive comes before any of them and is worked out at twice the rate,
//! because a bent wave has harmonics the sample rate has no room for.

use super::fast::{exp2, soft, tan, Four};
use super::osc::{Block, Each, TICK};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// As the synth always had.
    #[default]
    Low12,
    Low24,
    Ladder,
    Band,
    High,
    Notch,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Low12,
        Self::Low24,
        Self::Ladder,
        Self::Band,
        Self::High,
        Self::Notch,
    ];
    pub const NAMES: [&'static str; 6] = ["Low 12", "Low 24", "Ladder", "Band", "High", "Notch"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(Self::ALL.len() - 1)]
    }

    /// The `k` of a [`Tuned`] with the resonance at the bottom of its knob and at the
    /// top. Between those a ladder's goes in a straight line, and any other's by as
    /// many times for every step.
    pub(crate) fn held(self) -> (f32, f32) {
        let at = |q: f32| Tuned::new(self, 1_000.0, q, 48_000.0).k;
        (at(0.5), at(18.0))
    }
}

/// How far up its range a resonance is, from 0 to 1: the knob is a Q, and
/// what a ladder is fed back goes by where the knob is.
fn turned(q: f32) -> f32 {
    ((q / 0.5).ln() / 36f32.ln()).clamp(0.0, 1.0)
}

/// How much of a ladder's end is fed back to its beginning, for a resonance.
/// At 4 it sings.
fn fed_back(q: f32) -> f32 {
    SINGS * turned(q)
}
const SINGS: f32 = 4.4;

/// How many octaves of Q the knob's travel is: from 0.5 to 18.
pub(super) const OCTAVES: f32 = 5.169_925;

/// What [`Lanes::run_pushed`] wants of a resonance that is moved by `x` of the
/// knob's travel: how many times the damping, or how much more is fed back.
#[inline]
pub(super) fn sharper(kind: Kind, x: f32) -> f32 {
    match kind {
        Kind::Ladder => SINGS * x,
        _ => exp2(-OCTAVES * x),
    }
}

/// A filter's response, in dB, for whoever draws it: the same sums as the sound
/// goes through, at a level where nothing is bent.
pub fn response(kind: Kind, cutoff: f32, q: f32, rate: f32, hz: f32) -> f32 {
    let g = warp(cutoff, rate);
    // Where `hz` is after the bilinear transform, over the cutoff.
    let w = (std::f32::consts::PI * (hz / rate).min(0.499)).tan() / g;
    let two = |q: f32, read: fn(f32, f32) -> (f32, f32)| {
        let k = 1.0 / q;
        let (re, im) = (1.0 - w * w, k * w);
        let (a, b) = read(w, k);
        ((a * a + b * b) / (re * re + im * im)).sqrt()
    };
    let gain = match kind {
        Kind::Low12 => two(q, |_, _| (1.0, 0.0)),
        Kind::Low24 => two(FIRST, |_, _| (1.0, 0.0)) * two(second(q), |_, _| (1.0, 0.0)),
        Kind::Band => two(q, |w, k| (0.0, k * w)),
        Kind::High => two(q, |w, _| (w * w, 0.0)),
        Kind::Notch => two(q, |w, _| (1.0 - w * w, 0.0)),
        Kind::Ladder => {
            let k = fed_back(q);
            // (1 + iw)^4 + k
            let (re, im) = (1.0 - 6.0 * w * w + w.powi(4), 4.0 * w - 4.0 * w.powi(3));
            made_up(k) / ((re + k).powi(2) + im * im).sqrt()
        }
    };
    20.0 * gain.max(1e-9).log10()
}

/// The steep low pass is two in a row. The first has no peak, and the second
/// has all of it; together, with the knob where it rests, they are level.
const FIRST: f32 = 0.541_2;
fn second(q: f32) -> f32 {
    q * 1.633
}

/// A ladder loses its bass to the feedback; half of it is given back.
fn made_up(k: f32) -> f32 {
    1.0 + 0.5 * k
}

/// A frequency as the integrators want it. The highest is where the old filter
/// stopped too.
fn warp(hz: f32, rate: f32) -> f32 {
    tan(std::f32::consts::PI * (hz / rate).clamp(1e-5, 0.45))
}

/// Where the filter is at the end of a block.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tuned {
    /// The tangent of half of what it turns in a sample.
    pub(crate) g: f32,
    /// The damping, or what is fed back.
    pub(crate) k: f32,
}

impl Tuned {
    #[inline]
    pub(crate) fn new(kind: Kind, hz: f32, q: f32, rate: f32) -> Self {
        Self {
            g: warp(hz.max(20.0), rate),
            k: match kind {
                Kind::Ladder => fed_back(q),
                Kind::Low24 => 1.0 / second(q),
                _ => 1.0 / q,
            },
        }
    }

    /// Part of the way from here to `to`, for whoever goes there in more than
    /// one block.
    #[inline]
    pub(crate) fn toward(self, to: Self, part: f32) -> Self {
        Self {
            g: self.g + (to.g - self.g) * part,
            k: self.k + (to.k - self.k) * part,
        }
    }
}

/// How hard the sound goes into the limit, at `drive` from 0 to 1: hardly
/// enough to bend it, up to thirty times too much.
#[inline]
fn pushed(drive: f32) -> f32 {
    1e-4 + 30.0 * drive * drive
}

/// What the drive does to a sound at `x`, for whoever draws it: as loud after
/// it as before, for one that nearly fills the scale.
#[inline]
pub fn bent(x: f32, drive: f32) -> f32 {
    const FULL: f32 = 0.7;
    let by = pushed(drive);
    soft(x * by) * FULL / soft(FULL * by)
}

/// What the filter remembers of one channel.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Channel {
    /// What went into the drive last, and what came out of it half way between
    /// those.
    past: [f32; 6],
    half: [f32; 3],
    ic: [f32; 4],
}

/// Samples between a sound going in and the same sound coming out.
pub(crate) const LATE: usize = 3;

impl Channel {
    /// As if `out` were the last two samples a low pass at `tuned` let
    /// through, for a note that is in the middle of sounding.
    pub(super) fn set(&mut self, tuned: Tuned, out: [f32; 2]) {
        *self = Self::default();
        self.ic[0] = (out[0] - out[1]) / (2.0 * tuned.g);
        self.ic[1] = out[0];
    }

    /// The other way about: the last two samples of it as a low pass.
    pub(super) fn last(&self, tuned: Tuned) -> [f32; 2] {
        [self.ic[1], self.ic[1] - 2.0 * tuned.g * self.ic[0]]
    }

    /// Bend `x` by the drive, at twice the sample rate. With none it is only
    /// late, by as much as it would be with some, so that the first touch of
    /// the knob does not click.
    #[inline]
    pub(crate) fn drive(&mut self, x: &mut Block, drive: impl Each) {
        let mut long = [0.0; TICK + 6];
        long[..6].copy_from_slice(&self.past);
        long[6..].copy_from_slice(x);
        self.past.copy_from_slice(&long[TICK..]);
        // Half way between the second and the third of the four up to `k`,
        // which is a sample and a half before it.
        let between = |k: usize| {
            let (a, b, c, d) = (long[k + 3], long[k + 4], long[k + 5], long[k + 6]);
            (9.0 * (b + c) - a - d) * (1.0 / 16.0)
        };
        if drive.nothing() {
            x.copy_from_slice(&long[6 - LATE..][..TICK]);
            self.half = [between(13), between(14), between(15)];
            return;
        }
        let mut on = [0.0; TICK];
        let mut half = [0.0; TICK + 3];
        half[..3].copy_from_slice(&self.half);
        for k in 0..TICK {
            let drive = drive.each(k);
            on[k] = bent(long[k + 3], drive);
            half[k + 3] = bent(between(k), drive);
        }
        self.half.copy_from_slice(&half[TICK..]);
        // The four halves round the sample three before `k`.
        for k in 0..TICK {
            let (a, b, c, d) = (half[k], half[k + 1], half[k + 2], half[k + 3]);
            x[k] = 0.5 * on[k] + (9.0 * (b + c) - a - d) * (1.0 / 32.0);
        }
    }
}

/// How many channels go through the filter side by side: those of four voices,
/// or of two that are wide. One waits for its own last sample whatever is done,
/// and four wait no longer.
pub(crate) const ABREAST: usize = 4;

/// Four channels on their way through.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Lanes {
    x: [Four; TICK],
    ic: [Four; 4],
    g: [Four; 2],
    k: [Four; 2],
}

/// One of the four: its sound, what its filter remembers, and where that is
/// going from and to.
pub(crate) type Lane<'a> = (&'a Block, &'a Channel, Tuned, Tuned);

impl Lanes {
    #[inline]
    pub(crate) fn of(l: [Lane<'_>; ABREAST]) -> Self {
        let each =
            |f: &dyn Fn(&Lane<'_>) -> f32| Four::of([f(&l[0]), f(&l[1]), f(&l[2]), f(&l[3])]);
        let [a, b, c, d] = l.map(|l| l.0);
        Self {
            x: std::array::from_fn(|i| Four::of([a[i], b[i], c[i], d[i]])),
            ic: std::array::from_fn(|s| each(&|l| l.1.ic[s])),
            g: [each(&|l| l.2.g), each(&|l| l.3.g)],
            k: [each(&|l| l.2.k), each(&|l| l.3.k)],
        }
    }

    /// What has come out of each.
    #[inline]
    pub(crate) fn out(&self) -> [Block; ABREAST] {
        let mut out = [[0.0; TICK]; ABREAST];
        for (i, x) in self.x.iter().enumerate() {
            let [a, b, c, d] = x.each();
            (out[0][i], out[1][i], out[2][i], out[3][i]) = (a, b, c, d);
        }
        out
    }

    /// And what each is to remember.
    #[inline]
    pub(crate) fn leave(&self, n: usize, ch: &mut Channel) {
        for (four, s) in self.ic.iter().zip(&mut ch.ic) {
            // Nothing this quiet is worth the time it takes to add up.
            let x = four.each()[n];
            *s = if x.abs() < 1e-18 { 0.0 } else { x };
        }
    }

    /// Through the filter, from sample `from` on.
    pub(crate) fn run(&mut self, kind: Kind, from: usize) {
        self.moved(kind, from, |_, g, k| (g, k));
    }

    /// The same with where each filter is said for every sample, as a [`Tuned`] has
    /// it: a line of `g` for each lane, and one of `k`.
    pub(crate) fn run_led(&mut self, kind: Kind, led: [[&Block; 2]; ABREAST]) {
        let [a, b, c, d] = led;
        let at = |what: usize, i: usize| Four::of([a[what][i], b[what][i], c[what][i], d[what][i]]);
        self.moved(kind, 0, |i, _, _| (at(0, i), at(1, i)));
    }

    /// The same with the cutoff `by` times where it is, at each sample, and the
    /// resonance `sharper` as [`sharper`] has it: a wave moving them as fast as
    /// a wave goes.
    pub(super) fn run_pushed(
        &mut self,
        kind: Kind,
        from: usize,
        by: &[Four; TICK],
        sharper: Option<&[Four; TICK]>,
    ) {
        /// As high as [`warp`] goes.
        const MOST: f32 = 6.32;
        let Some(sharper) = sharper else {
            return self.moved(kind, from, |i, g, k| ((g * by[i]).within(MOST), k));
        };
        match kind {
            Kind::Ladder => {
                let k = |i: usize, k: Four| (k + sharper[i]).between(0.0, SINGS);
                self.moved(kind, from, |i, g, was| {
                    ((g * by[i]).within(MOST), k(i, was))
                });
            }
            _ => {
                let k = |i: usize, k: Four| (k * sharper[i]).between(0.03, 2.0);
                self.moved(kind, from, |i, g, was| {
                    ((g * by[i]).within(MOST), k(i, was))
                });
            }
        }
    }

    #[inline]
    fn moved(
        &mut self,
        kind: Kind,
        from: usize,
        by: impl Fn(usize, Four, Four) -> (Four, Four) + Copy,
    ) {
        match kind {
            Kind::Ladder => self.ladder(from, by),
            Kind::Low24 => {
                let k = std::mem::replace(&mut self.k, [Four::all(1.0 / FIRST); 2]);
                self.two::<0, LOW>(from, |i, g, k| (by(i, g, k).0, k));
                self.k = k;
                self.two::<2, LOW>(from, by);
            }
            Kind::Low12 => self.two::<0, LOW>(from, by),
            Kind::Band => self.two::<0, BAND>(from, by),
            Kind::High => self.two::<0, HIGH>(from, by),
            Kind::Notch => self.two::<0, NOTCH>(from, by),
        }
    }

    /// What is under a frequency taken out of each, as far as `s` says; `g` and
    /// `part` are both ways' ends (see [`under`]), and `s` what is remembered.
    /// Pushed, it is somewhere else at each sample.
    pub(super) fn low_cut(
        &mut self,
        s: &mut [Four; 2],
        ends: [[Four; 2]; 2],
        pushed: Option<&[[Four; 2]; TICK]>,
        from: usize,
    ) {
        let share = Four::all(1.0 / (TICK - from) as f32);
        let [[g, part], [g1, part1]] = ends;
        let (dg, dpart) = ((g1 - g) * share, (part1 - part) * share);
        let k = Four::all(FLAT);
        let [mut s1, mut s2] = *s;
        for (i, x) in self.x.iter_mut().enumerate().skip(from) {
            let n = Four::all((i - from) as f32);
            let [g, part] = match pushed {
                Some(pushed) => pushed[i],
                None => [g + dg * n, part + dpart * n],
            };
            let a1 = Four::all(1.0) / (Four::all(1.0) + g * (g + k));
            let a2 = g * a1;
            let v3 = *x - s2;
            let v1 = a1 * s1 + a2 * v3;
            let v2 = s2 + (a2 * s1 + g * a2 * v3);
            s1 = v1 + v1 - s1;
            s2 = v2 + v2 - s2;
            *x = *x - part * (k * v1 + v2);
        }
        *s = [s1, s2];
    }

    /// `g` and `k` at each sample.
    #[inline]
    fn way(&self, from: usize) -> impl Fn(usize) -> (Four, Four) {
        let part = Four::all(1.0 / (TICK - from) as f32);
        let way = |[a, b]: [Four; 2]| (a, (b - a) * part);
        let ((g, dg), (k, dk)) = (way(self.g), way(self.k));
        move |i| {
            let n = Four::all((i - from) as f32);
            (g + dg * n, k + dk * n)
        }
    }

    /// Two integrators with no delay in the loop between them, after Zavalishin
    /// and Simper, read at `READ`. The state is at `S` and the one after.
    #[inline]
    fn two<const S: usize, const READ: u8>(
        &mut self,
        from: usize,
        by: impl Fn(usize, Four, Four) -> (Four, Four),
    ) {
        let way = self.way(from);
        let (mut s1, mut s2) = (self.ic[S], self.ic[S + 1]);
        for (i, x) in self.x.iter_mut().enumerate().skip(from) {
            let (g, k) = way(i);
            let (g, k) = by(i, g, k);
            let a1 = Four::all(1.0) / (Four::all(1.0) + g * (g + k));
            let a2 = g * a1;
            let a3 = g * a2;
            let v0 = *x;
            let v3 = v0 - s2;
            let v1 = a1 * s1 + a2 * v3;
            let v2 = s2 + (a2 * s1 + a3 * v3);
            s1 = v1 + v1 - s1;
            s2 = v2 + v2 - s2;
            *x = match READ {
                LOW => v2,
                BAND => k * v1,
                HIGH => v0 - k * v1 - v2,
                _ => v0 - k * v1,
            };
        }
        (self.ic[S], self.ic[S + 1]) = (s1, s2);
    }

    /// Four integrators in a row. What comes back round is worked out as if
    /// nothing were bent, and then bent.
    #[inline]
    fn ladder(&mut self, from: usize, by: impl Fn(usize, Four, Four) -> (Four, Four)) {
        let way = self.way(from);
        let one = Four::all(1.0);
        let [mut s0, mut s1, mut s2, mut s3] = self.ic;
        for (i, x) in self.x.iter_mut().enumerate().skip(from) {
            let (g, k) = way(i);
            let (g, k) = by(i, g, k);
            let d = one / (one + g);
            let b = g * d;
            let b2 = b * b;
            let b4 = b2 * b2;
            let v0 = *x * (one + Four::all(0.5) * k);
            let held = (s0 * b + s1) * b2 + (s2 * b + s3);
            let end = (b4 * v0 + held * d) / (one + k * b4);
            let y0 = b * (v0 - k * bent_back(end)) + d * s0;
            let y1 = b * y0 + d * s1;
            let y2 = b * y1 + d * s2;
            let y3 = b * y2 + d * s3;
            s0 = y0 + y0 - s0;
            s1 = y1 + y1 - s1;
            s2 = y2 + y2 - s2;
            s3 = y3 + y3 - s3;
            *x = y3;
        }
        self.ic = [s0, s1, s2, s3];
    }
}

/// The damping of a filter with no peak and no sag.
const FLAT: f32 = std::f32::consts::SQRT_2;

/// The low cut at its lowest, where it is not there at all.
pub const NO_CUT: f32 = 20.0;

/// What [`Lanes::low_cut`] wants of a frequency: where its integrators are, and
/// how much of what is under it goes. That is nothing at the lowest there is and
/// all of it five Hz up, so that leaving the end of the knob is not a click.
#[inline]
pub(super) fn under(hz: f32, rate: f32) -> [f32; 2] {
    [warp(hz, rate), ((hz - NO_CUT) * 0.2).clamp(0.0, 1.0)]
}

/// What the low cut at `cut` leaves of `hz`, in dB, for whoever draws it.
pub fn low_cut_response(cut: f32, rate: f32, hz: f32) -> f32 {
    let [g, part] = under(cut, rate);
    let w = (std::f32::consts::PI * (hz / rate).min(0.499)).tan() / g;
    // One less `part` of (1 + ikw) / (1 - w² + ikw).
    let (re, im) = (1.0 - w * w, FLAT * w);
    let (a, b) = (re - part, im - part * im);
    let gain = ((a * a + b * b) / (re * re + im * im)).sqrt();
    20.0 * gain.max(1e-9).log10()
}

const LOW: u8 = 0;
const BAND: u8 = 1;
const HIGH: u8 = 2;
const NOTCH: u8 = 3;

/// What a ladder is fed back is bent, so that it stops growing at about the
/// level of a wave: `x` while it is small, and never past 1.5.
#[inline]
fn bent_back(x: Four) -> Four {
    const FULL: f32 = 2.25;
    let x = x.within(FULL);
    x - x * x * x * Four::all(1.0 / (3.0 * FULL * FULL))
}

#[cfg(test)]
mod tests {
    use super::super::osc::Ramp;
    use super::*;

    const RATE: f32 = 48_000.0;

    fn run(kind: Kind, x: &mut Block, ch: &mut Channel, tuned: Tuned) {
        let still = (&[0.0; TICK], &Channel::default(), tuned, tuned);
        let mut lanes = Lanes::of([still, still, (x, ch, tuned, tuned), still]);
        lanes.run(kind, 0);
        *x = lanes.out()[2];
        lanes.leave(2, ch);
    }

    /// What a filter standing still does to a quiet click, at `hz`, in dB.
    fn heard(kind: Kind, cutoff: f32, q: f32, hz: &[f32]) -> Vec<f32> {
        let tuned = Tuned::new(kind, cutoff, q, RATE);
        let mut ch = Channel::default();
        let mut out = Vec::new();
        for k in 0..4_096 {
            let mut x = [0.0; TICK];
            if k == 0 {
                x[0] = 1e-3;
            }
            run(kind, &mut x, &mut ch, tuned);
            out.extend(x);
        }
        hz.iter()
            .map(|hz| {
                let w = std::f64::consts::TAU * f64::from(*hz / RATE);
                let (mut re, mut im) = (0.0, 0.0);
                for (k, x) in out.iter().enumerate() {
                    re += f64::from(*x) * 1e3 * (w * k as f64).cos();
                    im += f64::from(*x) * 1e3 * (w * k as f64).sin();
                }
                (10.0 * (re * re + im * im).log10()) as f32
            })
            .collect()
    }

    #[test]
    fn every_filter_does_what_is_drawn_of_it() {
        let hz = [40.0, 300.0, 900.0, 1_000.0, 1_300.0, 4_000.0, 12_000.0];
        for kind in Kind::ALL {
            for q in [0.5, 0.8, 6.0] {
                let heard = heard(kind, 1_000.0, q, &hz);
                for (hz, heard) in hz.iter().zip(heard) {
                    let drawn = response(kind, 1_000.0, q, RATE, *hz);
                    let off = (heard - drawn).abs();
                    let deep = heard < -60.0 && drawn < -60.0;
                    assert!(
                        off < 0.3 || deep,
                        "{kind:?} Q {q} at {hz}: {heard} and {drawn}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_first_of_them_is_the_filter_the_synth_always_had() {
        use crate::effects::common::{biquad_coeffs, FilterMode};
        for (cutoff, q) in [(200.0, 0.5), (3_000.0, 4.0), (15_000.0, 18.0)] {
            let [b0, b1, b2, a1, a2] = biquad_coeffs(FilterMode::LowPass, RATE, cutoff, q, 0.0);
            for hz in [50.0f32, 200.0, 1_000.0, 2_900.0, 9_000.0, 20_000.0] {
                let w = std::f32::consts::TAU * hz / RATE;
                let at = |a: f32, b: f32, c: f32| {
                    let re = a + b * w.cos() + c * (2.0 * w).cos();
                    let im = b * w.sin() + c * (2.0 * w).sin();
                    re * re + im * im
                };
                let old = 10.0 * (at(b0, b1, b2) / at(1.0, a1, a2)).log10();
                let new = response(Kind::Low12, cutoff, q, RATE, hz);
                assert!((old - new).abs() < 0.15, "{cutoff} {q} {hz}: {old} {new}");
            }
        }
    }

    #[test]
    fn a_ladder_turned_right_up_sings_and_stays_in_bounds() {
        let tuned = Tuned::new(Kind::Ladder, 440.0, 18.0, RATE);
        let mut ch = Channel::default();
        let mut last = 0.0f32;
        for k in 0..6_000 {
            let mut x = [0.0; TICK];
            x[0] = if k == 0 { 0.01 } else { 0.0 };
            run(Kind::Ladder, &mut x, &mut ch, tuned);
            let peak = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak < 2.0, "{peak}");
            last = if k > 5_900 { last.max(peak) } else { 0.0 };
        }
        assert!(last > 0.2, "it died away to {last}");
    }

    #[test]
    fn with_no_drive_a_sound_is_only_late_and_a_little_drive_is_the_same_sound() {
        let tone = |k: usize| (k as f32 * 0.05).sin() * 0.5;
        for (drive, least) in [(0.0, 1e-6), (0.001, 0.02)] {
            let mut ch = Channel::default();
            for b in 0..20 {
                let mut x: Block = std::array::from_fn(|k| tone(b * TICK + k));
                ch.drive(&mut x, Ramp::new(drive, drive, 0));
                for (k, x) in x.iter().enumerate().filter(|_| b > 0) {
                    let was = tone(b * TICK + k - LATE);
                    assert!((x - was).abs() < least, "{drive}: {x} and {was}");
                }
            }
        }
    }
}
