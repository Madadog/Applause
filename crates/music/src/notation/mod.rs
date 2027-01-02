//! **Notation**: notes that were played, as a page of music would have them.
//!
//! | | |
//! |---|---|
//! | [`metre`] | bars, beats, values, and where a note may be held across a beat |
//! | [`read`] | a performance read onto the grid: straight or triplet, swing, grace notes |
//! | [`spell`] | F sharp or G flat |
//! | [`clef`], [`kit`] | which staff, and where on it a pitch or a drum goes |
//! | [`write`] | one bar written out: voices, rests, ties, beams, accidentals |
//! | [`space`] | how far apart the columns stand |
//! | [`engrave`] | the ink, in staff spaces |
//! | [`dynamics`] | how loud, hairpins, accents and slurs |
//! | [`part`] | one track's worth, a bar at a time, kept until it changes |
//! | [`xml`] | the same as MusicXML |
//!
//! Nothing here changes a note. A score is a *reading* of what was played, made
//! again whenever the notes change, and cheap to make: reading a part is linear
//! in its notes, and writing a bar out waits until the bar is looked at.
//!
//! It sits in this crate, and not in a frontend, because it needs nothing but
//! notes, a tempo map and the harmony found by [`detect`](crate::detect), and
//! because the command line wants it as much as a window does.

pub mod clef;
pub mod dynamics;
pub mod engrave;
pub mod kit;
pub mod metre;
pub mod part;
pub mod read;
pub mod space;
pub mod spell;
pub mod tab;
mod voice;
pub mod write;
pub mod xml;

pub use clef::{Clef, Setting};
pub use kit::KitMap;
pub use metre::{bar_at, bars, Bar, Metre, Value, WHOLE};
pub use part::{Options, Part};
pub use read::{feel, Feel, Played, ReadNote, Swing};
pub use spell::Spelled;
pub use tab::{Neck, Tab};

/// Which note of whose: two numbers that mean whatever the caller likes, and
/// come back on everything drawn for it. A DAW puts the clip and the note here.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct NoteRef {
    pub clip: u64,
    pub note: u64,
}
