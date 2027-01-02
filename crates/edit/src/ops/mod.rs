//! **Gesture ops** — the pure half of editing.
//!
//! Every one of these is `(what is selected, some parameters) -> Vec<Command>`
//! over owned data. No document is mutated, no id is minted except through an
//! injected allocator, nothing is sent anywhere. The caller hands the result to
//! `crate::drive`, which applies the batch as **one undo step**.
//!
//! * **They read the document directly.** [`notes::of`] and [`clips::of`]
//!   resolve the selection against the real `Note` and `Clip`.
//! * **No epsilons.** Positions are integer ticks, so "these two notes start
//!   together" and "this note ends exactly where the next begins" are `==`.
//! * **Ids come from a `&mut IdAlloc`.** A paste mints clip, note *and* lane
//!   ids, and one allocator cannot mint colliding ones. It is still pure — it is
//!   a counter, and a test makes one in a line.
//! * **A selection spans clips.** Every op takes groups, one per clip, and
//!   transforms each group **within its own clip**. That is not a preference:
//!   a note's position is clip-local and `NoteCommand::Move` names the clip, so
//!   the command vocabulary cannot express a note moving between clips. A
//!   retrograde of a two-clip selection therefore reverses each clip's part in
//!   place.

pub mod apart;
pub mod beat;
pub mod bends;
pub mod chords;
pub mod clips;
pub mod drums;
pub mod duck;
pub mod external;
pub mod follow;
pub mod foreign;
pub mod form;
pub mod groove;
pub mod groups;
pub mod gestures;
pub mod key;
pub mod lanes;
pub mod levels;
pub mod links;
pub mod loud;
pub mod marks;
pub mod movers;
pub mod notes;
pub mod outs;
pub mod phrase;
pub mod plugins;
pub mod points;
pub mod reach;
pub mod score;
pub mod rough;
pub mod sections;
pub mod sends;
pub mod shaped;
pub mod shapes;
pub mod sounds;
pub mod stretch;
pub mod tables;
pub mod takes;
pub mod tempo;
pub mod time;
pub mod tighten;
pub mod tone;
pub mod tonal;
pub mod tracks;
pub mod tuned;
pub mod unmix;
pub mod vary;
pub mod voice;
pub mod written;
