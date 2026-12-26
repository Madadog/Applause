//! **One valve that is asked for too much**: the drive of the pianos' preamp,
//! the organ's, and the amplifier in the rotary speaker's cabinet.
//!
//! One curve, `x / √(1 + x²)`, that does not stand in its middle, so that it
//! gives way on one side before the other and makes even harmonics as well as
//! odd ones. What goes over its edge pushes it further over, for a fiftieth of a
//! second: that is a valve's grid drawing current, and is why a chord held into
//! it thickens after it has begun. It is worked out at four times the rate and
//! averaged from each sample to the next (Parker, Zavalishin and Le Bivic 2016),
//! which for this curve is a division.
//!
//! It is held to a loudness: at any drive a sound of [`USUAL`] comes out about
//! as loud as it went in, so turning it is hearing what it does.

use super::half::{settle, times, Down, Up};

/// How loud what goes in is taken to be.
const USUAL: f32 = 0.25;
/// How far from the middle it stands, and how much further it can be pushed.
const LEAN: f32 = 0.22;
const GRAB: f32 = 0.35;

#[derive(Clone, Copy, Debug)]
pub struct Valve {
    up: Up,
    down: Down,
    times: usize,
    gain: f32,
    level: f32,
    /// The last input, and √(1 + it²).
    was: f32,
    root: f32,
    /// How far what went over the edge has pushed it, and how quickly that
    /// goes away.
    shift: f32,
    slow: f32,
    /// What comes out of it when nothing goes in; and what is steady beyond
    /// that, taken off.
    rest: f32,
    still: f32,
    by: f32,
}

#[inline]
fn curve(x: f32) -> f32 {
    x / (1.0 + x * x).sqrt()
}

impl Valve {
    pub fn new(rate: f32) -> Self {
        let share = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / rate).exp();
        let times = times(rate);
        let mut v = Valve {
            up: Up::new(times),
            down: Down::new(times),
            times,
            gain: 1.0,
            level: 1.0,
            was: 0.0,
            root: 1.0,
            shift: 0.0,
            slow: share(8.0),
            rest: curve(LEAN),
            still: 0.0,
            by: share(9.0),
        };
        v.clear();
        v
    }

    /// `drive` is from 0, where it does next to nothing, to 1.
    pub fn set(&mut self, drive: f32) {
        (self.gain, self.level) = Self::gains(drive);
    }

    fn gains(drive: f32) -> (f32, f32) {
        let gain = 0.25 * 10f32.powf(drive.clamp(0.0, 1.0) * 42.0 / 20.0);
        let out = curve(gain * USUAL + LEAN) - curve(LEAN - gain * USUAL);
        (gain, 2.0 * USUAL / out)
    }

    pub fn clear(&mut self) {
        self.up.clear();
        self.down.clear();
        (self.shift, self.was, self.still) = (0.0, LEAN, 0.0);
        self.root = (1.0 + LEAN * LEAN).sqrt();
    }

    /// To be called now and then, at moments that do not depend on the size of
    /// the blocks.
    pub fn settle(&mut self) {
        self.up.settle();
        self.down.settle();
        settle(std::slice::from_mut(&mut self.shift));
        settle(std::slice::from_mut(&mut self.still));
    }

    #[inline]
    pub fn one(&mut self, x: f32) -> f32 {
        let mut fine = self.up.one(x * self.gain);
        let lean = LEAN - self.shift;
        let mut over = 0.0;
        for x in &mut fine[..self.times] {
            let u = *x + lean;
            let root = (1.0 + u * u).sqrt();
            *x = (u + self.was) / (root + self.root) - self.rest;
            (self.was, self.root) = (u, root);
            over += (u - 1.0).max(0.0);
        }
        let over = (over / self.times as f32).min(4.0);
        self.shift += self.slow * (GRAB * over - self.shift);
        let mut out = [0.0];
        self.down.run(&fine[..self.times], &mut out);
        // Where it stands, followed slowly, is not part of the sound.
        self.still += self.by * (out[0] - self.still);
        (out[0] - self.still) * self.level
    }

    pub fn run(&mut self, x: &mut [f32]) {
        for x in x {
            *x = self.one(*x);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn through(drive: f32, level: f32) -> Vec<f32> {
        let mut v = Valve::new(48_000.0);
        v.set(drive);
        let mut x: Vec<f32> = (0..48_000)
            .map(|n| level * (std::f32::consts::TAU * (220.0 * n as f32 / 48_000.0).fract()).sin())
            .collect();
        v.run(&mut x);
        x.split_off(24_000)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn it_is_about_as_loud_however_hard_it_is_driven() {
        let clean = 0.25 / 2f32.sqrt();
        for drive in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let db = 20.0 * (rms(&through(drive, 0.25)) / clean).log10();
            assert!(db.abs() < 3.5, "{drive}: {db:+.2} dB");
        }
    }

    #[test]
    fn it_says_nothing_when_nothing_is_said() {
        let mut v = Valve::new(48_000.0);
        v.set(0.8);
        let mut x = vec![0.0f32; 4_800];
        v.run(&mut x);
        assert!(x.iter().all(|x| x.abs() < 1e-6), "{:?}", &x[..4]);
    }
}
