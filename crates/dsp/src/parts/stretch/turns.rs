//! **Turning a window of sound so that it goes on from the one before**.
//!
//! What sounds at a window's middle has gone round by some angle since the last
//! one was laid down, and the recording has gone round by another. The
//! difference is what every partial has to be turned by. The usual way is to
//! work out each partial's frequency and count its turns. There is a shorter one,
//! which is exact: read the recording once more, at the place it *would* have been
//! read at had nothing been stretched (the last place, and on by as much as has
//! gone by in what comes out). That window goes on from the last by itself. The
//! angle between it and the window wanted, and what the last was turned by
//! already, is the answer, and no frequency is asked for.
//!
//! One angle for each peak of the spectrum and everything that belongs to it, the
//! same for all sides, so that a partial keeps its shape and its place (J. Laroche
//! and M. Dolson, "Improved phase vocoder time-scale modification of audio", 1999).
//!
//! A voice is more than its partials: they all start together with each pulse, and
//! turned each by its own rounding they drift apart within a few windows, which is the
//! hollow sound of a phase vocoder. But a voice is turned right by moving the whole of it
//! in time. So it is asked of every window whether *one* move explains all of the
//! angles of many partials; and as far as one does, all are drawn towards it. A chord
//! has no such move, and is left as it was.

use super::pair::{Bins, Lens};

/// Up to where the partials are asked whether they move as one, in Hz.
const VOICE: f32 = 7000.0;
/// How far the move may be, in windows: more than half the period of the lowest
/// voice, less than what the window's ends would spoil.
const FAR: f32 = 0.1;
/// How much of the sound agrees on a move where it is a voice in part, and where it is one
/// altogether. Of a chord a third does, by chance.
const AGREES: [f32; 2] = [0.5, 0.9];
/// But a move can be found for any few partials, whatever they are. So many it takes to be a
/// voice in part, and altogether.
const PARTIALS: [f32; 2] = [8.0, 14.0];
/// What counts as a partial, in parts of the loudest one's power.
const LOUD: f32 = 1e-3;

/// Which bins belong together: each peak, and what is round it.
#[derive(Clone, Default)]
pub struct Regions {
    pub peaks: Vec<usize>,
    /// Where each of them ends; the first begins at 0.
    pub ends: Vec<usize>,
}

impl Regions {
    /// The peaks of a spectrum are the bins greater than the two on either side, and
    /// what lies between two of them is parted where it is least.
    pub fn of(&mut self, power: &[f32]) {
        self.peaks.clear();
        self.ends.clear();
        let last = power.len() - 1;
        // Written down each time and only kept if it is one: there is no telling which way
        // the next goes, so there is nothing here to guess wrong.
        self.peaks.resize(last / 2 + 2, 0);
        let mut found = 0;
        if last >= 4 {
            // At the ends there is one bin fewer to be greater than.
            let mut look = |k: usize, peak: bool| {
                self.peaks[found] = k;
                found += usize::from(peak);
            };
            let beside = |k: usize| power[k] > power[k - 1] && power[k] >= power[k + 1];
            look(1, beside(1) && power[1] >= power[3]);
            for (i, p) in power.windows(5).enumerate() {
                let near = (p[2] > p[1]) & (p[2] >= p[3]);
                look(i + 2, near & (p[2] > p[0]) & (p[2] >= p[4]));
            }
            look(
                last - 1,
                beside(last - 1) && power[last - 1] > power[last - 3],
            );
        }
        self.peaks.truncate(found);
        if self.peaks.is_empty() {
            let more = |m: usize, k: usize| if power[k] > power[m] { k } else { m };
            self.peaks.push((0..=last).fold(0, more));
        }
        for two in self.peaks.windows(2) {
            let less = |m: usize, k: usize| if power[k] < power[m] { k } else { m };
            self.ends.push((two[0]..two[1]).fold(two[0], less));
        }
        self.ends.push(last + 1);
    }

    /// The bins of each.
    pub fn each(&self) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
        let begins = std::iter::once(0).chain(self.ends.iter().copied());
        begins.zip(&self.ends).map(|(a, &b)| a..b)
    }

    /// For each peak, which of the regions of `other` it falls in, where that is of a
    /// transform `other_n` long and this one of `n`.
    pub fn within<'a>(
        &'a self,
        n: usize,
        other: &'a Self,
        other_n: usize,
    ) -> impl Iterator<Item = usize> + 'a {
        let mut i = 0;
        self.peaks.iter().map(move |&k| {
            let k = (k * other_n + n / 2) / n;
            while other.ends[i] <= k && i + 1 < other.ends.len() {
                i += 1;
            }
            i
        })
    }

    /// The cosine and the sine of what each region is turned by, for every bin.
    pub fn spread(&self, turns: &[f32]) -> Bins {
        let mut by = Bins::default();
        for (bins, turn) in self.each().zip(turns) {
            let (sin, cos) = turn.sin_cos();
            by.re.resize(bins.end, cos);
            by.im.resize(bins.end, sin);
        }
        by
    }

    /// What there is of `power` in each.
    pub fn sums(&self, power: &[f32]) -> Vec<f32> {
        self.each().map(|r| power[r].iter().sum()).collect()
    }
}

/// How far `x` is on the way from the one to the other.
pub fn part(x: f32, [none, all]: [f32; 2]) -> f32 {
    ((x - none) / (all - none)).clamp(0.0, 1.0)
}

/// An angle between −π and π.
pub fn wrapped(a: f32) -> f32 {
    let turns = a / std::f32::consts::TAU;
    (turns - turns.round()) * std::f32::consts::TAU
}

/// How the spectrum of the window wanted differs from the one that would go on: added up
/// over the sides, and turned by what the last was.
#[derive(Default)]
pub struct Between {
    pub d: Bins,
    /// Twice the size, for the way back; and the numbers in it.
    wave: Bins,
}

impl Between {
    pub fn clear(&mut self, n: usize) {
        for v in [&mut self.d.re, &mut self.d.im] {
            v.clear();
            v.resize(n / 2 + 1, 0.0);
        }
    }

    /// Turn what is here, of a transform of `n`, by what the regions of the last one were,
    /// which may have been of another size.
    pub fn turn(&mut self, n: usize, last: &Regions, turns: &[f32], last_n: usize) {
        let mut from = 0;
        for (&end, turn) in last.ends.iter().zip(turns) {
            // The first bin that is nearer to the next region.
            let end = (end * n).saturating_sub(n / 2).div_ceil(last_n);
            let end = end.clamp(from, n / 2 + 1);
            let (sin, cos) = turn.sin_cos();
            let re = self.d.re[from..end].iter_mut();
            for (re, im) in re.zip(&mut self.d.im[from..end]) {
                (*re, *im) = (*re * cos - *im * sin, *re * sin + *im * cos);
            }
            from = end;
        }
    }

    /// The angle for each of `regions`.
    pub fn angles(&mut self, lens: &mut Lens, rate: f32, regions: &Regions) -> Vec<f32> {
        let n = lens.size() as f32;
        let many = part(self.partials(regions, n / rate), PARTIALS);
        let (by, agree) = match many > 0.0 {
            true => self.whole(lens, rate),
            false => (0.0, 0.0),
        };
        let draw = part(agree, AGREES) * many;
        let angle = |&k: &usize| {
            let (re, im) = (self.d.re[k], self.d.im[k]);
            if draw == 0.0 {
                return im.atan2(re);
            }
            let size = draw * (re * re + im * im).sqrt();
            let turns = k as f32 * by / n;
            let (sin, cos) = (-(turns - turns.round()) * std::f32::consts::TAU).sin_cos();
            (im + size * sin).atan2(re + size * cos)
        };
        // What is not a number must not be handed on from window to window.
        let turns = regions.peaks.iter().map(angle);
        turns.map(|t| if t.is_finite() { t } else { 0.0 }).collect()
    }

    /// How many of the peaks up to 7 kHz are loud, with `bins` to a hertz.
    fn partials(&self, regions: &Regions, bins: f32) -> f32 {
        let below = |k: &&usize| (**k as f32) < VOICE * bins;
        let of = regions.peaks.iter().take_while(below);
        let sizes = of.map(|&k| self.d.re[k].hypot(self.d.im[k]));
        let most = sizes.clone().fold(0.0f32, f32::max);
        sizes.filter(|&s| s > LOUD * most).count() as f32
    }

    /// The one move that explains the most of the angles, in samples, and how much
    /// of the sound agrees, 0 to 1.
    fn whole(&mut self, lens: &mut Lens, rate: f32) -> (f32, f32) {
        let n = lens.size();
        let used = ((VOICE * n as f32 / rate) as usize).clamp(2, n / 2);
        for v in [&mut self.wave.re, &mut self.wave.im] {
            v.clear();
            v.resize(n, 0.0);
        }
        // Each at the root of its size: no one partial decides, and what is hardly
        // there does not either.
        let mut all = 0.0f32;
        let of = self.d.re[..used].iter().zip(&self.d.im[..used]);
        let to = self.wave.re.iter_mut().zip(&mut self.wave.im);
        for ((to_re, to_im), (&re, &im)) in to.zip(of) {
            let root = (re * re + im * im).sqrt().sqrt();
            let by = 1.0 / (root + 1e-15);
            *to_re = re * by;
            *to_im = im * by;
            all += root;
        }
        if all <= 1e-12 {
            return (0.0, 0.0);
        }
        lens.back(&mut self.wave);
        let far = ((FAR * n as f32) as usize).max(2);
        let at = |t: i32| self.wave.re[t.rem_euclid(n as i32) as usize];
        let far = far as i32;
        let best = (-far..=far).fold(0, |m, t| if at(t) > at(m) { t } else { m });
        let (a, b, c) = (at(best - 1), at(best), at(best + 1));
        let bend = a - 2.0 * b + c;
        let beside = if best.abs() < far && bend < 0.0 {
            0.5 * (a - c) / bend
        } else {
            0.0
        };
        (best as f32 + beside, b / all)
    }
}
