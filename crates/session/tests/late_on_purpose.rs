//! **The limiter looks ahead, so it is late, and a song is not.** Under its
//! ceiling it changes nothing: a song with it on one of two tracks is the song
//! without it, to the bit: the other track is made to wait for it, and what
//! that makes the whole song late by is not in the file.

use applause_session_shared as _;

use std::path::PathBuf;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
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
fn song(limited: bool) -> Session {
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
    s
}

fn bounced(limited: bool) -> [Vec<f32>; 2] {
    let (l, r) = song(limited).bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4);
    [l, r]
}

fn same(a: &[Vec<f32>], b: &[Vec<f32>]) {
    let peak = a[0].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.05, "there is something to hear: {peak}");
    for (a, b) in a.iter().zip(b) {
        assert_eq!(a.len(), b.len());
        let off = a.iter().zip(b).position(|(a, b)| a != b);
        assert_eq!(off, None, "not the same from this sample on");
    }
}

#[test]
fn a_limiter_on_one_track_makes_neither_it_nor_the_song_late() {
    same(&bounced(false), &bounced(true));
}

/// A bus is later than what goes to it, and none of it may show.
#[test]
fn stems_begin_with_the_song_too() {
    let stems = |limited: bool| -> Vec<Vec<f32>> {
        let mut s = song(limited);
        s.edit_all([
            Command::from(TrackCommand::Add {
                id: TrackId(3),
                kind: TrackKind::Bus,
                name: "both".into(),
            }),
            RoutingCommand::SetRoute {
                id: TrackId(1),
                route: Route::Track(TrackId(3)),
            }
            .into(),
        ]);
        if limited {
            s.edit(insert(3, PluginSlot::Fx(0), 4, BuiltinId::Limiter));
        }
        let dir = tempfile::tempdir().unwrap();
        let end = MusicalTime::BEAT * 4;
        let files = s.export_stems(dir.path(), MusicalTime::ZERO, end).unwrap();
        let read = |p: &PathBuf| applause_audio_file::read_channels(p).unwrap().0;
        files.iter().flat_map(read).collect()
    };
    let (plain, limited) = (stems(false), stems(true));
    assert_eq!(plain.len(), 6);
    same(&plain, &limited);
}
