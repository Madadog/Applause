//! **Warps**: what can be done to a wave between its table and the ear. There
//! are two sorts, and two in a row of either.
//!
//! *Of the way round* ([`Kind::turns`]): the wave is read faster here and slower
//! there. That can be moved at the speed of sound, but what goes faster has its
//! harmonics moved up. So a warp says not only where the wave is read but also
//! how many times faster than it would be ([`To`]), and at every sample the table
//! is read with as many harmonics as there is room for just there. And where one
//! stretch of a turn gives way to the next there may be a corner or a jump
//! ([`joins`]), which the oscillator smooths as it does an edge.
//!
//! *Of the spectrum* ([`Kind::spectral`]): the harmonics themselves are moved,
//! thinned or turned. That is done to the spectrum of the frame a note is at, in
//! `frames.rs`, every few milliseconds and only while something moves; the note
//! goes from one such frame to the next as it goes from one frame of a table to
//! another. It is as clean as the table was. It cannot be moved at the speed of
//! sound: what the matrix pushes at one of these does nothing.

use crate::parts::bank::Partials;
use crate::parts::wide::{sine, Eight, EightWhole, JUST_UNDER};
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
    /// Darker or brighter, by as much for every octave.
    Tilt,
    /// The loud ones louder still, until there are only a few; or all of them alike.
    Contrast,
}

const PHASE: &str = "Of the way round";
const SPECTRUM: &str = "Of the spectrum";

impl Kind {
    pub const ALL: [Self; 22] = [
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
        Self::Tilt,
        Self::Contrast,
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
            Self::Tilt => "Tilt",
            Self::Contrast => "Contrast",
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
                | Self::Tilt
                | Self::Contrast
        )
    }

    /// Whether it ends its turn where it did not begin it. Steps do as well, but
    /// that is only one of all of theirs.
    pub fn jumps(self) -> bool {
        matches!(self, Self::Sync | Self::Formant | Self::Mirror)
    }

    /// Whether it reads the wave more than once in a turn, or some of it.
    pub fn wraps(self) -> bool {
        self.jumps() || matches!(self, Self::Ripple | Self::Twist)
    }

    /// Whether it goes faster and slower by degrees, and not all at once.
    pub fn smooth(self) -> bool {
        matches!(self, Self::Bend | Self::Pinch | Self::Ripple)
    }

    /// Whether what is read is faded as well as moved.
    pub fn fades(self) -> bool {
        self == Self::Formant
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

/// Where a warp reads the wave: how far round it, how many times faster than the
/// turn goes by, and how much faster that gets in a turn.
#[derive(Clone, Copy)]
pub struct To<E> {
    pub x: E,
    pub by: E,
    pub more: E,
}

impl<E: Eight> To<E> {
    /// Where nothing gets faster but all at once.
    #[inline(always)]
    fn even(x: E, by: E) -> Self {
        let more = E::all(0.0);
        Self { x, by, more }
    }
}

/// A warp of the way round. `x` is how far round it is, 0 to 1, and so is what
/// comes back, but never quite 1; `a` is the amount, −1 to 1, and `step` how much
/// of a turn goes by in a sample.
pub trait Turns<E: Eight>: Copy {
    fn at(self, x: E, a: E, step: E) -> To<E>;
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

/// A curve from 0 to 1 that begins `k` times less steep than a line, and ends `k`
/// times steeper.
#[inline(always)]
fn bend<E: Eight>(x: E, k: E) -> To<E> {
    let less = E::all(1.0) - k;
    let down = E::all(1.0) / (x + (E::all(1.0) - x) * k);
    let by = k * down * down;
    To {
        x: x * down,
        by,
        more: E::all(-2.0) * less * by * down,
    }
}

/// Not over the end of the turn, where rounding may put it.
#[inline(always)]
fn under<E: Eight>(x: E) -> E {
    x.least(E::all(JUST_UNDER))
}

macro_rules! turns {
    ($($name:ident($x:ident, $a:ident, $step:ident) $does:block)*) => {$(
        #[derive(Clone, Copy)]
        pub struct $name;
        impl<E: Eight> Turns<E> for $name {
            #[inline(always)]
            #[allow(unused_variables)]
            fn at(self, $x: E, $a: E, $step: E) -> To<E> $does
        }
    )*};
}

turns! {
    Bend(x, a, step) {
        let to = bend(x, power(a * E::all(-BENDS)));
        To { x: under(to.x), ..to }
    }
    Pinch(x, a, step) {
        // Half a turn is bent one way and the other half the other.
        let (half, one) = (E::all(0.5), E::all(1.0));
        let y = (x + x) - one;
        let to = bend(y.abs(), power(a * E::all(BENDS)));
        let more = to.more + to.more;
        To {
            x: under(half + half * to.x.signed(y)),
            by: to.by,
            more: more.or(E::all(0.0) - more, E::all(0.0), y),
        }
    }
    Lean(x, a, step) {
        let (half, one) = (E::all(0.5), E::all(1.0));
        let knee = lean(a);
        let (first, second) = (half / knee, half / (one - knee));
        let there = half + (x - knee) * second;
        To::even(under((x * first).or(there, x, knee)), first.or(second, x, knee))
    }
    Sync(x, a, step) {
        let times = power(a.within(0.0, 1.0) * E::all(4.0));
        To::even((x * times).part(), times)
    }
    Mirror(x, a, step) {
        // Up to the top, and back from there.
        let one = E::all(1.0);
        let by = one + a.within(0.0, 1.0);
        let y = x * by;
        let to = (one - (one - y).abs()).within(0.0, JUST_UNDER);
        To::even(to, by.or(E::all(0.0) - by, y, one))
    }
    Steps(x, a, step) {
        let one = E::all(1.0);
        let Stairs { many, into, .. } = stairs(a, step);
        let held = (x * many).whole().real() / many;
        let to = x + (held - x) * into;
        To::even(to.within(0.0, JUST_UNDER), one - into)
    }
    Pulse(x, a, step) {
        let by = E::all(1.0) / squeezed(a);
        let y = x * by;
        let to = y.within(0.0, JUST_UNDER);
        To::even(to, by.where_less(y, E::all(1.0)))
    }
    Ripple(x, a, step) {
        let one = E::all(1.0);
        let y = (x + x) - one;
        let far = a * E::all(RIPPLES);
        let turn = E::all(std::f32::consts::TAU);
        let (up, over) = (sine(y), sine(E::all(0.5) - y.abs()));
        To {
            x: (x + far * up + one).part(),
            by: one + far * turn * over,
            more: E::all(0.0) - far * turn * turn * up,
        }
    }
    Twist(x, a, step) {
        // Each half goes round more times than it did, and is back in step
        // where they meet.
        let one = E::all(1.0);
        let y = (x + x) - one;
        let more = E::all(TWISTS) * a.within(0.0, 1.0);
        let by = (one - more).or(one + more, E::all(0.0), y);
        To::even((x + more * (one - y.abs()) * E::all(0.5) + one).part(), by)
    }
}

/// Where a lean has its corner.
#[inline(always)]
fn lean<E: Eight>(a: E) -> E {
    E::all(0.5) - a * E::all(LEANS)
}

/// How much of the turn is left of it, for one that is squeezed.
#[inline(always)]
fn squeezed<E: Eight>(a: E) -> E {
    E::all(1.0) - E::all(SQUEEZES) * a.within(0.0, 1.0)
}

/// How many steps there are to a turn, how much of a step each of them is, and
/// how far the first is from the last.
struct Stairs<E> {
    many: E,
    into: E,
    last: E,
}

/// From 96 steps down to two. The first come in by degrees, so that a little is a
/// little; and steps of two samples, that nobody would hear as steps, are none.
#[inline(always)]
fn stairs<E: Eight>(a: E, step: E) -> Stairs<E> {
    let one = E::all(1.0);
    let up = a.within(0.0, 1.0);
    let many = E::all(96.0) * power(up * E::all(-5.585));
    let long = one / (many * step.most(E::all(1e-7)));
    let into = (up * E::all(24.0)).within(0.0, 1.0) * (long - E::all(2.0)).within(0.0, 1.0);
    let last = (many * E::all(JUST_UNDER)).whole().real() / many;
    Stairs { many, into, last }
}

/// Whether there is nothing left of the slope there was, for all of the steps.
#[inline(always)]
pub fn stands<E: Eight>(a: E, step: E) -> bool {
    !stairs(a, step).into.any_less(E::all(1.0))
}

/// Where in the wave a sample stands that has steps and nothing else: where that
/// step began, and the next one and the one before; and the last of a turn, and
/// the one before that.
pub struct Steady<E> {
    pub here: E,
    pub next: E,
    pub before: E,
    pub last: E,
    pub late: E,
}

impl<E: Eight> Steady<E> {
    #[inline(always)]
    pub fn at(x: E, a: E) -> Self {
        let one = E::all(1.0);
        let Stairs { many, last, .. } = stairs(a, E::all(0.0));
        let high = one / many;
        let whole = (x * many).whole().real();
        let here = whole * high;
        Self {
            here,
            next: (here + high).least(one),
            before: last.or(here - high, here, high * E::all(0.5)),
            last,
            late: last - high,
        }
    }
}

/// [`Kind::Formant`], which fades too.
#[derive(Clone, Copy)]
pub struct Formant;
impl<E: Eight> Turns<E> for Formant {
    #[inline(always)]
    fn at(self, x: E, a: E, step: E) -> To<E> {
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
        Kind::Tilt => {
            copy(out);
            // Up to twelve decibels an octave, either way.
            for (k, p) in out.iter_mut().enumerate() {
                *p = by(*p, exp2(2.0 * a * ((k + 1) as f32).log2()));
            }
            as_loud(from, out);
        }
        Kind::Contrast => {
            copy(out);
            let level = |p: [f32; 2]| (p[0] * p[0] + p[1] * p[1]).sqrt();
            let most = out.iter().map(|p| level(*p)).fold(0.0, f32::max);
            // Under nothing they come up to the loudest, but for what is hardly
            // there and would only be a hiss; over it they go down from it.
            let bend = if a < 0.0 { 0.85 * a } else { 5.0 * a * a };
            for p in out.iter_mut() {
                let is = level(*p) / most.max(1e-9);
                let heard = if a < 0.0 { (is * 2_000.0).min(1.0) } else { 1.0 };
                let is = is.max(1e-6);
                *p = by(*p, exp2((bend * is.log2()).max(-60.0)) * heard);
            }
            as_loud(from, out);
        }
        _ => copy(out),
    }
}

/// Turn `out` up or down to what `from` was.
fn as_loud(from: &[[f32; 2]], out: &mut [[f32; 2]]) {
    let power = |p: &[[f32; 2]]| p.iter().map(|p| p[0] * p[0] + p[1] * p[1]).sum::<f32>();
    let (was, is) = (power(&from[..from.len().min(out.len())]), power(out));
    if is > 1e-12 {
        let by = (was / is).sqrt();
        out.iter_mut().flatten().for_each(|x| *x *= by);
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
pub fn one<E: Eight>(kind: Kind, x: E, a: E, step: E) -> To<E> {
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
        _ => To::even(x, E::all(1.0)),
    }
}

/// A place in a turn where one stretch of it gives way to the next.
#[derive(Clone, Copy)]
pub struct Join<E> {
    /// How far past it a sample is, or how far before, in turns.
    pub from: E,
    /// Where the wave is read as the one ends, and as the other begins.
    pub ends: [To<E>; 2],
}

impl<E: Eight> Join<E> {
    /// None yet.
    #[inline(always)]
    pub fn nowhere() -> Self {
        let zero = E::all(0.0);
        Self {
            from: zero,
            ends: [To::even(zero, zero); 2],
        }
    }
}

/// The most joins a warp has near one place.
pub const JOINS: usize = 3;

/// How far `x` is past what is at `at` in every turn: the nearest of those.
#[inline(always)]
pub fn past<E: Eight>(x: E, at: E) -> E {
    let from = x - at;
    from - (from + from).whole().real()
}

/// The joins of a warp near `x`: where the turn begins, and where it has a corner
/// or a step, or bends the other way. They are put in `all`; what comes back is
/// how many there are.
#[inline(always)]
pub fn joins<E: Eight>(kind: Kind, x: E, a: E, step: E, all: &mut [Join<E>; JOINS]) -> usize {
    let (zero, half, one) = (E::all(0.0), E::all(0.5), E::all(1.0));
    let top = E::all(JUST_UNDER);
    if kind != Kind::Steps {
        all[0] = Join {
            from: past(x, zero),
            ends: [
                self::one::<E>(kind, one, a, step),
                self::one::<E>(kind, zero, a, step),
            ],
        };
    }
    match kind {
        Kind::Lean => {
            let knee = lean(a);
            all[1] = Join {
                from: past(x, knee),
                ends: [
                    To::even(half, half / knee),
                    To::even(half, half / (one - knee)),
                ],
            };
            2
        }
        Kind::Mirror => {
            let by = one + a.within(0.0, 1.0);
            all[1] = Join {
                from: past(x, one / by),
                ends: [To::even(top, by), To::even(top, zero - by)],
            };
            2
        }
        Kind::Pulse => {
            let wide = squeezed(a);
            all[1] = Join {
                from: past(x, wide),
                ends: [To::even(top, one / wide), To::even(top, zero)],
            };
            2
        }
        Kind::Twist => {
            let more = E::all(TWISTS) * a.within(0.0, 1.0);
            let y = (half + more * half).part();
            all[1] = Join {
                from: past(x, half),
                ends: [To::even(y, one + more), To::even(y, one - more)],
            };
            2
        }
        Kind::Pinch => {
            let to = self::one::<E>(kind, half, a, step);
            let more = zero - to.more;
            all[1] = Join {
                from: past(x, half),
                ends: [to, To { more, ..to }],
            };
            2
        }
        Kind::Steps => {
            let Stairs { many, into, last } = stairs(a, step);
            let (high, by) = (one / many, one - into);
            let under = one + (last - one) * into;
            let whole = (x * many).whole().real();
            // The step it is on began here, and the next begins there; and the
            // last one of a turn may be cut short, so that there is a third.
            let (from, to) = (whole * high, ((whole + one) * high).least(one));
            // Each of them is come to from the one before.
            let down = high * into;
            let far = E::all(9.0);
            all[0] = Join {
                from: x - from,
                ends: evenly([under.or(from - down, from, high * half), from], by),
            };
            all[1] = Join {
                from: x - to,
                ends: evenly([(to - down).or(under, to, one), to.where_less(to, one)], by),
            };
            let third = far.or(x - one, one - high * E::all(1e-3), to);
            all[2] = Join {
                from: (x + one - last).or(third, from, high * half),
                ends: evenly(
                    [
                        (last - down).or(under, from, high * half),
                        last.where_less(from, high * half),
                    ],
                    by,
                ),
            };
            3
        }
        _ => 1,
    }
}

#[inline(always)]
fn evenly<E: Eight>(x: [E; 2], by: E) -> [To<E>; 2] {
    [To::even(x[0], by), To::even(x[1], by)]
}

/// How far past the first two of its [`joins`] `x` is, for all but steps; where
/// there is only the one it is that twice.
#[inline(always)]
pub fn places<E: Eight>(kind: Kind, x: E, a: E) -> [E; 2] {
    let (zero, one) = (E::all(0.0), E::all(1.0));
    let first = past(x, zero);
    let second = match kind {
        Kind::Lean => past(x, lean(a)),
        Kind::Mirror => past(x, one / (one + a.within(0.0, 1.0))),
        Kind::Pulse => past(x, squeezed(a)),
        Kind::Twist | Kind::Pinch => past(x, E::all(0.5)),
        _ => first,
    };
    [first, second]
}

/// Whether any of eight is less than `reach` turns from a join of a warp.
#[inline(always)]
pub fn near<E: Eight>(kind: Kind, x: E, a: E, step: E, reach: E) -> bool {
    let [first, second] = match kind {
        Kind::Steps => {
            let many = stairs(a, step).many;
            let from = past((x * many).part(), E::all(0.0)) / many;
            [past(x, E::all(0.0)), from]
        }
        _ => places(kind, x, a),
    };
    first.abs().least(second.abs()).any_less(reach)
}

/// How a warp of the way round looks: where a turn at `x` is read, and how loud
/// that is, for whoever draws it.
pub fn drawn(kind: Kind, x: f32, a: f32) -> (f32, f32) {
    use crate::parts::wide::Loops;
    let [x, a, step] = [x, a, 1.0 / 512.0].map(Loops::all);
    (
        one(kind, x, a, step).x.each()[0],
        loud(kind, x, a).each()[0],
    )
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
                let x = (k as f32 / 1000.0).min(JUST_UNDER);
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
    fn it_goes_as_fast_as_it_says_and_gets_as_much_faster() {
        use crate::parts::wide::Loops;
        let kinds = Kind::ALL.into_iter().filter(|k| k.turns());
        for kind in kinds.filter(|k| *k != Kind::Steps) {
            for a in [-1.0, -0.5, 0.25, 0.5, 0.97] {
                if a < 0.0 && !kind.both_ways() {
                    continue;
                }
                let n = 1 << 12;
                let at = |k: usize| {
                    let [x, a, step] = [k as f32 / n as f32, a, 1e-3].map(Loops::all);
                    let near = near(kind, x, a, step, Loops::all(1.5 / n as f32));
                    let To { x, by, more } = one(kind, x, a, step);
                    let [x, by, more] = [x, by, more].map(|x| f64::from(x.each()[0]));
                    (x, by, more, near)
                };
                for k in 1..n - 1 {
                    let ((x0, by0, ..), (_, by, more, near), (x2, by2, ..)) =
                        (at(k - 1), at(k), at(k + 1));
                    if near {
                        continue;
                    }
                    let gone = x2 - x0;
                    // Going round is not going fast.
                    let is = (gone - gone.round()) * n as f64 / 2.0;
                    assert!(
                        (is - by).abs() < 0.02 * by.abs() + 0.02,
                        "{kind:?} {a} {k}: {is} and {by}"
                    );
                    let is = (by2 - by0) * n as f64 / 2.0;
                    assert!(
                        (is - more).abs() < 0.03 * more.abs() + 0.5,
                        "{kind:?} {a} {k}: {is} and {more}"
                    );
                }
            }
        }
    }

    /// Just before a join and just after it a warp is where the join says.
    #[test]
    fn what_is_at_a_join_is_what_comes_before_it_and_after() {
        use crate::parts::wide::Loops;
        let off = |a: f32, b: f32| ((a - b) - (a - b).round()).abs();
        for kind in Kind::ALL.into_iter().filter(|k| k.turns()) {
            for a in [0.0, 0.02, 0.3, 0.61, 1.0] {
                let [amount, step] = [a, 1e-3].map(Loops::all);
                for k in 0..1000 {
                    let x = Loops::all(k as f32 / 1000.0);
                    let mut all = [Join::nowhere(); JOINS];
                    let count = joins(kind, x, amount, step, &mut all);
                    for join in &all[..count] {
                        let from = join.from.each()[0];
                        if from.abs() > 1.0 {
                            continue;
                        }
                        for (end, side) in join.ends.iter().zip([-2e-5, 2e-5]) {
                            let at = k as f32 / 1000.0 - from + side;
                            let at = Loops::all(at - at.floor());
                            let is = one(kind, at, amount, step);
                            let [is, says] = [is.x, end.x].map(|x| x.each()[0]);
                            assert!(off(is, says) < 1e-3, "{kind:?} {a} at {k}: {is} and {says}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn those_that_do_not_jump_end_where_they_began() {
        for kind in Kind::ALL
            .into_iter()
            .filter(|k| k.turns() && *k != Kind::Steps)
        {
            let end = drawn(kind, JUST_UNDER, 0.6).0;
            let off = end.min(1.0 - end);
            let faded = drawn(kind, 0.9999, 0.6).1 < 0.01;
            assert_eq!(off > 0.01 || faded, kind.jumps(), "{kind:?}: {end}");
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
