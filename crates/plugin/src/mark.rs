//! **Marks**: what is written on one note for its instrument to read.
//!
//! A syllable for a voice, a way of playing for a stringed instrument. The
//! document keeps it as text, and the audio thread can be handed neither a
//! string nor anything else it would have to free, so it travels as a few
//! [`NoteEvent::Mark`]s of [`PIECE`] bytes each, on the same frame as the
//! [`NoteEvent::On`] of the note it belongs to and before it.
//!
//! Each piece says which note it is for and where in the text it goes. So
//! nothing depends on the order of the pieces, or on what else happens on that
//! frame, as long as they come before the note: which every list of events
//! keeps to.
//!
//! How long the note will last comes the same way, as a [`NoteEvent::Length`],
//! because whoever reads a syllable has to know when to finish it.
//!
//! [`Marks`] is the reading end. It owns a fixed amount of memory and never
//! allocates:
//!
//! ```
//! # use applause_plugin::{Marks, NoteEvent, mark_events};
//! # let mut events: Vec<NoteEvent> = mark_events(60, "hel-").collect();
//! # events.push(NoteEvent::On { frame: 0, pitch: 60, velocity: 1.0, channel: 0 });
//! # let mut marks = Marks::default();
//! # let mut heard = Vec::new();
//! for event in &events {
//!     marks.hear(event);
//!     if let NoteEvent::On { frame, pitch, .. } = *event {
//!         heard.push(marks.of(frame, pitch).to_string());
//!     }
//! }
//! marks.forget(); // at the end of every block
//! # assert_eq!(heard, ["hel-"]);
//! ```

use crate::NoteEvent;

/// How much of a mark one event carries, in bytes: what fits without making
/// every event larger.
pub const PIECE: usize = 5;

/// The longest mark, in bytes of UTF-8. A word or two, or a word spelled out
/// in phonemes.
pub const MARK_MAX: usize = 80;

/// How many notes beginning on one frame can be marked. Past that the rest
/// play unmarked.
const NOTES: usize = 16;

/// The events that carry `mark` to the note at `pitch`, for the caller to put
/// on its frame, before its note-on. None for an empty mark. What is past
/// [`MARK_MAX`] is left out.
pub fn mark_events(pitch: u8, mark: &str) -> impl Iterator<Item = NoteEvent> + '_ {
    let bytes = &mark.as_bytes()[..fits(mark)];
    bytes.chunks(PIECE).enumerate().map(move |(part, piece)| {
        let mut text = [0; PIECE];
        text[..piece.len()].copy_from_slice(piece);
        NoteEvent::Mark {
            frame: 0,
            pitch,
            part: part as u8,
            text,
        }
    })
}

/// How much of `mark` can be carried, in whole characters.
fn fits(mark: &str) -> usize {
    (0..=mark.len().min(MARK_MAX))
        .rev()
        .find(|&n| mark.is_char_boundary(n))
        .unwrap_or(0)
}

/// The marks of the notes about to begin, put back together.
pub struct Marks {
    held: [Held; NOTES],
    n: usize,
}

#[derive(Clone, Copy)]
struct Held {
    frame: u32,
    pitch: u8,
    samples: u32,
    text: [u8; MARK_MAX],
}

impl Default for Marks {
    fn default() -> Self {
        Self {
            held: [Held {
                frame: 0,
                pitch: 0,
                samples: 0,
                text: [0; MARK_MAX],
            }; NOTES],
            n: 0,
        }
    }
}

impl Marks {
    /// Take in an event, if it is a piece of a mark or a length.
    #[inline]
    pub fn hear(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::Mark {
                frame,
                pitch,
                part,
                text,
            } => {
                let at = usize::from(part) * PIECE;
                if let Some(held) = self.about(frame, pitch) {
                    if let Some(to) = held.text.get_mut(at..at + PIECE) {
                        to.copy_from_slice(&text);
                    }
                }
            }
            NoteEvent::Length {
                frame,
                pitch,
                samples,
            } => {
                if let Some(held) = self.about(frame, pitch) {
                    held.samples = samples;
                }
            }
            _ => {}
        }
    }

    /// What is known of a note, making room for it if it is new and there is
    /// any.
    fn about(&mut self, frame: u32, pitch: u8) -> Option<&mut Held> {
        let same = |h: &Held| (h.frame, h.pitch) == (frame, pitch);
        let i = match self.held[..self.n].iter().position(same) {
            Some(i) => i,
            None if self.n == NOTES => return None,
            None => {
                self.held[self.n] = Held {
                    frame,
                    pitch,
                    samples: 0,
                    text: [0; MARK_MAX],
                };
                self.n += 1;
                self.n - 1
            }
        };
        Some(&mut self.held[i])
    }

    fn held(&self, frame: u32, pitch: u8) -> Option<&Held> {
        let mut held = self.held[..self.n].iter();
        held.find(|h| (h.frame, h.pitch) == (frame, pitch))
    }

    /// What is written on the note beginning on `frame` at `pitch`; empty for
    /// nothing, which is how almost every note is.
    pub fn of(&self, frame: u32, pitch: u8) -> &str {
        self.held(frame, pitch).map_or("", |h| {
            let end = h.text.iter().position(|b| *b == 0).unwrap_or(MARK_MAX);
            std::str::from_utf8(&h.text[..end]).unwrap_or("")
        })
    }

    /// How long that note will last, in samples, if it was said: a note played
    /// on a keyboard lasts until it is let go, and nobody knows when.
    pub fn length(&self, frame: u32, pitch: u8) -> Option<u32> {
        let samples = self.held(frame, pitch)?.samples;
        (samples > 0).then_some(samples)
    }

    /// The block is over, and frames begin again at 0. Without this a mark
    /// whose note never came would be read by one in a later block.
    #[inline]
    pub fn forget(&mut self) {
        self.n = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(events: impl IntoIterator<Item = NoteEvent>, pitch: u8) -> String {
        let mut marks = Marks::default();
        events.into_iter().for_each(|e| marks.hear(&e));
        marks.of(0, pitch).to_string()
    }

    #[test]
    fn a_mark_arrives_as_it_was_written() {
        for text in [
            "",
            "a",
            "mute",
            "hel-",
            "[HH AH0 L OW1]",
            "naïve 日本語 ɹɪˈzɪst",
        ] {
            assert_eq!(read(mark_events(60, text), 60), text);
        }
        let longest = "x".repeat(MARK_MAX);
        assert_eq!(read(mark_events(60, &longest), 60), longest);
    }

    #[test]
    fn one_that_is_too_long_is_cut_between_characters() {
        let long = "é".repeat(MARK_MAX);
        let got = read(mark_events(60, &long), 60);
        assert_eq!(got, "é".repeat(MARK_MAX / 2));
        let odd = format!("a{long}");
        assert_eq!(read(mark_events(60, &odd), 60).len(), MARK_MAX - 1);
    }

    /// The looper sorts its events without keeping ties in order.
    #[test]
    fn the_pieces_may_come_in_any_order() {
        let mut events: Vec<_> = mark_events(60, "one two three")
            .chain(mark_events(64, "four five six"))
            .collect();
        events.reverse();
        assert_eq!(read(events.clone(), 60), "one two three");
        assert_eq!(read(events.clone(), 64), "four five six");
        assert_eq!(read(events, 67), "", "nothing is written on that one");
    }

    #[test]
    fn a_mark_whose_note_never_came_is_not_read_by_a_later_one() {
        let mut marks = Marks::default();
        mark_events(60, "mute").for_each(|e| marks.hear(&e));
        assert_eq!(marks.of(0, 60), "mute");
        marks.forget();
        assert_eq!(marks.of(0, 60), "");
        // And the next is not the end of a longer one before it.
        mark_events(60, "up").for_each(|e| marks.hear(&e));
        assert_eq!(marks.of(0, 60), "up");
    }

    #[test]
    fn a_note_can_have_a_length_a_mark_both_or_neither() {
        let mut marks = Marks::default();
        let lasts = |pitch, samples| NoteEvent::Length {
            frame: 0,
            pitch,
            samples,
        };
        marks.hear(&lasts(60, 500));
        mark_events(60, "la").for_each(|e| marks.hear(&e));
        marks.hear(&lasts(62, 700));
        mark_events(64, "mute").for_each(|e| marks.hear(&e));
        let of = |pitch| (marks.of(0, pitch), marks.length(0, pitch));
        assert_eq!(of(60), ("la", Some(500)));
        assert_eq!(of(62), ("", Some(700)));
        assert_eq!(of(64), ("mute", None));
        assert_eq!(of(65), ("", None));
    }

    #[test]
    fn more_marked_notes_than_there_is_room_for_play_unmarked() {
        let mut marks = Marks::default();
        for pitch in 0..40 {
            mark_events(pitch, "mute").for_each(|e| marks.hear(&e));
        }
        assert_eq!(marks.of(0, 15), "mute");
        assert_eq!(marks.of(0, 16), "");
    }

    /// Every ring and list of events is sized in these.
    #[test]
    fn events_are_no_larger_for_carrying_marks() {
        assert_eq!(std::mem::size_of::<NoteEvent>(), 12);
    }
}
