//! **The selection stays legal, whatever happens to the document.**
//!
//! The class of bug this exists to end: a delete somewhere leaves an id behind
//! in a selection, the next action resolves that id to nothing, and the
//! command it would have issued silently isn't. No crash, no message — the key
//! just stops working until you click somewhere else.
//!
//! So rather than testing "delete a track, check the clips went", this drives a
//! pseudo-random walk over the whole command surface — adds, removes, undo,
//! redo, and a project reopen — selecting whatever it can see as it goes, and
//! asserts after every single step that the selection names nothing the
//! document does not have. The walk is seeded, so a failure is reproducible
//! from the printed seed.

use applause_edit_shared as _;

use applause_edit::{EditState, Focus, PianoTarget};
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::document::Document;
use applause_model::history::History;
use applause_model::ids::IdAlloc;
use applause_model::marker::MarkerCommand;
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime(1920);

/// A deliberately tiny PRNG: reproducible, no dependency, and the seed is the
/// whole state so a failure prints as one number.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*, which is plenty for choosing between twenty branches.
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// One in `n`.
    fn chance(&mut self, n: u64) -> bool {
        self.next().is_multiple_of(n)
    }

    fn beats(&mut self, n: i64) -> MusicalTime {
        BEAT * (self.next() % n as u64) as i64
    }
}

/// Everything the walk can point at, gathered fresh from the document each step
/// — deliberately, so the walk can only ever select things that exist and any
/// dangling id found afterwards was left by a *removal*.
struct Visible {
    tracks: Vec<applause_model::ids::TrackId>,
    midi: Vec<(applause_model::ids::TrackId, applause_model::ids::ClipId)>,
    audio: Vec<(applause_model::ids::TrackId, applause_model::ids::ClipId)>,
    notes: Vec<(applause_model::ids::ClipId, applause_model::ids::NoteId)>,
    lanes: Vec<(applause_model::ids::TrackId, applause_model::ids::LaneId)>,
    points: Vec<(
        applause_model::ids::TrackId,
        applause_model::ids::LaneId,
        MusicalTime,
    )>,
    markers: Vec<applause_model::ids::MarkerId>,
}

fn visible(doc: &Document) -> Visible {
    let mut v = Visible {
        tracks: vec![],
        midi: vec![],
        audio: vec![],
        notes: vec![],
        lanes: vec![],
        points: vec![],
        markers: doc.markers.iter().map(|m| m.id).collect(),
    };
    for t in &doc.tracks {
        v.tracks.push(t.id);
        for c in &t.clips {
            v.midi.push((t.id, c.id));
            for n in &c.notes {
                v.notes.push((c.id, n.id));
            }
        }
        for c in &t.audio_clips {
            v.audio.push((t.id, c.id));
        }
        for l in &t.lanes {
            v.lanes.push((t.id, l.id));
            for p in l.curve.points() {
                v.points.push((t.id, l.id, p.at));
            }
        }
    }
    v
}

/// One step: either change the document or move the cursor. Both, in the same
/// walk, because the interesting failures are the interleavings.
fn step(rng: &mut Rng, history: &mut History, ids: &mut IdAlloc, edit: &mut EditState) {
    let v = visible(history.document());

    match rng.below(18) {
        // ---- grow ------------------------------------------------------
        0 => {
            let id = ids.track();
            let kind = [TrackKind::Midi, TrackKind::Audio, TrackKind::Bus][rng.below(3)];
            history.edit(TrackCommand::Add {
                id,
                kind,
                name: format!("track {id}"),
            });
        }
        1 if !v.tracks.is_empty() => {
            let track = v.tracks[rng.below(v.tracks.len())];
            let start = rng.beats(8);
            history.edit(ClipCommand::AddMidi {
                track,
                clip: ids.clip(),
                start,
                len: BEAT * 2,
            });
        }
        2 if !v.tracks.is_empty() => {
            let track = v.tracks[rng.below(v.tracks.len())];
            history.edit(ClipCommand::AddAudio {
                track,
                clip: ids.clip(),
                source: AudioSource::Take(rng.next() % 4),
                start: rng.beats(8),
                len: BEAT * 2,
                offset_samples: 0,
            });
        }
        3 if !v.midi.is_empty() => {
            let (track, clip) = v.midi[rng.below(v.midi.len())];
            history.edit(NoteCommand::Add {
                track,
                clip,
                note: ids.note(),
                pitch: (rng.next() % 128) as u8,
                start: MusicalTime((rng.next() % 3840) as i64),
                len: MusicalTime(480),
                velocity: 0.8,
            });
        }
        4 if !v.tracks.is_empty() => {
            let track = v.tracks[rng.below(v.tracks.len())];
            history.edit(AutomationCommand::AddLane {
                track,
                lane: ids.lane(),
                target: AutomationTarget::TrackGain,
                default: 0.0,
                scale: None,
            });
        }
        5 | 6 if !v.lanes.is_empty() => {
            let (track, lane) = v.lanes[rng.below(v.lanes.len())];
            history.edit(AutomationCommand::SetPoint {
                track,
                lane,
                at: MusicalTime((rng.next() % 3840) as i64) + rng.beats(8),
                value: 0.5,
                interp: Interp::Linear,
                tension: 0.0,
            });
        }
        7 => {
            history.edit(MarkerCommand::Add {
                id: ids.marker(),
                at: rng.beats(16),
                name: "m".into(),
            });
        }

        // ---- shrink ----------------------------------------------------
        8 if !v.tracks.is_empty() => {
            let id = v.tracks[rng.below(v.tracks.len())];
            history.edit(TrackCommand::Remove { id });
        }
        9 if !v.midi.is_empty() => {
            let (track, clip) = v.midi[rng.below(v.midi.len())];
            history.edit(ClipCommand::Remove { track, clip });
        }
        10 if !v.audio.is_empty() => {
            let (track, clip) = v.audio[rng.below(v.audio.len())];
            history.edit(ClipCommand::Remove { track, clip });
        }
        11 if !v.notes.is_empty() => {
            let (clip, note) = v.notes[rng.below(v.notes.len())];
            let track = v
                .midi
                .iter()
                .find(|(_, c)| *c == clip)
                .map(|(t, _)| *t)
                .unwrap();
            history.edit(NoteCommand::Remove { track, clip, note });
        }
        12 if !v.lanes.is_empty() => {
            let (track, lane) = v.lanes[rng.below(v.lanes.len())];
            history.edit(AutomationCommand::RemoveLane { track, lane });
        }
        13 if !v.points.is_empty() => {
            let (track, lane, at) = v.points[rng.below(v.points.len())];
            // One point, or every point from it on: a stretch cleared.
            match rng.chance(2) {
                true => history.edit(AutomationCommand::RemovePoint { track, lane, at }),
                false => history.edit(AutomationCommand::Replace {
                    track,
                    lane,
                    from: at,
                    to: at + BEAT * 4,
                    points: Vec::new(),
                }),
            };
        }
        14 if !v.markers.is_empty() => {
            let id = v.markers[rng.below(v.markers.len())];
            history.edit(MarkerCommand::Remove { id });
        }

        // ---- time travel -----------------------------------------------
        15 => {
            history.undo();
        }
        16 => {
            history.redo();
        }
        // A reopen: the document is replaced wholesale by one that shares no
        // ids with it. Nothing about the selection is "removed" — it is simply
        // no longer about this document, which is the case a delete-event
        // subscriber cannot see at all.
        17 if rng.chance(6) => {
            history.open(Document::default());
        }
        _ => {}
    }

    // ---- move the cursor -------------------------------------------------
    let v = visible(history.document());
    if !v.tracks.is_empty() && rng.chance(2) {
        edit.selection
            .add_track(v.tracks[rng.below(v.tracks.len())]);
    }
    for list in [&v.midi, &v.audio] {
        if !list.is_empty() && rng.chance(2) {
            let (track, clip) = list[rng.below(list.len())];
            edit.selection.add_clip(track, clip);
        }
    }
    if !v.notes.is_empty() && rng.chance(2) {
        let (clip, note) = v.notes[rng.below(v.notes.len())];
        edit.selection.add_note(clip, note);
    }
    if !v.points.is_empty() && rng.chance(2) {
        let (track, lane, at) = v.points[rng.below(v.points.len())];
        edit.selection.add_point(lane, at);
        if rng.chance(2) {
            let range = applause_edit::LaneRange::new(track, lane, at, at + BEAT);
            edit.selection.set_range(Some(range));
        }
    }
    if !v.markers.is_empty() && rng.chance(2) {
        edit.selection
            .toggle_marker(v.markers[rng.below(v.markers.len())]);
    }
    if !v.midi.is_empty() && rng.chance(3) {
        let (track, clip) = v.midi[rng.below(v.midi.len())];
        edit.focus = Focus::Piano(PianoTarget { track, clip });
    }
}

#[test]
fn a_random_walk_never_leaves_the_selection_naming_something_gone() {
    for seed in 1..=64u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut history = History::new(Document::default());
        let mut ids = IdAlloc::new();
        let mut edit = EditState::new();

        for n in 0..400 {
            step(&mut rng, &mut history, &mut ids, &mut edit);
            edit.prune(history.document());

            let bad = edit.selection.dangling(history.document());
            assert!(
                bad.is_empty(),
                "seed {seed}, step {n}: selection still names {bad:?}\n\
                 (rerun with `Rng({})` to reproduce)",
                rng.0
            );
            if let Focus::Piano(t) = edit.focus {
                let alive = history
                    .document()
                    .track(t.track)
                    .is_some_and(|track| track.clips.iter().any(|c| c.id == t.clip));
                assert!(
                    alive,
                    "seed {seed}, step {n}: the piano roll is editing a gone clip"
                );
            }
        }
    }
}

#[test]
fn pruning_twice_is_pruning_once() {
    // Idempotence is what makes "call it after every change" safe advice: a
    // frontend that prunes on both the event stream and the frame tick must not
    // lose more the second time.
    for seed in 1..=8u64 {
        let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let mut history = History::new(Document::default());
        let mut ids = IdAlloc::new();
        let mut edit = EditState::new();

        for _ in 0..200 {
            step(&mut rng, &mut history, &mut ids, &mut edit);
            edit.prune(history.document());
            let settled = edit.clone();
            assert!(
                !edit.prune(history.document()),
                "seed {seed}: a second prune changed something"
            );
            assert_eq!(edit, settled);
        }
    }
}

#[test]
fn the_walk_actually_selects_things() {
    // A property test that holds because nothing ever happens is the classic
    // way to ship a green suite that checks nothing. This pins that the walk
    // above reaches a populated selection of every kind.
    let mut rng = Rng(0x5EED);
    let mut history = History::new(Document::default());
    let mut ids = IdAlloc::new();
    let mut edit = EditState::new();
    let (mut tracks, mut clips, mut notes, mut points, mut markers, mut piano) = (0, 0, 0, 0, 0, 0);

    for _ in 0..2_000 {
        step(&mut rng, &mut history, &mut ids, &mut edit);
        edit.prune(history.document());
        tracks = tracks.max(edit.selection.tracks().len());
        clips = clips.max(edit.selection.clips().len());
        notes = notes.max(edit.selection.note_count());
        points = points.max(edit.selection.point_count());
        markers = markers.max(edit.selection.markers().len());
        piano += usize::from(matches!(edit.focus, Focus::Piano(_)));
    }

    assert!(tracks >= 2, "the walk selected {tracks} tracks at most");
    assert!(clips >= 2, "the walk selected {clips} clips at most");
    assert!(notes >= 2, "the walk selected {notes} notes at most");
    assert!(
        points >= 2,
        "the walk selected {points} automation points at most"
    );
    assert!(markers >= 2, "the walk selected {markers} markers at most");
    assert!(
        piano >= 100,
        "the piano roll held focus on only {piano} steps"
    );
}
