//! **What a score does to notes**: up a step of the key, a written length, a
//! dot. They act on the selected notes wherever they were selected, so they
//! work from a piano roll too, and from no window at all.

use std::sync::Arc;

use applause_model::command::Category;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request};
use crate::ops::score::{self as ops_score, Length};
use crate::score::{Look, Score, Setting, Want};

pub fn install(r: &mut Registry) {
    let n = Category::Note;
    r.extend([
        Action::new("note.step-up", "Move Notes Up a Step of the Key", n, |c| {
            step(c, 1)
        })
        .when(has_notes),
        Action::new(
            "note.step-down",
            "Move Notes Down a Step of the Key",
            n,
            |c| step(c, -1),
        )
        .when(has_notes),
        Action::new("note.write-as", "Set Written Length…", n, |c| {
            let Some(len) = c.text().and_then(Length::parse) else {
                return Outcome::refused("a length is 1/4, 1/8. or 1/8t");
            };
            let (groups, mut score) = written(c);
            Outcome::commands(ops_score::write_as(c.doc, &groups, &mut score, len))
        })
        .when(has_notes)
        .asking(ActionParam::Text {
            prompt: "Length (1/4, 1/8. dotted, 1/8t triplet)",
            default: Some(|_| "1/4".into()),
        }),
        Action::new("note.dot", "Dot or Undot Notes", n, |c| {
            let (groups, mut score) = written(c);
            Outcome::commands(ops_score::dot(c.doc, &groups, &mut score))
        })
        .when(has_notes),
        Action::new("note.tie", "Tie Notes to Another…", n, |c| {
            let Some(len) = c.text().and_then(Length::parse) else {
                return Outcome::refused("a length is 1/4, 1/8. or 1/8t");
            };
            let (groups, mut score) = written(c);
            let by = MusicalTime(len.ticks());
            Outcome::commands(ops_score::tie(c.doc, &groups, &mut score, by))
        })
        .when(has_notes)
        .asking(ActionParam::Text {
            prompt: "Length to add (1/4, 1/8. dotted, 1/8t triplet)",
            default: Some(|_| "1/4".into()),
        }),
        Action::new("note.play-as-written", "Play Notes as Written", n, |c| {
            let (groups, mut score) = written(c);
            match ops_score::as_written(c.doc, &groups, &mut score) {
                cmds if cmds.is_empty() => {
                    Outcome::refused("these notes are already played as they are written")
                }
                cmds => Outcome::commands(cmds),
            }
        })
        .when(has_notes),
        Action::new(
            "project.export-musicxml",
            "Export Score as MusicXML…",
            Category::Project,
            |c| match c.text() {
                Some(p) if !p.trim().is_empty() => {
                    Outcome::request(Request::ExportScore(p.trim().into()))
                }
                _ => Outcome::refused("no path given"),
            },
        )
        .when(|c| c.doc.tracks.iter().any(|t| !t.clips.is_empty()))
        .asking(ActionParam::Path {
            prompt: "Export to (.musicxml)",
            default: None,
            picking: Picking::save("Export", &["musicxml", "xml"]),
        }),
    ]);
}

/// The song's harmony: as a frontend last read it, or worked out now for a
/// client that does not keep one.
fn heard(c: &Ctx) -> Arc<crate::harmony::Analysis> {
    match c.edit.heard.keys.is_empty() && c.edit.heard.chords.is_empty() {
        true => Arc::new(crate::harmony::of(c.doc)),
        false => c.edit.heard.clone(),
    }
}

fn step(c: &mut Ctx, n: i32) -> Outcome {
    match ops_score::step(c.doc, &notes(c), n, &heard(c)) {
        cmds if cmds.is_empty() => Outcome::refused("there is nothing further that way"),
        cmds => Outcome::commands(cmds),
    }
}

/// The selected notes, and a score of the tracks they are on.
fn written(c: &Ctx) -> (Vec<ops::notes::Group>, Score) {
    let groups = notes(c);
    let mut want: Vec<Want> = Vec::new();
    for g in &groups {
        if !want.iter().any(|w| w.track == g.track) {
            want.push(Want {
                track: g.track,
                setting: Setting::Auto,
                neck: None,
            });
        }
    }
    let open: Vec<_> = groups.iter().map(|g| g.clip).collect();
    let mut score = Score::default();
    score.look(c.doc, (0, 0), &heard(c), &want, &open, Look::default());
    (groups, score)
}
