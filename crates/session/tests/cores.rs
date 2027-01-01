//! **Several processor cores, as a session has them**: a song sounds the same to the last
//! bit, a device opened after they were asked for has them too, and how much they gain.

use applause_session_shared as _;

use std::time::Instant;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::Session;
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime::BEAT;

fn insert(track: u64, slot: PluginSlot, id: u64, plugin: BuiltinId) -> Command {
    let plugin = PluginRef::Builtin(plugin);
    PluginCommand::Insert { track: TrackId(track), slot, id: ProcessorId(id), plugin }.into()
}

/// So many synths with four effects each, in groups of eight on a bus that has two.
fn song(tracks: u64, beats: i64) -> Session {
    use BuiltinId::*;
    let mut s = Session::new(Config { max_block: 256, ..Config::default() });
    let busses = tracks.div_ceil(8);
    for bus in 1..=busses {
        let id = TrackId(1000 + bus);
        s.edit_all([
            Command::from(TrackCommand::Add { id, kind: TrackKind::Bus, name: "bus".into() }),
            insert(id.0, PluginSlot::Fx(0), 5000 + bus * 10, Compressor),
            insert(id.0, PluginSlot::Fx(1), 5001 + bus * 10, Reverb),
        ]);
    }
    for track in 1..=tracks {
        let (id, clip) = (TrackId(track), ClipId(10 * track));
        let synth = [PolySynth, Wavetable, Fm][track as usize % 3];
        let to = Route::Track(TrackId(1001 + (track - 1) / 8));
        s.edit_all([
            Command::from(TrackCommand::Add { id, kind: TrackKind::Midi, name: "t".into() }),
            insert(track, PluginSlot::Instrument, track * 10, synth),
            insert(track, PluginSlot::Fx(0), track * 10 + 1, Eq),
            insert(track, PluginSlot::Fx(1), track * 10 + 2, Compressor),
            insert(track, PluginSlot::Fx(2), track * 10 + 3, Chorus),
            insert(track, PluginSlot::Fx(3), track * 10 + 4, Delay),
            RoutingCommand::SetRoute { id, route: to }.into(),
            ClipCommand::AddMidi { track: id, clip, start: MusicalTime::ZERO, len: BEAT * beats }
                .into(),
        ]);
        for k in 0..beats as u64 * 4 {
            s.edit(NoteCommand::Add {
                track: id,
                clip,
                note: NoteId(10_000 * track + k),
                pitch: 40 + (k * 7 % 24 + track) as u8,
                start: BEAT * (k as i64 / 4),
                len: BEAT,
                velocity: 0.5,
            });
        }
    }
    s
}

#[test]
fn a_song_is_the_same_to_the_last_bit() {
    let heard = |cores: usize| {
        let mut s = song(9, 2);
        s.use_cores(Some(cores));
        assert_eq!(s.cores_used(), cores);
        s.bounce(MusicalTime::ZERO, BEAT * 2)
    };
    let (one, many) = (heard(1), heard(4));
    assert!(one.0.iter().any(|x| x.abs() > 0.05));
    assert_eq!(one.0.iter().zip(&many.0).position(|(a, b)| a != b), None);
    assert!(one == many);
}

#[test]
fn a_device_that_is_opened_later_has_as_many() {
    let mut s = song(4, 1);
    s.use_cores(Some(3));
    let cfg = Config { sample_rate: 44_100.0, max_block: 128, ..Config::default() };
    let (mut player, _) = s.open_device_by_hand(cfg);
    assert_eq!(s.cores_used(), 3);
    s.transport(TransientCommand::Play);
    let mut out = [0.0f32; 256];
    let mut peak = 0.0f32;
    for _ in 0..40 {
        player.play(&mut out, 2, 44_100.0);
        peak = out.iter().fold(peak, |p, x| p.max(x.abs()));
    }
    assert!(peak > 0.01, "{peak}");
    s.use_cores(None);
    assert_eq!(s.cores_used(), applause_session::suitable_cores());
}

/// `cargo test --release -p applause-session --test cores -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn how_much_they_gain() {
    for tracks in [4, 24, 48] {
        for cores in 1..=applause_session::cores() {
            let mut s = song(tracks, 16);
            s.use_cores(Some(cores));
            s.transport(TransientCommand::Play);
            let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
            let mut took = Vec::new();
            for _ in 0..700 {
                let since = Instant::now();
                s.render(&mut l, &mut r);
                let one = since.elapsed();
                took.push(one.as_secs_f64() * 48_000.0 / 256.0 * 100.0);
                // As a sound card does: the others go to sleep in between.
                let block = std::time::Duration::from_micros(2_000);
                std::thread::sleep(block.saturating_sub(one));
            }
            took.drain(..100);
            took.sort_by(f64::total_cmp);
            let mean = took.iter().sum::<f64>() / took.len() as f64;
            let late = took[took.len() * 99 / 100];
            s.transport(TransientCommand::Stop);
            let since = Instant::now();
            s.bounce(MusicalTime::ZERO, BEAT * 16);
            let whole = since.elapsed().as_secs_f64();
            println!(
                "{tracks:3} tracks, {cores} cores: {mean:5.1} % of the time, {late:5.1} % at the \
                 99th; a file of 8 s in {whole:.2} s"
            );
        }
    }
}
