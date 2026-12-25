//! **The wind instrument**: one column of air worked out from what is known
//! about them, somebody to blow it, and as many more of them as there are.
//!
//! Nothing in here is a flute or a trombone. There is a wave that goes to the
//! end of a tube and comes back, a reed, a pair of lips or a jet of air that it
//! moves and that moves it, an end where some of it gets out, and a player with
//! one breath, a tongue and ten fingers. A flute is where the parameters stand
//! ([`instruments`]), and they can be moved from there to something nobody has
//! built. It is the [strings](crate::strings)' sibling: what is said there about
//! ways of playing, ensembles and rooms is so here too, and what it can share it
//! does.
//!
//! | | |
//! |---|---|
//! | [`air`] | a wave on its way, the filters it meets, and where to listen to it |
//! | [`tube`] | one column of air and what sets it going |
//! | [`bell`] | what is loud whatever the note, mutes, a hand, a membrane |
//! | [`noises`] | keys, valves, the tongue, breath that goes past |
//! | [`ways`] | ways of playing, and the words for them |
//! | [`player`] | who blows, and how |
//! | [`ensemble`] | how many of them there are, and which plays what |
//! | [`parts`] | the instruments of an ensemble that has more than one kind |
//! | [`params`] | the parameters |
//! | [`instruments`] | where they stand |
//!
//! # One breath, one note
//!
//! A wind instrument plays one note at a time. A note that begins before the
//! last has ended is slurred from it: other fingers, the same breath. But a
//! chord is a chord: keys that go down together are each somebody's, and nobody
//! has to say so first. See [`ensemble`].
//!
//! # What a note is told
//!
//! As with the strings, four things say how a note is played, each over the one
//! before: the instrument's usual way, which is a parameter; the last key
//! switch; what is written on the note ([`applause_plugin::Marks`]); and how it
//! was struck, which is how hard it is blown. The words are in [`ways::WAYS`].

pub mod air;
pub mod bell;
pub mod ensemble;
pub mod instruments;
pub mod noises;
pub mod params;
pub mod parts;
pub mod player;
pub mod trims;
pub mod tube;
pub mod ways;

pub use ensemble::{seats, WindPlayer};
pub use player::{Told, TOLD};
pub use ways::{switches, ways_for, Way, WAYS};

/// **What a new one is told**: every parameter, as the first instrument has it.
/// Why, is said at [`strings::fresh`](crate::strings::fresh).
pub fn fresh() -> Vec<(u32, f32)> {
    let v = params::Values::of(&instruments::INSTRUMENTS[0].params());
    v.infos().iter().map(|i| (i.id, v.get(i.id))).collect()
}

#[cfg(test)]
mod tests;
