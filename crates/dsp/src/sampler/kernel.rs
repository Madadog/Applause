//! **How carefully a recording is read between its samples**, at whatever pitch.
//!
//! The reading is [`parts::read`](crate::parts::read)'s, and what is here is
//! which of its kernels to read with.
//!
//! **A note played higher than it was recorded** has harmonics the sample rate
//! has no room for, and they would fold back down as other notes. So there is a
//! kernel for each semitone of an octave up, each letting through that much
//! less and that much longer; past an octave the recording is read from a copy
//! at half the rate ([`super::levels`]), and the same twelve do again. What is
//! lost is what would have been over the top, and what still folds lands in the
//! last sixth of the band, over 18 kHz.
//!
//! At its own pitch, on its samples, a recording comes out as it was, bit for
//! bit.

use std::sync::LazyLock;

use crate::parts::read::{Kernel, Sound, LONG, MIDDLING, SHORT};
use crate::parts::wide::Path;

pub use crate::parts::read::{read, read_along, read_itself, Itself, Way, SPAN};

/// The kernels to an octave.
pub const STEPS: usize = 12;

/// The longest kernel there is, in samples.
pub const LONGEST: usize = 64;

/// Samples a kernel can reach either side of where it reads.
pub const REACH: usize = LONGEST / 2;

/// How carefully it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    /// Sixteen samples: for a hundred voices or an old machine.
    Eco,
    /// Twenty-four.
    Good,
    /// Thirty-two.
    Best,
    /// None: whichever sample was last. What it does to a note played off its
    /// own pitch is what the first samplers did, and why they are missed.
    Vintage,
}

impl Care {
    pub const ALL: [Care; 4] = [Care::Eco, Care::Good, Care::Best, Care::Vintage];
    pub const NAMES: [&'static str; 4] = ["Eco", "Good", "Best", "Vintage"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(3)]
    }

    /// The kernel for what is played `up` times as fast as it was recorded.
    fn kernel(self, up: f64) -> Kernel {
        match self {
            Care::Eco => Kernel::new((&SHORT.0, SHORT.1), up),
            Care::Good => Kernel::new((&MIDDLING.0, MIDDLING.1), up),
            Care::Best => Kernel::new((&LONG.0, LONG.1), up),
            Care::Vintage => Kernel::held(),
        }
    }
}

/// All the kernels of one [`Care`]: at the recording's own pitch or below, and
/// for each semitone up to an octave over it.
pub type Kernels = [Kernel; STEPS + 1];

/// Worked out the first time they are asked for: not on the audio thread.
pub fn kernels(care: Care) -> &'static Kernels {
    static ALL: LazyLock<[Kernels; 4]> = LazyLock::new(|| {
        let each = |care: Care| move |k: usize| care.kernel((k as f64 / STEPS as f64).exp2());
        Care::ALL.map(|care| std::array::from_fn(each(care)))
    });
    &ALL[care as usize]
}

/// Whether this machine has AVX2: decided once, where there is time to ask.
pub fn wide() -> bool {
    Path::best() == Path::Avx2
}

/// Which way of adding up `wide` means.
#[inline]
pub(super) fn path(wide: bool) -> Path {
    match wide {
        true => Path::Avx2,
        false => Path::Sse2,
    }
}

/// One channel at one place, as carefully as can be: for what is worked out
/// before it is played.
pub fn between(from: &[f32], at: f64) -> f32 {
    let whole = at.floor();
    if at == whole {
        let there = (whole >= 0.0).then(|| from.get(whole as usize)).flatten();
        return there.copied().unwrap_or(0.0);
    }
    let mut out = [[0.0; SPAN]; 2];
    let mut way = Way {
        at,
        step: 1.0,
        more: 0.0,
    };
    let from = Sound::one(from);
    let kernel = &kernels(Care::Best)[0];
    read(kernel, from, &mut way, 1, &mut out, Path::best());
    out[0][0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_kernel_reaches_further_than_the_seams_have_room_for() {
        for care in Care::ALL {
            for kernel in kernels(care) {
                assert!(kernel.taps() <= LONGEST, "{care:?}: {}", kernel.taps());
            }
        }
    }

    #[test]
    fn one_place_is_what_is_there_or_what_is_between() {
        let x: Vec<f32> = (0..200).map(|i| (i as f32 * 0.3).sin()).collect();
        assert_eq!(between(&x, 12.0), x[12]);
        assert_eq!(between(&x, -1.0), 0.0);
        assert_eq!(between(&x, 200.0), 0.0);
        assert!((between(&x, 99.4) - (99.4f32 * 0.3).sin()).abs() < 2e-3);
    }
}
