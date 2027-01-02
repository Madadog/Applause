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
    assert_eq!(said.as_deref(), Some("Cut out the silence: 2 clips left"));
    let clips = desk.clips();
    assert_eq!(clips.len(), 2);
    assert!(clips[0].start < BEAT && clips[0].start > BEAT * 9 / 10);
    // Both are selected, for what is to be done with them next.
    assert!(clips.iter().all(|c| desk.d.edit.selection.clips().contains(c.id)));
    // And what was said beforehand is what was done.
    desk.run("edit.undo", None).unwrap();
    let (track, clip) = (desk.s.document().tracks.iter().last().unwrap().id, desk.clips()[0].id);
    let heard = desk.s.loudness_of(track, clip).unwrap();
    let quiet = desk.s.quiet_in(&heard, -45.0);
    assert_eq!((desk.s.left_of(&heard, &quiet), quiet[0].1, quiet[1].1), (2, clips[0].start, clips[1].start));
    desk.run("edit.redo", None).unwrap();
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

/// Two phrases and what is between them: one loud, one soft.
fn loud_and_soft() -> Vec<f32> {
    let mut sound = tone(0.4, 72_000);
    sound.extend(vec![0.0; 24_000]);
    sound.extend(tone(0.08, 72_000));
    sound.extend(vec![0.0; 24_000]);
    sound
}

/// How loud the middle of each phrase of that is, in the song.
fn phrases(out: &[f32]) -> (f32, f32) {
    (peak(&out[24_000..48_000]), peak(&out[120_000..144_000]))
}

fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

#[test]
fn a_recording_is_evened_out_inside_by_a_line_that_can_be_drawn_on() {
    let mut desk = Desk::new(&[(loud_and_soft(), 0, 8, 0)]);
    let before = desk.heard(8);
    let said = desk.run("clip.clear-levels", None).unwrap();
    assert_eq!(said.as_deref(), Some("No selected clip has a volume line"));
    desk.run("clip.ride-levels", Some(100.0)).unwrap();
    let line = desk.clips()[0].levels.clone();
    assert!(line.points().len() >= 2);
    let (loud, soft) = phrases(&desk.heard(8));
    // Five times as soft, 14 dB, and no more than 12 is needed of either.
    assert!((loud / soft).log10().abs() * 20.0 < 2.0, "{loud} {soft}");
    // It listens to the recording and not to the line: again is the same.
    desk.run("clip.ride-levels", Some(100.0)).unwrap();
    assert_eq!(desk.clips()[0].levels, line);
    desk.run("clip.ride-levels", Some(50.0)).unwrap();
    let (loud, soft) = phrases(&desk.heard(8));
    assert!((loud / soft).log10() * 20.0 > 5.0, "{loud} {soft}");
    desk.run("clip.clear-levels", None).unwrap();
    assert_eq!(desk.heard(8), before);
    desk.run("edit.undo", None).unwrap();
    assert!(!desk.clips()[0].levels.is_empty());
}

#[test]
fn the_line_stays_with_the_sound_when_the_clip_is_cut_glued_or_turned_round() {
    let mut desk = Desk::new(&[(loud_and_soft(), 0, 8, 0)]);
    desk.run("clip.ride-levels", Some(80.0)).unwrap();
    let whole = desk.heard(8);
    desk.s.transport(applause_model::TransientCommand::Locate { at: BEAT * 5 });
    desk.run("clip.split-at-playhead", None).unwrap();
    let clips = desk.clips();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].levels, clips[1].levels);
    let far = worst(&whole, &desk.heard(8));
    assert!(far < 0.002, "{far}");
    desk.select();
    desk.run("clip.merge-selected", None).unwrap();
    assert_eq!(desk.clips().len(), 1);
    let far = worst(&whole, &desk.heard(8));
    assert!(far < 0.002, "{far}");
    desk.select();
    desk.run("clip.toggle-reverse-selected", None).unwrap();
    let mut turned = desk.heard(8)[..192_000].to_vec();
    turned.reverse();
    let far = worst(&whole[100..191_900], &turned[100..191_900]);
    assert!(far < 0.01, "{far}");
}

/// Finished songs become a record: what is silent round them goes, they are so far apart, and
/// each has its name.
#[test]
fn songs_are_put_in_a_row_and_keep_their_length_at_another_tempo() {
    let second = 48_000;
    let song = |silent: usize, long: usize, after: usize| {
        let mut all = vec![0.0; silent];
        all.extend((0..long).map(|i| (i as f32 * 0.05).sin() * 0.4));
        all.extend(vec![0.0; after]);
        all
    };
    let beats = |samples: usize| (samples * 2 / second) as i64;
    let one = song(second, second * 6, second * 2);
    let two = song(0, second * 4, 0);
    let three = song(second / 2, second * 5, second / 2);
    let long = [beats(one.len()), beats(two.len()), beats(three.len())];
    let mut desk = Desk::new(&[(one, 0, long[0], 0), (two, 0, long[1], 0), (three, 40, long[2], 0)]);
    // From the eighth second on it goes half as fast.
    desk.s.edit(applause_model::tempo::TempoCommand::SetSegment { at: BEAT * 16, bpm: 60.0 });
    desk.select();
    desk.run("section.songs-in-a-row", Some(1.5)).unwrap();

    let doc = desk.s.document();
    let at = |t| doc.tempo.seconds_at(t);
    let clips: Vec<(f64, f64)> = desk.clips().iter().map(|c| (at(c.start), at(c.start + c.len))).collect();
    // A breath is left after each, and a little before.
    let near = |a: f64, b: f64| (a - b).abs() < 0.15;
    assert!(clips[0].0 == 0.0 && near(clips[0].1, 6.0), "{clips:?}");
    for (pair, long) in clips.windows(2).zip([4.0, 5.0]) {
        assert!((pair[1].0 - pair[0].1 - 1.5).abs() < 0.002, "{clips:?}");
        assert!(near(pair[1].1 - pair[1].0, long), "{clips:?}");
    }
    let begins: Vec<_> = doc.markers.iter().map(|m| m.at).collect();
    assert_eq!(begins, desk.clips().iter().map(|c| c.start).collect::<Vec<_>>());

    // Again with another gap they only move, and the markers go with them.
    desk.run("section.songs-in-a-row", Some(0.0)).unwrap();
    let doc = desk.s.document();
    assert_eq!(doc.markers.len(), 3);
    let clips = desk.clips();
    assert!((doc.tempo.seconds_at(clips[1].start) - doc.tempo.seconds_at(clips[0].start + clips[0].len)).abs() < 0.002);
    desk.s.undo();
    desk.s.undo();
    assert!(desk.s.document().markers.is_empty());
}

/// Two people talk, each on a track, with music under them: what is too long a pause of both
/// is made shorter on both, and the music stays.
#[test]
fn pauses_of_everybody_are_shortened_together_and_the_music_stays() {
    let second = 48_000;
    let talk = |when: &[(f32, f32)]| {
        let mut all: Vec<f32> = (0..second * 12).map(|i| (i as f32 * 1.7).sin() * 0.0005).collect();
        for (from, to) in when {
            for i in (from * 48_000.0) as usize..(to * 48_000.0) as usize {
                all[i] = (i as f32 * 0.04).sin() * 0.4;
            }
        }
        all
    };
    // Quiet together from 3 to 5 and from 8 to 11. From 6 to 7 only one of them is.
    let mut desk = Desk::new(&[(talk(&[(0.5, 3.0), (5.0, 6.0), (7.0, 8.0)]), 0, 24, 0)]);
    let (guest, music) = (TrackId(2), TrackId(3));
    for (track, sound) in [(guest, talk(&[(6.0, 7.5), (11.0, 11.8)])), (music, vec![0.1; second * 12])] {
        let take = track.0 + 10;
        desk.s.adopt_take(take, vec![sound]);
        let clip = desk.s.ids().clip();
        desk.s.edit_all(vec![
            TrackCommand::Add { id: track, kind: TrackKind::Audio, name: "More".into() }.into(),
            ClipCommand::AddAudio {
                track,
                clip,
                source: AudioSource::Take(take),
                start: BEAT * 0,
                len: BEAT * 24,
                offset_samples: 0,
            }
            .into(),
        ]);
    }
    let mut sel = Selection::new();
    for t in desk.s.document().tracks.iter().take(2) {
        sel.add_clip(t.id, t.audio_clips[0].id);
    }
    desk.d.edit.selection = sel;
    desk.run("clip.shorten-pauses", Some(1.0)).unwrap();
    let doc = desk.s.document();
    let end = |t: usize| doc.tracks[t].audio_clips.iter().map(|c| doc.tempo.seconds_at(c.start + c.len)).fold(0.0, f64::max);
    assert_eq!(doc.tracks[0].audio_clips.len(), 3);
    // A second of the two and two of the three, but for the breath that is left at each.
    assert!((end(0) - 9.0).abs() < 0.35, "{}", end(0));
    assert_eq!(end(0), end(1));
    assert_eq!((doc.tracks[2].audio_clips.len(), end(2)), (1, 12.0));
    assert!(desk.run("clip.shorten-pauses", Some(5.0)).is_err());
}

/// With time selected and no clip, Delete empties it on the selected tracks, and the verb for
/// it closes them up. What is copied is the piece.
#[test]
fn time_inside_a_clip_is_deleted_closed_up_and_copied() {
    let sound = vec![0.3; 48_000 * 4];
    let mut desk = Desk::new(&[(sound, 0, 8, 0)]);
    let pick = |desk: &mut Desk| {
        let mut sel = Selection::new();
        sel.add_track(TRACK);
        sel.set_span(Some((BEAT * 2, BEAT * 5)));
        desk.d.edit.selection = sel;
    };
    let at = |desk: &Desk| -> Vec<(i64, i64)> {
        desk.clips().iter().map(|c| (c.start.0 / BEAT.0, c.len.0 / BEAT.0)).collect()
    };
    pick(&mut desk);
    desk.run("edit.copy", None).unwrap();
    assert_eq!(at(&desk), [(0, 8)]);
    desk.run("edit.delete", None).unwrap();
    assert_eq!(at(&desk), [(0, 2), (5, 3)]);
    desk.s.undo();
    pick(&mut desk);
    desk.run("edit.delete-time-here", None).unwrap();
    assert_eq!(at(&desk), [(0, 2), (2, 3)]);
    desk.s.transport(applause_model::transport::TransientCommand::Locate { at: BEAT * 20 });
    desk.run("edit.paste", None).unwrap();
    assert!(at(&desk).contains(&(20, 3)), "{:?}", at(&desk));
}
