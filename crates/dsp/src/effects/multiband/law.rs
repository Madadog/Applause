//! **How far a band is turned, for how loud it is**: down above one line, up
//! below another, with a bend at each. And how loud it *is*: a level that
//! stands still for a steady note, however low.

use super::super::level::{exp2, log2, Highest, DB};
use super::split::{Eight, LANES};

/// What one band goes by, as it is shown: levels in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Law {
    pub down_from: f32,
    pub down_ratio: f32,
    pub up_from: f32,
    pub up_ratio: f32,
    pub knee: f32,
    /// The most it is turned up, and the level under which it is let be.
    pub most: f32,
    pub floor: f32,
}

/// Over how many dB under the floor it lets go of what it turned up.
pub const FADES: f32 = 12.0;

/// How far a level is past a line, bent over `knee` about it.
#[inline(always)]
fn past(over: f32, knee: f32) -> f32 {
    let half = 0.5 * knee;
    let into = over + half;
    let into = if into > 0.0 { into } else { 0.0 };
    let bent = if into < knee { into } else { knee };
    bent * bent / (2.0 * knee) + (into - bent)
}

impl Law {
    /// The change at `level`, both in dB.
    pub fn change(&self, level: f32) -> f32 {
        let mut lanes = Lanes::default();
        for i in 0..LANES {
            lanes.set(i, self);
        }
        DB * lanes.change(&[level / DB; LANES])[0]
    }
}

/// The least a bend is, in octaves, so that nothing is divided by nothing.
const CORNER: f32 = 1e-3;

/// Eight of them, in octaves.
#[derive(Clone, Copy, Default)]
pub struct Lanes {
    down_from: Eight,
    down_slope: Eight,
    up_from: Eight,
    up_slope: Eight,
    knee: Eight,
    most: Eight,
    floor: Eight,
}

impl Lanes {
    pub fn set(&mut self, i: usize, law: &Law) {
        self.down_from[i] = law.down_from / DB;
        self.down_slope[i] = 1.0 / law.down_ratio.max(1.0) - 1.0;
        self.up_from[i] = law.up_from / DB;
        self.up_slope[i] = 1.0 - 1.0 / law.up_ratio.max(1.0);
        self.knee[i] = (law.knee / DB).max(CORNER);
        self.most[i] = law.most / DB;
        self.floor[i] = law.floor / DB;
    }

    /// Towards `to`, by `part` of the way.
    pub fn nearer(&mut self, to: &Lanes, part: f32) {
        for (x, to) in self.each_mut().into_iter().zip(to.each()) {
            for (x, to) in x.iter_mut().zip(to) {
                *x += (to - *x) * part;
            }
        }
    }

    fn each_mut(&mut self) -> [&mut Eight; 7] {
        let Lanes {
            down_from,
            down_slope,
            up_from,
            up_slope,
            knee,
            most,
            floor,
        } = self;
        [down_from, down_slope, up_from, up_slope, knee, most, floor]
    }

    fn each(&self) -> [&Eight; 7] {
        [
            &self.down_from,
            &self.down_slope,
            &self.up_from,
            &self.up_slope,
            &self.knee,
            &self.most,
            &self.floor,
        ]
    }

    #[inline(always)]
    pub fn change(&self, level: &Eight) -> Eight {
        let mut out = [0.0; LANES];
        for i in 0..LANES {
            let down = self.down_slope[i] * past(level[i] - self.down_from[i], self.knee[i]);
            let up = self.up_slope[i] * past(self.up_from[i] - level[i], self.knee[i]);
            let up = if up < self.most[i] { up } else { self.most[i] };
            let left = 1.0 + (level[i] - self.floor[i]) * (DB / FADES);
            let left = if left > 0.0 { left } else { 0.0 };
            let left = if left < 1.0 { left } else { 1.0 };
            out[i] = down + up * left;
        }
        out
    }
}

/// How loud each lane is: the highest it has been over half a turn of the
/// lowest note in the band, so that a steady note is one level and the gain that
/// follows from it does not bend the note; or an average over a little longer.
#[derive(Clone, Copy)]
pub struct Loud {
    high: Highest<LANES>,
    square: Eight,
    /// How much of a sample goes into the average.
    takes: Eight,
}

impl Default for Loud {
    fn default() -> Self {
        Self::new()
    }
}

impl Loud {
    pub const fn new() -> Self {
        Self {
            high: Highest::new(),
            square: [0.0; LANES],
            takes: [1.0; LANES],
        }
    }

    /// Lane `i` has notes with half a turn as long as this many samples.
    pub fn tune(&mut self, i: usize, half: f32) {
        self.high.each[i] = (half / 3.0).ceil();
        self.takes[i] = 1.0 - (-1.0 / (1.5 * half)).exp();
    }

    pub fn clear(&mut self) {
        self.high.fill([0.0; LANES]);
        self.square = [0.0; LANES];
    }

    /// Go on by the other of the two from the level it was at.
    pub fn carry(&mut self, average: bool) {
        match average {
            true => self.square = self.high.step(&[0.0; LANES]).map(|x| x * x),
            false => self.high.fill(self.square.map(f32::sqrt)),
        }
    }

    /// Every sample as the level it is at, one way or the other.
    #[inline(always)]
    pub fn read(&mut self, x: &mut [Eight], average: bool) {
        let mut now = *self;
        for x in x {
            *x = match average {
                true => now.average(x),
                false => now.high.step(x),
            };
        }
        *self = now;
    }

    /// Twice the mean square, so that a tone reads its own peak either way.
    #[inline(always)]
    fn average(&mut self, x: &Eight) -> Eight {
        let mut out = [0.0; LANES];
        for i in 0..LANES {
            let now = 2.0 * x[i] * x[i];
            self.square[i] += (now - self.square[i]) * self.takes[i];
            let kept = if self.square[i] > 1e-24 {
                self.square[i]
            } else {
                0.0
            };
            self.square[i] = kept;
            out[i] = kept.sqrt();
        }
        out
    }
}

/// Levels as octaves, each side its own or as loud as the louder.
#[inline(always)]
pub fn octaves(level: &Eight, link: f32) -> Eight {
    let mut out = [0.0; LANES];
    for i in 0..LANES {
        out[i] = log2(level[i]);
    }
    let mut both = [0.0; LANES];
    for i in 0..LANES {
        let other = out[(i + LANES / 2) % LANES];
        let top = if other > out[i] { other } else { out[i] };
        both[i] = out[i] + (top - out[i]) * link;
    }
    both
}

/// A gain on its way to where it should be: so much of what is left each
/// sample, one part when it falls and another when it rises. What a float has
/// no room for is carried over, so that a slow one gets there too.
#[derive(Clone, Copy, Default)]
pub struct Follow {
    pub now: Eight,
    over: Eight,
}

impl Follow {
    /// Where to go each sample, as where it is.
    #[inline(always)]
    pub fn run(&mut self, to: &mut [Eight], falls: &Eight, rises: &Eight) {
        let mut now = *self;
        for to in to {
            *to = now.step(to, falls, rises);
        }
        *self = now;
    }

    #[inline(always)]
    fn step(&mut self, to: &Eight, falls: &Eight, rises: &Eight) -> Eight {
        for i in 0..LANES {
            let by = to[i] - self.now[i];
            let part = if by < 0.0 { falls[i] } else { rises[i] };
            let step = by * part + self.over[i];
            let now = self.now[i] + step;
            self.over[i] = step - (now - self.now[i]);
            self.now[i] = now;
        }
        self.now
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether it is as good as doing nothing.
    pub fn rests(&self) -> bool {
        self.now.iter().all(|x| x.abs() < 1e-6)
    }
}

/// `x` octaves as a gain.
#[inline(always)]
pub fn gains(x: &Eight) -> Eight {
    let mut out = [0.0; LANES];
    for i in 0..LANES {
        out[i] = exp2(x[i]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_turns_down_above_one_line_and_up_below_the_other() {
        let law = Law {
            down_from: -20.0,
            down_ratio: 4.0,
            up_from: -40.0,
            up_ratio: 2.0,
            knee: 0.0,
            most: 12.0,
            floor: -80.0,
        };
        for (level, want) in [
            (0.0, -15.0),
            (-12.0, -6.0),
            (-20.0, 0.0),
            (-30.0, 0.0),
            (-40.0, 0.0),
            (-50.0, 5.0),
            (-70.0, 12.0),
            (-86.0, 6.0),
            (-100.0, 0.0),
        ] {
            let is = law.change(level);
            assert!((is - want).abs() < 0.01, "{level}: {is}, not {want}");
        }
        let soft = Law { knee: 12.0, ..law };
        // In the middle of a bend it is an eighth of it down, times the slope.
        assert!((soft.change(-20.0) + 0.75 * 1.5).abs() < 0.01);
        assert_eq!(soft.change(-30.0), 0.0);
    }

    #[test]
    fn a_slow_gain_gets_there() {
        let mut f = Follow::default();
        let part = [4e-6; LANES];
        for _ in 0..3_000_000 {
            f.step(&[1.0; LANES], &part, &part);
        }
        assert!((f.now[0] - 1.0).abs() < 1e-4, "{}", f.now[0]);
    }
}
