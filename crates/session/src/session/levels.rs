//! **What only listening to a clip can say**: how loud it is, where in it there is
//! nothing, how fast it goes, and what notes are in it.
//!
//! A clip is measured as it is heard, stretched, tuned and turned round, before
//! its track does anything with it. So two pieces of one recording are two
//! sounds, and what is outside a clip's edges counts for nothing.
//!
//! None of it changes a recording. Levels are the clips' own, the ones that are
//! dragged on them, and silence is cut by cutting the clips, and all of it can be
//! dragged back afterwards.

use std::collections::BTreeMap;
use std::sync::Arc;

use applause_dsp::even::Hand;
use applause_dsp::beat::{self, Beat};
use applause_dsp::effects::denoise::{self, Noise};
use applause_dsp::written::{self, Hit, Melody};
use applause_dsp::tone::{self, Tone};
use applause_dsp::tune::hand::Voice;
use applause_engine::{NodeId, Tap};
use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::ids::{ClipId, TrackId};
use applause_model::routing::RoutingCommand;
use applause_model::track::Track;
use applause_model::Command;
use applause_time::MusicalTime;

use super::cut_out::pieces;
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

/// How loud a clip is from one moment to the next, which is all there is to know for what
/// would be cut out of it at any level.
#[derive(Clone, Debug)]
pub struct Loudness {
    from: MusicalTime,
    to: MusicalTime,
    begins: u64,
    /// The highest peak of every [`LOOK`].
    peaks: Vec<f32>,
    frames: usize,
}

/// The highest peak of `sound` in every [`LOOK`].
fn peaks(sound: &[Vec<f32>], rate: f64) -> Vec<f32> {
    let look = ((LOOK * rate) as usize).max(1);
    let frames = sound.first().map_or(0, Vec::len);
    let peak = |at: usize| {
        let to = (at + look).min(frames);
        let all = sound.iter().flat_map(|side| &side[at..to]);
        all.fold(0.0, |m: f32, s| m.max(s.abs()))
    };
    (0..frames).step_by(look).map(peak).collect()
}

/// Where a sound of these peaks is under `floor` for long enough to be cut, in samples, with
/// what is to be kept round the sounds taken off.
fn silences(peaks: &[f32], frames: usize, floor: f32, rate: f64) -> Vec<(usize, usize)> {
    let look = ((LOOK * rate) as usize).max(1);
    let loud = |at: usize| peaks[at / look] >= floor;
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

/// The level between somebody speaking and the room they speak in, in dB, of all the peaks
/// there are from the lowest to the highest. None where all is silence.
fn under_speech(peaks: &[f32]) -> Option<f32> {
    let of = |part: f32| Some(db(*peaks.get((peaks.len() as f32 * part) as usize)?));
    let (room, loud) = (of(0.1)?, of(0.98)?);
    (loud > NOTHING).then(|| (loud - 30.0).max(room + 6.0).min(loud - 12.0))
}

/// How many places of something long are listened to, and for how long, in seconds; and how
/// much is played before each, for what would be sounding there already.
const PLACES: u64 = 8;
const LONG: f32 = 3.0;
const LEAD: f32 = 1.0;

/// All of something short, and otherwise as many places, evenly: where each begins, and how
/// long it is.
fn places(rate: f32, from: u64, to: u64) -> Vec<(u64, u64)> {
    let (all, long) = (to.saturating_sub(from), (LONG * rate) as u64);
    if all <= PLACES * long {
        return vec![(from, all)];
    }
    (0..PLACES).map(|k| (from + (all - long) * k / (PLACES - 1), long)).collect()
}

impl Session {
    /// The beat of what these clips of a track play, all of them one recording, heard at
    /// its own speed whatever theirs is, and counted from where the first of them begins.
    /// `None` where no steady one is heard.
    ///
    /// Clips at different speeds are no one recording: that is refused.
    pub fn beat_of(&mut self, track: TrackId, clips: &[ClipId]) -> Result<Option<Beat>, String> {
        let clips = clips.iter().filter_map(|id| self.audio_clip((track, *id)));
        let clips: Vec<AudioClip> = clips.collect();
        let Some(from) = clips.iter().map(|c| c.start).min() else {
            return Err("there is no audio clip to listen to".into());
        };
        let rate = clips[0].read_rate();
        if clips.iter().any(|c| (c.read_rate() / rate - 1.0).abs() > 1e-6) {
            let why = "these clips are at different speeds: first bring them back to their own";
            return Err(why.into());
        }
        let tempo = &self.history.document().tempo;
        let begins = tempo.seconds_at(from);
        // Where something is once it is all at its own speed.
        let place = |at| {
            let after = (tempo.seconds_at(at) - begins) * rate;
            let after = after.min(beat::LONGEST);
            MusicalTime::from_beats(tempo.beat_at_seconds(begins + after))
        };
        let plain = |c: AudioClip| {
            let (start, end) = (place(c.start), place(c.start + c.len));
            AudioClip {
                gain_db: 0.0,
                fade_in: MusicalTime::ZERO,
                fade_out: MusicalTime::ZERO,
                stretch: 1.0,
                pitch_semitones: 0.0,
                algo: StretchAlgo::Resample,
                muted: false,
                start,
                len: end - start,
                ..c
            }
        };
        let clips: Vec<AudioClip> = clips.into_iter().map(plain).collect();
        let sides = self.heard_together(track, clips)?;
        let frames = sides.first().map_or(0, Vec::len);
        let mono: Vec<f32> = (0..frames)
            .map(|k| sides.iter().map(|side| side[k]).sum())
            .collect();
        Ok(beat::beat(&mono, self.sample_rate()))
    }

    /// Where something is struck in what these clips play together, as they are heard now,
    /// in seconds of the song. Clips of several tracks are several microphones at the
    /// same playing, and what is struck in one of them is struck in all.
    pub fn hits_of(&mut self, clips: &[(TrackId, ClipId)]) -> Result<Vec<f64>, String> {
        Ok(self.struck_in(clips)?.into_iter().map(|(at, _)| at).collect())
    }

    /// Likewise, each with how hard it is struck, as a velocity would say it: what sounds
    /// four times as loud was struck twice as hard.
    pub fn struck_in(&mut self, clips: &[(TrackId, ClipId)]) -> Result<Vec<(f64, f32)>, String> {
        let (mix, begins) = self.played_by(clips)?;
        let (rate, begins) = (self.cfg.sample_rate, begins as f64);
        let hits = applause_dsp::parts::stretch::hits::find(&[&mix], rate);
        let ends = hits.iter().skip(1).copied().chain([mix.len()]);
        let hard = |at: usize, end: usize| {
            let end = end.min(at + (0.05 * rate) as usize).min(mix.len());
            let of = &mix[at.min(end)..end];
            (of.iter().map(|x| x * x).sum::<f32>() / of.len().max(1) as f32).powf(0.25)
        };
        let hits = hits.iter().zip(ends);
        Ok(hits.map(|(&at, end)| ((begins + at as f64) / f64::from(rate), hard(at, end))).collect())
    }

    /// What is heard in `clips` now, and when the same thing is heard in the recordings of
    /// the track `lead`, in seconds of the song: for the one to be put where the other is
    /// (`applause_dsp::line_up`).
    pub fn with_the_lead(
        &mut self,
        lead: TrackId,
        clips: &[(TrackId, ClipId)],
    ) -> Result<Vec<(f64, f64)>, String> {
        /// How far apart the two may be, in seconds.
        const FURTHEST: f64 = 0.4;
        let (double, begins) = self.played_by(clips)?;
        let rate = self.cfg.sample_rate;
        let room = (FURTHEST * f64::from(rate)) as u64;
        let (from, to) = (begins.saturating_sub(room), begins + double.len() as u64 + room);
        let track = self.history.document().track(lead).ok_or("that track is not there any more")?;
        let name = track.name.clone();
        let about = track.audio_clips.iter().filter(|c| {
            !c.muted && self.samples(c.start) < to && self.samples(c.start + c.len) > from
        });
        let about: Vec<_> = about.map(|c| (lead, c.id)).collect();
        if about.is_empty() {
            return Err(format!("there is no recording on {name} at the same time"));
        }
        let (sung, sung_from) = self.played_by(&about)?;
        // Both from the same moment, and no more of the lead than that.
        let mut one = vec![0.0; (to - from) as usize];
        for (k, x) in sung.iter().enumerate() {
            let at = (sung_from + k as u64).checked_sub(from);
            if let Some(slot) = at.and_then(|at| one.get_mut(at as usize)) {
                *slot = *x;
            }
        }
        let mut other = vec![0.0; (begins - from) as usize];
        other.extend(double);
        other.resize(one.len(), 0.0);
        let found = applause_dsp::line_up::line_up(&one, &other, rate, FURTHEST);
        let whole = from as f64 / f64::from(rate);
        Ok(found.into_iter().map(|(at, to)| (whole + at, whole + to)).collect())
    }

    /// What the song is like, and what its reference tracks are like: how loud each third of
    /// an octave is beside the rest (`applause_dsp::tone`). Both are listened to here and
    /// there from beginning to end, the song as it leaves the master.
    pub fn tones(&mut self) -> Result<(Tone, Tone), String> {
        let rate = self.sample_rate();
        let mut theirs = tone::Ear::new(rate);
        let tracks = self.history.document().tracks.iter();
        let tracks: Vec<Track> = tracks.filter(|t| t.reference).cloned().collect();
        if tracks.is_empty() {
            return Err("there is no reference track".into());
        }
        for t in tracks {
            let clips = || t.audio_clips.iter().filter(|c| !c.muted);
            let (Some(from), Some(end)) =
                (clips().map(|c| c.start).min(), clips().map(|c| c.start + c.len).max())
            else {
                continue;
            };
            for (from, long) in places(rate, self.samples(from), self.samples(end)) {
                let sides = self.sound_of(t.clone(), from, long.max(1))?;
                theirs.hear(&sides[0], sides.last().expect("a side"));
            }
        }
        let theirs = theirs.tone().ok_or("nothing is heard on the reference track")?;

        let mut ours = tone::Ear::new(rate);
        self.here_and_there(|l, r| ours.hear(l, r));
        let ours = ours.tone().ok_or("there is nothing to hear in the song yet")?;
        Ok((ours, theirs))
    }

    /// Listen to the song as it leaves the master, here and there from beginning to end.
    fn here_and_there(&mut self, mut heard: impl FnMut(&[f32], &[f32])) {
        let rate = self.sample_rate();
        let end = self.samples(self.end());
        let at = |sample: u64, s: &Self| {
            s.history.document().tempo.samples_to_beats(sample, s.cfg.sample_rate as u32)
        };
        for (from, long) in places(rate, 0, end) {
            let early = from.saturating_sub((LEAD * rate) as u64);
            let (a, b) = (at(early, self), at(from + long, self));
            let (a, b) = (MusicalTime::from_beats(a), MusicalTime::from_beats(b));
            let (l, r) = self.bounce(a, b);
            let skip = ((from - early) as usize).min(l.len());
            heard(&l[skip..], &r[skip..]);
        }
    }

    /// How loud each track of the song that plays clips is before its fader, in LUFS:
    /// listened to here and there through the song, and where it plays itself if it does
    /// not in any of those. Muted ones are not listened to.
    pub fn before_the_faders(&mut self) -> Result<Vec<(TrackId, f32)>, String> {
        /// How much of a track is enough to go by, in seconds.
        const ENOUGH: f32 = 1.5;
        self.capture_plugins();
        let rate = self.sample_rate();
        let mut spots = places(rate, 0, self.samples(self.end()));
        let doc = self.history.document();
        let plays = |t: &&Track| {
            let notes = t.clips.iter().any(|c| !c.muted && !c.notes.is_empty());
            t.in_song() && !t.mute && (notes || t.audio_clips.iter().any(|c| !c.muted))
        };
        let mut ids = Vec::new();
        for t in doc.tracks.iter().filter(plays) {
            ids.push(t.id);
            let notes = t.clips.iter().filter(|c| !c.muted && !c.notes.is_empty());
            let notes = notes.map(|c| (c.start + c.notes.iter().map(|n| n.start).min().unwrap_or_default(), c.start + c.len));
            let sounds = t.audio_clips.iter().filter(|c| !c.muted).map(|c| (c.start, c.start + c.len));
            let clips: Vec<(u64, u64)> = (notes.chain(sounds))
                .map(|(a, b)| (self.samples(a), self.samples(b)))
                .collect();
            let within = |(from, long): &(u64, u64)| -> u64 {
                let part = |(a, b): &(u64, u64)| (*b).min(from + long).saturating_sub(*from.max(a));
                clips.iter().map(part).max().unwrap_or(0)
            };
            if spots.iter().map(within).sum::<u64>() < (ENOUGH * rate) as u64 {
                let longest = clips.iter().max_by_key(|(a, b)| b.saturating_sub(*a));
                spots.extend(longest.map(|(a, b)| (*a, (b - a).min((LONG * rate) as u64))));
            }
        }
        if ids.is_empty() {
            return Err("there is no track with anything on it".into());
        }
        let nodes: Vec<NodeId> = ids.iter().map(|id| NodeId(id.get())).collect();
        let mut heard: Vec<Heard> = ids.iter().map(|_| Heard::new(rate as u32)).collect();
        for (from, long) in spots.into_iter().filter(|(_, long)| *long > 0) {
            let early = from.saturating_sub((LEAD * rate) as u64);
            let mut skip = (from - early) as usize;
            self.render_captures(early, from + long, Tap::PreFader, &nodes, |captures| {
                let had = captures.first().map_or(0, |c| c.l.len());
                let off = skip.min(had);
                for (c, h) in captures.iter_mut().zip(&mut heard) {
                    h.push(&c.l[off..], &c.r[off..]);
                    c.l.clear();
                    c.r.clear();
                }
                skip -= off;
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        }
        Ok(ids.into_iter().zip(heard.iter().map(|h| h.said().0)).collect())
    }

    /// How loud the mix that is heard is, and how loud the other of the two that are
    /// compared, in LUFS.
    pub fn both_mixes(&mut self) -> Result<(f32, f32), String> {
        if self.history.document().other_mix.is_none() {
            return Err("there is only one mix".into());
        }
        self.capture_plugins();
        let loud = |s: &mut Self| {
            let mut heard = Heard::new(s.sample_rate() as u32);
            s.here_and_there(|l, r| heard.push(l, r));
            heard.said().0
        };
        let now = loud(self);
        // Gone over to without an edit, and back to what was there to the letter.
        let was = self.history.document().clone();
        self.history.amend(|d| d.apply(RoutingCommand::SwapMix));
        let other = loud(self);
        self.history.amend(|d| *d = was);
        self.publish();
        match now.min(other) > -69.0 {
            true => Ok((now, other)),
            false => Err("there is nothing to hear in one of them".into()),
        }
    }

    /// The noise that is there all the time in the recordings of `track`, at the level the
    /// track's first effect gets it, listened to for where there is nothing else
    /// (`applause_dsp::effects::denoise::learn`).
    pub fn noise_on(&mut self, track: TrackId) -> Result<Noise, String> {
        /// How much is listened to, in seconds: a noise that is there all the time is there
        /// in the first minutes too.
        const ENOUGH: f32 = 180.0;
        let doc = self.history.document();
        let t = doc.track(track).ok_or("that track is not there any more")?;
        let name = t.name.clone();
        let clips: Vec<AudioClip> = t.audio_clips.iter().filter(|c| !c.muted).cloned().collect();
        if clips.is_empty() {
            return Err(format!("there is no recording on {name} to listen to"));
        }
        let rate = self.sample_rate();
        let mut heard = vec![Vec::new(), Vec::new()];
        for clip in clips {
            let plain = AudioClip { fade_in: MusicalTime::ZERO, fade_out: MusicalTime::ZERO, ..clip };
            let sides = self.heard_together(track, vec![plain])?;
            for (heard, side) in heard.iter_mut().zip([sides.first(), sides.last()]) {
                heard.extend(side.into_iter().flatten());
                // Silence, by which the end of one is not taken for the beginning of the next.
                heard.extend([0.0; 256]);
            }
            if heard[0].len() as f32 > ENOUGH * rate {
                break;
            }
        }
        denoise::learn(&heard, rate).ok_or_else(|| {
            format!(
                "Nowhere on {name} is there only noise to learn from: leave a second or two of \
                 quiet in the recording, before the first note or between two"
            )
        })
    }

    /// What these clips play together without their gains and fades, and the sample of the
    /// song it begins at.
    fn played_by(&mut self, clips: &[(TrackId, ClipId)]) -> Result<(Vec<f32>, u64), String> {
        let all = clips.iter().filter_map(|at| Some((at.0, self.audio_clip(*at)?)));
        let all: Vec<(TrackId, AudioClip)> = all.collect();
        let Some(from) = all.iter().map(|(_, c)| c.start).min() else {
            return Err("there is no audio clip to listen to".into());
        };
        let mut tracks: Vec<TrackId> = all.iter().map(|(t, _)| *t).collect();
        tracks.sort_unstable();
        tracks.dedup();
        let mut mix: Vec<f32> = Vec::new();
        for track in tracks {
            let plain = |c: &AudioClip| AudioClip {
                gain_db: 0.0,
                fade_in: MusicalTime::ZERO,
                fade_out: MusicalTime::ZERO,
                muted: false,
                ..c.clone()
            };
            let clips: Vec<_> =
                all.iter().filter(|(t, _)| *t == track).map(|(_, c)| plain(c)).collect();
            let first = clips.iter().map(|c| c.start).min().unwrap_or(from);
            let at = (self.samples(first) - self.samples(from)) as usize;
            let sides = self.heard_together(track, clips)?;
            let long = at + sides.first().map_or(0, Vec::len);
            mix.resize(mix.len().max(long), 0.0);
            for side in &sides {
                mix[at..].iter_mut().zip(side).for_each(|(m, x)| *m += x);
            }
        }
        Ok((mix, self.samples(from)))
    }

    /// The melody of what this clip plays, as it is played now, in seconds from where it
    /// begins. See [`written::melody`].
    pub fn melody_of(&mut self, at: (TrackId, ClipId)) -> Result<Melody, String> {
        let (sides, rate) = self.as_written(at)?;
        Ok(written::melody(&sides[0], &sides[sides.len() - 1], rate))
    }

    /// What is sung in this recording, listened to now if it has not been.
    pub fn voice_of(&mut self, source: &AudioSource) -> Result<Arc<Voice>, String> {
        let none = || "there is no sound for that clip".to_string();
        self.sources.voice_now(source).ok_or_else(none)
    }

    /// The drums this clip plays, likewise. See [`written::drums`].
    pub fn drums_of(&mut self, at: (TrackId, ClipId)) -> Result<Vec<Hit>, String> {
        let (sides, rate) = self.as_written(at)?;
        Ok(written::drums(&sides[0], &sides[sides.len() - 1], rate))
    }

    /// One side or two of this clip without its fades, for the notes in them.
    fn as_written(&mut self, at: (TrackId, ClipId)) -> Result<(Vec<Vec<f32>>, f32), String> {
        let Some(c) = self.audio_clip(at) else {
            return Err("that clip is not there any more".into());
        };
        let plain = AudioClip {
            gain_db: 0.0,
            fade_in: MusicalTime::ZERO,
            fade_out: MusicalTime::ZERO,
            ..c
        };
        let sides = self.heard_alone(at.0, &plain)?;
        match sides.is_empty() {
            true => Err("there was nothing to listen to".into()),
            false => Ok((sides, self.sample_rate())),
        }
    }

    /// The clip `id` of `track`, by itself.
    pub(super) fn audio_clip(&self, (track, id): (TrackId, ClipId)) -> Option<AudioClip> {
        let t = self.history.document().track(track)?;
        t.audio_clips.iter().find(|c| c.id == id).cloned()
    }

    /// What `clip` sounds like by itself, or why that cannot be said.
    fn heard_alone(&mut self, track: TrackId, clip: &AudioClip) -> Result<Vec<Vec<f32>>, String> {
        let clip = AudioClip {
            muted: false,
            ..clip.clone()
        };
        self.heard_together(track, vec![clip])
    }

    /// What `clips` sound like on `track` with nothing else there, from where the first
    /// begins to where the last ends.
    pub(super) fn heard_together(
        &mut self,
        track: TrackId,
        clips: Vec<AudioClip>,
    ) -> Result<Vec<Vec<f32>>, String> {
        let Some(t) = self.history.document().track(track) else {
            return Err(format!("there is no track {track}"));
        };
        let mut only = Track::new(t.id, t.kind, t.name.clone());
        if let Some(c) = clips.iter().find(|c| self.sources.get(&c.source).is_none()) {
            let name = c.name.as_deref().unwrap_or("one of the clips");
            return Err(format!("the recording of {name} could not be read"));
        }
        let from = clips.iter().map(|c| c.start).min().unwrap_or_default();
        let to = clips.iter().map(|c| c.start + c.len).max().unwrap_or_default();
        only.audio_clips = clips.into_iter().collect();
        let (a, b) = (self.samples(from), self.samples(to));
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

    /// How loud these clips are to be from one moment to the next, so that all that is heard
    /// of them is as loud as the rest (`applause_dsp::even`): a line for each track that has
    /// any, in seconds of the song and decibels. The clips of a track are listened to one
    /// after the other, as they are without the lines and the fades they have.
    pub fn ridden(
        &mut self,
        clips: &[(TrackId, ClipId)],
        hand: Hand,
    ) -> Result<Vec<(TrackId, Vec<(f64, f32)>)>, String> {
        let mut tracks: Vec<TrackId> = Vec::new();
        for (track, _) in clips {
            if !tracks.contains(track) {
                tracks.push(*track);
            }
        }
        let rate = self.cfg.sample_rate;
        let mut out = Vec::new();
        for track in tracks {
            let its = clips.iter().filter(|c| c.0 == track);
            let plain = |c: AudioClip| AudioClip {
                levels: Default::default(),
                fade_in: MusicalTime::ZERO,
                fade_out: MusicalTime::ZERO,
                muted: false,
                ..c
            };
            let its: Vec<_> = its.filter_map(|at| self.audio_clip(*at)).map(plain).collect();
            let Some(from) = its.iter().map(|c| c.start).min() else {
                continue;
            };
            let begins = self.samples(from) as f64 / f64::from(rate);
            let sound = self.heard_together(track, its)?;
            let sides = (&sound[0], sound.last().expect("a side"));
            let line = applause_dsp::even::ridden(sides.0, sides.1, rate, hand);
            out.extend(line.map(|line| {
                (track, line.into_iter().map(|(at, db)| (begins + at, db)).collect())
            }));
        }
        match out.is_empty() {
            true => Err("there is nothing to hear in what is selected".into()),
            false => Ok(out),
        }
    }

    /// What makes each reference track as loud, in all it plays, as `to` LUFS: its clips
    /// are all turned up or down by the same. It is measured after its fader and as it is
    /// panned, which is how it is heard, but without its effects.
    pub fn references_at(&mut self, to: f32) -> Result<Vec<Command>, String> {
        let tracks = self.history.document().tracks.iter();
        let tracks: Vec<Track> = tracks.filter(|t| t.reference).cloned().collect();
        let (mut set, mut heard_any) = (Vec::new(), false);
        for t in tracks {
            let from = t.audio_clips.iter().map(|c| c.start).min().unwrap_or_default();
            let end = t.audio_clips.iter().map(|c| c.start + c.len).max().unwrap_or_default();
            let (from, end) = (self.samples(from), self.samples(end));
            if end <= from {
                continue;
            }
            let mut only = Track::new(t.id, t.kind, t.name.clone());
            only.audio_clips = t.audio_clips.clone();
            (only.gain_db, only.pan, only.width) = (t.gain_db, t.pan, t.width);
            only.shelves = t.shelves;
            let sound = self.sound_at(only, Tap::PostFader, from, end - from)?;
            let mut heard = Heard::new(self.cfg.sample_rate as u32);
            heard.push(&sound[0], sound.last().expect("a side"));
            let (loud, _) = heard.said();
            if !(loud.is_finite() && loud > NOTHING) {
                continue;
            }
            heard_any = true;
            for c in t.audio_clips.iter() {
                let gain = (c.gain_db + to - loud).clamp(-MOST, MOST);
                let gain_db = (gain * 100.0).round() / 100.0;
                let (track, clip, fade_in, fade_out) = (t.id, c.id, c.fade_in, c.fade_out);
                let mix = ClipCommand::SetAudioMix { track, clip, gain_db, fade_in, fade_out };
                set.extend((gain_db != c.gain_db).then(|| Command::from(mix)));
            }
        }
        match heard_any {
            true => Ok(set),
            false => Err("there is nothing to hear on a reference track".into()),
        }
    }

    /// How loud a clip is all along, for [`quiet_in`](Self::quiet_in).
    pub fn loudness_of(&mut self, track: TrackId, clip: ClipId) -> Result<Loudness, String> {
        let c = self.audio_clip((track, clip)).ok_or("there is no such clip")?;
        let sound = self.heard_alone(track, &c)?;
        let rate = f64::from(self.cfg.sample_rate);
        Ok(Loudness {
            from: c.start,
            to: c.start + c.len,
            begins: self.samples(c.start),
            peaks: peaks(&sound, rate),
            frames: sound.first().map_or(0, Vec::len),
        })
    }

    /// Where a clip stays under `below` dB for so long that
    /// [`without_silence`](Self::without_silence) cuts it out.
    pub fn quiet_in(&self, clip: &Loudness, below: f32) -> Vec<(MusicalTime, MusicalTime)> {
        let rate = self.cfg.sample_rate;
        let tempo = &self.history.document().tempo;
        let at = |s: usize| tempo.samples_to_ticks(clip.begins + s as u64, rate as u32);
        let floor = 10f32.powf(below / 20.0);
        let all = silences(&clip.peaks, clip.frames, floor, rate.into());
        let all = all.into_iter().map(|(a, b)| (at(a), at(b).min(clip.to)));
        all.filter(|(a, b)| a < b).collect()
    }

    /// Where nobody is heard on any of these clips for longer than `longest` seconds, between
    /// the first sound and the last: what to take out of each such pause for it to be that
    /// long. What is a pause is told for each track by how loud it is when it is loud, and by
    /// its noise.
    pub fn pauses(
        &mut self,
        clips: &[(TrackId, ClipId)],
        longest: f64,
    ) -> Result<Vec<(MusicalTime, MusicalTime)>, String> {
        let mut tracks: BTreeMap<TrackId, Vec<Loudness>> = BTreeMap::new();
        for &(track, clip) in clips {
            let heard = self.loudness_of(track, clip)?;
            tracks.entry(track).or_default().push(heard);
        }
        let tempo = self.history.document().tempo.clone();
        let mut heard: Vec<(f64, f64)> = Vec::new();
        for clips in tracks.values() {
            let mut peaks: Vec<f32> = clips.iter().flat_map(|c| &c.peaks).copied().collect();
            peaks.sort_by(f32::total_cmp);
            let Some(below) = under_speech(&peaks) else { continue };
            for c in clips {
                let quiet = self.quiet_in(c, below);
                let sounds = crate::compile::uncovered((c.from, c.to), quiet.into_iter());
                heard.extend(sounds.into_iter().map(|(a, b)| (tempo.seconds_at(a), tempo.seconds_at(b))));
            }
        }
        heard.sort_by(|a, b| a.0.total_cmp(&b.0));
        let at = |seconds: f64| MusicalTime::from_beats(tempo.beat_at_seconds(seconds));
        let (mut out, mut until) = (Vec::new(), f64::INFINITY);
        for (from, to) in heard {
            if from - until > longest + LOOK {
                // The same of it is left on either side.
                out.push((at(until + longest / 2.0), at(from - longest / 2.0)));
            }
            until = if until.is_finite() { until.max(to) } else { to };
        }
        Ok(out)
    }

    /// How many clips are left of one with `quiet` cut out of it: none if that is all of it.
    pub fn left_of(&self, clip: &Loudness, quiet: &[(MusicalTime, MusicalTime)]) -> usize {
        pieces((clip.from, clip.to), quiet).map_or(1, |left| left.len())
    }

    /// What cuts out of these clips the stretches in which they stay under
    /// `below` dB, and how many pieces are left of them. What is left is where
    /// it was.
    pub fn without_silence(
        &mut self,
        clips: &[(TrackId, ClipId)],
        below: f32,
    ) -> Result<(Vec<Command>, usize), String> {
        let mut cmds = Vec::new();
        let (mut pieces_left, mut all_quiet) = (0, true);
        for &(track, id) in clips {
            let Some(c) = self.audio_clip((track, id)) else {
                continue;
            };
            let heard = self.loudness_of(track, id)?;
            let quiet = self.quiet_in(&heard, below);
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
    fn speech_is_told_from_its_room() {
        // Nine tenths silence in a quiet room, and then in a loud one.
        for (room, below) in [(0.0005, -36.0), (0.05, -20.0)] {
            let mut peaks = vec![room; 900];
            peaks.extend([0.5; 100]);
            let found = under_speech(&peaks).unwrap();
            assert!((found - below).abs() < 0.1, "{found}");
        }
        assert_eq!(under_speech(&[0.0; 50]), None);
        assert_eq!(under_speech(&[]), None);
    }

    #[test]
    fn a_gap_is_cut_with_room_for_what_is_round_it_and_a_breath_is_not() {
        let rate = 1000.0;
        let mut sound = vec![0.0; 3000];
        sound[500..1000].fill(0.5);
        sound[1100..1200].fill(0.5);
        sound[2000..2600].fill(-0.5);
        let cut = silences(&peaks(&[sound], rate), 3000, 0.1, rate);
        assert_eq!(cut, [(0, 480), (1320, 1980), (2720, 3000)]);
    }
}
