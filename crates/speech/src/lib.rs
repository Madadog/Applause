//! **From words to the sounds of speech**, and what a voice has to be able to
//! do to say them.
//!
//! | | |
//! |---|---|
//! | [`phoneme`] | the sounds, and how they are written: ARPABET, IPA, X-SAMPA |
//! | [`text`], [`numbers`] | reading: "$3.50" is three dollars fifty |
//! | [`english`] | how a word is said: the CMU dictionary, and rules learned from it |
//! | [`say`](mod@say) | a text with its rhythm and melody, as a [`Line`] |
//! | [`syllable`] | words shared out among notes, and read off them again |
//! | [`line`] | what is to be said: sounds with lengths, stresses and a melody |
//! | [`ways`] | how one note is sung, written after its syllable |
//! | [`voice`] | the traits a voice implements, whether it makes its sound as it goes or beforehand |
//!
//! Nothing here makes a sound: see `applause-dsp`'s `speech` for an instrument
//! that does.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

pub mod english;
pub mod kana;
pub mod line;
pub mod numbers;
pub mod phoneme;
pub mod say;
pub mod syllable;
pub mod text;
pub mod voice;
pub mod ways;

pub use line::{Bend, Line, Phone, Stress, Word};
pub use phoneme::{Kind, Phoneme, Place};
pub use say::say;
pub use syllable::{spread, Lyrics, Sung};
pub use voice::{Bank, Body, Coming, Now, Renders, Setting, Speaks, Take};
pub use ways::Manner;
