//! **Mixes kept beside the one that is heard**: what a mixer scene holds, putting one back,
//! and the second mix there is while two are held against each other.
//!
//! A mix is every strip as it stands on the desk, the effects on it and their settings with
//! it. It is not the instruments, which are what is mixed, nor the automation: a control that
//! has a lane is where the lane has it, in every mix.
//!
//! # Nothing is lost by putting one back
//!
//! An effect that is on a strip now and was not when the mix was kept is turned off and not
//! taken away, so that its settings and its lanes are still there when the mix it belongs to
//! is. One that was deleted since is put back.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::clip::AudioSource;
use crate::diff::{diff, emit};
use crate::document::{Document, Event};
use crate::ids::{ProcessorId, TrackId};
use crate::plugin::PluginInstance;
use crate::routing::{MixerScene, RoutingEvent, SceneSend, SceneTrack};
use crate::track::Track;

/// The mix that is not heard, of two that are compared: A, which was there first, and B.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct OtherMix {
    /// Whether it is B that is heard, and this is A.
    pub hears_b: bool,
    pub mix: MixerScene,
}

fn kept(t: &Track) -> SceneTrack {
    let send = |s: &crate::routing::Send| SceneSend { dest: s.dest, level_db: s.level_db, pre: s.pre };
    SceneTrack {
        track: t.id,
        gain_db: t.gain_db,
        pan: t.pan,
        width: t.width,
        shelves: t.shelves,
        mute: t.mute,
        sends: t.sends.iter().map(send).collect(),
        fx: Some(t.fx.clone()),
    }
}

/// The effects of a strip that `has` some, as the mix that `had` others had them. Those that
/// are `elsewhere` by now stay there.
fn chain(
    has: &[PluginInstance],
    had: &[PluginInstance],
    elsewhere: &HashSet<ProcessorId>,
    there: &HashSet<TrackId>,
) -> Vec<PluginInstance> {
    let back = had.iter().filter(|p| !elsewhere.contains(&p.id)).cloned();
    let mut out: Vec<PluginInstance> = back.collect();
    for p in &mut out {
        p.sidechain = p.sidechain.filter(|t| there.contains(t));
    }
    // What is new comes after what it comes after now.
    let mut after = None;
    for p in has {
        if !out.iter().any(|o| o.id == p.id) {
            let at = after.and_then(|id| out.iter().position(|o| o.id == id)).map_or(0, |i| i + 1);
            out.insert(at, PluginInstance { bypass: true, ..p.clone() });
        }
        after = Some(p.id);
    }
    out
}

impl Document {
    /// The mix as it is now.
    pub(crate) fn mix(&self, name: String) -> MixerScene {
        let tracks = self.tracks.iter().map(kept).collect();
        MixerScene { name, tracks, master: Some(Box::new(kept(&self.master.strip))) }
    }

    /// Have the mix that was kept. Tracks and sends that have gone since are passed over, and
    /// those that are new stay as they are.
    pub(crate) fn put_mix(&mut self, mix: &MixerScene) -> Vec<Event> {
        let there: HashSet<TrackId> = self.tracks.iter().map(|t| t.id).collect();
        let on: HashMap<ProcessorId, TrackId> =
            self.strips().flat_map(|t| t.fx.iter().map(|p| (p.id, t.id))).collect();
        let mut to = self.clone();
        for was in mix.strips() {
            let Some(t) = to.track_mut(was.track) else {
                continue;
            };
            t.gain_db = was.gain_db;
            t.pan = was.pan;
            t.width = was.width;
            t.shelves = was.shelves;
            t.mute = was.mute;
            for s in &was.sends {
                if let Some(now) = t.sends.iter_mut().find(|now| now.dest == s.dest) {
                    (now.level_db, now.pre) = (s.level_db, s.pre);
                }
            }
            // One that was kept before mixes had their effects with them says nothing of them.
            if let Some(had) = &was.fx {
                let away = on.iter().filter(|(_, t)| **t != was.track).map(|(p, _)| *p).collect();
                t.fx = chain(&t.fx, had, &away, &there);
                t.tidy_fx();
            }
        }
        // In the same words as if each had been set by hand.
        let events = diff(self, &to);
        events.iter().for_each(|e| self.fold(e));
        events
    }

    /// Go over to the other mix. The first time, that is a copy of this one.
    pub(crate) fn swap_mix(&mut self) -> Vec<Event> {
        let now = self.mix(String::new());
        let (mut events, hears_b) = match self.other_mix.take() {
            None => (Vec::new(), true),
            Some(other) => {
                let events = self.put_mix(&other.mix);
                (events, !other.hears_b)
            }
        };
        let other = Some(Box::new(OtherMix { hears_b, mix: now }));
        emit(&mut events, self, RoutingEvent::OtherMixChanged { other }.into());
        events
    }

    /// Everything the song has that is audio, what only a kept mix plays with it: a room in a
    /// reverb, say. The takes that are not in use too, which can still be chosen. See
    /// [`Track::audio_sources`].
    pub fn audio_sources(&self) -> impl Iterator<Item = &AudioSource> {
        let mixes = self.scenes.iter().chain(self.other_mix.iter().map(|o| &o.mix));
        let kept = mixes.flat_map(|m| m.strips()).flat_map(|t| t.fx.iter().flatten());
        self.strips().flat_map(|t| t.audio_sources()).chain(kept.flat_map(|p| &p.sounds))
    }

    pub fn audio_sources_mut(&mut self) -> impl Iterator<Item = &mut AudioSource> {
        let strips = self.tracks.iter_mut().chain(std::iter::once(&mut self.master.strip));
        let mixes = self.scenes.iter_mut().chain(self.other_mix.iter_mut().map(|o| &mut o.mix));
        strips.flat_map(|t| t.audio_sources_mut()).chain(mixes.flat_map(MixerScene::sounds_mut))
    }
}

impl MixerScene {
    /// The strips in it: the tracks', and the master's if it was kept too.
    pub fn strips(&self) -> impl Iterator<Item = &SceneTrack> {
        self.tracks.iter().chain(self.master.as_deref())
    }

    pub fn strips_mut(&mut self) -> impl Iterator<Item = &mut SceneTrack> {
        self.tracks.iter_mut().chain(self.master.as_deref_mut())
    }

    /// What its effects play.
    pub fn sounds_mut(&mut self) -> impl Iterator<Item = &mut AudioSource> {
        let fx = self.strips_mut().flat_map(|t| t.fx.iter_mut().flatten());
        fx.flat_map(|p| &mut p.sounds)
    }
}

pub(crate) fn diff_other_mix(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    if work.other_mix != new.other_mix {
        let other = new.other_mix.clone();
        emit(events, work, RoutingEvent::OtherMixChanged { other }.into());
    }
}
