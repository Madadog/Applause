//! **The groove of one part put on another**: from a recording to notes, from notes to a
//! recording, and from notes to notes.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioSource, ClipCommand};
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::track::{TrackCommand, TrackKind};
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const RATE: f64 = 48_000.0;
const DRUMS: (TrackId, ClipId) = (TrackId(900), ClipId(901));
const NOTES: (TrackId, ClipId) = (TrackId(910), ClipId(911));
const BEAT: i64 = MusicalTime::BEAT.0;

/// Sixteen eighths at 120 after a second of nothing, every second one `late` seconds and
/// at a quarter of the amplitude: half as hard.
fn clicks(late: f64) -> Vec<f32> {
    let mut x = vec![0.0f32; 6 * 48_000];
    for k in 0..16 {
        let off = k % 2 == 1;
        let at = ((1.0 + k as f64 * 0.25 + if off { late } else { 0.0 }) * RATE) as usize;
        for (i, x) in x[at..].iter_mut().enumerate().take(6_000) {
            let t = i as f64 / RATE;
            let ring = (-t / 0.02).exp() * (std::f64::consts::TAU * 1_800.0 * t).cos();
            *x += (if off { 0.2 } else { 0.8 } * ring) as f32;
        }
    }
    x
}

/// A recording of those on one track, and straight eighths of one loudness on another.
fn desk(late: f64) -> (Session, Driver) {
    let mut s = Session::new(Config { sample_rate: RATE as f32, ..Config::default() });
    s.adopt_take(41, vec![clicks(late)]);
    let (track, clip) = DRUMS;
    s.edit(TrackCommand::Add { id: track, kind: TrackKind::Audio, name: "Kit".into() });
    s.edit(ClipCommand::AddAudio {
        track,
        clip,
        source: AudioSource::Take(41),
        start: MusicalTime::ZERO,
        len: MusicalTime::BEAT * 12,
        offset_samples: 0,
    });
    let (track, clip) = NOTES;
    s.edit(TrackCommand::Add { id: track, kind: TrackKind::Midi, name: "Keys".into() });
    let (start, len) = (MusicalTime::BEAT * 4, MusicalTime::BEAT * 8);
    s.edit(ClipCommand::AddMidi { track, clip, start, len });
    for k in 0..16 {
        s.edit(NoteCommand::Add {
            track,
            clip,
            note: NoteId(920 + k),
            pitch: 60,
            start: MusicalTime(k as i64 * BEAT / 2),
            len: MusicalTime(BEAT / 4),
            velocity: 0.6,
        });
    }
    (s, Driver::new())
}

fn select(s: &mut Session, d: &mut Driver, (track, clip): (TrackId, ClipId)) {
    let mut sel = Selection::new();
    sel.add_clip(track, clip);
    d.apply(s, Outcome { edits: vec![Edit::Selection(sel)], ..Outcome::nothing() });
}

fn run(s: &mut Session, d: &mut Driver, id: &str) -> String {
    let done = d.run(s, id, None).expect(id);
    assert!(done.unavailable.is_empty(), "{id}: {:?}", done.unavailable);
    done.status.unwrap_or_default()
}

fn notes(s: &Session) -> Vec<(i64, f32)> {
    let clip = &s.document().track(NOTES.0).unwrap().clips[0];
    let mut all: Vec<_> = clip.notes.iter().map(|n| (n.start.0, n.velocity)).collect();
    all.sort_by_key(|n| n.0);
    all
}

#[test]
fn notes_are_played_like_a_recording() {
    let (mut s, mut d) = desk(0.06);
    select(&mut s, &mut d, NOTES);
    let (none, was) = (d.run(&mut s, "clip.give-groove", None), notes(&s));
    assert!(none.is_none_or(|d| d.events.is_empty()), "there is none yet");
    assert_eq!(notes(&s), was);
    select(&mut s, &mut d, DRUMS);
    let said = run(&mut s, &mut d, "clip.copy-groove");
    assert!(said.contains("16 hits: eighths, up to 6"), "{said}");
    let before = s.history().depth().0;
    select(&mut s, &mut d, NOTES);
    run(&mut s, &mut d, "clip.give-groove");
    assert_eq!(s.history().depth().0, before + 1, "one step back");
    let now = notes(&s);
    // 60 ms at 120 are 230 ticks.
    for (k, (at, velocity)) in now.iter().enumerate() {
        let (late, loud) = if k % 2 == 1 { (230, 0.5) } else { (0, 0.7) };
        assert!((at - k as i64 * BEAT / 2 - late).abs() < 12, "{k}: {now:?}");
        assert!((velocity - loud).abs() < 0.03, "{k}: {now:?}");
    }
}

#[test]
fn a_recording_is_played_like_notes() {
    let (mut s, mut d) = desk(0.0);
    let (track, clip) = NOTES;
    for k in (1..16).step_by(2) {
        let start = MusicalTime(k * BEAT / 2 + 192);
        s.edit(NoteCommand::Move { track, clip, note: NoteId(920 + k as u64), pitch: 60, start });
    }
    select(&mut s, &mut d, NOTES);
    run(&mut s, &mut d, "clip.copy-groove");
    select(&mut s, &mut d, DRUMS);
    let said = run(&mut s, &mut d, "clip.give-groove");
    assert!(said.starts_with("16 hits are in the groove"), "{said}");
    let hits = s.hits_of(&[DRUMS]).unwrap();
    assert_eq!(hits.len(), 16);
    for (k, hit) in hits.iter().enumerate() {
        let to = 1.0 + k as f64 * 0.25 + if k % 2 == 1 { 0.05 } else { 0.0 };
        assert!((hit - to).abs() < 0.004, "{k}: {hit} and not {to}");
    }
}
