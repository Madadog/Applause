//! Previewing through a whole session: files off a disk, notes through an
//! instrument of the preview's own or a track's, in step with the song or not.

use applause_session_shared as _;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use applause_midi::smf::{SmfNote, SmfSong, SmfTrack};
use applause_model::clip::{AudioClip, ClipCommand};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::prefs::{Scale, ScaleKind};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::own_tempo::{Fit, Was};
use applause_session::preview::looks_like_drums;
use applause_session::{
    Config, Phrase, PhraseNote, Preview, Session, Sound, Stage, Start, Through,
};
use applause_time::{MusicalTime, TempoMap, PPQN};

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

/// Two bars of a click on each beat, the first of each bar louder, at 100.
fn clicks(path: &Path) -> PathBuf {
    let beat = RATE as usize * 60 / 100;
    let click = |i: usize| {
        let (n, into) = (i / beat, i % beat);
        let loud = if n % 4 == 0 { 0.8 } else { 0.4 };
        loud * (-(into as f32) / 300.0).exp() * (into as f32 * 0.2).cos()
    };
    let s: Vec<f32> = (0..8 * beat).map(click).collect();
    applause_audio_file::write_stereo(path, &s, &s, RATE).unwrap();
    path.to_path_buf()
}

/// Where the louder clicks of `out` are.
fn downbeats(out: &[f32]) -> Vec<usize> {
    let mut all: Vec<usize> = Vec::new();
    for (i, x) in out.iter().enumerate() {
        if x.abs() > 0.5 && all.last().is_none_or(|l| i - l > 20_000) {
            all.push(i);
        }
    }
    all
}

/// Something in the song, so that it has a tempo of its own to keep to.
fn begun(s: &mut Session) {
    let (track, clip) = (TrackId(1), applause_model::ids::ClipId(99));
    let (start, len) = (MusicalTime::BEAT * 400, MusicalTime::BEAT);
    s.edit(ClipCommand::AddMidi { track, clip, start, len });
}

#[test]
fn a_song_with_nothing_in_it_goes_as_its_first_loop_does() {
    let dir = scratch();
    let path = clicks(&dir.path().join("Loop 100bpm.wav"));
    let mut s = session();
    // Heard as it is: a bar of it is 2.4 seconds.
    s.preview(Preview { fit: Fit::Tempo, ..Preview::of(Sound::Audio(path.clone())) });
    s.settle_preview();
    let on = downbeats(&run(&mut s, 250_000));
    assert!(on.len() == 3 && on[1].abs_diff(115_200) < 150, "{on:?}");
    s.stop_preview();
    run(&mut s, 8_192);

    let two = [path.clone(), clicks(&dir.path().join("Other 100bpm.wav"))];
    s.import_files(None, &two, MusicalTime::BEAT * 4, Fit::Tempo);
    assert_eq!(s.document().tempo.bpm_at_tick(MusicalTime::ZERO), 100.0);
    for t in s.document().tracks.iter().skip(1) {
        let clip = &t.audio_clips[0];
        assert_eq!((clip.stretch, clip.start, clip.len), (1.0, MusicalTime::BEAT * 4, MusicalTime::BEAT * 8));
    }
    // One step, the tempo with it. And never for who wants files as they are.
    s.undo();
    assert_eq!(s.document().tempo, TempoMap::default());
    assert_eq!(s.document().tracks.len(), 1);
    s.import_audio_at(TrackId(1), &path, MusicalTime::ZERO, Fit::No).unwrap();
    assert_eq!(s.document().tempo, TempoMap::default());
    s.undo();

    // A whole song says it in its name, and is as long as it lasts.
    let beat = tone(&dir.path().join("Night drive 90 BPM.wav"), RATE, 64.0, 0.2);
    s.import_audio_at(TrackId(1), &beat, MusicalTime::ZERO, Fit::Tempo).unwrap();
    assert_eq!(s.document().tempo.bpm_at_tick(MusicalTime::ZERO), 90.0);
    let clip = &s.document().tracks[1].audio_clips[0];
    assert_eq!((clip.stretch, clip.len), (1.0, MusicalTime::BEAT * 96));
}

#[test]
fn a_sample_loop_goes_round_at_the_songs_tempo_and_on_its_bars() {
    let dir = scratch();
    let path = clicks(&dir.path().join("Loop 100bpm.wav"));
    let mut s = session();
    begun(&mut s);
    let fitted = |start| Preview { fit: Fit::Tempo, start, ..Preview::of(Sound::Audio(path.clone())) };
    // Stopped, it begins at once. At 120 a bar is 96,000 samples.
    s.preview(fitted(Start::Bar));
    s.settle_preview();
    let out = run(&mut s, 96_000 * 5);
    let on = downbeats(&out);
    assert_eq!(on.len(), 5, "{on:?}");
    for (k, at) in on.iter().enumerate() {
        assert!(at.abs_diff(96_000 * k) < 150, "{on:?}");
    }
    let now = s.previewing().unwrap();
    assert_eq!((now.stage, now.was), (Stage::Playing, Some(Was { bpm: 100.0, moved: 0 })));
    assert!((now.position - 0.5).abs() < 0.01, "{}", now.position);
    s.stop_preview();
    run(&mut s, 8_192);
    // With the song it keeps to the song's bars, where that jumps too.
    s.transport(TransientCommand::Play);
    run(&mut s, 30_000);
    s.preview(fitted(Start::Bar));
    s.settle_preview();
    run(&mut s, 150_000);
    s.transport(TransientCommand::Locate { at: MusicalTime::BEAT * 7 });
    run(&mut s, 512);
    let from = s.engine_playhead() as usize;
    let on = downbeats(&run(&mut s, 250_000));
    assert!(on.len() >= 2, "{on:?}");
    for at in on.iter().skip(1) {
        let off = (from + at) % 96_000;
        assert!(off.min(96_000 - off) < 150, "{off}");
    }
}

#[test]
fn a_sample_loop_is_dropped_as_it_was_heard() {
    let dir = scratch();
    let path = clicks(&dir.path().join("Loop 100bpm.wav"));
    let hit = tone(&dir.path().join("hit.wav"), RATE, 0.3, 0.5);
    let mut s = session();
    begun(&mut s);
    let (_, own) = s.import_audio_at(TrackId(1), &path, MusicalTime::ZERO, Fit::Tempo).unwrap();
    assert_eq!(own, Some(Was { bpm: 100.0, moved: 0 }));
    let clip = s.document().tracks[1].audio_clips[0].clone();
    assert_eq!(clip.len, MusicalTime::BEAT * 8);
    assert!((clip.stretch - 100.0 / 120.0).abs() < 1e-9 && clip.pitch_semitones == 0.0);
    let on = downbeats(&s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 8).0);
    assert!(on.len() == 2 && on[0] < 150 && on[1].abs_diff(96_000) < 150, "{on:?}");
    s.undo();
    // Into another key as well, where it is said to be in one.
    let keyed = clicks(&dir.path().join("Loop Bbm 100bpm.wav"));
    let key = Fit::Key(Scale { root: 0, kind: ScaleKind::Minor });
    let (_, was) = s.import_audio_at(TrackId(1), &keyed, MusicalTime::ZERO, key).unwrap();
    assert_eq!(was, Some(Was { bpm: 100.0, moved: 2 }));
    assert_eq!(s.document().tracks[1].audio_clips[0].pitch_semitones, 2.0);
    // One step to undo, and what is no loop is as long as it is.
    s.undo();
    assert_eq!(s.document().tracks.len(), 1);
    let (_, own) = s.import_audio_at(TrackId(1), &hit, MusicalTime::ZERO, Fit::Tempo).unwrap();
    assert!(own.is_none() && s.document().tracks[1].audio_clips[0].stretch == 1.0);
}

#[test]
fn one_recording_after_another_goes_in_a_clips_place() {
    let dir = scratch();
    let at = |name: &str| dir.path().join(name);
    let (long, short) = (tone(&at("long.wav"), RATE, 1.0, 0.5), tone(&at("short.wav"), RATE, 0.25, 0.5));
    let path = clicks(&at("Loop 100bpm.wav"));
    let mut s = session();
    s.import_audio_at(TrackId(1), &long, MusicalTime::BEAT, Fit::No).unwrap();
    let track = s.document().tracks[1].id;
    s.import_audio_at(track, &short, MusicalTime::BEAT * 6, Fit::No).unwrap();
    let clips = |s: &Session| s.document().track(track).unwrap().audio_clips.clone();
    let first = clips(&s)[0].id;
    let gain = ClipCommand::SetAudioMix {
        track,
        clip: first,
        gain_db: -3.0,
        fade_in: MusicalTime::BEAT / 2,
        fade_out: MusicalTime::BEAT,
    };
    s.edit(gain);
    let was = vec![(track, clips(&s)[0].clone())];
    let steps = s.history().depth().0;
    let put = |s: &mut Session, was: &[(TrackId, AudioClip)], path: &Path, more: bool| {
        let (cmds, _) = s.in_place_of(was, path, Fit::Tempo).unwrap();
        match more {
            true => s.edit_all_continuing(cmds),
            false => s.edit_all(cmds),
        };
        clips(s)[0].clone()
    };
    // A short one: as long as that is, with the level it had and fades that go into it.
    let c = put(&mut s, &was, &short, false);
    assert_eq!((c.start, c.len, c.gain_db), (MusicalTime::BEAT, MusicalTime::BEAT / 2, -3.0));
    assert!(c.fade_in + c.fade_out <= c.len);
    // A loop is brought to the song, and stops at the next clip, five beats on.
    let c = put(&mut s, &was, &path, true);
    assert!((c.stretch - 100.0 / 120.0).abs() < 1e-9);
    assert_eq!(c.len, MusicalTime::BEAT * 5);
    // The loop's speed is not the next one's.
    let now = vec![(track, c)];
    assert_eq!(put(&mut s, &now, &long, true).stretch, 1.0);
    // Back to what it was before, and all of it is one step.
    let c = put(&mut s, &was, &long, true);
    assert_eq!(c, was[0].1);
    assert_eq!(s.history().depth().0, steps + 1);
    put(&mut s, &was, &short, true);
    s.undo();
    assert_eq!(clips(&s)[0], was[0].1);
    // One that was cut short stays so, and a speed set by hand stays.
    let len = MusicalTime::BEAT / 4;
    s.edit(ClipCommand::Resize { track, clip: first, len });
    s.edit(ClipCommand::SetAudioWarp { track, clip: first, stretch: 2.0, pitch_semitones: -2.0 });
    let was = vec![(track, clips(&s)[0].clone())];
    let c = put(&mut s, &was, &short, false);
    assert_eq!((c.len, c.stretch, c.pitch_semitones), (len, 2.0, -2.0));
    assert!(s.in_place_of(&was, &at("none.wav"), Fit::No).is_err());
}

/// The tracks of a song as another program wrote them: drums that come in late, and a long
/// note, at 93 and `before` seconds late.
fn stems(dir: &Path, before: f64) -> Vec<PathBuf> {
    let beat = f64::from(RATE) * 60.0 / 93.0;
    let long = (beat * 4.0 * 26.0) as usize;
    let drums = |i: usize| {
        let at = i as f64 - before * f64::from(RATE);
        let (n, into) = ((at / beat).floor(), at.rem_euclid(beat) as f32);
        let hz = if n % 2.0 == 0.0 { 0.01 } else { 0.25 };
        let on = if n >= 8.0 { 0.6 } else { 0.0 };
        on * (-into / 2_000.0).exp() * (into * hz).sin()
    };
    let note = |i: usize| 0.1 * (i as f32 * 0.02).sin();
    let write = |name: &str, s: Vec<f32>| {
        let path = dir.join(format!("{before} {name}"));
        applause_audio_file::write_stereo(&path, &s, &s, RATE).unwrap();
        path
    };
    vec![write("01 Drums.wav", (0..long).map(drums).collect()), write("02 Pad.wav", (0..long).map(note).collect())]
}

#[test]
fn a_song_with_nothing_in_it_goes_as_the_tracks_of_one_do() {
    let dir = scratch();
    let mut s = session();
    let (_, failed, all) = s.import_files(None, &stems(dir.path(), 0.0), MusicalTime::ZERO, Fit::Tempo);
    assert!(failed.is_empty());
    assert_eq!((all.goes, all.sound_like), (Some(93.0), None));
    assert_eq!(s.document().tempo.bpm_at_tick(MusicalTime::ZERO), 93.0);
    for t in s.document().tracks.iter().skip(1) {
        let clip = &t.audio_clips[0];
        assert!((clip.len.beats() - 104.0).abs() < 0.01 && clip.stretch == 1.0, "{clip:?}");
    }
    s.undo();
    assert_eq!(s.document().tempo, TempoMap::default());
    // Where they begin beside the beat, it is only said.
    let (.., all) = s.import_files(None, &stems(dir.path(), 0.2), MusicalTime::ZERO, Fit::Tempo);
    assert_eq!((all.goes, all.sound_like), (None, Some(93.0)));
    assert_eq!(s.document().tempo, TempoMap::default());
    s.undo();
    // And nobody listens for who wants files as they are, or has a song already.
    let (.., all) = s.import_files(None, &stems(dir.path(), 0.0), MusicalTime::ZERO, Fit::No);
    assert_eq!(all, Default::default());
    s.undo();
    begun(&mut s);
    let (.., all) = s.import_files(None, &stems(dir.path(), 0.0), MusicalTime::ZERO, Fit::Tempo);
    assert_eq!(all, Default::default());
}
