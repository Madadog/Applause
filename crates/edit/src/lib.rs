//! **The client layer** — everything an editor needs that is not a document,
//! not a renderer, and not a widget.
//!
//! [`applause_session`] is the headless DAW: it holds the document, compiles it
//! into an engine and plays it. What it deliberately does *not* hold is
//! anything about the person editing — what is selected, which surface has the
//! keyboard, what is on the clipboard, what the grid is set to. That state is a
//! **cursor**: it is per-client, it is never saved, and a second client must
//! not see it. It lives here, in one place.
//!
//! # The parts
//!
//! | | |
//! |---|---|
//! | [`chart`] | the song on a page, as a band plays from it. |
//! | [`prompt`] | its words line by line, and when each is sung. |
//! | [`Selection`] | one value holding every kind at once, with one [`prune`](Selection::prune). |
//! | [`Focus`] | which surface the keyboard talks to, and which action namespaces it owns. |
//! | [`Clipboard`] | one typed buffer: the last copy wins. |
//! | [`Snap`] | the grid — exact, because positions are ticks. |
//! | [`ops`] | pure gesture resolution: `(selection, params) -> Vec<Command>`. |
//! | [`action`] | the registry every palette, menu, shortcut and script enumerates. |
//! | [`keymap`] | chords to action ids, scoped by focus. |
//! | [`palette`] | matching and the prompt state machine, with no widget in sight. |
//! | [`harmony`] | which chord and key the song is in, kept up to date. |
//! | [`drive`] | the one module that touches a [`Session`](applause_session::Session). |
//!
//! # Why this is a crate and not a module of the GUI
//!
//! Because the hard editing bugs live in this layer: "delete a track and the
//! piano roll still edits its clip", "the palette offers an action that panics
//! on an empty selection", "the shortcut fires while you are typing a name".
//! Here they are unit tests, with no display or device.
//!
//! The rule that keeps it that way: **an action resolves, it does not act.**
//! [`Registry::resolve`](action::Registry::resolve) returns an [`action::Outcome`] — model commands,
//! changes to this crate's own state, and typed requests for the session — and
//! [`drive`] is the only place that applies one. Every other module in this
//! crate compiles and tests without a `Session` existing; `tests/keys.rs`
//! builds and edits a project from key chords with no window anywhere in the
//! path.
//!
//! A request the session fails to perform says why, on the status line,
//! rather than failing quietly — see [`drive`].

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

pub mod action;
pub mod actions;
pub mod chart;
pub mod prompt;
pub mod clipboard;
pub mod drive;
pub mod drums;
pub mod focus;
pub mod harmony;
pub mod id_set;
pub mod keymap;
pub mod learn;
pub mod looping;
pub mod loops;
pub mod neck;
pub mod ops;
pub mod palette;
pub mod pass;
pub mod score;
pub mod selection;
pub mod snap;
pub mod steps;
pub mod surface;

pub use action::{Action, ActionParam, Ctx, Edit, Outcome, Registry, Request, Value};
pub use clipboard::Clipboard;
pub use drive::{Cursor, Done, Driver};
pub use focus::{Focus, PanelId, PianoTarget, Scope};
pub use id_set::IdSet;
pub use keymap::{Binding, Key, KeyChord, Keymap, Mods, Named};
pub use learn::{Arm, Learn};
pub use looping::Looping;
pub use palette::Palette;
pub use pass::Recorder;
pub use selection::{LaneRange, PointRef, Selection};
pub use snap::{GridOf, Snap};

use applause_model::document::Document;
use applause_time::MusicalTime;

/// The whole client cursor, in one place.
///
/// A frontend owns exactly one of these. It is not saved, not undone, and not
/// shared — undo restores the document, and [`prune`](Self::prune) makes the
/// cursor legal against whatever came back.
#[derive(Clone, Debug, PartialEq)]
pub struct EditState {
    pub selection: Selection,
    pub focus: Focus,
    pub clipboard: Clipboard,
    /// The timeline's grid. Every place that asks it goes on asking it alone;
    /// [`grid`](Self::grid) is for what is about whichever of the two.
    pub snap: Snap,
    /// The notes' grid: where a note lands, and what a quantize rounds it to.
    /// See [`applause_model::prefs::SessionPrefs::quantize`].
    pub notes: Snap,
    /// Whether the timeline's grid, and the notes', are as fine as the zoom
    /// allows. A client with a zoom then says each frame what that comes to:
    /// see [`follow_zoom`](Self::follow_zoom).
    pub follows: [bool; 2],
    /// Whether what is chosen for one of them is chosen for both.
    pub linked: bool,
    pub looping: Looping,
    /// The track that switching record on armed, and switching it off disarms.
    pub arming: Option<applause_model::ids::TrackId>,
    /// Which slot the looper's cursor is on. Its track is the selected one.
    pub slot: usize,
    /// The song's chords and key as the client last read them, for the verbs
    /// that follow the key. Empty for a client that does not keep a
    /// [`harmony::Reader`], and then they are worked out when one is run.
    pub heard: std::sync::Arc<harmony::Analysis>,
    /// How many points of the screen a beat of the arrangement is, for the
    /// verbs that go by what can be seen. Nought for a client without one.
    pub beat_drawn: f64,
    /// Whether an audio clip that has never been stretched keeps its pitch when it is:
    /// the way that was chosen last.
    pub keep_pitch: bool,
    /// How a part is played that others are to be played like. See [`ops::groove`].
    pub groove: Option<ops::groove::Groove>,
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            selection: Selection::default(),
            focus: Focus::default(),
            clipboard: Clipboard::default(),
            snap: Snap::default(),
            notes: Snap {
                grid: MusicalTime::note(16),
                ..Snap::default()
            },
            follows: [false; 2],
            linked: false,
            looping: Looping::default(),
            arming: None,
            slot: 0,
            heard: Default::default(),
            beat_drawn: 0.0,
            keep_pitch: true,
            groove: None,
        }
    }
}

impl EditState {
    pub fn new() -> Self {
        Self::default()
    }

    /// One of the two grids.
    pub fn grid(&self, of: GridOf) -> Snap {
        match of {
            GridOf::Timeline => self.snap,
            GridOf::Notes => self.notes,
        }
    }

    fn grid_mut(&mut self, of: GridOf) -> &mut Snap {
        match of {
            GridOf::Timeline => &mut self.snap,
            GridOf::Notes => &mut self.notes,
        }
    }

    /// Whether this grid follows the zoom.
    pub fn follows(&self, of: GridOf) -> bool {
        self.follows[of as usize]
    }

    /// The two grids as a project has them saved. One that has been following
    /// the zoom is left at what the zoom made of it, which the project does not
    /// know.
    pub fn read_grids(&mut self, prefs: &applause_model::prefs::SessionPrefs) {
        let were = self.follows;
        self.follows = [prefs.snap_follows, prefs.quantize_follows];
        self.linked = prefs.grids_linked;
        self.snap.on = prefs.snap_on;
        self.notes.on = prefs.notes_on();
        if !(were[0] && prefs.snap_follows) {
            self.snap.grid = prefs.snap;
        }
        if !(were[1] && prefs.quantize_follows) {
            self.notes.grid = prefs.quantize;
        }
    }

    /// Set the grid that follows the zoom to what can be aimed at where a tick
    /// is this many points wide. One that does not follow it is left alone.
    pub fn follow_zoom(
        &mut self,
        of: GridOf,
        prefs: &applause_model::prefs::SessionPrefs,
        points_per_tick: f64,
    ) {
        if self.follows(of) {
            let feel = snap::Feel::of(saved_grid(prefs, of));
            self.grid_mut(of).grid = snap::aimed_at(points_per_tick, feel);
        }
    }

    /// Make the cursor legal against `doc`.
    ///
    /// **Called after every change to the document**, whichever direction it
    /// came from — an edit, an undo, a redo, a project load, another client's
    /// events. That is the whole cleanup: a delete does not have to know who
    /// was pointing at what, because nothing keeps its own copy to tidy.
    ///
    /// Returns whether anything moved.
    pub fn prune(&mut self, doc: &Document) -> bool {
        let selection = self.selection.prune(doc);
        let focus = self.focus.prune(doc);
        // The loop stash is kept here rather than by whoever set the region,
        // because *whoever* is the point: a menu item, a bracket dragged in the
        // ruler, an undo, a project load and another client's events all arrive
        // through this one function, and a stash that only some of them updated
        // would take the loop button back to a region the user never saw.
        // Not part of the return: remembering is not the cursor moving.
        if let Some(region) = doc.loop_region {
            self.looping.remember(region);
        }
        selection || focus
    }

    /// Take the cursor changes an [`action::Outcome`] asked for.
    ///
    /// The whole of "applying" an action to *this* crate's state — the other
    /// half is the document, and the third is the session. Kept here rather
    /// than in `drive` so the pure layer can be driven end to end (keystroke to
    /// document) by a test with no DAW in it: see `tests/keys.rs`.
    pub fn absorb(&mut self, edits: &[action::Edit]) {
        for e in edits {
            match e {
                action::Edit::Selection(s) => self.selection = s.clone(),
                action::Edit::Focus(f) => self.focus = *f,
                action::Edit::Clipboard(c) => self.clipboard = c.clone(),
                action::Edit::Snap(s) => self.snap = *s,
                action::Edit::Notes(s) => self.notes = *s,
                action::Edit::Follows(of, on) => self.follows[*of as usize] = *on,
                action::Edit::Linked(on) => self.linked = *on,
                action::Edit::Looping(l) => self.looping = *l,
                action::Edit::Arming(track) => self.arming = *track,
                action::Edit::Slot(n) => self.slot = *n,
                action::Edit::KeepPitch(keep) => self.keep_pitch = *keep,
                action::Edit::Groove(g) => self.groove = Some(*g),
            }
        }
    }
}

/// The size saved for one of the grids: what it is, or where it follows the
/// zoom, what it goes back to.
pub(crate) fn saved_grid(
    prefs: &applause_model::prefs::SessionPrefs,
    of: GridOf,
) -> applause_time::MusicalTime {
    match of {
        GridOf::Timeline => prefs.snap,
        GridOf::Notes => prefs.quantize,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::clip::ClipCommand;
    use applause_model::ids::{ClipId, MarkerId, NoteId, TrackId};
    use applause_model::marker::MarkerCommand;
    use applause_model::note::NoteCommand;
    use applause_model::track::{TrackCommand, TrackKind};
    use applause_time::MusicalTime;

    const BEAT: MusicalTime = MusicalTime(1920);

    /// A track with one MIDI clip holding two notes, plus a marker.
    fn populated() -> (Document, TrackId, ClipId, [NoteId; 2], MarkerId) {
        let mut doc = Document::default();
        let (track, clip) = (TrackId(1), ClipId(10));
        let notes = [NoteId(11), NoteId(12)];
        let marker = MarkerId(1);
        doc.apply(TrackCommand::Add {
            id: track,
            kind: TrackKind::Midi,
            name: "t".into(),
        });
        doc.apply(ClipCommand::AddMidi {
            track,
            clip,
            start: MusicalTime::ZERO,
            len: BEAT * 4,
        });
        for (i, note) in notes.iter().enumerate() {
            doc.apply(NoteCommand::Add {
                track,
                clip,
                note: *note,
                pitch: 60 + i as u8,
                start: BEAT * i as i64,
                len: BEAT,
                velocity: 0.8,
            });
        }
        doc.apply(MarkerCommand::Add {
            id: marker,
            at: BEAT * 2,
            name: "verse".into(),
        });
        (doc, track, clip, notes, marker)
    }

    fn select_everything(doc: &Document) -> EditState {
        let mut edit = EditState::new();
        for t in &doc.tracks {
            edit.selection.add_track(t.id);
            for c in &t.clips {
                edit.selection.add_clip(t.id, c.id);
                for n in &c.notes {
                    edit.selection.add_note(c.id, n.id);
                }
            }
            for c in &t.audio_clips {
                edit.selection.add_clip(t.id, c.id);
            }
        }
        for m in &doc.markers {
            edit.selection.toggle_marker(m.id);
        }
        edit
    }

    #[test]
    fn deleting_a_track_takes_its_clips_notes_and_focus_with_it() {
        let (mut doc, track, clip, _, _) = populated();
        let mut edit = select_everything(&doc);
        edit.focus = Focus::Piano(PianoTarget { track, clip });
        assert!(
            edit.selection.dangling(&doc).is_empty(),
            "the selection starts legal"
        );

        // One command removes a track. Nothing else is told anything.
        doc.apply(TrackCommand::Remove { id: track });
        assert!(edit.prune(&doc));

        assert!(edit.selection.tracks().is_empty());
        assert!(
            edit.selection.clips().is_empty(),
            "the track's clips went with it"
        );
        assert_eq!(edit.selection.note_count(), 0, "and their notes");
        assert_eq!(
            edit.focus,
            Focus::Arrange,
            "and the piano roll has nothing to edit"
        );
        assert!(edit.selection.dangling(&doc).is_empty());
        assert!(
            !edit.selection.markers().is_empty(),
            "the marker was not on the track"
        );
    }

    #[test]
    fn undo_puts_back_what_prune_removed_but_not_the_selection() {
        // Pruning is not a diff — it cannot restore a selection an undo makes
        // legal again, and it is not supposed to. Asserted so nobody later
        // reads the absence as a bug and adds a resurrection path.
        let (mut doc, _, clip, notes, _) = populated();
        let mut edit = select_everything(&doc);
        let before = doc.clone();

        doc.apply(NoteCommand::Remove {
            track: TrackId(1),
            clip,
            note: notes[0],
        });
        edit.prune(&doc);
        assert_eq!(edit.selection.note_count(), 1);

        doc = before;
        assert!(!edit.prune(&doc), "nothing further leaves");
        assert_eq!(
            edit.selection.note_count(),
            1,
            "the note is back; the selection is not"
        );
        assert!(
            edit.selection.dangling(&doc).is_empty(),
            "and what remains is still legal"
        );
    }

    #[test]
    fn an_emptied_clip_leaves_no_empty_note_entry() {
        // The invariant that stops `notes` growing one entry per clip ever
        // touched: a clip with nothing selected in it is absent, not present
        // and empty. `dangling` checks it, so every prune test checks it.
        let (mut doc, track, clip, notes, _) = populated();
        let mut edit = select_everything(&doc);
        for n in notes {
            doc.apply(NoteCommand::Remove {
                track,
                clip,
                note: n,
            });
        }
        edit.prune(&doc);
        assert!(edit.selection.notes(clip).is_none());
        assert_eq!(edit.selection.notes_by_clip().count(), 0);
        assert!(edit.selection.dangling(&doc).is_empty());
    }

    #[test]
    fn pruning_is_idempotent_and_cheap_when_nothing_changed() {
        let (doc, _, _, _, _) = populated();
        let mut edit = select_everything(&doc);
        assert!(!edit.prune(&doc), "a legal selection is left alone");
        let snapshot = edit.clone();
        assert!(!edit.prune(&doc));
        assert_eq!(edit, snapshot);
    }

    #[test]
    fn selecting_a_clip_selects_its_track() {
        // A selected clip always brings its track: the two cannot go out of
        // step.
        let (doc, track, clip, _, _) = populated();
        let mut edit = EditState::new();
        edit.selection.select_clip(track, clip);
        assert_eq!(edit.selection.track(), Some(track));
        assert_eq!(edit.selection.clip(), Some(clip));
        assert!(edit.selection.dangling(&doc).is_empty());
    }
}

/// So many of them, in words: `1 clip`, `8 clips`.
pub fn many(n: impl TryInto<u64>, what: &str) -> String {
    match n.try_into().unwrap_or(u64::MAX) {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}
