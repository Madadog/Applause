//! **What synthesisers are made of**, in pieces that know nothing of the one
//! they are in: the FM synthesiser is built from these, and so is the wavetable
//! synthesiser.
//!
//! | | |
//! |---|---|
//! | [`wide`] | sums over eight numbers at once, with the same bits on every machine |
//! | [`bank`] | a wavetable: frames of one cycle, band-limited, and reading them |
//! | [`tables`] | the wavetables that come with it, worked out from formulas |
//! | [`line`] | a line of sound written once and read anywhere, for delays that move |
//! | [`read`] | a recording between its samples, at any speed |
//! | [`care`] | how carefully, as somebody chooses it |
//! | [`joins`] | what a perfect filter makes of a jump and of a corner, for wherever one is known |
//! | [`jumps`] | a signal that says where it jumps, and what that does to a wave it pushes |
//! | [`down`] | from a rate two or four times too high to the one wanted |
//! | [`circuit`] | what a filter whose parts bend is made of: capacitors, curves, and the mean over the way |
//! | [`env`] | eight envelopes at once |
//! | [`curve`] | a sound put through a curve, without what that folds back |
//! | [`pace`] | how fast an LFO goes: freely, with the song, or with the note |
//! | [`whole`] | rounding down, without a call |
//! | [`stretch`] | a recording longer or shorter at the pitch it has, and where in it something is struck |
//! | [`graph`] | what goes into what inside a note, and the effects there can be in it |
//! | [`boxes`] | those effects |
//! | [`patch`] | the same run, for eight notes at a time |
//! | [`routes`] | what moves what: a list of sources, a list of things to move, and slots |
//! | `vary` | another sound like the one there is, by chance |

pub mod bank;
pub(crate) mod boxes;
pub mod care;
pub mod circuit;
pub mod curve;
pub mod down;
pub mod env;
pub mod graph;
pub mod joins;
pub mod jumps;
pub mod line;
pub mod pace;
pub(crate) mod patch;
pub mod read;
pub mod routes;
pub mod stretch;
pub mod tables;
pub(crate) mod vary;
pub mod whole;
pub mod wide;
