//! The phrases in the roll: a line from each note to the one that goes on from
//! it, along the first for as long as it sounds and then to the next.

use std::collections::HashSet;

use applause_model::ids::{ClipId, NoteId};
use applause_model::note::{phrases, Note};
use applause_time::MusicalTime;
use egui::{pos2, Pos2, Rect, Stroke};

use super::{Part, Roll};
use crate::theme;

/// What the phrases of the clips in a roll come to.
#[derive(Default)]
pub(super) struct Phrases {
    /// By their places among the clips and among the notes of the clip: a note,
    /// and the one that goes on from it.
    joints: Vec<(usize, usize, usize)>,
    /// The notes that are not played, a higher one beginning with them.
    over: HashSet<(ClipId, NoteId)>,
}

impl Phrases {
    pub(super) fn of(parts: &[Part]) -> Self {
        let mut out = Self::default();
        for (i, part) in parts.iter().enumerate() {
            // Most clips have none, and are not gone through twice.
            if !part.notes.iter().any(|n| n.expression.phrase.is_some()) {
                continue;
            }
            for (k, place) in phrases(&part.notes).into_iter().enumerate() {
                if let Some(then) = place.then {
                    out.joints.push((i, k, then));
                }
                if place.passed_over {
                    out.over.insert((part.clip, part.notes[k].id));
                }
            }
        }
        out
    }

    pub(super) fn passes_over(&self, clip: ClipId, note: NoteId) -> bool {
        !self.over.is_empty() && self.over.contains(&(clip, note))
    }
}

/// A note's part in its phrase, in words.
pub(super) fn describe(part: &Part, n: &Note) -> Option<&'static str> {
    n.expression.phrase.filter(|_| !n.expression.muted)?;
    let k = part.notes.iter().position(|o| o.id == n.id)?;
    let place = phrases(&part.notes)[k];
    Some(match (place.passed_over, place.after, place.then) {
        (true, ..) => "Not played: a higher note of its phrase begins with it",
        (_, Some(before), _) if part.notes[before].pitch == n.pitch => {
            "In a phrase: the same note again, so it is struck"
        }
        (_, Some(_), _) => "In a phrase: goes on from the note before",
        (_, None, Some(_)) => "Begins a phrase",
        (_, None, None) => "The only note of its phrase",
    })
}

impl Roll<'_> {
    /// Draw the joints of the phrases over the notes. With notes on the move
    /// (not `idle`), only those between notes that stay where they are.
    pub(super) fn paint_phrases(
        &self,
        p: &egui::Painter,
        canvas: Rect,
        parts: &[Part],
        phrases: &Phrases,
        idle: bool,
    ) {
        for &(i, from, to) in &phrases.joints {
            let part = &parts[i];
            let (a, b) = (&part.notes[from], &part.notes[to]);
            let held = |n: &Note| self.held(super::bend::hit_of(part, n));
            if !idle && (held(a) || held(b)) {
                continue;
            }
            let bar = |n: &Note, len: MusicalTime| {
                self.note_rect(canvas, part.start + n.start, len, n.pitch)
            };
            let (r, next) = (bar(a, a.len), bar(b, b.len));
            let x = next.min.x;
            let seen = r.min.x < canvas.max.x && canvas.min.x < x;
            if !seen {
                continue;
            }
            let ends = r.max.x.min(x);
            let line = joint(pos2(ends, r.center().y), pos2(x, next.center().y));
            let edge = Stroke::new(4.0, theme::note_ink().gamma_multiply(0.8));
            p.add(egui::Shape::line(line.clone(), edge));
            p.add(egui::Shape::line(line, Stroke::new(1.5, theme::text())));
        }
    }
}

/// From where one note ends, along its row to where the next begins and then to
/// that.
fn joint(from: Pos2, to: Pos2) -> Vec<Pos2> {
    vec![from, pos2(to.x, from.y), to]
}
