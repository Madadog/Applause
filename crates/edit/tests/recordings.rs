//! **What is done to recordings by ear**: levels, silence and crossfades.

use applause_edit_shared as _;

use applause_edit::action::{Edit, Outcome, Value};
use applause_edit::{Driver, Selection};
use applause_model::clip::{AudioClip, AudioSource, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::{TrackCommand, TrackKind};
use applause_model::Command;
use applause_session::{Config, Session};
use applause_time::MusicalTime;

const BEAT: MusicalTime = MusicalTime::BEAT;
const TRACK: TrackId = TrackId(1);

struct Desk {
    d: Driver,
    s: Session,
}

impl Desk {
    /// A track with these recordings on it: what each is, where it begins and how
    /// long it is in beats of half a second, and where it is read from.
    fn new(clips: &[(Vec<f32>, i64, i64, i64)]) -> Self {
        let mut s = Session::new(Config {
            sample_rate: 48_000.0,
            ..Config::default()
        });
        let add = TrackCommand::Add {
            id: TRACK,
            kind: TrackKind::Audio,
            name: "Vox".into(),
        };
        let mut cmds = vec![Command::from(add)];
        for (i, (sound, start, len, offset)) in clips.iter().enumerate() {
            s.adopt_take(i as u64 + 1, vec![sound.clone()]);
            let clip = s.ids().clip();
            cmds.push(
                ClipCommand::AddAudio {
                    track: TRACK,
                    clip,
                    source: AudioSource::Take(i as u64 + 1),
                    start: BEAT * *start,
                    len: BEAT * *len,
                    offset_samples: *offset,
                }
                .into(),
            );
        }
        s.edit_all(cmds);
        let mut desk = Self {
            d: Driver::new(),
            s,
        };
        desk.select();
        desk
    }

    fn clips(&self) -> Vec<AudioClip> {
        let t = self.s.document().track(TRACK).unwrap();
        let mut all: Vec<_> = t.audio_clips.iter().cloned().collect();
        all.sort_by_key(|c| c.start);
        all
    }

    /// All of them.
    fn select(&mut self) {
        let mut sel = Selection::new();
        let ids: Vec<ClipId> = self.clips().iter().map(|c| c.id).collect();
        ids.into_iter().for_each(|id| sel.add_clip(TRACK, id));
        let edits = vec![Edit::Selection(sel)];
        self.d.apply(
            &mut self.s,
            Outcome {
                edits,
                ..Outcome::nothing()
            },
        );
    }

    fn run(&mut self, id: &str, value: Option<f64>) -> Result<Option<String>, String> {
        let done = self
            .d
            .run(&mut self.s, id, value.map(Value::Number))
            .expect(id);
        match done.unavailable.first() {
            Some(why) => Err(why.clone()),
            None => Ok(done.status),
        }
    }

    fn heard(&mut self, beats: i64) -> Vec<f32> {
        self.s.bounce(MusicalTime::ZERO, BEAT * beats).0
    }
}

fn tone(level: f32, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| level * (i as f32 * 0.13).sin())
        .collect()
}

fn peak(s: &[f32]) -> f32 {
    s.iter().fold(0.0, |m, s| m.max(s.abs()))
}

#[test]
fn clips_are_normalised_to_their_highest_peak_and_only_what_is_heard_of_them_counts() {
    let mut loud_later = tone(0.1, 24_000);
    loud_later.extend(tone(0.9, 24_000));
    let mut desk = Desk::new(&[(loud_later, 0, 1, 0), (tone(0.5, 48_000), 2, 1, 0)]);
    desk.run("clip.normalise-selected", Some(-6.0)).unwrap();
    let gains: Vec<f32> = desk.clips().iter().map(|c| c.gain_db).collect();
    assert!(
        (gains[0] - 14.0).abs() < 0.1 && gains[1].abs() < 0.1,
        "{gains:?}"
    );
    // One step, and once is enough.
    let steps = desk.s.history().depth().0;
    desk.run("clip.normalise-selected", Some(-6.0)).unwrap();
    assert_eq!(desk.s.history().depth().0, steps);
}

#[test]
fn clips_are_made_as_loud_as_one_another_and_none_of_them_clips() {
    let mut spiky = tone(0.05, 96_000);
    spiky[4000] = 0.9;
    let mut desk = Desk::new(&[
        (tone(0.4, 96_000), 0, 4, 0),
        (tone(0.04, 96_000), 4, 4, 0),
        (spiky, 8, 4, 0),
        // Shorter than loudness is measured over.
        (tone(0.4, 2_000), 13, 1, 0),
    ]);
    desk.run("clip.even-out-selected", None).unwrap();
    let out = desk.heard(14);
    let at = |beat: usize| peak(&out[beat * 24_000 + 8_000..beat * 24_000 + 40_000]);
    assert!((at(0) / at(4) - 1.0).abs() < 0.05, "{} {}", at(0), at(4));
    assert!((at(0) / at(9) - 1.0).abs() < 0.1, "{} {}", at(0), at(9));
    assert!(peak(&out) <= 1.0);
}

#[test]
fn silence_is_cut_out_and_what_is_left_is_heard_as_it_was() {
    let mut sound = vec![0.0; 24_000];
    sound.extend(tone(0.5, 24_000));
    sound.extend(vec![0.001; 48_000]);
    sound.extend(tone(0.5, 24_000));
    let mut desk = Desk::new(&[(sound, 0, 5, 0)]);
    let before = desk.heard(5);
    let said = desk.run("clip.cut-silence-selected", Some(-45.0)).unwrap();
    assert_eq!(said.as_deref(), Some("Cut out the silence: 2 clip(s) left"));
    let clips = desk.clips();
    assert_eq!(clips.len(), 2);
    assert!(clips[0].start < BEAT && clips[0].start > BEAT * 9 / 10);
    let after = desk.heard(5);
    let far = |a: f32, b: f32| (a - b).abs();
    let worst = before
        .iter()
        .zip(&after)
        .map(|(a, b)| far(*a, *b))
        .fold(0.0, f32::max);
    assert!(worst < 0.002, "{worst}");
    // A line above everything is a mistake, and says so.
    desk.select();
    assert!(desk.run("clip.cut-silence-selected", Some(-6.0)).is_err());
    assert_eq!(desk.clips().len(), 2);
    desk.run("edit.undo", None).unwrap();
    assert_eq!(desk.clips().len(), 1);
}

#[test]
fn overlapping_clips_are_crossfaded_over_what_they_share() {
    let mut desk = Desk::new(&[(vec![0.2; 72_000], 0, 3, 0), (vec![0.6; 72_000], 2, 3, 0)]);
    desk.run("clip.crossfade-selected", None).unwrap();
    let clips = desk.clips();
    assert_eq!((clips[0].fade_out, clips[1].fade_in), (BEAT, BEAT));
    let out = desk.heard(5);
    let whole = (out[24_000], out[96_000]);
    let middle = (whole.0 + whole.1) * std::f32::consts::FRAC_1_SQRT_2;
    assert!(
        (out[60_000] - middle).abs() < 0.01,
        "{} {middle}",
        out[60_000]
    );
}

#[test]
fn clips_that_meet_are_drawn_over_the_edge_and_no_note_is_out_of_place() {
    // The two halves of one recording: what is played over the edge is what was.
    let sound: Vec<f32> = (0..96_000).map(|i| i as f32 / 96_000.0).collect();
    let mut desk = Desk::new(&[(sound.clone(), 0, 2, 0), (sound, 2, 2, 48_000)]);
    let before = desk.heard(4);
    desk.run("clip.crossfade-selected", None).unwrap();
    let clips = desk.clips();
    let shared = clips[0].start + clips[0].len - clips[1].start;
    assert!(shared > MusicalTime::ZERO && shared < BEAT / 8);
    let after = desk.heard(4);
    for at in [40_000, 46_000, 50_000, 60_000] {
        assert!(
            (before[at] - after[at]).abs() < 1e-3,
            "{at}: {} {}",
            before[at],
            after[at]
        );
    }
    // The same sound twice, so in the middle it is louder and not a gap.
    assert!(after[48_000] >= before[48_000] - 1e-3);
}

#[test]
fn clips_apart_are_not_crossfaded() {
    let mut desk = Desk::new(&[(vec![0.2; 48_000], 0, 2, 0), (vec![0.6; 48_000], 3, 2, 0)]);
    let _ = desk.run("clip.crossfade-selected", None);
    assert!(desk.clips().iter().all(|c| c.fade_in == MusicalTime::ZERO));
}

/// A song at another tempo than the 120 that an engine is made with: what is measured is
/// the clip and not what is somewhere near it.
#[test]
fn a_clip_is_listened_to_where_it_is_at_any_tempo() {
    let mut loud_first = tone(0.5, 24_000);
    loud_first.extend(tone(0.1, 72_000));
    let mut desk = Desk::new(&[(loud_first, 8, 4, 0)]);
    desk.s.edit(applause_model::tempo::TempoCommand::Set { bpm: 90.0 });
    desk.run("clip.normalise-selected", Some(-6.0)).unwrap();
    let gain = desk.clips()[0].gain_db;
    assert!(gain.abs() < 0.1, "{gain}");
}
