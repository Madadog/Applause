//! **The wavetable synthesiser**: three oscillators, each of which can be one of
//! seven quite different things, two filters, and hardly anything that cannot
//! be moved by something else.
//!
//! # The way through it
//!
//! ```text
//!  oscillator 1 ─┐    ┌ filter 1 ─┬─────────┐
//!  oscillator 2 ─┤    │           └ series ┐│
//!  oscillator 3 ─┼────┼ filter 2 ──────────┴┼─ envelope 1 ─ all notes ─ effects
//!  sub, noise ───┘    └ past both ──────────┘
//! ```
//!
//! - An oscillator is a *module* ([`params::Module`]): a wavetable with two
//!   warps ([`table`], [`warps`]), analog waves, a small FM stack ([`stack`]),
//!   a phase that is bent ([`bent`]), sixty-four harmonics by themselves
//!   ([`harmonics`]), noise ([`noise`]) or a string ([`pluck`]). Each has up to
//!   sixteen copies ([`copies`]).
//! - Thirty-nine filters ([`filters`]), some clean, some the machines of
//!   [`crate::analog`].
//! - Eight effects at the end ([`rack`]).
//!
//! # Two speeds
//!
//! *At the speed of sound*, for every sample: what an oscillator, the sub, the
//! noise or a filter does to another oscillator's phase, frequency, level,
//! position or warp, and to a filter's cutoff. That is the audio-rate matrix
//! ([`params::cell`]), thirty-five knobs, and most are at nothing and cost
//! nothing. Something may push itself, or two may push each other: what goes
//! round is then a sample late. A filter's output is a tick late, a third of a
//! millisecond, because a note's oscillators are all worked out before its
//! filters are.
//!
//! *Sixteen samples at a time*: envelopes, LFOs, the wheel and all else that is
//! in a slot ([`board`]). It is worked out at the end of every sixteen samples
//! and gone to in a straight line, so nothing steps. How far a cell of the
//! matrix goes is one of the things a slot can move.
//!
//! # What makes it quick
//!
//! A copy of a note is a strand, and eight strands go side by side ([`kernel`]).
//! Up to eight notes go through together, so that a chord of eight plain notes
//! is one group. Oscillators that are in no loop are done for the whole tick,
//! one thing after another over all its samples. Filters wait for their own last
//! sample, so there it is eight channels that go side by side.
//!
//! # What keeps it clean
//!
//! It works at twice the song's rate, or once or four times ([`params::QUALITY`]),
//! and is brought down by [`crate::parts::down`]. Tables are read from the level
//! that has as many harmonics as fit at the speed the phase really goes; a warp
//! that breaks a wave where it begins again has the break smoothed. How much is
//! left of each is measured in `tests/wavetable_clean.rs`.
//!
//! # What nobody may hear
//!
//! A module, a table, a kind of filter: things there is no way between. When
//! one of those is turned while something sounds it all goes quiet for three
//! thousandths of a second, the change is made there, and it comes back
//! ([`Hush`]).

mod after;
mod bent;
pub mod board;
pub mod copies;
pub mod filters;
mod frames;
mod harmonics;
mod joins;
mod kernel;
pub mod lfo;
mod noise;
pub mod own;
pub mod params;
mod pluck;
pub mod presets;
pub mod rack;
mod read;
mod rows;
pub mod shown;
mod stack;
mod synth;
mod table;
pub mod tables;
mod voice;
pub mod warps;

pub use self::board::{board, dest, macro_of, source, DESTS, SOURCES};
pub use self::presets::{presets, FAMILIES};
pub use self::synth::{make, told, WavetableSynth};
