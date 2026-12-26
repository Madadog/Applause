//! **The map as the window has it**: read once from the bytes the project
//! keeps, and the one way it is put back, changed.
//!
//! A change is a whole new map in one command, so that whatever is done to it is
//! one thing to undo. While the sampler has no recording of its own it plays one
//! of those that are made here; changing one of *those* puts the changed map in
//! the project, and the sounds stay where they are.

use std::sync::Arc;

use applause_model::document::Command;
use applause_model::plugin::{Patch, PluginCommand};
use applause_session::sampler::made;
use applause_session::sampler::map::{Info, Map, Shown, Zone};
use applause_session::sampler::params::param as p;
use egui::{Id, Response, Ui};

use crate::faces::desk::Desk;
use crate::intent::{self, Intent};

type Bytes = Arc<[u8]>;

#[derive(Default)]
pub struct Book {
    /// What it was read from: the project's bytes, and which built-in sound.
    from: Option<(Option<Bytes>, usize)>,
    pub map: Arc<Map>,
    /// The zones are the project's, and not those of a built-in sound.
    pub own: bool,
}

impl Book {
    /// Read it again if it is another.
    pub fn follow(&mut self, desk: &Desk<'_, '_>) {
        let state = &desk.instance.state;
        let sound = desk.value(p::SOUND).max(0.0) as usize;
        let same = |was: &Option<Bytes>| match (was, state) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if (self.from.as_ref()).is_some_and(|(was, n)| *n == sound && same(was)) {
            return;
        }
        let kept = state.as_deref().and_then(Map::from_bytes);
        self.own = kept.as_ref().is_some_and(|m| !m.zones.is_empty());
        let map = match kept {
            Some(map) if self.own => map,
            kept => {
                let made = made::map(sound).cloned().unwrap_or_default();
                let shown = kept.map_or(made.shown, |k| k.shown);
                Map { shown, ..made }
            }
        };
        self.map = Arc::new(map);
        self.from = Some((state.clone(), sound));
    }

    /// The map with `change` made to it.
    pub fn with(&self, change: impl FnOnce(&mut Map)) -> Map {
        let mut map = Map::clone(&self.map);
        change(&mut map);
        map.mend();
        map
    }

    /// The map shown another way. A built-in sound stays one.
    pub fn shown(&self, shown: Shown) -> Map {
        match self.own {
            true => self.with(|m| m.shown = shown),
            false => Map {
                shown,
                ..Map::default()
            },
        }
    }

    /// What is known of the recording `n`.
    pub fn info(&self, n: u16) -> Info {
        let kept = self.map.sounds.get(usize::from(n)).cloned();
        kept.or_else(|| made::info(n)).unwrap_or_default()
    }

    /// The first zone there is over `key`.
    pub fn over(&self, key: u8) -> Option<&Zone> {
        let mut zones = self.map.zones.iter();
        zones.find(|z| z.low <= key && key <= z.high && !z.on_release)
    }
}

/// The command that puts `map` in the project.
pub fn patch(desk: &Desk<'_, '_>, map: &Map) -> Command {
    PluginCommand::SetPatch {
        track: desk.track,
        slot: desk.slot,
        patch: Patch {
            params: desk.instance.params.clone(),
            state: Some(map.to_bytes().into()),
            sounds: desk.instance.sounds.clone(),
        },
    }
    .into()
}

/// Put it there, as one thing to undo.
pub fn put(desk: &mut Desk<'_, '_>, map: &Map) {
    let patch = patch(desk, map);
    desk.out.push(Intent::Command(vec![patch]));
}

/// One frame of a drag that has made it `map`.
pub fn drag(desk: &mut Desk<'_, '_>, ui: &Ui, resp: &Response, id: Id, map: &Map) {
    let patch = patch(desk, map);
    let said = intent::gesture(ui, resp, id, |_| vec![patch]);
    desk.out.extend(said);
}
