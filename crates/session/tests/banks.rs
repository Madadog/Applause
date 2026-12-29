//! **Out of a SoundFont and into a song**: an instrument of one in the sampler,
//! a recording of one as a clip, and the files that are made for them, with a
//! small bank written here.

use applause_session_shared as _;

use std::path::{Path, PathBuf};

use applause_model::clip::AudioSource;
use applause_model::ids::TrackId;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::banks::testing::{small, Bank};
use applause_session::banks::{self, Inside};
use applause_session::sampler::map::{Looped, Map, Shown};
use applause_session::samples::Place;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const KEYS: TrackId = TrackId(1);
const VOICE: TrackId = TrackId(2);

struct Rig {
    dir: tempfile::TempDir,
    bank: PathBuf,
    session: Session,
}

fn rig(bank: &Bank) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Small.sf2");
    bank.write(&path).unwrap();
    let mut session = Session::new(Config::default());
    session.set_unpacked_dir(Some(dir.path().join("unpacked")));
    for (id, kind) in [(KEYS, TrackKind::Midi), (VOICE, TrackKind::Audio)] {
        session.edit(TrackCommand::Add {
            id,
            kind,
            name: format!("{kind:?}"),
        });
    }
    Rig {
        dir,
        bank: path,
        session,
    }
}

impl Rig {
    fn place(&self, what: Inside, name: &str) -> PathBuf {
        banks::place(&self.bank, what, name)
    }

    fn sample(&mut self, what: Inside, place: Place) -> Result<String, String> {
        let path = self.place(what, "whatever");
        let done = self.session.sample(KEYS, &[path], place);
        done.map(|(_, said)| said)
    }

    /// The map in the sampler and the files it plays.
    fn sampler(&self) -> (Map, Vec<PathBuf>) {
        let track = self.session.document().track(KEYS).unwrap();
        let sampler = track.instrument.as_ref().unwrap();
        let files = sampler.sounds.iter().map(|s| match s {
            AudioSource::File(path) => path.clone(),
            other => panic!("{other:?}"),
        });
        let map = Map::from_bytes(sampler.state.as_deref().unwrap()).unwrap();
        (map, files.collect())
    }

    fn unpacked(&self) -> Vec<String> {
        names(&self.dir.path().join("unpacked/Small"))
    }
}

/// What is in a folder.
fn names(folder: &Path) -> Vec<String> {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<String> = all
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_instrument_goes_into_the_sampler_with_its_recordings_in_files_of_their_own() {
    let mut rig = rig(&small());
    let said = rig.sample(Inside::Instrument(48), Place::Anew).unwrap();
    assert_eq!(
        said,
        "String Ensemble, from Small.sf2: 2 zones; left out: its reverb and chorus"
    );
    let (map, files) = rig.sampler();
    assert_eq!(rig.unpacked(), ["Cello C3.wav", "Violin A4.wav"]);
    assert_eq!(files[0].file_name().unwrap(), "Cello C3.wav");
    assert_eq!((map.zones.len(), map.shown), (2, Shown::Zones));
    let cello = &map.zones[0];
    assert_eq!((cello.root, cello.looped), (48, Looped::Forward));
    assert_eq!((map.sounds[0].frames, map.sounds[0].rate), (44_100, 44_100));
    // A file of its own says what it is to anybody, and is in stereo.
    let info = applause_audio_file::WavReader::open(&files[0])
        .unwrap()
        .info();
    assert_eq!((info.channels, info.bits), (2, 16));
    let marks = applause_audio_file::marks(&files[0]).unwrap();
    assert_eq!((marks.root, marks.loops.len()), (Some((48, 0.0)), 1));
    rig.session.undo();
    let track = rig.session.document().track(KEYS).unwrap();
    assert!(track.instrument.is_none(), "one step, and it is gone");
}

#[test]
fn a_recording_is_written_once_and_never_over_another_file() {
    let mut rig = rig(&small());
    rig.sample(Inside::Instrument(40), Place::Anew).unwrap();
    let (_, first) = rig.sampler();
    let written = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
    let when = written(&first[0]);
    rig.sample(Inside::Instrument(48), Place::Anew).unwrap();
    assert_eq!(rig.unpacked(), ["Cello C3.wav", "Violin A4.wav"]);
    assert_eq!(written(&first[0]), when);
    // Somebody made something else of it since.
    std::fs::write(&first[0], b"mine").unwrap();
    rig.sample(Inside::Instrument(40), Place::Anew).unwrap();
    let all = ["Cello C3.wav", "Violin A4 2.wav", "Violin A4.wav"];
    assert_eq!(rig.unpacked(), all);
    assert_eq!(std::fs::read(&first[0]).unwrap(), b"mine");
    assert_eq!(rig.sampler().1[0].file_name().unwrap(), "Violin A4 2.wav");
}

#[test]
fn one_recording_goes_beside_what_is_there_or_onto_a_key_with_the_note_it_has() {
    let mut rig = rig(&small());
    let said = rig.sample(Inside::Sound(2), Place::Anew).unwrap();
    assert_eq!(said, "Violin A4: A4, as the file says");
    let (map, _) = rig.sampler();
    let zone = &map.zones[0];
    assert_eq!((zone.root, zone.looped), (69, Looped::Forward));
    assert_eq!((zone.loop_start, zone.loop_end), (22_050, 44_100));
    // Which is middle C, whatever its name sounds like.
    let mut bank = small();
    bank.samples[2].name = "Pluck E2";
    bank.samples[2].root = 60;
    let mut rig = self::rig(&bank);
    rig.sample(Inside::Sound(2), Place::Anew).unwrap();
    assert_eq!(rig.sampler().0.zones[0].root, 60);
    rig.sample(Inside::Sound(3), Place::Keys(36)).unwrap();
    let (map, files) = rig.sampler();
    assert_eq!((map.zones.len(), files.len()), (2, 2));
    assert!(map.zones.iter().any(|z| (z.low, z.high) == (36, 36)));
}

#[test]
fn a_recording_becomes_a_clip_as_long_as_it_is() {
    let mut rig = rig(&small());
    let path = rig.place(Inside::Sound(0), "Cello C3");
    let at = MusicalTime::BEAT;
    rig.session.import_audio(VOICE, &path, at).unwrap();
    let clips = &rig.session.document().track(VOICE).unwrap().audio_clips;
    let AudioSource::File(file) = &clips[0].source else {
        panic!("{:?}", clips[0].source);
    };
    assert!(file.ends_with("unpacked/Small/Cello C3.wav"), "{file:?}");
    // A second, at two beats in one.
    assert_eq!(clips[0].len, MusicalTime::BEAT * 2);
}

#[test]
fn what_a_bank_calls_a_recording_does_not_lead_anywhere_else() {
    let mut bank = small();
    bank.samples[2].name = "../../evil";
    bank.samples[3].name = ".";
    bank.samples[4].name = "a:b*c?\"<|>";
    let mut rig = rig(&bank);
    for n in [2, 3, 4] {
        rig.sample(Inside::Sound(n), Place::Beside).unwrap();
    }
    assert_eq!(
        rig.unpacked(),
        ["_._.._evil.wav", "_.wav", "a_b_c_____.wav"]
    );
    assert_eq!(names(rig.dir.path()), ["Small.sf2", "unpacked"]);
}

#[test]
fn what_is_not_there_is_said_and_nothing_is_changed() {
    let mut rig = rig(&small());
    let before = rig.session.document().clone();
    for (what, why) in [
        (
            Inside::Instrument(77),
            "Small.sf2: there is no such instrument in it",
        ),
        (Inside::Sound(1), "whatever.wav: it is not in the bank"),
        (Inside::Sound(99), "whatever.wav: it is not in the bank"),
    ] {
        assert_eq!(rig.sample(what, Place::Anew).unwrap_err(), why);
    }
    std::fs::write(&rig.bank, b"RIFF nothing much").unwrap();
    let why = rig.sample(Inside::Sound(2), Place::Anew).unwrap_err();
    assert!(why.starts_with("Small.sf2: "), "{why}");
    rig.session.set_unpacked_dir(None);
    small().write(&rig.bank).unwrap();
    let why = rig.sample(Inside::Instrument(48), Place::Anew).unwrap_err();
    assert_eq!(why, "there is no folder to unpack it into");
    assert_eq!(*rig.session.document(), before);
}

#[test]
fn a_path_into_a_bank_says_what_it_leads_to() {
    let bank = Path::new("/sounds/My Bank.SF2");
    for what in [Inside::Instrument(16_384), Inside::Sound(12)] {
        let path = banks::place(bank, what, "Bass/Lead");
        assert_eq!(banks::inside(&path), Some((bank.to_path_buf(), what)));
        assert_eq!(path.file_stem().unwrap(), "Bass_Lead");
    }
    for path in ["/sounds/My Bank.sf2", "/a/sample 1/b.wav", "b.wav", "/"] {
        assert_eq!(banks::inside(Path::new(path)), None);
    }
}
