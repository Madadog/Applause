//! **What a pickup makes of a string that moves over it.**
//!
//! The magnet's field is stronger the nearer the string is, so a string that
//! swings down into it is heard louder on its way past than one that swings
//! away: what comes out is not how fast the string moves but that times how near
//! it is. It is little for a thin string and a lot for a thick one, which swings
//! further for the same loudness, and it puts a second line beside every high
//! partial of a low note: the sums of the lower ones, which are in tune with the
//! first, where the partial itself is sharp because the string is stiff. The two
//! are five to fifteen hertz apart, and that is the growl.
//!
//! Measured on an electric guitar, all six strings, three places: the lines at
//! `n f` of its low E from the eleventh up are `v (1 + a y)` with the same `a`
//! and the same sign for all of them, and `a y` reaches 0.2 to 0.6 in a note
//! that is neither soft nor hard.

/// Nearer than this, in the field's own lengths, no string comes: there is the
/// magnet. It is made to slow down on its way there, and is never heard more
/// than three and a half times as loud as at rest.
const NEAREST: f32 = 1.2;
/// A swing of this many hertz, as fast as 1, moves a string by 1.
const AT: f32 = 200.0;

/// One coil over, or under, the strings of a course.
#[derive(Clone, Copy, Default, Debug)]
pub struct Pole {
    /// How near the string is to it, against where it rests.
    near: f32,
}

/// What does not change from one sample to the next.
#[derive(Clone, Copy, Default, Debug)]
pub struct Field {
    /// How much nearer a speed of 1 brings the string in a sample.
    step: f32,
    /// How much of where it is it forgets: a magnet does not know where the
    /// string was a while ago.
    keep: f32,
}

impl Field {
    /// `bend` is how much faster the field grows than evenly, 0 for a magnet
    /// that hears speed and nothing else; `at` is where along the string it is.
    /// One near the bridge is set closer, for the string swings less there.
    pub fn new(bend: f32, at: f32, rate: f32) -> Self {
        let bend = bend * (0.24 / at.max(0.01)).powf(0.7).min(3.0);
        Field {
            step: bend * std::f32::consts::TAU * AT / rate,
            keep: 1.0 - std::f32::consts::TAU * 8.0 / rate,
        }
    }

    pub fn even(&self) -> bool {
        self.step == 0.0
    }
}

impl Pole {
    /// The string is held `aside`, away from it, in samples times velocity.
    pub fn held(&mut self, aside: f32, f: &Field) {
        self.near = -aside * f.step;
    }

    /// How much louder the string is heard over the next `k` samples, that comes
    /// nearer at the speeds that are in `v`.
    #[inline(always)]
    pub fn hear<const K: usize>(&mut self, v: &mut [f32; K], k: usize, f: &Field) {
        for v in &mut v[..k] {
            self.near = self.near * f.keep + *v * f.step;
            *v = self.near;
        }
        // As good as the exponential a field is near a magnet, and cheaper.
        const FAR: f32 = 1.0 / (NEAREST * NEAREST);
        for v in v {
            let x = 0.25 * *v / (1.0 + FAR * *v * *v).sqrt();
            let y = (1.0 + x) / (1.0 - x);
            *v = y * y;
        }
    }
}
