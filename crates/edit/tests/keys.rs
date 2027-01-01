//! **A whole editing session, driven by keystrokes, with no GUI.**
//!
//! [`Keys`] is the entire client loop — a chord goes in, a [`Keymap`] turns it
//! into an action id, a
//! [`Registry`] resolves it against the selection and the document, the
//! commands land in a [`History`] and the cursor changes land in an
//! [`EditState`] — and there is no window, no renderer and no audio device
//! anywhere in it.
//!
//! The bugs asserted against here — the shortcut that fires while you type a
//! name, the arrow key that nudges the wrong thing, the palette that loses your
//! action when you backspace past the start of an argument, the selection that
//! still names a deleted track — are equality assertions, with no display.
//!
//! What is deliberately *not* here: anything a session does. Play, save and
//! bounce come back as [`Request`]s and are collected, not performed — that
//! seam is the point, and `drive` is the only thing that crosses it.

use applause_edit_shared as _;

use applause_edit::action::{Ctx, Edit, Registry, Request, Value};
use applause_edit::palette::{Palette, Step};
use applause_edit::{EditState, Focus, KeyChord, Keymap, Named, PianoTarget};
use applause_model::clip::ClipCommand;
use applause_model::document::{Document, Event};
use applause_model::history::History;
use applause_model::ids::{ClipId, IdAlloc, TrackId};
use applause_model::note::NoteCommand;
use applause_model::prefs::SessionPrefs;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::Transient;
use applause_time::{MusicalTime, PPQN};

const BEAT: i64 = PPQN;

/// The client loop, in about forty lines.
struct Keys {
    history: History,
    edit: EditState,
    palette: Palette,
    keymap: Keymap,
    registry: Registry,
    ids: IdAlloc,
    transient: Transient,
    prefs: SessionPrefs,
    /// Set while a rename field (or anything else) is eating keystrokes. The
    /// palette contributes its own — see [`Keys::typing`].
    editing_text: bool,
    /// What a session would have been asked to do.
    requests: Vec<Request>,
    status: Vec<String>,
}

impl Keys {
    fn new() -> Self {
        Self {
            history: History::new(Document::default()),
            edit: EditState::new(),
            palette: Palette::new(),
            keymap: Keymap::standard(),
            registry: Registry::standard(),
            ids: IdAlloc::new(),
            transient: Transient::default(),
            prefs: SessionPrefs::default(),
            editing_text: false,
            requests: Vec::new(),
            status: Vec::new(),
        }
    }

    fn doc(&self) -> &Document {
        self.history.document()
    }

    fn typing(&self) -> bool {
        self.editing_text || self.palette.is_typing()
    }

    /// Run an action by id and absorb everything it decided.
    fn run(&mut self, id: &str, value: Option<Value>) {
        let doc = self.history.document().clone();
        let mut ctx = Ctx::new(&self.edit, &doc, &mut self.ids);
        ctx.transient = self.transient;
        ctx.prefs = self.prefs.clone();
        ctx.value = value;
        let Some(out) = self.registry.resolve(id, &mut ctx) else {
            panic!("`{id}` is bound to a key but is not in the registry")
        };

        let events = self.history.edit_all(out.commands);
        for e in &events {
            if let Event::Rejected { reason } = e {
                panic!("`{id}` produced a command the document rejected: {reason}");
            }
        }
        self.edit.absorb(&out.edits);
        // The one cleanup, after every change, whatever caused it.
        self.edit.prune(self.history.document());
        self.requests.extend(out.requests);
        self.status.extend(out.status);
    }

    /// A key press, exactly as a frontend would hand one over.
    fn press(&mut self, chord: &str) {
        let chord: KeyChord = chord.parse().expect("a chord");
        let Some(id) = self
            .keymap
            .resolve(chord, self.edit.focus, self.typing())
            .map(str::to_string)
        else {
            return;
        };
        // A shortcut on an action that needs a value **opens its prompt**
        // rather than running it empty. Same path the palette takes, and the
        // reason `Palette::invoke` exists: without it, pressing `m` for a
        // marker refuses because there is no name, and the key looks broken.
        if self.registry.get(&id).is_some_and(|a| a.param.is_some()) {
            let doc = self.history.document().clone();
            let mut ids = self.ids.clone();
            let mut ctx = Ctx::new(&self.edit, &doc, &mut ids);
            ctx.transient = self.transient;
            ctx.prefs = self.prefs.clone();
            self.palette.invoke(&self.registry, &ctx, &id);
            return;
        }
        self.run(&id, None);
    }

    /// Typing into whatever is capturing text.
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            // Every character goes through the keymap first, which is the only
            // way to prove it does not fire anything.
            let chord = KeyChord::ch(c);
            assert_eq!(
                self.keymap.resolve(chord, self.edit.focus, self.typing()),
                None,
                "typing `{c}` fired a shortcut"
            );
            self.palette.type_char(c);
        }
    }

    /// The palette's Enter, taken all the way to a run.
    fn accept(&mut self) -> Step {
        let doc = self.history.document().clone();
        let step = {
            let mut ids = self.ids.clone();
            let mut ctx = Ctx::new(&self.edit, &doc, &mut ids);
            ctx.transient = self.transient;
            ctx.prefs = self.prefs.clone();
            self.palette.accept(&self.registry, &ctx, &self.keymap)
        };
        if let Step::Run { action, ref value } = step {
            self.run(action, value.clone());
        }
        step
    }

    /// Open the palette, type a query, and take the top hit.
    fn command(&mut self, query: &str) -> Step {
        self.palette.open();
        self.type_text(query);
        self.accept()
    }

    fn track(&self, id: TrackId) -> &applause_model::track::Track {
        self.doc().track(id).expect("the track")
    }
}

#[test]
fn a_project_is_built_from_the_keyboard_and_undone_again() {
    let mut k = Keys::new();

    // Add a track from the palette. It ends up selected, because the outcome
    // said so — no frontend has to remember to do it.
    assert!(matches!(
        k.command("add midi track"),
        Step::Run {
            action: "track.add-midi",
            ..
        }
    ));
    let track = k.doc().tracks[0].id;
    assert_eq!(k.edit.selection.track(), Some(track));
    assert_eq!(k.track(track).name, "MIDI 1");

    // Rename it. The action needs a value, so the palette asks first.
    let Step::Ask(prompt) = k.command("rename track") else {
        panic!("expected a prompt")
    };
    assert_eq!(
        prompt.initial, "MIDI 1",
        "prefilled with what it is called now"
    );
    k.type_text("Keys");
    k.accept();
    assert_eq!(k.track(track).name, "Keys");

    // Set the tempo from the palette, numerically.
    k.command("set tempo");
    k.type_text("96");
    k.accept();
    assert_eq!(k.doc().tempo.bpm_at_tick(MusicalTime::ZERO), 96.0);

    // Undo is a key, and it is a request — the history lives in the session.
    k.press("ctrl+z");
    assert_eq!(k.requests, vec![Request::Undo]);
    // Standing in for the session, which is the only thing that can undo.
    k.history.undo();
    assert_eq!(k.doc().tempo.bpm_at_tick(MusicalTime::ZERO), 120.0);
    assert_eq!(k.track(track).name, "Keys", "and only one step came back");
}

#[test]
fn typing_a_name_does_not_run_the_shortcuts_its_letters_are_bound_to() {
    // Typing "bass" into a field must not split a clip, cycle the grid or add
    // a marker. `Keys::type_text` asserts the negative on every character.
    let mut k = Keys::new();
    k.run("track.add-midi", None);
    let track = k.doc().tracks[0].id;

    k.editing_text = true;
    for c in "bass mgl".chars() {
        assert_eq!(
            k.keymap.resolve(KeyChord::ch(c), k.edit.focus, k.typing()),
            None,
            "`{c}` fired while typing"
        );
    }
    k.editing_text = false;
    // Every one of those letters is bound to something once the field is gone.
    for c in ['b', 'm', 'g', 'l'] {
        assert!(
            k.keymap
                .resolve(KeyChord::ch(c), k.edit.focus, false)
                .is_some(),
            "`{c}`"
        );
    }
    // Nor do the chords a field edits with: Ctrl+Z in a rename box is the
    // field's own undo, not the project's — which could otherwise remove the
    // very track being renamed.
    k.editing_text = true;
    for chord in ["ctrl+z", "backspace", "delete", "enter", "left"] {
        assert_eq!(
            k.keymap
                .resolve(chord.parse().expect("a chord"), k.edit.focus, true),
            None,
            "`{chord}` fired while typing"
        );
    }
    assert_eq!(k.track(track).name, "MIDI 1", "and nothing has changed");
}

#[test]
fn the_arrow_keys_nudge_whatever_the_focused_surface_is_for() {
    let mut k = Keys::new();
    k.run("track.add-midi", None);
    let track = k.doc().tracks[0].id;
    let clip = ClipId(90);
    k.history.edit(ClipCommand::AddMidi {
        track,
        clip,
        start: MusicalTime(4 * BEAT),
        len: MusicalTime(4 * BEAT),
    });
    let note = applause_model::ids::NoteId(91);
    k.history.edit(NoteCommand::Add {
        track,
        clip,
        note,
        pitch: 60,
        start: MusicalTime(BEAT),
        len: MusicalTime(BEAT),
        velocity: 0.8,
    });
    k.edit.selection.select_clip(track, clip);
    k.edit.selection.add_note(clip, note);

    // In the arrangement the clip moves and the note does not.
    k.press("left");
    assert_eq!(k.track(track).clips[0].start, MusicalTime(3 * BEAT));
    assert_eq!(k.track(track).clips[0].notes[0].start, MusicalTime(BEAT));

    // In the piano roll it is the other way round — same key, same selection.
    k.edit.focus = Focus::Piano(PianoTarget { track, clip });
    k.press("right");
    assert_eq!(
        k.track(track).clips[0].start,
        MusicalTime(3 * BEAT),
        "the clip stayed put"
    );
    let step = k.edit.notes.grid;
    assert_ne!(step, k.edit.snap.grid, "and by a grid of its own");
    assert_eq!(
        k.track(track).clips[0].notes[0].start,
        MusicalTime(BEAT) + step
    );

    // Ctrl+Z means the same thing in both, which is why it is not scoped.
    for focus in [
        Focus::Arrange,
        Focus::Piano(PianoTarget { track, clip }),
        Focus::Mixer,
    ] {
        k.edit.focus = focus;
        k.requests.clear();
        k.press("ctrl+z");
        assert_eq!(k.requests, vec![Request::Undo], "{focus:?}");
    }
}

#[test]
fn deleting_a_track_leaves_the_cursor_pointing_at_nothing_that_is_gone() {
    // The invariant the whole client layer is built around, exercised through
    // the keyboard: one command removes a track, and the selection, the piano
    // roll's target and every note in it are legal again afterwards without
    // anyone being told.
    let mut k = Keys::new();
    k.run("track.add-midi", None);
    let track = k.doc().tracks[0].id;
    let clip = ClipId(90);
    k.history.edit(ClipCommand::AddMidi {
        track,
        clip,
        start: MusicalTime::ZERO,
        len: MusicalTime(4 * BEAT),
    });
    let note = applause_model::ids::NoteId(91);
    k.history.edit(NoteCommand::Add {
        track,
        clip,
        note,
        pitch: 60,
        start: MusicalTime::ZERO,
        len: MusicalTime(BEAT),
        velocity: 0.8,
    });
    k.edit.selection.select_clip(track, clip);
    k.edit.selection.add_note(clip, note);
    k.edit.focus = Focus::Piano(PianoTarget { track, clip });

    k.run("track.remove-selected", None);

    assert!(k.doc().tracks.is_empty());
    assert!(k.edit.selection.is_empty(), "the selection went with it");
    assert_eq!(
        k.edit.focus,
        Focus::Arrange,
        "and the piano roll has nothing to edit"
    );
    assert!(k.edit.selection.dangling(k.doc()).is_empty());
}

#[test]
fn a_palette_prompt_can_be_abandoned_without_losing_the_search() {
    let mut k = Keys::new();
    k.run("track.add-midi", None);

    k.palette.open();
    k.type_text("rename");
    assert!(matches!(k.accept(), Step::Ask(_)));
    k.type_text("Keys");

    // Escape once: back to the list, query intact.
    k.palette.cancel();
    assert_eq!(k.palette.query, "rename");
    assert_eq!(k.palette.input, "");
    assert!(k.palette.is_open());
    assert_eq!(k.doc().tracks[0].name, "MIDI 1", "and nothing ran");

    // Escape twice: gone, and the keyboard belongs to the arrangement again.
    k.palette.cancel();
    assert!(!k.palette.is_open());
    assert!(!k.typing());
    k.press("m");
    // `marker.add-at-playhead` wants a name, so the key opens its prompt
    // rather than refusing — a shortcut and a palette entry take the same road.
    assert!(matches!(
        k.palette.mode,
        applause_edit::palette::Mode::Prompting { .. }
    ));
    k.accept();
    assert_eq!(k.doc().markers.len(), 1, "`m` is a marker again");
    assert_eq!(
        k.doc().markers[0].name,
        "Marker 1",
        "with the name it offered"
    );
}

#[test]
fn the_grid_changes_both_the_live_copy_and_the_saved_one() {
    // A grid change has two destinations and both matter: the live `Snap` (so
    // the very next nudge uses it) and the preference (so it is still there
    // tomorrow). Asserted together because emitting only one is invisible
    // until you restart, or until the next keystroke.
    let mut k = Keys::new();
    let before = k.edit.snap.grid;
    k.press("g");
    assert_ne!(k.edit.snap.grid, before, "the live grid moved");
    let saved = k.requests.iter().find_map(|r| match r {
        Request::Prefs(applause_model::prefs::PrefsCommand::SetSnap { grid }) => Some(*grid),
        _ => None,
    });
    assert_eq!(
        saved,
        Some(k.edit.snap.grid),
        "and the session was told to remember it"
    );
    assert!(
        k.status.last().is_some_and(|s| s.starts_with("Timeline grid:")),
        "{:?}",
        k.status
    );
}

#[test]
fn every_bound_key_resolves_to_an_action_that_runs() {
    // The end-to-end version of the keymap's own unit test: press every chord
    // in the standard map against a real project and assert nothing panics,
    // nothing is unbound, and nothing produces a rejected command. `Keys::run`
    // panics on all three.
    let mut k = Keys::new();
    k.run("track.add-midi", None);
    k.run("track.add-audio", None);
    let track = k.doc().tracks[0].id;
    let clip = ClipId(90);
    k.history.edit(ClipCommand::AddMidi {
        track,
        clip,
        start: MusicalTime::ZERO,
        len: MusicalTime(8 * BEAT),
    });
    for i in 0..3 {
        k.history.edit(NoteCommand::Add {
            track,
            clip,
            note: applause_model::ids::NoteId(100 + i),
            pitch: 60 + i as u8,
            start: MusicalTime(i as i64 * BEAT),
            len: MusicalTime(BEAT),
            velocity: 0.8,
        });
    }
    k.transient.playhead = MusicalTime(2 * BEAT);

    let chords: Vec<KeyChord> = k.keymap.bindings.iter().map(|b| b.chord).collect();
    for focus in [
        Focus::Arrange,
        Focus::Piano(PianoTarget { track, clip }),
        Focus::Mixer,
    ] {
        for chord in &chords {
            // A fresh selection each time, so one chord's effect does not make
            // the next one unreachable.
            k.edit.selection.select_clip(track, clip);
            k.edit
                .selection
                .add_note(clip, applause_model::ids::NoteId(100));
            k.edit.focus = focus;
            k.press(&chord.to_string());
            // A chord that opened a prompt leaves the palette capturing text;
            // back out so the next chord is a chord and not a keystroke.
            k.palette.close();
        }
    }
    assert!(
        !k.requests.is_empty(),
        "and some of them asked the session for things"
    );
}

#[test]
fn a_frontend_verb_rides_in_the_same_palette_and_the_same_keymap() {
    // The boundary, from the outside: a frontend adds an action this crate
    // cannot describe, binds a key to it, and gets it back as `Request::App`.
    use applause_edit::action::{Action, Outcome};
    use applause_model::command::Category;

    let mut k = Keys::new();
    k.registry.add(Action::new(
        "view.toggle-mixer",
        "Detach Mixer Window",
        Category::Project,
        |_| Outcome::request(Request::App("view.toggle-mixer")),
    ));
    k.keymap.bind(applause_edit::Binding::new(
        KeyChord::with(applause_edit::Mods::CTRL, Named::F(2)),
        "view.toggle-mixer",
    ));

    k.press("ctrl+f2");
    assert_eq!(k.requests, vec![Request::App("view.toggle-mixer")]);

    k.requests.clear();
    assert!(matches!(
        k.command("detach mixer"),
        Step::Run {
            action: "view.toggle-mixer",
            ..
        }
    ));
    assert_eq!(k.requests, vec![Request::App("view.toggle-mixer")]);
    assert!(k.registry.get("view.toggle-mixer").is_some());
    // And the edit layer still holds no opinion about windows.
    assert!(!Registry::standard()
        .all()
        .iter()
        .any(|a| a.namespace() == "view"));
}

#[test]
fn an_unknown_binding_in_a_users_keymap_is_reported_and_not_run() {
    // A keymap file outlives the binary. The row survives a round trip, is
    // listed for a preferences screen, and pressing it does nothing rather
    // than panicking on a lookup that returns `None`.
    let mut k = Keys::new();
    k.keymap.bind(applause_edit::Binding::new(
        KeyChord::ctrl('9'),
        "plugin.from-the-future",
    ));
    assert_eq!(k.keymap.unknown(&k.registry).len(), 1);

    let chord = KeyChord::ctrl('9');
    let id = k.keymap.resolve(chord, k.edit.focus, false);
    assert_eq!(id, Some("plugin.from-the-future"));
    // `Keys::press` would panic — which is right for a *bound* action — so the
    // frontend's real loop checks first. Asserting the check is available.
    assert!(k.registry.get(id.expect("bound")).is_none());
    assert!(k.doc().tracks.is_empty());
}

#[test]
fn the_edits_a_frontend_absorbs_are_the_whole_cursor() {
    // `EditState::absorb` is the client half of applying an outcome, and every
    // field has to be reachable or a frontend ends up writing its own.
    let mut edit = EditState::new();
    let mut snap = edit.snap;
    snap.grid = MusicalTime(240);
    let focus = Focus::Piano(PianoTarget {
        track: TrackId(3),
        clip: ClipId(4),
    });
    let mut selection = applause_edit::Selection::new();
    selection.select_track(TrackId(3));

    edit.absorb(&[
        Edit::Snap(snap),
        Edit::Focus(focus),
        Edit::Selection(selection.clone()),
        Edit::Clipboard(applause_edit::Clipboard::Notes(Vec::new())),
    ]);

    assert_eq!(edit.snap, snap);
    assert_eq!(edit.focus, focus);
    assert_eq!(edit.selection, selection);
    assert_eq!(edit.clipboard, applause_edit::Clipboard::Notes(Vec::new()));
}

#[test]
fn a_track_kind_is_still_a_track_kind() {
    // Guards the fixture above: `track.add-midi` must actually add a MIDI
    // track, or half this file is testing the wrong thing.
    let mut k = Keys::new();
    k.run("track.add-midi", None);
    k.run("track.add-audio", None);
    k.run("track.add-bus", None);
    let kinds: Vec<TrackKind> = k.doc().tracks.iter().map(|t| t.kind).collect();
    assert_eq!(kinds, [TrackKind::Midi, TrackKind::Audio, TrackKind::Bus]);
    assert_eq!(k.doc().tracks[2].name, "Bus 3");
    // And the ids came from the allocator, not from a counter that restarts.
    let ids: Vec<TrackId> = k.doc().tracks.iter().map(|t| t.id).collect();
    let mut sorted = ids.clone();
    sorted.dedup();
    assert_eq!(ids.len(), sorted.len());
    assert!(k.history.document().tracks.iter().all(|t| t.id.0 > 0));
    let _ = TrackCommand::Remove { id: ids[0] };
}
