//! **What an edit copies**: what it is about, and nothing else.
//!
//! Every edit leaves the song as it was on the undo stack. These hold that the
//! two have the rest of it in common, handle for handle: a song of a quarter of
//! a million notes cannot be copied sixty times a second.

use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::curve::Interp;
use applause_model::document::{Command, Document, Event};
use applause_model::ids::{ClipId, LaneId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{History, List};
use applause_plugin::BuiltinId;
use applause_time::MusicalTime;

const B: MusicalTime = MusicalTime::BEAT;

/// Three tracks: each with three clips of notes, three of audio and two lanes.
fn song() -> History {
    let mut doc = Document::default();
    let mut run = |cmd: Command| {
        let events = doc.apply(cmd);
        assert!(!events.iter().any(Event::is_rejection), "{events:?}");
    };
    for t in 1..=3 {
        let track = TrackId(t);
        let (kind, name) = (TrackKind::Midi, format!("t{t}"));
        run(TrackCommand::Add {
            id: track,
            kind,
            name,
        }
        .into());
        let (slot, id) = (PluginSlot::Instrument, ProcessorId(t));
        let plugin = PluginRef::Builtin(BuiltinId::PolySynth);
        run(PluginCommand::Insert {
            track,
            slot,
            id,
            plugin,
        }
        .into());
        for c in 0..3 {
            let (clip, start) = (ClipId(t * 100 + c), B * 4 * c as i64);
            run(ClipCommand::AddMidi {
                track,
                clip,
                start,
                len: B * 4,
            }
            .into());
            for n in 0..4 {
                run(NoteCommand::Add {
                    track,
                    clip,
                    note: NoteId(t * 1000 + c * 10 + n),
                    pitch: 60 + n as u8,
                    start: B * n as i64,
                    len: B,
                    velocity: 0.8,
                }
                .into());
            }
            run(ClipCommand::AddAudio {
                track,
                clip: ClipId(t * 100 + 50 + c),
                source: AudioSource::Take(c),
                start,
                len: B * 4,
                offset_samples: 0,
            }
            .into());
        }
        let lanes = [AutomationTarget::TrackGain, AutomationTarget::TrackPan];
        for (l, target) in lanes.into_iter().enumerate() {
            let lane = LaneId(t * 10 + l as u64);
            let (default, scale) = (0.0, None);
            run(AutomationCommand::AddLane {
                track,
                lane,
                target,
                default,
                scale,
            }
            .into());
            run(point(track, lane, 0.0));
        }
    }
    History::new(doc)
}

fn point(track: TrackId, lane: LaneId, value: f64) -> Command {
    let (at, interp, tension) = (B, Interp::Linear, 0.0);
    AutomationCommand::SetPoint {
        track,
        lane,
        at,
        value,
        interp,
        tension,
    }
    .into()
}

/// Which places of the two lists do not have the very same item.
fn apart<T>(a: &List<T>, b: &List<T>) -> Vec<usize> {
    assert_eq!(a.len(), b.len());
    (0..a.len()).filter(|&i| !a.same_at(i, b, i)).collect()
}

/// Do `cmd` to the second track and undo it. Says which of its clips, its
/// recordings and its lanes were copied; the other tracks must not have been.
fn copied(cmd: impl Into<Command>) -> [Vec<usize>; 3] {
    let mut h = song();
    let was = h.document().clone();
    let events = h.edit(cmd);
    assert!(!events.iter().any(Event::is_rejection), "{events:?}");
    let now = h.document();
    assert_eq!(apart(&was.tracks, &now.tracks), [1]);
    let (a, b) = (&was.tracks[1], &now.tracks[1]);
    let out = [
        apart(&a.clips, &b.clips),
        apart(&a.audio_clips, &b.audio_clips),
        apart(&a.lanes, &b.lanes),
    ];
    // And to go back is to have what was there.
    h.undo();
    assert!(h.document().tracks.same(&was.tracks));
    out
}

#[test]
fn a_fader_copies_nothing_of_what_the_track_plays() {
    let id = TrackId(2);
    let none: [Vec<usize>; 3] = Default::default();
    assert_eq!(copied(TrackCommand::SetGain { id, db: -3.0 }), none);
    assert_eq!(copied(TrackCommand::SetMute { id, mute: true }), none);
    let (track, slot) = (id, PluginSlot::Instrument);
    let turn = PluginCommand::SetParam {
        track,
        slot,
        param: 1,
        value: 0.5,
    };
    assert_eq!(copied(turn), none);
}

#[test]
fn an_edit_of_a_clip_a_note_or_a_point_copies_that_one() {
    let track = TrackId(2);
    let (clip, note) = (ClipId(201), NoteId(2012));
    let louder = NoteCommand::SetVelocity {
        track,
        clip,
        note,
        velocity: 0.3,
    };
    assert_eq!(copied(louder), [vec![1], vec![], vec![]]);
    let moved = |clip, start| ClipCommand::Move { track, clip, start };
    assert_eq!(copied(moved(clip, B * 9)), [vec![1], vec![], vec![]]);
    assert_eq!(copied(moved(ClipId(252), B * 9)), [vec![], vec![2], vec![]]);
    assert_eq!(
        copied(point(track, LaneId(20), 0.5)),
        [vec![], vec![], vec![0]]
    );
}

#[test]
fn a_drag_copies_the_track_once_and_not_with_every_step() {
    let mut h = song();
    let gain = |db| TrackCommand::SetGain { id: TrackId(2), db }.into();
    h.edit(gain(-1.0));
    let first: *const _ = &h.document().tracks[1];
    for i in 0..50 {
        h.edit_all_continuing([gain(-1.0 - i as f32)]);
    }
    assert!(std::ptr::eq(first, &h.document().tracks[1]));
    assert_eq!(h.depth(), (1, 0));
}

#[test]
fn a_song_that_is_put_in_another_order_or_grows_keeps_its_tracks() {
    let mut h = song();
    let was = h.document().clone();
    h.edit(TrackCommand::Reorder {
        id: TrackId(1),
        to: 2,
    });
    let (id, kind, name) = (TrackId(9), TrackKind::Bus, "bus".into());
    h.edit(TrackCommand::Add { id, kind, name });
    let now = &h.document().tracks;
    for (at, from) in [(0, 1), (1, 2), (2, 0)] {
        assert!(now.same_at(at, &was.tracks, from), "{at}");
    }
}

#[test]
fn what_is_shared_is_told_apart_from_what_is_changed() {
    // An undo says what is different by comparing the two. What they share is
    // passed over, and what they do not is not.
    let mut h = song();
    let (track, clip, note) = (TrackId(2), ClipId(201), NoteId(2012));
    h.edit_all([
        TrackCommand::SetGain {
            id: TrackId(3),
            db: -3.0,
        }
        .into(),
        NoteCommand::SetVelocity {
            track,
            clip,
            note,
            velocity: 0.3,
        }
        .into(),
    ]);
    let mut folded = h.document().clone();
    let events = h.undo();
    assert_eq!(events.len(), 2, "{events:?}");
    events.iter().for_each(|e| folded.fold(e));
    assert_eq!(&folded, h.document());
}
