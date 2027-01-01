//! **Loose playing pulled onto the beat**: the hits of a recording go to the grid, through
//! cuts, on several tracks together, and back.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f64 = 48_000.0;
const A: (TrackId, ClipId) = (TrackId(900), ClipId(901));
const B: (TrackId, ClipId) = (TrackId(902), ClipId(903));

/// How late each of sixteen eighths is played, in seconds: the song is at 120, so they
/// are a quarter of a second apart.
const LATE: [f64; 16] = [
    0.0, 0.021, -0.012, 0.03, 0.008, -0.024, 0.017, 0.0, -0.03, 0.012, 0.026, -0.009, 0.014, 0.0,
    -0.018, 0.022,
];

/// A click at each of those eighths after a second of nothing, or only those of them that
/// `has`.
fn played(has: impl Fn(usize) -> bool) -> Vec<f32> {
    let mut x = vec![0.0f32; 6 * 48_000];
    for (k, late) in LATE.iter().enumerate().filter(|(k, _)| has(*k)) {
        let at = ((1.0 + k as f64 * 0.25 + late) * RATE) as usize;
        for (i, x) in x[at..].iter_mut().enumerate().take(6_000) {
            let t = i as f64 / RATE;
            *x += (0.7 * (-t / 0.02).exp() * (std::f64::consts::TAU * 1_800.0 * t).cos()) as f32;
        }
    }
    x
}

fn desk(sounds: &[(&(TrackId, ClipId), Vec<f32>)]) -> (Session, Driver) {
    let mut s = Session::new(Config { sample_rate: RATE as f32, ..Config::default() });
    let mut sel = Selection::new();
    for (k, ((track, clip), sound)) in sounds.iter().enumerate() {
        let take = 41 + k as u64;
        s.adopt_take(take, vec![sound.clone()]);
        s.edit(TrackCommand::Add { id: *track, kind: TrackKind::Audio, name: "Kit".into() });
        s.edit(ClipCommand::AddAudio {
            track: *track,
            clip: *clip,
            source: AudioSource::Take(take),
            start: MusicalTime::BEAT * 2,
            len: MusicalTime::BEAT * 12,
            offset_samples: 0,
        });
        sel.add_clip(*track, *clip);
    }
    let mut d = Driver::new();
    d.apply(&mut s, Outcome { edits: vec![Edit::Selection(sel)], ..Outcome::nothing() });
    (s, d)
}

fn clips(s: &Session, track: TrackId) -> Vec<AudioClip> {
    let mut all = s.document().track(track).unwrap().audio_clips.iter().cloned().collect::<Vec<_>>();
    all.sort_by_key(|c| c.start);
    all
}

fn run(s: &mut Session, d: &mut Driver, id: &str) -> String {
    let done = d.run(s, id, None).expect(id);
    assert!(done.unavailable.is_empty(), "{id}: {:?}", done.unavailable);
    done.status.unwrap_or_default()
}

/// Where the clicks are heard, in seconds of the song, as the session plays it.
fn heard(s: &mut Session) -> Vec<f64> {
    let (l, _) = s.bounce(MusicalTime::ZERO, MusicalTime::BEAT * 18);
    let mut at: Vec<f64> = Vec::new();
    for (i, v) in l.iter().enumerate() {
        let t = i as f64 / RATE;
        if v.abs() > 0.1 && at.last().is_none_or(|last| t - last > 0.1) {
            at.push(t);
        }
    }
    at
}

fn off(at: &[f64]) -> f64 {
    let off = |t: &f64| (t / 0.25 - (t / 0.25).round()).abs() * 0.25;
    at.iter().map(off).fold(0.0, f64::max)
}

#[test]
fn every_hit_goes_to_the_grid_and_back() {
    let (mut s, mut d) = desk(&[(&A, played(|_| true))]);
    let was = heard(&mut s);
    assert!(was.len() == 16 && off(&was) > 0.025);
    let said = run(&mut s, &mut d, "clip.tighten-eighths");
    assert!(said.starts_with("16 hits are on the grid now"), "{said}");
    let now = heard(&mut s);
    assert!(now.len() == 16 && off(&now) < 0.002, "{now:?}");
    // Half of the way back, all of it, and undone.
    run(&mut s, &mut d, "clip.loosen");
    let half = off(&heard(&mut s));
    assert!((half - 0.015).abs() < 0.003, "{half}");
    run(&mut s, &mut d, "clip.as-played");
    assert_eq!(heard(&mut s), was);
    run(&mut s, &mut d, "edit.undo");
    assert!((off(&heard(&mut s)) - half).abs() < 1e-9);
}

#[test]
fn a_recording_that_is_cut_stays_one() {
    for (reversed, stretch) in [(false, 1.0), (true, 1.0), (false, 1.2)] {
        let (mut s, mut d) = desk(&[(&A, played(|_| true))]);
        let (track, clip) = A;
        s.edit(ClipCommand::SetAudioReverse { track, clip, reversed });
        if stretch != 1.0 {
            s.edit(ClipCommand::SetAudioWarp { track, clip, stretch, pitch_semitones: 0.0 });
            let algo = StretchAlgo::Spectral;
            s.edit(ClipCommand::SetAudioStretchAlgo { track, clip, algo });
        }
        s.transport(applause_model::transport::TransientCommand::Locate { at: MusicalTime::BEAT * 7 });
        run(&mut s, &mut d, "clip.split-at-playhead");
        let two = clips(&s, track);
        assert_eq!(two.len(), 2);
        let mut sel = Selection::new();
        two.iter().for_each(|c| sel.add_clip(track, c.id));
        d.apply(&mut s, Outcome { edits: vec![Edit::Selection(sel)], ..Outcome::nothing() });
        run(&mut s, &mut d, "clip.tighten-eighths");
        let two = clips(&s, track);
        assert!(!two[0].timing.is_plain());
        assert_eq!(two[0].timing, two[1].timing);
        if !reversed && stretch == 1.0 {
            let now = heard(&mut s);
            assert!(now.len() == 16 && off(&now) < 0.002, "{now:?}");
        }
    }
}

#[test]
fn two_microphones_stay_in_step() {
    // The second hears only every fourth hit, and is moved as the first is.
    let sounds = [(&A, played(|_| true)), (&B, played(|k| k % 4 == 1))];
    let (mut s, mut d) = desk(&sounds);
    run(&mut s, &mut d, "clip.tighten-eighths");
    let (a, b) = (clips(&s, A.0), clips(&s, B.0));
    assert!(a[0].timing.held().len() >= 16);
    assert_eq!(a[0].timing, b[0].timing);
}
