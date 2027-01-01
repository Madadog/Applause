//! **Recordings put into a sampler, and a clip made one.** What is read and how
//! it is laid out is [`crate::samples`]; here it becomes one undo step.

use std::path::{Path, PathBuf};

use applause_dsp::beat::{self, Beat};
use applause_dsp::sampler::map::{Map, Zone};
use applause_dsp::sampler::names::About;
use applause_model::clip::{AudioClip, AudioSource};
use applause_model::document::{Command, Event};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};

use super::{package, Session};
use crate::samples::{self, Place};

const SAMPLER: PluginRef = PluginRef::Builtin(BuiltinId::Sampler);

/// What is said of a recording that is not there.
const UNREAD: &str = "its recording could not be read";

impl Session {
    /// Put what is at `paths` into the sampler on `track`, which gets one if it
    /// has something else or nothing, and say what came of it.
    pub fn sample(
        &mut self,
        track: TrackId,
        paths: &[PathBuf],
        place: Place,
    ) -> Result<(Vec<Event>, String), String> {
        let paths: Vec<PathBuf> = paths.iter().map(|p| package::absolutize(p)).collect();
        let doc = self.history.document();
        let there = doc.track(track).ok_or("there is no such track")?;
        let had = there.instrument.as_ref().filter(|i| i.plugin == SAMPLER);
        let old = had.map_or_else(Patch::default, |i| Patch {
            params: i.params.clone(),
            state: i.state.clone(),
            sounds: i.sounds.clone(),
        });
        let have = had.is_some();
        let put = samples::put(&old, &paths, place, self.unpacked_dir.as_deref())?;
        // One that could not be read before may be there now.
        for source in &put.patch.sounds {
            if let AudioSource::File(path) = source {
                if self.sources.why(path).is_some() {
                    self.sources.forget(path);
                }
            }
        }
        self.ids.observe(self.history.document());
        let mut cmds: Vec<Command> = Vec::new();
        if !have {
            cmds.push(insert(track, self.ids.processor()));
        }
        cmds.push(set(track, put.patch));
        Ok((self.edit_all(cmds), put.said))
    }

    /// A path to a recording as one to a file: what is in a SoundFont is
    /// unpacked ([`crate::banks`]), and any other is what it was.
    pub fn unpacked(&self, path: &Path) -> Result<PathBuf, String> {
        crate::banks::unpack(path, self.unpacked_dir.as_deref())
    }

    /// Unpack into this folder what is taken out of a SoundFont. With none, which
    /// is what a session has that was told nothing, nothing can be.
    pub fn set_unpacked_dir(&mut self, dir: Option<PathBuf>) {
        self.unpacked_dir = dir;
    }

    /// Make a sampler of an audio clip, on a new track, that plays what the clip
    /// does; and say which track.
    pub fn sample_clip(
        &mut self,
        track: TrackId,
        clip: ClipId,
    ) -> Result<(Vec<Event>, TrackId), String> {
        let doc = self.history.document();
        let clips = doc.track(track).map(|t| &t.audio_clips);
        let clip = clips.and_then(|c| c.iter().find(|c| c.id == clip));
        let clip = clip.ok_or("that is not an audio clip")?.clone();
        let (about, zone) = self.about_clip(&clip)?;
        let name = clip.name.clone().unwrap_or_else(|| about.name.clone());
        let mut patch = samples::with(
            &Patch::default(),
            std::slice::from_ref(&about),
            vec![clip.source.clone()],
            Place::Anew,
        )?;
        samples::reshape(&mut patch, |z| {
            z.start = zone.start;
            z.end = zone.end;
            z.back = zone.back;
            z.gain = zone.gain;
            // A loop that is not in the clip is not in this.
            if z.loop_start < z.start || (zone.end > 0 && z.loop_end > zone.end) {
                (z.looped, z.loop_start, z.loop_end) = Default::default();
            }
        });
        self.ids.observe(self.history.document());
        let id = self.ids.track();
        let kind = TrackKind::Midi;
        let cmds = [
            TrackCommand::Add { id, kind, name }.into(),
            insert(id, self.ids.processor()),
            set(id, patch),
        ];
        Ok((self.edit_all(cmds), id))
    }

    /// The beat of the recording that the sampler on `track` plays, heard at its own
    /// speed, and what that recording is called. Of several it is the first, and of one
    /// that is cut into pieces it is all of them together. `None` where no steady beat is
    /// heard.
    pub fn beat_of_sampler(&mut self, track: TrackId) -> Result<(Option<Beat>, String), String> {
        let track = self.history.document().track(track);
        let sampler = (track.and_then(|t| t.instrument.as_ref())).filter(|i| i.plugin == SAMPLER);
        let sampler = sampler.ok_or("there is no sampler on this track")?;
        let map = sampler.state.as_deref().and_then(Map::from_bytes);
        let map = map.filter(|m| !m.zones.is_empty());
        let map = map.ok_or("the sampler has no recording of yours in it")?;
        let n = usize::from(map.zones[0].sound);
        let (info, source) = (map.sounds.get(n)).zip(sampler.sounds.get(n)).ok_or(UNREAD)?;
        let sound = self.sources.get(source).ok_or(UNREAD)?;
        let here = f64::from(self.cfg.sample_rate);
        // The map counts in the recording's own samples, and this is at the session's rate.
        let place = |at: u64| at as f64 * here / f64::from(info.rate.max(1));
        let all = map.zones.iter().filter(|z| usize::from(z.sound) == n);
        let (from, to) = all.fold((u64::MAX, 0), |(from, to), z| {
            (from.min(z.start), to.max(z.stops(info.frames)))
        });
        let to = (place(to) as usize).min(sound.frames());
        let from = (place(from) as usize).min(to);
        let to = to.min(from + (beat::LONGEST * here) as usize);
        let sides = sound.channels();
        let mono: Vec<f32> = (from..to)
            .map(|k| (0..sides).map(|c| sound.channel(c)[k]).sum())
            .collect();
        Ok((beat::beat(&mono, here as f32), info.name.clone()))
    }

    /// What is known of the recording a clip plays, and which stretch of it that
    /// is, in the recording's own samples.
    fn about_clip(&mut self, clip: &AudioClip) -> Result<(About, Zone), String> {
        let sound = self
            .sources
            .get(&clip.source)
            .ok_or(UNREAD)?;
        let here = self.cfg.sample_rate as u32;
        let mut about = match &clip.source {
            AudioSource::File(path) => samples::about(path, false)?,
            AudioSource::Take(_) => About {
                name: "Take".into(),
                rate: here,
                frames: sound.frames() as u64,
                ..About::default()
            },
        };
        let long = self.samples(clip.start + clip.len) - self.samples(clip.start);
        let long = (long as f64 / clip.stretch.max(0.01)).round() as i64;
        let offset = self.history.document().offset_at(here, clip.offset_samples);
        let from = offset.max(0).min(sound.frames() as i64);
        let to = (offset + long).clamp(from, sound.frames() as i64);
        if to - from < 2 {
            return Err("there is nothing in it".into());
        }
        // The note is that of what is heard, and not of what was cut off.
        if about.root.is_none() {
            let side = |c: usize| sound.channel(c)[from as usize..to as usize].to_vec();
            let sides: Vec<Vec<f32>> = (0..sound.channels()).map(side).collect();
            about.heard = samples::heard(&sides, here);
        }
        let place = |at: i64| (at as f64 * f64::from(about.rate) / f64::from(here)).round() as u64;
        let whole = to == sound.frames() as i64;
        let zone = Zone {
            start: place(from),
            end: if whole { 0 } else { place(to) },
            back: clip.reversed,
            gain: clip.gain_db,
            ..Zone::default()
        };
        Ok((about, zone))
    }
}

fn insert(track: TrackId, id: ProcessorId) -> Command {
    PluginCommand::Insert {
        track,
        slot: PluginSlot::Instrument,
        id,
        plugin: SAMPLER,
    }
    .into()
}

fn set(track: TrackId, patch: Patch) -> Command {
    PluginCommand::SetPatch {
        track,
        slot: PluginSlot::Instrument,
        patch,
    }
    .into()
}
