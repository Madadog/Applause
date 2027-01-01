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

/// The song from its second second on, a block at a time, as a window that is open has
/// it: what is stretched arrives while it plays. `at` is what is done before each block,
/// and says when to stop.
fn live(s: &mut Session, mut at: impl FnMut(&mut Session, usize) -> bool) -> Vec<f32> {
    s.transport(TransientCommand::Locate { at: BAR / 2 });
    s.transport(TransientCommand::Play);
    let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
    let mut out = Vec::new();
    for i in 0.. {
        if at(s, i) {
            break;
        }
        s.poll();
        s.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    s.transport(TransientCommand::Stop);
    out
}

/// The furthest it goes from one sample to the next.
fn steepest(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// Everything about how long it is, in one edit, as a handle does it.
fn stretch(clip: ClipId, start: MusicalTime, len: MusicalTime, stretch: f64) -> [Command; 3] {
    let (track, pitch_semitones) = (VOX, 0.0);
    [
        ClipCommand::Move { track, clip, start }.into(),
        ClipCommand::Resize { track, clip, len }.into(),
        ClipCommand::SetAudioWarp {
            track,
            clip,
            stretch,
            pitch_semitones,
        }
        .into(),
    ]
}

/// How often it goes up through nothing in a second.
fn pitch(x: &[f32]) -> f64 {
    let ups = x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    ups as f64 * f64::from(RATE) / x.len() as f64
}

#[test]
fn it_keeps_its_pitch_while_the_song_plays() {
    for algo in [
        StretchAlgo::Spectral,
        StretchAlgo::Voice,
        StretchAlgo::Wsola,
    ] {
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

/// A clip is stretched while it is heard. It goes on as it was until it is there, and
/// then it is as it is to be: never silent, never at another pitch, and with no click
/// where the one goes over into the other.
#[test]
fn a_clip_stretched_while_it_plays_is_never_at_another_pitch_on_the_way() {
    let (mut s, _dir) = half_as_fast(StretchAlgo::Spectral);
    wait(&mut s);
    let len = BAR * 2;
    let mut there = None;
    let sound = live(&mut s, |s, i| {
        if i == 40 {
            // By its left end, and to where the tone is in the middle of a turn.
            s.edit_all(stretch(TAKE, MusicalTime(501), len - MusicalTime(501), 1.9));
            assert!(s.stretching());
        }
        if i > 40 && !s.stretching() {
            there.get_or_insert(i);
        }
        if there.is_none() {
            // As fast as it is played, or the clip as it was would be over first.
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        there.is_some_and(|there| i > there + 60)
    });
    let settled = &sound[RATE as usize / 10..];
    for (i, part) in settled.chunks_exact(RATE as usize / 10).enumerate() {
        let hz = pitch(part);
        assert!((hz - HZ).abs() < 25.0, "{hz} Hz in tenth {i}");
        assert!(part.iter().any(|x| x.abs() > 0.3), "nothing in tenth {i}");
    }
    let own = (std::f64::consts::TAU * HZ / f64::from(RATE)) as f32 * 0.5;
    assert!(
        steepest(settled) < own * 1.5,
        "{} and {own}",
        steepest(settled)
    );
}

/// Whether anything is heard at each of these places.
fn sounds<const N: usize>(s: &mut Session, places: [MusicalTime; N]) -> [bool; N] {
    places.map(|at| {
        s.transport(TransientCommand::Locate { at });
        s.transport(TransientCommand::Play);
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        // A few on the way there, in which what was heard before goes.
        for _ in 0..12 {
            s.render(&mut l, &mut r);
        }
        s.transport(TransientCommand::Stop);
        l.iter().any(|x| x.abs() > 0.1)
    })
}

/// What was changed at once is heard to change at once: no piece of a loop is stretched
/// while the next is not yet.
#[test]
fn clips_that_are_stretched_together_are_heard_to_change_together() {
    let (mut s, dir) = half_as_fast(StretchAlgo::Spectral);
    let other = ClipId(11);
    let away = (BAR * 3, BAR);
    s.edit_all(on_the_track(
        other,
        &dir,
        away,
        48_000,
        StretchAlgo::Spectral,
    ));
    wait(&mut s);
    // Inside each of them as it was, where neither is afterwards.
    let places = [BAR + BAR / 4, BAR * 3 + BAR / 4];
    assert_eq!(sounds(&mut s, places), [true, true]);
    let first = stretch(TAKE, MusicalTime::ZERO, BAR, 1.01).into_iter();
    s.edit_all(first.chain(stretch(other, BAR + BAR / 2, BAR / 2, 1.01)));
    while s.stretching() {
        let now = sounds(&mut s, places);
        assert_eq!(now[0], now[1], "one has changed and the other has not");
        s.poll();
    }
    assert_eq!(sounds(&mut s, places), [false, false]);
    let theirs = [BAR / 2, BAR + BAR / 2 + BAR / 4];
    assert_eq!(sounds(&mut s, theirs), [true, true]);
}

#[test]
fn a_clip_moved_or_muted_while_it_waits_is_moved_or_muted_at_once() {
    let (mut s, _dir) = half_as_fast(StretchAlgo::Spectral);
    wait(&mut s);
    let (track, clip) = (VOX, TAKE);
    let bars = [0, 1, 2, 3].map(|bar| BAR * bar + BAR / 2);
    s.edit_all(stretch(TAKE, MusicalTime::ZERO, BAR * 3, 3.0));
    assert_eq!(
        sounds(&mut s, bars),
        [true, true, false, false],
        "as it was"
    );
    s.edit(ClipCommand::Move {
        track,
        clip,
        start: BAR,
    });
    assert_eq!(sounds(&mut s, bars), [false, true, true, false]);
    s.edit(ClipCommand::SetMuted {
        track,
        clip,
        muted: true,
    });
    assert_eq!(sounds(&mut s, bars), [false; 4]);
    s.edit(ClipCommand::SetMuted {
        track,
        clip,
        muted: false,
    });
    wait(&mut s);
    assert_eq!(sounds(&mut s, bars), [false, true, true, true]);
}

/// A file does not wait and is not what was heard meanwhile.
#[test]
fn a_file_written_while_a_clip_waits_has_the_clip_as_it_is_to_be() {
    let (mut s, _dir) = half_as_fast(StretchAlgo::Spectral);
    wait(&mut s);
    s.edit_all(stretch(TAKE, MusicalTime::ZERO, BAR * 3, 3.0));
    assert!(s.stretching());
    let (at_once, _) = s.bounce(MusicalTime::ZERO, BAR * 3);
    wait(&mut s);
    let (later, _) = s.bounce(MusicalTime::ZERO, BAR * 3);
    assert_eq!(at_once, later);
    assert!(
        at_once[5 * RATE as usize..].iter().any(|x| x.abs() > 0.3),
        "to its new end"
    );
}

/// The volume line is drawn on the recording: half as fast, a moment of it is heard twice as
/// late, and the line with it, in blocks of any size.
#[test]
fn a_volume_line_is_stretched_with_the_sound() {
    use applause_model::levels::{Level, Levels};
    for algo in [StretchAlgo::Resample, StretchAlgo::Spectral] {
        let (mut s, _dir) = half_as_fast(algo);
        let point = |at, db| Level { at, db };
        let levels = Levels::of(vec![point(0.95, 0.0), point(1.0, -20.0)]);
        s.edit(ClipCommand::SetAudioLevels { track: VOX, clip: TAKE, levels });
        wait(&mut s);
        let out = heard(&mut s);
        let peak = |from: f64| {
            let from = (from * f64::from(RATE)) as usize;
            out[from..from + 2_000].iter().fold(0.0f32, |m, x| m.max(x.abs()))
        };
        // From the second second on: 0.95 is heard at 1.9 and 1.0 at 2.0.
        let (before, after) = (peak(0.8), peak(1.05));
        assert!((before / after - 10.0).abs() < 0.3, "{algo:?}: {before} {after}");
        let half = peak(0.94) / before;
        assert!((0.25..0.45).contains(&half), "{algo:?}: half way down: {half}");

        s.transport(TransientCommand::Locate { at: BAR / 2 });
        s.transport(TransientCommand::Play);
        let (mut l, mut r) = ([0.0f32; 100], [0.0f32; 100]);
        let mut small = Vec::new();
        while small.len() < out.len() {
            s.render(&mut l, &mut r);
            small.extend_from_slice(&l);
        }
        // How it comes in after a jump is as long as a block.
        let both = out.iter().zip(&small).skip(RATE as usize / 2);
        let far = both.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(far < 1e-4, "{algo:?}: {far}");
    }
}
