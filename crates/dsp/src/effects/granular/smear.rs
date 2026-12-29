//! **The smear**: what the grains make, scattered in time until there are no
//! grains in it, and then let ring. Four all-passes a side spread each sound
//! over some tens of milliseconds, and four delay lines that feed one another
//! keep it going.

use crate::effects::common::{fd, Glide};
use crate::parts::wide::Eight;

/// Lengths in milliseconds, no two of which have a round of theirs in common.
const SCATTER: [[f32; 4]; 2] = [[5.31, 9.17, 14.93, 23.71], [6.07, 10.39, 13.61, 25.13]];
const LINES: [f32; 4] = [43.27, 53.93, 61.31, 71.89];
/// The longest a line can be, as a share of those.
const MOST: f32 = 1.6;

/// The least it can be.
const LEAST: f32 = 0.25;
/// The most samples worked on at once: every length is more than that, at any
/// rate worth the name, so that what each reads was there before the first.
const RUN: usize = 32;

struct Line {
    ring: Vec<f32>,
    at: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            ring: vec![0.0; 8],
            at: 0,
        }
    }

    fn prepare(&mut self, ms: f32, rate: f32) {
        self.ring = vec![0.0; ((ms * 0.001 * rate) as usize + 2).next_power_of_two()];
        self.at = 0;
    }

    /// What went in `back` samples ago, and between two of them.
    #[inline]
    fn read(&self, back: usize, part: f32) -> f32 {
        let mask = self.ring.len() - 1;
        let get = |b: usize| self.ring[(self.at + self.ring.len() - b) & mask];
        let (a, b) = (get(back), get(back + 1));
        a + (b - a) * part
    }

    /// The same for the next samples, which are as many as `out` has and no more
    /// than the least `back`. `far` is as long.
    #[inline(always)]
    fn read_all(&self, far: &Far, out: &mut [f32]) {
        match far {
            // Off a whole sample there is nothing between two to be read.
            Far::Same(back) => {
                let mask = self.ring.len() - 1;
                let from = (self.at + self.ring.len() - back) & mask;
                let first = out.len().min(self.ring.len() - from);
                let (a, b) = out.split_at_mut(first);
                a.copy_from_slice(&self.ring[from..from + first]);
                b.copy_from_slice(&self.ring[..b.len()]);
            }
            Far::Each(far) => {
                for (k, (out, (back, part))) in out.iter_mut().zip(far).enumerate() {
                    // It is `k` further on by then.
                    *out = self.read(*back - k, *part);
                }
            }
        }
    }

    #[inline(always)]
    fn write_all(&mut self, x: &[f32]) {
        let first = x.len().min(self.ring.len() - self.at);
        let (a, b) = x.split_at(first);
        for (to, x) in self.ring[self.at..].iter_mut().zip(a) {
            *to = fd(*x);
        }
        for (to, x) in self.ring.iter_mut().zip(b) {
            *to = fd(*x);
        }
        self.at = (self.at + x.len()) & (self.ring.len() - 1);
    }
}

/// How far back a line is read, for each sample of a run, and how far on from
/// there to the one before: or the same whole number of samples for all.
#[allow(clippy::large_enum_variant)]
enum Far {
    Same(usize),
    Each([(usize, f32); RUN]),
}

pub(super) struct Smear {
    rate: f32,
    scatter: [[Line; 4]; 2],
    lines: [Line; 4],
    damp: [f32; 4],
    amount: Glide,
    size: Glide,
    /// How far from whole samples the lengths may be: only while they change,
    /// since a line that reads between two samples is duller each time round.
    loose: Glide,
    /// Whether anything has been put in the lines since they were cleared.
    full: bool,
}

impl Smear {
    pub fn new() -> Self {
        let line = |_| Line::new();
        Self {
            rate: 48_000.0,
            scatter: [[0, 1, 2, 3].map(line), [0, 1, 2, 3].map(line)],
            lines: [0, 1, 2, 3].map(line),
            damp: [0.0; 4],
            amount: Glide::at(0.0),
            size: Glide::at(1.0),
            loose: Glide::at(0.0),
            full: false,
        }
    }

    /// Empty, and long enough for `rate`. Allocates.
    pub fn prepare(&mut self, rate: f32) {
        self.rate = rate;
        for (side, ms) in self.scatter.iter_mut().zip(SCATTER) {
            for (line, ms) in side.iter_mut().zip(ms) {
                line.prepare(ms * MOST, rate);
            }
        }
        for (line, ms) in self.lines.iter_mut().zip(LINES) {
            line.prepare(ms * MOST, rate);
        }
        self.damp = [0.0; 4];
        (self.amount, self.size) = (Glide::at(self.amount.to()), Glide::at(self.size.to()));
        self.loose = Glide::at(0.0);
    }

    pub fn set(&mut self, amount: f32, size: f32, over: u32) {
        self.amount.go(amount, over);
        // As a share of the lengths above, by its logarithm.
        self.size
            .go(LEAST * (size * (MOST * 4.0).log2()).exp2(), over * 4);
    }

    /// Whether it does nothing, and would to anything.
    pub fn is_off(&self) -> bool {
        self.amount.still() && self.amount.now() == 0.0
    }

    /// Forget everything.
    pub fn clear(&mut self) {
        let all = self.scatter.iter_mut().flatten().chain(&mut self.lines);
        all.for_each(|l| l.ring.fill(0.0));
        self.damp = [0.0; 4];
        self.full = false;
    }

    #[inline(always)]
    pub fn run<E: Eight>(&mut self, x: &mut [[f32; 2]]) {
        if self.is_off() {
            // What is in the lines is of now, and would come out whenever it is
            // turned up again.
            if self.full {
                self.clear();
            }
            return;
        }
        self.full = true;
        let shortest = SCATTER.iter().flatten().fold(f32::MAX, |a, b| a.min(*b));
        let most = (shortest * LEAST * 0.001 * self.rate) as usize;
        for x in x.chunks_mut(most.saturating_sub(1).clamp(1, RUN)) {
            self.some::<E>(x);
        }
    }

    /// No more of it than the shortest line is long.
    // `E` says which machine this copy is for.
    #[allow(clippy::extra_unused_type_parameters)]
    #[inline(always)]
    fn some<E: Eight>(&mut self, x: &mut [[f32; 2]]) {
        let n = x.len();
        let every = 0.001 * self.rate;
        let set_down = (0.05 * self.rate) as u32;
        let mut amount = [0.0f32; RUN];
        let mut size = [0.0f32; RUN];
        let mut loose = [0.0f32; RUN];
        for k in 0..n {
            // On whole samples a little after they have stopped, slowly enough
            // that nobody hears it.
            let to = f32::from(!self.size.still());
            if to != self.loose.to() {
                self.loose.go(to, set_down);
            }
            (amount[k], size[k]) = (self.amount.next(), self.size.next());
            loose[k] = self.loose.next();
        }
        // They end on whole samples, and stay there.
        let whole = self.size.still() && loose[..n].iter().all(|l| *l == 0.0);
        let whole = whole && size[0] == size[n - 1];
        let place = |ms: f32, k: usize| {
            let d = (ms * size[k] * every).max(1.0);
            let near = d.round();
            let d = near + (d - near) * loose[k];
            (d as usize, d.fract())
        };
        let far = |ms: f32| match whole {
            true => Far::Same(place(ms, 0).0),
            false => Far::Each(std::array::from_fn(|k| match k < n {
                true => place(ms, k),
                false => (RUN, 0.0),
            })),
        };

        let mut g = [0.0f32; RUN];
        for (g, amount) in g.iter_mut().zip(&amount) {
            *g = 0.68 * amount.min(0.5) * 2.0;
        }
        let mut y = [[0.0f32; RUN]; 2];
        for (k, x) in x.iter().enumerate() {
            (y[0][k], y[1][k]) = (x[0], x[1]);
        }
        for s in 0..2 {
            for (line, ms) in self.scatter[s].iter_mut().zip(SCATTER[s]) {
                let (mut was, mut into) = ([0.0f32; RUN], [0.0f32; RUN]);
                line.read_all(&far(ms), &mut was[..n]);
                for k in 0..RUN {
                    into[k] = y[s][k] - g[k] * was[k];
                    y[s][k] = was[k] + g[k] * into[k];
                }
                line.write_all(&into[..n]);
            }
        }
        // The lines: each one's end, dulled, and what they send each other.
        let mut ends = [[0.0f32; RUN]; 4];
        for j in 0..4 {
            self.lines[j].read_all(&far(LINES[j]), &mut ends[j][..n]);
        }
        let mut damp = self.damp;
        #[allow(clippy::needless_range_loop)]
        for k in 0..n {
            for j in 0..4 {
                damp[j] = fd(damp[j] + (ends[j][k] - damp[j]) * 0.55);
                ends[j][k] = damp[j];
            }
        }
        self.damp = damp;
        let mut into = [[0.0f32; RUN]; 4];
        let mut wet = [[0.0f32; RUN]; 2];
        for k in 0..RUN {
            let [a, b, c, d] = [ends[0][k], ends[1][k], ends[2][k], ends[3][k]];
            let back = 0.45 + 0.48 * amount[k];
            let (yl, yr) = (y[0][k], y[1][k]);
            into[0][k] = yl * 0.5 + 0.5 * back * (a + b + c + d);
            into[1][k] = yr * 0.5 + 0.5 * back * (a - b + c - d);
            into[2][k] = yr * 0.5 + 0.5 * back * (a + b - c - d);
            into[3][k] = yl * 0.5 + 0.5 * back * (a - b - c + d);
            // The first half of the knob scatters, the second lets it ring.
            let far = amount[k] * amount[k];
            wet[0][k] = yl * (1.0 - 0.6 * far) + (a + c) * 0.8 * far * 1.2;
            wet[1][k] = yr * (1.0 - 0.6 * far) + (b + d) * 0.8 * far * 1.2;
        }
        for (line, into) in self.lines.iter_mut().zip(&into) {
            line.write_all(&into[..n]);
        }
        for (k, x) in x.iter_mut().enumerate() {
            let there = (4.0 * amount[k]).min(1.0);
            *x = [0, 1].map(|s| x[s] + (wet[s][k] - x[s]) * there);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_dies_away_and_is_about_as_loud_as_what_went_in() {
        for (amount, size) in [(0.3, 0.0), (0.6, 0.5), (1.0, 1.0)] {
            let mut s = Smear::new();
            s.set(amount, size, 0);
            s.prepare(48_000.0);
            let mut seed = 1u32;
            let mut x: Vec<[f32; 2]> = (0..48_000 * 12)
                .map(|k| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let hiss = (seed >> 8) as f32 / (1 << 23) as f32 - 1.0;
                    [if k < 96_000 { 0.3 * hiss } else { 0.0 }; 2]
                })
                .collect();
            let loud = |x: &[[f32; 2]]| {
                let sum: f64 = x.iter().map(|x| f64::from(x[0] * x[0])).sum();
                10.0 * (sum / x.len() as f64).max(1e-20).log10()
            };
            let was = loud(&x[48_000..96_000]);
            x.chunks_mut(32)
                .for_each(|x| s.run::<crate::parts::wide::Loops>(x));
            let (now, end) = (loud(&x[48_000..96_000]), loud(&x[48_000 * 11..]));
            println!("{amount} {size}: {was:.1} {now:.1} {end:.1}");
            assert!((now - was).abs() < 4.0, "{amount}: {now} for {was}");
            assert!(end < -75.0, "{amount}: {end} at the end");
        }
    }
}
