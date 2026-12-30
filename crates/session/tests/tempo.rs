//! **The tempo changed under a song that is playing**, or standing still: where
//! it is in the music stays, and nothing clicks.

use applause_session_shared as _;

use applause_engine::Config;
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::transport::TransportCommand;
use applause_model::{Command, TransientCommand};
use applause_session::Session;
use applause_time::MusicalTime;

const B: MusicalTime = MusicalTime::BEAT;
const BLOCK: usize = 64;
const RATE: u32 = 48_000;

fn tempo(bpm: f64) -> Command {
    let at = MusicalTime::ZERO;
    TempoCommand::SetSegment { at, bpm }.into()
}

fn session() -> Session {
    Session::new(Config {
        sample_rate: RATE as f32,
        ..Config::default()
    })
}

/// So many blocks, and what came out on the left.
fn play(session: &mut Session, blocks: usize) -> Vec<f32> {
    let (mut l, mut r) = (vec![0.0; BLOCK], vec![0.0; BLOCK]);
    let mut out = Vec::new();
    for _ in 0..blocks {
        session.render(&mut l, &mut r);
        out.extend_from_slice(&l);
    }
    out
}

/// A track that is one long hum, 200 beats of it from beat 1.
fn hum() -> Session {
    let mut session = session();
    let wave = |n: usize| (n as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin() * 0.5;
    session.adopt_take(1, vec![(0..RATE as usize * 60).map(wave).collect()]);
    let (track, clip) = (TrackId(1), ClipId(2));
    session.edit_all([
        Command::from(TrackCommand::Add {
            id: track,
            kind: TrackKind::Audio,
            name: "hum".into(),
        }),
        ClipCommand::AddAudio {
            track,
            clip,
            source: AudioSource::Take(1),
            start: B,
            len: B * 200,
            offset_samples: 0,
        }
        .into(),
    ]);
    session
}

#[test]
fn a_song_that_plays_stays_where_it_is_in_the_music() {
    let mut session = session();
    session.edit(tempo(120.0));
    session.transport(TransientCommand::Locate { at: B * 40 });
    session.transport(TransientCommand::Play);
    play(&mut session, 10);
    let mut was = session.transient().playhead;
    // As a hand drags it, a step to a block or two.
    for bpm in 121..=170 {
        session.edit_all_by_hand([tempo(f64::from(bpm))]);
        assert_eq!(session.transient().playhead, was, "at {bpm} bpm");
        play(&mut session, 2);
        let now = session.transient().playhead;
        // Two blocks are 128 samples, and a tick at 120 bpm twelve and a half.
        let went = (now - was).0;
        assert!((8..=16).contains(&went), "{went} ticks on, at {bpm} bpm");
        was = now;
    }
}

#[test]
fn a_song_that_stands_still_plays_from_where_it_shows() {
    let mut session = session();
    session.transport(TransientCommand::Locate { at: B * 8 });
    play(&mut session, 1);
    session.edit(tempo(90.0));
    session.edit(tempo(60.0));
    play(&mut session, 4);
    assert_eq!(session.transient().playhead, B * 8);
    assert_eq!(session.engine_playhead(), 8 * u64::from(RATE));
    session.transport(TransientCommand::Play);
    play(&mut session, 1);
    assert_eq!(
        session.engine_playhead(),
        8 * u64::from(RATE) + BLOCK as u64
    );
}

#[test]
fn a_place_gone_to_in_the_same_breath_is_the_place_gone_to() {
    let mut session = session();
    session.transport(TransientCommand::Locate { at: B * 4 });
    play(&mut session, 1);
    // Before the engine has heard of the tempo, and then once more.
    session.edit(tempo(60.0));
    session.transport(TransientCommand::Locate { at: B * 16 });
    session.edit(tempo(30.0));
    play(&mut session, 4);
    assert_eq!(session.engine_playhead(), 32 * u64::from(RATE));
}

#[test]
fn a_loop_still_goes_round() {
    let mut session = session();
    session.edit(TransportCommand::SetLoop {
        start: B * 4,
        end: B * 6,
    });
    session.transport(TransientCommand::Locate { at: B * 4 });
    session.transport(TransientCommand::Play);
    for step in 0..600 {
        session.edit_all_by_hand([tempo(100.0 + f64::from(step % 97) * 7.0)]);
        play(&mut session, 3);
        let at = session.transient().playhead;
        assert!(at >= B * 4 && at < B * 6, "out of the loop at {at:?}");
    }
}

/// Whether a song looped over two beats is still in them, by what the engine
/// counts and by what is shown, some blocks after the tempo goes from one to the
/// other so many samples before the end of the loop.
fn stays_in_the_loop(map: &[Command], was: f64, is: f64, left: u64) {
    let mut session = session();
    session.edit_all(map.to_vec());
    session.edit(tempo(was));
    session.edit(TransportCommand::SetLoop {
        start: B * 4,
        end: B * 6,
    });
    session.transport(TransientCommand::Locate { at: B * 4 });
    session.transport(TransientCommand::Play);
    play(&mut session, 1);
    // To the sample, which is finer than a place in the music.
    let sample = |s: &Session, at| s.document().tempo.ticks_to_samples(at, RATE);
    let end = sample(&session, B * 6);
    let to_go = (end - left - session.engine_playhead()) as usize;
    let (mut l, mut r) = (vec![0.0; to_go], vec![0.0; to_go]);
    session.render(&mut l, &mut r);
    assert_eq!(session.engine_playhead(), end - left);
    let inside = |s: &Session, when: &str| {
        let (at, shown) = (s.engine_playhead(), s.transient().playhead);
        let what = format!("{was} to {is} bpm, {left} samples before the end, {when}");
        assert!(at < sample(s, B * 6), "{what}: at sample {at}");
        assert!(shown >= B * 4 && shown < B * 6, "{what}: shown {shown:?}");
    };
    inside(&session, "before");
    session.edit(tempo(is));
    for _ in 0..4 {
        play(&mut session, 1);
        inside(&session, "after");
    }
}

#[test]
fn a_loop_whose_end_comes_nearer_is_not_run_over() {
    for left in (1..=12).chain([40, 63, 64, 65, 100, 127, 128, 129, 200]) {
        for (was, is) in [(100.0, 107.0), (100.0, 772.0), (772.0, 100.0)] {
            stays_in_the_loop(&[], was, is, left);
        }
    }
}

#[test]
fn a_loop_after_a_change_of_tempo_is_not_run_over_either() {
    // What comes before the loop does not end on a whole sample.
    let later = |at, bpm| Command::from(TempoCommand::SetSegment { at, bpm });
    let map = [later(B, 117.3), later(B * 2, 971.1), later(B * 5, 998.7)];
    for left in 1..=8 {
        for is in 0..40 {
            stays_in_the_loop(&map, 117.0, 119.0 + f64::from(is) * 7.3, left);
        }
    }
}

#[test]
fn a_recording_that_is_playing_does_not_click() {
    let mut session = hum();
    session.transport(TransientCommand::Locate { at: B * 60 });
    session.transport(TransientCommand::Play);
    let still = play(&mut session, 20);
    let steepest = |out: &[f32]| (out.windows(2)).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
    let usual = steepest(&still[BLOCK * 10..]);
    let mut out = Vec::new();
    for bpm in 121..=140 {
        session.edit_all_by_hand([tempo(f64::from(bpm))]);
        out.extend(play(&mut session, 12));
    }
    let most = steepest(&out);
    assert!(
        most < usual * 1.5,
        "a step of {most} where the sound itself has at most {usual}"
    );
}
