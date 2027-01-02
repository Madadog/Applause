//! **What has a pitch**, for a song that is put in another key: which recordings go along,
//! which samplers are kits, and the key each plugin was told.

use applause_dsp::likeness;
use applause_dsp::sampler::map::Map;
use applause_model::clip::AudioClip;
use applause_model::document::Command;
use applause_model::plugin::{PluginCommand, PluginInstance, PluginSlot};
use applause_model::track::Track;
use applause_plugin::{BuiltinId, ParamInfo, PluginRef};

use super::Session;

/// As much of a recording is listened to, in seconds: a voice may wait, and is not waited
/// for for ever.
const LISTEN: f64 = 60.0;

impl Session {
    /// Whether what `clip` plays has a pitch: notes that can be told from noise. One that
    /// cannot be read has none.
    pub fn has_pitch(&mut self, clip: &AudioClip) -> bool {
        let Some(sound) = self.sources.get(&clip.source) else {
            return false;
        };
        let rate = f64::from(self.cfg.sample_rate);
        let (frames, sides) = (sound.frames(), sound.channels());
        let from = match clip.reversed {
            true => 0,
            false => (clip.offset_samples.max(0) as usize).min(frames),
        };
        let to = (from + (LISTEN * rate) as usize).min(frames);
        let part = 1.0 / sides.max(1) as f32;
        let mono: Vec<f32> = (from..to)
            .map(|k| (0..sides).map(|c| sound.channel(c)[k]).sum::<f32>() * part)
            .collect();
        likeness::key(&mono, rate as f32).is_some()
    }

    /// Whether each key of this track plays a thing of its own: a sampler of which nothing
    /// goes higher with the key, as with pads and with the pieces of a loop.
    pub fn is_pieces(&self, track: &Track) -> bool {
        let sampler = (track.instrument.as_ref())
            .filter(|i| i.plugin == PluginRef::Builtin(BuiltinId::Sampler));
        let map = sampler.and_then(|i| Map::from_bytes(i.state.as_deref()?));
        map.is_some_and(|m| !m.zones.is_empty() && m.zones.iter().all(|z| z.follow == 0.0))
    }

    /// What tells each built-in plugin that was told a key the one `by` semitones on, and
    /// the same of the notes it was told one by one.
    pub fn keys_of_plugins(&self, by: i32) -> Vec<Command> {
        let mut out = Vec::new();
        for t in self.history.document().strips() {
            let instrument = t.instrument.iter().map(|p| (PluginSlot::Instrument, p));
            let inserts = t.fx.iter().enumerate().map(|(k, p)| (PluginSlot::Fx(k), p));
            for (slot, p) in instrument.chain(inserts) {
                if !matches!(p.plugin, PluginRef::Builtin(_)) {
                    continue;
                }
                let sets = told(p, self.params(p.id), by);
                out.extend(sets.into_iter().map(|(param, value)| {
                    PluginCommand::SetParam { track: t.id, slot, param, value }.into()
                }));
            }
        }
        out
    }
}

fn told(p: &PluginInstance, infos: &[ParamInfo], by: i32) -> Vec<(u32, f64)> {
    let now = |i: &ParamInfo| {
        let set = p.params.iter().find(|(id, _)| *id == i.id).map(|(_, v)| *v);
        set.unwrap_or(f64::from(i.default))
    };
    // Twelve notes to choose from, or each of them major and minor.
    let keys = |i: &ParamInfo| match (i.choices.len(), i.choices.first().map(|c| &*c.1)) {
        (12, Some("C")) => Some(1),
        (24, Some("C major")) => Some(2),
        _ => None,
    };
    let mut out = Vec::new();
    for (i, each) in infos.iter().filter_map(|i| Some((i, keys(i)?))) {
        let to = (now(i) as i32 + by * each).rem_euclid(12 * each);
        out.push((i.id, f64::from(to)));
        // A parameter to each note, called what the note is.
        let note = |k: usize| infos.iter().find(|n| each == 1 && n.name == i.choices[k].1);
        let notes: Option<Vec<&ParamInfo>> = (0..12).map(note).collect();
        for (k, was) in notes.into_iter().flatten().enumerate() {
            let to = note((k as i32 + by).rem_euclid(12) as usize);
            out.extend(to.map(|to| (to.id, now(was))));
        }
    }
    out.retain(|(id, v)| infos.iter().find(|i| i.id == *id).is_some_and(|i| now(i) != *v));
    out
}
