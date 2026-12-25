//! **The strips over plugins' own editors**, kept to what the app knows — see
//! [`crate::over`].

use std::collections::BTreeMap;

use super::{listening::instrument_of, App};
use crate::intent::Intent;
use crate::native::Touch;
use crate::over::{self, Much, Showing};
use applause_model::ids::{ProcessorId, TrackId};

impl App {
    /// The editors with a strip on them.
    pub(super) fn under_strips(&self) -> Vec<ProcessorId> {
        match self.settings.plugin_strip {
            true => self.native.visible(),
            false => Vec::new(),
        }
    }

    /// Whether `processor` has keys on its strip, and the track they play.
    fn keys_of(&self, processor: ProcessorId) -> Option<TrackId> {
        let track = instrument_of(self.session.document(), processor);
        track.filter(|_| self.settings.window_keys)
    }

    /// Give `processor`'s window as much of a strip as there is room for, or
    /// none, and say how much that is.
    pub(super) fn fit_strip(&mut self, processor: ProcessorId) -> Much {
        let sizes = self.native.strip_size(processor);
        let Some(((width, high), (plugin, screen))) = sizes.zip(self.native.heights(processor))
        else {
            return Much::Nothing;
        };
        let (much, want) = match self.settings.plugin_strip {
            true => {
                let track = self.keys_of(processor);
                let kit = track.and_then(|t| self.kits.of(&self.session, t));
                let on = track.unwrap_or(TrackId(0));
                over::much(track.is_some(), plugin, screen, |keys| {
                    over::height(width, self.scale, keys, on, kit.as_deref())
                })
            }
            false => (Much::Nothing, 0),
        };
        if want != high {
            self.native.strip(processor, want);
        }
        much
    }

    /// Bring every strip up to `now`: what was done on them, drawn and sent.
    pub(super) fn tick_strips(&mut self, now: f64) -> Vec<Intent> {
        let mut out = Vec::new();
        let on: Vec<(ProcessorId, Much)> = (self.native.visible().into_iter())
            .map(|p| (p, self.fit_strip(p)))
            .filter(|(_, much)| *much != Much::Nothing)
            .collect();
        self.strips.retain(|p, _| on.iter().any(|(q, _)| q == p));
        for (processor, much) in on {
            let touches: Vec<Touch> = self.native.touches(processor);
            let Some(size) = self.native.strip_size(processor).filter(|s| s.1 > 0) else {
                continue;
            };
            let keys = self.keys_of(processor).filter(|_| much == Much::Keys);
            let kit = keys.and_then(|t| self.kits.of(&self.session, t));
            let doc = self.session.document();
            let Some((track, slot)) = crate::inspector::site(doc, processor) else {
                continue;
            };
            let on = doc.tracks.iter().find(|t| t.id == track);
            let Some((on, instance)) = on.and_then(|t| {
                let mut all = t.instrument.iter().chain(&t.fx);
                Some((t, all.find(|i| i.id == processor)?))
            }) else {
                continue;
            };
            let showing = Showing {
                track,
                place: format!("{} · {slot}", on.name),
                slot,
                instance,
                kit,
                keys: keys.is_some(),
                presets: self.presets.as_ref(),
                gauges: &mut self.gauges,
                boards: &mut self.boards,
            };
            let strip = self.strips.entry(processor).or_default();
            let (did, patches) = strip.tick(touches, showing, size, self.scale, now);
            out.extend(did);
            for p in patches {
                self.native.paint(processor, (p.x, p.y), p.width, &p.pixels);
            }
        }
        out
    }

    /// How often each strip has been drawn, for a test of what they cost.
    pub fn strip_frames(&self) -> BTreeMap<ProcessorId, u64> {
        (self.strips.iter())
            .map(|(p, s)| (*p, s.frames()))
            .collect()
    }
}
