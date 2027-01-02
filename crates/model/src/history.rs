//! **Undo** — the document plus everywhere it has been.
//!
//! [`History`] wraps a [`Document`] and a stack of the states it passed
//! through. Feed commands through [`History::edit`] instead of
//! [`Document::apply`] and undo comes with them.
//!
//! # Snapshots, not inverse operations
//!
//! An inverse op has to perfectly undo *every* effect of `apply`, including the
//! fan-out ones — removing a track re-routes its dependents to master, un-names
//! it in every send, and drops the automation lanes that pointed at its plugins.
//! Get one of those wrong and nothing crashes; the document is just quietly
//! different from the one the user was looking at.
//!
//! A snapshot cannot drift from the model it was cloned out of, so undo is
//! correct by construction, and stays correct when a command grows a new
//! side effect.
//!
//! It is cheap because a [`Document`] shares its tracks, and they their clips
//! and lanes, with every copy of it ([`List`](crate::List)): a state to go back
//! to holds what has been changed since and no more, so taking one does not
//! depend on how long the song is. How many there are is bounded by
//! [`History::with_limit`].
//!
//! # But the *events* are granular
//!
//! Restoring a snapshot wholesale would tell every consumer "everything
//! changed", which throws away caches, view state keyed by id, and — expensively
//! — the engine's whole compiled program. So the snapshot decides *what* the
//! document becomes and [`diff`](fn@crate::diff) describes *how* it changed:
//! `undo` returns the same granular event stream an ordinary edit would have.
//! A client folding events cannot tell an undo from a fresh command, which is
//! the point.
//!
//! # No escape hatch
//!
//! Every document command is undoable. Transport and view state are not in the
//! document — they are [`Transient`](crate::Transient) and
//! [`SessionPrefs`](crate::SessionPrefs), reached by different verbs — so there
//! is no command that shouldn't be undoable, and no way to ask for one.
//!
//! # Gestures
//!
//! Dragging a fader for a second should be one undo step, not ninety, but
//! *when a gesture ends* is a question only the layer holding the mouse can
//! answer. So `History` stays a plain stack: [`edit_all`](History::edit_all)
//! lands a multi-command action as one step, and
//! [`edit_all_continuing`](History::edit_all_continuing) continues the entry a
//! gesture opened.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use crate::clip::AudioSource;
use crate::diff::diff;
use crate::document::{Command, Document, Event};
use crate::ids::ProcessorId;
use crate::plugin::{PluginInstance, State};
use crate::track::Track;

/// The undo depth [`History::new`] uses.
const DEFAULT_LIMIT: usize = 256;

/// A [`Document`] and its undo/redo stacks.
#[derive(Clone, Debug)]
pub struct History {
    document: Document,
    /// The [`revision`](Self::revision) the last step began at, which is what
    /// that step is told from the others by.
    made: u64,
    /// States we came from, oldest first, each with its own `made`; the back is
    /// the next undo target.
    undo: VecDeque<(u64, Document)>,
    /// States undone away, in the order they'll be redone; the back is next.
    redo: Vec<(u64, Document)>,
    /// Cap on undo depth.
    limit: usize,
    /// Bumped on every mutation. Compared against [`saved`](Self::saved) to
    /// answer "is there anything to save?" — see [`History::is_dirty`].
    revision: u64,
    /// The [`revision`](Self::revision) the document was last saved at.
    saved: u64,
}

/// A state the song has been in, or was in before an undo: see
/// [`History::states`].
#[derive(Clone, Copy, Debug)]
pub struct Step<'a> {
    /// A number of its own, the same for as long as the state is kept.
    pub made: u64,
    pub document: &'a Document,
}

impl History {
    /// Wrap `document` with the default undo depth.
    pub fn new(document: Document) -> Self {
        Self::with_limit(document, DEFAULT_LIMIT)
    }

    /// Wrap `document` with an explicit undo depth. A limit of 0 disables undo:
    /// commands still apply, nothing is retained to go back to.
    pub fn with_limit(document: Document, limit: usize) -> Self {
        Self {
            document,
            made: 0,
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit,
            revision: 0,
            saved: 0,
        }
    }

    /// The current document.
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// The document as it was before the last step, which is what a hand that is still
    /// dragging began with.
    pub fn before(&self) -> Option<&Document> {
        self.undo.back().map(|(_, d)| d)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// How many steps back undo can go, and forward redo can go.
    pub fn depth(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// A counter that changes whenever the document does — including on undo,
    /// which is a change like any other. Cheap to store and compare, so a
    /// caller can ask "has anything happened since I last looked?" without
    /// cloning or hashing a document.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the document differs from what was last saved.
    ///
    /// Note this is a *history* question, not a content one: every edit, undo and
    /// redo counts as a change, so undoing back to the saved state leaves the
    /// flag up. It errs towards asking to save. Autosave wants the cheap answer,
    /// and the expensive one — comparing documents — is [`Document`]'s
    /// `PartialEq` if a caller really needs it.
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved
    }

    /// Something that will be saved has changed that is not in the document
    /// yet, and is no step to undo: what a plugin keeps to itself.
    pub fn touch(&mut self) {
        self.revision += 1;
    }

    /// Record that the document as it stands has been persisted.
    pub fn mark_saved(&mut self) {
        self.mark_saved_at(self.revision);
    }

    /// Record that the document has been persisted as it was at `revision`:
    /// writing takes a while, and what was done meanwhile is not in it.
    pub fn mark_saved_at(&mut self, revision: u64) {
        self.saved = revision;
    }

    /// Record that the document as it stands has **not** been persisted, and
    /// that no undo will make it so — work recovered after a crash, which is
    /// as unsaved as it was before the crash.
    pub fn mark_unsaved(&mut self) {
        self.saved = u64::MAX;
    }

    /// Every recording id reachable from *anywhere* in the history — the undo
    /// stack, the live document, and the redo stack.
    ///
    /// This is the root set for the session's take store. A take's samples are
    /// held off to one side (and its scratch WAV on disk); the document carries
    /// only the id. A recording reachable *solely* through an undone state has
    /// no live clip, so a store that collected by liveness would free it — and
    /// the redo that brings the clip back would rebind it to nothing. Which is
    /// silence, discovered later, with no error anywhere.
    pub fn referenced_takes(&self) -> Vec<u64> {
        let mut out = BTreeSet::new();
        let states = self
            .undo
            .iter()
            .chain(self.redo.iter())
            .map(|(_, d)| d)
            .chain(std::iter::once(&self.document));
        for doc in states {
            for source in doc.audio_sources() {
                if let AudioSource::Take(id) = source {
                    out.insert(*id);
                }
            }
        }
        out.into_iter().collect()
    }

    /// Apply one command, recording an undo step if it changed anything.
    ///
    /// A refused command touches neither stack — [`Document::apply`] is total,
    /// so an invalid command reports exactly one [`Event::Rejected`] and mutates
    /// nothing. The events come back either way, rejection included, because the
    /// user is owed the reason.
    pub fn edit(&mut self, cmd: impl Into<Command>) -> Vec<Event> {
        self.edit_all([cmd.into()])
    }

    /// Apply several commands as **one** undo step, returning their events
    /// concatenated in order.
    ///
    /// The transaction primitive: one user-facing action often resolves to
    /// several commands — "add an instrument track" is `Add` + `Insert` — and
    /// the user expects one undo to take back the thing they did, not the last
    /// third of it. The document is snapshotted once, before the batch, and a
    /// single entry is pushed if *any* command in it mutated. Commands inside
    /// the batch are not separately undoable; the group is the unit.
    pub fn edit_all(&mut self, cmds: impl IntoIterator<Item = Command>) -> Vec<Event> {
        let snapshot = self.document.clone();
        let mut events = Vec::new();
        let mut mutated = false;
        for cmd in cmds {
            let evs = self.document.apply(cmd);
            // A command mutated iff it emitted an event that isn't a rejection.
            // The empty case is defensive: no arm returns it, and if one ever
            // did, "reported nothing" should not mean "snapshot the world".
            mutated |= !evs.is_empty() && !evs.iter().all(Event::is_rejection);
            events.extend(evs);
        }
        self.document.keep_links(&mut events);
        if mutated {
            self.push_undo(snapshot);
            self.redo.clear();
            self.revision += 1;
            self.made = self.revision;
        }
        events
    }

    /// Apply commands as a **continuation of the entry already on the stack**:
    /// the document changes, the project is dirty, and no new undo step is
    /// pushed.
    ///
    /// This is the primitive a dragged fader needs. A drag is one thing the
    /// user did and must be one undo entry, but it is also sixty document
    /// changes a second, because changing the document *is* the live audio
    /// path — there is no side channel to the engine (see
    /// `applause_session`'s "an edit is followed by a publish"). So the gesture
    /// opens with [`edit_all`](Self::edit_all), which snapshots, and continues
    /// with this, which does not.
    ///
    /// The difference from [`amend`](Self::amend) is the revision counter: an
    /// amend is a consequence of saving and is deliberately invisible, and a
    /// continued edit is the user still editing — it has to leave the project
    /// dirty, or a drag that ends exactly where a save happened is silently
    /// lost.
    ///
    /// **Undo before the gesture ends goes back past all of it**, which is the
    /// behaviour every DAW has and the only one that can be described in a
    /// sentence.
    pub fn edit_all_continuing(&mut self, cmds: impl IntoIterator<Item = Command>) -> Vec<Event> {
        let mut events = Vec::new();
        let mut mutated = false;
        for cmd in cmds {
            let evs = self.document.apply(cmd);
            mutated |= !evs.is_empty() && !evs.iter().all(Event::is_rejection);
            events.extend(evs);
        }
        self.document.keep_links(&mut events);
        if mutated {
            // No `push_undo` and no `redo.clear()` — the entry this continues
            // already did both. The revision still moves, because the document
            // did.
            self.revision += 1;
        }
        events
    }

    /// Step back to the previous state, returning the granular delta from where
    /// we were to where we now are. `[]` if there is nothing to undo.
    pub fn undo(&mut self) -> Vec<Event> {
        self.step(-1)
    }

    /// Step forward again, returning the granular delta. `[]` if there is
    /// nothing to redo.
    pub fn redo(&mut self) -> Vec<Event> {
        self.step(1)
    }

    /// Go `by` steps, back if it is negative and forward again if not, or as far
    /// as there are any: one change of the document however many it is, so
    /// nothing is worked out for the states on the way.
    pub fn step(&mut self, by: isize) -> Vec<Event> {
        let from = self.document.clone();
        let mut moved = false;
        for _ in 0..by.unsigned_abs() {
            let next = match by < 0 {
                true => self.undo.pop_back(),
                false => self.redo.pop(),
            };
            let Some((made, next)) = next else {
                break;
            };
            let was = std::mem::replace(&mut self.document, next);
            let was = (std::mem::replace(&mut self.made, made), was);
            match by < 0 {
                true => self.redo.push(was),
                // As many as came out of it at the most, so none is dropped.
                false => self.undo.push_back(was),
            }
            moved = true;
        }
        if !moved {
            return Vec::new();
        }
        self.revision += 1;
        diff(&from, &self.document)
    }

    /// Every state that is kept, oldest first: where undo goes, then the song as
    /// it is, at the place that comes with them, then where redo goes. A step is
    /// what lies between one and the next.
    pub fn states(&self) -> (Vec<Step<'_>>, usize) {
        fn step((made, document): &(u64, Document)) -> Step<'_> {
            let made = *made;
            Step { made, document }
        }
        let now = Step {
            made: self.made,
            document: &self.document,
        };
        let back = self.undo.iter().map(step);
        let on = self.redo.iter().rev().map(step);
        (back.chain([now]).chain(on).collect(), self.undo.len())
    }

    /// Replace the document wholesale — opening a project into a live session.
    ///
    /// Returns the diff to `document`, so the engine and every client converge
    /// by the same path an edit takes. The history is cleared, because the undo
    /// stack described a different piece: the state before an open is not
    /// somewhere the user can meaningfully go back to.
    pub fn open(&mut self, document: Document) -> Vec<Event> {
        let events = diff(&self.document, &document);
        self.document = document;
        self.undo.clear();
        self.redo.clear();
        self.revision += 1;
        self.made = self.revision;
        self.saved = self.revision;
        events
    }

    /// Change the document **without** recording an undo step.
    ///
    /// The escape hatch, and it exists for one thing: capturing each live
    /// plugin's own state blob at save time. The user did not do that — the save
    /// did — so it must not be undoable; and a blob is kilobytes, so snapshotting
    /// one per edit is how an undo history becomes a memory leak. It is
    /// deliberately awkward to reach for, because everything *else* that changes
    /// a document is a command.
    ///
    /// The change is not marked dirty either: it is a consequence of saving, and
    /// a caller that follows it with [`mark_saved`](Self::mark_saved) is telling
    /// the truth.
    pub fn amend<R>(&mut self, change: impl FnOnce(&mut Document) -> R) -> R {
        change(&mut self.document)
    }

    /// A plugin's own state is another one now, with nothing in the document
    /// having changed it: a knob in its window, which it says nothing of. So in
    /// every state there is to go back to, and to redo, that has it at `from`,
    /// it is `to`. Else an undo of something else would take it back as well.
    ///
    /// A state that names another chunk keeps it: what lies between the two is a
    /// preset that was loaded, which is an edit and is undone.
    pub fn state_moved(&mut self, processor: ProcessorId, from: &State, to: &State) {
        let has = |i: &PluginInstance| i.id == processor && i.state.as_ref() == Some(from);
        let hit = |t: &Track| t.instrument.iter().chain(&t.fx).any(has);
        let write = |t: &mut Track| {
            for i in t.instrument.iter_mut().chain(&mut t.fx).filter(|i| has(i)) {
                i.state = Some(to.clone());
            }
        };
        // A track is the same one in most of the states, and is to go on being:
        // that is what makes them cheap to keep, and an undo quick to work out.
        let mut done: Vec<(Arc<Track>, Arc<Track>)> = Vec::new();
        let states = self.undo.iter_mut().chain(&mut self.redo).map(|(_, d)| d);
        for doc in states.chain([&mut self.document]) {
            if hit(&doc.master.strip) {
                write(&mut doc.master.strip);
            }
            for at in 0..doc.tracks.len() {
                if !hit(&doc.tracks[at]) {
                    continue;
                }
                let was = doc.tracks.handle(at);
                let now = match done.iter().find(|(w, _)| Arc::ptr_eq(w, &was)) {
                    Some((_, now)) => Arc::clone(now),
                    None => {
                        let mut track = Track::clone(&was);
                        write(&mut track);
                        let now = Arc::new(track);
                        done.push((was, Arc::clone(&now)));
                        now
                    }
                };
                doc.tracks.replace(at, now);
            }
        }
    }

    /// Say what rate the offsets into recordings are counted at, here and in
    /// every state there is to go back to, where that has not been said.
    pub fn state_rate(&mut self, rate: u32) {
        let states = self.undo.iter_mut().chain(&mut self.redo).map(|(_, d)| d);
        for doc in states.chain([&mut self.document]) {
            doc.sample_rate.get_or_insert(rate);
        }
    }

    /// Push a snapshot, dropping the oldest first to honour the limit.
    fn push_undo(&mut self, snapshot: Document) {
        if self.limit == 0 {
            return;
        }
        while self.undo.len() + 1 > self.limit {
            self.undo.pop_front();
        }
        self.undo.push_back((self.made, snapshot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::ClipCommand;
    use crate::ids::{ClipId, ProcessorId, TrackId};
    use crate::marker::MarkerCommand;
    use crate::plugin::{PluginCommand, PluginRef, PluginSlot};
    use crate::routing::{Route, RoutingCommand};
    use crate::tempo::TempoCommand;
    use crate::track::{TrackCommand, TrackKind};
    use applause_plugin::BuiltinId;
    use applause_time::MusicalTime;

    /// One MIDI track, wrapped with an *empty* history: the track is the
    /// starting point of these tests, not the first thing they undo.
    fn one_track() -> History {
        let mut doc = Document::default();
        doc.apply(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "a".into(),
        });
        History::new(doc)
    }

    #[test]
    fn a_continued_edit_extends_the_entry_instead_of_adding_one() {
        // A dragged fader: one opening edit, then fifty more as the pointer
        // moves. One undo has to take back the whole gesture, and it has to
        // land on where the fader was before the drag — not on the
        // forty-ninth intermediate value.
        let mut h = one_track();
        let before = h.document().clone();

        h.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -6.0,
        });
        for i in 1..=50 {
            h.edit_all_continuing([TrackCommand::SetGain {
                id: TrackId(1),
                db: -6.0 - i as f32 * 0.1,
            }
            .into()]);
        }
        assert_eq!(h.depth(), (1, 0), "fifty-one edits, one entry");
        assert_eq!(
            h.document().tracks[0].gain_db,
            -11.0,
            "and the last value is the one kept"
        );
        assert!(h.is_dirty(), "a continued edit still changed the project");

        h.undo();
        assert_eq!(
            h.document(),
            &before,
            "one undo went back past the whole drag"
        );
    }

    #[test]
    fn a_refused_continuation_is_inert() {
        // A drag over a track that has just been deleted by another client.
        // The command is refused, and a refusal must not mark the project
        // dirty — a project that asks to be saved because a mouse moved is a
        // project nobody trusts the dot on.
        let mut h = one_track();
        h.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -6.0,
        });
        h.mark_saved();

        let events = h.edit_all_continuing([TrackCommand::SetGain {
            id: TrackId(99),
            db: 0.0,
        }
        .into()]);
        assert!(
            events.iter().all(Event::is_rejection),
            "expected a refusal, got {events:?}"
        );
        assert!(!h.is_dirty(), "a refused command marked the project dirty");
        assert_eq!(h.depth(), (1, 0));

        // Setting a value to the one it already has *does* count, exactly as
        // it does for `edit_all`: the document reports the change either way,
        // and a continuation that second-guessed that would be the one place
        // in the crate where "did this do anything" had two answers.
        h.edit_all_continuing([TrackCommand::SetGain {
            id: TrackId(1),
            db: -6.0,
        }
        .into()]);
        assert!(h.is_dirty());
        assert_eq!(h.depth(), (1, 0), "and it still adds no entry");
    }

    #[test]
    fn an_edit_can_be_undone_and_redone() {
        let mut h = one_track();
        let before = h.document().clone();

        h.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -6.0,
        });
        let after = h.document().clone();
        assert_ne!(before, after);
        assert!(h.can_undo() && !h.can_redo());

        h.undo();
        assert_eq!(h.document(), &before);
        assert!(!h.can_undo() && h.can_redo());

        h.redo();
        assert_eq!(h.document(), &after);
        assert!(h.can_undo() && !h.can_redo());
    }

    #[test]
    fn the_undo_delta_is_granular_and_faithful() {
        // The property a folding client depends on: the events undo returns,
        // folded onto the state it was undoing *from*, reproduce the state it
        // restored. Not a Reset in sight.
        let mut h = one_track();
        h.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -6.0,
        });
        let pre_undo = h.document().clone();

        let events = h.undo();
        assert!(
            !events.is_empty(),
            "an undo that changed state emits a delta"
        );

        let mut folded = pre_undo;
        for ev in &events {
            folded.fold(ev);
        }
        assert_eq!(&folded, h.document());
    }

    #[test]
    fn undo_all_the_way_back_reaches_the_starting_document() {
        let start = Document::default();
        let mut h = History::new(start.clone());

        let cmds: Vec<Command> = vec![
            TempoCommand::Set { bpm: 96.0 }.into(),
            TrackCommand::Add {
                id: TrackId(1),
                kind: TrackKind::Midi,
                name: "synth".into(),
            }
            .into(),
            TrackCommand::Add {
                id: TrackId(2),
                kind: TrackKind::Bus,
                name: "bus".into(),
            }
            .into(),
            RoutingCommand::SetRoute {
                id: TrackId(1),
                route: Route::Track(TrackId(2)),
            }
            .into(),
            TrackCommand::SetGain {
                id: TrackId(2),
                db: -3.0,
            }
            .into(),
        ];
        for cmd in &cmds {
            let evs = h.edit(cmd.clone());
            assert!(
                !evs.iter().any(Event::is_rejection),
                "{cmd:?} refused: {evs:?}"
            );
        }
        let end = h.document().clone();

        for _ in &cmds {
            h.undo();
        }
        assert!(!h.can_undo());
        assert_eq!(h.document(), &start);

        for _ in &cmds {
            h.redo();
        }
        assert!(!h.can_redo());
        assert_eq!(h.document(), &end);
    }

    #[test]
    fn a_refused_command_records_nothing() {
        let mut h = History::new(Document::default());
        let before = h.document().clone();

        let evs = h.edit(TrackCommand::SetGain {
            id: TrackId(999),
            db: -6.0,
        });
        assert!(
            matches!(evs.as_slice(), [Event::Rejected { .. }]),
            "got {evs:?}"
        );
        assert!(!h.can_undo(), "a refusal must not create an undo entry");
        assert_eq!(h.document(), &before);
        assert!(!h.is_dirty(), "a refusal must not dirty the document");
    }

    #[test]
    fn a_fresh_edit_after_an_undo_discards_the_redo_branch() {
        let mut h = one_track();
        h.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -6.0,
        });
        h.undo();
        assert!(h.can_redo());

        h.edit(TrackCommand::SetPan {
            id: TrackId(1),
            pan: 0.5,
        });
        assert!(!h.can_redo(), "the branch we undid away is gone");
        assert!(h.can_undo());
    }

    #[test]
    fn a_batch_is_one_undo_step() {
        let mut h = History::new(Document::default());
        let before = h.document().clone();

        let events = h.edit_all([
            TrackCommand::Add {
                id: TrackId(1),
                kind: TrackKind::Midi,
                name: "synth".into(),
            }
            .into(),
            PluginCommand::Insert {
                track: TrackId(1),
                slot: PluginSlot::Instrument,
                id: ProcessorId(1),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
        ]);
        assert!(events.len() >= 2, "both commands reported: {events:?}");
        let after = h.document().clone();
        assert!(h.document().track(TrackId(1)).unwrap().instrument.is_some());
        assert_eq!(h.depth(), (1, 0), "two commands, one undo entry");

        h.undo();
        assert_eq!(
            h.document(),
            &before,
            "one undo takes back the whole action"
        );
        h.redo();
        assert_eq!(h.document(), &after, "one redo restores it");
    }

    #[test]
    fn a_batch_that_only_partly_succeeds_still_reverts_as_one() {
        let mut h = one_track();
        let before = h.document().clone();

        let events = h.edit_all([
            TrackCommand::SetGain {
                id: TrackId(999),
                db: -6.0,
            }
            .into(), // refused
            TrackCommand::SetGain {
                id: TrackId(1),
                db: -3.0,
            }
            .into(),
            TrackCommand::SetPan {
                id: TrackId(998),
                pan: 0.5,
            }
            .into(), // refused
            TrackCommand::SetMute {
                id: TrackId(1),
                mute: true,
            }
            .into(),
        ]);
        assert_eq!(events.iter().filter(|e| e.is_rejection()).count(), 2);
        assert_eq!(h.document().track(TrackId(1)).unwrap().gain_db, -3.0);
        assert!(h.document().track(TrackId(1)).unwrap().mute);

        assert_eq!(h.depth(), (1, 0));
        h.undo();
        assert_eq!(h.document(), &before);
    }

    #[test]
    fn an_all_refused_batch_records_nothing() {
        let mut h = one_track();
        let before = h.document().clone();

        let events = h.edit_all([
            TrackCommand::SetGain {
                id: TrackId(999),
                db: -6.0,
            }
            .into(),
            TrackCommand::SetPan {
                id: TrackId(998),
                pan: 0.5,
            }
            .into(),
        ]);
        assert!(events.iter().all(Event::is_rejection), "got {events:?}");
        assert_eq!(h.depth(), (0, 0));
        assert_eq!(h.document(), &before);

        assert_eq!(h.edit_all([]), Vec::new(), "an empty batch is a no-op");
        assert_eq!(h.depth(), (0, 0));
    }

    #[test]
    fn undo_and_redo_on_empty_stacks_are_no_ops() {
        let mut h = one_track();
        let before = h.document().clone();
        let revision = h.revision();

        assert_eq!(h.undo(), Vec::new());
        assert_eq!(h.redo(), Vec::new());
        assert_eq!(h.document(), &before);
        assert_eq!(
            h.revision(),
            revision,
            "nothing happened, so nothing changed"
        );
    }

    #[test]
    fn the_limit_caps_how_far_back_undo_can_go() {
        const LIMIT: usize = 3;
        let mut h = History::with_limit(Document::default(), LIMIT);
        for k in 0..(LIMIT + 2) {
            h.edit(TempoCommand::Set {
                bpm: 100.0 + k as f64,
            });
        }

        let mut steps = 0;
        while h.can_undo() {
            h.undo();
            steps += 1;
            assert!(steps <= LIMIT, "undo stepped back past the limit");
        }
        assert_eq!(steps, LIMIT);
    }

    #[test]
    fn a_limit_of_zero_still_applies_commands() {
        let mut h = History::with_limit(Document::default(), 0);
        h.edit(TempoCommand::Set { bpm: 140.0 });
        assert_eq!(h.document().tempo.bpm_at_tick(MusicalTime::ZERO), 140.0);
        assert!(!h.can_undo());
        assert_eq!(h.undo(), Vec::new());
    }

    #[test]
    fn a_take_stays_pinned_while_a_redo_could_bring_it_back() {
        // The GC hazard: a recording reachable only through the redo stack has
        // no live clip, and freeing it turns the redo into silence.
        let mut h = History::new(Document::default());
        h.edit(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "a".into(),
        });
        h.edit(ClipCommand::AddAudio {
            track: TrackId(1),
            clip: ClipId(10),
            source: AudioSource::Take(42),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
            offset_samples: 0,
        });
        assert!(
            h.referenced_takes().contains(&42),
            "a live clip pins its recording"
        );

        h.undo();
        assert!(
            h.referenced_takes().contains(&42),
            "an undone-but-redoable clip still pins it"
        );

        // A fresh edit clears the redo branch: now it really is unreachable.
        h.edit(TrackCommand::Add {
            id: TrackId(2),
            kind: TrackKind::Audio,
            name: "b".into(),
        });
        assert!(!h.referenced_takes().contains(&42));
    }

    #[test]
    fn referenced_takes_sees_stashed_takes_too() {
        // A comped-away take is not on the timeline, which is exactly why it
        // would be missed: `audio_clips` doesn't hold it, `takes` does.
        let mut h = History::new(Document::default());
        h.edit(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Audio,
            name: "a".into(),
        });
        for (clip, take) in [(ClipId(10), 42u64), (ClipId(11), 43)] {
            h.edit(ClipCommand::AddAudio {
                track: TrackId(1),
                clip,
                source: AudioSource::Take(take),
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT,
                offset_samples: 0,
            });
        }
        h.edit(crate::takes::TakeCommand::Stash {
            track: TrackId(1),
            comp: crate::ids::CompId(50),
            stash: ClipId(10),
            active: ClipId(11),
        });

        let track = h.document().track(TrackId(1)).unwrap();
        assert_eq!(
            track.takes.len(),
            1,
            "one take was stashed off the timeline"
        );
        assert_eq!(h.referenced_takes(), vec![42, 43], "both are still pinned");
    }

    #[test]
    fn dirty_tracks_edits_saves_and_undos() {
        let mut h = History::new(Document::default());
        assert!(!h.is_dirty(), "a fresh history has nothing to save");

        h.edit(TempoCommand::Set { bpm: 96.0 });
        assert!(h.is_dirty());

        h.mark_saved();
        assert!(!h.is_dirty());

        // Undoing back past the save point is itself a change to save.
        h.undo();
        assert!(
            h.is_dirty(),
            "undoing away a saved edit leaves work to save"
        );
    }

    #[test]
    fn opening_a_document_replaces_the_piece_and_its_history() {
        let mut h = one_track();
        h.edit(MarkerCommand::Add {
            id: crate::ids::MarkerId(1),
            at: MusicalTime::BEAT,
            name: "verse".into(),
        });
        assert!(h.can_undo());

        let mut other = Document::default();
        other.apply(TrackCommand::Add {
            id: TrackId(7),
            kind: TrackKind::Audio,
            name: "vox".into(),
        });

        let events = h.open(other.clone());
        assert_eq!(h.document(), &other);
        assert!(
            !h.can_undo() && !h.can_redo(),
            "the old piece's history is gone"
        );
        assert!(!h.is_dirty(), "a just-opened document has nothing to save");

        // The events describe the whole transition, so a client that folds them
        // arrives at the opened document without being told to reset.
        let mut folded = one_track().document().clone();
        folded.apply(MarkerCommand::Add {
            id: crate::ids::MarkerId(1),
            at: MusicalTime::BEAT,
            name: "verse".into(),
        });
        for ev in &events {
            folded.fold(ev);
        }
        assert_eq!(folded, other);
    }

    #[test]
    fn a_history_clone_is_independent() {
        let mut h = one_track();
        h.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -3.0,
        });
        let mut clone = h.clone();
        clone.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: 6.0,
        });
        assert_eq!(h.document().track(TrackId(1)).unwrap().gain_db, -3.0);
        assert_eq!(clone.document().track(TrackId(1)).unwrap().gain_db, 6.0);
    }
}
