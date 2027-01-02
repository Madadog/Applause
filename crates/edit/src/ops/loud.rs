//! **Dynamics written on notes**: a level, a hairpin, an accent. Each is how hard the
//! notes are struck and nothing else, which is what a score reads them from
//! ([`applause_music::notation::dynamics`]).

use std::collections::BTreeMap;

use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::note::NoteCommand;
use applause_music::notation::dynamics::{self, Level, Touch, ACCENT};

use super::notes::Group;
use crate::score::name_of;

fn struck(g: &Group, note: applause_model::ids::NoteId, velocity: f32) -> Command {
    let velocity = velocity.clamp(1.0 / 127.0, 1.0);
    NoteCommand::SetVelocity { track: g.track, clip: g.clip, note, velocity }.into()
}

/// All of them at this level.
pub fn level(groups: &[Group], level: Level) -> Vec<Command> {
    let all = groups.iter().flat_map(|g| g.notes.iter().map(move |n| (g, n)));
    all.map(|(g, n)| struck(g, n.id, level.velocity())).collect()
}

/// Louder or softer evenly from the first of a track's notes to the last: to where the
/// last is, if that lies that way, or else by two levels.
pub fn swell(groups: &[Group], louder: bool) -> Vec<Command> {
    let mut tracks: BTreeMap<TrackId, Vec<&Group>> = BTreeMap::new();
    for g in groups {
        tracks.entry(g.track).or_default().push(g);
    }
    let side = if louder { 1.0 } else { -1.0 };
    let mut cmds = Vec::new();
    for groups in tracks.values() {
        let mut hits: BTreeMap<i64, f32> = BTreeMap::new();
        for (at, v) in groups.iter().flat_map(|g| g.notes.iter().map(|n| ((g.start + n.start).0, n.velocity))) {
            let most = hits.entry(at).or_default();
            *most = most.max(v);
        }
        let (Some((from, a)), Some((to, b))) = (hits.first_key_value(), hits.last_key_value()) else {
            continue;
        };
        if from == to {
            continue;
        }
        let b = match (b - a) * side > 0.1 {
            true => *b,
            false => {
                let now = Level::nearest(*a) as i32 + side as i32 * 2;
                Level::ALL[now.clamp(0, 7) as usize].velocity()
            }
        };
        for g in groups {
            for n in &g.notes {
                let t = ((g.start + n.start).0 - from) as f32 / (to - from) as f32;
                cmds.push(struck(g, n.id, a + (b - a) * t));
            }
        }
    }
    cmds
}

/// An accent on each, or off again if all of them have one.
pub fn accent(doc: &Document, groups: &[Group]) -> Vec<Command> {
    let mut has = std::collections::BTreeSet::new();
    for t in doc.tracks.iter().filter(|t| groups.iter().any(|g| g.track == t.id)) {
        let all = t.clips.iter().flat_map(|c| c.notes.iter().map(move |n| (c, n)));
        let mut touches: Vec<Touch> = all
            .map(|(c, n)| Touch {
                id: name_of(c.id, n.id),
                at: (c.start + n.start).0,
                velocity: n.velocity,
                phrase: None,
            })
            .collect();
        touches.sort_by_key(|t| t.at);
        has.extend(dynamics::read(&touches).accents);
    }
    let all = || groups.iter().flat_map(|g| g.notes.iter().map(move |n| (g, n)));
    let off = all().all(|(g, n)| has.contains(&name_of(g.clip, n.id)));
    let by = if off { -ACCENT } else { ACCENT };
    all()
        .filter(|(g, n)| off || !has.contains(&name_of(g.clip, n.id)))
        .map(|(g, n)| struck(g, n.id, n.velocity + by))
        .collect()
}
