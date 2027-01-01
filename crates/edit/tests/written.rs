//! **A recording becomes notes on a track of its own.**

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::plugin::{BuiltinId, PluginRef};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f64 = 48_000.0;
const VOX: TrackId = TrackId(900);
const LAST: TrackId = TrackId(901);
const CLIP: ClipId = ClipId(902);

/// A song at 90 with this recording on beat eight of its first track, selected.
fn desk(sound: Vec<f32>) -> (Session, Driver) {
    let config = Config { sample_rate: RATE as f32, ..Config::default() };
    let mut s = Session::new(config);
    s.edit(TempoCommand::Set { bpm: 90.0 });
    let len = MusicalTime::from_beats(sound.len() as f64 / RATE * 1.5);
    s.adopt_take(41, vec![sound]);
    for (id, name) in [(VOX, "Vox"), (LAST, "Last")] {
        s.edit(TrackCommand::Add { id, kind: TrackKind::Audio, name: name.into() });
    }
    s.edit(ClipCommand::AddAudio {
        track: VOX,
        clip: CLIP,
        source: AudioSource::Take(41),
        start: MusicalTime::BEAT * 8,
        len,
        offset_samples: 0,
    });
    let mut d = Driver::new();
    let mut sel = Selection::new();
    sel.add_clip(VOX, CLIP);
    let edits = vec![Edit::Selection(sel)];
    d.apply(&mut s, Outcome { edits, ..Outcome::nothing() });
    (s, d)
}

/// Three notes of a beat each, the second softer, a bit sharp.
fn tune() -> Vec<f32> {
    let mut turn = 0.0f64;
    (0..(2.0 * RATE) as usize)
        .map(|k| {
            let t = k as f64 / RATE * 1.5;
            let (key, loud) = [(60.3, 0.5), (64.3, 0.15), (67.3, 0.5)][(t as usize).min(2)];
            turn += 440.0 * 2f64.powf((key - 69.0) / 12.0) / RATE;
            let edge = (t.fract() * 40.0).min((1.0 - t.fract()) * 20.0).min(1.0);
            let all: f64 =
                (1..6).map(|n| (std::f64::consts::TAU * turn * f64::from(n)).sin() / f64::from(n)).sum();
            (loud * edge * all) as f32
        })
        .collect()
}

#[test]
fn a_melody_is_on_a_synthesiser_under_the_recording() {
    let (mut s, mut d) = desk(tune());
    let done = d.run(&mut s, "clip.melody-to-notes", None).unwrap();
    assert_eq!(done.unavailable, Vec::<String>::new());
    let said = done.status.unwrap();
    assert!(said.contains("3 notes") && said.contains("cents sharp"), "{said}");

    let names: Vec<&str> = s.document().tracks.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Vox", "Vox melody", "Last"]);
    let t = s.document().tracks.iter().nth(1).unwrap();
    assert_eq!(t.instrument.as_ref().unwrap().plugin, PluginRef::Builtin(BuiltinId::PolySynth));
    let clip = t.clips.iter().next().unwrap();
    assert_eq!(clip.start, MusicalTime::BEAT * 8);
    let keys: Vec<u8> = clip.notes.iter().map(|n| n.pitch).collect();
    assert_eq!(keys, [60, 64, 67]);
    for (k, n) in clip.notes.iter().enumerate() {
        assert!((n.start.beats() - k as f64).abs() < 0.08, "{n:?}");
        assert!((n.len.beats() - 1.0).abs() < 0.15, "{n:?}");
    }
    assert!(clip.notes[1].velocity < 0.7 * clip.notes[0].velocity);
    // The recording is as it was, and it is one step.
    assert_eq!(s.document().tracks[0].audio_clips.len(), 1);
    s.undo();
    assert_eq!(s.document().tracks.len(), 2);
}

#[test]
fn drums_are_on_a_drum_machine() {
    let mut x = vec![0.0f32; (RATE * 8.0 / 3.0) as usize];
    let mut seed = 3u32;
    for (k, key) in [36, 38, 36, 38].into_iter().enumerate() {
        for (n, x) in x[k * 32_000..].iter_mut().enumerate().take(12_000) {
            let t = n as f64 / RATE;
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = f64::from(seed >> 16) / 32_768.0 - 1.0;
            let body = |hz: f64, lasts: f64| (-t / lasts).exp() * (std::f64::consts::TAU * hz * t).sin();
            *x += match key {
                36 => 0.8 * body(60.0, 0.08),
                _ => 0.3 * body(190.0, 0.05) + 0.3 * noise * (-t / 0.05).exp(),
            } as f32;
        }
    }
    let (mut s, mut d) = desk(x);
    let done = d.run(&mut s, "clip.drums-to-notes", None).unwrap();
    assert!(done.status.unwrap().contains("4 drum hits"));
    let t = s.document().tracks.iter().nth(1).unwrap();
    assert_eq!(t.instrument.as_ref().unwrap().plugin, PluginRef::Builtin(BuiltinId::DrumMachine));
    let notes: Vec<(u8, f64)> = (t.clips.iter().flat_map(|c| c.notes.iter()))
        .map(|n| (n.pitch, (n.start.beats() * 20.0).round() / 20.0))
        .collect();
    assert_eq!(notes, [(36, 0.0), (38, 1.0), (36, 2.0), (38, 3.0)]);
}

#[test]
fn silence_has_neither() {
    for id in ["clip.melody-to-notes", "clip.drums-to-notes"] {
        let (mut s, mut d) = desk(vec![0.0; 96_000]);
        let done = d.run(&mut s, id, None).unwrap();
        assert!(done.unavailable[0].contains("heard in it"), "{:?}", done.unavailable);
        assert_eq!(s.document().tracks.len(), 2);
    }
}
