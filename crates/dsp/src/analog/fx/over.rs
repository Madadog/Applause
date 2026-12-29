//! **Twice, four or eight times the rate and back, a run at a time.**
//!
//! A filter of this kind works out each sample from what went in and nothing
//! that came out, so eight samples next to one another can be worked out at
//! once, each by the same sums in the same order. That is why this takes a run
//! of up to [`RUN`] samples rather than one: it is several times quicker, and
//! the same to the bit however the sound is divided.

use super::parts::{LOOSE, SHARP};
use crate::parts::wide::Eight;

/// The most samples taken at once.
pub(super) const RUN: usize = 32;
/// The most times the rate.
const MOST: usize = 8;
/// A run at the fastest rate.
pub(super) const FINE: usize = RUN * MOST;

/// Room past the end of a line for the last eight to be read whole.
const PAD: usize = 8;
/// The longest run that goes into a stage, with the most it keeps in front.
const LINE: usize = 2 * SHARP.len() + FINE / 2 + PAD;

#[inline(always)]
fn read<E: Eight>(line: &[f32], at: usize) -> E {
    E::of(line[at..at + 8].try_into().unwrap())
}

/// Twice as many and back, with one of the filters above: `N` taps a side, and
/// `K`, twice as many, samples kept.
#[derive(Clone, Copy, Debug)]
struct Half<const N: usize, const K: usize> {
    taps: [f32; N],
    xs: [f32; K],
    evens: [f32; N],
    odds: [f32; K],
}

impl<const N: usize, const K: usize> Half<N, K> {
    fn new(taps: [f32; N]) -> Self {
        Half {
            taps,
            xs: [0.0; K],
            evens: [0.0; N],
            odds: [0.0; K],
        }
    }

    /// `to` is twice as long as `x`.
    #[inline(always)]
    fn up<E: Eight>(&mut self, x: &[f32], to: &mut [f32]) {
        let n = x.len();
        let mut line = [0.0; LINE];
        line[..K].copy_from_slice(&self.xs);
        line[K..K + n].copy_from_slice(x);
        self.xs.copy_from_slice(&line[n..n + K]);
        for (i, to) in to.chunks_mut(16).enumerate() {
            let i = 8 * i;
            let mut mid = E::all(0.0);
            for (j, h) in self.taps.iter().enumerate() {
                let (p, q) = (read::<E>(&line, i + N + 1 + j), read::<E>(&line, i + N - j));
                mid = mid + E::all(*h) * (p + q);
            }
            let between = (E::all(2.0) * mid).each();
            let own: &[f32; 8] = line[i + N..i + N + 8].try_into().unwrap();
            for ((to, a), b) in to.as_chunks_mut::<2>().0.iter_mut().zip(own).zip(&between) {
                *to = [*a, *b];
            }
        }
    }

    /// `x` is twice as long as `to`.
    #[inline(always)]
    fn down<E: Eight>(&mut self, x: &[f32], to: &mut [f32]) {
        let n = to.len();
        let (mut evens, mut odds) = ([0.0; LINE], [0.0; LINE]);
        evens[..N].copy_from_slice(&self.evens);
        odds[..K].copy_from_slice(&self.odds);
        let pairs = x.as_chunks::<2>().0;
        for ((a, b), x) in evens[N..].iter_mut().zip(&mut odds[K..]).zip(pairs) {
            (*a, *b) = (x[0], x[1]);
        }
        self.evens.copy_from_slice(&evens[n..n + N]);
        self.odds.copy_from_slice(&odds[n..n + K]);
        for (i, to) in to.chunks_mut(8).enumerate() {
            let i = 8 * i;
            let mut y = E::all(0.5) * read::<E>(&evens, i);
            for (j, h) in self.taps.iter().enumerate() {
                let (p, q) = (read::<E>(&odds, i + N + j), read::<E>(&odds, i + N - 1 - j));
                y = y + E::all(*h) * (p + q);
            }
            to.copy_from_slice(&y.each()[..to.len()]);
        }
    }
}

/// One side of a sound, at a higher rate for as long as something is done to
/// it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Over {
    times: usize,
    one: Half<13, 26>,
    two: Half<4, 8>,
    three: Half<4, 8>,
}

impl Over {
    /// 1, 2, 4 or 8 times.
    pub(super) fn new(times: usize) -> Self {
        Over {
            times: times.clamp(1, MOST).next_power_of_two(),
            one: Half::new(SHARP),
            two: Half::new(LOOSE),
            three: Half::new(LOOSE),
        }
    }

    pub(super) fn times(&self) -> usize {
        self.times
    }

    /// How many samples (of the slower rate) late what comes back is.
    pub(super) fn late(&self) -> usize {
        match self.times {
            1 => 0,
            2 => 2 * SHARP.len(),
            4 => 2 * SHARP.len() + LOOSE.len(),
            _ => 2 * SHARP.len() + LOOSE.len() + LOOSE.len() / 2,
        }
    }

    /// `x`, no more than [`RUN`] of it, at the faster rate: what is given back is
    /// the part of `fine` that it fills.
    #[inline(always)]
    pub(super) fn up<'a, E: Eight>(
        &mut self,
        x: &[f32],
        fine: &'a mut [f32; FINE],
    ) -> &'a mut [f32] {
        let n = x.len();
        let mut mid = [0.0; FINE / 2];
        match self.times {
            1 => fine[..n].copy_from_slice(x),
            2 => self.one.up::<E>(x, &mut fine[..2 * n]),
            4 => {
                self.one.up::<E>(x, &mut mid[..2 * n]);
                self.two.up::<E>(&mid[..2 * n], &mut fine[..4 * n]);
            }
            _ => {
                self.one.up::<E>(x, &mut fine[..2 * n]);
                self.two.up::<E>(&fine[..2 * n], &mut mid[..4 * n]);
                self.three.up::<E>(&mid[..4 * n], &mut fine[..8 * n]);
            }
        }
        &mut fine[..self.times * n]
    }

    /// And back.
    #[inline(always)]
    pub(super) fn down<E: Eight>(&mut self, fine: &[f32], to: &mut [f32]) {
        let n = to.len();
        let (mut a, mut b) = ([0.0; FINE / 2], [0.0; FINE / 4]);
        match self.times {
            1 => to.copy_from_slice(fine),
            2 => self.one.down::<E>(fine, to),
            4 => {
                self.two.down::<E>(fine, &mut a[..2 * n]);
                self.one.down::<E>(&a[..2 * n], to);
            }
            _ => {
                self.three.down::<E>(fine, &mut a[..4 * n]);
                self.two.down::<E>(&a[..4 * n], &mut b[..2 * n]);
                self.one.down::<E>(&b[..2 * n], to);
            }
        }
    }
}

/// Delays one side by a whole number of samples, up to 63: what went round an
/// [`Over`] lined up with what did not.
#[derive(Clone, Copy, Debug)]
pub(super) struct Late {
    past: [f32; 64],
}

impl Default for Late {
    fn default() -> Self {
        Late { past: [0.0; 64] }
    }
}

impl Late {
    /// No more than [`RUN`] samples, in place.
    #[inline(always)]
    pub(super) fn run(&mut self, x: &mut [f32], by: usize) {
        let n = x.len();
        let mut line = [0.0; 64 + RUN];
        line[..64].copy_from_slice(&self.past);
        line[64..64 + n].copy_from_slice(x);
        self.past.copy_from_slice(&line[n..n + 64]);
        x.copy_from_slice(&line[64 - by.min(63)..][..n]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parts::wide::{on_path, Path};

    #[inline(always)]
    fn there_and_back<E: Eight>(over: &mut Over, x: &mut [f32]) {
        let mut fine = [0.0; FINE];
        let y = over.up::<E>(x, &mut fine);
        for y in y.iter_mut() {
            *y -= 0.25 * *y * *y * *y;
        }
        over.down::<E>(y, x);
    }

    fn whole(path: Path, times: usize, x: &[f32], sizes: &[usize]) -> Vec<f32> {
        let mut over = Over::new(times);
        let mut x = x.to_vec();
        let mut from = 0;
        for n in sizes.iter().cycle() {
            let to = (from + n).min(x.len());
            let (over, x) = (&mut over, &mut x[from..to]);
            on_path!(path, there_and_back(over: &mut Over, x: &mut [f32]));
            from = to;
            if from == 1_000 {
                break;
            }
        }
        x
    }

    #[test]
    fn it_is_the_same_however_it_is_divided_and_on_any_machine() {
        let mut seed = 1u32;
        let noise = std::iter::repeat_with(|| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
        });
        let x = &noise.take(1_000).collect::<Vec<_>>();
        for times in [1, 2, 4, 8] {
            let want = whole(Path::Plain, times, x, &[1]);
            for path in Path::all() {
                for sizes in [&[RUN][..], &[7, 1, 31, 8]] {
                    assert!(whole(path, times, x, sizes) == want, "{times} {path:?}");
                }
            }
        }
    }

    #[test]
    fn going_up_and_down_again_is_only_a_delay() {
        for times in [2, 4, 8] {
            let mut over = Over::new(times);
            let late = over.late();
            let x: Vec<f32> = (0..400).map(|i| (i as f32 * 0.05).sin()).collect();
            let mut y = x.clone();
            for y in y.chunks_mut(RUN) {
                let mut fine = [0.0; FINE];
                let up = over.up::<crate::parts::wide::Loops>(y, &mut fine);
                over.down::<crate::parts::wide::Loops>(up, y);
            }
            for i in 100..400 {
                assert!((y[i] - x[i - late]).abs() < 2e-4, "{times}x at {i}");
            }
        }
    }

    #[test]
    fn what_waits_is_late_by_as_much_as_it_is_told() {
        let mut late = Late::default();
        let mut x: Vec<f32> = (1..=100).map(|k| k as f32).collect();
        for x in x.chunks_mut(RUN) {
            late.run(x, 40);
        }
        assert!(x[..40].iter().all(|x| *x == 0.0));
        assert!(x[40..].iter().zip(1..).all(|(x, k)| *x == k as f32));
    }
}
