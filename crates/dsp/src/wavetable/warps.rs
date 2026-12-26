//! **Warps**: what can be done to a wave between its table and the ear. There
//! are two sorts, and two in a row of either.
//!
//! *Of the way round* ([`Kind::turns`]): the wave is read faster here and slower
//! there. That costs next to nothing and can be moved at the speed of sound, but
//! what goes faster has its harmonics moved up, so the table is read with fewer
//! of them ([`Kind::faster`]). One that ends its turn somewhere else than it began
//! leaves a jump, which the oscillator smooths as it does an edge
//! ([`Kind::jumps`]).
//!
//! *Of the spectrum* ([`Kind::spectral`]): the harmonics themselves are moved,
//! thinned or turned. That is done to the spectrum of the frame a note is at, in
//! `frames.rs`, every few milliseconds and only while something moves; the note
//! goes from one such frame to the next as it goes from one frame of a table to
//! another. It is as clean as the table was. It cannot be moved at the speed of
//! sound: what the matrix pushes at one of these does nothing.

use crate::parts::bank::Partials;
use crate::parts::wide::{sine, Eight, EightWhole};
use crate::synth::fast::exp2;

/// The kinds, in the order the list has them: a place in it is saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Off,
    /// All of it leans to the beginning or to the end.
    Bend,
    /// Both halves lean to the middle, or away from it.
    Pinch,
    /// One half quick and the other slow, with a corner between.
    Lean,
    /// Begun again too soon, and cut off where the turn ends.
    Sync,
    /// The same, faded out before it is cut, so that a formant is left.
    Formant,
    /// There, and part of the way back.
    Mirror,
    /// In steps.
    Steps,
    /// Squeezed into part of the turn, with a wait after it.
    Pulse,
    /// Pushed by a sine of its own.
    Ripple,
    /// The two halves of the turn, each with more and more of its own.
    Twist,

    /// Every harmonic further from the first, or nearer.
    Stretch,
    /// The shape of the spectrum moved up or down past the harmonics.
    Shift,
    /// Nothing under a harmonic, and nothing over one.
    LowCut,
    HighCut,
    /// The odd ones or the even ones turned down.
    OddEven,
    /// High harmonics late, as if it had come down a long wire.
    Disperse,
    /// Gaps.
    Comb,
    /// Each as loud as those about it.
    Smear,
    /// Turned by chance, further and further: a wave without edges that has
    /// the same spectrum.
    Scatter,
}

const PHASE: &str = "Of the way round";
const SPECTRUM: &str = "Of the spectrum";

impl Kind {
    pub const ALL: [Self; 20] = [
        Self::Off,
        Self::Bend,
        Self::Pinch,
        Self::Lean,
        Self::Sync,
        Self::Formant,
        Self::Mirror,
        Self::Steps,
        Self::Pulse,
        Self::Ripple,
        Self::Twist,
        Self::Stretch,
        Self::Shift,
        Self::LowCut,
        Self::HighCut,
        Self::OddEven,
        Self::Disperse,
        Self::Comb,
        Self::Smear,
        Self::Scatter,
    ];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0).round() as usize).min(Self::ALL.len() - 1)]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Bend => "Bend",
            Self::Pinch => "Pinch",
            Self::Lean => "Lean",
            Self::Sync => "Sync",
            Self::Formant => "Soft sync",
            Self::Mirror => "Mirror",
            Self::Steps => "Steps",
            Self::Pulse => "Squeeze",
            Self::Ripple => "Ripple",
            Self::Twist => "Twist",
            Self::Stretch => "Stretch harmonics",
            Self::Shift => "Shift formants",
            Self::LowCut => "Cut low harmonics",
            Self::HighCut => "Cut high harmonics",
            Self::OddEven => "Odd or even",
            Self::Disperse => "Disperse",
            Self::Comb => "Comb harmonics",
            Self::Smear => "Smear",
            Self::Scatter => "Scatter",
        }
    }

    pub fn spectral(self) -> bool {
        self as usize >= Self::Stretch as usize
    }

    pub fn turns(self) -> bool {
        self != Self::Off && !self.spectral()
    }

    /// Whether an amount under nothing is something else than one over it.
    pub fn both_ways(self) -> bool {
        matches!(
            self,
            Self::Bend
                | Self::Pinch
                | Self::Lean
                | Self::Stretch
                | Self::Shift
                | Self::OddEven
                | Self::Disperse
                | Self::Ripple
        )
    }

    /// Whether it ends its turn where it did not begin it.
    pub fn jumps(self) -> bool {
        matches!(self, Self::Sync | Self::Mirror)
    }

    /// Whether what is read is faded as well as moved.
    pub fn fades(self) -> bool {
        self == Self::Formant
    }

    /// How many times faster than the turn the wave is read, where that is
    /// fastest, at an amount of `a`.
    pub fn faster(self, a: f32) -> f32 {
        let a = a.clamp(-1.0, 1.0);
        let up = a.abs();
        match self {
            Self::Bend | Self::Pinch => exp2(BENDS * up),
            Self::Lean => 0.5 / (0.5 - LEANS * up),
            Self::Sync | Self::Formant => times(up),
            Self::Mirror => 1.0 + up,
            Self::Pulse => 1.0 / (1.0 - SQUEEZES * up),
            Self::Ripple => 1.0 + RIPPLES * up * std::f32::consts::TAU,
            Self::Twist => 1.0 + TWISTS * up,
            _ => 1.0,
        }
    }
}

pub fn names() -> Vec<&'static str> {
    Kind::ALL.iter().map(|k| k.name()).collect()
}

pub fn groups() -> Vec<(f32, String)> {
    vec![
        (0.0, "None".into()),
        (Kind::Bend as usize as f32, PHASE.into()),
        (Kind::Stretch as usize as f32, SPECTRUM.into()),
    ]
}

/// How much faster one end of a bend goes than it would, in octaves.
const BENDS: f32 = 4.5;
const LEANS: f32 = 0.47;
const SQUEEZES: f32 = 0.94;
/// Turns.
const RIPPLES: f32 = 0.55;
const TWISTS: f32 = 3.0;

/// How many times a synced wave begins in a turn.
#[inline]
pub fn times(a: f32) -> f32 {
    exp2(4.0 * a.clamp(0.0, 1.0))
}

/// A warp of the way round. `x` is how far round it is, 0 to just under 1, and
/// so is what comes back; `a` is the amount, −1 to 1, and `step` how much of a
/// turn goes by in a sample.
pub trait Turns<E: Eight>: Copy {
    fn at(self, x: E, a: E, step: E) -> E;
    /// What the wave is multiplied by there.
    #[inline(always)]
    fn loud(self, _x: E, _a: E) -> E {
        E::all(1.0)
    }
}

/// Two to so many octaves, in lanes.
#[inline(always)]
fn power<E: Eight>(x: E) -> E {
    crate::parts::wide::exp2(x)
}

#[inline(always)]
fn bend<E: Eight>(x: E, k: E) -> E {
    x / (x + (E::all(1.0) - x) * k)
}

/// Not over the end of the turn, where rounding may put it.
#[inline(always)]
fn under<E: Eight>(x: E) -> E {
    x.least(E::all(crate::parts::wide::JUST_UNDER))
}

macro_rules! turns {
    ($($name:ident($x:ident, $a:ident, $step:ident) $does:block)*) => {$(
        #[derive(Clone, Copy)]
        pub struct $name;
        impl<E: Eight> Turns<E> for $name {
            #[inline(always)]
            #[allow(unused_variables)]
            fn at(self, $x: E, $a: E, $step: E) -> E $does
        }
    )*};
}

turns! {
    Bend(x, a, step) {
        under(bend(x, power(a * E::all(-BENDS))))
    }
    Pinch(x, a, step) {
        // Half a turn is bent one way and the other half the other.
        let (half, one) = (E::all(0.5), E::all(1.0));
        let y = (x + x) - one;
        let bent = bend(y.abs(), power(a * E::all(BENDS)));
        under(half + half * bent.signed(y))
    }
    Lean(x, a, step) {
        let (half, one) = (E::all(0.5), E::all(1.0));
        let knee = half - a * E::all(LEANS);
        let first = half * x / knee;
        let second = half + half * (x - knee) / (one - knee);
        under(first.or(second, x, knee))
    }
    Sync(x, a, step) {
        (x * power(a.within(0.0, 1.0) * E::all(4.0))).part()
    }
    Mirror(x, a, step) {
        // Up to the top, and back from there.
        let one = E::all(1.0);
        let y = x * (one + a.within(0.0, 1.0));
        (one - (one - y).abs()).within(0.0, crate::parts::wide::JUST_UNDER)
    }
    Steps(x, a, step) {
        // From 96 steps down to two; over the time of a sample from one to the
        // next, so that the jump is not between two samples.
        let one = E::all(1.0);
        let up = a.within(0.0, 1.0);
        let many = E::all(96.0) * power(up * E::all(-5.585));
        let y = x * many;
        let whole = y.whole().real();
        let long = (many * step).within(1e-6, 1.0);
        let late = ((y - whole) - (one - long)).within(0.0, 1.0) / long;
        // And from the last, which may be cut short, to the first.
        let end = ((x - (one - step)) / step.most(E::all(1e-7))).within(0.0, 1.0);
        let held = (whole + late) / many;
        let held = held + (one - held) * end;
        // In by degrees, so that a little is a little.
        let into = (up * E::all(24.0)).within(0.0, 1.0);
        (x + (held - x) * into).within(0.0, crate::parts::wide::JUST_UNDER)
    }
    Pulse(x, a, step) {
        let one = E::all(1.0);
        let wide = one - E::all(SQUEEZES) * a.within(0.0, 1.0);
        (x / wide).within(0.0, crate::parts::wide::JUST_UNDER)
    }
    Ripple(x, a, step) {
        let one = E::all(1.0);
        (x + a * E::all(RIPPLES) * sine((x + x) - one) + one).part()
    }
    Twist(x, a, step) {
        // Each half goes round more times than it did, and is back in step
        // where they meet.
        let one = E::all(1.0);
        let y = (x + x) - one;
        let more = E::all(TWISTS) * a.within(0.0, 1.0);
        (x + more * (one - y.abs()) * E::all(0.5) + one).part()
    }
}

/// [`Kind::Formant`], which fades too.
#[derive(Clone, Copy)]
pub struct Formant;
impl<E: Eight> Turns<E> for Formant {
    #[inline(always)]
    fn at(self, x: E, a: E, step: E) -> E {
        Turns::<E>::at(Sync, x, a, step)
    }
    #[inline(always)]
    fn loud(self, x: E, a: E) -> E {
        // Level with both ends, once there is anything to cut off.
        let into = (a * E::all(16.0)).within(0.0, 1.0);
        let one = E::all(1.0);
        let fade = one - x * x * (E::all(3.0) - (x + x));
        one + (fade - one) * into
    }
}

// -- of the spectrum --

/// Do to the harmonics what `kind` does at an amount of `a`. `out` is as long as
/// is wanted of it; both begin at the first harmonic.
pub fn spectrum(kind: Kind, a: f32, from: &[[f32; 2]], out: &mut [[f32; 2]]) {
    let n = out.len();
    let at = |k: usize| from.get(k).copied().unwrap_or([0.0; 2]);
    let copy = |out: &mut [[f32; 2]]| {
        let m = from.len().min(n);
        out[..m].copy_from_slice(&from[..m]);
        out[m..].fill([0.0; 2]);
    };
    let by = |p: [f32; 2], x: f32| [p[0] * x, p[1] * x];
    let turned = |p: [f32; 2], turns: f32| {
        let (c, s) = cos_sin(turns);
        [p[0] * c - p[1] * s, p[1] * c + p[0] * s]
    };
    let up = a.abs();
    match kind {
        Kind::Stretch => {
            // The kth goes to 1 + (k − 1)·far, shared between the two nearest.
            let far = exp2(2.0 * a);
            out.fill([0.0; 2]);
            for (k, p) in from.iter().enumerate() {
                let to = k as f32 * far;
                let low = to as usize;
                if low + 1 >= n {
                    break;
                }
                let part = to - low as f32;
                // As loud together as it was.
                let (x, y) = ((1.0 - part).sqrt(), part.sqrt());
                for i in 0..2 {
                    out[low][i] += p[i] * x;
                    out[low + 1][i] += p[i] * y;
                }
            }
            // Where many have come together.
            no_louder(from, out);
        }
        Kind::Shift => {
            let by = exp2(-3.0 * a);
            for (k, out) in out.iter_mut().enumerate() {
                let x = (k + 1) as f32 * by - 1.0;
                *out = match x < 0.0 {
                    // Under the first there is nothing to go by but the first.
                    true => at(0).map(|p| p * (x + 1.0)),
                    false => {
                        let (low, part) = (x as usize, x - x.floor());
                        let ([a, b], [c, d]) = (at(low), at(low + 1));
                        [a + (c - a) * part, b + (d - b) * part]
                    }
                };
            }
            no_louder(from, out);
        }
        Kind::LowCut | Kind::HighCut => {
            let low = kind == Kind::LowCut;
            // The harmonic it stops at: over all of them, or under.
            let edge = match low {
                true => exp2(8.0 * up) - 1.0,
                false => exp2(10.0 * (1.0 - up)),
            };
            copy(out);
            for (k, p) in out.iter_mut().enumerate() {
                let k = (k + 1) as f32;
                let r = if low { edge / k } else { k / edge };
                // Forty-eight decibels an octave, without a peak.
                let r4 = (r * r) * (r * r);
                *p = by(*p, 1.0 / (1.0 + r4 * r4));
            }
        }
        Kind::OddEven => {
            copy(out);
            // Over nothing the even ones go; under it the odd ones, but for
            // the first, which only goes at the end.
            for (k, p) in out.iter_mut().enumerate() {
                let odd = k % 2 == 0;
                if odd == (a < 0.0) {
                    *p = by(*p, if k == 0 { 1.0 - up.powi(6) } else { 1.0 - up });
                }
            }
        }
        Kind::Disperse => {
            copy(out);
            for (k, p) in out.iter_mut().enumerate() {
                let k = k as f32;
                *p = turned(*p, a * up * 0.05 * k * k / (1.0 + 0.02 * k));
            }
        }
        Kind::Comb => {
            copy(out);
            let apart = exp2(1.0 - 3.6 * up);
            let deep = (up * 8.0).min(1.0);
            for (k, p) in out.iter_mut().enumerate() {
                let (c, _) = cos_sin(k as f32 * apart * 0.5);
                *p = by(*p, 1.0 - deep * (0.5 - 0.5 * c));
            }
        }
        Kind::Smear => {
            // Down from the first and back up, each half as far as it says
            // from what it has been.
            let keep = 0.97 * up.sqrt();
            let level = |p: [f32; 2]| (p[0] * p[0] + p[1] * p[1]).sqrt();
            copy(out);
            let mut run = level(at(0));
            for (k, p) in out.iter_mut().enumerate() {
                let is = level(at(k));
                run = run * keep + is * (1.0 - keep);
                let (d, turn) = match is > 1e-7 {
                    true => ([p[0] / is, p[1] / is], 0.0),
                    false => ([0.0, 1.0], 0.0),
                };
                let to = is + (run - is) * (up * 4.0).min(1.0);
                *p = turned(by(d, to), turn);
            }
            no_louder(from, out);
        }
        Kind::Scatter => {
            copy(out);
            for (k, p) in out.iter_mut().enumerate().skip(1) {
                let turn = crate::synth::fast::chance(0x51ab ^ k as u32);
                *p = turned(*p, 0.5 * a.abs() * turn);
            }
        }
        _ => copy(out),
    }
}

/// Turn `out` down to what `from` was, if there is more in it.
fn no_louder(from: &[[f32; 2]], out: &mut [[f32; 2]]) {
    let power = |p: &[[f32; 2]]| p.iter().map(|p| p[0] * p[0] + p[1] * p[1]).sum::<f32>();
    let (was, is) = (power(from), power(out));
    if is > was {
        let less = (was / is).sqrt();
        out.iter_mut().flatten().for_each(|x| *x *= less);
    }
}

/// The cosine and the sine of some turns.
#[inline]
fn cos_sin(turns: f32) -> (f32, f32) {
    use crate::synth::fast::sin_pi;
    let x = turns - (turns + 0.5).floor();
    let c = x + 0.25;
    let c = if c >= 0.5 { c - 1.0 } else { c };
    (sin_pi(2.0 * c), sin_pi(2.0 * x))
}

/// What the wave is multiplied by at `x`, for those that fade it.
#[inline(always)]
pub fn loud<E: Eight>(kind: Kind, x: E, a: E) -> E {
    match kind.fades() {
        true => Formant.loud(x, a),
        false => E::all(1.0),
    }
}

/// Where warp `kind` that is `a` of the way on reads the wave at `x`.
#[inline(always)]
pub fn one<E: Eight>(kind: Kind, x: E, a: E, step: E) -> E {
    match kind {
        Kind::Bend => Bend.at(x, a, step),
        Kind::Pinch => Pinch.at(x, a, step),
        Kind::Lean => Lean.at(x, a, step),
        Kind::Sync => Sync.at(x, a, step),
        Kind::Formant => Formant.at(x, a, step),
        Kind::Mirror => Mirror.at(x, a, step),
        Kind::Steps => Steps.at(x, a, step),
        Kind::Pulse => Pulse.at(x, a, step),
        Kind::Ripple => Ripple.at(x, a, step),
        Kind::Twist => Twist.at(x, a, step),
        _ => x,
    }
}

/// How a warp of the way round looks: where a turn at `x` is read, and how loud
/// that is, for whoever draws it.
pub fn drawn(kind: Kind, x: f32, a: f32) -> (f32, f32) {
    use crate::parts::wide::Loops;
    let [x, a, step] = [x, a, 1.0 / 512.0].map(Loops::all);
    (one(kind, x, a, step).each()[0], loud(kind, x, a).each()[0])
}

/// The harmonics after both warps, for whoever draws or makes them.
pub fn both(
    kinds: [Kind; 2],
    amounts: [f32; 2],
    from: &[[f32; 2]],
    room: &mut Partials,
    out: &mut [[f32; 2]],
) {
    match (kinds[0].spectral(), kinds[1].spectral()) {
        (true, true) => {
            spectrum(kinds[0], amounts[0], from, &mut room[..out.len()]);
            spectrum(kinds[1], amounts[1], &room[..out.len()], out);
        }
        (true, false) => spectrum(kinds[0], amounts[0], from, out),
        (false, true) => spectrum(kinds[1], amounts[1], from, out),
        _ => spectrum(Kind::Off, 0.0, from, out),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_nothing_a_warp_does_nothing_and_it_never_leaves_the_turn() {
        for kind in Kind::ALL.into_iter().filter(|k| k.turns()) {
            for k in 0..=1000 {
                let x = (k as f32 / 1000.0).min(crate::parts::wide::JUST_UNDER);
                let (y, loud) = drawn(kind, x, 0.0);
                // The end of a turn is the beginning of the next.
                let off = (y - x).abs();
                assert!(
                    off.min(1.0 - off) < 1e-5 && loud == 1.0,
                    "{kind:?} at {x}: {y}"
                );
                for a in [-1.0, -0.4, 0.05, 0.5, 1.0] {
                    let (y, loud) = drawn(kind, x, a);
                    assert!((0.0..1.0).contains(&y), "{kind:?} {a} at {x}: {y}");
                    assert!((0.0..=1.0).contains(&loud));
                }
            }
        }
    }

    #[test]
    fn it_goes_no_faster_than_it_says() {
        for kind in Kind::ALL
            .into_iter()
            .filter(|k| k.turns() && *k != Kind::Steps)
        {
            for a in [-1.0, -0.5, 0.25, 0.5, 1.0] {
                if a < 0.0 && !kind.both_ways() {
                    continue;
                }
                let n = 20_000;
                let at = |k: usize| f64::from(drawn(kind, k as f32 / n as f32, a).0);
                let mut most = 0.0f64;
                for k in 1..n {
                    let by = (at(k) - at(k - 1)).abs();
                    // Going round is not going fast.
                    most = most.max(by.min(1.0 - by) * n as f64);
                }
                let says = f64::from(kind.faster(a));
                assert!(most < says * 1.02 + 0.02, "{kind:?} {a}: {most} and {says}");
                assert!(most > says * 0.9, "{kind:?} {a}: {most} and {says}");
            }
        }
    }

    #[test]
    fn those_that_do_not_jump_end_where_they_began() {
        for kind in Kind::ALL.into_iter().filter(|k| k.turns()) {
            let end = drawn(kind, crate::parts::wide::JUST_UNDER, 0.6).0;
            let off = end.min(1.0 - end);
            let faded = drawn(kind, 0.9999, 0.6).1 < 0.01;
            assert_eq!(off > 0.01 && !faded, kind.jumps(), "{kind:?}: {end}");
        }
    }

    #[test]
    fn a_warp_of_the_spectrum_at_nothing_does_nothing_to_it() {
        let saw: Partials = (1..=512)
            .map(|k| [0.1 / k as f32, 1.0 / k as f32])
            .collect();
        let mut out = vec![[0.0; 2]; 300];
        for kind in Kind::ALL.into_iter().filter(|k| k.spectral()) {
            spectrum(kind, 0.0, &saw, &mut out);
            for k in 0..200 {
                let off = (out[k][1] - saw[k][1]).abs();
                assert!(off < 0.06 * saw[k][1], "{kind:?} {k}: {:?}", out[k]);
            }
            let power = |p: &[[f32; 2]]| p.iter().flatten().map(|x| x * x).sum::<f32>();
            for a in [-1.0, -0.5, 0.5, 1.0] {
                spectrum(kind, a, &saw, &mut out);
                assert!(out.iter().flatten().all(|x| x.is_finite()), "{kind:?}");
                assert!(power(&out) < 3.0 * power(&saw), "{kind:?} {a}");
            }
        }
    }
}
