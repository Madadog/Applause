//! **Recordings in a sampler, all the way**: files and folders and an SFZ put in,
//! saved, opened somewhere else and played; one that is gone; a clip made an
//! instrument. With little files written here.

use applause_session_shared as _;

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::sampler::map::{Looped, Map, Shown};
use applause_session::sampler::params::param as p;
use applause_session::samples::Place;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const T: TrackId = TrackId(1);
const RATE: f64 = 48_000.0;

/// A tone of `hz` at `rate`, as floats in a WAV, with `more` chunks after it.
fn wav(path: &Path, hz: f64, seconds: f64, rate: u32, more: &[u8]) {
    let n = (seconds * f64::from(rate)) as usize;
    let x: Vec<f32> = (0..n)
        .map(|i| (0.5 * (TAU * hz * i as f64 / f64::from(rate)).sin()) as f32)
        .collect();
    pcm(path, &x, rate, more);
}

/// Samples as 16-bit PCM.
fn pcm(path: &Path, x: &[f32], rate: u32, more: &[u8]) {
    let data: Vec<u8> = x
        .iter()
        .flat_map(|x| ((x * 32_767.0) as i16).to_le_bytes())
        .collect();
    let mut out = Vec::new();
    out.extend(b"RIFF");
    out.extend((36 + data.len() as u32 + more.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([rate, rate * 2].iter().flat_map(|x| x.to_le_bytes()));
    out.extend([2u16, 16].iter().flat_map(|x| x.to_le_bytes()));
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out.extend(more);
    std::fs::write(path, out).unwrap();
}

/// What a sampler or a wave editor leaves in a WAV: the key, and a loop.
fn smpl(key: u32, from: u32, to: u32) -> Vec<u8> {
    let mut body = vec![0u32, 0, 0, key, 0, 0, 0, 1, 0];
    body.extend([0, 0, from, to, 0, 0]);
    let mut out = b"smpl".to_vec();
    out.extend((4 * body.len() as u32).to_le_bytes());
    out.extend(body.iter().flat_map(|x| x.to_le_bytes()));
    out
}

fn empty() -> Session {
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: T,
        kind: TrackKind::Midi,
        name: "Keys".into(),
    });
    s
}

fn instrument(s: &Session, t: TrackId) -> &PluginInstance {
    s.document().track(t).unwrap().instrument.as_ref().unwrap()
}

fn map(s: &Session) -> Map {
    Map::from_bytes(instrument(s, T).state.as_deref().unwrap()).unwrap()
}

/// One note on `t`, a beat long, half a second into the song.
fn note(s: &mut Session, t: TrackId, pitch: u8) {
    let clip = ClipId(900 + t.0);
    s.edit_all([
        ClipCommand::AddMidi {
            track: t,
            clip,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 4,
        }
        .into(),
        NoteCommand::Add {
            track: t,
            clip,
            note: NoteId(1000 + t.0),
            pitch,
            start: MusicalTime::BEAT,
            len: MusicalTime::BEAT,
            velocity: 1.0,
        }
        .into(),
    ]);
}

fn heard(s: &mut Session) -> Vec<f32> {
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 4).0
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, x| m.max(x.abs()))
}

/// How often it goes up through nothing in a second, between two times.
fn pitch(x: &[f32], from: f64, to: f64) -> f64 {
    let x = &x[(from * RATE) as usize..(to * RATE) as usize];
    let up: Vec<usize> = (1..x.len())
        .filter(|i| x[i - 1] <= 0.0 && x[*i] > 0.0)
        .collect();
    (up.len() - 1) as f64 * RATE / (up[up.len() - 1] - up[0]) as f64
}

#[test]
fn a_file_makes_an_instrument_that_knows_its_key_and_undoes_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    // A name says it, a chunk says it, and one has to be listened to. The last
    // is a third of a semitone flat, and is put right.
    let flat = 220.0 * 2f64.powf(-0.33 / 12.0);
    let cases: [(&str, f64, Vec<u8>, u8); 3] = [
        ("Piano_C#3.wav", 138.591, Vec::new(), 49),
        ("thing.wav", 440.0, smpl(69, 4_410, 39_689), 69),
        ("what.wav", flat, Vec::new(), 57),
    ];
    for (name, hz, chunk, key) in cases {
        let file = dir.path().join(name);
        wav(&file, hz, 1.0, 44_100, &chunk);
        let mut s = empty();
        let before = s.document().clone();
        let (events, said) = s.sample(T, &[file.clone()], Place::Anew).unwrap();
        assert!(!events.is_empty() && !said.is_empty());
        let m = map(&s);
        assert_eq!(m.shown, Shown::Simple, "{name}");
        assert_eq!(m.zones.len(), 1);
        assert_eq!(m.zones[0].root, key, "{name}: {said}");
        assert_eq!((m.zones[0].low, m.zones[0].high), (0, 127));
        if name == "thing.wav" {
            let z = &m.zones[0];
            assert_eq!(z.looped, Looped::Forward);
            assert_eq!((z.loop_start, z.loop_end), (4_410, 39_690));
        }
        // An octave up from a recording at another rate is an octave up.
        note(&mut s, T, key + 12);
        let y = heard(&mut s);
        let want = 440.0 * 2f64.powf((f64::from(key) + 12.0 - 69.0) / 12.0);
        let got = pitch(&y, 0.55, 0.85);
        let cents = 1200.0 * (got / want).log2();
        assert!(
            cents.abs() < 6.0,
            "{name}: {got} Hz for {want}, {cents} cents"
        );
        s.undo();
        s.undo();
        assert_eq!(s.document().tracks, before.tracks, "{name}: one step");
    }
}

#[test]
fn a_folder_is_laid_out_by_the_names_in_it() {
    let dir = tempfile::tempdir().unwrap();
    for (n, name) in ["c2", "c3", "c4"].iter().enumerate() {
        for loud in ["soft", "hard"] {
            let file = dir.path().join(format!("Harp {name} {loud}.wav"));
            wav(&file, 65.4 * (n as f64).exp2(), 0.2, 48_000, &[]);
        }
    }
    std::fs::write(dir.path().join("notes.txt"), "not a recording").unwrap();
    let mut s = empty();
    s.sample(T, &[dir.path().into()], Place::Anew).unwrap();
    let m = map(&s);
    assert_eq!((m.zones.len(), m.sounds.len()), (6, 6));
    assert_eq!(m.shown, Shown::Zones);
    // Every key at every velocity plays one of them, and only one.
    for key in 0..128u8 {
        for v in [1u8, 60, 100, 127] {
            let on = m.zones.iter().filter(|z| z.at(key, v) > 0.0);
            assert_eq!(on.count(), 1, "{key} at {v}");
        }
    }
    // One more goes in beside them, and out again.
    let more = dir.path().join("Harp c5 soft.wav");
    wav(&more, 523.25, 0.2, 48_000, &[]);
    s.sample(T, &[more], Place::Beside).unwrap();
    assert_eq!(map(&s).zones.len(), 7);
    s.undo();
    assert_eq!(map(&s).zones.len(), 6);
    assert_eq!(instrument(&s, T).sounds.len(), 6);
}

#[test]
fn files_let_go_on_a_pad_go_on_that_and_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = ["kick", "snare", "hat closed", "hat open"]
        .iter()
        .map(|n| {
            let file = dir.path().join(format!("{n}.wav"));
            wav(&file, 200.0, 0.1, 48_000, &[]);
            file
        })
        .collect();
    let mut s = empty();
    s.sample(T, &files, Place::Keys(40)).unwrap();
    let m = map(&s);
    let keys: Vec<_> = m.zones.iter().map(|z| (z.low, z.high, z.root)).collect();
    assert_eq!(
        keys,
        [(40, 40, 40), (41, 41, 41), (42, 42, 42), (43, 43, 43)]
    );
    assert_eq!(m.shown, Shown::Pads);
    // Another on the second takes its place, and the old one is let go of.
    s.sample(T, &files[..1], Place::Keys(41)).unwrap();
    let m = map(&s);
    assert_eq!(m.zones.len(), 4);
    let on = m.zones.iter().find(|z| z.low == 41).unwrap();
    assert_eq!(m.sounds[usize::from(on.sound)].name, "kick");
    assert_eq!(instrument(&s, T).sounds.len(), 4);
}

/// What is tried on a pad changes the sound there and nothing else, and always from how it was.
#[test]
fn one_sound_after_another_goes_on_a_pad() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["kick", "snare", "clap", "rim"].map(|n| {
        let file = dir.path().join(format!("{n}.wav"));
        wav(&file, 200.0, 0.1, 48_000, &[]);
        file
    });
    let mut s = empty();
    s.sample(T, &files[..2], Place::Keys(40)).unwrap();
    let mut was = s.sampler_patch(T).unwrap();
    let mut m = map(&s);
    let z = &mut m.zones[1];
    (z.gain, z.pan, z.soft, z.start, z.tune) = (-6.0, 0.5, 20, 100, 0.25);
    let id = z.id;
    was.state = Some(m.to_bytes().into());
    let first = map(&s).zones[0].clone();
    for (n, path) in files[2..].iter().enumerate() {
        let cmds = s.in_sampler_place(T, &was, &[id], path).unwrap();
        match n {
            0 => s.edit_all(cmds),
            _ => s.edit_all_continuing(cmds),
        };
        let m = map(&s);
        assert_eq!((m.zones.len(), instrument(&s, T).sounds.len()), (2, 2));
        assert_eq!(m.zones[0], first);
        let on = &m.zones[1];
        assert_eq!((on.low, on.high, on.root, on.soft), (41, 41, 41, 20));
        // The place where the old one began says nothing of this one.
        assert_eq!((on.gain, on.pan, on.start, on.tune), (-6.0, 0.5, 0, 0.0));
        let patch = s.sampler_patch(T).unwrap();
        assert_eq!(Session::file_of_zone(&patch, &[id]).as_deref(), Some(path.as_path()));
    }
    // With two in it, one has to be picked.
    assert!(s.in_sampler_place(T, &was, &[], &files[2]).is_err());
    s.undo();
    assert_eq!(s.sampler_patch(T).unwrap().sounds.len(), 2);
    assert_eq!(map(&s).zones[1].soft, 0);
}

/// An SFZ with a good deal in it, some of which is not done.
const SFZ: &str = "
// A little instrument
<control> default_path=samples/
<global> ampeg_release=0.05 amp_veltrack=0
<group> loop_mode=no_loop
<region> sample=low.wav lokey=c2 hikey=b3 pitch_keycenter=c3
<region> sample=high.wav lokey=c4 hikey=c6 pitch_keycenter=c5 eg07_time1=3
<region> sample=../../secret.wav key=c7
<region> sample=gone.wav key=d7
";

#[test]
fn an_sfz_comes_in_and_what_is_outside_its_folder_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("library/harp");
    std::fs::create_dir_all(home.join("samples")).unwrap();
    wav(&home.join("samples/low.wav"), 130.81, 1.0, 48_000, &[]);
    wav(&home.join("samples/high.wav"), 523.25, 1.0, 48_000, &[]);
    wav(&dir.path().join("secret.wav"), 1000.0, 1.0, 48_000, &[]);
    let file = home.join("harp.sfz");
    std::fs::write(&file, SFZ).unwrap();
    let mut s = empty();
    let (_, said) = s.sample(T, &[file], Place::Anew).unwrap();
    assert!(said.contains("eg07"), "what is not done is said: {said}");
    assert!(said.contains("2 recordings could not be read"), "{said}");
    let secret = dir.path().join("secret.wav");
    for source in &instrument(&s, T).sounds {
        let AudioSource::File(path) = source else {
            panic!("{source:?}")
        };
        assert_ne!(path.canonicalize().ok(), secret.canonicalize().ok());
    }
    // The two that are there play, and the one that is gone is named.
    note(&mut s, T, 60);
    let y = heard(&mut s);
    assert!((pitch(&y, 0.55, 0.9) / 261.63 - 1.0).abs() < 0.002);
    let gone = s.missing_audio();
    assert!(
        gone.iter().any(|(path, _)| path.ends_with("gone.wav")),
        "{gone:?}"
    );
}

#[test]
fn nonsense_and_empty_things_are_refused_and_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let file = dir.path().join(name);
        std::fs::write(&file, bytes).unwrap();
        file
    };
    let bad = [
        write("noise.wav", &[7u8; 5000]),
        write("short.wav", b"RIFF"),
        write("empty.sfz", b""),
        write(
            "noise.sfz",
            &(0..=255u8).cycle().take(9000).collect::<Vec<_>>(),
        ),
        write("none.flac", b"fLaC"),
        dir.path().join("not there.wav"),
    ];
    let mut s = empty();
    let before = s.document().clone();
    for file in bad {
        let said = s.sample(T, &[file.clone()], Place::Anew);
        assert!(said.is_err(), "{}: {said:?}", file.display());
        assert_eq!(s.document(), &before);
    }
    // One bad one among good ones is left out and said.
    let good = dir.path().join("good.wav");
    wav(&good, 440.0, 0.2, 48_000, &[]);
    let (_, said) = s
        .sample(T, &[good, dir.path().join("noise.wav")], Place::Anew)
        .unwrap();
    assert!(said.contains("noise.wav"), "{said}");
    assert_eq!(map(&s).zones.len(), 1);
}

#[test]
fn a_saved_project_plays_the_same_where_the_files_never_were() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("recordings");
    std::fs::create_dir(&from).unwrap();
    wav(
        &from.join("a c3.wav"),
        130.81,
        0.6,
        44_100,
        &smpl(48, 6_000, 20_000),
    );
    wav(&from.join("b c5.wav"), 523.25, 0.6, 96_000, &[]);
    let mut s = empty();
    s.sample(T, &[from.clone()], Place::Anew).unwrap();
    note(&mut s, T, 55);
    let made = heard(&mut s);
    assert!(peak(&made) > 0.05);
    let project = dir.path().join("song.applause");
    let report = s.save(&project).unwrap();
    println!("{report:?}");
    drop(s);
    std::fs::remove_dir_all(&from).unwrap();

    let work = dir.path().join("elsewhere");
    let mut opened = Session::new(Config::default());
    opened.open(&project, &work).unwrap();
    assert!(
        opened.missing_audio().is_empty(),
        "{:?}",
        opened.missing_audio()
    );
    let m = map(&opened);
    assert_eq!(m.sounds[0].rate, 44_100);
    assert_eq!(m.sounds[1].rate, 96_000);
    let again = heard(&mut opened);
    let off = made
        .iter()
        .zip(&again)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(off < 1e-6, "it is off by {off}");
}

#[test]
fn a_recording_that_is_gone_is_named_and_the_rest_plays() {
    let dir = tempfile::tempdir().unwrap();
    let files = ["one c3.wav", "two c5.wav"].map(|n| dir.path().join(n));
    wav(&files[0], 130.81, 0.6, 48_000, &[]);
    wav(&files[1], 523.25, 0.6, 48_000, &[]);
    let mut s = empty();
    s.sample(T, &files, Place::Anew).unwrap();
    // Gone before it was saved, so there is nothing to pack.
    std::fs::remove_file(&files[1]).unwrap();
    let project = dir.path().join("song.applause");
    let report = s.save(&project).unwrap();
    assert!(format!("{report:?}").contains("two c5.wav"), "{report:?}");

    let mut opened = Session::new(Config::default());
    opened.open(&project, &dir.path().join("work")).unwrap();
    note(&mut opened, T, 48);
    assert!(
        peak(&heard(&mut opened)) > 0.05,
        "the one that is there plays"
    );
    let gone = opened.missing_audio();
    assert_eq!(gone.len(), 1, "{gone:?}");
    assert!(gone[0].0.ends_with("two c5.wav"));
    // And the zone is still there, for when it is found.
    assert_eq!(map(&opened).zones.len(), 2);
}

#[test]
fn a_clip_is_made_an_instrument_of_what_it_plays() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("line.wav");
    // A second of a low tone, and then one of a high one.
    let x: Vec<f32> = (0..88_200)
        .map(|i| {
            let hz = if i < 44_100 { 110.0 } else { 330.0 };
            (0.5 * (TAU * hz * i as f64 / 44_100.0).sin()) as f32
        })
        .collect();
    pcm(&file, &x, 44_100, &[]);
    let mut s = Session::new(Config::default());
    let (track, clip) = (TrackId(4), ClipId(40));
    s.edit_all([
        TrackCommand::Add {
            id: track,
            kind: TrackKind::Audio,
            name: "Line".into(),
        }
        .into(),
        // Its second half.
        ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::File(file.clone()),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 2,
            offset_samples: 48_000,
        }
        .into(),
    ]);
    let before = s.document().clone();
    let (events, new) = s.sample_clip(track, clip).unwrap();
    assert!(!events.is_empty());
    let made = instrument(&s, new);
    assert_eq!(made.plugin, PluginRef::Builtin(BuiltinId::Sampler));
    assert_eq!(made.sounds, [AudioSource::File(file)]);
    let m = Map::from_bytes(made.state.as_deref().unwrap()).unwrap();
    let z = &m.zones[0];
    assert!((z.start as i64 - 44_100).abs() <= 2, "{}", z.start);
    // E4, a third of a semitone off, by ear.
    assert_eq!(z.root, 64);
    s.undo();
    assert_eq!(s.document().tracks, before.tracks, "one step");
}

/// A loop brought to the song's tempo and chopped is heard with each hit where it was, and
/// the recording itself is not heard beside it.
#[test]
fn a_loop_chopped_has_its_hits_where_they_were() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Break.wav");
    // Two seconds at 96 BPM and more; hits that are not evenly apart.
    let places = [0.0, 0.625, 0.9375, 1.25, 1.875];
    let all: Vec<f32> = (0..(2.5 * 44_100.0) as usize)
        .map(|i| {
            let t = i as f64 / 44_100.0;
            let since = places.iter().rev().map(|p| t - p).find(|s| *s >= 0.0).unwrap();
            (0.7 * (TAU * 300.0 * since).cos() * (-since * 30.0).exp()) as f32
        })
        .collect();
    pcm(&file, &all, 44_100, &[]);
    for (stretch, timed) in [(1.0, false), (0.8, false), (0.8, true)] {
        let mut s = Session::new(Config::default());
        let (track, clip) = (TrackId(4), ClipId(40));
        let kind = TrackKind::Audio;
        let start = MusicalTime::BEAT;
        let seconds = 2.5 * stretch;
        s.edit_all([
            TrackCommand::Add { id: track, kind, name: "Drums".into() }.into(),
            ClipCommand::AddAudio {
                track,
                clip,
                source: AudioSource::File(file.clone()),
                start,
                len: MusicalTime::from_beats(seconds * 2.0),
                offset_samples: 0,
            }
            .into(),
            ClipCommand::SetAudioWarp { track, clip, stretch, pitch_semitones: 0.0 }.into(),
        ]);
        if timed {
            use applause_model::timing::{Held, Timing};
            let held = |at, to| Held { at, to };
            let timing = Timing::of(vec![held(0.625, 0.625), held(0.9375, 1.0), held(1.25, 1.25)]);
            s.edit(ClipCommand::SetAudioTiming { track, clip, timing });
        }
        let before = s.document().clone();
        let (_, chopped) = s.chop_clip(track, clip).unwrap();
        let (on, made, pieces) = (chopped.track, chopped.clip, chopped.pieces);
        assert_eq!(pieces, places.len());
        let doc = s.document();
        assert!(doc.track(track).unwrap().audio_clips[0].muted);
        let new = doc.track(on).unwrap();
        let c = new.clips.iter().find(|c| c.id == made).unwrap();
        let old = &before.track(track).unwrap().audio_clips[0];
        assert_eq!((c.start, c.len), (old.start, old.len));
        let mut notes: Vec<_> = c.notes.iter().map(|n| (n.start, n.pitch)).collect();
        notes.sort();
        for (n, ((at, key), place)) in notes.iter().zip(places).enumerate() {
            let place = if timed && n == 2 { 1.0 } else { place };
            // Beats at 120: two a second.
            assert!((at.beats() / 2.0 - place * stretch).abs() < 0.003, "{n}: {at:?} {place}");
            assert_eq!(usize::from(*key), 36 + n);
        }
        // And so it sounds: loud just after each of them, and quiet just before.
        let out = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 8).0;
        let loud = |from: f64, to: f64| {
            let [a, b] = [from, to].map(|t| ((0.5 + t) * RATE) as usize);
            out[a..b].iter().fold(0.0f32, |m, x| m.max(x.abs()))
        };
        for (n, place) in places.iter().enumerate() {
            let at = stretch * if timed && n == 2 { 1.0 } else { *place };
            assert!(loud(at, at + 0.02) > 0.1, "{n}");
            assert!(n == 0 || loud(at - 0.03, at - 0.006) < 0.05, "{n}");
        }
        s.undo();
        assert_eq!(s.document().tracks, before.tracks, "one step");
    }
}

/// From a file, with no clip made first: whole, or a piece to a key.
#[test]
fn a_file_goes_into_a_sampler_of_its_own_whole_or_cut_at_its_hits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Break.wav");
    // Four hits half a second apart, at another rate than the song's.
    let rate = 44_100;
    let x: Vec<f32> = (0..rate * 2)
        .map(|i| {
            let t = f64::from(i) / f64::from(rate);
            let t = t % 0.5;
            ((-t / 0.03).exp() * (std::f64::consts::TAU * 700.0 * t).sin() * 0.8) as f32
        })
        .collect();
    pcm(&path, &x, rate, &[]);
    let mut s = empty();
    let tracks = s.document().tracks.len();
    let zones = |s: &Session, t| {
        let state = instrument(s, t).state.clone().unwrap();
        Map::from_bytes(&state).unwrap().zones
    };
    let (_, whole, _) = s.sample_file(&path, false).unwrap();
    assert_eq!(s.document().track(whole).unwrap().name, "Break");
    assert_eq!(zones(&s, whole).len(), 1);
    let (_, cut, said) = s.sample_file(&path, true).unwrap();
    assert!(said.contains("4 pieces"), "{said}");
    for (n, z) in zones(&s, cut).iter().enumerate() {
        assert_eq!(usize::from(z.low), 36 + n);
        assert!((z.start as i64 - n as i64 * i64::from(rate) / 2).abs() < 200, "{n}: {}", z.start);
    }
    s.undo();
    s.undo();
    assert_eq!(s.document().tracks.len(), tracks, "a step each");
    // Nothing to cut is said, and makes no track.
    let hum = dir.path().join("Hum.wav");
    wav(&hum, 220.0, 1.0, 48_000, &[]);
    assert!(s.sample_file(&hum, true).is_err());
    assert_eq!(s.document().tracks.len(), tracks);
}

#[test]
fn a_take_that_was_never_a_file_is_an_instrument_too_and_is_saved_with_it() {
    let mut s = Session::new(Config::default());
    let (track, clip) = (TrackId(4), ClipId(40));
    let tone = |i: usize| (0.5 * (TAU * 220.0 * i as f64 / RATE).sin()) as f32;
    s.adopt_take(3, vec![(0..48_000).map(tone).collect()]);
    s.edit_all([
        TrackCommand::Add {
            id: track,
            kind: TrackKind::Audio,
            name: "Hum".into(),
        }
        .into(),
        ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::Take(3),
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT * 2,
            offset_samples: 0,
        }
        .into(),
    ]);
    let (_, new) = s.sample_clip(track, clip).unwrap();
    s.edit(ClipCommand::Remove { track, clip });
    note(&mut s, new, 69);
    let made = heard(&mut s);
    assert!((pitch(&made, 0.55, 0.9) / 440.0 - 1.0).abs() < 0.001);

    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("song.applause");
    s.save(&project).unwrap();
    let mut opened = Session::new(Config::default());
    opened.open(&project, &dir.path().join("work")).unwrap();
    let again = heard(&mut opened);
    let off = made
        .iter()
        .zip(&again)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(off < 1e-6, "it is off by {off}");
}

#[test]
fn a_sampler_with_nothing_of_its_own_plays_what_is_built_in() {
    let mut s = empty();
    s.edit_all([
        PluginCommand::Insert {
            track: T,
            slot: PluginSlot::Instrument,
            id: ProcessorId(7),
            plugin: PluginRef::Builtin(BuiltinId::Sampler),
        }
        .into(),
        PluginCommand::SetParam {
            track: T,
            slot: PluginSlot::Instrument,
            param: p::SOUND,
            value: 1.0,
        }
        .into(),
    ]);
    note(&mut s, T, 60);
    assert!(peak(&heard(&mut s)) > 0.01);
}
