//! **The smear**: what the grains make, scattered in time until there are no
//! grains in it, and then let ring. Four all-passes a side spread each sound
//! over some tens of milliseconds, and four delay lines that feed one another
//! keep it going.

use crate::effects::common::{fd, Glide};

/// Lengths in milliseconds, no two of which have a round of theirs in common.
const SCATTER: [[f32; 4]; 2] = [[5.31, 9.17, 14.93, 23.71], [6.07, 10.39, 13.61, 25.13]];
const LINES: [f32; 4] = [43.27, 53.93, 61.31, 71.89];
/// The longest a line can be, as a share of those.
const MOST: f32 = 1.6;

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

    #[inline]
    fn write(&mut self, x: f32) {
        self.ring[self.at] = fd(x);
        self.at = (self.at + 1) & (self.ring.len() - 1);
    }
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
            .go(0.25 * (size * (MOST * 4.0).log2()).exp2(), over * 4);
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

    pub fn run(&mut self, x: &mut [[f32; 2]]) {
        if self.is_off() {
            // What is in the lines is of now, and would come out whenever it is
            // turned up again.
            if self.full {
                self.clear();
            }
            return;
        }
        self.full = true;
        let every = 0.001 * self.rate;
        let set_down = (0.05 * self.rate) as u32;
        for x in x {
            // On whole samples a little after they have stopped, slowly enough
            // that nobody hears it.
            let loose = f32::from(!self.size.still());
            if loose != self.loose.to() {
                self.loose.go(loose, set_down);
            }
            let (amount, size) = (self.amount.next(), self.size.next());
            let loose = self.loose.next();
            let place = |ms: f32| {
                let d = (ms * size * every).max(1.0);
                let whole = d.round();
                let d = whole + (d - whole) * loose;
                (d as usize, d.fract())
            };
            let g = 0.68 * amount.min(0.5) * 2.0;
            let mut y = *x;
            for s in 0..2 {
                for (line, ms) in self.scatter[s].iter_mut().zip(SCATTER[s]) {
                    let (back, part) = place(ms);
                    let was = line.read(back, part);
                    let into = y[s] - g * was;
                    line.write(into);
                    y[s] = was + g * into;
                }
            }
            // The lines: each one's end, dulled, and what they send each other.
            let back = 0.45 + 0.48 * amount;
            let mut ends = [0.0; 4];
            for k in 0..4 {
                let (at, part) = place(LINES[k]);
                let end = self.lines[k].read(at, part);
                self.damp[k] = fd(self.damp[k] + (end - self.damp[k]) * 0.55);
                ends[k] = self.damp[k];
            }
            let [a, b, c, d] = ends;
            let turned = [a + b + c + d, a - b + c - d, a + b - c - d, a - b - c + d];
            let into = [y[0], y[1], y[1], y[0]];
            for k in 0..4 {
                self.lines[k].write(into[k] * 0.5 + 0.5 * back * turned[k]);
            }
            let ring = [a + c, b + d].map(|r| r * 0.8);
            // The first half of the knob scatters, the second lets it ring.
            let there = (4.0 * amount).min(1.0);
            let far = amount * amount;
            *x = [0, 1].map(|s| {
                let y = y[s] * (1.0 - 0.6 * far) + ring[s] * far * 1.2;
                x[s] + (y - x[s]) * there
            });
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
            x.chunks_mut(32).for_each(|x| s.run(x));
            let (now, end) = (loud(&x[48_000..96_000]), loud(&x[48_000 * 11..]));
            println!("{amount} {size}: {was:.1} {now:.1} {end:.1}");
            assert!((now - was).abs() < 4.0, "{amount}: {now} for {was}");
            assert!(end < -75.0, "{amount}: {end} at the end");
        }
    }
}
