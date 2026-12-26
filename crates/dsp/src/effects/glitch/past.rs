//! **What has been played**, for as long as it may be asked for: a ring of the
//! last ten seconds or more, both sides in one place, and a read between its
//! samples.
//!
//! A place in it is a number of frames written since the beginning, so a place
//! means the same sound for as long as it is kept, and says by itself whether
//! it is too old or has not come yet.

use crate::effects::common::ease;

/// How much is kept at the least, in seconds.
pub(crate) const KEPT: f32 = 10.0;

pub(crate) struct Past {
    ring: Vec<[f32; 2]>,
    mask: usize,
    written: i64,
}

impl Past {
    pub fn new() -> Self {
        Self {
            ring: vec![[0.0; 2]; 8],
            mask: 7,
            written: 0,
        }
    }

    /// Empty, and long enough for `rate`. Allocates.
    pub fn prepare(&mut self, rate: f32) {
        let size = ((rate * KEPT) as usize).next_power_of_two().max(8);
        self.ring = vec![[0.0; 2]; size];
        self.mask = size - 1;
        self.written = 0;
    }

    pub fn len(&self) -> i64 {
        self.ring.len() as i64
    }

    /// The place the next frame will have.
    pub fn end(&self) -> i64 {
        self.written
    }

    pub fn write(&mut self, l: &[f32], r: &[f32]) {
        for (l, r) in l.iter().zip(r) {
            self.ring[self.written as usize & self.mask] = [*l, *r];
            self.written += 1;
        }
    }

    pub fn push(&mut self, x: [f32; 2]) {
        self.ring[self.written as usize & self.mask] = x;
        self.written += 1;
    }

    /// Let the last `n` frames die away, for what comes next not to follow on
    /// from them.
    pub fn close(&mut self, n: i64) {
        for k in 0..n.min(self.written) {
            let x = &mut self.ring[(self.written - 1 - k) as usize & self.mask];
            *x = x.map(|x| x * ease(k as f32 / n as f32));
        }
    }

    #[inline]
    fn get(&self, at: i64) -> [f32; 2] {
        self.ring[at as usize & self.mask]
    }

    /// The frame before `at`, the one there and the two after it, whatever is
    /// there: whoever asks sees to it that they are what it means.
    #[inline]
    pub fn four(&self, at: i64) -> [[f32; 2]; 4] {
        [0, 1, 2, 3].map(|k| self.get(at - 1 + k))
    }

    /// `N` frames from `at` on, where they lie, unless they go over the end and
    /// round. Whatever is there, as above.
    #[inline]
    pub fn stretch<const N: usize>(&self, at: i64) -> Option<&[[f32; 2]; N]> {
        let first = at as usize & self.mask;
        self.ring.get(first..first + N)?.try_into().ok()
    }

    /// The oldest place there is.
    fn oldest(&self) -> i64 {
        self.written - self.len()
    }

    /// The frame at `at`, nothing for one that is gone.
    #[inline]
    pub fn frame(&self, at: i64) -> [f32; 2] {
        match at >= self.oldest() && at < self.written {
            true => self.get(at),
            false => [0.0; 2],
        }
    }

    /// The sound `off` frames after `base`, by the cubic through the four
    /// frames round it. `newest` is the last frame that may be known of. Right
    /// up against it there is only the line between the last two, and a head
    /// that runs past it stays with it.
    #[inline]
    pub fn read(&self, base: i64, off: f64, newest: i64) -> [f32; 2] {
        let whole = off.floor();
        let at = base + whole as i64;
        let f = (off - whole) as f32;
        if at >= newest {
            return self.frame(newest);
        }
        if f == 0.0 {
            return self.frame(at);
        }
        if at + 2 > newest {
            let (a, b) = (self.frame(at), self.frame(at + 1));
            return [0, 1].map(|s| a[s] + (b[s] - a[s]) * f);
        }
        if at - 1 < self.oldest() {
            return [0.0; 2];
        }
        let (a, b, c, d) = (
            self.get(at - 1),
            self.get(at),
            self.get(at + 1),
            self.get(at + 2),
        );
        let mut out = [0.0; 2];
        for s in 0..2 {
            let c1 = 0.5 * (c[s] - a[s]);
            let c2 = a[s] - 2.5 * b[s] + 2.0 * c[s] - 0.5 * d[s];
            let c3 = 0.5 * (d[s] - a[s]) + 1.5 * (b[s] - c[s]);
            out[s] = ((c3 * f + c2) * f + c1) * f + b[s];
        }
        out
    }

    /// The same for a head going past at `speed` frames a sample. Faster than
    /// it was played, what it passes over is averaged rather than skipped, or
    /// the top of it would fold back down.
    #[inline]
    pub fn read_at(&self, base: i64, off: f64, speed: f64, newest: i64) -> [f32; 2] {
        let fast = speed.abs();
        if fast <= 1.05 {
            return self.read(base, off, newest);
        }
        let taps = (fast.ceil() as usize).min(8);
        let mut sum = [0.0; 2];
        for k in 0..taps {
            // About the middle, so that nothing is moved in time.
            let to = (k as f64 + 0.5) / taps as f64 - 0.5;
            let x = self.read(base, off + to * speed, newest);
            sum = [sum[0] + x[0], sum[1] + x[1]];
        }
        sum.map(|x| x / taps as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_the_same_sound_until_it_is_gone() {
        let mut p = Past::new();
        let x: Vec<f32> = (0..20).map(|k| k as f32).collect();
        p.write(&x[..10], &x[..10]);
        assert_eq!(p.frame(5), [5.0; 2]);
        assert_eq!(p.frame(10), [0.0; 2], "not played yet");
        assert_eq!(p.read(4, 1.5, 9), [5.5; 2], "a line is read as a line");
        assert_eq!(p.read(4, 4.5, 9), [8.5; 2], "and so is the end of it");
        assert_eq!(p.read(4, 9.5, 9), [9.0; 2], "nothing is newer");
        p.write(&x[10..], &x[10..]);
        assert_eq!(p.frame(5), [0.0; 2], "gone");
        assert_eq!(p.frame(12), [12.0; 2]);
    }
}
