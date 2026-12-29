//! **Through how long a window to look**, from moment to moment, and how much of
//! what is there is noise.
//!
//! A long window tells the notes of a chord apart, and smears what changes
//! quickly over its length. A short one is the other way about. Which is right can
//! be read off the sound, by two questions.
//!
//! How much room does it take up in the spectrum? In the right window it is a few bins
//! that are large and the rest nothing (D. L. Jones and T. W. Parks, "A high resolution
//! data-adaptive time-frequency representation", 1990). Room is measured as the mean
//! of the magnitudes over the root of the mean of their squares, for every half octave
//! by itself, each counting for about as much as it is heard.
//!
//! And does it keep still? Read a little later through the same window, every peak
//! ought to have gone round by one angle, with all that is about it. What of the sound
//! that does not explain is what [`turns`](super::turns) will get wrong. A voice that
//! glides keeps still only in a short window, and that is where it belongs, however little
//! room it takes up in a long one.
//!
//! The choice is made for every tenth of a second, and a change costs something, so that
//! it is not made for nothing.
//!
//! The first number tells noise as well. The spectrum of noise is even in no window: its
//! magnitudes are Rayleigh's, for which it is √(π/4) = 0.886, and nothing that is
//! steady or struck comes near that in its best window.

use std::ops::Range;

use super::hands;
use super::pair::{Bins, Lens};
use super::turns::Regions;

/// Half octaves from 60 Hz up, the first with all that is below.
pub const BANDS: usize = 18;
/// Below this one there are too few bins to tell noise by.
const TELLS: usize = 5;
/// How even the magnitudes are where some of it is noise, and where all of it is.
const NOISY: [f32; 2] = [0.80, 0.85];
/// How long the choice stands, in seconds.
const CELL: f64 = 0.1;
/// What it costs to go to the next size up or down.
const CHANGE: f32 = 0.02;
/// How much later it is read again: this part of a window.
const LATER: usize = 8;
/// Up to where it is asked whether it keeps still, in Hz.
const HEARD: f32 = 12_000.0;
/// This long after a hit what sounds is what will go on sounding, in seconds.
const SETTLED: f32 = 0.006;

/// For every tenth of a second of a recording: which window, and which half
/// octaves are noise.
pub struct Windows {
    /// Samples to a cell.
    long: f64,
    /// Which of the sizes.
    size: Vec<usize>,
    noise: Vec<[f32; BANDS]>,
}

impl Windows {
    fn cell(&self, at: i64) -> usize {
        ((at.max(0) as f64 / self.long) as usize).min(self.size.len() - 1)
    }

    /// Which size to use about a place in the recording.
    pub fn size(&self, at: i64) -> usize {
        self.size[self.cell(at)]
    }

    /// How much of each half octave is noise there, 0 to 1.
    pub fn noise(&self, at: i64) -> &[f32; BANDS] {
        &self.noise[self.cell(at)]
    }

    /// Look at `sides` through each of the lenses, of which every one of `hands` has all, never across a hit.
    pub fn choose(sides: &[&[f32]], rate: f32, hands: &mut [Vec<Lens>], hits: &[usize]) -> Self {
        let long = sides.iter().map(|s| s.len()).max().unwrap_or(0);
        let cells = ((long as f64 / f64::from(rate) / CELL).round() as usize).max(1);
        let cell = (long as f64 / cells as f64).max(1.0);
        let sizes: Vec<usize> = (0..hands[0].len()).collect();
        let seen: Vec<Vec<Seen>> = hands::each(hands, sizes, |lenses, i| {
            Looks::new(sides, rate, &mut lenses[i], hits).cells(cells, cell)
        });
        let cost = |c: usize| -> Vec<f32> {
            let weights = weights(&seen, c);
            // What is not a number says nothing for one or the other.
            let number = |cost: f32| if cost.is_finite() { cost } else { 0.0 };
            seen.iter().map(|s| number(s[c].cost(&weights))).collect()
        };
        Self {
            long: cell,
            size: cheapest(&(0..cells).map(cost).collect::<Vec<_>>()),
            noise: noise(&seen, cells),
        }
    }
}

/// What a window sees.
#[derive(Clone, Copy, Default)]
struct Seen {
    /// The mean magnitude in each half octave, and the mean of the squares.
    sum: [f32; BANDS],
    power: [f32; BANDS],
    /// How much goes round with its peak, and how much there is.
    still: f32,
    all: f32,
}

impl Seen {
    /// How much of the room there is it takes up, 0 to 1.
    fn taken(&self) -> [f32; BANDS] {
        std::array::from_fn(|b| self.sum[b] / (self.power[b] + 1e-20).sqrt())
    }

    fn cost(&self, weights: &[f32; BANDS]) -> f32 {
        let taken = self.taken().into_iter().zip(weights);
        let room = taken.map(|(t, w)| t * w).sum::<f32>() / (weights.iter().sum::<f32>() + 1e-9);
        room + 1.0 - self.still / (self.all + 1e-20)
    }

    fn add(&mut self, o: &Self, by: f32) {
        for b in 0..BANDS {
            self.sum[b] += by * o.sum[b];
            self.power[b] += by * o.power[b];
        }
        self.still += by * o.still;
        self.all += by * o.all;
    }
}

/// The bins of each half octave of a transform of `n`, up to the middle one.
pub fn bands(n: usize, rate: f32) -> [Range<usize>; BANDS] {
    let begin = |b: usize| match b {
        0 => 0,
        BANDS => n / 2 + 1,
        _ => {
            let hz = 60.0 * (b as f32 / 2.0).exp2();
            ((hz * n as f32 / rate).ceil() as usize).min(n / 2 + 1)
        }
    };
    std::array::from_fn(|b| begin(b)..begin(b + 1))
}

/// Looking at a recording through one window, again and again.
struct Looks<'a> {
    sides: &'a [&'a [f32]],
    long: usize,
    rate: f32,
    lens: &'a mut Lens,
    hits: &'a [usize],
    bands: [Range<usize>; BANDS],
    window: Vec<f32>,
    /// What there is now, a little later, and one against the other; and how loud the first
    /// two are.
    now: Bins,
    later: Bins,
    between: Bins,
    powers: [Vec<f32>; 2],
    regions: Regions,
}

impl<'a> Looks<'a> {
    fn new(sides: &'a [&'a [f32]], rate: f32, lens: &'a mut Lens, hits: &'a [usize]) -> Self {
        Self {
            sides,
            long: sides.iter().map(|s| s.len()).max().unwrap_or(0),
            rate,
            window: lens.window.clone(),
            bands: bands(lens.size(), rate),
            lens,
            hits,
            now: Bins::default(),
            later: Bins::default(),
            between: Bins::default(),
            powers: Default::default(),
            regions: Regions::default(),
        }
    }

    /// What is seen in each of `cells`, `cell` samples long.
    fn cells(mut self, cells: usize, cell: f64) -> Vec<Seen> {
        let scale = super::scale(self.rate);
        let hop = (self.lens.size() / 2).min((2048.0 * scale) as usize);
        let reach = 4096.0 * f64::from(scale);
        let mut sums = vec![(Seen::default(), 0.0f32); cells];
        let mut at = hop / 2;
        while at < self.long + hop {
            let (seen, worth) = self.at(at.min(self.long) as i64);
            // Each cell takes most from what is nearest to its middle.
            let first = ((at as f64 - reach) / cell - 0.5).ceil().max(0.0) as usize;
            for (c, (sum, all)) in sums.iter_mut().enumerate().skip(first) {
                let far = ((c as f64 + 0.5) * cell - at as f64).abs() / reach;
                if far >= 1.0 {
                    break;
                }
                let weight = (1.0 - far as f32) * worth;
                sum.add(&seen, weight);
                *all += weight;
            }
            at += hop;
        }
        let mean = |(sum, all): (Seen, f32)| {
            let mut seen = Seen::default();
            seen.add(&sum, 1.0 / (all + 1e-9));
            seen
        };
        sums.into_iter().map(mean).collect()
    }

    /// What is seen about `middle`, and what that is worth.
    fn at(&mut self, middle: i64) -> (Seen, f32) {
        let n = self.lens.size();
        let later = (n / LATER) as i64;
        self.window.copy_from_slice(&self.lens.window);
        let edge = (24.0 * super::scale(self.rate)) as i64;
        let settled = (SETTLED * self.rate) as i64;
        between(self.hits, middle, [edge + later, settled], &mut self.window);
        let power = |w: &[f32]| w.iter().map(|w| w * w).sum::<f32>();
        let through = power(&self.window);

        for v in self
            .powers
            .iter_mut()
            .chain([&mut self.between.re, &mut self.between.im])
        {
            v.clear();
            v.resize(n / 2 + 1, 0.0);
        }
        for pair in self.sides.chunks(2) {
            self.lens.look(pair, middle, &self.window, &mut self.now);
            self.lens
                .look(pair, middle + later, &self.window, &mut self.later);
            self.lens.power(&self.now, &mut self.powers[0]);
            self.lens.power(&self.later, &mut self.powers[1]);
            self.lens.against(&self.later, &self.now, &mut self.between);
        }
        let mut seen = Seen::default();
        for (b, bins) in self.bands.iter().enumerate() {
            let by = 1.0 / (through + 1e-9);
            let each = 1.0 / bins.len().max(1) as f32;
            for p in &self.powers[0][bins.clone()] {
                seen.sum[b] += (p * by).sqrt() * each;
                seen.power[b] += p * by * each;
            }
        }
        self.still(&mut seen);
        // What was seen through a sliver of a window says nothing.
        (seen, (through / power(&self.lens.window) - 0.1).max(0.0))
    }

    /// How much of the sound has gone round with the peak it belongs to since.
    fn still(&mut self, seen: &mut Seen) {
        let [now, later] = &self.powers;
        self.regions.of(now);
        let d = &self.between;
        let size = |k: usize| (now[k] * later[k]).sqrt();
        let top = (0..now.len()).fold(0.0f32, |m, k| m.max(size(k)));
        let n = self.lens.size() as f32;
        let used = (HEARD * n / self.rate) as usize;
        for (bins, &k) in self.regions.each().zip(&self.regions.peaks) {
            let long = d.re[k].hypot(d.im[k]) + 1e-30;
            let (cos, sin) = (d.re[k] / long, d.im[k] / long);
            for k in bins.start..bins.end.min(used) {
                let size = size(k);
                if size > top * 1e-6 {
                    // By the root of its size, about as it is heard.
                    let weight = 1.0 / (size.sqrt() * n);
                    seen.still += weight * (d.re[k] * cos + d.im[k] * sin);
                    seen.all += weight * size;
                }
            }
        }
    }
}

/// Leave of a `window` about `middle` only what is between the hits before and
/// after it.
fn between(hits: &[usize], middle: i64, [early, late]: [i64; 2], window: &mut [f32]) {
    let first = middle - window.len() as i64 / 2;
    let inside = |at: i64| (at - first).clamp(0, window.len() as i64) as usize;
    let next = hits.partition_point(|&h| (h as i64) < middle);
    let begin = next
        .checked_sub(1)
        .map_or(0, |i| inside(hits[i] as i64 + late));
    let end = hits
        .get(next)
        .map_or(window.len(), |&h| inside(h as i64 - early));
    window[..begin].fill(0.0);
    window[end.max(begin)..].fill(0.0);
}

/// How much each half octave has to say in cell `c`: by how loud it is, about as
/// loudness goes.
fn weights(seen: &[Vec<Seen>], c: usize) -> [f32; BANDS] {
    let power = |b: usize| seen.iter().map(|s| s[c].power[b]).sum::<f32>();
    let powers: [f32; BANDS] = std::array::from_fn(power);
    let top = powers.iter().fold(1e-20f32, |m, &p| m.max(p));
    powers.map(|p| {
        if p > top * 1e-5 {
            (p / top).sqrt().sqrt()
        } else {
            0.0
        }
    })
}

/// How much is noise: what is even in every window there is.
fn noise(seen: &[Vec<Seen>], cells: usize) -> Vec<[f32; BANDS]> {
    let alone: Vec<[f32; BANDS]> = (0..cells)
        .map(|c| {
            let mut least = [1.0f32; BANDS];
            for s in seen {
                for (l, taken) in least.iter_mut().zip(s[c].taken()) {
                    *l = l.min(taken);
                }
            }
            let share = |l: f32| ((l - NOISY[0]) / (NOISY[1] - NOISY[0])).clamp(0.0, 1.0);
            std::array::from_fn(|b| if b >= TELLS { share(least[b]) } else { 0.0 })
        })
        .collect();
    // It takes a cell on either side that says so too, for all of it.
    (0..cells)
        .map(|c| {
            let sides = [c.saturating_sub(1), (c + 1).min(cells - 1)];
            std::array::from_fn(|b| {
                let near = |m: f32, s: usize| m.min(alone[s][b] + 0.5);
                sides.into_iter().fold(alone[c][b], near)
            })
        })
        .collect()
}

/// The cheapest way through, one of the sizes for each cell.
fn cheapest(costs: &[Vec<f32>]) -> Vec<usize> {
    let sizes = costs[0].len();
    let mut all = costs[0].clone();
    let mut from: Vec<Vec<usize>> = Vec::with_capacity(costs.len());
    for cost in &costs[1..] {
        let came: Vec<(usize, f32)> = (0..sizes)
            .map(|to| {
                let by = |i: usize| (i, all[i] + CHANGE * i.abs_diff(to) as f32);
                let less = |a: (usize, f32), b: (usize, f32)| if b.1 < a.1 { b } else { a };
                (1..sizes).map(by).fold(by(0), less)
            })
            .collect();
        all = came.iter().zip(cost).map(|(c, cost)| c.1 + cost).collect();
        from.push(came.iter().map(|c| c.0).collect());
    }
    let mut at = (1..sizes).fold(0, |m, i| if all[i] < all[m] { i } else { m });
    let mut way = vec![at];
    for from in from.iter().rev() {
        at = from[at];
        way.push(at);
    }
    way.reverse();
    way
}
