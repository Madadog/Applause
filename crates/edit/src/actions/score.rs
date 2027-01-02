//! **What a score does to notes**: up a step of the key, a written length, a
//! dot. They act on the selected notes wherever they were selected, so they
//! work from a piano roll too, and from no window at all.

use std::sync::Arc;

use applause_model::command::Category;
use applause_model::document::Command;
use applause_model::note::NoteCommand;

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
        .needs(has_notes, "Select some notes first"),
        Action::new(
            "note.step-down",
            "Move Notes Down a Step of the Key",
            n,
            |c| step(c, -1),
        )
        .needs(has_notes, "Select some notes first"),
        Action::new("note.write-as", "Set Written Length…", n, |c| {
            let Some(len) = c.text().and_then(Length::parse) else {
                return Outcome::refused("a length is 1/4, 1/8. or 1/8t");
            };
            let (groups, mut score) = written(c);
            Outcome::commands(ops_score::write_as(c.doc, &groups, &mut score, len))
        })
        .needs(has_notes, "Select some notes first")
        .asking(ActionParam::Text {
            prompt: "Length (1/4, 1/8. dotted, 1/8t triplet)",
            default: Some(|_| "1/4".into()),
        }),
        Action::new("note.dot", "Dot or Undot Notes", n, |c| {
            let (groups, mut score) = written(c);
            Outcome::commands(ops_score::dot(c.doc, &groups, &mut score))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.tie", "Tie Notes to Another…", n, |c| {
            let Some(len) = c.text().and_then(Length::parse) else {
                return Outcome::refused("a length is 1/4, 1/8. or 1/8t");
            };
            let (groups, mut score) = written(c);
            let by = MusicalTime(len.ticks());
            Outcome::commands(ops_score::tie(c.doc, &groups, &mut score, by))
        })
        .needs(has_notes, "Select some notes first")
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
        .needs(has_notes, "Select some notes first"),
        // Towards the thinnest string is up, as tablature has it.
        Action::new("note.string-up", "Play on the String Above", n, |c| {
            onto_string(c, 1)
        })
        .needs(has_tablature, "Select notes on a track that is written as tablature too"),
        Action::new("note.string-down", "Play on the String Below", n, |c| {
            onto_string(c, -1)
        })
        .needs(has_tablature, "Select notes on a track that is written as tablature too"),
        Action::new("note.string-any", "Play on Whichever String Suits", n, |c| {
            let set = |(g, n): (&ops::notes::Group, &applause_model::note::Note)| {
                let (track, clip, note) = (g.track, g.clip, n.id);
                NoteCommand::SetString { track, clip, note, string: None }.into()
            };
            let groups = notes(c);
            let all = groups.iter().flat_map(|g| g.notes.iter().map(move |n| (g, n)));
            let chosen = all.filter(|(_, n)| n.expression.string.is_some());
            Outcome::commands(chosen.map(set).collect())
        })
        .needs(|c| {
            let groups = notes(c);
            let mut all = groups.iter().flat_map(|g| &g.notes);
            all.any(|n| n.expression.string.is_some())
        }, "No string has been chosen for the selected notes"),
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
        .needs(|c| c.doc.tracks.iter().any(|t| !t.clips.is_empty()), "There are no notes in the song yet")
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

/// Whether notes are selected on a track that is written as tablature too.
fn has_tablature(c: &Ctx) -> bool {
    has_notes(c) && notes(c).iter().any(|g| c.prefs.staff(g.track).tab.is_some())
}

/// Move the selected notes to the next string that has them, `way` up or down.
fn onto_string(c: &mut Ctx, way: isize) -> Outcome {
    let groups = notes(c);
    let mut want: Vec<Want> = Vec::new();
    for g in &groups {
        if !want.iter().any(|w| w.track == g.track) {
            want.push(crate::neck::want(c.doc, g.track, c.prefs.staff(g.track)));
        }
    }
    let open: Vec<_> = groups.iter().map(|g| g.clip).collect();
    let mut score = Score::default();
    score.look(c.doc, (0, 0), &heard(c), &want, &open, Look::default());
    let mut cmds: Vec<Command> = Vec::new();
    for g in &groups {
        let Some(neck) = score.neck(g.track) else {
            continue;
        };
        for n in &g.notes {
            let id = crate::score::name_of(g.clip, n.id);
            let Some(now) = score.place(g.track, id) else {
                continue;
            };
            let strings = std::iter::successors(Some(now.string as isize + way), |s| Some(s + way));
            let to = (strings.take_while(|s| (0..neck.strings() as isize).contains(s)))
                .find(|s| neck.there(*s as usize, n.pitch).is_some());
            if let Some(to) = to {
                let (track, clip, note) = (g.track, g.clip, n.id);
                let string = Some(to as u8);
                cmds.push(NoteCommand::SetString { track, clip, note, string }.into());
            }
        }
    }
    match cmds.is_empty() {
        true => Outcome::refused("no string that way has these notes"),
        false => Outcome::commands(cmds),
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
