//! **Slurs**: notes that are one phrase, each going on from the one before.
//!
//! A phrase is one line for one voice. Its first note is struck, and every one
//! after it takes the sound over from the last where it is: nothing is struck
//! again, whatever the instrument is set to do with notes that are played on
//! their own, and whatever else it is playing.
//!
//! [`lined_up`] is the writing end: which note of a phrase goes on from which. A
//! [`NoteEvent::Slur`] says so to the instrument, on the frame of the note it is
//! about and before anything ends or begins there, and the notes are ended and
//! begun as ever. An instrument that knows nothing of slurs so hears notes that
//! touch, and leaves none of them on. [`Slurs`] is the reading end:
//!
//! ```
//! # use applause_plugin::{NoteEvent, Slurs};
//! let mut slurs = Slurs::default();
//! slurs.hear(&NoteEvent::Slur { frame: 0, pitch: 64, from: 60 });
//! // The end of the one before is not one,
//! assert!(slurs.leaves(60));
//! // and the note that begins has a voice to begin with.
//! assert_eq!(slurs.arrives(64), Some(60));
//! ```

use crate::NoteEvent;

/// How many notes can be slurred on one frame. Past that they are struck.
const MOST: usize = 16;

/// The slurs of the notes about to begin. A fixed amount of memory, and nothing
/// is allocated.
#[derive(Clone, Copy, Debug, Default)]
pub struct Slurs {
    held: [Slur; MOST],
    n: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slur {
    from: u8,
    to: u8,
    /// The one before has been ended.
    left: bool,
}

impl Slurs {
    /// Take in an event, if it is a slur. One key after itself is struck again:
    /// there is nowhere to go from it.
    #[inline]
    pub fn hear(&mut self, event: &NoteEvent) {
        if let NoteEvent::Slur { pitch, from, .. } = *event {
            if pitch != from && self.n < MOST {
                self.held[self.n] = Slur {
                    from,
                    to: pitch,
                    left: false,
                };
                self.n += 1;
            }
        }
    }

    /// This key comes up. Whether that is only the slur to the next one, and the
    /// sound is to go on. Says so once for each slur.
    #[inline]
    pub fn leaves(&mut self, pitch: u8) -> bool {
        let mut all = self.held[..self.n].iter_mut();
        match all.find(|s| s.from == pitch && !s.left) {
            Some(s) => {
                s.left = true;
                true
            }
            None => false,
        }
    }

    /// This key goes down: the one it goes on from, if it does.
    #[inline]
    pub fn arrives(&mut self, pitch: u8) -> Option<u8> {
        let k = self.held[..self.n].iter().position(|s| s.to == pitch)?;
        let from = self.held[k].from;
        self.held.copy_within(k + 1..self.n, k);
        self.n -= 1;
        Some(from)
    }

    /// Nothing is about to begin.
    pub fn forget(&mut self) {
        self.n = 0;
    }
}

/// What a note is to its phrase.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The note it goes on from.
    pub after: Option<usize>,
    /// The note that goes on from it: it lasts until that begins, however long
    /// it was written.
    pub then: Option<usize>,
    /// It begins together with a higher one, and one voice sings one note.
    pub passed_over: bool,
}

/// Put the notes of each phrase in order. `of` gives a note's phrase, when it
/// begins and its pitch, or nothing for a note that is in none.
pub fn lined_up<T, P: Ord, S: Ord>(
    notes: &[T],
    of: impl Fn(&T) -> Option<(P, S, u8)>,
) -> Vec<Place> {
    let mut out = vec![Place::default(); notes.len()];
    let mut all: Vec<_> = (notes.iter().enumerate())
        .filter_map(|(k, n)| of(n).map(|(phrase, start, pitch)| (phrase, start, pitch, k)))
        .collect();
    all.sort_unstable();
    let mut last: Option<usize> = None;
    for (i, (phrase, start, _, k)) in all.iter().enumerate() {
        // The highest of a chord comes last in it.
        let next = all.get(i + 1);
        if next.is_some_and(|n| (&n.0, &n.1) == (phrase, start)) {
            out[*k].passed_over = true;
            continue;
        }
        if let Some(before) = last {
            out[before].then = Some(*k);
            out[*k].after = Some(before);
        }
        last = Some(*k).filter(|_| next.is_some_and(|n| n.0 == *phrase));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_lines_that_change_places_keep_their_own_voices() {
        let mut s = Slurs::default();
        for (pitch, from) in [(64, 60), (60, 64)] {
            s.hear(&NoteEvent::Slur {
                frame: 0,
                pitch,
                from,
            });
        }
        assert!(s.leaves(60) && s.leaves(64));
        assert_eq!((s.arrives(64), s.arrives(60)), (Some(60), Some(64)));
        assert!(!s.leaves(60), "the next time it comes up it is over");
        assert_eq!(s.arrives(64), None);
    }

    #[test]
    fn a_key_after_itself_is_no_slur() {
        let mut s = Slurs::default();
        s.hear(&NoteEvent::Slur {
            frame: 0,
            pitch: 60,
            from: 60,
        });
        assert!(!s.leaves(60));
        assert_eq!(s.arrives(60), None);
    }

    #[test]
    fn a_phrase_is_in_order_of_time_and_has_one_note_at_once() {
        // Phrase, start, pitch.
        let notes = [
            (1, 20, 67),
            (0, 5, 40),
            (1, 0, 60),
            (1, 10, 62),
            (1, 10, 65),
            (2, 0, 72),
            (2, 30, 74),
        ];
        let places = lined_up(&notes, |n| (n.0 > 0).then_some(*n));
        let of = |k: usize| (places[k].after, places[k].then, places[k].passed_over);
        assert_eq!(of(0), (Some(4), None, false));
        assert_eq!(of(1), (None, None, false), "in no phrase");
        assert_eq!(of(2), (None, Some(4), false));
        assert_eq!(of(3), (None, None, true), "under a higher one");
        assert_eq!(of(4), (Some(2), Some(0), false));
        assert_eq!(of(5), (None, Some(6), false));
        assert_eq!(of(6), (Some(5), None, false));
    }
}
