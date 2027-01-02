//! Writing notes: one at the pointer, or one letter after another from a
//! caret.
//!
//! A note written here is written clean: it starts on the grid of its own
//! length and lasts exactly as long as it says. Nothing else is moved to make
//! room. A note where there already are some joins them as a chord.

use applause_edit::action::Edit;
use applause_edit::harmony::Analysis;
use applause_edit::ops::score::{self, harmony_at, New};
use applause_edit::score::{kit, kit_of, Clef, Setting, Swing};
use applause_edit::{Focus, PianoTarget, Selection};
use applause_model::document::Document;
use applause_model::ids::{ClipId, IdAlloc, NoteId, TrackId};
use applause_time::MusicalTime;

use super::State;
use crate::intent::Intent;
use crate::piano::DEFAULT_VELOCITY;

/// Where the next letter goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Caret {
    pub track: TrackId,
    /// In the song, as written.
    pub at: i64,
    /// The note last written: the next is the nearest one of its letter, and
    /// with Shift joins it in a chord.
    pub last: Option<(i64, u8)>,
}

/// What writing a note takes.
pub struct Writer<'a> {
    pub doc: &'a Document,
    pub heard: &'a Analysis,
    pub sel: &'a Selection,
    pub ids: &'a mut IdAlloc,
    pub state: &'a mut State,
    pub open: &'a [ClipId],
    pub swing: Option<Swing>,
    /// When a note ends that nobody is holding: now and a little.
    pub until: f64,
}

impl Writer<'_> {
    /// Write a note of the chosen length at a written time, and leave the
    /// caret after it. `with` keeps the notes already selected, as a chord
    /// being built up wants.
    pub fn put(&mut self, track: TrackId, at: i64, pitch: u8, with: bool) -> Vec<Intent> {
        let len = self.state.length.ticks();
        let velocity = self.as_loud(track, at);
        let play = |t: i64| self.swing.map_or(t, |s| s.play(t));
        let start = MusicalTime(play(at));
        let end = MusicalTime(play(at + len));
        self.state.caret = Some(Caret {
            track,
            at: at + len,
            last: Some((at, pitch)),
        });
        let sound = applause_session::Audition {
            track,
            pitch,
            velocity,
            channel: 0,
        };
        self.state.shot = Some((sound, self.until));

        let mut sel = self.sel.clone();
        if !with {
            sel.clear_notes();
        }
        let focus = |clip| Edit::Focus(Focus::Piano(PianoTarget { track, clip }));
        if let Some((clip, note)) = self.there(track, start, pitch) {
            sel.add_note(clip, note);
            return vec![Intent::Cursor(vec![Edit::Selection(sel), focus(clip)])];
        }
        let new = New {
            track,
            at: start,
            len: end - start,
            pitch,
            velocity,
        };
        let Some((cmds, (clip, note))) = score::add(self.doc, self.open, new, self.ids) else {
            return Vec::new();
        };
        sel.add_note(clip, note);
        vec![
            Intent::Command(cmds),
            Intent::Cursor(vec![Edit::Selection(sel), focus(clip)]),
        ]
    }

    /// The same note, if it is there already.
    fn there(&self, track: TrackId, at: MusicalTime, pitch: u8) -> Option<(ClipId, NoteId)> {
        let t = self.doc.track(track)?;
        let near = |a: MusicalTime| (a.0 - at.0).abs() < 60;
        t.clips.iter().find_map(|c| {
            (c.notes.iter())
                .find(|n| n.pitch == pitch && near(c.start + n.start) && n.start < c.len)
                .map(|n| (c.id, n.id))
        })
    }

    /// Write the nearest note of a letter, C being 0. On a drum track the
    /// letters are places on a treble staff, which is where drummers read
    /// them.
    pub fn letter(&mut self, letter: i16, with: bool) -> Vec<Intent> {
        let Some(c) = self.state.caret else {
            return Vec::new();
        };
        let (fifths, _, _) = harmony_at(self.heard, MusicalTime(c.at));
        let near = match c.last {
            Some((_, pitch)) => pitch,
            None => self.around(c.track, c.at),
        };
        let pitch = match kit_of(self.doc, self.heard, c.track) {
            // C is the snare, F the kick and G the hat above the staff.
            Some(map) => {
                let places = [5, 6, 7, 1, 9, 3, 4];
                kit::drum_at(&map, places[letter.clamp(0, 6) as usize]).unwrap_or(38)
            }
            None => score::letter(letter, near, fifths),
        };
        let at = match c.last {
            Some((at, _)) if with => at,
            _ => c.at,
        };
        self.put(c.track, at, pitch, with)
    }

    /// Leave a rest: the caret moves on.
    pub fn rest(&mut self) {
        let len = self.state.length.ticks();
        if let Some(c) = &mut self.state.caret {
            c.at += len;
        }
    }

    fn middle(&self, track: TrackId) -> u8 {
        match self.state.staff(track).clef {
            Setting::One(Clef::Bass | Clef::BassLow) => 50,
            Setting::One(Clef::Alto | Clef::Tenor) => 60,
            _ => 69,
        }
    }

    /// As loud as the note before it: what was written holds until something else is.
    fn as_loud(&self, track: TrackId, at: i64) -> f32 {
        let clips = self.doc.track(track).into_iter().flat_map(|t| &t.clips);
        let notes = clips.flat_map(|c| c.notes.iter().map(move |n| ((c.start + n.start).0, n.velocity)));
        notes.filter(|n| n.0 <= at + 60).max_by_key(|n| n.0).map_or(DEFAULT_VELOCITY, |n| n.1)
    }

    /// The pitch of the note before a place. With none, one in the middle of the staff
    /// it will be on.
    fn around(&self, track: TrackId, at: i64) -> u8 {
        let notes = self.doc.track(track).into_iter().flat_map(|t| {
            (t.clips.iter()).flat_map(|c| c.notes.iter().map(move |n| (c.start + n.start, n.pitch)))
        });
        notes
            .min_by_key(|(t, _)| ((t.0 - at).abs(), t.0))
            .map_or_else(|| self.middle(track), |(_, p)| p)
    }
}
