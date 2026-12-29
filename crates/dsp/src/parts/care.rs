//! **How a recording is read at a speed that is not its own**, as somebody
//! chooses it: one list for audio clips, the sampler and the SoundFont player.
//!
//! Three of the six read as carefully as they say and cost as much more. The
//! other three are for how they sound: what a machine did that had no time to be
//! careful. At its own speed, on its samples, a recording is copied, whichever it
//! is. What each does to a tone was measured, and is in `notes/reading.md`.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::read::{Kernel, LONG, MIDDLING, SHORT, SOFT};

/// How carefully a recording is read between its samples.
///
/// **Their numbers are kept**: a patch says which by its place here. A list of them
/// is shown in another order, [`Care::LISTED`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Care {
    /// Sixteen samples: for a hundred voices or an old machine.
    Eco,
    /// Twenty-four.
    Good,
    /// Thirty-two.
    #[default]
    Best,
    /// None: whichever sample was last. What it does to a note played off its
    /// own pitch is what the first samplers did, and why they are missed.
    Vintage,
    /// A straight line from one sample to the next, as old computers did it.
    LoFi,
    /// Eight samples that let through less the higher it is and next to nothing
    /// that is false.
    Dull,
}

/// The semitones faster than recorded that there is a kernel for: forty times.
const MOST: usize = 64;

impl Care {
    /// By number.
    pub const ALL: [Care; 6] = [
        Care::Eco,
        Care::Good,
        Care::Best,
        Care::Vintage,
        Care::LoFi,
        Care::Dull,
    ];

    pub const NAMES: [&'static str; 6] = ["Eco", "Good", "Best", "Vintage", "Lo-fi", "Dull"];

    /// In the order a list of them is read in: from the roughest to the cleanest,
    /// which is also from the least work to the most.
    pub const LISTED: [Care; 6] = [
        Care::Vintage,
        Care::LoFi,
        Care::Dull,
        Care::Eco,
        Care::Good,
        Care::Best,
    ];

    /// What each is like, by number and in the order of [`Self::LISTED`].
    pub const SAID: [(f32, &'static str); 6] = {
        let mut said = [(0.0, ""); 6];
        let mut k = 0;
        while k < said.len() {
            let care = Self::LISTED[k];
            said[k] = (care as u8 as f32, care.line());
            k += 1;
        }
        said
    };

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(Self::ALL.len() - 1)]
    }

    pub const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// What it is like and what it costs, in a few words.
    pub const fn line(self) -> &'static str {
        match self {
            Care::Vintage => "gritty, like an early sampler",
            Care::LoFi => "a little dirt, and a little dull",
            Care::Dull => "clean but soft on top; light work",
            Care::Eco => "clean and bright; light work",
            Care::Good => "cleaner; a little more work",
            Care::Best => "the cleanest; the most work",
        }
    }

    /// The kernel for what is read up to `up` samples at a time. Allocates.
    fn made(self, up: f64) -> Kernel {
        let fitted = |(passes, taps): (&[f64], usize)| Kernel::new((passes, taps), up);
        match self {
            Care::Eco => fitted((&SHORT.0, SHORT.1)),
            Care::Good => fitted((&MIDDLING.0, MIDDLING.1)),
            Care::Best => fitted((&LONG.0, LONG.1)),
            Care::Vintage => Kernel::held(),
            Care::LoFi => Kernel::lines(up),
            Care::Dull => fitted((&SOFT.0, SOFT.1)),
        }
    }

    /// What to read with at `speed` times as fast as it was recorded, to the
    /// nearest semitone and up to forty times. Made the first time that anybody
    /// asks for it, and so not to be asked for on the audio thread unless it was
    /// made [`ready`](Self::ready).
    pub fn kernel(self, speed: f64) -> &'static Kernel {
        const EACH: [OnceLock<Kernel>; MOST + 1] = [const { OnceLock::new() }; MOST + 1];
        static ALL: [[OnceLock<Kernel>; MOST + 1]; 6] = [EACH; 6];
        let semitones = (12.0 * speed.abs().max(1.0).log2()).round() as usize;
        let k = match self {
            // The last sample is the last one at any speed.
            Care::Vintage => 0,
            _ => semitones.min(MOST),
        };
        ALL[self as usize][k].get_or_init(|| self.made((k as f64 / 12.0).exp2()))
    }

    /// All that [`Self::kernel`] gives for speeds up to `most`, made now.
    pub fn ready(self, most: f64) {
        let semitones = (12.0 * most.max(1.0).log2()).ceil() as i32;
        for k in 0..=semitones {
            self.kernel((f64::from(k) / 12.0).exp2());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_a_patch_keeps_mean_what_they_did() {
        let was = [Care::Eco, Care::Good, Care::Best, Care::Vintage];
        for (n, care) in was.into_iter().enumerate() {
            assert_eq!(Care::at(n as f32), care);
        }
        for (n, care) in Care::ALL.into_iter().enumerate() {
            assert_eq!((care as usize, Care::at(n as f32)), (n, care));
            assert_eq!(care.name(), Care::NAMES[n]);
        }
        assert_eq!((Care::at(-3.0), Care::at(99.0)), (Care::Eco, Care::Dull));
        assert_eq!(Care::default(), Care::Best);
    }

    #[test]
    fn every_one_is_in_the_list_once_with_a_line_of_its_own() {
        for care in Care::ALL {
            let here = Care::SAID.iter().filter(|(n, _)| Care::at(*n) == care);
            assert_eq!(here.map(|s| s.1).collect::<Vec<_>>(), [care.line()]);
            assert!(care.line().len() < 40, "{care:?}");
        }
    }

    #[test]
    fn the_list_goes_from_the_least_work_to_the_most() {
        for speed in [0.5, 1.09, 2.0, 3.7] {
            let taps = Care::LISTED.map(|care| care.kernel(speed).taps());
            assert!(taps.is_sorted(), "{speed}: {taps:?}");
        }
    }
}
