//! **What a track does over time**, found out beside everything else: where it is
//! loud, whatever its fader says, without the project or the playhead knowing.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::clip::ClipCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransientCommand;
use applause_model::Command;
use applause_plugin::BuiltinId;
use applause_session::{Listen, Overheard, Session};
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime::BEAT;

/// Two tracks: one plays an A on the third beat, and one a long E from the top.
fn song() -> Session {
    let mut s = Session::new(Config::default());
    for (track, pitch, start, len) in [(1, 57, BEAT * 2, BEAT), (2, 40, MusicalTime::ZERO, BEAT * 8)] {
        let (id, clip) = (TrackId(track), ClipId(10 * track));
        s.edit_all([
            Command::from(TrackCommand::Add {
                id,
                kind: TrackKind::Midi,
                name: format!("part {track}"),
            }),
            PluginCommand::Insert {
                track: id,
                slot: PluginSlot::Instrument,
                id: ProcessorId(track),
                plugin: PluginRef::Builtin(BuiltinId::PolySynth),
            }
            .into(),
            ClipCommand::AddMidi {
                track: id,
                clip,
                start: MusicalTime::ZERO,
                len: BEAT * 8,
            }
            .into(),
            NoteCommand::Add {
                track: id,
                clip,
                note: NoteId(100 * track),
                pitch,
                start,
                len,
                velocity: 0.8,
            }
            .into(),
        ]);
    }
    s
}

fn hear(s: &mut Session, to: Option<TrackId>, from: MusicalTime, until: MusicalTime) -> Overheard {
    s.begin_hearing(Listen { to, from, until }).unwrap();
    s.finish_hearing().unwrap().unwrap()
}

/// How loud it is `beat` beats after the beginning, at two beats a second.
fn loud(h: &Overheard, beat: f64) -> f32 {
    h.traces.loud[0][(beat * 0.5 / h.traces.hop) as usize]
}

#[test]
fn a_track_is_heard_by_itself_where_it_plays_and_nothing_else_is_different() {
    let mut s = song();
    s.transport(TransientCommand::Locate { at: BEAT });
    let (l, r) = s.bounce(MusicalTime::ZERO, BEAT * 8);
    let (doc, revision) = (s.document().clone(), s.revision());
    let h = hear(&mut s, Some(TrackId(1)), MusicalTime::ZERO, BEAT * 8);
    assert_eq!(h.traces.len(), 800);
    assert!(loud(&h, 1.5) < -80.0, "{}", loud(&h, 1.5));
    assert!(loud(&h, 2.5) > -40.0, "{}", loud(&h, 2.5));
    let note = 69.0 + 12.0 * (h.traces.pitch[250] / 440.0).log2();
    assert!((note - 57.0).abs() < 0.5, "{note}");
    // To the reading: it begins on the third beat.
    let begins = h.traces.loud[0].iter().position(|l| *l > -50.0).unwrap();
    assert!((198..204).contains(&begins), "{begins}");

    assert_eq!((s.document(), s.revision()), (&doc, revision));
    assert_eq!(s.transient().playhead, BEAT);
    assert!(s.bounce(MusicalTime::ZERO, BEAT * 8) == (l, r), "it is played as it was");
}

#[test]
fn a_track_that_is_muted_and_turned_down_is_heard_all_the_same() {
    let mut s = song();
    let id = TrackId(1);
    let was = hear(&mut s, Some(id), MusicalTime::ZERO, BEAT * 4);
    s.edit_all([
        Command::from(TrackCommand::SetGain { id, db: -30.0 }),
        TrackCommand::SetMute { id, mute: true }.into(),
        TrackCommand::SetSolo { id: TrackId(2), solo: true }.into(),
    ]);
    let is = hear(&mut s, Some(id), MusicalTime::ZERO, BEAT * 4);
    assert_eq!(is.traces, was.traces);
    // The mix is what is heard.
    let mix = hear(&mut s, None, MusicalTime::ZERO, BEAT * 4);
    let bass = hear(&mut s, Some(TrackId(2)), MusicalTime::ZERO, BEAT * 4);
    assert!((loud(&mix, 2.5) - loud(&bass, 2.5)).abs() < 4.0);
}

#[test]
fn from_the_middle_a_note_that_began_a_little_earlier_is_there() {
    let mut s = song();
    let all = hear(&mut s, Some(TrackId(2)), MusicalTime::ZERO, BEAT * 8);
    let part = hear(&mut s, Some(TrackId(2)), BEAT * 3, BEAT * 5);
    assert_eq!(part.traces.len(), 200);
    let (a, b) = (loud(&all, 3.5), loud(&part, 0.5));
    assert!((a - b).abs() < 1.0, "{a} {b}");
}

#[test]
fn whoever_needs_the_engine_gets_it_and_nothing_comes_of_the_listening() {
    let mut s = song();
    let long = Listen {
        to: Some(TrackId(1)),
        from: MusicalTime::ZERO,
        until: BEAT * 20_000,
    };
    s.begin_hearing(long).unwrap();
    assert!(s.hearing().is_some());
    let began = std::time::Instant::now();
    s.transport(TransientCommand::Play);
    assert!(began.elapsed().as_secs_f32() < 2.0);
    assert_eq!(s.hearing(), None);
    assert!(s.take_heard().is_none());
    // And not while it plays.
    assert!(s.begin_hearing(long).is_err());
    s.transport(TransientCommand::Stop);
    // An edit is as good a reason.
    s.begin_hearing(long).unwrap();
    s.edit(TrackCommand::SetPan { id: TrackId(1), pan: 0.5 });
    assert_eq!(s.hearing(), None);
    let gone = Listen { to: Some(TrackId(9)), ..long };
    assert!(s.begin_hearing(gone).is_err());
}
