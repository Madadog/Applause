//! **Harmony** — what the person says the chords and the key are.
//!
//! The chords of a song are read from its notes (`applause_music::detect`), so
//! the document does not hold them: an answer that can be worked out again
//! would only go stale. What it holds is the *corrections*, as pins: this
//! stretch is an Em7, whatever it sounds like; from here on we are in D.
//!
//! # A row, not a pile
//!
//! Each list is sorted and nothing in it overlaps. A new pin cuts whatever it
//! is put over, the way a new tempo replaces an old one, so there is never a
//! question of which of two pins wins. A pin has no id: it is a place on the
//! timeline, and moving it is taking it out and putting it back.
//!
//! # Why the event carries the whole row
//!
//! For the reason the tempo map's does: one pin may cut two others, and the
//! honest description of the result is the result. The lists are short.

use serde::{Deserialize, Serialize};

pub use applause_music::detect::{ChordPin, Use};
pub use applause_music::theory::{Chord, Key, KeySpan};
use applause_time::MusicalTime;

use crate::command::Commands;
use crate::diff::emit;
use crate::document::{reject, Document, Event};

/// The corrections.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Pins {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chords: Vec<ChordPin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeySpan>,
}

impl Pins {
    pub fn is_empty(&self) -> bool {
        self.chords.is_empty() && self.keys.is_empty()
    }

    /// The pinned chord at `at`: `Some` with no chord in it is "no chord here".
    pub fn chord_at(&self, at: MusicalTime) -> Option<&ChordPin> {
        (self.chords.iter()).find(|p| p.at <= at && at < p.at + p.len)
    }

    pub fn key_at(&self, at: MusicalTime) -> Option<&KeySpan> {
        (self.keys.iter()).find(|p| p.at <= at && at < p.at + p.len)
    }
}

/// Correcting the harmony.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "harmony", category = Marker)]
pub enum HarmonyCommand {
    /// Say what the chord is over a stretch. `None` is "no chord".
    PinChord {
        at: MusicalTime,
        len: MusicalTime,
        chord: Option<Chord>,
    },
    /// Let the notes decide again over a stretch. A pin that reaches past it
    /// keeps the part outside.
    UnpinChords {
        at: MusicalTime,
        len: MusicalTime,
    },
    PinKey {
        at: MusicalTime,
        len: MusicalTime,
        key: Key,
    },
    UnpinKeys {
        at: MusicalTime,
        len: MusicalTime,
    },
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum HarmonyEvent {
    ChordPinsChanged { pins: Vec<ChordPin> },
    KeyPinsChanged { pins: Vec<KeySpan> },
}

/// What both kinds of pin are: something over a stretch.
trait Pin: Copy {
    fn range(&self) -> (MusicalTime, MusicalTime);
    fn over(self, at: MusicalTime, len: MusicalTime) -> Self;
}

impl Pin for ChordPin {
    fn range(&self) -> (MusicalTime, MusicalTime) {
        (self.at, self.at + self.len)
    }
    fn over(self, at: MusicalTime, len: MusicalTime) -> Self {
        Self { at, len, ..self }
    }
}

impl Pin for KeySpan {
    fn range(&self) -> (MusicalTime, MusicalTime) {
        (self.at, self.at + self.len)
    }
    fn over(self, at: MusicalTime, len: MusicalTime) -> Self {
        Self { at, len, ..self }
    }
}

/// `row` with `from..to` cleared, and `put` there if there is one.
fn laid<P: Pin>(row: &[P], from: MusicalTime, to: MusicalTime, put: Option<P>) -> Vec<P> {
    let mut out = Vec::with_capacity(row.len() + 2);
    for p in row {
        let (at, end) = p.range();
        if end <= from || at >= to {
            out.push(*p);
            continue;
        }
        if at < from {
            out.push(p.over(at, from - at));
        }
        if end > to {
            out.push(p.over(to, end - to));
        }
    }
    out.extend(put);
    out.sort_by_key(|p| p.range().0);
    out
}

impl Document {
    pub(crate) fn apply_harmony(&mut self, cmd: HarmonyCommand) -> Vec<Event> {
        use HarmonyCommand as C;
        let (C::PinChord { at, len, .. }
        | C::UnpinChords { at, len }
        | C::PinKey { at, len, .. }
        | C::UnpinKeys { at, len }) = cmd;
        let end = at + len;
        let at = at.at_least_zero();
        if end <= at {
            return reject("a chord or a key needs some time to hold for".into());
        }
        let named = match cmd {
            C::PinChord { chord: Some(c), .. } => c.root.0.max(c.lowest().0),
            C::PinKey { key, .. } => key.tonic.0,
            _ => 0,
        };
        if named > 11 {
            return reject(format!("there is no pitch class {named}"));
        }
        let len = end - at;
        let ev = match cmd {
            C::PinChord { chord, .. } => {
                let pin = ChordPin { at, len, chord };
                HarmonyEvent::ChordPinsChanged {
                    pins: laid(&self.harmony.chords, at, end, Some(pin)),
                }
            }
            C::UnpinChords { .. } => {
                let pins = laid(&self.harmony.chords, at, end, None);
                if pins == self.harmony.chords {
                    return reject("no chord was set by hand there".into());
                }
                HarmonyEvent::ChordPinsChanged { pins }
            }
            C::PinKey { key, .. } => {
                let pin = KeySpan { at, len, key };
                HarmonyEvent::KeyPinsChanged {
                    pins: laid(&self.harmony.keys, at, end, Some(pin)),
                }
            }
            C::UnpinKeys { .. } => {
                let pins = laid(&self.harmony.keys, at, end, None);
                if pins == self.harmony.keys {
                    return reject("no key was set by hand there".into());
                }
                HarmonyEvent::KeyPinsChanged { pins }
            }
        };
        self.fold_harmony(&ev);
        vec![ev.into()]
    }

    pub(crate) fn fold_harmony(&mut self, ev: &HarmonyEvent) {
        match ev {
            HarmonyEvent::ChordPinsChanged { pins } => self.harmony.chords = pins.clone(),
            HarmonyEvent::KeyPinsChanged { pins } => self.harmony.keys = pins.clone(),
        }
    }
}

pub(crate) fn diff_harmony(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.harmony.chords != new.harmony.chords {
        let pins = new.harmony.chords.clone();
        emit(events, work, HarmonyEvent::ChordPinsChanged { pins }.into());
    }
    if work.harmony.keys != new.harmony.keys {
        let pins = new.harmony.keys.clone();
        emit(events, work, HarmonyEvent::KeyPinsChanged { pins }.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: MusicalTime = MusicalTime::BEAT;

    fn pin(d: &mut Document, at: i64, len: i64, chord: &str) -> Vec<Event> {
        d.apply(HarmonyCommand::PinChord {
            at: B * at,
            len: B * len,
            chord: Chord::parse(chord),
        })
    }

    fn row(d: &Document) -> Vec<(i64, i64, String)> {
        (d.harmony.chords.iter())
            .map(|p| {
                let name = p.chord.map_or("-".into(), |c| c.name(None));
                (p.at.0 / B.0, p.len.0 / B.0, name)
            })
            .collect()
    }

    #[test]
    fn a_pin_cuts_what_it_is_put_over() {
        let mut d = Document::default();
        pin(&mut d, 0, 8, "C");
        pin(&mut d, 2, 2, "F/A");
        pin(&mut d, 7, 4, "");
        assert_eq!(
            row(&d),
            [
                (0, 2, "C".to_string()),
                (2, 2, "F/A".to_string()),
                (4, 3, "C".to_string()),
                (7, 4, "-".to_string()),
            ]
        );
        assert_eq!(
            d.harmony.chord_at(B * 3).unwrap().chord,
            Chord::parse("F/A")
        );
        assert_eq!(d.harmony.chord_at(B * 8).unwrap().chord, None);
        assert_eq!(d.harmony.chord_at(B * 11), None);
    }

    #[test]
    fn a_stretch_given_back_leaves_the_pins_either_side() {
        let mut d = Document::default();
        pin(&mut d, 0, 8, "C");
        let unpin = HarmonyCommand::UnpinChords { at: B * 2, len: B };
        assert!(!d.apply(unpin)[0].is_rejection());
        assert_eq!(row(&d), [(0, 2, "C".into()), (3, 5, "C".into())]);
        assert!(
            d.apply(unpin)[0].is_rejection(),
            "there is nothing there now"
        );
    }

    #[test]
    fn a_pin_with_no_length_is_refused() {
        let mut d = Document::default();
        assert!(pin(&mut d, 4, 0, "C")[0].is_rejection());
        assert!(pin(&mut d, -4, 2, "C")[0].is_rejection());
        assert!(d.harmony.is_empty());
    }

    #[test]
    fn a_document_without_pins_says_nothing_about_them() {
        let mut d = Document::default();
        let json = serde_json::to_string(&d).unwrap();
        assert!(!json.contains("harmony"), "{json}");
        assert_eq!(serde_json::from_str::<Document>(&json).unwrap(), d);
        pin(&mut d, 0, 4, "Bbmaj7");
        let json = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<Document>(&json).unwrap(), d);
    }
}
