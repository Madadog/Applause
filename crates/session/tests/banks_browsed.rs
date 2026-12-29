//! **A SoundFont as a browser sees it**: listed like a folder, pictured, heard
//! before anything is done with it, and unpacked whole.

use applause_session_shared as _;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::banks::testing::{small, Bank};
use applause_session::banks::{self, Inside, Unpacking};
use applause_session::library::{Library, Listing, Part, Request, Shelf};
use applause_session::samples::Place;
use applause_session::thumbs::Picture;
use applause_session::{Config, Preview, Session, Sound, Stage};

const RATE: usize = 48_000;

fn rig(bank: &Bank) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Small.sf2");
    bank.write(&path).unwrap();
    (dir, path)
}

fn list(dir: &Path, deep: bool) -> Listing {
    let mut library = Library::default();
    library.ask(Request {
        shelf: Shelf::Samples,
        dir: dir.to_path_buf(),
        deep,
        also: Vec::new(),
        lengths: true,
    });
    let until = Instant::now() + Duration::from_secs(20);
    while Instant::now() < until {
        match library.poll() {
            Some(listing) if listing.done => return listing,
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    panic!("never finished")
}

#[test]
fn a_bank_is_gone_into_like_a_folder_and_lists_instruments_and_then_recordings() {
    let (dir, bank) = rig(&small());
    for deep in [false, true] {
        let outside = list(dir.path(), deep);
        let [it] = &outside.items[..] else {
            panic!("{outside:?}")
        };
        assert_eq!((it.name.as_str(), it.folder), ("Small", true));
    }
    let inside = list(&bank, false);
    let names: Vec<_> = inside.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Solo Violin",
            "String Ensemble",
            "Small Kit",
            "Cello C3",
            "Kick",
            "Snare",
            "Violin A4"
        ]
    );
    let cello = &inside.items[3];
    let goes_round = true;
    assert_eq!(
        cello.part,
        Some(Part::Recording {
            key: 48,
            goes_round
        })
    );
    assert_eq!(cello.seconds, Some(1.0));
    assert_eq!(
        cello.which.path,
        banks::place(&bank, Inside::Sound(0), "Cello C3")
    );
    assert!(cello.which.size > 0 && cello.which.modified.is_some());
    assert!(inside.items.iter().all(|i| !i.folder));
}

#[test]
fn a_bank_that_cannot_be_read_says_why() {
    let (_dir, bank) = rig(&small());
    std::fs::write(&bank, b"RIFF, or so it says").unwrap();
    let listing = list(&bank, false);
    assert_eq!(listing.items, []);
    assert!(listing.wrong.unwrap().starts_with("Small.sf2: "));
}

#[test]
fn what_is_in_a_bank_has_a_picture() {
    let (_dir, bank) = rig(&small());
    let of = |what, name: &str| Picture::of(&banks::place(&bank, what, name));
    let cello = of(Inside::Sound(0), "Cello C3");
    assert!(cello.facts().starts_with("1.0 s, "), "{}", cello.facts());
    let Picture::Wave(wave) = cello else {
        panic!("{cello:?}")
    };
    assert!(wave.columns.iter().any(|c| c.1 > 0.3));

    let strings = of(Inside::Instrument(48), "String Ensemble");
    assert_eq!(strings.facts(), "2 recordings, C-1 to G9");
    let Picture::Keys(keys) = strings else {
        panic!("{strings:?}")
    };
    assert_eq!(keys.zones, [([0, 59], [0, 127]), ([60, 127], [0, 127])]);

    let gone = of(Inside::Instrument(7), "Not there");
    assert!(matches!(gone, Picture::Broken(_)), "{gone:?}");
}

fn run(s: &mut Session, seconds: f64) -> Vec<f32> {
    let mut out = Vec::new();
    while out.len() < (seconds * RATE as f64) as usize {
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

fn session() -> Session {
    Session::new(Config {
        sample_rate: RATE as f32,
        ..Config::default()
    })
}

#[test]
fn a_recording_that_goes_round_is_held_and_one_that_does_not_is_not() {
    let (_dir, bank) = rig(&small());
    let mut s = session();
    let hear = |s: &mut Session, n, name: &str| {
        let sound = Sound::Audio(banks::place(&bank, Inside::Sound(n), name));
        s.preview(Preview::of(sound));
        s.settle_preview();
    };
    hear(&mut s, 0, "Cello C3");
    run(&mut s, 0.7);
    assert!((s.previewing().unwrap().position - 0.7).abs() < 0.02);
    // Its second half goes round, and the line over its picture with it.
    let on = run(&mut s, 1.0);
    let steady = |s: &[f32]| peak(&s[..RATE / 10]) / peak(&s[s.len() - RATE / 10..]);
    assert!((steady(&on) - 1.0).abs() < 0.05, "{}", steady(&on));
    let at = s.previewing().unwrap().position;
    assert!((at - 0.7).abs() < 0.03, "{at}");
    run(&mut s, 1.5);
    assert_eq!(s.previewing(), None, "and is over");

    hear(&mut s, 3, "Kick");
    assert!(peak(&run(&mut s, 0.1)) > 0.1);
    run(&mut s, 0.3);
    assert_eq!(s.previewing(), None);
}

#[test]
fn an_instrument_is_heard_by_a_few_notes_of_its_own() {
    let (_dir, bank) = rig(&small());
    let mut s = session();
    for (n, name) in [
        (48, "String Ensemble"),
        (40, "Solo Violin"),
        (16_384, "Small Kit"),
    ] {
        let sound = Sound::Instrument(banks::place(&bank, Inside::Instrument(n), name));
        s.preview(Preview::of(sound.clone()));
        s.settle_preview();
        assert!(peak(&run(&mut s, 0.4)) > 0.05, "{name}");
        let now = s.previewing().unwrap();
        assert_eq!((now.sound, now.stage), (sound, Stage::Playing));
        s.stop_preview();
        run(&mut s, 0.2);
    }
    let gone = Sound::Instrument(banks::place(&bank, Inside::Instrument(7), "Gone"));
    s.preview(Preview::of(gone));
    s.settle_preview();
    let now = s.previewing().unwrap();
    assert!(matches!(now.stage, Stage::Failed(_)), "{:?}", now.stage);
}

#[test]
fn all_the_recordings_of_a_bank_are_unpacked_into_a_folder() {
    let (dir, bank) = rig(&small());
    let mut all = Unpacking::begin(&bank, dir.path()).unwrap();
    all.settle();
    let into = dir.path().join("Small");
    let said = format!("4 recordings are in {}", into.display());
    assert_eq!(all.over(), Some(said));
    assert_eq!(all.over(), None, "which is said once");
    let mut names: Vec<_> = std::fs::read_dir(&into)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["Cello C3.wav", "Kick.wav", "Snare.wav", "Violin A4.wav"]
    );
}

#[test]
fn one_whose_samples_are_packed_is_used_like_any_other() {
    let ogg = include_bytes!("../../audio-file/tests/sounds/loop.ogg");
    let packed = Some(ogg.to_vec());
    let (dir, plain) = rig(&Bank { packed, ..small() });
    let bank = dir.path().join("Small.sf3");
    std::fs::rename(plain, &bank).unwrap();
    let outside = list(dir.path(), false);
    assert_eq!((outside.items.len(), outside.items[0].folder), (1, true));
    let inside = list(&bank, false);
    let names: Vec<_> = inside.items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names[..3], ["Solo Violin", "String Ensemble", "Small Kit"]);
    assert!(inside.items[3..].iter().all(|i| i.seconds > Some(0.0)));

    let kick = banks::place(&bank, Inside::Sound(3), "Kick");
    let Picture::Wave(wave) = Picture::of(&kick) else {
        panic!("it has no picture")
    };
    assert!(wave.columns.iter().any(|c| c.1 > 0.1));
    let strings = banks::place(&bank, Inside::Instrument(48), "String Ensemble");
    let mut s = session();
    for sound in [Sound::Audio(kick), Sound::Instrument(strings.clone())] {
        s.preview(Preview::of(sound.clone()));
        s.settle_preview();
        assert!(peak(&run(&mut s, 0.1)) > 0.02, "{sound:?}");
        s.stop_preview();
        run(&mut s, 0.2);
    }

    s.set_unpacked_dir(Some(dir.path().join("unpacked")));
    let keys = TrackId(1);
    s.edit(TrackCommand::Add {
        id: keys,
        kind: TrackKind::Midi,
        name: "Keys".into(),
    });
    let (_, said) = s.sample(keys, &[strings], Place::Anew).unwrap();
    assert!(
        said.starts_with("String Ensemble, from Small.sf3: 2 zones"),
        "{said}"
    );
    let file = dir.path().join("unpacked/Small/Cello C3.wav");
    let (sides, _) = applause_audio_file::read_channels(&file).unwrap();
    assert_eq!(sides.len(), 2);
    assert!(peak(&sides[0]) > 0.1);
}
