//! **A clip stretched at its pitch**, as it is heard while the song plays and in a
//! file.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::{AudioSource, ClipCommand, StretchAlgo};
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
const HZ: f64 = 480.0;

/// A clip of the sine in `dir`, half as fast, at `start` for `len`.
fn on_the_track(
    clip: ClipId,
    dir: &tempfile::TempDir,
    (start, len): (MusicalTime, MusicalTime),
    offset_samples: i64,
    algo: StretchAlgo,
) -> [Command; 3] {
    let track = VOX;
    let source = AudioSource::File(dir.path().join("sine.wav"));
    [
        ClipCommand::AddAudio {
            track,
            clip,
            source,
            start,
            len,
            offset_samples,
        }
        .into(),
        ClipCommand::SetAudioWarp {
            track,
            clip,
            stretch: 2.0,
            pitch_semitones: 0.0,
        }
        .into(),
        ClipCommand::SetAudioStretchAlgo { track, clip, algo }.into(),
    ]
}

/// Two seconds of a sine played over four, at 120 bpm.
fn half_as_fast(algo: StretchAlgo) -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a folder");
    let path = dir.path().join("sine.wav");
    let turn = std::f64::consts::TAU * HZ / f64::from(RATE);
    let sine: Vec<f32> = (0..2 * RATE)
        .map(|i| (0.5 * (f64::from(i) * turn).sin()) as f32)
        .collect();
    applause_audio_file::write(&path, &sine, RATE).expect("write");
    let mut s = Session::new(Config {
        sample_rate: RATE as f32,
        max_block: BLOCK,
        ..Config::default()
    });
    s.edit_all([Command::from(TrackCommand::Add {
        id: VOX,
        kind: TrackKind::Audio,
        name: "Vox".into(),
    })]);
    s.edit_all(on_the_track(
        TAKE,
        &dir,
        (MusicalTime::ZERO, BAR * 2),
        0,
        algo,
    ));
    (s, dir)
}

/// Go on as an application does until nothing is waiting to be stretched.
fn wait(s: &mut Session) {
    while s.stretching() {
        s.poll();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// The left of two seconds of the song from its second second on, as it is played.
fn heard(s: &mut Session) -> Vec<f32> {
    s.transport(TransientCommand::Locate { at: BAR / 2 });
    s.transport(TransientCommand::Play);
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut out = Vec::new();
    while out.len() < 2 * RATE as usize {
        s.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    s.transport(TransientCommand::Stop);
    out
}

/// How often it goes up through nothing in a second.
fn pitch(x: &[f32]) -> f64 {
    let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f64 * f64::from(RATE) / x.len() as f64
}

#[test]
fn it_keeps_its_pitch_while_the_song_plays() {
    for algo in [StretchAlgo::Spectral, StretchAlgo::Wsola] {
        let (mut s, _dir) = half_as_fast(algo);
        // As a tape until then.
        assert!((pitch(&heard(&mut s)) - HZ / 2.0).abs() < 2.0);
        assert!(s.stretching());
        wait(&mut s);
        let hz = pitch(&heard(&mut s));
        assert!((hz - HZ).abs() < 6.0, "{algo:?}: {hz}");
    }
}

#[test]
fn a_file_has_what_was_heard() {
    let (mut s, _dir) = half_as_fast(StretchAlgo::Spectral);
    wait(&mut s);
    let live = heard(&mut s);
    let (file, _) = s.bounce(BAR / 2, BAR * 2);
    let off = |i: usize| (live[i] - file[i]).abs();
    let worst = (RATE as usize / 10..RATE as usize)
        .map(off)
        .fold(0.0, f32::max);
    assert!(worst < 1e-4, "{worst}");
}

#[test]
fn a_cut_is_not_heard() {
    let (mut s, dir) = half_as_fast(StretchAlgo::Spectral);
    wait(&mut s);
    let whole = heard(&mut s);
    let len = BAR;
    let mut both = vec![Command::from(ClipCommand::Resize {
        track: VOX,
        clip: TAKE,
        len,
    })];
    both.extend(on_the_track(
        ClipId(11),
        &dir,
        (BAR, BAR),
        RATE.into(),
        StretchAlgo::Spectral,
    ));
    s.edit_all(both);
    // At once, from what there is, and from what is made of the two afterwards.
    for _ in 0..2 {
        let cut = heard(&mut s);
        let off = whole.iter().zip(&cut).map(|(a, b)| (a - b).abs());
        // Not the first moment, in which a track that has just been made comes up.
        let worst = off.skip(RATE as usize / 10).fold(0.0, f32::max);
        assert!(worst < 1e-3, "{worst}");
        wait(&mut s);
    }
}
