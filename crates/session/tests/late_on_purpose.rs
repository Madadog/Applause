//! **The limiter looks ahead, so it is late, and a song is not.** Under its
//! ceiling it changes nothing: a song with it on one of two tracks is the song
//! without it, to the bit, if the other track is made to wait for it.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_plugin::BuiltinId;
use applause_session::Session;
use applause_time::MusicalTime;

fn insert(track: u64, slot: PluginSlot, id: u64, plugin: BuiltinId) -> Command {
    PluginCommand::Insert {
        track: TrackId(track),
        slot,
        id: ProcessorId(id),
        plugin: PluginRef::Builtin(plugin),
    }
    .into()
}

/// Two synths that play the same notes, the first with a limiter if `limited`.
fn song(limited: bool) -> [Vec<f32>; 2] {
    let mut s = Session::new(Config::default());
    for track in [1, 2] {
        let (id, clip) = (TrackId(track), ClipId(10 * track));
        s.edit_all([
            Command::from(TrackCommand::Add {
                id,
                kind: TrackKind::Midi,
                name: "synth".into(),
            }),
            insert(track, PluginSlot::Instrument, track, BuiltinId::PolySynth),
            ClipCommand::AddMidi {
                track: id,
                clip,
                start: MusicalTime::ZERO,
                len: MusicalTime::BEAT * 4,
            }
            .into(),
        ]);
        for k in 0..4i64 {
            s.edit(NoteCommand::Add {
                track: id,
                clip,
                note: NoteId(100 * track + k as u64),
                pitch: 48 + 5 * k as u8,
                start: MusicalTime::BEAT * k,
                len: MusicalTime::BEAT,
                velocity: 0.5,
            });
        }
    }
    if limited {
        s.edit(insert(1, PluginSlot::Fx(0), 3, BuiltinId::Limiter));
    }
    let (l, r) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4);
    [l, r]
}

#[test]
fn a_limiter_on_one_track_does_not_make_it_late_against_the_other() {
    let (plain, limited) = (song(false), song(true));
    let peak = plain[0].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.05, "there is something to hear: {peak}");
    // A bounce is late as a whole by what the slowest way through it is. That
    // is taken off here, wherever it is taken off some day.
    let starts = |x: &[f32]| x.iter().position(|x| *x != 0.0).unwrap();
    let late = starts(&limited[0]) - starts(&plain[0]);
    for (a, b) in plain.iter().zip(&limited) {
        let b = &b[late..];
        let off = a.iter().zip(b).position(|(a, b)| a != b);
        assert_eq!(off, None, "not the same from this sample on");
    }
}
