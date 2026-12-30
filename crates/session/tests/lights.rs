//! **Which keys are down, and how loud a plugin is**: what a plugin's window is
//! told, across everything a session does underneath it.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::{Audition, Gauge, Player, Point, Session};
use applause_time::MusicalTime;

const SYNTH: TrackId = TrackId(1);
const BUS: TrackId = TrackId(2);
const SOURCE: ProcessorId = ProcessorId(1);
const GAIN: ProcessorId = ProcessorId(2);

/// A synth through 6 dB of cut into a bus, holding one note.
fn project() -> Session {
    let mut s = Session::new(Config::default());
    let insert = |slot, id, plugin| -> Command {
        PluginCommand::Insert {
            track: SYNTH,
            slot,
            id,
            plugin: PluginRef::Builtin(plugin),
        }
        .into()
    };
    let add = |id, kind, name: &str| -> Command {
        TrackCommand::Add {
            id,
            kind,
            name: name.into(),
        }
        .into()
    };
    s.edit_all([
        add(SYNTH, TrackKind::Midi, "synth"),
        add(BUS, TrackKind::Bus, "bus"),
        insert(PluginSlot::Instrument, SOURCE, BuiltinId::PolySynth),
        insert(PluginSlot::Fx(0), GAIN, BuiltinId::Gain),
        PluginCommand::SetParam {
            track: SYNTH,
            slot: PluginSlot::Fx(0),
            param: 0,
            value: -6.02,
        }
        .into(),
        TrackCommand::SetGain { id: BUS, db: -20.0 }.into(),
        RoutingCommand::SetRoute {
            id: SYNTH,
            route: Route::Track(BUS),
        }
        .into(),
        ClipCommand::AddMidi {
            track: SYNTH,
            clip: ClipId(1),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
        }
        .into(),
        NoteCommand::Add {
            track: SYNTH,
            clip: ClipId(1),
            note: NoteId(1),
            pitch: 57,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 16,
            velocity: 0.9,
        }
        .into(),
    ]);
    s
}

fn play(player: &mut Player, blocks: usize) {
    let mut out = [0.0f32; 512];
    for _ in 0..blocks {
        player.play(&mut out, 2, 48_000.0);
    }
}

#[test]
fn the_keys_of_a_watched_instrument_are_there_whatever_the_session_does() {
    let mut s = project();
    let (mut player, _) = s.open_device_by_hand(Config::default());
    assert!(!s.note_key(SOURCE, 57).held, "nobody asked");
    s.watch_notes(&[SOURCE]);
    s.transport(TransientCommand::Play);
    play(&mut player, 2);
    let key = s.note_key(SOURCE, 57);
    assert!(key.held && key.velocity > 100, "{key:?}");
    assert!(s.watches_notes(SOURCE) && !s.watches_notes(GAIN));

    // An edit is another program, and the note goes on through it.
    s.edit(TrackCommand::SetGain { id: BUS, db: -3.0 });
    play(&mut player, 2);
    assert!(s.note_key(SOURCE, 57).held);

    // Another window opens: there is no moment without an answer, and nothing
    // looks struck again.
    s.watch_notes(&[GAIN, SOURCE]);
    assert_eq!(s.note_key(SOURCE, 57), key);
    play(&mut player, 1);
    assert_eq!(s.note_key(SOURCE, 57), key);
    s.watch_notes(&[GAIN, SOURCE]);
    assert_eq!(s.note_key(SOURCE, 57), key);

    // A device at another rate is another engine, and is asked by itself.
    drop(player);
    let cfg = Config {
        sample_rate: 44_100.0,
        ..Config::default()
    };
    let (mut player, _) = s.open_device_by_hand(cfg);
    s.watch_notes(&[GAIN, SOURCE]);
    s.transport(TransientCommand::Stop);
    play(&mut player, 1);
    let held = Audition {
        track: SYNTH,
        pitch: 40,
        velocity: 0.5,
        channel: 0,
    };
    s.audition(Some(held));
    play(&mut player, 1);
    s.watch_notes(&[GAIN, SOURCE]);
    assert!(s.note_key(SOURCE, 40).held);
    let before = s.notes_stirred(SOURCE);
    s.audition(None);
    play(&mut player, 1);
    assert!(!s.note_key(SOURCE, 40).held);
    assert_ne!(s.notes_stirred(SOURCE), before);

    s.watch_notes(&[]);
    s.audition(Some(held));
    play(&mut player, 1);
    assert!(!s.note_key(SOURCE, 40).held, "nobody is told any more");
}

#[test]
fn a_gauge_measures_a_plugin_as_the_engine_measures_a_track() {
    let mut s = project();
    let (mut player, _) = s.open_device_by_hand(Config::default());
    // With the fader at unity and the pan in the middle of a law that takes
    // nothing off, a track puts out what its last plugin does.
    let last = Point::After(SYNTH, GAIN);
    s.probe(&[last, Point::Output(SYNTH)]);
    s.transport(TransientCommand::Play);
    let (mut gauge, mut out) = (Gauge::default(), Gauge::default());
    for _ in 0..20 {
        play(&mut player, 10);
        s.heard(|b| {
            b.each(|h| match h.point == last {
                true => gauge.hear(&h, 48_000.0),
                false => out.hear(&h, 48_000.0),
            })
        });
    }
    let track = (s.meters().into_iter()).find(|m| m.track == SYNTH);
    let (track, out, gauge) = (track.unwrap().out, out.read(), gauge.read());
    assert!(out.peak[0] > 0.01);
    assert!(
        (track.peak[0] - out.peak[0]).abs() < 1e-4,
        "{track:?} {out:?}"
    );
    assert!(
        (track.rms[0] - out.rms[0]).abs() < 1e-3,
        "{track:?} {out:?}"
    );
    assert!(gauge.peak[0] >= out.peak[0] * 0.99);
    // Read, the peak starts again and the average does not.
    let mut g = Gauge::default();
    let loud = [0.5f32; 64];
    let signal = applause_session::Signal {
        point: last,
        lag: Some(0),
        l: &loud,
        r: &loud,
    };
    g.hear(&signal, 48_000.0);
    assert_eq!(g.read().peak, [0.5, 0.5]);
    let again = g.read();
    assert!(again.peak == [0.0, 0.0] && again.rms[0] > 0.0);
}
