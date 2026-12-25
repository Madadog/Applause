//! **A bank of oscillators**, for what a transform does not pay for: a note of
//! a few partials, and the lowest partials of a low note, where a bin is wider
//! than the space between them.
//!
//! Each is a sine a sample, its amplitude a straight line from where the last
//! frame had it to where this one does, over the same hop over which the
//! frames crossfade, so a partial is the same whichever of the two plays it and
//! may pass from one to the other between frames. The pitch is followed sample
//! by sample: every oscillator's phase is its own multiple of one sum, the
//! turns the fundamental has made since the hop began, which the voice works
//! out once for all of them.

use super::rough::{fract, sin_turns};

/// The most oscillators.
pub const MOST: usize = 64;

#[derive(Clone)]
pub struct Bank {
    count: usize,
    /// Which component each is.
    pub(super) which: [u16; MOST],
    phase: [f32; MOST],
    ratio: [f32; MOST],
    from: [[f32; 2]; MOST],
    to: [[f32; 2]; MOST],
}

impl Default for Bank {
    fn default() -> Self {
        Bank {
            count: 0,
            which: [0; MOST],
            phase: [0.0; MOST],
            ratio: [0.0; MOST],
            from: [[0.0; 2]; MOST],
            to: [[0.0; 2]; MOST],
        }
    }
}

impl Bank {
    pub fn clear(&mut self) {
        self.count = 0;
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn is_full(&self) -> bool {
        self.count == MOST
    }

    /// Play component `which` over the next hop: from `phase` turns, at
    /// `ratio` times the pitch, from `from` loud to `to`.
    #[inline]
    pub fn push(&mut self, which: usize, phase: f32, ratio: f32, from: [f32; 2], to: [f32; 2]) {
        let k = self.count;
        self.which[k] = which as u16;
        self.phase[k] = phase;
        self.ratio[k] = ratio;
        self.from[k] = from;
        self.to[k] = to;
        self.count += 1;
    }

    /// Add `turns.len()` samples into `l` and `r`. `turns[i]` is how far the
    /// fundamental has gone round since this call began, at sample `i`, and
    /// `gone` how far at the end; `ramp[i]` how much of the hop is over.
    pub fn play(&mut self, turns: &[f32], gone: f32, ramp: &[f32], l: &mut [f32], r: &mut [f32]) {
        let n = turns.len();
        let (ramp, l, r) = (&ramp[..n], &mut l[..n], &mut r[..n]);
        for k in 0..self.count {
            let (p, q) = (self.phase[k], self.ratio[k]);
            let [fl, fr] = self.from[k];
            let [tl, tr] = self.to[k];
            let (dl, dr) = (tl - fl, tr - fr);
            for i in 0..n {
                let s = sin_turns(p + q * turns[i]);
                l[i] += (fl + dl * ramp[i]) * s;
                r[i] += (fr + dr * ramp[i]) * s;
            }
            self.phase[k] = fract(p + q * gone);
        }
    }
}
