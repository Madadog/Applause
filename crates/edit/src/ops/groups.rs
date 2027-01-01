//! **Groups of tracks**: a bus, and the tracks that play into it.
//!
//! There is no group in the document besides that. Folded (which the project
//! remembers, [`SessionPrefs::folded`](applause_model::SessionPrefs)), the bus
//! stands for its tracks, and every list of tracks goes by [`Shown`].

use std::collections::{BTreeMap, BTreeSet};

use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::routing::{Route, RoutingCommand};
use applause_model::track::{Track, TrackCommand, TrackKind};

use super::tracks::{put_at, reorder, shift};

/// The tracks that are shown by themselves, and what stands for the others.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Shown {
    all: Vec<TrackId>,
    order: Vec<TrackId>,
    tucked: BTreeMap<TrackId, TrackId>,
}

impl Shown {
    pub fn of(doc: &Document, folded: &BTreeSet<TrackId>) -> Self {
        let tucked = doc.tucked(folded);
        let all: Vec<TrackId> = doc.tracks.iter().map(|t| t.id).collect();
        let order = (all.iter().copied())
            .filter(|t| !tucked.contains_key(t))
            .collect();
        Self { all, order, tucked }
    }

    /// The tracks that are shown, in their order.
    pub fn order(&self) -> &[TrackId] {
        &self.order
    }

    /// Whether `track` is shown by the one it plays into.
    pub fn hides(&self, track: TrackId) -> bool {
        self.tucked.contains_key(&track)
    }

    /// `track`, or what is shown in its place.
    pub fn stands(&self, track: TrackId) -> TrackId {
        self.tucked.get(&track).copied().unwrap_or(track)
    }

    /// How many tracks `track` stands for besides itself.
    pub fn behind(&self, track: TrackId) -> usize {
        self.tucked.values().filter(|t| **t == track).count()
    }

    /// The order of all tracks that has those shown in the order `want`. One
    /// that is not shown stays after the track it comes after now.
    fn with_the_rest(&self, want: &[TrackId]) -> Vec<TrackId> {
        let mut first = Vec::new();
        let mut after: BTreeMap<TrackId, Vec<TrackId>> = BTreeMap::new();
        let mut last = None;
        for &id in &self.all {
            match (self.hides(id), last) {
                (false, _) => last = Some(id),
                (true, None) => first.push(id),
                (true, Some(shown)) => after.entry(shown).or_default().push(id),
            }
        }
        let mut out = first;
        for id in want {
            out.push(*id);
            out.extend(after.get(id).into_iter().flatten());
        }
        out
    }

    /// Put `chosen` before the track that is shown at `gap` now, or at the end.
    pub fn put(&self, chosen: &[TrackId], gap: usize) -> Vec<Command> {
        let want = put_at(&self.order, chosen, gap);
        reorder(&self.all, &self.with_the_rest(&want))
    }

    /// Move `chosen` one place up or down among the tracks that are shown.
    pub fn shift(&self, chosen: &[TrackId], up: bool) -> Vec<Command> {
        let want = shift(&self.order, chosen, up);
        reorder(&self.all, &self.with_the_rest(&want))
    }
}

/// Give `chosen` a bus of their own, `bus`, right above them: they play into it,
/// and it plays to where they did, as loud as before. With tracks that played to
/// different places, it plays to the master.
pub fn group(doc: &Document, chosen: &[TrackId], bus: TrackId, name: String) -> Vec<Command> {
    let order: Vec<TrackId> = doc.tracks.iter().map(|t| t.id).collect();
    let Some(gap) = order.iter().position(|t| chosen.contains(t)) else {
        return Vec::new();
    };
    // One that plays into another of them is in the group already.
    let outer: Vec<&Track> = (doc.tracks.iter())
        .filter(|t| chosen.contains(&t.id))
        .filter(|t| !matches!(t.route, Route::Track(to) if chosen.contains(&to)))
        .collect();
    let to = (outer.iter().map(|t| t.route))
        .reduce(|a, b| if a == b { a } else { Route::Master })
        .unwrap_or_default();
    let kind = TrackKind::Bus;
    let mut out: Vec<Command> = vec![
        TrackCommand::Add { id: bus, kind, name }.into(),
        // What a strip in the middle takes off, or the group would be quieter.
        TrackCommand::SetInputTrim {
            id: bus,
            db: super::drums::makeup_db(doc.master.pan_law),
        }
        .into(),
    ];
    if to != Route::Master {
        out.push(RoutingCommand::SetRoute { id: bus, route: to }.into());
    }
    let route = Route::Track(bus);
    out.extend((outer.iter()).map(|t| RoutingCommand::SetRoute { id: t.id, route }.into()));
    let mut now = order.clone();
    now.push(bus);
    let mut want = put_at(&order, chosen, gap);
    want.insert(gap, bus);
    out.extend(reorder(&now, &want));
    out
}

/// Take `buses` away: what played into one plays to where it did.
pub fn ungroup(doc: &Document, buses: &[TrackId]) -> Vec<Command> {
    // Past those that go themselves.
    let onwards = |mut route: Route| {
        for _ in buses {
            match route {
                Route::Track(to) if buses.contains(&to) => {
                    route = doc.track(to).map_or(Route::Master, |t| t.route);
                }
                _ => break,
            }
        }
        route
    };
    let mut out: Vec<Command> = (doc.tracks.iter())
        .filter(|t| !buses.contains(&t.id) && onwards(t.route) != t.route)
        .map(|t| RoutingCommand::SetRoute { id: t.id, route: onwards(t.route) }.into())
        .collect();
    out.extend(buses.iter().map(|&id| Command::from(TrackCommand::Remove { id })));
    out
}
