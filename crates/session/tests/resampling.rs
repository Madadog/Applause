//! **How carefully an audio clip is read**, as the project has it and as a clip has it
//! for itself: in the song while it plays and in a file.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::{AudioSource, Care, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::{Command, TransientCommand};
use applause_session::Session;
use applause_time::MusicalTime;

const RATE: u32 = 48_000;
const BLOCK: usize = 256;
const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);
const VOX: TrackId = TrackId(1);
const TAKE: ClipId = ClipId(10);

/// Two seconds of a sawtooth of 700 Hz, which has something at the top, as a clip a
/// bar long: `stretch` times as long as it was and `pitch` semitones up.
fn song(stretch: f64, pitch: f64, algo: StretchAlgo) -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("saw.wav");
    let turn = 700.0 / f64::from(RATE);
    let saw = (0..4 * RATE).map(|i| ((f64::from(i) * turn).fract() * 0.8 - 0.4) as f32);
    applause_audio_file::write(&path, &saw.collect::<Vec<_>>(), RATE).expect("write");
    let mut s = Session::new(Config {
        sample_rate: RATE as f32,
        max_block: BLOCK,
        ..Config::default()
    });
    let (track, clip) = (VOX, TAKE);
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: VOX,
            kind: TrackKind::Audio,
            name: "Vox".into(),
        }),
        ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::File(path),
            start: MusicalTime::ZERO,
            len: BAR,
            offset_samples: 0,
        }
        .into(),
        ClipCommand::SetAudioWarp {
            track,
            clip,
            stretch,
            pitch_semitones: pitch,
        }
        .into(),
        ClipCommand::SetAudioStretchAlgo { track, clip, algo }.into(),
    ]);
    (s, dir)
}

fn whole(care: Care) -> [Command; 1] {
    [ClipCommand::SetResampling { care }.into()]
}

fn its_own(care: Option<Care>) -> [Command; 1] {
    let (track, clip) = (VOX, TAKE);
    [ClipCommand::SetAudioResampling { track, clip, care }.into()]
}

fn file(s: &mut Session) -> Vec<f32> {
    s.bounce(MusicalTime::ZERO, BAR).0
}

/// The left of the first second of the song, as it is played.
fn heard(s: &mut Session) -> Vec<f32> {
    s.transport(TransientCommand::Locate {
        at: MusicalTime::ZERO,
    });
    s.transport(TransientCommand::Play);
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut out = Vec::new();
    while out.len() < RATE as usize {
        s.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    s.transport(TransientCommand::Stop);
    out
}

/// Go on as an application does until nothing is waiting to be stretched.
fn wait(s: &mut Session) {
    while s.stretching() {
        s.poll();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// The most that two of them are apart, but for the first moment, in which a track that
/// has just been made comes up.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let off = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    off.skip(RATE as usize / 10).fold(0.0, f32::max)
}

#[test]
fn a_clip_is_read_as_the_project_says_unless_it_says_itself() {
    let (mut s, _dir) = song(0.9, 0.0, StretchAlgo::Resample);
    let usual = file(&mut s);
    s.edit_all(whole(Care::Vintage));
    let vintage = file(&mut s);
    assert_ne!(vintage, usual);
    s.edit_all(its_own(Some(Care::Dull)));
    let dull = file(&mut s);
    assert!(dull != vintage && dull != usual);
    // It stays with that whatever the project does.
    s.edit_all(whole(Care::Best));
    assert_eq!(file(&mut s), dull);
    s.edit_all(its_own(None));
    assert_eq!(file(&mut s), usual);
    // And all of it can be undone.
    for _ in 0..3 {
        s.undo();
    }
    assert_eq!(file(&mut s), vintage);
}

#[test]
fn what_is_heard_is_what_is_in_the_file() {
    let (mut s, _dir) = song(1.0, 3.0, StretchAlgo::Resample);
    for care in Care::ALL {
        s.edit_all(whole(care));
        let (live, file) = (heard(&mut s), file(&mut s));
        let worst = apart(&live, &file);
        assert!(worst < 1e-4, "{care:?}: {worst}");
    }
}

#[test]
fn a_recording_at_its_own_speed_is_a_copy_whatever_is_chosen() {
    let (mut s, _dir) = song(1.0, 0.0, StretchAlgo::Resample);
    let usual = file(&mut s);
    for care in Care::ALL {
        s.edit_all(whole(care));
        assert_eq!(file(&mut s), usual, "{care:?}");
        s.edit_all(its_own(Some(care)));
        assert_eq!(file(&mut s), usual, "{care:?}");
    }
}

#[test]
fn stretched_at_its_own_pitch_it_is_not_made_again() {
    let (mut s, _dir) = song(1.2, 0.0, StretchAlgo::Spectral);
    wait(&mut s);
    let usual = file(&mut s);
    s.edit_all(whole(Care::Vintage));
    s.poll();
    s.poll();
    assert!(!s.stretching());
    assert_eq!(file(&mut s), usual);
}

#[test]
fn stretched_and_at_another_pitch_it_is_read_as_it_is_told() {
    for algo in [StretchAlgo::Spectral, StretchAlgo::Wsola] {
        let (mut s, _dir) = song(1.2, 5.0, algo);
        let usual = file(&mut s);
        wait(&mut s);
        let mut before = heard(&mut s);
        for care in [Care::Vintage, Care::Dull, Care::Best] {
            s.edit_all(whole(care));
            // Until it has been made again it is what it was, and not a tape.
            let worst = apart(&heard(&mut s), &before);
            assert!(worst < 1e-4, "{care:?}: {worst} meanwhile");
            wait(&mut s);
            let (live, file) = (heard(&mut s), file(&mut s));
            let worst = apart(&live, &file);
            assert!(worst < 1e-4, "{care:?}: {worst}");
            assert!(apart(&live, &before) > 1e-3, "{care:?} is what it was");
            assert_eq!(file == usual, care == Care::Best, "{care:?}");
            before = live;
        }
    }
}
