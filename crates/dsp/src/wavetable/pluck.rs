//! **The string module**: a line as long as a turn of the note, whose end goes
//! back into its beginning a little duller and a little softer (K. Karplus and
//! A. Strong, "Digital synthesis of plucked-string and drum timbres", 1983,
//! with what J. O. Smith made of it since).
//!
//! What it is struck with is one turn of noise, darker or brighter. *Pluck
//! place* is where along the string it was struck: what has a knot there is
//! missing. *Stiffness* puts two all-passes in the loop, which are later for low
//! partials than for high ones, as a bar is. *Blow* goes on giving it noise, and
//! then it does not die: with a little it is bowed, with a lot blown.
//!
//! In tune: what the filters in the loop are late by at the note is taken off the
//! line's length, for every sample. A line is read between its samples with a
//! cubic.
//!
//! Lines are lent ([`Lines`]): each instrument has a fixed number of them, and
//! the comb filters use the same ones.

use super::kernel::{pushed, Job};
use super::rows::{chance, stir, GROUP};
use crate::parts::wide::{exp2, sine, Eight, EightWhole};

/// Which line it has, one up, 0 for none; the filter's and the all-passes'; the
/// row of chance; the filter of what it is struck with; and how many samples ago
/// that was.
pub const KEEPS: usize = 7;
/// The most copies an oscillator has that is one of these.
pub const COPIES: usize = 4;

/// How long a line is.
pub const LONG: usize = 8_192;
/// A few of its first samples again, so that a read never has to go round.
const MORE: usize = 4;
/// How many of them there are.
pub const COUNT: usize = 96;

/// Lines to be lent, all the same length, and all written in the same place.
pub struct Lines {
    all: Vec<f32>,
    lent: [bool; COUNT],
    /// Where the first sample of this tick goes.
    pub at: u32,
}

impl Lines {
    pub fn new() -> Self {
        Self {
            // And one more that nobody ever writes, for whoever has none.
            all: vec![0.0; (COUNT + 1) * (LONG + MORE)],
            lent: [false; COUNT],
            at: 0,
        }
    }

    /// One nobody has, with nothing in it, one up; or 0.
    pub fn take(&mut self) -> u32 {
        let Some(k) = self.lent.iter().position(|l| !l) else {
            return 0;
        };
        self.lent[k] = true;
        self.all[(k + 1) * (LONG + MORE)..][..LONG + MORE].fill(0.0);
        k as u32 + 1
    }

    pub fn give(&mut self, line: u32) {
        if let Some(lent) = (line as usize)
            .checked_sub(1)
            .and_then(|k| self.lent.get_mut(k))
        {
            *lent = false;
        }
    }

    pub fn give_all(&mut self) {
        self.lent = [false; COUNT];
    }

    /// The four samples about `late` before place `at`, of each of eight lines,
    /// and how far it is from the second to the third.
    #[inline(always)]
    pub fn read<E: Eight>(&self, lines: &[u32; GROUP], at: u32, late: E) -> E {
        let whole = late.whole();
        let part = late - whole.real();
        let each = whole.each();
        let mut from = [std::ptr::null::<f32>(); GROUP];
        for l in 0..GROUP {
            let line = (lines[l] as usize).min(COUNT);
            // The second of the four is one that is `whole + 1` late.
            let first = (at.wrapping_sub(each[l]).wrapping_sub(2)) as usize % LONG;
            from[l] = self.all[line * (LONG + MORE) + first..][..4].as_ptr();
        }
        // SAFETY: four are there, as has just been looked.
        let [a, b, c, d] = unsafe { E::rows(&from) };
        // From the third back towards the second.
        cubic([d, c, b, a], part)
    }

    /// Write a sample into place `at` of each.
    #[inline(always)]
    pub fn write<E: Eight>(&mut self, lines: &[u32; GROUP], at: u32, x: E) {
        let x = x.each();
        let at = at as usize % LONG;
        for l in 0..GROUP {
            if lines[l] == 0 {
                continue;
            }
            let line = (lines[l] as usize).min(COUNT) * (LONG + MORE);
            self.all[line + at] = x[l];
            if at < MORE {
                self.all[line + LONG + at] = x[l];
            }
        }
    }
}

/// The cubic through four samples, `x` from the second to the third.
#[inline(always)]
fn cubic<E: Eight>([a, b, c, d]: [E; 4], x: E) -> E {
    let half = E::all(0.5);
    let sixth = E::all(1.0 / 6.0);
    let one = E::all(1.0);
    let (x1, x2, x3) = (x + one, x - one, x - (one + one));
    // Lagrange's.
    let ya = a * x * x2 * x3 * sixth;
    let yb = b * x1 * x2 * x3 * half;
    let yc = c * x1 * x * x3 * half;
    let yd = d * x1 * x * x2 * sixth;
    (yb - ya) + (yd - yc)
}

/// An angle whose tangent is `x`, from 0 up, in turns.
#[inline(always)]
pub fn angle<E: Eight>(x: E) -> E {
    let one = E::all(1.0);
    let up = one / x.most(E::all(1e-9));
    let t = x.or(up, x, one);
    let q = t * t;
    let c = |x: f32| E::all(x / std::f32::consts::TAU);
    let y = t
        * (c(0.999_866)
            + q * (c(-0.330_299_5)
                + q * (c(0.180_141) + q * (c(-0.085_133) + q * c(0.020_835_1)))));
    y.or(E::all(0.25) - y, x, one)
}

/// Its knobs are how bright it stays, how long it rings, how hard it is blown
/// and how stiff it is; what stands still is what it is struck with, and where,
/// and how long a sample is.
#[inline(always)]
pub fn make<E: Eight>(job: &mut Job<'_, '_>) {
    let one = E::all(1.0);
    let [colour, place, second, _] = job.osc.picks;
    let lines = job.g.keeps[0].0;
    let real = |k: usize| job.g.keeps[k].0.map(f32::from_bits);
    let [mut low, mut first, mut next] = [E::of(&real(1)), E::of(&real(2)), E::of(&real(3))];
    let mut seed = job.g.keeps[4].get::<E>();
    let (mut struck, mut since) = (E::of(&real(5)), E::of(&real(6)));
    // The brighter it is struck the less there is to make up for.
    let soft = E::all((1.0 - colour) * 0.97);
    let hard = E::all(1.0 + 4.0 * (1.0 - colour));
    for t in job.r.from..job.r.to {
        let at = job.lines.at.wrapping_add(t as u32);
        let mut step = job.g.step.at::<E>(t);
        if job.used & pushed::FASTER != 0 {
            step = (step + job.push.faster[t].get()).abs();
        }
        let step = step.within(1.0 / 8_000.0, 0.25);
        let long = one / step;
        let bright = job.x::<E>(0, t).within(0.0, 1.0);
        let rings = job.x::<E>(1, t).within(0.0, 1.0);
        let blown = job.shared.x[2].at::<E>(t).within(0.0, 1.0);
        let stiff = job.shared.x[3].at::<E>(t).within(0.0, 1.0);

        // What each filter is late by at the note.
        let dull = (one - bright) * (one - bright) * E::all(0.88);
        let double = step + step;
        let (sin, cos) = (sine(double), sine(E::all(0.5) - double));
        let late = angle(dull * sin / (one - dull * cos)) * long;
        let turn = stiff * E::all(-0.72);
        let ahead = angle((E::all(0.0) - turn) * sin / (one + turn * cos)) * long;
        let passes = one + ahead + ahead;
        let mut length = long - late - (passes + passes);
        if job.used & pushed::TURNS != 0 {
            length = length - job.push.turns[t].get::<E>() * long;
        }
        let length = length.within(3.0, (LONG - 8) as f32);

        // Round once: sixty decibels less in as long as it is to ring.
        let seconds = E::all(0.03) * exp2(rings * E::all(11.0));
        let keeps = exp2(E::all(-9.966 * second) * long / seconds);
        let x = job.lines.read::<E>(&lines, at, length);
        low = x + dull * (low - x);
        let y = turn * low + first;
        first = low - turn * y;
        let z = turn * y + next;
        next = y - turn * z;

        seed = stir::<E>(seed);
        let white = chance::<E>(seed);
        struck = white + soft * (struck - white);
        let strike = (struck * hard).where_less(since, long);
        since = (since + one).least(E::all(1e6));
        // Blown, it is held where it is by how hard it is driven.
        let breath = blown * blown * white * E::all(0.25);
        let round = z * (keeps + blown * (E::all(1.02) - keeps));
        let q = round * round;
        let held = round / (one + q * blown).sqrt();
        let to = held + strike * (one - blown) + breath;
        job.lines.write::<E>(&lines, at, to);
        // What was struck here is missing what has a knot here.
        let back = (long * E::all(place)).within(2.0, 8_000.0);
        let knot = job.lines.read::<E>(&lines, at.wrapping_add(1), back);
        job.out[t + 2].set((to - knot * E::all(0.9)) * E::all(1.4));
    }
    for (k, x) in [(1, low), (2, first), (3, next), (5, struck), (6, since)] {
        let x = E::all(0.0).or(x, x.abs(), E::all(1e-15));
        job.g.keeps[k].0 = x.each().map(f32::to_bits);
    }
    job.g.keeps[4].set::<E>(seed);
}

/// What it looks like: a turn of a string that has gone round a few times, the
/// knobs that move being at `x`.
pub fn drawn(x: &[f32; 6], colour: f32, place: f32) -> Vec<f32> {
    let [bright, rings, blown, ..] = x.map(|x| x.clamp(0.0, 1.0));
    let falls = 0.5 + 2.2 * (1.0 - bright) + 0.8 * (1.0 - colour) + 0.4 * (1.0 - rings);
    let level = |k: usize| {
        let k = k as f32;
        let knot = (std::f32::consts::PI * k * place).sin();
        let struck = k.powf(-falls) * (knot + (1.0 - knot) * blown);
        // Each begins somewhere else, as in a noise.
        super::own::waves::from_polar(struck, crate::synth::fast::chance(0x77 ^ k as u32))
    };
    let partials: Vec<_> = (1..=64).map(level).collect();
    let mut wave = super::own::waves::from_harmonics(&partials);
    super::own::waves::as_loud_as_can_be(&mut wave);
    wave
}
