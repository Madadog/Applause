//! **The notes of a recorded voice**, to be put where they were meant.
//!
//! What is sung is heard by listening ([`applause_session::Session::voice_of`]), and is
//! of the recording; what is changed about it is kept with the clip
//! ([`applause_model::timing::Sung`]), and only that. So a note is one that is heard, or a
//! part of one that was changed by itself, which leaves what is on either side of it.
//!
//! Clips that read on from one another are one recording here as they are for
//! [`super::tighten`], so that no cut can be heard in a note that goes over it.

use applause_model::clip::{AudioClip, ClipCommand, StretchAlgo};
use applause_model::document::{Command, Document};
use applause_model::ids::{ClipId, TrackId};
use applause_model::timing::{Sung, Timing};
use applause_session::Voice;

use super::stretch::Placed;
use super::tighten;
use super::tonal::Tones;

/// What is left of a note beside one that was changed is a note if it is as long as this,
/// in seconds.
const SHORTEST: f64 = 0.04;

/// A note of a recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// From when to when in the recording, in seconds.
    pub from: f64,
    pub to: f64,
    /// What was sung, as a MIDI count with a fraction.
    pub pitch: f32,
    /// How far it is moved from there, in semitones, and how much steadier it is.
    pub by: f32,
    pub steady: f32,
}

impl Note {
    /// Where it is now.
    pub fn now(&self) -> f32 {
        self.pitch + self.by
    }

    pub fn is_changed(&self) -> bool {
        self.by != 0.0 || self.steady != 0.0
    }
}

/// All notes of `voice` as `timing` has them, in order. One is cut in two at each of
/// `splits` that is in it.
pub fn notes(voice: &Voice, timing: &Timing, splits: &[f64]) -> Vec<Note> {
    notes_in(voice, timing, splits, (f64::NEG_INFINITY, f64::INFINITY))
}

/// Those of them that sound at some time within `part` of the recording, without
/// looking at the others.
pub fn notes_in(voice: &Voice, timing: &Timing, splits: &[f64], part: (f64, f64)) -> Vec<Note> {
    let sung = timing.sung();
    let within = |from: f64, to: f64| from < part.1 && to > part.0;
    let changed = sung.iter().filter(|s| within(s.from, s.to)).filter_map(|s| {
        let Sung { from, to, by, steady } = *s;
        Some(Note { from, to, pitch: voice.middle(from, to)?, by, steady })
    });
    let mut out: Vec<Note> = changed.collect();
    for heard in voice.notes.iter().filter(|n| within(n.from, n.to)) {
        let (mut from, end) = (heard.from, heard.to);
        // Where the note stops being one that nobody changed, and where it goes on.
        let mut stops: Vec<(f64, f64)> = sung.iter().map(|s| (s.from, s.to)).collect();
        stops.extend(splits.iter().map(|at| (*at, *at)));
        stops.push((end, end));
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (stop, on) in stops {
            let to = stop.min(end);
            // One that is whole is a note however short it is; what is left of one is not.
            let whole = from == heard.from && to == end;
            if whole || to - from >= SHORTEST {
                let pitch = voice.middle(from, to).unwrap_or(heard.pitch);
                out.push(Note { from, to, pitch, by: 0.0, steady: 0.0 });
            }
            if on > from {
                from = on.min(end);
            }
        }
    }
    out.retain(|n| within(n.from, n.to));
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out
}

/// `timing` with the recording sung so.
pub fn sung(timing: &Timing, notes: &[Note]) -> Timing {
    let of = |n: &Note| Sung { from: n.from, to: n.to, by: n.by, steady: n.steady };
    timing.clone().singing(notes.iter().filter(|n| n.is_changed()).map(of).collect())
}

/// How much higher `clip` plays its recording than it is, in semitones.
pub fn raised(clip: &AudioClip) -> f32 {
    match clip.algo {
        StretchAlgo::Resample => (12.0 * clip.read_rate().log2()) as f32,
        _ => clip.pitch_semitones as f32,
    }
}

/// The note of `tones` that is nearest to `pitch`.
pub fn nearest(tones: Tones, pitch: f32) -> f32 {
    let near = pitch.round() as i32;
    let has = |p: &i32| u8::try_from(*p).is_ok_and(|p| p < 128 && (tones.is_empty() || tones.has(p)));
    let off = |p: &i32| (*p as f32 - pitch).abs();
    let all = (near - 12..=near + 12).filter(has);
    all.min_by(|a, b| off(a).total_cmp(&off(b))).map_or(pitch, |p| p as f32)
}

/// How far what was sung at `pitch` is to be moved to be one of `tones` in a clip that is
/// `raised` by so much.
pub fn onto(tones: Tones, pitch: f32, raised: f32) -> f32 {
    nearest(tones, pitch + raised) - raised - pitch
}

/// Which seconds of its recording `clip` plays.
pub fn played(doc: &Document, rate: u32, clip: &AudioClip) -> (f64, f64) {
    let ends = [clip.start, clip.start + clip.len]
        .map(|at| tighten::moment_at(doc, rate, clip, doc.tempo.seconds_at(at)));
    (ends[0].min(ends[1]), ends[0].max(ends[1]))
}

/// What was done, for the status line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Did {
    pub notes: usize,
    /// How far they were moved in all, in semitones.
    pub far: f32,
}

impl Did {
    pub fn said(&self) -> String {
        match self.notes {
            0 => "No note is heard in it".into(),
            n => {
                let cents = (self.far / n as f32 * 100.0).round();
                let many = if n == 1 { "1 note is".into() } else { format!("{n} notes are") };
                format!("{many} where they were meant, moved by {cents} cents on average")
            }
        }
    }
}

/// Put every note that is played in `run`, clips of one track that are one recording, on
/// the nearest of `tones`.
pub fn corrected(
    doc: &Document,
    rate: u32,
    run: &[Placed],
    voice: &Voice,
    tones: Tones,
    did: &mut Did,
) -> Vec<Command> {
    let Some((_, first)) = run.first() else {
        return Vec::new();
    };
    let raised = raised(first);
    each(doc, rate, run, voice, |n| {
        n.by = onto(tones, n.pitch, raised);
        did.notes += 1;
        did.far += n.by.abs();
    })
}

/// Do `way` to every note that is played in `run`.
pub fn each(
    doc: &Document,
    rate: u32,
    run: &[Placed],
    voice: &Voice,
    mut way: impl FnMut(&mut Note),
) -> Vec<Command> {
    let Some((_, first)) = run.first() else {
        return Vec::new();
    };
    let heard: Vec<(f64, f64)> = run.iter().map(|(_, c)| played(doc, rate, c)).collect();
    let mut all = notes(voice, &first.timing, &[]);
    for n in &mut all {
        if heard.iter().any(|(from, to)| n.from < *to && *from < n.to) {
            way(n);
        }
    }
    set(run, &sung(&first.timing, &all))
}

/// Give all of `run` this timing.
pub fn set(run: &[Placed], timing: &Timing) -> Vec<Command> {
    let other = run.iter().filter(|(_, c)| c.timing != *timing);
    let to = |(track, c): &Placed| {
        let (track, clip, timing) = (*track, c.id, timing.clone());
        ClipCommand::SetAudioTiming { track, clip, timing }.into()
    };
    other.map(to).collect()
}

/// These clips as the runs they are in, each once.
pub fn runs(doc: &Document, rate: u32, clips: &[(TrackId, ClipId)]) -> Vec<Vec<Placed>> {
    let mut out: Vec<Vec<Placed>> = Vec::new();
    for (track, clip) in clips {
        if out.iter().flatten().all(|(_, c)| c.id != *clip) {
            out.push(tighten::with_its_run(doc, rate, *track, *clip));
        }
    }
    out.retain(|run| !run.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::prefs::{Scale, ScaleKind};
    use applause_session::HeardNote;

    fn voice(notes: &[(f64, f64, f32)]) -> Voice {
        let step = 0.01;
        let at = |k: usize| k as f64 * step;
        let pitch = |t: f64| notes.iter().find(|n| t >= n.0 && t < n.1).map_or(f32::NAN, |n| n.2);
        Voice {
            line: (0..500).map(|k| pitch(at(k))).collect(),
            step,
            notes: notes.iter().map(|&(from, to, pitch)| HeardNote { from, to, pitch }).collect(),
        }
    }

    #[test]
    fn a_part_of_a_note_that_was_changed_leaves_what_is_on_either_side() {
        let v = voice(&[(1.0, 2.0, 60.2), (2.0, 3.0, 62.0)]);
        let plain = notes(&v, &Timing::default(), &[]);
        assert_eq!(plain.len(), 2);
        assert!(sung(&Timing::default(), &plain).is_plain());
        let mut cut = notes(&v, &Timing::default(), &[1.4]);
        assert_eq!(cut.iter().map(|n| (n.from, n.to)).collect::<Vec<_>>(), [(1.0, 1.4), (1.4, 2.0), (2.0, 3.0)]);
        cut[1].by = -0.2;
        let timing = sung(&Timing::default(), &cut);
        assert_eq!(timing.sung().len(), 1);
        // It is cut from then on with nobody saying so.
        assert_eq!(notes(&v, &timing, &[]), cut);
    }

    #[test]
    fn a_note_goes_to_the_nearest_of_the_key_as_the_clip_plays_it() {
        let major = Tones::of_scale(Scale { root: 0, kind: ScaleKind::Major });
        assert!((onto(major, 60.6, 0.0) + 0.6).abs() < 1e-5);
        assert!((onto(major, 61.2, 0.0) - 0.8).abs() < 1e-5);
        assert!((onto(Tones::ALL, 61.2, 0.0) + 0.2).abs() < 1e-5);
        // Played a semitone higher it is nearer to a D.
        assert!((onto(major, 60.9, 1.0) - 0.1).abs() < 1e-5);
    }
}
