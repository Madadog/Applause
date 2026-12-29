//! **Every kind of sound file, all the way**: found by the library, pictured,
//! heard in the browser, put on a track and in a sampler, saved, and opened
//! again where the files never were. The files are `applause-audio-file`'s, a
//! tone of a hundred samples packed by other people's encoders.

use applause_session_shared as _;

use std::path::{Path, PathBuf};

use applause_model::clip::AudioSource;
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::library::Shelf;
use applause_session::samples::{Place, ENDINGS};
use applause_session::thumbs::Picture;
use applause_session::{Config, Preview, Session, Sound, Stage};
use applause_time::MusicalTime;

const FILES: [&str; 9] = [
    "loop.mp3",
    "loop.ogg",
    "loop.opus",
    "loop.m4a",
    "alac.m4a",
    "loop.flac",
    "alac.caf",
    "ms.wav",
    "ima4.caf",
];
const KEYS: TrackId = TrackId(1);

fn sounds() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../audio-file/tests/sounds")
}

fn heard(s: &mut Session) -> Vec<f32> {
    s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * FILES.len() as i64)
        .0
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, x| m.max(x.abs()))
}

#[test]
fn a_song_of_every_kind_plays_the_same_out_of_its_package() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("sounds");
    std::fs::create_dir(&from).unwrap();
    let mut s = Session::new(Config::default());
    for (n, name) in FILES.iter().enumerate() {
        std::fs::copy(sounds().join(name), from.join(name)).unwrap();
        // One after another, a beat to each.
        let at = MusicalTime::BEAT * n as i64;
        s.import_audio(TrackId(0), &from.join(name), at).unwrap();
    }
    let made = heard(&mut s);
    for (n, name) in FILES.iter().enumerate() {
        let loud = peak(&made[24_000 * n + 1_000..][..4_000]);
        assert!((0.3..1.0).contains(&loud), "{name} is heard: {loud}");
    }
    let project = dir.path().join("song.applause");
    s.save(&project).unwrap();
    drop(s);
    std::fs::remove_dir_all(&from).unwrap();

    let mut opened = Session::new(Config::default());
    opened.open(&project, &dir.path().join("work")).unwrap();
    assert!(opened.missing_audio().is_empty());
    let again = heard(&mut opened);
    assert_eq!(made, again);
    // Each is packed as it was, byte for byte.
    for clip in opened.document().tracks.iter().flat_map(|t| &t.audio_clips) {
        let AudioSource::File(path) = &clip.source else {
            panic!("{:?}", clip.source)
        };
        let name = path.file_name().unwrap();
        let was = std::fs::read(sounds().join(name)).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), was, "{name:?}");
    }
}

#[test]
fn the_browser_finds_pictures_and_plays_every_kind() {
    for name in FILES {
        let path = sounds().join(name);
        assert!(Shelf::Samples.takes(&path), "{name}");
        let Picture::Wave(w) = Picture::of(&path) else {
            panic!("{name}: {:?}", Picture::of(&path))
        };
        assert!((0.18..0.21).contains(&w.seconds), "{name}: {}", w.seconds);
        let high = w.columns.iter().map(|c| c.1).fold(0.0, f32::max);
        assert!((0.4..0.8).contains(&high), "{name}: {high}");

        let mut s = Session::new(Config::default());
        s.preview(Preview::of(Sound::Audio(path)));
        s.settle_preview();
        let (mut l, mut r) = ([0.0; 4096], [0.0; 4096]);
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            s.render(l, r);
        }
        assert!(peak(&l) > 0.1, "{name}");
        let failed = matches!(s.previewing().map(|p| p.stage), Some(Stage::Failed(_)));
        assert!(!failed, "{name}");
    }
}

#[test]
fn a_folder_of_every_kind_goes_into_a_sampler() {
    let mut s = Session::new(Config::default());
    s.edit(TrackCommand::Add {
        id: KEYS,
        kind: TrackKind::Midi,
        name: "Keys".into(),
    });
    let (_, said) = s.sample(KEYS, &[sounds()], Place::Anew).unwrap();
    assert!(!said.contains("left out"), "{said}");
    let map = s.document().track(KEYS).unwrap();
    let count = std::fs::read_dir(sounds()).unwrap().count();
    assert_eq!(map.instrument.as_ref().unwrap().sounds.len(), count);
}

#[test]
fn what_is_not_a_sound_is_told_apart_by_what_is_in_it() {
    let dir = tempfile::tempdir().unwrap();
    for ending in ENDINGS {
        let path = dir.path().join(format!("a.{ending}"));
        std::fs::write(&path, vec![b'x'; 3_000]).unwrap();
        assert!(matches!(Picture::of(&path), Picture::Broken(_)));
        let mut s = Session::new(Config::default());
        assert!(s
            .import_audio(TrackId(0), &path, MusicalTime::ZERO)
            .is_err());
        // And one of another kind than it is called is what it is.
        std::fs::copy(sounds().join("loop.mp3"), &path).unwrap();
        assert!(matches!(Picture::of(&path), Picture::Wave(_)));
        let mut s = Session::new(Config::default());
        s.import_audio(TrackId(0), &path, MusicalTime::ZERO)
            .unwrap();
    }
}
