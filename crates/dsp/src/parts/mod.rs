//! **What synthesisers are made of**, in pieces that know nothing of the one
//! they are in: the FM synthesiser is built from these, and so is the wavetable
//! synthesiser.
//!
//! | | |
//! |---|---|
//! | [`wide`] | sums over eight numbers at once, with the same bits on every machine |
//! | [`bank`] | a wavetable: frames of one cycle, band-limited, and reading them |
//! | [`tables`] | the wavetables that come with it, worked out from formulas |
//! | [`joins`] | what a perfect filter makes of a jump and of a corner, for wherever one is known |
//! | [`jumps`] | a signal that says where it jumps, and what that does to a wave it pushes |
//! | [`down`] | from a rate two or four times too high to the one wanted |
//! | [`env`] | eight envelopes at once |
//! | [`pace`] | how fast an LFO goes: freely, with the song, or with the note |
//! | [`whole`] | rounding down, without a call |
//! | [`routes`] | what moves what: a list of sources, a list of things to move, and slots |

pub mod bank;
pub mod down;
pub mod env;
pub mod joins;
pub mod jumps;
pub mod pace;
pub mod routes;
pub mod tables;
pub mod whole;
pub mod wide;
