//! **Markers** — named places on the timeline.
//!
//! The simplest domain in the model, and worth its own module for exactly that
//! reason: it is the one place to read if you want to see the shape a domain
//! takes here without the surrounding subtlety.
//!
//! # The list is sorted, always
//!
//! Markers are kept in timeline order, by `(at, id)`, and every verb that could
//! disturb that re-sorts. Nobody wants markers in insertion order — a ruler
//! draws them left to right — and making order a *function of content* rather
//! than of history means two documents holding the same markers are equal, and
//! that a [`diff`](fn@crate::diff) reproducing a marker lands it in the right
//! place without needing a reorder event of its own — undoing a marker deletion
//! puts it back where it was.

use serde::{Deserialize, Serialize};

use applause_time::MusicalTime;

use crate::command::Commands;
use crate::document::{reject, Document, Event};
use crate::ids::MarkerId;

/// A named location.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: MarkerId,
    pub at: MusicalTime,
    pub name: String,
}

/// Marker editing.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize, Commands)]
#[commands(domain = "marker", category = Marker)]
pub enum MarkerCommand {
    Add {
        id: MarkerId,
        at: MusicalTime,
        name: String,
    },
    Remove {
        id: MarkerId,
    },
    Move {
        id: MarkerId,
        at: MusicalTime,
    },
    Rename {
        id: MarkerId,
        name: String,
    },
}

/// What actually changed.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum MarkerEvent {
    Added {
        id: MarkerId,
        at: MusicalTime,
        name: String,
    },
    Removed {
        id: MarkerId,
    },
    Moved {
        id: MarkerId,
        at: MusicalTime,
    },
    Renamed {
        id: MarkerId,
        name: String,
    },
}

impl Document {
    pub(crate) fn apply_marker(&mut self, cmd: MarkerCommand) -> Vec<Event> {
        use MarkerCommand as C;
        use MarkerEvent as E;
        match cmd {
            C::Add { id, at, name } => {
                if self.markers.iter().any(|m| m.id == id) {
                    return reject(format!("marker {id} already exists"));
                }
                let at = at.at_least_zero();
                self.markers.push(Marker {
                    id,
                    at,
                    name: name.clone(),
                });
                self.sort_markers();
                vec![E::Added { id, at, name }.into()]
            }
            C::Remove { id } => {
                let before = self.markers.len();
                self.markers.retain(|m| m.id != id);
                if self.markers.len() == before {
                    return reject(format!("no such marker {id}"));
                }
                vec![E::Removed { id }.into()]
            }
            C::Move { id, at } => {
                let at = at.at_least_zero();
                match self.markers.iter_mut().find(|m| m.id == id) {
                    Some(m) => m.at = at,
                    None => return reject(format!("no such marker {id}")),
                }
                self.sort_markers();
                vec![E::Moved { id, at }.into()]
            }
            C::Rename { id, name } => {
                match self.markers.iter_mut().find(|m| m.id == id) {
                    Some(m) => m.name = name.clone(),
                    None => return reject(format!("no such marker {id}")),
                }
                vec![E::Renamed { id, name }.into()]
            }
        }
    }

    pub(crate) fn fold_marker(&mut self, ev: &MarkerEvent) {
        use MarkerEvent as E;
        match ev {
            E::Added { id, at, name } => {
                if !self.markers.iter().any(|m| m.id == *id) {
                    self.markers.push(Marker {
                        id: *id,
                        at: *at,
                        name: name.clone(),
                    });
                    self.sort_markers();
                }
            }
            E::Removed { id } => self.markers.retain(|m| m.id != *id),
            E::Moved { id, at } => {
                if let Some(m) = self.markers.iter_mut().find(|m| m.id == *id) {
                    m.at = *at;
                    self.sort_markers();
                }
            }
            E::Renamed { id, name } => {
                if let Some(m) = self.markers.iter_mut().find(|m| m.id == *id) {
                    m.name = name.clone();
                }
            }
        }
    }

    /// Restore timeline order. By `(at, id)` so it is total: two markers at the
    /// same position still have one definite order, and it is the same one on
    /// every machine.
    fn sort_markers(&mut self) {
        self.markers.sort_by_key(|m| (m.at, m.id));
    }
}

// ---------------------------------------------------------------------------
// diff support
// ---------------------------------------------------------------------------

use crate::diff::emit;

/// Diff the marker list. Identity is the id, so a marker that only moved or was
/// renamed stays one event; anything else is an add or a remove.
pub(crate) fn diff_markers(events: &mut Vec<Event>, work: &mut Document, new: &Document) {
    for wm in work.markers.clone() {
        if !new.markers.iter().any(|m| m.id == wm.id) {
            emit(events, work, MarkerEvent::Removed { id: wm.id }.into());
        }
    }
    for nm in &new.markers {
        match work.markers.iter().find(|m| m.id == nm.id).cloned() {
            None => emit(
                events,
                work,
                MarkerEvent::Added {
                    id: nm.id,
                    at: nm.at,
                    name: nm.name.clone(),
                }
                .into(),
            ),
            Some(wm) => {
                if wm.at != nm.at {
                    emit(
                        events,
                        work,
                        MarkerEvent::Moved {
                            id: nm.id,
                            at: nm.at,
                        }
                        .into(),
                    );
                }
                if wm.name != nm.name {
                    emit(
                        events,
                        work,
                        MarkerEvent::Renamed {
                            id: nm.id,
                            name: nm.name.clone(),
                        }
                        .into(),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_duplicate_id_is_refused_rather_than_shadowing() {
        let mut d = Document::default();
        d.apply(MarkerCommand::Add {
            id: MarkerId(1),
            at: MusicalTime::BEAT,
            name: "verse".into(),
        });
        let evs = d.apply(MarkerCommand::Add {
            id: MarkerId(1),
            at: MusicalTime::ZERO,
            name: "x".into(),
        });
        assert!(matches!(evs.as_slice(), [Event::Rejected { .. }]));
        assert_eq!(d.markers.len(), 1);
        assert_eq!(d.markers[0].name, "verse");
    }

    #[test]
    fn a_negative_position_is_clamped() {
        let mut d = Document::default();
        d.apply(MarkerCommand::Add {
            id: MarkerId(1),
            at: MusicalTime(-10),
            name: "x".into(),
        });
        assert_eq!(d.markers[0].at, MusicalTime::ZERO);
    }

    #[test]
    fn the_list_stays_in_timeline_order_however_it_is_built() {
        // Order is a function of content, not of history — which is what lets a
        // diff put a restored marker back where it belongs.
        let mut d = Document::default();
        for (id, at) in [(1u64, 8i64), (2, 2), (3, 4)] {
            d.apply(MarkerCommand::Add {
                id: MarkerId(id),
                at: MusicalTime::BEAT * at,
                name: format!("m{id}"),
            });
        }
        assert_eq!(
            d.markers.iter().map(|m| m.id.0).collect::<Vec<_>>(),
            vec![2, 3, 1]
        );
        d.apply(MarkerCommand::Move {
            id: MarkerId(1),
            at: MusicalTime::ZERO,
        });
        assert_eq!(
            d.markers.iter().map(|m| m.id.0).collect::<Vec<_>>(),
            vec![1, 2, 3]
        );
    }

    #[test]
    fn editing_a_missing_marker_changes_nothing() {
        let mut d = Document::default();
        for cmd in [
            MarkerCommand::Remove { id: MarkerId(9) },
            MarkerCommand::Move {
                id: MarkerId(9),
                at: MusicalTime::BEAT,
            },
            MarkerCommand::Rename {
                id: MarkerId(9),
                name: "x".into(),
            },
        ] {
            assert!(matches!(d.apply(cmd).as_slice(), [Event::Rejected { .. }]));
        }
        assert!(d.markers.is_empty());
    }
}
