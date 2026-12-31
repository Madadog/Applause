//! Previewing through a whole session: files off a disk, notes through an
//! instrument of the preview's own or a track's, in step with the song or not.

use applause_session_shared as _;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use applause_midi::smf::{SmfNote, SmfSong, SmfTrack};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::preview::looks_like_drums;
use applause_session::{
    Config, Phrase, PhraseNote, Preview, Session, Sound, Stage, Start, Through,
};
use applause_time::{MusicalTime, PPQN};

const RATE: u32 = 48_000;

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// A session with a synth track, id 1.
fn session() -> Session {
    let mut s = Session::new(Config {
        sample_rate: RATE as f32,
        ..Config::default()
    });
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: TrackId(1),
            kind: TrackKind::Midi,
            name: "Keys".into(),
        }),
        PluginCommand::Insert {
            track: TrackId(1),
            slot: PluginSlot::Instrument,
            id: ProcessorId(2),
            plugin: PluginRef::Builtin(BuiltinId::PolySynth),
        }
        .into(),
    ]);
    s
}

/// Render `frames`, a block at a time, polling as an app would.
fn run(s: &mut Session, frames: usize) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() < frames {
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.render(&mut l, &mut r);
        s.poll();
        out.extend(l);
    }
    out
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |p, s| p.max(s.abs()))
}

fn tone(path: &Path, rate: u32, seconds: f64, level: f32) -> PathBuf {
    let n = (seconds * f64::from(rate)) as usize;
    let s: Vec<f32> = (0..n)
        .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * level)
        .collect();
    applause_audio_file::write_stereo(path, &s, &s, rate).unwrap();
    path.to_path_buf()
}

fn beats(notes: &[(f64, u8)]) -> Vec<PhraseNote> {
    notes
        .iter()
        .map(|&(at, pitch)| PhraseNote {
            pitch,
            velocity: 0.8,
            start: MusicalTime::from_beats(at),
            len: MusicalTime(PPQN / 4),
            channel: 0,
        })
        .collect()
}

fn on_track(phrase: Phrase, start: Start, looped: bool) -> Preview {
    Preview {
        through: Through::Track {
            track: TrackId(1),
            alone: true,
        },
        start,
        looped,
        ..Preview::of(Sound::Phrase(Arc::new(phrase)))
    }
}

#[test]
fn a_wav_is_heard_at_the_right_speed_and_then_is_over() {
    let dir = scratch();
    let path = tone(&dir.path().join("a.wav"), 44_100, 1.0, 0.5);
    let mut s = session();
    assert_eq!(s.previewing(), None);
    s.preview(Preview::of(Sound::Audio(path.clone())));
    s.settle_preview();
    let out = run(&mut s, RATE as usize / 2);
    assert!((peak(&out) - 0.5).abs() < 0.02);
    // 440 Hz whatever rate the file was recorded at.
    let crossings = out.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!((219..=221).contains(&crossings), "{crossings}");

    let now = s.previewing().unwrap();
    assert_eq!((now.sound, now.stage), (Sound::Audio(path), Stage::Playing));
    assert!((now.position - 0.5).abs() < 0.01, "{}", now.position);

    run(&mut s, RATE as usize);
    assert_eq!(s.previewing(), None, "played out");
    assert_eq!(peak(&run(&mut s, 512)), 0.0);
}

#[test]
fn a_long_file_starts_on_its_first_seconds_and_carries_on_seamlessly_into_the_rest() {
    let dir = scratch();
    let path = tone(&dir.path().join("long.wav"), RATE, 90.0, 0.5);
    let mut s = session();
    s.preview(Preview::of(Sound::Audio(path.clone())));
    s.settle_preview();
    let out = run(&mut s, RATE as usize * 4);
    let step = out
        .windows(2)
        .map(|w| (w[0] - w[1]).abs())
        .fold(0.0, f32::max);
    assert!(step < 0.04, "no join to hear at two seconds: {step}");
    assert!(peak(&out[RATE as usize * 3..]) > 0.4);
    let at = s.previewing().unwrap().position;
    assert!((at - 4.0 / 90.0).abs() < 0.001, "of the whole file: {at}");

    // It is cut off at a minute, and not with a click.
    let rest = run(&mut s, RATE as usize * 57);
    assert!(peak(&rest[rest.len() - 512..]) == 0.0);
    assert_eq!(s.previewing(), None);
}

#[test]
fn only_the_newest_request_is_ever_heard() {
    let dir = scratch();
    let mut s = session();
    for i in 0..20 {
        let level = 0.02 * (i + 1) as f32;
        let path = tone(&dir.path().join(format!("{i}.wav")), RATE, 1.0, level);
        s.preview(Preview::of(Sound::Audio(path)));
    }
    s.settle_preview();
    run(&mut s, 1024);
    assert!((peak(&run(&mut s, 2048)) - 0.4).abs() < 0.01);
    s.stop_preview();
    assert_eq!(s.previewing(), None);
    run(&mut s, 1024);
    assert_eq!(peak(&run(&mut s, 1024)), 0.0);
}

#[test]
fn a_file_that_cannot_be_played_says_why_and_stops_the_last_one() {
    let dir = scratch();
    let good = tone(&dir.path().join("good.wav"), RATE, 5.0, 0.5);
    let bad = dir.path().join("bad.wav");
    std::fs::write(&bad, b"not a wav at all").unwrap();
    let mut s = session();
    s.preview(Preview::of(Sound::Audio(good)));
    s.settle_preview();
    run(&mut s, 2048);
    for sound in [
        Sound::Audio(bad.clone()),
        Sound::Midi(bad.clone()),
        Sound::Project(bad.clone()),
        Sound::Audio(dir.path().join("gone.wav")),
    ] {
        s.preview(Preview::of(sound));
        s.settle_preview();
        match s.previewing().unwrap().stage {
            Stage::Failed(why) => assert!(why.contains(".wav"), "{why}"),
            other => panic!("{other:?}"),
        }
    }
    run(&mut s, 1024);
    assert_eq!(peak(&run(&mut s, 1024)), 0.0);
}

#[test]
fn a_midi_file_plays_through_a_synth_or_a_drum_kit_to_suit() {
    let dir = scratch();
    let write = |name: &str, notes: &[(f64, u8)]| {
        let song = SmfSong {
            tracks: vec![SmfTrack {
                name: String::new(),
                notes: notes
                    .iter()
                    .map(|&(start_beats, pitch)| SmfNote {
                        pitch,
                        start_beats,
                        len_beats: 0.5,
                        velocity: 0.9,
                        ..SmfNote::default()
                    })
                    .collect(),
                lyrics: Vec::new(),
                controls: Vec::new(),
            }],
            tempo: Vec::new(),
        };
        let path = dir.path().join(name);
        std::fs::write(&path, applause_midi::smf::write(&song, 480)).unwrap();
        path
    };
    let tune = write("tune.mid", &[(8.0, 60), (9.0, 64), (10.0, 67)]);
    let beat = write(
        "beat.mid",
        &[(0.0, 36), (0.0, 42), (0.5, 42), (1.0, 38), (1.0, 42)],
    );
    let drums = |p: &Path| Phrase::of_file(&std::fs::read(p).unwrap()).unwrap().drums;
    assert!(!drums(&tune) && drums(&beat));

    let mut s = session();
    s.preview(Preview::of(Sound::Midi(tune)));
    s.settle_preview();
    assert!(
        peak(&run(&mut s, 4096)) > 0.01,
        "from its first notes, not its two empty bars"
    );
    let at = s.previewing().unwrap().position;
    assert!((at - 2.0 / 3.0).abs() < 0.02, "two bars in of three: {at}");
    s.preview(Preview::of(Sound::Midi(beat)));
    s.settle_preview();
    assert!(peak(&run(&mut s, 4096)) > 0.01);
}

#[test]
fn what_is_and_is_not_a_drum_part() {
    let groove: Vec<(f64, u8)> = (0..16)
        .flat_map(|i| {
            let at = f64::from(i) * 0.5;
            let hit = match i % 4 {
                0 => Some((at, 36)),
                2 => Some((at, 38)),
                _ => None,
            };
            [Some((at, 42)), hit]
        })
        .flatten()
        .collect();
    assert!(looks_like_drums(&beats(&groove)));
    let hats: Vec<(f64, u8)> = (0..8).map(|i| (f64::from(i) * 0.5, 42)).collect();
    assert!(looks_like_drums(&beats(&hats)), "a hat loop alone");
    let bass = [(0.0, 36), (1.0, 36), (2.0, 43), (3.0, 41), (3.5, 40)];
    assert!(!looks_like_drums(&beats(&bass)), "a bass line in C");
    let chord = [(0.0, 48), (0.0, 52), (0.0, 55), (0.0, 60)];
    assert!(!looks_like_drums(&beats(&chord)));
    assert!(!looks_like_drums(&[]));
}

#[test]
fn in_context_it_is_the_tracks_own_sound_at_the_tracks_own_level() {
    let phrase = Phrase::new(beats(&[(0.0, 60)]));
    let mut s = session();
    s.preview(on_track(phrase.clone(), Start::Now, false));
    s.settle_preview();
    let loud = peak(&run(&mut s, 4096));
    assert!(loud > 0.01);
    s.meters();
    run(&mut s, 512);
    assert!(s.peak(TrackId(1)) > 0.0, "through its channel");

    s.stop_preview();
    run(&mut s, RATE as usize * 2);
    s.edit(TrackCommand::SetMute {
        id: TrackId(1),
        mute: true,
    });
    run(&mut s, 4096);
    s.preview(on_track(phrase, Start::Now, false));
    s.settle_preview();
    assert!(peak(&run(&mut s, 4096)) < loud * 0.01, "and its mute");
}

/// The first sample past `floor` in `out`.
fn onset(out: &[f32], floor: f32) -> Option<usize> {
    out.iter().position(|s| s.abs() > floor)
}

#[test]
fn a_loop_asked_for_mid_bar_comes_in_on_the_next_bar() {
    let mut s = session();
    s.transport(TransientCommand::Play);
    run(&mut s, 30_000);
    let phrase = Phrase::new(beats(&[(0.0, 60)]));
    s.preview(on_track(phrase, Start::Bar, true));
    s.settle_preview();
    let from = s.engine_playhead() as usize;
    run(&mut s, 256);
    assert_eq!(s.previewing().unwrap().stage, Stage::Waiting);
    // 120 bpm: a bar is 96,000 samples.
    let out = run(&mut s, 96_000);
    let at = from + 256 + onset(&out, 1e-4).unwrap();
    assert!((96_000..96_100).contains(&at), "{at}");
    assert_eq!(s.previewing().unwrap().stage, Stage::Playing);
}

#[test]
fn a_loop_follows_a_tempo_edited_under_it() {
    let mut s = session();
    s.transport(TransientCommand::Play);
    let phrase = Phrase::new(beats(&[(0.0, 60)]));
    s.preview(on_track(phrase, Start::Bar, true));
    s.settle_preview();
    run(&mut s, 100_000);
    s.edit(TempoCommand::Set { bpm: 240.0 });
    run(&mut s, 512);
    // Bars are 48,000 samples now, and the loop is one bar.
    let from = s.engine_playhead() as usize;
    let to_bar = 48_000 - from % 48_000;
    run(&mut s, to_bar - 2048);
    let quiet = peak(&run(&mut s, 1024));
    let at = s.engine_playhead() as usize;
    let out = run(&mut s, 4096);
    let on = at + onset(&out, quiet + 1e-3).expect("the top of the loop");
    assert!((on % 48_000) < 200, "{on}");
}

#[test]
fn a_preview_leaves_no_trace_in_a_bounce_or_the_project() {
    let dir = scratch();
    let path = tone(&dir.path().join("a.wav"), RATE, 5.0, 0.5);
    let mut s = session();
    let before = (s.document().clone(), s.revision());
    let bar = MusicalTime::BEAT * 4;
    let clean = s.bounce(MusicalTime::ZERO, bar);
    s.preview(Preview::of(Sound::Audio(path)));
    s.settle_preview();
    run(&mut s, 4096);
    assert_eq!(s.bounce(MusicalTime::ZERO, bar), clean);
    assert_eq!((s.document().clone(), s.revision()), before);
}

#[test]
fn it_stops_when_the_machine_goes_to_another_project() {
    let dir = scratch();
    let path = tone(&dir.path().join("a.wav"), RATE, 5.0, 0.5);
    let mut s = session();
    s.preview(Preview::of(Sound::Audio(path)));
    s.settle_preview();
    run(&mut s, 2048);
    let mut other = s.beside();
    s.hand_over(&mut other);
    assert_eq!(s.previewing(), None);
    assert_eq!(other.previewing(), None);
}
