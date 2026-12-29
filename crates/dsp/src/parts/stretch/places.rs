//! **Where every window is taken from, and where it is laid down.**

/// About a hit nothing is stretched, and the beginning is one too, since what has been cut
/// to size mostly begins with one: so long before it, in seconds…
const BEFORE: f64 = 0.004;
/// …and so long after…
const AFTER: f64 = 0.020;
/// …but no more than this much of the way to the next one.
const MOST: f64 = 0.4;
/// Within that time the window before the hit comes in again after it: this much of it the
/// change takes, and half as much goes by first.
const RETURN: f64 = 0.6;
/// The windows on either side of a hit part before it, over this many samples at 48 kHz and half
/// as many before it.
pub const EDGE: f32 = 24.0;
/// How many windows overlap. The squares of three of Hann's add up to the same everywhere, and
/// more than three are no better by any measure.
const OVER: i64 = 3;
/// Over how many windows it is worked out how much longer the sound becomes.
const LATELY: usize = 3;

/// Which moment of the recording is heard when.
pub struct Map {
    /// Hits, with the beginning before them and the end after: when, and what.
    cuts: Vec<[i64; 2]>,
    /// For how long nothing is stretched after each of them.
    after: Vec<f64>,
    /// The corners of the line that goes through them.
    corners: Vec<[f64; 2]>,
    /// [`EDGE`] at this rate.
    edge: i64,
}

/// What the middle of a window is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum On {
    #[default]
    Between,
    Hit,
    End,
}

/// One window.
#[derive(Clone, Copy, Debug, Default)]
pub struct Place {
    /// Where its middle is in what comes out, and where in the recording.
    pub to: i64,
    pub from: i64,
    pub size: usize,
    pub on: On,
    /// How many times as long the sound becomes about there.
    pub longer: f64,
}

impl Map {
    /// From a recording as long as the first of `long` to one as long as the second,
    /// evenly but for what is about the hits.
    pub fn through(hits: &[usize], long: [usize; 2], rate: f32) -> Self {
        let [from, to] = long.map(|l| l as i64);
        let ratio = to as f64 / from as f64;
        let mut cuts = vec![[0, 0]];
        cuts.extend(
            hits.iter()
                .map(|&h| [(h as f64 * ratio).round() as i64, h as i64]),
        );
        cuts.push([to, from]);

        let apart = |i: usize| {
            let [to, from] = [0, 1].map(|k| (cuts[i + 1][k] - cuts[i][k]) as f64);
            to.min(from) * MOST
        };
        let mut corners = Vec::new();
        let mut after = Vec::new();
        for (i, cut) in cuts.iter().enumerate() {
            let [to, from] = cut.map(|c| c as f64);
            if i > 0 {
                let before = (BEFORE * f64::from(rate)).min(apart(i - 1));
                corners.push([to - before, from - before]);
            }
            corners.push([to, from]);
            after.push(0.0);
            if i + 1 < cuts.len() {
                after[i] = (AFTER * f64::from(rate)).min(apart(i));
                corners.push([to + after[i], from + after[i]]);
            }
        }
        Self {
            cuts,
            after,
            corners,
            edge: (EDGE * super::scale(rate)) as i64,
        }
    }

    /// What is heard at `to`.
    fn from(&self, to: i64) -> i64 {
        let to = to as f64;
        let next = self.corners.partition_point(|c| c[0] <= to);
        let next = next.clamp(1, self.corners.len() - 1);
        let ([a, x], [b, y]) = (self.corners[next - 1], self.corners[next]);
        let part = ((to - a) / (b - a).max(1e-9)).clamp(0.0, 1.0);
        (x + part * (y - x)).round() as i64
    }

    /// All windows in order, `size` being the one to use for a moment of the recording. One
    /// stands on every hit, and between them they overlap.
    pub fn places(&self, size: impl Fn(i64) -> usize) -> Vec<Place> {
        let at = |to: i64, from: i64, on: On| Place {
            to,
            from,
            size: size(from),
            on,
            longer: 1.0,
        };
        let mut places = Vec::new();
        for (i, two) in self.cuts.windows(2).enumerate() {
            let mut to = two[0][0];
            let end = two[1][0];
            places.push(at(to, two[0][1], if i > 0 { On::Hit } else { On::Between }));
            loop {
                let step = self.step(i, to, &size);
                to += step;
                if to >= end - step / 4 {
                    break;
                }
                places.push(at(to, self.from(to), On::Between));
            }
        }
        let [to, from] = self.cuts[self.cuts.len() - 1];
        places.push(at(to, from, On::End));
        // What stands on a hit or on the end is as it was recorded.
        let between = |i: &usize| places[*i].on == On::Between;
        let stretched: Vec<usize> = (1..places.len()).filter(between).collect();
        for i in stretched {
            let (now, then) = (places[i], places[i.saturating_sub(LATELY)]);
            places[i].longer = (now.to - then.to) as f64 / (now.from - then.from).max(1) as f64;
        }
        places
    }

    /// How far it is from the window at `to`, after the `i`th hit, to the next: a third of the
    /// shorter of the two, or less, so that no moment is without half a window over it. Of a
    /// sound that becomes much longer there is little between two hits to look at, and all
    /// windows are cut to that.
    fn step(&self, i: usize, to: i64, size: impl Fn(i64) -> usize) -> i64 {
        let ([start, begin], [end, next]) = (self.cuts[i], self.cuts[i + 1]);
        let settled = (1.5 * RETURN * self.after[i]) as i64;
        let window = |to: i64| size(self.from(to)) as i64;
        // As far as this from its middle a window is at least half of what it is there.
        let left = |to: i64| {
            let (here, there) = (to - start, self.from(to) - begin);
            if here == there {
                return window(to) / 4;
            }
            (here.min(there) - settled).clamp(0, window(to) / 4)
        };
        let right = {
            let least = (end - to).min(next - self.from(to));
            (least - self.edge - self.edge / 2).clamp(0, window(to) / 4)
        };
        let mut step = window(to) / OVER;
        step = step.min(window(to + step) / OVER);
        let least = step / 32 + 1;
        while step > least && step > right + left(to + step) {
            step -= step / 8 + 1;
        }
        step
    }

    /// Take from the window at `place` what is on the other side of a hit, where the recording
    /// is elsewhere already, or beyond the beginning or the end, where it is not at all.
    pub fn part(&self, place: &Place, window: &mut [f32]) {
        let half = window.len() as i64 / 2;
        let edge = self.edge;
        let first = (self.cuts).partition_point(|c| c[1] < place.from - 2 * half);
        for (&[to, from], after) in self.cuts.iter().zip(&self.after).skip(first) {
            if from >= place.from + 2 * half {
                break;
            }
            if place.from >= from && to - from == place.to - place.from {
                continue;
            }
            let back = ((RETURN * after) as i64).max(2);
            // How far each sample is from the hit, in the recording and in what comes out.
            let [there, here] = [place.from - half - from, place.to - half - to];
            let [least, most] = [there.min(here), there.max(here)];
            for (i, w) in window.iter_mut().enumerate() {
                *w *= if from >= place.from {
                    1.0 - rising(most + i as i64 + edge + edge / 2, edge)
                } else {
                    rising(least + i as i64 - back / 2, back)
                };
            }
        }
    }
}

/// From nothing at 0 to one after `long`, evenly in power.
fn rising(at: i64, long: i64) -> f32 {
    if at <= 0 {
        return 0.0;
    }
    if at >= long {
        return 1.0;
    }
    (at as f32 / long as f32 * std::f32::consts::FRAC_PI_2)
        .sin()
        .powi(2)
}
