//! **The string instrument**: one string worked out from what is known about
//! strings, as many of them as there are, and somebody to play them.
//!
//! Nothing in here is a guitar or a violin. There is a wave that goes round, a
//! finger, a pick, a hammer or a bow that sets it going, something that stops
//! it, a body that it shakes and other strings that answer. A guitar is where
//! the parameters stand ([`instruments`]), and they can be moved from there to
//! something nobody has built.
//!
//! | | |
//! |---|---|
//! | [`wave`] | one wave going round, and how to touch it |
//! | [`fit`] | how long it rings, how stiff and how long it is |
//! | [`touch`] | pluck, hammer, bow, magnet; frets, bolts and buzzing bridges |
//! | [`course`] | one string, or two or three played as one |
//! | [`along`] | the strings that only ring along |
//! | [`body`] | the box, the skin or the board |
//! | [`pole`] | or a magnet under the string |
//! | [`electric`] | with a coil round it |
//! | [`rig`] | and what that is plugged into: [`pedals`], an [`amp`] and a [`cab`], worked out at [`finer`] steps |
//! | [`howl`] | that shakes the string again |
//! | [`rub`], [`scrape`] | the noises that are not notes; a string that breaks is one of them, and is the player's (`player/breaks.rs`) |
//! | [`scale`] | how a piano is strung, key by key |
//! | [`ways`] | ways of playing, and the words for them |
//! | [`player`] | who gives notes to strings, and how |
//! | [`strum`] | the right hand of somebody who is given a chord and not notes |
//! | [`ensemble`] | how many of them there are, and which plays what |
//! | [`deal`] | which of them takes which note of a chord |
//! | [`parts`] | the instruments of one that has more than one kind |
//! | [`beside`] | somebody more, made of somebody who plays |
//! | [`params`] | the parameters |
//! | [`instruments`], [`tunings`] | where they stand |
//!
//! # A player, not a pile of voices
//!
//! An instrument with a neck has the strings it has. Each note is given to one
//! of them as a player would, a string sounds one note at a time, and what a new
//! note does to a string that is ringing depends on how it is played. A piano
//! or a harp has a string for every key, and there it is the dampers that
//! matter. See [`player`].
//!
//! # What a note is told
//!
//! Four things say how a note is played, each over the one before: the
//! instrument's usual way, which is a parameter; the last key switch; what is
//! written on the note ([`applause_plugin::Marks`]); and how it was struck, for
//! how hard is never anybody else's business. The words are the same everywhere:
//! [`ways::WAYS`].

pub mod along;
pub mod amp;
pub mod beside;
pub mod body;
pub mod cab;
pub mod course;
pub mod deal;
pub mod electric;
pub mod ensemble;
pub mod finer;
pub mod fit;
mod hall;
pub mod howl;
pub mod instruments;
pub mod params;
pub mod parts;
pub mod pedals;
pub mod player;
mod pointers;
pub mod pole;
pub mod rig;
pub mod room;
pub mod rub;
pub mod scale;
pub mod scrape;
pub mod strum;
pub mod touch;
pub mod trims;
pub mod tunings;
pub mod wave;
pub mod ways;

pub use ensemble::{seats, Sits, StringPlayer};

/// **What a new one is told**: every parameter, as the first instrument has it.
///
/// What is made with nothing said is what the parameters are made as, and that
/// is what every project that says nothing was saved with, so it can never be
/// made better. So whoever puts a new one into a project says all of this, and
/// the first instrument can be made better as often as there is something
/// better to make it.
pub fn fresh() -> Vec<(u32, f32)> {
    let mut v = params::Values::default();
    for (id, x) in instruments::INSTRUMENTS[0].params() {
        v.set(id, x);
    }
    v.infos().iter().map(|i| (i.id, v.get(i.id))).collect()
}
pub use player::{Told, TOLD};
pub use ways::{switches, ways_for, Way, WAYS};

#[cfg(test)]
pub(crate) mod tests;
