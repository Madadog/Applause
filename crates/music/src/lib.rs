//! **Music as data** — what a DAW needs to know about notes beyond where they
//! are: which key a bar is in, which chord, which drum a note number means, and
//! what a rhythm section might play next.
//!
//! Nothing here knows about a document, an engine or a screen. Every function
//! takes plain notes and returns plain notes, so a frontend, a command-line
//! tool and a test all ask the same question the same way.
//!
//! | | |
//! |---|---|
//! | [`theory`] | pitch classes, keys and chords: names, spelling, parsing |
//! | [`drums`] | what a drum is, whatever number a kit gives it, and the maps that say which |
//! | [`pattern`] | a few bars of notes, positioned from their own start |
//! | [`detect`] | which chord and key a song is in, from its notes |
//! | [`param`] | knobs as data, so a panel can be generated |
//! | [`grooves`] | a library of drum grooves, shaped, arranged and generated |
//! | [`harmony`] | a progression to play over, and where its chords lead |
//! | [`bass`], [`comp`] | bass lines and chord parts that follow one |
//! | [`section`] | a drummer, a bass player and a pianist who know each other |
//! | [`recipe`] | one of those as somebody chose and shaped it, to play again |
//! | [`catalogue`] | all of those in one list, to search |
//! | [`tuning`] | which pitch each key sounds: Scala files, equal steps, ratios |
//! | [`notation`] | notes as a page of music: read, spelled, written out and engraved |
//!
//! Positions are [`MusicalTime`](applause_time::MusicalTime): integer ticks,
//! 1920 to the quarter note, the same as everywhere above.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

pub mod bass;
pub mod catalogue;
pub mod comp;
pub mod detect;
mod dice;
pub mod drums;
pub mod grooves;
pub mod harmony;
pub mod notation;
pub mod param;
pub mod pattern;
pub mod player;
pub mod recipe;
pub mod section;
pub mod theory;
pub mod tuning;

pub use drums::Piece;
pub use param::{ParamSpec, Params};
pub use pattern::{Pattern, PatternNote};
pub use recipe::Recipe;
pub use theory::{Chord, ChordSpan, Key, KeySpan, Mode, PitchClass, Quality};
