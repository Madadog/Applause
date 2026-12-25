//! **The spectral synthesiser**: sound made as a spectrum, partials and bands
//! of noise, each with its own level, frequency, place and way of dying, and
//! everything that shapes a sound done to each partial at its own frequency.
//!
//! A note's spectrum is worked out every few milliseconds ([`voice`]) and
//! turned into sound by the [`engine`]: most partials by one inverse
//! transform a frame ([`kernel`]), a note with few of them, or the lowest of
//! a low one, by an oscillator bank ([`bank`]), the noise by a transform of
//! its own ([`noise`]). A frame is read faster or slower with the pitch of
//! the moment ([`warp`]), so a bend or a vibrato inside a frame is followed
//! sample by sample and nothing is ever over the top of the sample rate.
//!
//! | | |
//! |---|---|
//! | [`synth`] | the instrument: voices, keys, wheel, pedal, note expression, what an editor is told |
//! | [`voice`] | one note: its spectrum each frame, its envelopes and pitch |
//! | [`sources`] | formulas and tables a layer's spectrum comes from |
//! | [`filters`] | filters as curves, vowels |
//! | [`modulate`] | envelopes, LFOs, the matrix's sources and destinations |
//! | [`draw`] | what is drawn and a sound taken apart: the state a project keeps |
//! | [`resynth`] | taking a sound apart |
//! | [`params`], [`presets`], [`quality`] | the numbers, the sounds it comes with, the three qualities |
//! | [`engine`], [`kernel`], [`bank`], [`noise`], [`warp`], [`rough`] | making the sound |
//!
//! What it costs: `tests/spectral_engine.rs` and `tests/spectral_realtime.rs`
//! print it; sixteen voices of a pad of 96 partials, three copies each, are
//! about 6% of a core at Good.

pub mod bank;
pub mod draw;
pub mod engine;
pub mod filters;
pub mod kernel;
pub mod modulate;
pub mod noise;
pub mod params;
pub mod presets;
pub mod quality;
pub mod resynth;
pub mod rough;
pub mod sources;
pub mod synth;
pub mod voice;
pub mod warp;
pub use synth::{Desk, SpectralSynth};
