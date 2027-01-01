//! **The effects**, a file each, and what an editor needs to draw one: the same
//! arithmetic that makes the sound, as plain functions ([`eq::response`] and its
//! like), so a curve on screen is the curve that is heard.
//!
//! Some were in an instrument first, and are that instrument's own code put on
//! the shelf: the [`machine`]s, the guitar's [`amp`], and the [`places`].
//!
//! # Old settings sound as they did
//!
//! A saved project names a parameter by its number and holds only the ones
//! somebody set. So a number is for ever, a new ability gets a new one, and its
//! default means "as before": bit for bit, which `tests/unchanged.rs` holds
//! every effect to against a copy of the code it was made from.
//!
//! # What turning a knob does
//!
//! Everything that would click goes to its new value over 20 ms (see
//! `common::Glide`), and is exactly the old arithmetic when it is at rest.

pub mod amp;
pub mod chorus;
pub(crate) mod common;
pub mod convolution;
pub mod deesser;
pub mod delay;
pub mod denoise;
pub mod dynamics;
pub mod eq;
pub mod filter;
pub mod glitch;
pub mod granular;
pub(crate) mod level;
pub mod lfo;
pub mod limiter;
pub mod machine;
pub mod multiband;
pub mod places;
pub mod reverb;
pub mod saturator;
pub mod split;
pub mod stereo;
pub mod transient;

pub use amp::GuitarAmp;
pub use chorus::{Chorus, Flanger};
pub use delay::Delay;
pub use dynamics::{Compressor, Gate};
pub use eq::Equalizer;
pub use filter::{Filter, LowPass};
pub use machine::Machine;
pub use places::{DrumBus, Room, Section};
pub use reverb::Reverb;
pub use saturator::Saturator;
pub use stereo::{Gain, StereoUtil};
