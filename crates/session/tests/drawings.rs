//! **A drawing on an instrument**, from the document to the sound: what is
//! drawn is part of the project like any knob, and reaches a note that is
//! sounding without stopping it.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_plugin::BuiltinId;
use applause_session::retro::draw::{Drawing, Wave};
use applause_session::retro::params::{param as p, wave as w};
use applause_session::retro::presets::Sound;
use applause_session::Session;
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);
const SLOT: PluginSlot = PluginSlot::Instrument;
const BLOCK: usize = 256;

/// One chip synth on a long A, playing a drawn wave.
fn playing() -> Session {
    let mut s = Session::new(Config::default());
    let set = |param, value| {
        PluginCommand::SetParam {
            track: T,
            slot: SLOT,
            param,
            value,
        }
        .into()
    };
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "chip".into(),
        }),
        PluginCommand::Insert {
            track: T,
            slot: SLOT,
            id: ProcessorId(1),
            plugin: PluginRef::Builtin(BuiltinId::Retro),
        }
        .into(),
        set(p::COUNTER, 0.0),
        set(p::OSC_A + p::WAVE, f64::from(w::DRAWN)),
        // A note that has been fading since it began says whether it began
        // again.
        set(p::DECAY, 8.0),
        set(p::SUSTAIN, 0.0),
        set(p::LEVELS, 0.0),
        ClipCommand::AddMidi {
            track: T,
            clip: ClipId(10),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 64,
        }
        .into(),
        NoteCommand::Add {
            track: T,
            clip: ClipId(10),
            note: NoteId(11),
            pitch: 69,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 64,
            velocity: 1.0,
        }
        .into(),
    ]);
    s.begin();
    s
}

trait Play {
    fn begin(&mut self);
    fn hear(&mut self, seconds: f64) -> Vec<f32>;
}

impl Play for Session {
    fn begin(&mut self) {
        self.transport(TransientCommand::Play);
    }

    fn hear(&mut self, seconds: f64) -> Vec<f32> {
        let mut out = Vec::new();
        for _ in 0..(seconds * 48_000.0 / BLOCK as f64) as usize {
            let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
            self.render(&mut l, &mut r);
            out.extend_from_slice(&l);
        }
        out
    }
}

fn loud(y: &[f32]) -> f32 {
    (y.iter().map(|y| y * y).sum::<f32>() / y.len() as f32).sqrt()
}

/// How much of it is at `n` times 440 Hz.
fn harmonic(y: &[f32], n: usize) -> f32 {
    let y = &y[y.len() - 12_000..];
    let (mut a, mut b) = (0.0, 0.0);
    for (i, y) in y.iter().enumerate() {
        let turn = std::f32::consts::TAU * (i * n * 440 % 48_000) as f32 / 48_000.0;
        a += y * turn.cos();
        b += y * turn.sin();
    }
    a.hypot(b) / 6_000.0
}

/// A wave that goes round `n` times.
fn round(n: f32) -> Drawing {
    Drawing {
        waves: vec![Wave::of(64, 8, |x| (std::f32::consts::TAU * n * x).sin())],
        ..Drawing::default()
    }
}

fn draw(s: &Session, d: &Drawing) -> Command {
    let params = s.document().tracks[0].instrument.as_ref().unwrap();
    PluginCommand::SetPatch {
        track: T,
        slot: SLOT,
        patch: Patch {
            params: params.params.clone(),
            state: Some(d.to_bytes().into()),
            ..Default::default()
        },
    }
    .into()
}

#[test]
fn a_stroke_is_heard_on_the_note_that_is_sounding() {
    let mut s = playing();
    let c = draw(&s, &round(1.0));
    s.edit(c);
    let y = s.hear(0.5);
    assert!(harmonic(&y, 1) > 10.0 * harmonic(&y, 3));
    let before = loud(&y[y.len() - 4000..]);

    let c = draw(&s, &round(3.0));
    s.edit(c);
    let y = s.hear(0.5);
    assert!(harmonic(&y, 3) > 10.0 * harmonic(&y, 1));
    // It went on fading: struck again, it would be as loud as at first.
    let after = loud(&y[y.len() - 4000..]);
    assert!(after < before && after > 0.5 * before, "{before} {after}");
    assert_eq!(s.health().control_dropped, 0);

    // Back one stroke, back to none at all, and forward again.
    s.undo();
    let y = s.hear(0.3);
    assert!(harmonic(&y, 1) > 50.0 * harmonic(&y, 3));
    s.undo();
    let y = s.hear(0.3);
    let plain = harmonic(&y, 3) / harmonic(&y, 1);
    assert!(plain > 0.08, "the wave it comes with has corners: {plain}");
    s.redo();
    s.redo();
    let y = s.hear(0.3);
    assert!(harmonic(&y, 3) > 10.0 * harmonic(&y, 1));
}

#[test]
fn a_drawing_is_saved_and_opened_with_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = playing();
    let c = draw(&s, &round(3.0));
    s.edit(c);
    let file = dir.path().join("drawn.applause");
    s.save(&file).unwrap();
    let mut again = Session::new(Config::default());
    again.open(&file, &dir.path().join("work")).unwrap();
    assert_eq!(
        again.document().tracks[0].instrument,
        s.document().tracks[0].instrument
    );
    again.begin();
    let y = again.hear(0.5);
    assert!(harmonic(&y, 3) > 10.0 * harmonic(&y, 1));
}

#[test]
fn a_whole_sound_put_on_a_running_synth_arrives_whole() {
    // Every parameter at once, and its drawing, on one that is playing: the
    // same as one that was made with them.
    let mut s = playing();
    s.hear(0.1);
    let sound = Sound::named("PC Engine slap bass").unwrap();
    let infos = applause_session::retro::params::Values::default().infos();
    let mut params: Vec<(u32, f64)> = infos.iter().map(|i| (i.id, f64::from(i.default))).collect();
    for (id, v) in sound.params() {
        params.iter_mut().find(|(i, _)| *i == id).unwrap().1 = f64::from(v);
    }
    let patch = Patch {
        params,
        state: Some(sound.drawing().to_bytes().into()),
        ..Default::default()
    };
    s.edit(PluginCommand::SetPatch {
        track: T,
        slot: SLOT,
        patch,
    });
    s.hear(0.1);
    assert_eq!(s.health().control_dropped, 0);
    let bounce = |s: &mut Session| {
        let end = MusicalTime::BEAT * 2;
        s.bounce(MusicalTime::ZERO, end).0
    };
    let ran = bounce(&mut s);
    let mut made = Session::new(Config::default());
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("made.applause");
    s.save(&file).unwrap();
    made.open(&file, &dir.path().join("work")).unwrap();
    let fresh = bounce(&mut made);
    assert!(loud(&fresh) > 0.01);
    let most = ran
        .iter()
        .zip(&fresh)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(most < 1e-5, "{most}");
}
