//! **What is written on notes**: see [`ops::marks`].

use applause_model::command::Category;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Registry};
use crate::ops::marks;

pub fn install(r: &mut Registry) {
    let n = Category::Note;
    r.extend([
        Action::new("note.write", "Write on Notes…", n, |c| {
            let Some(text) = c.text().map(str::to_owned) else {
                return Outcome::refused("nothing to write");
            };
            Outcome::commands(marks::write(&notes(c), &text))
        })
        .needs(has_notes, "Select some notes first")
        .asking(ActionParam::Text {
            prompt: "On every selected note: a syllable, or a way of playing",
            default: Some(|c| {
                let groups = notes(c);
                let mut all = groups.iter().flat_map(|g| &g.notes);
                let marked = all.find(|n| !n.expression.mark.is_empty());
                marked.map_or(String::new(), |n| n.expression.mark.clone())
            }),
        }),
        Action::new("note.lyrics", "Put Words to Notes…", n, |c| {
            let marks = applause_speech::spread(c.text().unwrap_or_default());
            let chosen = notes(c);
            let on = marks::singing(c.doc, &chosen);
            let (mut cmds, mut left) = marks::share(c.doc, &on, &marks);
            if let Some(whole) = marks::from_the_top(c.doc, &chosen).filter(|_| left > 0) {
                let (all, over) = marks::share(c.doc, &whole, &marks);
                if over < left {
                    (cmds, left) = (all, over);
                    if left == 0 {
                        return Outcome::commands(cmds).saying("put from the first note on");
                    }
                }
            }
            match (cmds.is_empty(), left) {
                (true, 0) => Outcome::refused("no words that are not there already"),
                (_, 0) => Outcome::commands(cmds),
                (_, 1) => Outcome::commands(cmds).saying("one syllable has no note left for it"),
                (_, n) => {
                    Outcome::commands(cmds).saying(format!("{n} syllables have no notes left"))
                }
            }
        })
        .needs(has_notes, "Select some notes first")
        .asking(ActionParam::Text {
            prompt: "Words, a syllable to each note from the selected one on; - holds the last",
            default: Some(|c| marks::line(c.doc, &marks::singing(c.doc, &notes(c)))),
        }),
        // One way among the others on the note: what a menu of them is made of.
        Action::new("note.way", "Add or Remove a Way of Playing…", n, |c| {
            let word = c.text().map(|t| t.trim().to_owned()).unwrap_or_default();
            if word.is_empty() || word.contains(char::is_whitespace) {
                return Outcome::refused("one word, such as mute or harmonic");
            }
            match marks::toggle(&notes(c), &word) {
                Ok(cmds) => Outcome::commands(cmds),
                Err(why) => Outcome::refused(why),
            }
        })
        .needs(has_notes, "Select some notes first")
        .asking(ActionParam::Text {
            prompt: "A way of playing, such as mute, harmonic or pizz",
            default: None,
        }),
        Action::new("note.unwrite", "Rub Out Writing on Notes", n, |c| {
            Outcome::commands(marks::write(&notes(c), ""))
        })
        .needs(written_on, "No selected note has anything written on it"),
    ]);
}

fn written_on(c: &Ctx) -> bool {
    let groups = notes(c);
    let mut all = groups.iter().flat_map(|g| &g.notes);
    all.any(|n| !n.expression.mark.is_empty())
}
