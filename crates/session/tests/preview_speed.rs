//! **How long previewing makes anybody wait**: from a click to a sound, for a
//! picture of a file, and — with a preview kept in the project — for a save.
//!
//! The limits are many times what a debug build takes, so they fail for an
//! algorithm and not for a busy machine: a ten-minute file read whole before a
//! note of it is heard, a picture that decodes all of one, a save that waits
//! for a render. The times themselves are printed:
//! `cargo test -p applause-session --test preview_speed -- --nocapture`.

use applause_session_shared as _;

use std::path::Path;
use std::time::{Duration, Instant};

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::library::{Library, Request, Shelf};
use applause_session::thumbs::{Picture, Thumbs, Which};
use applause_session::{Config, Player, Preview, Session, Sound};
use applause_time::MusicalTime;

const RATE: u32 = 48_000;

fn tone(seconds: f32) -> Vec<f32> {
    (0..(seconds * RATE as f32) as usize)
        .map(|i| (i as f32 * 0.05).sin() * 0.5)
        .collect()
}

fn note(clip: u64, id: u64, pitch: u8, beat: i64) -> Command {
    NoteCommand::Add {
        track: TrackId(clip),
        clip: ClipId(clip),
        note: NoteId(id),
        pitch,
        start: MusicalTime::BEAT * beat,
        len: MusicalTime::BEAT,
        velocity: 0.8,
    }
    .into()
}

/// `tracks` synths with `fx` effects on each, playing for `bars`, and one
/// track of audio.
fn song(tracks: u64, fx: u64, bars: i64) -> Session {
    let mut s = Session::new(Config {
        sample_rate: RATE as f32,
        ..Config::default()
    });
    let len = MusicalTime::BEAT * 4 * bars;
    let mut cmds: Vec<Command> = Vec::new();
    for t in 1..=tracks {
        let track = TrackId(t);
        cmds.push(
            TrackCommand::Add {
                id: track,
                kind: TrackKind::Midi,
                name: format!("T{t}"),
            }
            .into(),
        );
        let chain = [BuiltinId::PolySynth].into_iter().chain(
            [BuiltinId::Eq, BuiltinId::Compressor, BuiltinId::Reverb]
                .into_iter()
                .cycle()
                .take(fx as usize),
        );
        for (i, plugin) in chain.enumerate() {
            cmds.push(
                PluginCommand::Insert {
                    track,
                    slot: match i {
                        0 => PluginSlot::Instrument,
                        i => PluginSlot::Fx(i - 1),
                    },
                    id: ProcessorId(t * 100 + i as u64),
                    plugin: PluginRef::Builtin(plugin),
                }
                .into(),
            );
        }
        cmds.push(
            ClipCommand::AddMidi {
                track,
                clip: ClipId(t),
                start: MusicalTime::ZERO,
                len,
            }
            .into(),
        );
        for beat in 0..bars * 4 {
            let id = t * 10_000 + beat as u64;
            cmds.push(note(t, id, 48 + (beat % 12) as u8, beat));
        }
    }
    let audio = TrackId(tracks + 1);
    s.adopt_take(1, vec![tone(4.0)]);
    cmds.push(
        TrackCommand::Add {
            id: audio,
            kind: TrackKind::Audio,
            name: "Audio".into(),
        }
        .into(),
    );
    cmds.push(
        ClipCommand::AddAudio {
            track: audio,
            clip: ClipId(tracks + 1),
            source: AudioSource::Take(1),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 8,
            offset_samples: 0,
        }
        .into(),
    );
    s.edit_all(cmds);
    s
}

/// Ten minutes, quickly made.
fn long() -> Vec<f32> {
    tone(1.0).repeat(600)
}

/// From the click to the first block with a sound in it.
fn click(s: &mut Session, player: &mut Player, sound: Sound) -> Duration {
    let mut out = vec![0.0f32; 512];
    let from = Instant::now();
    s.preview(Preview::of(sound));
    loop {
        player.play(&mut out, 2, RATE as f32);
        if out.iter().any(|s| s.abs() > 1e-3) {
            break;
        }
        assert!(
            from.elapsed() < Duration::from_secs(20),
            "{:?}",
            s.previewing()
        );
        std::thread::sleep(Duration::from_micros(200));
    }
    let took = from.elapsed();
    s.stop_preview();
    for _ in 0..20 {
        player.play(&mut out, 2, RATE as f32);
    }
    s.poll();
    took
}

#[test]
fn a_click_is_heard_at_once_however_long_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let at = |n: &str| dir.path().join(n);
    applause_audio_file::write(&at("short.wav"), &tone(0.5), RATE).unwrap();
    applause_audio_file::write(&at("long.wav"), &long(), RATE).unwrap();
    applause_audio_file::write(&at("rate.wav"), &long(), 44_100).unwrap();
    let mut other = song(4, 2, 8);
    other.export_midi(&at("notes.mid")).unwrap();
    other.set_song_previews(true);
    other.save(&at("song.applause")).unwrap();
    assert!(other.finish_song_preview());

    let mut s = song(2, 0, 4);
    let cfg = *s.config();
    let (mut player, _in) = s.open_device_by_hand(cfg);
    // The thread is started by the first; that is part of the first's wait.
    for (what, sound) in [
        ("short WAV, the first ever", Sound::Audio(at("short.wav"))),
        ("10-minute WAV", Sound::Audio(at("long.wav"))),
        ("10-minute WAV at 44.1 kHz", Sound::Audio(at("rate.wav"))),
        ("short WAV again", Sound::Audio(at("short.wav"))),
        ("MIDI file", Sound::Midi(at("notes.mid"))),
        ("project", Sound::Project(at("song.applause"))),
    ] {
        let took = click(&mut s, &mut player, sound);
        println!("click to sound, {what}: {took:.1?}");
        assert!(took < Duration::from_secs(2), "{what} took {took:?}");
    }
}

#[test]
fn a_picture_costs_the_same_however_long_the_file_and_there_is_no_waiting_for_one() {
    let dir = tempfile::tempdir().unwrap();
    let at = |n: &str| dir.path().join(n);
    applause_audio_file::write(&at("short.wav"), &tone(2.0), RATE).unwrap();
    applause_audio_file::write(&at("long.wav"), &long(), RATE).unwrap();
    let mut other = song(20, 1, 32);
    other.export_midi(&at("notes.mid")).unwrap();
    other.save(&at("song.applause")).unwrap();
    for (name, times) in [
        ("short.wav", 200),
        ("long.wav", 50),
        ("notes.mid", 50),
        ("song.applause", 50),
    ] {
        let from = Instant::now();
        for _ in 0..times {
            assert!(!matches!(Picture::of(&at(name)), Picture::Broken(_)));
        }
        let each = from.elapsed() / times;
        println!(
            "picture of {name}: {each:.1?}, {:.0} a second",
            1.0 / each.as_secs_f64()
        );
        assert!(each < Duration::from_millis(250), "{name} took {each:?}");
    }

    // Asking for a screenful, every frame, costs nothing but the asking.
    let which: Vec<Which> = (0..40)
        .map(|i| Which::of(&at(&format!("{i}.wav"))))
        .collect();
    let mut thumbs = Thumbs::default();
    let from = Instant::now();
    for _ in 0..100 {
        thumbs.poll();
        for w in &which {
            thumbs.get(w);
        }
    }
    let each = from.elapsed() / 100;
    println!("a frame's asking for 40 pictures: {each:.1?}");
    assert!(each < Duration::from_millis(5));
}

#[test]
fn five_thousand_files_are_found_without_holding_anybody_up() {
    let dir = tempfile::tempdir().unwrap();
    for d in 0..50 {
        let sub = dir.path().join(format!("{d}"));
        std::fs::create_dir(&sub).unwrap();
        for f in 0..100 {
            std::fs::write(sub.join(format!("{f}.wav")), b"x").unwrap();
        }
    }
    let mut library = Library::default();
    let from = Instant::now();
    library.ask(Request {
        shelf: Shelf::Samples,
        dir: dir.path().into(),
        deep: true,
        also: Vec::new(),
        lengths: false,
    });
    let asked = from.elapsed();
    let mut longest = Duration::ZERO;
    let found = loop {
        let one = Instant::now();
        let got = library.poll();
        longest = longest.max(one.elapsed());
        match got {
            Some(l) if l.done => break l.items.len(),
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
        assert!(from.elapsed() < Duration::from_secs(20));
    };
    let took = from.elapsed();
    println!(
        "5,000 files listed in {took:.1?}; asking took {asked:.1?}, the longest poll {longest:.1?}"
    );
    assert_eq!(found, 5000);
    assert!(asked < Duration::from_millis(50) && longest < Duration::from_millis(50));
}

/// The quickest of a few saves, with previews on or off, and how long the
/// render that follows takes.
fn saving(s: &mut Session, path: &Path, on: bool) -> (Duration, Duration) {
    s.set_song_previews(on);
    let mut best = Duration::MAX;
    for i in 0..3 {
        // Something to save, and the last render out of the way.
        s.edit(TrackCommand::SetGain {
            id: TrackId(1),
            db: -(i as f32) - if on { 0.5 } else { 0.0 },
        });
        let from = Instant::now();
        s.save(path).unwrap();
        best = best.min(from.elapsed());
    }
    let from = Instant::now();
    if on {
        assert!(s.finish_song_preview());
    }
    (best, from.elapsed())
}

#[test]
fn a_save_is_no_slower_for_keeping_a_preview() {
    let dir = tempfile::tempdir().unwrap();
    for (what, tracks, fx) in [("50 tracks", 50, 1), ("8 tracks of 8 effects", 8, 8)] {
        let mut s = song(tracks, fx, 40);
        let path = dir.path().join(format!("{tracks}.applause"));
        let (without, _) = saving(&mut s, &path, false);
        // The second save on has one to carry along, which is the dearer case.
        s.set_song_previews(true);
        s.save(&path).unwrap();
        assert!(s.finish_song_preview());
        let (with, after) = saving(&mut s, &path, true);
        println!(
            "{what}: save {without:.1?} without, {with:.1?} with; rendered after in {after:.1?}"
        );
        assert!(
            with < without * 3 + Duration::from_millis(250),
            "{what}: {without:?} became {with:?}"
        );
    }
}
