//! **What only listening to a clip can say**: how loud it is, and where in it
//! there is nothing.
//!
//! A clip is measured as it is heard, stretched, tuned and turned round, before
//! its track does anything with it. So two pieces of one recording are two
//! sounds, and what is outside a clip's edges counts for nothing.
//!
//! Neither changes a recording. One sets the clips' own levels, the ones that
//! are dragged on them, and the other cuts the clips, and all of it can be
//! dragged back afterwards.

use applause_model::clip::{AudioClip, ClipCommand};
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::Track;
use applause_model::Command;
use applause_time::MusicalTime;

use super::cut_out::{pieces, Span};
use super::exporting::Heard;
use super::Session;

/// How loud clips are to be made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClipLevel {
    /// Each so that its highest peak is there, in dB under full scale.
    Peak(f32),
    /// All as loud as one another, to the ear: about as loud as they are
    /// between them, or less where one of them would clip.
    Alike,
}

/// A clip with less than this in it is silence, and is not turned up.
const NOTHING: f32 = -80.0;
/// The most a clip is turned up or down, in dB.
const MOST: f32 = 48.0;
/// The highest a peak gets by making clips alike.
const CEILING: f32 = -0.3;

/// How often the level is looked at, in seconds.
const LOOK: f64 = 0.005;
/// A gap shorter than this is part of the playing.
const GAP: f64 = 0.25;
/// What is kept before a sound, so that its attack is whole, and after it, so
/// that it dies away.
const BEFORE: f64 = 0.02;
const AFTER: f64 = 0.12;

fn db(level: f32) -> f32 {
    20.0 * level.max(1e-9).log10()
}

/// Where `sound` is under `floor` for long enough to be cut, in samples, with
/// what is to be kept round the sounds taken off.
fn silences(sound: &[Vec<f32>], floor: f32, rate: f64) -> Vec<(usize, usize)> {
    let frames = sound.first().map_or(0, Vec::len);
    let look = ((LOOK * rate) as usize).max(1);
    let loud = |at: usize| {
        let to = (at + look).min(frames);
        sound
            .iter()
            .any(|side| side[at..to].iter().any(|s| s.abs() >= floor))
    };
    let mut out = Vec::new();
    let mut quiet_from = Some(0);
    let mut close = |from: usize, to: usize| {
        let a = if from == 0 {
            0
        } else {
            from + (AFTER * rate) as usize
        };
        let b = if to == frames {
            frames
        } else {
            to.saturating_sub((BEFORE * rate) as usize)
        };
        let gap = if from == 0 || to == frames {
            2.0 * LOOK
        } else {
            GAP
        };
        if b > a && (to - from) as f64 >= gap * rate {
            out.push((a, b));
        }
    };
    for at in (0..frames).step_by(look) {
        match (loud(at), quiet_from) {
            (true, Some(from)) => {
                close(from, at);
                quiet_from = None;
            }
            (false, None) => quiet_from = Some(at),
            _ => {}
        }
    }
    if let Some(from) = quiet_from {
        close(from, frames);
    }
    out
}

impl Session {
    /// The clip `id` of `track`, by itself.
    fn audio_clip(&self, (track, id): (TrackId, ClipId)) -> Option<AudioClip> {
        let t = self.history.document().track(track)?;
        t.audio_clips.iter().find(|c| c.id == id).cloned()
    }

    /// What `clip` sounds like by itself, or why that cannot be said.
    fn heard_alone(&mut self, track: TrackId, clip: &AudioClip) -> Result<Vec<Vec<f32>>, String> {
        let Some(t) = self.history.document().track(track) else {
            return Err(format!("there is no track {track}"));
        };
        let mut only = Track::new(t.id, t.kind, t.name.clone());
        only.audio_clips = [AudioClip {
            muted: false,
            ..clip.clone()
        }]
        .into_iter()
        .collect();
        if self.sources.get(&clip.source).is_none() {
            let name = clip.name.as_deref().unwrap_or("one of the clips");
            return Err(format!("the recording of {name} could not be read"));
        }
        let (a, b) = (
            self.samples(clip.start),
            self.samples(clip.start + clip.len),
        );
        self.sound_of(only, a, b.saturating_sub(a).max(1))
    }

    /// What sets the levels of these clips to `to`. Nothing for one that is
    /// silent.
    pub fn levelled(
        &mut self,
        clips: &[(TrackId, ClipId)],
        to: ClipLevel,
    ) -> Result<Vec<Command>, String> {
        let mut measured = Vec::new();
        for &(track, id) in clips {
            let Some(c) = self.audio_clip((track, id)) else {
                continue;
            };
            // At its own level: that is what is looked for. Fades are no part
            // of how loud a sound is.
            let plain = AudioClip {
                gain_db: 0.0,
                fade_in: MusicalTime::ZERO,
                fade_out: MusicalTime::ZERO,
                ..c.clone()
            };
            let sound = self.heard_alone(track, &plain)?;
            let (l, r) = (&sound[0], sound.last().expect("a side"));
            let mut heard = Heard::new(self.cfg.sample_rate as u32);
            // Loudness is measured over stretches longer than a drum hit: such
            // a one is heard several times.
            let enough = self.cfg.sample_rate as usize * 2;
            for _ in 0..(enough / l.len().max(1)).clamp(1, 100) {
                heard.push(l, r);
            }
            let (loud, _) = heard.said();
            let sides = sound.iter().flatten();
            let peak = db(sides.fold(0.0f32, |m, s| m.max(s.abs())));
            if peak > NOTHING {
                measured.push((track, c, loud, peak));
            }
        }
        if measured.is_empty() {
            return Err("there is nothing to hear in what is selected".into());
        }
        let mean = measured
            .iter()
            .map(|(_, c, loud, _)| loud + c.gain_db)
            .sum::<f32>();
        let mean = mean / measured.len() as f32;
        let room = measured
            .iter()
            .map(|(_, _, loud, peak)| loud + CEILING - peak);
        let alike = room.fold(mean, f32::min);
        let set = measured.into_iter().filter_map(|(track, c, loud, peak)| {
            let gain = match to {
                ClipLevel::Peak(to) => to - peak,
                ClipLevel::Alike => alike - loud,
            };
            // To a hundredth, which is what is shown and more than is heard.
            let gain_db = (gain.clamp(-MOST, MOST) * 100.0).round() / 100.0;
            (gain_db != c.gain_db).then(|| {
                let (fade_in, fade_out) = (c.fade_in, c.fade_out);
                let clip = c.id;
                Command::from(ClipCommand::SetAudioMix {
                    track,
                    clip,
                    gain_db,
                    fade_in,
                    fade_out,
                })
            })
        });
        Ok(set.collect())
    }

    /// What cuts out of these clips the stretches in which they stay under
    /// `below` dB, and how many pieces are left of them. What is left is where
    /// it was.
    pub fn without_silence(
        &mut self,
        clips: &[(TrackId, ClipId)],
        below: f32,
    ) -> Result<(Vec<Command>, usize), String> {
        let floor = 10f32.powf(below / 20.0);
        let rate = f64::from(self.cfg.sample_rate);
        let mut cmds = Vec::new();
        let (mut pieces_left, mut all_quiet) = (0, true);
        for &(track, id) in clips {
            let Some(c) = self.audio_clip((track, id)) else {
                continue;
            };
            let sound = self.heard_alone(track, &c)?;
            let begins = self.samples(c.start);
            let tempo = &self.history.document().tempo;
            let at = |s: usize| tempo.samples_to_ticks(begins + s as u64, rate as u32);
            let quiet: Vec<Span> = (silences(&sound, floor, rate).into_iter())
                .map(|(a, b)| (at(a), at(b)))
                .collect();
            let Some(left) = pieces((c.start, c.start + c.len), &quiet) else {
                (pieces_left, all_quiet) = (pieces_left + 1, false);
                continue;
            };
            // All of it is under the line: more likely the line that is wrong.
            if left.is_empty() {
                pieces_left += 1;
                continue;
            }
            all_quiet = false;
            pieces_left += left.len();
            let t = self.history.document().track(track).cloned();
            self.cut_audio(
                &t.expect("it has the clip"),
                &c,
                &left,
                (&[], &[]),
                &mut cmds,
            );
        }
        match (all_quiet, cmds.is_empty()) {
            (true, _) => Err(format!("all of it is under {below} dB: nothing was cut")),
            (_, true) => Err(format!("it is never under {below} dB for long")),
            _ => Ok((cmds, pieces_left)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gap_is_cut_with_room_for_what_is_round_it_and_a_breath_is_not() {
        let rate = 1000.0;
        let mut sound = vec![0.0; 3000];
        sound[500..1000].fill(0.5);
        sound[1100..1200].fill(0.5);
        sound[2000..2600].fill(-0.5);
        let cut = silences(&[sound], 0.1, rate);
        assert_eq!(cut, [(0, 480), (1320, 1980), (2720, 3000)]);
    }
}
