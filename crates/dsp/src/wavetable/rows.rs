//! **Rows of eight**: how the samples of eight strands lie side by side while
//! they are worked out, and the straight lines that everything slow goes in.

use crate::parts::wide::{Eight, EightWhole};

/// The most samples there are in a tick, at whatever multiple of the rate.
pub const LONGEST: usize = 64;
/// How many strands go together.
pub const GROUP: usize = 8;

/// A number for each strand of a group.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(32))]
pub struct Row(pub [f32; GROUP]);

impl Row {
    pub const NONE: Self = Self([0.0; GROUP]);
    pub const ONES: Self = Self([1.0; GROUP]);

    #[inline(always)]
    pub fn get<E: Eight>(&self) -> E {
        E::of(&self.0)
    }
    #[inline(always)]
    pub fn set<E: Eight>(&mut self, x: E) {
        x.put(&mut self.0);
    }
}

/// The same for whole numbers: phases, mostly.
#[derive(Clone, Copy, Debug, Default)]
#[repr(C, align(32))]
pub struct Bits(pub [u32; GROUP]);

impl Bits {
    #[inline(always)]
    pub fn get<E: Eight>(&self) -> E::Whole {
        E::Whole::of(&self.0)
    }
    #[inline(always)]
    pub fn set<E: Eight>(&mut self, x: E::Whole) {
        x.put(&mut self.0);
    }
}

/// A group's samples over a tick.
pub type Rows = [Row; LONGEST];
/// And one side of one note's.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct Line(pub [f32; LONGEST]);

impl Default for Line {
    fn default() -> Self {
        Self([0.0; LONGEST])
    }
}

impl Line {
    /// The `k`th eight of it.
    #[inline(always)]
    pub fn get<E: Eight>(&self, k: usize) -> E {
        E::of(&self.0.as_chunks::<8>().0[k % (LONGEST / 8)])
    }
    #[inline(always)]
    pub fn set<E: Eight>(&mut self, k: usize, x: E) {
        x.put(&mut self.0.as_chunks_mut::<8>().0[k % (LONGEST / 8)]);
    }
}

/// The samples of a tick that are being worked out, and how many it has.
#[derive(Clone, Copy, Debug)]
pub struct Stretch {
    pub from: usize,
    pub to: usize,
}

/// A straight line for each strand, over a tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Way {
    /// Where it would be just before sample 0, and how much further it is at
    /// each.
    first: Row,
    step: Row,
}

impl Way {
    /// From `a`, just before sample `start`, to `b` at the last of `n`.
    #[inline(always)]
    pub fn new<E: Eight>(a: E, b: E, start: usize, n: usize) -> Self {
        let step = (b - a) * E::all(1.0 / (n - start) as f32);
        let mut out = Self::default();
        out.first.set(a - step * E::all(start as f32));
        out.step.set(step);
        out
    }

    #[inline(always)]
    pub fn at<E: Eight>(&self, t: usize) -> E {
        self.first.get::<E>() + self.step.get::<E>() * E::all((t + 1) as i32 as f32)
    }

    /// The `l`th by itself: where it would be just before sample 0, and how much
    /// further it is at each.
    pub fn one(&self, l: usize) -> (f32, f32) {
        (self.first.0[l], self.step.0[l])
    }

    /// Whether each stays where it is.
    pub fn still(&self) -> bool {
        self.step.0 == [0.0; GROUP]
    }

    /// Other strands in the places of these: `of` says whose each is.
    pub fn moved<'a>(of: impl Fn(usize) -> (&'a Self, usize)) -> Self {
        let each: [(&Self, usize); GROUP] = std::array::from_fn(of);
        Self {
            first: Row(each.map(|(way, l)| way.first.0[l])),
            step: Row(each.map(|(way, l)| way.step.0[l])),
        }
    }

    /// Where they are at the sample before `t`.
    pub fn before(&self, t: usize) -> Row {
        Row(std::array::from_fn(|l| {
            self.first.0[l] + self.step.0[l] * t as f32
        }))
    }

    /// The same as [`at`](Self::at), with the sample counted already.
    #[inline(always)]
    pub fn by_now<E: Eight>(&self, t: E) -> E {
        self.first.get::<E>() + self.step.get::<E>() * t
    }

    /// How much further each is with every sample.
    #[inline(always)]
    pub fn by<E: Eight>(&self) -> E {
        self.step.get()
    }

    /// About the most the `l`th comes to, either way.
    pub fn furthest(&self, l: usize) -> f32 {
        let (a, s) = (self.first.0[l], self.step.0[l]);
        a.abs().max((a + s * LONGEST as f32).abs())
    }

    /// The least and the most any of them comes to between two samples.
    pub fn reach(&self, from: usize, to: usize) -> (f32, f32) {
        let each = self.first.0.iter().zip(&self.step.0);
        each.fold((f32::MAX, f32::MIN), |(low, high), (a, s)| {
            let at = [from, to].map(|t| a + s * t as f32);
            (low.min(at[0]).min(at[1]), high.max(at[0]).max(at[1]))
        })
    }
}

/// A straight line for one, read eight samples at once.
#[derive(Clone, Copy)]
pub struct Slope<E> {
    first: E,
    step: E,
}

/// From one sample to eight on.
const ALONG: [f32; 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];

impl<E: Eight> Slope<E> {
    #[inline(always)]
    pub fn new(a: f32, b: f32, start: usize, n: usize) -> Self {
        let step = (b - a) / (n - start) as f32;
        let first = a - step * start as f32;
        Self {
            first: E::all(first) + E::of(&ALONG) * E::all(step),
            step: E::all(8.0 * step),
        }
    }
    /// The `k`th eight.
    #[inline(always)]
    pub fn at(self, k: usize) -> E {
        self.first + self.step * E::all(k as i32 as f32)
    }
}

/// A turn, as what pushes a phase is counted in.
pub const TURN: f32 = 16_777_216.0;
/// A turn as a phase counts it.
pub const WHOLE: f32 = 4_294_967_296.0;

/// Part of a turn as a phase counts it: any part, either way.
#[inline(always)]
pub fn turns(x: f32) -> u32 {
    (f64::from(x) * f64::from(WHOLE)) as i64 as u32
}

/// As a phase counts it, `x` being in turns, up to a hundred of them either way.
#[inline(always)]
pub fn as_phase<E: Eight>(x: E) -> E::Whole {
    (x * E::all(TURN)).whole().up(8)
}

/// How far round a phase is, 0 to just under 1.
#[inline(always)]
pub fn round<E: Eight>(phase: E::Whole) -> E {
    phase.down(8).real() * E::all(1.0 / TURN)
}

/// What a phase is in half turns, −1 to 1.
#[inline(always)]
pub fn halves<E: Eight>(phase: E::Whole) -> E {
    phase.real() * E::all(2.0 / WHOLE)
}

/// The same for less than a turn, and exact to the last bit there is: for what
/// goes round by itself and is not to run away from the rest.
#[inline(always)]
pub fn as_step<E: Eight>(x: E) -> E::Whole {
    (x.within(-0.99, 0.99) * E::all(2_147_483_648.0))
        .whole()
        .up(1)
}

/// How far an amount in the matrix, or an FM depth, pushes a phase, in turns: a
/// little of it is a little, and all of it is two either way.
#[inline(always)]
pub fn index<E: Eight>(a: E) -> E {
    (a + a) * a.abs()
}

/// All of what goes round `x` times a sample, and nothing of what has no room to.
#[inline(always)]
pub fn there<E: Eight>(x: E) -> E {
    ((E::all(0.48) - x) * E::all(25.0)).within(0.0, 1.0)
}

/// The tangent of up to a quarter of a turn, `x` being in half turns.
#[inline(always)]
pub fn tangent<E: Eight>(x: E) -> E {
    let x = x * E::all(std::f32::consts::PI);
    let q = x * x;
    let up = E::all(945.0) + q * (q - E::all(105.0));
    let down = E::all(945.0) + q * (q * E::all(15.0) - E::all(420.0));
    x * up / down
}

/// The next number of a row of chance, which is never to be nothing.
#[inline(always)]
pub fn stir<E: Eight>(x: E::Whole) -> E::Whole {
    let x = x.differ(x.up(13));
    let x = x.differ(x.down(17));
    x.differ(x.up(5))
}

/// It as a number from −1 to 1.
#[inline(always)]
pub fn chance<E: Eight>(x: E::Whole) -> E {
    x.real() * E::all(1.0 / 2_147_483_648.0)
}
