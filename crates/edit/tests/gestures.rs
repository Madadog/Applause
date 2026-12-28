//! **Every gesture's commands are actually accepted.**
//!
//! Looking at the `Vec<Command>` an op returns catches a wrong value; it cannot
//! catch a command the model *rejects*, and a rejected command is the worst
//! outcome available — the document is untouched, there is no crash, and the
//! gesture simply did not happen.
//!
//! So this runs each op end to end: build a document, select something, resolve
//! the gesture, apply the batch through [`History`], and assert that nothing
//! came back rejected and that the document says what the gesture promised.
//! It doubles as the test that the selection can be re-seated onto the result —
//! duplicate, paste and merge all hand back ids a caller is meant to select.

use applause_edit_shared as _;

use applause_edit::ops::{clips, notes, points};
use applause_edit::{EditState, Selection};
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::document::{Command, Document, Event};
use applause_model::history::History;
use applause_model::ids::{ClipId, IdAlloc, LaneId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_time::{MusicalTime, PPQN};

const BEAT: i64 = PPQN;

struct Fixture {
    history: History,
    ids: IdAlloc,
    edit: EditState,
    midi_track: TrackId,
    audio_track: TrackId,
    midi_clip: ClipId,
    audio_clip: ClipId,
    lane: LaneId,
    notes: Vec<NoteId>,
}

impl Fixture {
    /// One MIDI track with a four-beat clip of four notes, one audio track with
    /// a clip, and a gain lane with a two-point curve — enough for every op to
    /// have something real to work on.
    fn new() -> Self {
        let mut history = History::new(Document::default());
        let mut ids = IdAlloc::new();

        let midi_track = ids.track();
        let audio_track = ids.track();
        history.edit(TrackCommand::Add {
            id: midi_track,
            kind: TrackKind::Midi,
            name: "keys".into(),
        });
        history.edit(TrackCommand::Add {
            id: audio_track,
            kind: TrackKind::Audio,
            name: "gtr".into(),
        });

        let midi_clip = ids.clip();
        history.edit(ClipCommand::AddMidi {
            track: midi_track,
            clip: midi_clip,
            start: MusicalTime::ZERO,
            len: MusicalTime(4 * BEAT),
        });
        let mut note_ids = Vec::new();
        for i in 0..4 {
            let note = ids.note();
            note_ids.push(note);
            history.edit(NoteCommand::Add {
                track: midi_track,
                clip: midi_clip,
                note,
                pitch: 60 + i as u8 * 2,
                start: MusicalTime(i * BEAT),
                len: MusicalTime(BEAT / 2),
                velocity: 0.7,
            });
        }

        let audio_clip = ids.clip();
        history.edit(ClipCommand::AddAudio {
            track: audio_track,
            clip: audio_clip,
            source: AudioSource::Take(1),
            start: MusicalTime(2 * BEAT),
            len: MusicalTime(4 * BEAT),
            offset_samples: 0,
        });

        let lane = ids.lane();
        history.edit(AutomationCommand::AddLane {
            track: midi_track,
            lane,
            target: AutomationTarget::TrackGain,
            default: 0.0,
            scale: None,
        });
        for (at, value) in [(0, -6.0), (2 * BEAT, 0.0), (3 * BEAT, -3.0)] {
            history.edit(AutomationCommand::SetPoint {
                track: midi_track,
                lane,
                at: MusicalTime(at),
                value,
                interp: Interp::Linear,
                tension: 0.0,
            });
        }

        Self {
            history,
            ids,
            edit: EditState::new(),
            midi_track,
            audio_track,
            midi_clip,
            audio_clip,
            lane,
            notes: note_ids,
        }
    }

    /// Apply a batch the way [`applause_edit::drive`] does, and insist that the
    /// model accepted all of it.
    fn run(&mut self, what: &str, cmds: Vec<Command>) {
        assert!(!cmds.is_empty(), "{what} resolved to no commands at all");
        let events = self.history.edit_all(cmds);
        let refused: Vec<&Event> = events.iter().filter(|e| e.is_rejection()).collect();
        assert!(
            refused.is_empty(),
            "{what} was rejected by the model: {refused:?}"
        );
        self.edit.prune(self.history.document());
    }

    fn doc(&self) -> &Document {
        self.history.document()
    }

    fn select_all_notes(&mut self) {
        let ids = self.notes.clone();
        for n in ids {
            self.edit.selection.add_note(self.midi_clip, n);
        }
    }
}

#[test]
fn every_note_gesture_lands() {
    let mut f = Fixture::new();
    f.select_all_notes();

    let g = notes::of(f.doc(), &f.edit.selection);
    assert_eq!(g.len(), 1, "one group, one clip");
    assert_eq!(g[0].notes.len(), 4);

    f.run("transpose", notes::transpose(&g, 12));
    let pitches: Vec<u8> = f.doc().track(f.midi_track).unwrap().clips[0]
        .notes
        .iter()
        .map(|n| n.pitch)
        .collect();
    assert_eq!(pitches, [72, 74, 76, 78]);

    // Legato first, while the notes are still half a beat long with gaps
    // between them. After a quantize with lengths they abut, and legato on an
    // already-legato passage is correctly a no-op — which `run` would reject.
    let g = notes::of(f.doc(), &f.edit.selection);
    f.run("legato", notes::legato(&g));
    let g = notes::of(f.doc(), &f.edit.selection);
    let quantized = notes::quantize(f.doc(), &g, MusicalTime(BEAT), true);
    f.run("quantize", quantized);
    let g = notes::of(f.doc(), &f.edit.selection);
    f.run("velocity ramp", notes::velocity_ramp(&g, 0.2, 1.0));
    let g = notes::of(f.doc(), &f.edit.selection);
    f.run("retrograde", notes::reverse(&g));
    let g = notes::of(f.doc(), &f.edit.selection);
    f.run("invert", notes::invert_pitch(&g));
    let g = notes::of(f.doc(), &f.edit.selection);
    f.run("stretch", notes::stretch(&g, 0.5, MusicalTime(BEAT / 8)));

    // Duplicate hands back ids the caller is meant to select; check they are
    // real and that selecting them keeps the selection legal.
    let g = notes::of(f.doc(), &f.edit.selection);
    let span = notes::span(&g);
    let (cmds, fresh) = notes::duplicate(&g, span, &mut f.ids);
    f.run("duplicate", cmds);
    assert_eq!(fresh.len(), 4);
    for (clip, note) in &fresh {
        f.edit.selection.add_note(*clip, *note);
    }
    assert!(
        f.edit.selection.dangling(f.doc()).is_empty(),
        "the copy is selectable"
    );
    assert_eq!(f.doc().track(f.midi_track).unwrap().clips[0].notes.len(), 8);

    // Glue and delete are the destructive pair — after them the selection has
    // to have been pruned rather than left naming removed notes.
    let g = notes::of(f.doc(), &f.edit.selection);
    let glued = notes::glue(&g, MusicalTime::ZERO);
    if !glued.is_empty() {
        f.run("glue", glued);
        assert!(f.edit.selection.dangling(f.doc()).is_empty());
    }
    let g = notes::of(f.doc(), &f.edit.selection);
    f.run("delete", notes::delete(&g));
    assert_eq!(f.edit.selection.note_count(), 0, "pruned");
    assert!(f.doc().track(f.midi_track).unwrap().clips[0]
        .notes
        .is_empty());
}

#[test]
fn a_copy_survives_a_round_trip_through_the_clipboard() {
    let mut f = Fixture::new();
    f.select_all_notes();

    let before: Vec<(u8, i64, i64, f32)> = f.doc().track(f.midi_track).unwrap().clips[0]
        .notes
        .iter()
        .map(|n| (n.pitch, n.start.0, n.len.0, n.velocity))
        .collect();

    let g = notes::of(f.doc(), &f.edit.selection);
    let clipboard = notes::copy(&g);

    // Delete the originals, then paste them back at the same place. What comes
    // out must be what went in, ids aside — that is what "the clipboard holds
    // the notes" means.
    f.run("delete", notes::delete(&g));
    let cmds = notes::paste(
        f.midi_track,
        f.midi_clip,
        &clipboard,
        MusicalTime::ZERO,
        &mut f.ids,
    );
    f.run("paste", cmds);

    let after: Vec<(u8, i64, i64, f32)> = f.doc().track(f.midi_track).unwrap().clips[0]
        .notes
        .iter()
        .map(|n| (n.pitch, n.start.0, n.len.0, n.velocity))
        .collect();
    assert_eq!(after, before);
}

#[test]
fn every_clip_gesture_lands_on_every_kind() {
    let mut f = Fixture::new();
    f.edit.selection.add_clip(f.midi_track, f.midi_clip);
    f.edit.selection.add_clip(f.audio_track, f.audio_clip);

    let sel = clips::of(f.doc(), &f.edit.selection);
    assert_eq!(sel.len(), 2, "MIDI and audio in one selection");

    f.run("move", clips::move_by(&sel, MusicalTime(BEAT)));
    let sel = clips::of(f.doc(), &f.edit.selection);
    assert_eq!(
        sel.iter().map(|c| c.start.0).collect::<Vec<_>>(),
        [BEAT, 3 * BEAT]
    );

    f.run("mute", clips::set_muted(&sel, true));

    // A paste of both kinds at once, onto their own tracks.
    let sel = clips::of(f.doc(), &f.edit.selection);
    let clipboard = clips::copy(&sel);
    let doc = f.doc().clone();
    let (cmds, created) = clips::paste(&doc, &clipboard, MusicalTime(16 * BEAT), &mut f.ids);
    f.run("paste", cmds);
    assert_eq!(created.len(), 2);
    for id in &created {
        assert!(
            clips::find(f.doc(), *id).is_some(),
            "clip {id} exists after the paste"
        );
    }

    // And the copy is a copy: the pasted MIDI clip carries the notes.
    let pasted_midi = created
        .iter()
        .find_map(|id| clips::find(f.doc(), *id).filter(|r| r.is_midi()))
        .expect("a MIDI clip was pasted");
    let clips::Kind::Midi(m) = &pasted_midi.kind else {
        unreachable!()
    };
    assert_eq!(m.notes.len(), 4);
    assert!(pasted_midi.muted, "and the mute came with it");
}

#[test]
fn a_clip_dragged_to_another_track_of_its_kind_lands_there_whole() {
    let mut f = Fixture::new();
    let other = f.ids.track();
    f.run(
        "add a second MIDI track",
        vec![TrackCommand::Add {
            id: other,
            kind: TrackKind::Midi,
            name: "bass".into(),
        }
        .into()],
    );
    f.edit.selection.add_clip(f.midi_track, f.midi_clip);
    let sel = clips::of(f.doc(), &f.edit.selection);

    // Track order is keys, gtr, bass: one row down is the audio track, which a
    // MIDI clip cannot land on; two rows down is the bass.
    assert!(clips::move_across(&f.doc().clone(), &sel, MusicalTime::ZERO, 1, &mut f.ids).is_none());
    assert!(
        clips::move_across(&f.doc().clone(), &sel, MusicalTime::ZERO, -1, &mut f.ids).is_none()
    );
    let doc = f.doc().clone();
    let (cmds, landed) =
        clips::move_across(&doc, &sel, MusicalTime(BEAT), 2, &mut f.ids).expect("MIDI to MIDI");
    f.run("move across", cmds);

    assert!(
        f.doc().track(f.midi_track).unwrap().clips.is_empty(),
        "gone from keys"
    );
    let [(track, id)] = landed[..] else {
        panic!("one clip moved: {landed:?}")
    };
    assert_eq!(track, other);
    let moved = &f.doc().track(other).unwrap().clips[0];
    assert_eq!((moved.id, moved.start), (id, MusicalTime(BEAT)));
    assert_eq!(moved.notes.len(), 4, "with its notes");

}

#[test]
fn sliding_a_clips_start_leaves_its_notes_where_they_were_in_the_song() {
    let mut f = Fixture::new();
    let song = |f: &Fixture| -> Vec<i64> {
        let c = &f.doc().track(f.midi_track).unwrap().clips[0];
        c.notes.iter().map(|n| (c.start + n.start).0).collect()
    };
    let clip = f.doc().track(f.midi_track).unwrap().clips[0].clone();

    // Out by a beat (after moving it right by two): room in front, every
    // note where it was.
    f.run(
        "move",
        clips::move_by(
            &[clips::find(f.doc(), f.midi_clip).unwrap()],
            MusicalTime(2 * BEAT),
        ),
    );
    let moved = song(&f);
    let c = f.doc().track(f.midi_track).unwrap().clips[0].clone();
    f.run(
        "slide out",
        clips::slide_start(f.midi_track, &c, MusicalTime(BEAT)),
    );
    let c = f.doc().track(f.midi_track).unwrap().clips[0].clone();
    assert_eq!(
        (c.start, c.len),
        (MusicalTime(BEAT), clip.len + MusicalTime(BEAT))
    );
    assert_eq!(song(&f), moved, "no note moved in the song");

    // In past the first two notes (at 2 and 3 beats): they go, as a trim
    // drops them; the rest stay put.
    f.run(
        "slide in",
        clips::slide_start(f.midi_track, &c, MusicalTime(BEAT * 7 / 2)),
    );
    let c = f.doc().track(f.midi_track).unwrap().clips[0].clone();
    assert_eq!(
        c.start + c.len,
        MusicalTime(BEAT) + clip.len + MusicalTime(BEAT)
    );
    assert_eq!(song(&f), moved[2..].to_vec());
    assert!(clips::slide_start(f.midi_track, &c, c.start + c.len).is_empty());
}

#[test]
fn split_then_merge_is_a_round_trip_through_the_document() {
    let mut f = Fixture::new();
    let before: Vec<(u8, i64, i64)> = f.doc().track(f.midi_track).unwrap().clips[0]
        .notes
        .iter()
        .map(|n| (n.pitch, n.start.0, n.len.0))
        .collect();

    let clips::Kind::Midi(clip) = clips::find(f.doc(), f.midi_clip).unwrap().kind else {
        unreachable!()
    };
    let tail = f.ids.clip();
    f.run(
        "split",
        clips::split_midi(f.midi_track, &clip, MusicalTime(2 * BEAT), tail),
    );
    assert_eq!(f.doc().track(f.midi_track).unwrap().clips.len(), 2);

    f.edit.selection.add_clip(f.midi_track, f.midi_clip);
    f.edit.selection.add_clip(f.midi_track, tail);
    let sel = clips::of(f.doc(), &f.edit.selection);
    let runs = clips::runs(f.doc(), &sel);
    let merged = clips::merge(&runs, &mut f.ids, |_| 0);
    assert_eq!(merged.created.len(), 1);
    f.run("merge", merged.commands);

    let track = f.doc().track(f.midi_track).unwrap();
    assert_eq!(track.clips.len(), 1, "back to one clip");
    let mut after: Vec<(u8, i64, i64)> = track.clips[0]
        .notes
        .iter()
        .map(|n| (n.pitch, n.start.0, n.len.0))
        .collect();
    after.sort_by_key(|n| (n.1, n.0));
    assert_eq!(after, before, "and every note is where it started");

    // The consumed clips left the selection because they left the document.
    assert!(f.edit.selection.dangling(f.doc()).is_empty());
    assert!(!f.edit.selection.clips().contains(f.midi_clip));
}

#[test]
fn every_point_gesture_lands() {
    let mut f = Fixture::new();
    for at in [0, 2 * BEAT, 3 * BEAT] {
        f.edit.selection.add_point(f.lane, MusicalTime(at));
    }

    let sel = points::of(f.doc(), &f.edit.selection);
    assert_eq!(sel.len(), 3);
    assert_eq!(sel[0].lane, f.lane);

    // A group move, then re-seat the selection at where the points landed —
    // the step a caller must not forget, since the old positions name nothing.
    let (cmds, landed) = points::move_by(&sel, MusicalTime(BEAT / 2));
    f.run("move points", cmds);
    f.edit
        .selection
        .reseat_points(f.lane, landed.iter().map(|(_, at)| *at));
    assert!(
        f.edit.selection.dangling(f.doc()).is_empty(),
        "re-seated onto real points"
    );

    let sel = points::of(f.doc(), &f.edit.selection);
    assert_eq!(sel.len(), 3, "all three survived the move");
    f.run("shape", points::set_interp(&sel, Interp::Hold));
    let sel = points::of(f.doc(), &f.edit.selection);
    f.run(
        "nudge value",
        points::nudge_value(&sel, -2.0, (-60.0, 12.0)),
    );
    let sel = points::of(f.doc(), &f.edit.selection);
    f.run("bend", points::set_tension(&sel[..1], 0.5));

    let sel = points::of(f.doc(), &f.edit.selection);
    let clipboard = points::copy(f.doc(), &sel).expect("there are points to copy");
    f.run("delete points", points::delete(&sel));
    assert_eq!(f.edit.selection.point_count(), 0, "pruned");
    assert!(
        !f.doc().track(f.midi_track).unwrap().lanes[0].drives(),
        "and a lane with nothing on it hands the fader back"
    );

    let (cmds, _) = points::paste(f.doc(), f.lane, &clipboard, MusicalTime::ZERO);
    f.run("paste points", cmds);
    let curve = &f.doc().track(f.midi_track).unwrap().lanes[0].curve;
    assert_eq!(curve.points().len(), 3);
    assert_eq!(
        (curve.points()[0].interp, curve.points()[0].tension),
        (Interp::Linear, 0.5),
        "the bend came back too"
    );
    assert_eq!(curve.points()[1].interp, Interp::Hold, "and the shape");
}

#[test]
fn a_stretch_of_a_lane_is_lifted_copied_and_filled() {
    use applause_edit::ops::points::Shaping;
    use applause_edit::ops::shapes::{self, Shape};
    use applause_edit::LaneRange;

    let mut f = Fixture::new();
    let range = LaneRange::new(f.midi_track, f.lane, MusicalTime(BEAT), MusicalTime(3 * BEAT));
    let doc = f.doc().clone();
    f.edit.selection.select_range(&doc, range);
    assert_eq!(f.edit.selection.point_count(), 2, "the points inside come with it");

    // Lifted: the stretch is three decibels up, and outside the ramps nothing
    // has moved.
    let how = Shaping::Offset {
        left: 3.0,
        right: 3.0,
    };
    let before = |at: i64| doc.tracks[0].lanes[0].value_at(MusicalTime(at)).unwrap();
    let edit = points::reshape(f.doc(), range, MusicalTime(BEAT / 8), how).unwrap();
    f.run("lift", vec![edit.command(f.midi_track, f.lane)]);
    let lane = &f.doc().track(f.midi_track).unwrap().lanes[0];
    let now = |at: i64| lane.value_at(MusicalTime(at)).unwrap();
    for at in [BEAT, 2 * BEAT, 5 * BEAT / 2, 3 * BEAT] {
        assert!((now(at) - before(at) - 3.0).abs() < 1e-9, "at {at}");
    }
    assert_eq!(now(0), before(0));
    assert_eq!(now(4 * BEAT), before(4 * BEAT));
    assert!(f.edit.selection.dangling(f.doc()).is_empty());

    // Copied and put down later: the same shape, a bar on.
    let copied = points::copy_range(f.doc(), range).unwrap();
    let (cmds, landed) = points::paste(f.doc(), f.lane, &copied, MusicalTime(8 * BEAT));
    f.run("paste a stretch", cmds);
    assert_eq!(landed.map(|r| (r.from.0, r.to.0)), Some((8 * BEAT, 10 * BEAT)));
    let lane = &f.doc().track(f.midi_track).unwrap().lanes[0];
    let now = |at: i64| lane.value_at(MusicalTime(at)).unwrap();
    assert!((now(9 * BEAT) - now(2 * BEAT)).abs() < 1e-9);

    // Filled with a wave: two points a cycle, however long the stretch.
    let wave = shapes::wave(
        Shape::Sine,
        range.from,
        range.to,
        MusicalTime(BEAT / 4),
        -12.0,
        0.0,
        1,
    );
    let cmd = points::write(f.doc(), range, wave).unwrap();
    f.run("fill", vec![cmd]);
    let lane = &f.doc().track(f.midi_track).unwrap().lanes[0];
    let inside = lane.curve.between(range.from, range.to).len();
    assert_eq!(inside, 17, "eight cycles of two, and the one that ends it");
    assert_eq!(lane.value_at(MusicalTime(BEAT + BEAT / 8)), Some(0.0));
}

#[test]
fn a_gesture_on_an_empty_selection_asks_for_nothing() {
    // The palette will offer these with nothing selected; each must resolve to
    // an empty batch rather than to a command naming nobody. `drive` skips an
    // empty batch, so this is what keeps an accidental keypress off the undo
    // stack.
    let f = Fixture::new();
    let empty = Selection::new();
    let g = notes::of(f.doc(), &empty);
    let c = clips::of(f.doc(), &empty);
    let p = points::of(f.doc(), &empty);
    assert!(g.is_empty() && c.is_empty() && p.is_empty());

    assert!(notes::transpose(&g, 12).is_empty());
    assert!(notes::reverse(&g).is_empty());
    assert!(notes::legato(&g).is_empty());
    assert!(notes::glue(&g, MusicalTime(BEAT)).is_empty());
    assert!(notes::velocity_ramp(&g, 0.0, 1.0).is_empty());
    assert!(notes::delete(&g).is_empty());
    assert_eq!(notes::span(&g), MusicalTime::ZERO);
    assert!(clips::delete(&c).is_empty());
    assert!(clips::move_by(&c, MusicalTime(BEAT)).is_empty());
    assert!(clips::copy(&c).is_empty());
    assert_eq!(
        clips::merge(&clips::runs(f.doc(), &c), &mut IdAlloc::new(), |_| 0),
        clips::Merged::default()
    );
    assert!(points::delete(&p).is_empty());
    assert!(points::move_by(&p, MusicalTime(BEAT)).0.is_empty());
}

/// The fixture's MIDI clip with another take of it, a fifth up, and a second
/// track to go to.
fn with_a_take() -> (Fixture, TrackId, ClipId) {
    use applause_model::takes::TakeCommand;
    let mut f = Fixture::new();
    let (other, stash, note, comp) = (f.ids.track(), f.ids.clip(), f.ids.note(), f.ids.comp());
    let (track, active) = (f.midi_track, f.midi_clip);
    let len = MusicalTime(4 * BEAT);
    f.run(
        "a second take",
        vec![
            TrackCommand::Add { id: other, kind: TrackKind::Midi, name: "bass".into() }.into(),
            ClipCommand::AddMidi { track, clip: stash, start: MusicalTime::ZERO, len }.into(),
            NoteCommand::Add {
                track,
                clip: stash,
                note,
                pitch: 67,
                start: MusicalTime::ZERO,
                len: MusicalTime(BEAT),
                velocity: 0.8,
            }
            .into(),
            TakeCommand::Stash { track, comp, stash, active }.into(),
        ],
    );
    f.edit.selection.add_clip(track, active);
    (f, other, stash)
}

#[test]
fn a_clip_moved_takes_its_other_takes_with_it() {
    let (mut f, other, _) = with_a_take();
    let sel = clips::of(f.doc(), &f.edit.selection);
    f.run("along", clips::move_by(&sel, MusicalTime(8 * BEAT)));
    let t = f.doc().track(f.midi_track).unwrap();
    assert_eq!((t.clips[0].start.0, t.midi_takes[0].start.0), (8 * BEAT, 8 * BEAT));

    let sel = clips::of(f.doc(), &f.edit.selection);
    let doc = f.doc().clone();
    let (cmds, landed) =
        clips::move_across(&doc, &sel, MusicalTime(BEAT), 2, &mut f.ids).expect("MIDI to MIDI");
    f.run("across", cmds);
    let from = f.doc().track(f.midi_track).unwrap();
    assert!(from.clips.is_empty() && from.midi_takes.is_empty(), "all of it is gone from here");
    let to = f.doc().track(other).unwrap();
    assert_eq!(to.clips[0].id, landed[0].1);
    assert_eq!(to.midi_takes.len(), 1, "and there with its other take");
    assert_eq!(to.midi_takes[0].start.0, 9 * BEAT);
    assert_eq!(to.midi_takes[0].notes[0].pitch, 67);
    assert!(to.clips[0].comp.is_some() && to.clips[0].comp == to.midi_takes[0].comp);
}

#[test]
fn a_clip_cut_in_two_has_takes_to_choose_on_each_side() {
    use applause_edit::ops::takes;
    let (mut f, _, stash) = with_a_take();
    let doc = f.doc().clone();
    let right = f.ids.clip();
    let cmds = takes::split(&doc, f.midi_clip, MusicalTime(2 * BEAT), right, &mut f.ids, |_| 0);
    f.run("cut", cmds);
    let t = f.doc().track(f.midi_track).unwrap();
    assert_eq!((t.clips.len(), t.midi_takes.len()), (2, 2));
    assert_ne!(t.clips[0].comp, t.clips[1].comp);

    let doc = f.doc().clone();
    let cmds = takes::choose(&doc, f.midi_track, stash, &mut f.ids, 48_000);
    f.run("the left side only", cmds);
    let t = f.doc().track(f.midi_track).unwrap();
    let mut heard: Vec<_> = t.clips.iter().map(|c| (c.start.0, c.id)).collect();
    heard.sort();
    assert_eq!(heard, [(0, stash), (2 * BEAT, right)]);
}

#[test]
fn a_track_copied_has_versions_of_its_own() {
    use applause_model::versions::{Version, VersionCommand};
    let (mut f, _, _) = with_a_take();
    let (track, one, two) = (f.midi_track, f.ids.version(), f.ids.version());
    f.run(
        "two versions",
        vec![
            VersionCommand::Begin { track, version: one, name: "Version 1".into() }.into(),
            VersionCommand::Insert {
                track,
                version: Box::new(Version::new(two, "Version 2".into())),
                index: 1,
            }
            .into(),
            VersionCommand::Select { track, version: two }.into(),
        ],
    );
    assert!(f.doc().track(track).unwrap().clips.is_empty(), "an empty timeline");
    let mut copy = f.doc().track(track).unwrap().clone();
    applause_edit::ops::tracks::renumber(&mut copy, &mut f.ids);
    let was = f.doc().track(track).unwrap();
    assert_eq!(copy.versions[0].clips.len(), 1);
    assert_eq!(copy.versions[0].midi_takes.len(), 1);
    assert_eq!(copy.versions[0].clips[0].comp, copy.versions[0].midi_takes[0].comp);
    for (a, b) in was.versions.iter().zip(&copy.versions) {
        assert_ne!(a.id, b.id);
        assert!(a.clips.iter().zip(&b.clips).all(|(a, b)| a.id != b.id && a.comp != b.comp));
    }
    assert_eq!(copy.version, Some(copy.versions[1].id), "on the same one");
}

#[test]
fn notes_nudged_against_the_start_keep_their_rhythm() {
    let f = Fixture::new();
    let mut groups: Vec<_> = notes::all_in(f.doc(), f.midi_track, f.midi_clip).into_iter().collect();
    groups[0].notes.remove(0); // the first left is a beat in
    let starts: Vec<i64> = notes::nudge(&groups, MusicalTime(-3 * BEAT))
        .iter()
        .filter_map(|c| match c {
            Command::Note(NoteCommand::Move { start, .. }) => Some(start.0),
            _ => None,
        })
        .collect();
    assert_eq!(starts, [0, BEAT, 2 * BEAT]);
}

#[test]
fn a_clip_grows_to_hold_a_note_moved_past_its_end() {
    let mut f = Fixture::new();
    let groups: Vec<_> = notes::all_in(f.doc(), f.midi_track, f.midi_clip).into_iter().collect();
    let up = notes::with_room(f.doc(), notes::transpose(&groups, 1));
    assert_eq!(up.len(), 4, "nothing that stays inside it makes it longer");
    let along = notes::with_room(f.doc(), notes::nudge(&groups, MusicalTime(2 * BEAT)));
    f.run("past the end", along);
    let c = &f.doc().track(f.midi_track).unwrap().clips[0];
    assert_eq!(c.len.0, 8 * BEAT, "to the next bar line");
}
