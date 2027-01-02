//! **`marker.*`** — add, remove, rename, move.
//!
//! Markers are selectable, so the target comes from `super::markers`: the
//! selection when there is one, the nearest marker when there is not. A click
//! selects; a key press with nothing selected means "the one by the playhead".
//! One verb, both meanings.

use applause_model::command::Category;
use applause_model::marker::MarkerCommand;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Registry, Request};

pub fn install(r: &mut Registry) {
    let m = Category::Marker;
    r.extend([
        Action::new("marker.add-at-playhead", "Add Marker…", m, add).asking(ActionParam::Text {
            prompt: "What this part of the song is called",
            default: Some(|c| format!("Marker {}", c.doc.markers.len() + 1)),
        }),
        Action::new("marker.remove-selected", "Remove Markers", m, |c| {
            Outcome::commands(
                markers(c)
                    .into_iter()
                    .map(|id| MarkerCommand::Remove { id }.into())
                    .collect(),
            )
        })
        .needs(has_marker, "There are no markers yet"),
        Action::new("marker.rename-selected", "Rename Marker…", m, |c| {
            let Some(name) = c.text().map(str::trim).filter(|s| !s.is_empty()) else {
                return Outcome::refused("a marker needs a name");
            };
            match markers(c).first() {
                Some(id) => Outcome::command(MarkerCommand::Rename {
                    id: *id,
                    name: name.into(),
                }),
                None => Outcome::refused("no marker"),
            }
        })
        .needs(has_marker, "There are no markers yet")
        .asking(ActionParam::Text {
            prompt: "What this part of the song is called",
            default: Some(|c| {
                markers(c)
                    .first()
                    .and_then(|id| c.doc.markers.iter().find(|m| m.id == *id))
                    .map(|m| m.name.clone())
                    .unwrap_or_default()
            }),
        }),
        Action::new(
            "marker.move-selected-to-playhead",
            "Move Marker to Playhead",
            m,
            |c| {
                let at = c.playhead();
                Outcome::commands(
                    markers(c)
                        .into_iter()
                        .map(|id| MarkerCommand::Move { id, at }.into())
                        .collect(),
                )
            },
        )
        .needs(has_marker, "There are no markers yet"),
        Action::new(
            "marker.go-to-next",
            "Go to Next Marker",
            m,
            |c| match next_marker(c, true) {
                Some(at) => Outcome::request(Request::Locate(at)),
                None => Outcome::refused("no marker after the playhead"),
            },
        )
        .needs(|c| next_marker(c, true).is_some(), "There is no marker after this"),
        Action::new(
            "marker.go-to-previous",
            "Go to Previous Marker",
            m,
            |c| match next_marker(c, false) {
                Some(at) => Outcome::request(Request::Locate(at)),
                None => Outcome::refused("no marker before the playhead"),
            },
        )
        .needs(|c| next_marker(c, false).is_some(), "There is no marker before this"),
    ]);
}

// ---------------------------------------------------------------------------

fn has_marker(c: &Ctx) -> bool {
    !markers(c).is_empty()
}

/// The nearest marker strictly after (or before) the playhead.
///
/// Strictly, so pressing "next" repeatedly walks the list instead of sticking
/// on the one you just landed on.
fn next_marker(c: &Ctx, forward: bool) -> Option<MusicalTime> {
    let at = c.playhead();
    let mut times: Vec<MusicalTime> = c
        .doc
        .markers
        .iter()
        .map(|m| m.at)
        .filter(|t| if forward { *t > at } else { *t < at })
        .collect();
    times.sort();
    match forward {
        true => times.first().copied(),
        false => times.last().copied(),
    }
}

fn add(c: &mut Ctx) -> Outcome {
    let name = c
        .text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let Some(name) = name else {
        return Outcome::refused("a marker needs a name");
    };
    let id = c.ids.marker();
    let at = c.edit.snap.nearest(c.playhead());
    let mut selection = c.edit.selection.clone();
    selection.select_marker(id);
    Outcome::selecting(vec![MarkerCommand::Add { id, at, name }.into()], selection)
}
