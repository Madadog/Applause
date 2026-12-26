//! **A split is not heard.** A clip in two pieces plays what it played in one,
//! whichever way round and at whatever speed it is read, and wherever in the
//! song it is.

use applause_edit_shared as _;

use applause_edit::ops::clips::split;
use applause_model::clip::{AudioSource, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, TrackId};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime::BEAT;
const TRACK: TrackId = TrackId(900);
const CLIP: ClipId = ClipId(901);

/// Eight beats from beat 4 on, of a recording no two places of which are alike.
fn song(extra: Vec<Command>) -> Session {
    let mut s = Session::new(Config::default());
    let rate = f64::from(s.sample_rate());
    let sweep = |i: usize| {
        let t = i as f64 / rate;
        (0.4 * (std::f64::consts::TAU * (80.0 + 10.0 * t) * t).sin()) as f32
    };
    let long = (rate * 20.0) as usize;
    s.adopt_take(41, vec![(0..long).map(sweep).collect()]);
    s.edit_all([
        Command::from(TrackCommand::Add {
            id: TRACK,
            kind: TrackKind::Audio,
            name: "Gtr".into(),
        }),
        ClipCommand::AddAudio {
            track: TRACK,
            clip: CLIP,
            source: AudioSource::Take(41),
            start: BEAT * 4,
            len: BEAT * 8,
            offset_samples: 30_000,
        }
        .into(),
    ]);
    s.edit_all(extra);
    s
}

fn warp(stretch: f64, pitch_semitones: f64) -> Command {
    let (track, clip) = (TRACK, CLIP);
    let warp = ClipCommand::SetAudioWarp {
        track,
        clip,
        stretch,
        pitch_semitones,
    };
    warp.into()
}

fn backwards() -> Command {
    let (track, clip, reversed) = (TRACK, CLIP, true);
    let reverse = ClipCommand::SetAudioReverse {
        track,
        clip,
        reversed,
    };
    reverse.into()
}

/// Split at beat 7 as the knife does.
fn cut(s: &mut Session) {
    let (doc, rate) = (s.document(), s.sample_rate() as u32);
    let at = |t| doc.tempo.ticks_to_samples(t, rate);
    let cmds = split(doc, CLIP, BEAT * 7, ClipId(902), at);
    s.edit_all(cmds);
    assert_eq!(s.document().track(TRACK).unwrap().audio_clips.len(), 2);
}

/// How far the song is from itself once the clip has been split, at worst.
fn heard(extra: Vec<Command>) -> f32 {
    let mut s = song(extra);
    let (whole, _) = s.bounce(MusicalTime::ZERO, BEAT * 13);
    assert!(whole.iter().any(|x| x.abs() > 0.1), "nothing was played");
    cut(&mut s);
    let (pieces, _) = s.bounce(MusicalTime::ZERO, BEAT * 13);
    let apart = whole.iter().zip(&pieces).map(|(a, b)| (a - b).abs());
    apart.fold(0.0, f32::max)
}

#[test]
fn a_clip_goes_on_where_it_was_cut() {
    assert_eq!(heard(vec![]), 0.0);
    assert!(heard(vec![warp(1.25, 3.0)]) < 0.02, "at another speed");
}

#[test]
fn a_reversed_clip_goes_on_where_it_was_cut() {
    assert_eq!(heard(vec![backwards()]), 0.0);
    let slower = vec![warp(1.25, 3.0), backwards()];
    assert!(heard(slower) < 0.02, "at another speed");
}

#[test]
fn a_clip_after_a_change_of_tempo_goes_on_where_it_was_cut() {
    let tempo = |at: i64, bpm: f64| Command::from(TempoCommand::SetSegment { at: BEAT * at, bpm });
    let changes = || vec![tempo(3, 90.0), tempo(6, 171.0)];
    assert_eq!(heard(changes()), 0.0);
    let both = changes().into_iter().chain([backwards()]).collect();
    assert_eq!(heard(both), 0.0, "reversed");
}

/// Two renders of two pieces are not one of the whole to the sample, so what is
/// compared is where they read from.
#[test]
fn a_pitch_that_takes_no_time_moves_nothing() {
    let (track, clip, algo) = (TRACK, CLIP, StretchAlgo::Wsola);
    let keep = ClipCommand::SetAudioStretchAlgo { track, clip, algo };
    let mut s = song(vec![warp(2.0, 7.0), keep.into()]);
    cut(&mut s);
    let clips = &s.document().track(TRACK).unwrap().audio_clips;
    let tail = clips.iter().find(|c| c.id != CLIP).unwrap();
    let beat = f64::from(s.sample_rate()) / 2.0;
    assert_eq!(tail.offset_samples, 30_000 + (3.0 * beat / 2.0) as i64);
}
