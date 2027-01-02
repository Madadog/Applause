//! **A recorded voice put in tune**: its notes go to the nearest of the scale, through a cut
//! and a stretch, and back.

use applause_edit_shared as _;

use std::sync::atomic::{AtomicU64, Ordering};

use applause_edit::action::{Edit, Outcome};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioSource, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, TrackId};
use applause_model::timing::Timing;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f64 = 48_000.0;
const TRACK: TrackId = TrackId(900);
const CLIP: ClipId = ClipId(901);

/// Four notes of a second each, as MIDI counts: all but the last are off.
const NOTES: [f64; 4] = [57.3, 59.75, 62.35, 57.0];

fn voice() -> Vec<f32> {
    let mut turn = 0.0f64;
    (0..4 * RATE as usize)
        .map(|k| {
            let note = NOTES[k / RATE as usize];
            turn = (turn + 440.0 * 2f64.powf((note - 69.0) / 12.0) / RATE).fract();
            let part = |h: i32| (std::f64::consts::TAU * turn * f64::from(h)).sin() / f64::from(h);
            ((1..11).map(part).sum::<f64>() * 0.2) as f32
        })
        .collect()
}

fn desk() -> (Session, Driver) {
    let mut s = Session::new(Config { sample_rate: RATE as f32, ..Config::default() });
    s.adopt_take(41, vec![voice()]);
    s.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Audio, name: "Voice".into() });
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: CLIP,
        source: AudioSource::Take(41),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 8,
        offset_samples: 0,
    });
    let mut d = Driver::new();
    pick(&mut s, &mut d, &[CLIP]);
    (s, d)
}

fn pick(s: &mut Session, d: &mut Driver, clips: &[ClipId]) {
    let mut sel = Selection::new();
    clips.iter().for_each(|c| sel.add_clip(TRACK, *c));
    d.apply(s, Outcome { edits: vec![Edit::Selection(sel)], ..Outcome::nothing() });
}

fn run(s: &mut Session, d: &mut Driver, id: &str) -> String {
    let done = d.run(s, id, None).expect(id);
    assert!(done.unavailable.is_empty(), "{id}: {:?}", done.unavailable);
    done.status.unwrap_or_default()
}

/// What is heard in the middle of each of the four, `beats` long each.
fn heard(s: &mut Session, beats: i64) -> [f64; 4] {
    let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * beats * 4);
    let long = l.len() as f64 / RATE / 4.0;
    // A recording of its own each time: what was heard in one is kept.
    static NEXT: AtomicU64 = AtomicU64::new(99);
    let take = NEXT.fetch_add(1, Ordering::Relaxed);
    s.adopt_take(take, vec![l]);
    let voice = s.voice_of(&AudioSource::Take(take)).expect("it was just put there");
    std::array::from_fn(|k| {
        let from = (k as f64 + 0.2) * long;
        f64::from(voice.middle(from, from + 0.6 * long).expect("it is a voice"))
    })
}

fn near(a: [f64; 4], b: [f64; 4]) {
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.06), "{a:?} and not {b:?}");
}

#[test]
fn every_note_goes_to_the_nearest_there_is_and_back() {
    let (mut s, mut d) = desk();
    near(heard(&mut s, 2), NOTES);
    let said = run(&mut s, &mut d, "clip.tune-voice");
    assert!(said.starts_with("4 notes are where they were meant"), "{said}");
    near(heard(&mut s, 2), [57.0, 60.0, 62.0, 57.0]);
    run(&mut s, &mut d, "clip.as-sung");
    near(heard(&mut s, 2), NOTES);
    let doc = s.document();
    assert_eq!(doc.track(TRACK).unwrap().audio_clips[0].timing, Timing::default());
    run(&mut s, &mut d, "edit.undo");
    near(heard(&mut s, 2), [57.0, 60.0, 62.0, 57.0]);
}

#[test]
fn a_clip_that_is_cut_moved_up_and_stretched_is_in_tune_as_it_is_heard() {
    let (mut s, mut d) = desk();
    let (track, clip) = (TRACK, CLIP);
    s.edit(ClipCommand::SetAudioStretchAlgo { track, clip, algo: StretchAlgo::Spectral });
    s.edit(ClipCommand::SetAudioWarp { track, clip, stretch: 1.5, pitch_semitones: 0.4 });
    s.edit(ClipCommand::Resize { track, clip, len: MusicalTime::BEAT * 12 });
    s.transport(applause_model::transport::TransientCommand::Locate { at: MusicalTime::BEAT * 5 });
    run(&mut s, &mut d, "clip.split-at-playhead");
    // Only the first of the two is told, and both are one recording.
    pick(&mut s, &mut d, &[CLIP]);
    run(&mut s, &mut d, "clip.tune-voice");
    let clips = &s.document().track(track).unwrap().audio_clips;
    assert!(clips.len() == 2 && clips[0].timing == clips[1].timing && !clips[0].timing.is_plain());
    near(heard(&mut s, 3), [58.0, 60.0, 63.0, 57.0]);
}

#[test]
fn the_wavering_is_taken_out_of_every_note() {
    let (mut s, mut d) = desk();
    let much = applause_edit::action::Value::Number(75.0);
    let done = d.run(&mut s, "clip.steady-voice", Some(much)).expect("it is there");
    assert_eq!(done.status.as_deref(), Some("4 notes held 75% steadier"));
    let timing = &s.document().track(TRACK).unwrap().audio_clips[0].timing;
    assert!(timing.sung().len() == 4 && timing.sung().iter().all(|n| n.by == 0.0 && n.steady == 0.75));
}
