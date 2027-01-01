//! **Writing down what the effects for notes play**: that the song sounds as it
//! did, with the notes there to be changed.

use applause_edit_shared as _;

use applause_edit::Driver;
use applause_model::automation::{AutomationCommand, AutomationTarget};
use applause_model::clip::ClipCommand;
use applause_model::curve::Interp;
use applause_model::ids::{ClipId, LaneId, LinkId, NoteId, ProcessorId, TrackId};
use applause_model::note::{Expr, ExprPoint, NoteCommand};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot, ShaperId};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::shapers::{arpeggiator::param as arp, each::echo, SIXTEENTH};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const KEYS: TrackId = TrackId(1);
const FIRST: ClipId = ClipId(10);
const SECOND: ClipId = ClipId(11);
const FX: ProcessorId = ProcessorId(50);
const BEAT: MusicalTime = MusicalTime::BEAT;

/// A chord for a bar in each of two clips, a bar between them, with `id` before
/// the synth.
fn rig(id: ShaperId, sets: &[(u32, f64)]) -> (Driver, Session) {
    let mut s = Session::new(Config::default());
    s.edit(TempoCommand::Set { bpm: 133.0 });
    s.edit(TrackCommand::Add { id: KEYS, kind: TrackKind::Midi, name: "keys".into() });
    for (slot, id, plugin) in [
        (PluginSlot::Instrument, ProcessorId(49), BuiltinId::PolySynth),
        (PluginSlot::Fx(0), FX, BuiltinId::Shaper(id)),
    ] {
        let plugin = PluginRef::Builtin(plugin);
        s.edit(PluginCommand::Insert { track: KEYS, slot, id, plugin });
    }
    for (param, value) in sets {
        let (slot, param, value) = (PluginSlot::Fx(0), *param, *value);
        s.edit(PluginCommand::SetParam { track: KEYS, slot, param, value });
    }
    for (clip, bar) in [(FIRST, 0), (SECOND, 2)] {
        s.edit(ClipCommand::AddMidi { track: KEYS, clip, start: BEAT * (4 * bar), len: BEAT * 4 });
        for (k, pitch) in [60, 64, 67].into_iter().enumerate() {
            s.edit(NoteCommand::Add {
                track: KEYS,
                clip,
                note: NoteId(clip.0 * 10 + k as u64),
                pitch,
                start: MusicalTime::ZERO,
                len: BEAT * 4,
                velocity: 0.5 + 0.1 * k as f32,
            });
        }
    }
    let doc = s.document().clone();
    s.ids().observe(&doc);
    let mut d = Driver::new();
    d.edit.selection.select_track(KEYS);
    (d, s)
}

fn write(d: &mut Driver, s: &mut Session) {
    let done = d.run(s, "plugin.write-notes", None).unwrap();
    assert!(done.rejected().is_empty(), "{:?}", done.rejected());
}

/// Pitch, start and length in 16ths of each note of a clip.
fn notes(s: &Session, clip: ClipId) -> Vec<(u8, f64, f64)> {
    let t = s.document().track(KEYS).unwrap();
    let c = t.clips.iter().find(|c| c.id == clip).unwrap();
    let mut all: Vec<_> = (c.notes.iter())
        .map(|n| (n.pitch, n.start.beats() * 4.0, n.len.beats() * 4.0))
        .collect();
    all.sort_by(|a, b| (a.1, a.0).partial_cmp(&(b.1, b.0)).unwrap());
    all
}

fn loud(x: &[f32]) -> f32 {
    (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn an_arpeggio_is_written_where_it_was_heard() {
    let sets = [(arp::RATE, SIXTEENTH as f64), (arp::GATE, 50.0)];
    let (mut d, mut s) = rig(ShaperId::Arpeggiator, &sets);
    let before = s.bounce(MusicalTime::ZERO, BEAT * 13).0;
    let depth = s.history().depth().0;
    write(&mut d, &mut s);
    assert_eq!(s.history().depth().0, depth + 1, "one step to undo");
    for clip in [FIRST, SECOND] {
        let all = notes(&s, clip);
        assert_eq!(all.len(), 16, "{all:?}");
        for (k, (pitch, start, len)) in all.into_iter().enumerate() {
            assert_eq!(pitch, [60, 64, 67][k % 3]);
            assert!((start - k as f64).abs() < 0.01, "{start}");
            assert!((len - 0.5).abs() < 0.01, "{len}");
        }
    }
    assert!(s.document().track(KEYS).unwrap().fx[0].bypass);
    let after = s.bounce(MusicalTime::ZERO, BEAT * 13).0;
    // A key let go a sample sooner leaves the next note's waves elsewhere, so it is
    // how loud each half of a step is that is the same, and not the samples.
    for (k, (a, b)) in before.chunks(2_706).zip(after.chunks(2_706)).enumerate() {
        let (a, b) = (loud(a), loud(b));
        assert!((a - b).abs() < 0.02, "{a} and {b} in half step {k}");
    }
    s.undo();
    assert_eq!(notes(&s, FIRST).len(), 3);
    assert!(!s.document().track(KEYS).unwrap().fx[0].bypass);
}

/// What comes after the clip is in it all the same, and the clip is longer, but not
/// over the next one.
#[test]
fn repeats_are_written_past_the_end_of_the_clip() {
    let (mut d, mut s) = rig(ShaperId::NoteEcho, &[(echo::RATE, 1.0), (echo::TIMES, 3.0)]);
    write(&mut d, &mut s);
    let t = s.document().track(KEYS).unwrap();
    let clip = |id| t.clips.iter().find(|c| c.id == id).unwrap();
    assert!(clip(FIRST).len > BEAT * 4 && clip(FIRST).len <= BEAT * 8);
    assert!(clip(SECOND).len > BEAT * 4);
    assert!(notes(&s, SECOND).len() > 3);
}

/// An arpeggio that is held goes on to the end of the song and no further.
#[test]
fn one_that_is_held_fills_the_gap_and_stops_with_the_song() {
    let (mut d, mut s) = rig(ShaperId::Arpeggiator, &[(arp::HOLD, 1.0)]);
    write(&mut d, &mut s);
    let t = s.document().track(KEYS).unwrap();
    assert_eq!(t.clips.iter().map(|c| c.len).collect::<Vec<_>>(), [BEAT * 8 - MusicalTime(192), BEAT * 4]);
}

/// Linked clips come apart, a muted note stays, and what is written on a note
/// stays on it.
#[test]
fn a_bend_stays_on_its_note() {
    let (mut d, mut s) = rig(ShaperId::Velocity, &[]);
    let (track, note) = (KEYS, NoteId(100));
    let bend = vec![ExprPoint::new(MusicalTime::ZERO, 0.0), ExprPoint::new(BEAT, 2.0)];
    s.edit(NoteCommand::SetExpression {
        track,
        clip: FIRST,
        note,
        which: Expr::Pitch,
        points: bend.clone(),
    });
    s.edit(NoteCommand::SetMuted { track, clip: FIRST, note: NoteId(101), muted: true });
    s.edit(ClipCommand::SetLink { track, clip: FIRST, link: Some(LinkId(500)) });
    write(&mut d, &mut s);
    let t = s.document().track(KEYS).unwrap();
    assert!(t.clips.iter().all(|c| c.link.is_none()));
    let c = &t.clips[0];
    assert_eq!(c.notes.len(), 3);
    assert!(c.notes.iter().any(|n| n.id == NoteId(101)), "the muted one is as it was");
    assert_eq!(c.notes.iter().find(|n| n.pitch == 60).unwrap().expression.pitch, bend);
}

/// A knob with a lane is written as it moved.
#[test]
fn a_lane_on_the_effect_is_followed() {
    let (mut d, mut s) = rig(ShaperId::Arpeggiator, &[(arp::RATE, SIXTEENTH as f64)]);
    let (track, lane) = (KEYS, LaneId(70));
    s.edit(AutomationCommand::AddLane {
        track,
        lane,
        target: AutomationTarget::PluginParam { processor: FX, param: arp::RATE },
        default: 0.0,
        scale: Some(applause_model::automation::Scale::new(0.0, 13.0)),
    });
    for (at, value) in [(0, SIXTEENTH as f64), (2, 3.0)] {
        let (at, interp) = (BEAT * at, Interp::Hold);
        s.edit(AutomationCommand::SetPoint { track, lane, at, value, interp, tension: 0.0 });
    }
    write(&mut d, &mut s);
    assert_eq!(notes(&s, FIRST).len(), 8 + 2, "sixteenths, then quarters");
}

#[test]
fn with_nothing_to_write_it_is_not_offered() {
    let (mut d, mut s) = rig(ShaperId::Velocity, &[]);
    write(&mut d, &mut s);
    let again = d.run(&mut s, "plugin.write-notes", None);
    assert!(again.is_none_or(|d| !d.rejected().is_empty() || d.events.is_empty()));
}
