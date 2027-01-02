//! **A recording and the song brought to one tempo by ear**: the clip goes to the song,
//! or the song to the clip, and either way their beats are on one another.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, TrackId};
use applause_model::tempo::TempoCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const TRACK: TrackId = TrackId(900);
const LOOP: ClipId = ClipId(901);
const RATE: f64 = 48_000.0;

/// Eight bars at `bpm` after `before` seconds: a thump on one and three, a snap on two and
/// four, and ticks between.
fn drums(bpm: f64, before: f64) -> Vec<f32> {
    let each = 60.0 / bpm;
    let mut out = vec![0.0f32; ((before + 32.0 * each) * RATE).round() as usize];
    for half in 0..64 {
        let at = ((before + f64::from(half) * 0.5 * each) * RATE) as usize;
        let (hz, lasts, level) = match half % 4 {
            0 => (70.0, 0.06, 0.8),
            2 => (1_900.0, 0.03, 0.5),
            _ => (7_000.0, 0.01, 0.2),
        };
        for (k, out) in out[at..].iter_mut().enumerate().take(12_000) {
            let t = k as f64 / RATE;
            *out += (level * (-t / lasts).exp() * (std::f64::consts::TAU * hz * t).sin()) as f32;
        }
    }
    out
}

/// A song at 120 with this recording from `start` on, all of it, and it is selected.
fn desk(sound: Vec<f32>, start: f64) -> (Session, Driver) {
    let config = Config { sample_rate: RATE as f32, ..Config::default() };
    let mut s = Session::new(config);
    let len = MusicalTime::from_beats(sound.len() as f64 / RATE * 2.0);
    s.adopt_take(41, vec![sound]);
    s.edit(TrackCommand::Add { id: TRACK, kind: TrackKind::Audio, name: "Kit".into() });
    s.edit(ClipCommand::AddAudio {
        track: TRACK,
        clip: LOOP,
        source: AudioSource::Take(41),
        start: MusicalTime::from_beats(start),
        len,
        offset_samples: 0,
    });
    let mut d = Driver::new();
    let mut sel = Selection::new();
    sel.add_clip(TRACK, LOOP);
    let edits = vec![Edit::Selection(sel)];
    d.apply(&mut s, Outcome { edits, ..Outcome::nothing() });
    (s, d)
}

fn clip(s: &Session) -> AudioClip {
    let t = s.document().track(TRACK).unwrap();
    t.audio_clips.iter().find(|c| c.id == LOOP).unwrap().clone()
}

fn run(s: &mut Session, d: &mut Driver, id: &str) -> Result<String, String> {
    let done = d.run(s, id, None).expect(id);
    match done.unavailable.first() {
        Some(why) => Err(why.clone()),
        None => Ok(done.status.unwrap_or_default()),
    }
}

/// Where the first beat of the recording is heard, in beats of the song.
fn first_beat(s: &Session, before: f64) -> f64 {
    let (c, tempo) = (clip(s), &s.document().tempo);
    tempo.beat_at_seconds(tempo.seconds_at(c.start) + before / c.read_rate())
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not {b}");
}

#[test]
fn a_loop_goes_to_the_song() {
    for (bpm, before, start, len) in [
        (98.0, 0.0, 4.0, 32.0),
        (134.0, 0.0, 0.0, 32.0),
        (98.0, 0.3, 4.0, 32.0 + 0.3 * 98.0 / 60.0),
        // It would begin before the song does.
        (98.0, 0.1, 0.0, 32.0 + 0.1 * 98.0 / 60.0),
    ] {
        let (mut s, mut d) = desk(drums(bpm, before), start);
        let said = run(&mut s, &mut d, "clip.match-tempo-heard").unwrap();
        assert!(said.contains(&format!("{bpm} BPM")), "{said}");
        let c = clip(&s);
        near(c.len.beats(), len, 0.02);
        near(1.0 / c.read_rate(), bpm / 120.0, 1e-3);
        assert_eq!(c.algo, StretchAlgo::Spectral);
        let first = first_beat(&s, before);
        near(first, first.round(), 0.02);
        near(first, start + before * bpm / 60.0, 1.01);
        let again = run(&mut s, &mut d, "clip.match-tempo-heard").unwrap();
        assert!(again.contains("already"), "{again}");
        assert_eq!(s.document().tempo.bpm_at_tick(MusicalTime::ZERO), 120.0);
        // And it is one step.
        s.undo();
        near(clip(&s).len.beats(), (before + 1_920.0 / bpm) * 2.0, 0.01);
        near(clip(&s).start.beats(), start, 1e-9);
    }
}

#[test]
fn half_as_fast_or_twice_is_what_is_nearer_to_the_song() {
    let (mut s, mut d) = desk(drums(87.0, 0.0), 0.0);
    s.edit(TempoCommand::Set { bpm: 170.0 });
    run(&mut s, &mut d, "clip.match-tempo-heard").unwrap();
    near(1.0 / clip(&s).read_rate(), 174.0 / 170.0, 1e-3);
}

#[test]
fn the_song_goes_to_a_recording() {
    for (before, start, bar) in [(0.0, 4.0, 4.0), (0.3, 4.0, 4.0), (0.3, 0.0, 4.0), (0.9, 8.0, 8.0)] {
        let (mut s, mut d) = desk(drums(98.0, before), start);
        let long = s.document().tempo.seconds_at(clip(&s).len);
        let said = run(&mut s, &mut d, "clip.tempo-from-recording").unwrap();
        assert!(said.contains("98 BPM"), "{said}");
        assert_eq!(s.document().tempo.bpm_at_tick(MusicalTime::ZERO), 98.0);
        let c = clip(&s);
        near(s.document().tempo.seconds_at(c.len), long, 1e-3);
        assert_eq!((c.stretch, c.algo), (1.0, StretchAlgo::Resample), "it is not touched");
        near(first_beat(&s, before), bar, 0.01);
        let again = run(&mut s, &mut d, "clip.tempo-from-recording").unwrap();
        assert!(again.contains("already"), "{again}");
        s.undo();
        assert_eq!(s.document().tempo.bpm_at_tick(MusicalTime::ZERO), 120.0);
        near(clip(&s).start.beats(), start, 1e-9);
    }
}

/// The other tracks of a song, and what was sung to it, are not left behind.
#[test]
fn every_recording_goes_along_when_the_song_goes_to_one() {
    let (mut s, mut d) = desk(drums(98.0, 0.3), 4.0);
    let (other, at) = (TrackId(910), [0.0, 4.0, 9.0]);
    s.edit(TrackCommand::Add { id: other, kind: TrackKind::Audio, name: "Voice".into() });
    for (n, start) in at.into_iter().enumerate() {
        s.edit(ClipCommand::AddAudio {
            track: other,
            clip: ClipId(911 + n as u64),
            source: AudioSource::Take(41),
            start: MusicalTime::from_beats(start),
            len: MusicalTime::from_beats(3.0),
            offset_samples: 0,
        });
    }
    run(&mut s, &mut d, "clip.tempo-from-recording").unwrap();
    near((first_beat(&s, 0.3) + 1.0).rem_euclid(4.0), 1.0, 0.01);
    let tempo = &s.document().tempo;
    let begins = tempo.seconds_at(clip(&s).start);
    for (c, start) in s.document().track(other).unwrap().audio_clips.iter().zip(at) {
        near(tempo.seconds_at(c.start) - begins, (start - 4.0) * 0.5, 1e-3);
        near(tempo.seconds_at(c.start + c.len) - tempo.seconds_at(c.start), 1.5, 1e-3);
    }
}

#[test]
fn a_clip_that_is_played_faster_gives_the_tempo_that_is_heard() {
    let (mut s, mut d) = desk(drums(98.0, 0.0), 4.0);
    run(&mut s, &mut d, "clip.match-tempo-heard").unwrap();
    s.edit(TempoCommand::SetSegment { at: MusicalTime::ZERO, bpm: 60.0 });
    // It goes at 120, in a song that goes at half that, and lasts half its beats.
    near(clip(&s).len.beats(), 16.0, 0.02);
    let said = run(&mut s, &mut d, "clip.tempo-from-recording").unwrap();
    assert!(said.contains("120 BPM"), "{said}");
    near(clip(&s).len.beats(), 32.0, 0.02);
}

#[test]
fn what_has_no_beat_is_left_alone() {
    let hum: Vec<f32> = (0..300_000).map(|k| 0.3 * (k as f32 * 0.03).sin()).collect();
    for id in ["clip.match-tempo-heard", "clip.tempo-from-recording"] {
        let (mut s, mut d) = desk(hum.clone(), 4.0);
        let was = clip(&s);
        let why = run(&mut s, &mut d, id).unwrap_err();
        assert!(why.contains("No steady beat"), "{why}");
        assert_eq!((clip(&s), s.document().tempo.bpm_at_tick(MusicalTime::ZERO)), (was, 120.0));
    }
}

#[test]
fn a_song_that_changes_its_tempo_under_the_recording_keeps_it() {
    let (mut s, mut d) = desk(drums(98.0, 0.0), 4.0);
    s.edit(TempoCommand::SetSegment { at: MusicalTime::BEAT * 12, bpm: 90.0 });
    assert!(run(&mut s, &mut d, "clip.tempo-from-recording").unwrap_err().contains("changes"));
}

/// Listening begins in the middle of a song at another tempo than an engine is made with.
#[test]
fn what_is_heard_of_a_clip_is_the_clip_at_any_tempo() {
    for (bpm, start) in [(98.0, 4.0), (97.0, 8.0), (60.0, 4.0), (170.0, 5.0)] {
        let sound = drums(98.0, 0.0);
        let beats = sound.len() as f64 / RATE * bpm / 60.0;
        let (mut s, _) = desk(sound, 0.0);
        s.edit(TempoCommand::Set { bpm });
        let (start, len) = (MusicalTime::from_beats(start), MusicalTime::from_beats(beats));
        s.edit(ClipCommand::Move { track: TRACK, clip: LOOP, start });
        s.edit(ClipCommand::Resize { track: TRACK, clip: LOOP, len });
        let beat = s.beat_of(TRACK, &[LOOP]).unwrap().unwrap();
        assert_eq!(beat.bpm, 98.0);
        near(beat.first, 0.0, 0.002);
    }
}

/// Cut into pieces of a beat, none of which says anything by itself.
#[test]
fn a_loop_that_is_cut_up_is_heard_as_a_whole() {
    let (mut s, mut d) = desk(drums(98.0, 0.0), 4.0);
    let (len, n) = (clip(&s).len, 32);
    let piece = MusicalTime(len.0 / n);
    s.edit(ClipCommand::Resize { track: TRACK, clip: LOOP, len: piece });
    let mut sel = Selection::new();
    sel.add_clip(TRACK, LOOP);
    for k in 1..n {
        let id = ClipId(2_000 + k as u64);
        let start = MusicalTime::BEAT * 4 + piece * k;
        let offset_samples = s.document().tempo.ticks_to_samples(piece * k, 48_000) as i64;
        let source = AudioSource::Take(41);
        s.edit(ClipCommand::AddAudio { track: TRACK, clip: id, source, start, len: piece, offset_samples });
        sel.add_clip(TRACK, id);
    }
    let edits = vec![Edit::Selection(sel)];
    d.apply(&mut s, Outcome { edits, ..Outcome::nothing() });
    let said = run(&mut s, &mut d, "clip.match-tempo-heard").unwrap();
    assert!(said.contains("98 BPM"), "{said}");
    near(clip(&s).len.beats(), 1.0, 0.01);
}

/// A song taken apart is on four tracks that are in time with it, which do not all have a beat
/// that could be heard, and all of them go to another tempo together.
#[test]
fn the_parts_of_a_song_go_to_the_song() {
    let (mut s, mut d) = desk(drums(100.0, 0.0), 0.0);
    let was = s.document().clone();
    d.run(&mut s, "clip.take-apart", None).unwrap();
    assert!(s.unmixing().is_some());
    while d.taken_apart(&mut s).is_none() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let names: Vec<String> = s.document().tracks.iter().map(|t| t.name.to_string()).collect();
    assert_eq!(names, ["Kit", "Voice", "Drums", "Bass", "Other"]);
    assert!(s.document().tracks[0].audio_clips[0].muted);
    let whole = was.tracks[0].audio_clips[0].clone();
    for t in s.document().tracks.iter().skip(1) {
        let c = &t.audio_clips[0];
        assert!((c.start, c.len, c.offset_samples) == (whole.start, whole.len, whole.offset_samples));
        assert!(c.source != whole.source && !c.muted);
    }

    d.run(&mut s, "edit.select-all", None).unwrap();
    let done = d.run(&mut s, "clip.match-tempo-heard", None).unwrap();
    assert!(done.status.as_ref().is_some_and(|s| s.contains("100 BPM")), "{:?}", done.status);
    for t in s.document().tracks.iter() {
        assert!((t.audio_clips[0].stretch - 100.0 / 120.0).abs() < 1e-3, "{}", t.name);
    }
    // One step each.
    d.run(&mut s, "edit.undo", None).unwrap();
    d.run(&mut s, "edit.undo", None).unwrap();
    assert_eq!(s.document().tracks.len(), 1);

    // Called off, or with its clip gone by then, nothing comes of it.
    d.run(&mut s, "clip.take-apart", None).unwrap();
    s.cancel_unmix();
    assert!(d.taken_apart(&mut s).is_none() && s.unmixing().is_none());
    d.run(&mut s, "clip.take-apart", None).unwrap();
    s.edit(ClipCommand::Remove { track: TRACK, clip: LOOP });
    assert!(s.finish_unmix().unwrap().is_err());
}
