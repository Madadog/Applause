//! **What the works are bolted to**, and rings: up to 24 ways of swinging, as
//! the thing would have them.
//!
//! A sheet, a girder, a pipe and a cable differ first in where those lie:
//! the rows are what the books give for a plate, a bar with free ends, a ring
//! of pipe, a stiff string (Fletcher and Rossing). Then in how long each lasts,
//! which *dullness* tilts. Something that is struck near one of its ends, or in
//! the middle, does not swing in the ways that stand still there.
//!
//! What is struck once rings as loud whatever it is. What is pushed again and
//! again in time with itself would go on getting louder, and in the world it
//! does not: metal that moves far loses more. So the more it swings, the less a
//! push adds to it.

use super::sums::{flaw, Chance, Two};
use super::works::TICK;
use crate::parts::wide::{on_path, Eight, Path};

const ROWS: usize = 3;
pub const MODES: usize = 8 * ROWS;

/// One kind of housing.
#[derive(Clone, Copy, Debug)]
pub struct Housing {
    pub name: &'static str,
    /// Where its ways of swinging lie, times the lowest.
    at: fn(usize) -> f32,
    /// How much longer or shorter it rings than the knob says.
    rings: f32,
    /// How much sooner the high ones are over, at least.
    dull: f32,
    /// How uneven they are, in how loud each is.
    uneven: f32,
    /// How much the high ones have, against the lowest: by this power.
    lean: f32,
    pub loud: f32,
}

/// The ways `(m, n)` of a plate `wide` times as long as it is high, held at its
/// edges, in order.
fn plate(k: usize, wide: f32) -> f32 {
    let way = |m: usize, n: usize| (m * m) as f32 + (n * n) as f32 * wide * wide;
    // Not the k-th of a sorted list, but the k-th there is: how many lie under
    // each is counted.
    for m in 1..12 {
        for n in 1..12 {
            let f = way(m, n);
            let under = (1..12)
                .flat_map(|m| (1..12).map(move |n| (m, n)))
                .filter(|&(p, q)| {
                    let o = way(p, q);
                    o < f || (o == f && (p, q) < (m, n))
                })
                .count();
            if under == k {
                return f / way(1, 1);
            }
        }
    }
    1.0 + k as f32
}

fn sheet(k: usize) -> f32 {
    plate(k, 1.37)
}

fn slab(k: usize) -> f32 {
    plate(k, 1.09)
}

/// A bar with both ends free, and its twisting among them.
fn girder(k: usize) -> f32 {
    let bends = |n: usize| ((2 * n + 3) as f32 / 3.011).powi(2);
    match k % 3 {
        2 => 1.83 * (k / 3 + 1) as f32,
        _ => bends(k / 3 * 2 + k % 3),
    }
}

/// The ring of a pipe going out of round, and the air in it.
fn pipe(k: usize) -> f32 {
    let round = |n: f32| n * (n * n - 1.0) / (n * n + 1.0).sqrt();
    match k % 2 {
        0 => round((k / 2 + 2) as f32) / round(2.0),
        _ => 0.62 * (k / 2 + 1) as f32,
    }
}

/// The end of a drum, and the air shut in it under that.
fn drum(k: usize) -> f32 {
    const ENDS: [f32; 12] = [
        2.0, 4.16, 6.83, 7.78, 9.98, 11.91, 13.6, 16.7, 17.6, 20.1, 23.0, 25.4,
    ];
    match k {
        0 => 1.0,
        k if k <= 12 => ENDS[k - 1],
        k => 25.4 + 2.3 * (k - 12) as f32,
    }
}

/// A great deal of wall, all of it low.
fn tank(k: usize) -> f32 {
    1.0 + 0.41 * k as f32 + 0.012 * (k * k) as f32 + 0.17 * flaw(7, k as u32)
}

/// Stiff, and pulled tight.
fn cable(k: usize) -> f32 {
    let n = (k + 1) as f32;
    n * ((1.0 + 0.0022 * n * n) / 1.0022).sqrt()
}

/// So short and thick that they are far apart.
fn anvil(k: usize) -> f32 {
    const ALL: [f32; 8] = [1.0, 1.71, 2.33, 2.79, 3.62, 4.17, 4.94, 5.73];
    ALL[k % 8] * [1.0, 5.9, 12.1][k / 8]
}

/// Many bars that are nearly the same.
fn grating(k: usize) -> f32 {
    let bar = (k % 6) as f32;
    [1.0, 2.756, 5.404, 8.933][k / 6] * (1.0 + 0.021 * bar + 0.004 * flaw(3, k as u32))
}

/// Cast, thick, and full of oil.
fn block(k: usize) -> f32 {
    1.0 + 0.63 * k as f32 + 0.35 * flaw(11, k as u32)
}

const fn housing(
    name: &'static str,
    at: fn(usize) -> f32,
    [rings, dull, uneven, lean, loud]: [f32; 5],
) -> Housing {
    Housing {
        name,
        at,
        rings,
        dull,
        uneven,
        lean,
        loud,
    }
}

/// All of them, in the order a project knows them by: a new one goes at the end.
pub static HOUSINGS: [Housing; 11] = [
    housing("None", block, [0.01, 1.0, 0.0, 0.0, 0.0]),
    housing("Sheet iron", sheet, [0.8, 0.35, 0.6, 0.1, 1.0]),
    housing("Steel plate", slab, [1.2, 0.5, 0.5, 0.2, 1.0]),
    housing("Girder", girder, [1.0, 0.7, 0.3, 0.3, 1.0]),
    housing("Pipe", pipe, [1.0, 0.8, 0.3, 0.35, 1.0]),
    housing("Oil drum", drum, [0.45, 0.6, 0.4, 0.35, 1.0]),
    housing("Tank", tank, [1.8, 0.5, 0.6, 0.35, 1.0]),
    housing("Cable", cable, [1.3, 0.9, 0.2, 0.5, 1.0]),
    housing("Anvil", anvil, [0.7, 0.45, 0.4, 0.15, 1.0]),
    housing("Grating", grating, [0.6, 0.5, 0.4, 0.25, 1.0]),
    housing("Cast block", block, [0.12, 0.6, 0.5, 0.4, 1.4]),
];

/// How a housing is to be, as the knobs have it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Built {
    pub which: usize,
    /// The lowest it swings at, in hertz.
    pub hz: f32,
    pub secs: f32,
    pub dull: f32,
    pub place: f32,
    pub width: f32,
    pub rate: f32,
}

type Row = [f32; 8];

/// What eight ways of swinging go by.
#[derive(Clone, Copy, Debug, Default)]
struct Swings {
    re: Row,
    im: Row,
    cos: Row,
    sin: Row,
    take: Row,
    left: Row,
    right: Row,
}

#[derive(Clone, Debug)]
pub struct Ringing {
    rows: [Swings; ROWS],
    built: Built,
    path: Path,
    /// How much a push counts for, now that it swings as it does, and how much
    /// more or less every sample.
    eases: f32,
    easing: f32,
    heard: f32,
    over: Two,
    chance: Chance,
    /// How much it moves, 0 to 1 and over.
    pub moves: f32,
}

#[inline(always)]
fn swing<E: Eight>(
    rows: &mut [Swings; ROWS],
    push: &[f32; TICK],
    n: usize,
    out: &mut [[f32; TICK]; 2],
) {
    for s in rows {
        let (mut re, mut im) = (E::of(&s.re), E::of(&s.im));
        let (cos, sin) = (E::of(&s.cos), E::of(&s.sin));
        let take = E::of(&s.take);
        let (left, right) = (E::of(&s.left), E::of(&s.right));
        for k in 0..n {
            let was = re + take * E::all(push[k]);
            re = cos * was - sin * im;
            im = sin * was + cos * im;
            let (l, r) = (im * left, im * right);
            let [l, r, ..] = E::sums([l, r, l, r]);
            out[0][k] += l;
            out[1][k] += r;
        }
        re.put(&mut s.re);
        im.put(&mut s.im);
    }
}

impl Ringing {
    pub fn new() -> Self {
        Ringing {
            rows: [Swings::default(); ROWS],
            built: Built::default(),
            path: Path::best(),
            eases: 1.0,
            easing: 0.0,
            heard: 0.0,
            over: Two::default(),
            chance: Chance::new(77),
            moves: 0.0,
        }
    }

    /// Without what only some processors have: for a test of the two.
    pub fn plainly(&mut self) {
        self.path = Path::Plain;
    }

    /// Nothing swings any more.
    pub fn still(&mut self, chance: u32) {
        for s in &mut self.rows {
            (s.re, s.im) = ([0.0; 8], [0.0; 8]);
        }
        (self.eases, self.easing) = (1.0, 0.0);
        (self.heard, self.moves) = (0.0, 0.0);
        self.over.clear();
        self.chance = Chance::new(chance);
    }

    /// Whatever is swinging goes on as the housing now has it.
    pub fn build(&mut self, built: Built) {
        if built == self.built {
            return;
        }
        self.built = built;
        let b = built;
        let of = &HOUSINGS[b.which.min(HOUSINGS.len() - 1)];
        self.over.set(2_500.0, 0.7, b.rate);
        for k in 0..MODES {
            let s = &mut self.rows[k / 8];
            let i = k % 8;
            let ratio = (of.at)(k).max(0.2);
            let hz = b.hz * ratio;
            // None near the top of what there is, and they go gently.
            let there = ((0.44 * b.rate - hz) / (0.05 * b.rate)).clamp(0.0, 1.0);
            let dull = of.dull + 1.5 * b.dull * b.dull;
            let secs = (b.secs * of.rings * ratio.powf(-dull)).clamp(0.002, 30.0);
            let left = (-6.908 / (secs * b.rate)).exp();
            let turn = std::f32::consts::TAU * hz.min(0.49 * b.rate) / b.rate;
            s.cos[i] = left * turn.cos();
            s.sin[i] = left * turn.sin();
            // Where it is struck it has to be able to move.
            let place = 0.04 + 0.46 * b.place;
            let moves = (std::f32::consts::PI * (0.5 * k as f32 + 1.0) * place).sin();
            let own = 1.0 + of.uneven * flaw(b.which as u32 + 40, k as u32);
            let much = (0.12 + 0.88 * moves.abs()) * own * ratio.powf(-of.lean);
            // A push is over so many samples, and swings it as much at any rate.
            s.take[i] = there * much * of.loud * 0.02 * (48_000.0 / b.rate);
            let side = b.width * flaw(91, k as u32);
            s.left[i] = ((1.0 - side) * 0.5).sqrt();
            s.right[i] = ((1.0 + side) * 0.5).sqrt();
        }
    }

    /// Every [`TICK`] samples, before them: how much it swings by now.
    pub fn look(&mut self) {
        let mut swings = 0.0;
        for s in &mut self.rows {
            for (re, im) in s.re.iter_mut().zip(&mut s.im) {
                let much = *re * *re + *im * *im;
                // What is next to nothing takes a processor ten times as long.
                if much < 1e-24 {
                    (*re, *im) = (0.0, 0.0);
                }
                swings += much;
            }
        }
        self.moves = swings.sqrt();
        self.over.calm();
        // Easier or harder by degrees, or every tick would be heard.
        let to = 1.0 / (1.0 + 9.0 * swings);
        self.easing = (to - self.eases) / TICK as f32;
    }

    /// Rings for what pushes it, added to `out`. No more than [`TICK`].
    /// `rattle` is how loose something on it is.
    pub fn play(&mut self, push: &[f32], rattle: f32, much: f32, out: [&mut [f32]; 2]) {
        let n = push.len();
        if self.built.which == 0 {
            return;
        }
        let mut pushed = [0.0f32; TICK];
        for (to, x) in pushed.iter_mut().zip(push) {
            self.eases += self.easing;
            *to = x * self.eases;
        }
        let mut heard = [[0.0f32; TICK]; 2];
        let (rows, pushed, both) = (&mut self.rows, &pushed, &mut heard);
        let path = self.path;
        on_path!(
            path,
            swing(
                rows: &mut [Swings; ROWS],
                pushed: &[f32; TICK],
                n: usize,
                both: &mut [[f32; TICK]; 2],
            )
        );
        if rattle > 0.0 {
            // It is thrown off where the housing swings furthest, and lands.
            let slow = 1.0 / (0.03 * self.built.rate);
            let [l, r] = &mut heard;
            for (l, r) in l[..n].iter_mut().zip(&mut r[..n]) {
                let x = 0.5 * (*l + *r);
                self.heard += slow * (x.abs() - self.heard);
                let off = (x - 1.1 * self.heard).max(0.0);
                let [_, mid, high] = self.over.next(off * (1.0 + 0.8 * self.chance.next()));
                let y = 5.0 * rattle * (mid + high);
                *l += y;
                *r += y;
            }
        }
        let [l, r] = out;
        for (to, from) in [(l, &heard[0]), (r, &heard[1])] {
            for (to, x) in to.iter_mut().zip(from) {
                *to += much * x;
            }
        }
    }
}

impl Default for Ringing {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_housing_swings_lowest_at_its_pitch_and_never_twice_alike() {
        for h in &HOUSINGS {
            let mut all: Vec<f32> = (0..MODES).map(h.at).collect();
            assert!(all.iter().all(|x| x.is_finite() && *x > 0.3), "{}", h.name);
            assert!(
                all.contains(&1.0) || (all[0] - 1.0).abs() < 0.3,
                "{}",
                h.name
            );
            all.sort_by(f32::total_cmp);
            assert!(all.windows(2).all(|w| w[1] > w[0]), "{}: {all:?}", h.name);
        }
    }
}
