//! **Recordings put into a sampler, and a clip made one.** What is read and how
//! it is laid out is [`crate::samples`]; here it becomes one undo step.

use std::path::{Path, PathBuf};

use applause_dsp::beat::{self, Beat};
use applause_dsp::sampler::map::{Map, Shown, Zone};
use applause_dsp::sampler::names::{About, FIRST_PAD};
use applause_dsp::sampler::onsets;
use applause_model::clip::{AudioClip, AudioSource, ClipCommand, StretchAlgo};
use applause_model::document::{Command, Event};
use applause_model::ids::{ClipId, ProcessorId, TrackId};
use applause_model::note::NoteCommand;
use applause_model::plugin::{BuiltinId, Patch, PluginCommand, PluginRef, PluginSlot};
use applause_model::track::{TrackCommand, TrackKind};
use applause_time::MusicalTime;

use super::{package, Session};
use crate::samples::{self, Place};

const SAMPLER: PluginRef = PluginRef::Builtin(BuiltinId::Sampler);

/// What became of a clip that was [chopped](Session::chop_clip).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chopped {
    /// The new track, and the clip of notes on it.
    pub track: TrackId,
    pub clip: ClipId,
    pub pieces: usize,
}

/// What is said where there is no such clip.
const NO_CLIP: &str = "that is not an audio clip";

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
        let clip = self.audio_clip((track, clip)).ok_or(NO_CLIP)?;
        let (about, zone) = self.about_clip(&clip)?;
        let (name, mut patch) = patch_of(&clip, &about)?;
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
        let (id, cmds) = self.on_a_track(name, patch);
        Ok((self.edit_all(cmds), id))
    }

    /// Chop an audio clip: a sampler on a new track with the clip cut at its hits, a piece
    /// on each key from C2 up, and a clip there that plays them when they were heard. The
    /// recording itself falls silent.
    pub fn chop_clip(
        &mut self,
        track: TrackId,
        clip: ClipId,
    ) -> Result<(Vec<Event>, Chopped), String> {
        let was = self.audio_clip((track, clip)).ok_or(NO_CLIP)?;
        if was.reversed {
            return Err("it plays backwards, and its hits are where they end: turn it round first".into());
        }
        let (about, zone) = self.about_clip(&was)?;
        let sound = self.sources.get(&was.source).ok_or(UNREAD)?;
        let here = f64::from(self.cfg.sample_rate);
        let apart = f64::from(about.rate) / here;
        let end = zone.stops(about.frames);
        let cuts = hits_in(&sound, (zone.start, end), apart, here)?;

        // A tape that runs faster is higher too, and a piece of it likewise.
        let moved = match was.algo {
            StretchAlgo::Resample => 12.0 * was.read_rate().log2(),
            _ => was.pitch_semitones,
        };
        let (name, mut patch) = patch_of(&was, &about)?;
        let map = patch.state.as_deref().and_then(Map::from_bytes);
        let mut map = map.ok_or("there is nothing in it")?;
        let like = Zone {
            tune: (moved * 100.0) as f32,
            gain: zone.gain,
            ..map.zones.first().cloned().unwrap_or_default()
        };
        map.zones = onsets::slices(&cuts, end, FIRST_PAD, &like);
        map.shown = Shown::Slices;
        map.mend();
        patch.state = Some(map.to_bytes().into());

        // Two tracks of one name could not be told apart in a list.
        let (id, mut cmds) = self.on_a_track(format!("{name}, chopped"), patch);
        let made = self.ids.clip();
        let (start, len) = (was.start, was.len);
        cmds.push(ClipCommand::AddMidi { track: id, clip: made, start, len }.into());
        let begins = self.samples(start) as f64;
        let offset = self.history.document().offset_at(self.cfg.sample_rate as u32, was.offset_samples);
        let when = |z: &Zone| {
            let heard = was.timing.heard(z.start as f64 / f64::from(about.rate)) * here;
            let at = begins + (heard - offset as f64) / was.read_rate();
            (self.ticks(at.max(0.0).round() as u64) - start).clamp(MusicalTime::ZERO, len)
        };
        let places: Vec<MusicalTime> = map.zones.iter().map(when).collect();
        for (n, zone) in map.zones.iter().enumerate() {
            let here = places[n];
            if here >= len {
                break;
            }
            let next = places.get(n + 1).copied().unwrap_or(len);
            let note = NoteCommand::Add {
                track: id,
                clip: made,
                note: self.ids.note(),
                pitch: zone.low,
                start: here,
                len: (next - here).max(MusicalTime(1)),
                // As loud as it was recorded.
                velocity: 1.0,
            };
            cmds.push(note.into());
        }
        cmds.push(ClipCommand::SetMuted { track, clip, muted: true }.into());
        let chopped = Chopped { track: id, clip: made, pieces: map.zones.len() };
        Ok((self.edit_all(cmds), chopped))
    }

    /// A sampler on a new track that plays the recording at `path`, or with `cut` the
    /// pieces between its hits, one to a key from C2 up. The track, and what there is to
    /// say of it.
    pub fn sample_file(
        &mut self,
        path: &Path,
        cut: bool,
    ) -> Result<(Vec<Event>, TrackId, String), String> {
        let path = package::absolutize(path);
        let name = path.file_stem().map_or_else(|| "Sampler".into(), |s| s.to_string_lossy().into_owned());
        let paths = std::slice::from_ref(&path);
        let put = samples::put(&Patch::default(), paths, Place::Anew, self.unpacked_dir.as_deref())?;
        let (mut patch, mut said) = (put.patch, put.said);
        if cut {
            let map = patch.state.as_deref().and_then(Map::from_bytes);
            let mut map = map.ok_or("there is nothing in it")?;
            let info = map.sounds.first().ok_or(UNREAD)?.clone();
            let source = patch.sounds.first().ok_or(UNREAD)?;
            let sound = self.sources.get(source).ok_or(UNREAD)?;
            let here = f64::from(self.cfg.sample_rate);
            let apart = f64::from(info.rate) / here;
            let cuts = hits_in(&sound, (0, info.frames), apart, here)?;
            let like = map.zones.first().cloned().unwrap_or_default();
            map.zones = onsets::slices(&cuts, info.frames, FIRST_PAD, &Zone { tune: 0.0, ..like });
            map.shown = Shown::Slices;
            map.mend();
            said = format!("Cut at its hits into {} pieces, one to a key from C2 up", map.zones.len());
            patch.state = Some(map.to_bytes().into());
        }
        let (id, cmds) = self.on_a_track(name, patch);
        Ok((self.edit_all(cmds), id, said))
    }

    /// A new track with a sampler on it that plays `patch`.
    fn on_a_track(&mut self, name: String, patch: Patch) -> (TrackId, Vec<Command>) {
        self.ids.observe(self.history.document());
        let id = self.ids.track();
        let kind = TrackKind::Midi;
        let cmds = vec![
            TrackCommand::Add { id, kind, name }.into(),
            insert(id, self.ids.processor()),
            set(id, patch),
        ];
        (id, cmds)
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
        let long = (long as f64 * clip.read_rate()).round() as i64;
        let offset = self.history.document().offset_at(here, clip.offset_samples);
        // Where its timing is changed, the clip counts by when a thing is heard.
        let played = |at: i64| match clip.timing.is_plain() {
            true => at,
            false => (clip.timing.played(at as f64 / f64::from(here)) * f64::from(here)).round() as i64,
        };
        let from = played(offset).max(0).min(sound.frames() as i64);
        let to = played(offset + long).clamp(from, sound.frames() as i64);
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

/// What a sampler of the recording that `clip` plays is called, and what is in it.
/// Where to cut a stretch of `sound` so that every piece begins with a hit, the first at
/// the stretch's beginning. Stretch and cuts are in the recording's own samples, of which
/// there are `apart` to one of the session's, at `here` a second.
fn hits_in(
    sound: &applause_engine::Source,
    (start, end): (u64, u64),
    apart: f64,
    here: f64,
) -> Result<Vec<u64>, String> {
    let [from, to] = [start, end].map(|at| ((at as f64 / apart) as usize).min(sound.frames()));
    let sides = sound.channels();
    let mono: Vec<f32> = (from..to)
        .map(|k| (0..sides).map(|c| sound.channel(c)[k]).sum::<f32>() / sides.max(1) as f32)
        .collect();
    // As many as there are keys for: of a long recording only the surer ones.
    let all = onsets::onsets(&mono, here as f32);
    let most = 128 - usize::from(FIRST_PAD);
    // What comes before the first hit belongs to it, if it is next to nothing.
    let near = (here * 0.03) as u64;
    let mut found = (0..=10).rev().map(|n| {
        let mut cuts = onsets::cuts(&all, n as f32 * 0.05);
        cuts.retain(|c| *c > near);
        cuts.insert(0, 0);
        cuts
    });
    let cuts = found.find(|cuts| cuts.len() <= most);
    let cuts = cuts.ok_or("it is too long for that: cut a part out of it first")?;
    if cuts.len() < 2 {
        return Err("no hits to cut it at were heard in it".into());
    }
    Ok(cuts.iter().map(|c| ((from as u64 + c) as f64 * apart).round() as u64).collect())
}

fn patch_of(clip: &AudioClip, about: &About) -> Result<(String, Patch), String> {
    let name = clip.name.clone().unwrap_or_else(|| about.name.clone());
    let sounds = vec![clip.source.clone()];
    let patch = samples::with(&Patch::default(), std::slice::from_ref(about), sounds, Place::Anew)?;
    Ok((name, patch))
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
