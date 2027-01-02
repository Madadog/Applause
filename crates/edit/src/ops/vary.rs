//! **Variations of a sound**: the same step, hit or door once more and never quite the same,
//! which is what keeps one that is heard all the time from sounding like a machine.
//!
//! A recording is played a little higher or lower, and with that quicker or slower, and a
//! little softer; notes are struck a little harder or softer. Where several clips are one sound
//! each of them varies by itself too, so that the layers do not go together every time.

use applause_model::document::Document;
use applause_model::clip::StretchAlgo;
use applause_time::MusicalTime;

use crate::clipboard::{CopiedClip, CopiedContent};

use super::clips;

/// The most a recording goes up or down by, in semitones: all of it together, and each layer
/// besides.
const PITCH: (f64, f64) = (1.6, 0.4);
/// How much softer it can be, in dB, and each layer besides.
const SOFTER: (f64, f64) = (2.5, 1.0);
/// How much harder or softer notes are struck.
const VELOCITY: f64 = 0.12;

/// `many` copies of these clips that differ a little, each with the place it goes to. `rand`
/// says numbers from 0 to 1.
///
/// They come one after another with half a beat or more between them, on beats, in the first
/// stretch after the clips that is free on every track.
pub fn varied(
    doc: &Document,
    sel: &[clips::Ref],
    many: usize,
    mut rand: impl FnMut() -> f64,
) -> Vec<(MusicalTime, Vec<CopiedClip>)> {
    let clipboard = clips::copy(sel);
    let Some(start) = sel.iter().map(|c| c.start).min() else {
        return Vec::new();
    };
    let span = clips::span(sel);
    let beats = (span.beats() * lower(PITCH.0 + PITCH.1) + 0.5).ceil().max(1.0);
    let step = MusicalTime::from_beats(beats);
    let at = free(doc, start + step, step * many as i64);
    // Steps of the golden ratio are spread evenly however many there are, and do not go up or
    // down in a row.
    let (mut pitch, mut soft) = (rand(), rand());
    let each = (0..many).map(|n| {
        pitch = (pitch + 0.618_034).fract();
        soft = (soft + 0.618_034).fract();
        let clips = clipboard.iter().map(|c| {
            let up = (pitch * 2.0 - 1.0) * PITCH.0 + (rand() * 2.0 - 1.0) * PITCH.1;
            let down = soft * SOFTER.0 + rand() * SOFTER.1;
            vary(c, up, down, &mut rand)
        });
        (at + step * n as i64, clips.collect())
    });
    each.collect()
}

/// How many times as long something is that is so many semitones lower.
fn lower(semitones: f64) -> f64 {
    2f64.powf(semitones / 12.0)
}

fn vary(clip: &CopiedClip, up: f64, down: f64, rand: &mut impl FnMut() -> f64) -> CopiedClip {
    let mut clip = clip.clone();
    // They are no longer what the library made.
    clip.made = None;
    match &mut clip.content {
        CopiedContent::Midi { notes } => {
            for n in notes {
                let by = (rand() * 2.0 - 1.0) * VELOCITY;
                n.velocity = (f64::from(n.velocity) + by).clamp(0.05, 1.0) as _;
            }
        }
        CopiedContent::Audio { pitch_semitones, gain_db, algo, stretch, .. } => {
            // As it is, it is no more than read: read at another speed is what a sound of
            // another size does. One that is stretched already stays as it was made.
            if *stretch == 1.0 && *pitch_semitones == 0.0 {
                *algo = StretchAlgo::Resample;
            }
            if *algo == StretchAlgo::Resample {
                clip.len = MusicalTime::from_beats(clip.len.beats() * lower(-up));
            }
            *pitch_semitones += up;
            *gain_db -= down as f32;
        }
    }
    clip
}

/// The first place from `from` on that has nothing on any track for so long.
fn free(doc: &Document, from: MusicalTime, long: MusicalTime) -> MusicalTime {
    let notes = doc.tracks.iter().flat_map(|t| &t.clips).map(|c| (c.start, c.start + c.len));
    let audio = doc.tracks.iter().flat_map(|t| &t.audio_clips).map(|c| (c.start, c.start + c.len));
    let mut all: Vec<_> = notes.chain(audio).collect();
    all.sort();
    all.into_iter().fold(from, |at, (start, end)| match start < at + long && end > at {
        true => MusicalTime::from_beats((end.beats() + 0.5).ceil()),
        false => at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Selection;
    use applause_model::clip::{AudioClip, AudioSource};
    use applause_model::ids::{ClipId, TrackId};
    use applause_model::track::{Track, TrackKind};

    fn song(clips: &[(i64, i64)]) -> (Document, Vec<clips::Ref>) {
        let mut doc = Document::default();
        let mut t = Track::new(TrackId(1), TrackKind::Audio, "Steps".into());
        let beat = MusicalTime::BEAT;
        let clip = |(i, (at, len)): (usize, &(i64, i64))| {
            AudioClip::new(ClipId(i as u64 + 1), AudioSource::File("a.wav".into()), beat * *at, beat * *len, 0)
        };
        t.audio_clips = clips.iter().enumerate().map(clip).collect::<Vec<_>>().into();
        doc.tracks.push(t);
        let mut sel = Selection::new();
        sel.add_clip(TrackId(1), ClipId(1));
        let all = clips::of(&doc, &sel);
        (doc, all)
    }

    fn rand() -> impl FnMut() -> f64 {
        let mut n = 0.3;
        move || {
            n = (n + 0.377_f64).fract();
            n
        }
    }

    #[test]
    fn none_is_quite_like_another_and_none_touches_the_next() {
        let (doc, sel) = song(&[(0, 1)]);
        let all = varied(&doc, &sel, 5, rand());
        assert_eq!(all.len(), 5);
        let pitch = |c: &CopiedClip| match c.content {
            CopiedContent::Audio { pitch_semitones, gain_db, .. } => {
                assert!((-3.6..=0.0).contains(&gain_db));
                pitch_semitones
            }
            _ => unreachable!(),
        };
        let pitches: Vec<f64> = all.iter().map(|(_, c)| pitch(&c[0])).collect();
        assert!(pitches.iter().all(|p| p.abs() <= 2.0));
        let spread = pitches.iter().fold(f64::MIN, |a, b| a.max(*b)) - pitches.iter().fold(f64::MAX, |a, b| a.min(*b));
        assert!(spread > 1.2, "{pitches:?}");
        for pair in all.windows(2) {
            assert!(pair[0].0 + pair[0].1[0].len < pair[1].0);
        }
        // Lower is slower, so that all of it is there.
        for ((_, c), p) in all.iter().zip(&pitches) {
            assert!((c[0].len.beats() - 2f64.powf(-p / 12.0)).abs() < 0.01);
        }
    }

    #[test]
    fn they_go_where_nothing_is() {
        // After the first there is room for one, and not for three.
        let (doc, sel) = song(&[(0, 1), (4, 1)]);
        let beat = MusicalTime::BEAT;
        assert_eq!(varied(&doc, &sel, 1, rand())[0].0, beat * 2);
        assert_eq!(varied(&doc, &sel, 3, rand())[0].0, beat * 6);
    }
}
