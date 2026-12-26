//! **Vocal Tune sings the notes of another track, and a vocoder speaks with the
//! voice of one**: all the way from the document, through the side-chain anybody
//! can choose, to what is bounced.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_plugin::BuiltinId;
use applause_session::tune::params::param;
use applause_session::Session;
use applause_time::MusicalTime;

const VOICE: TrackId = TrackId(1);
const NOTES: TrackId = TrackId(2);
const FX: PluginSlot = PluginSlot::Fx(0);

fn held(s: &mut Session, track: TrackId, pitch: u8) {
    let clip = ClipId(10 * track.0);
    let kind = TrackKind::Midi;
    let (start, len) = (MusicalTime::ZERO, MusicalTime::BEAT * 4);
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: track,
            kind,
            name: "held".into(),
        }),
        ClipCommand::AddMidi {
            track,
            clip,
            start,
            len,
        }
        .into(),
        NoteCommand::Add {
            track,
            clip,
            note: NoteId(100 * track.0),
            pitch,
            start,
            len,
            velocity: 0.7,
        }
        .into(),
    ]);
}

/// A synth on C4 with the plugin after it, and another track that holds an E and
/// has nothing to play it with.
fn song(from: f64) -> Vec<f32> {
    let mut s = Session::new(Config::default());
    held(&mut s, VOICE, 60);
    held(&mut s, NOTES, 64);
    let insert = |slot, id, plugin| PluginCommand::Insert {
        track: VOICE,
        slot,
        id: ProcessorId(id),
        plugin: PluginRef::Builtin(plugin),
    };
    let set = |param, value| PluginCommand::SetParam {
        track: VOICE,
        slot: FX,
        param,
        value,
    };
    s.edit_all([
        Command::from(insert(PluginSlot::Instrument, 50, BuiltinId::PolySynth)),
        insert(FX, 51, BuiltinId::VocalTune).into(),
        PluginCommand::SetSidechain {
            track: VOICE,
            slot: FX,
            source: NOTES,
        }
        .into(),
        set(param::FROM, from).into(),
        set(param::SPEED, 0.0).into(),
    ]);
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 3).0
}

const LONG: usize = 32_768;

/// How loud a note is in the end of it.
fn loud(x: &[f32], pitch: f64) -> f64 {
    let hz = 440.0 * 2f64.powf((pitch - 69.0) / 12.0);
    let x = &x[x.len() - LONG..];
    let (mut re, mut im) = (0.0, 0.0);
    for (k, x) in x.iter().enumerate() {
        let turn = std::f64::consts::TAU * k as f64;
        let w = 0.5 - 0.5 * (turn / LONG as f64).cos();
        let (s, c) = (turn * hz / 48_000.0).sin_cos();
        re += w * f64::from(*x) * c;
        im += w * f64::from(*x) * s;
    }
    10.0 * (re * re + im * im + 1e-12).log10()
}

#[test]
fn the_notes_of_a_track_with_nothing_to_play_them_are_sung() {
    let (scale, played) = (song(0.0), song(1.0));
    assert!(
        loud(&scale, 60.0) > loud(&scale, 64.0) + 30.0,
        "left on its C"
    );
    assert!(
        loud(&played, 64.0) > loud(&played, 60.0) + 30.0,
        "gone to the E"
    );
}

/// A vocoder on a synth that holds a chord, with a voice for its side-chain that
/// is muted, so that only the vocoder is heard.
#[test]
fn a_voice_that_is_muted_still_speaks_through_a_vocoder() {
    let song = |speaks: bool| {
        let mut s = Session::new(Config::default());
        held(&mut s, VOICE, 48);
        held(&mut s, NOTES, 60);
        let insert = |track, slot, id, plugin| -> Command {
            PluginCommand::Insert {
                track,
                slot,
                id: ProcessorId(id),
                plugin: PluginRef::Builtin(plugin),
            }
            .into()
        };
        s.edit_all([
            insert(VOICE, PluginSlot::Instrument, 50, BuiltinId::PolySynth),
            insert(VOICE, FX, 51, BuiltinId::Vocoder),
            PluginCommand::SetSidechain {
                track: VOICE,
                slot: FX,
                source: NOTES,
            }
            .into(),
            TrackCommand::SetMute {
                id: NOTES,
                mute: true,
            }
            .into(),
        ]);
        if speaks {
            s.edit(insert(NOTES, PluginSlot::Instrument, 52, BuiltinId::Speech));
        }
        let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 3);
        let power = l.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / l.len() as f64;
        10.0 * (power + 1e-12).log10()
    };
    let (with, without) = (song(true), song(false));
    println!("{with:.1} dB with a voice, {without:.1} without");
    assert!(with > -40.0 && without < -100.0, "{with} {without}");
}
