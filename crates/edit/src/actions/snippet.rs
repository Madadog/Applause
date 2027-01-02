//! **Keeping a few notes for another day** — the selection, as a MIDI file
//! with nothing else in it.
//!
//! `project.export-midi` writes the song: every track, from the top, with the
//! tempo map. This writes an idea: the notes that are selected, from their own
//! beginning, at the tempo they were written at — what a browser of snippets
//! lists and a drag puts back.

use applause_model::command::Category;
use applause_session::{Phrase, PhraseNote};
use applause_time::MusicalTime;

use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request};
use crate::focus::Focus;
use crate::ops::clips;

/// The action's id, for a frontend that has a folder of its own for these.
pub const SAVE: &str = "clip.save-snippet";

pub fn install(r: &mut Registry) {
    r.extend([
        Action::new(SAVE, "Save as MIDI Snippet…", Category::Clip, |c| {
            let Some(path) = c.text().map(str::trim).filter(|s| !s.is_empty()) else {
                return Outcome::refused("no path given");
            };
            let mut path = std::path::PathBuf::from(path);
            if path.extension().is_none() {
                path.set_extension("mid");
            }
            match picked(c) {
                Some((phrase, bpm)) => Outcome::request(Request::SaveSnippet { phrase, bpm, path }),
                None => Outcome::refused("select some notes, or a MIDI clip with notes in it"),
            }
        })
        .needs(|c| picked(c).is_some(), "Select notes or a MIDI clip first")
        .asking(ActionParam::Path {
            prompt: "Save to (.mid)",
            default: None,
            picking: Picking::save("Save", &["mid"]),
        }),
    ]);
}

/// The notes that are meant, and the tempo where they are.
///
/// In the piano roll, the selected notes, counted from the start of the bar
/// the first is in, so that an offbeat stays one. Otherwise — nothing is
/// selected there, or the arrangement has the keyboard — the clips: the notes
/// each lets be heard, counted from the start of the first.
fn picked(c: &Ctx) -> Option<(Phrase, f64)> {
    let tempo = &c.doc.tempo;
    let (from, notes) = match selected_notes(c) {
        Some(notes) => {
            let first = notes.iter().map(|n| n.start).min()?;
            let from = tempo.start_of_bar(tempo.bar_beat_at(first).bar);
            (from, notes)
        }
        None => {
            let mut from = None;
            let mut notes = Vec::new();
            for r in clips::of(c.doc, &c.edit.selection) {
                if let clips::Kind::Midi(clip) = &r.kind {
                    from.get_or_insert(clip.start);
                    notes.extend(of_clip(clip));
                }
            }
            (from?, notes)
        }
    };
    if notes.is_empty() {
        return None;
    }
    let notes = notes
        .into_iter()
        .map(|n| PhraseNote {
            start: n.start - from,
            ..n
        })
        .collect();
    Some((Phrase::new(notes), tempo.bpm_at_tick(from)))
}

fn selected_notes(c: &Ctx) -> Option<Vec<PhraseNote>> {
    let Focus::Piano(target) = c.edit.focus else {
        return None;
    };
    let mut out = Vec::new();
    for (id, picked) in c.edit.selection.notes_by_clip() {
        let track = c.doc.track(target.track)?;
        let Some(clip) = track.clips.iter().find(|c| c.id == id) else {
            continue;
        };
        let notes = clip.notes.iter().filter(|n| picked.contains(n.id));
        out.extend(notes.map(|n| note(clip.start, n)));
    }
    (!out.is_empty()).then_some(out)
}

/// What a clip lets be heard of its notes, on the timeline.
fn of_clip(clip: &applause_model::clip::Clip) -> impl Iterator<Item = PhraseNote> + '_ {
    clip.notes
        .iter()
        .filter(|n| n.start < clip.len && n.start >= MusicalTime::ZERO)
        .map(|n| PhraseNote {
            len: n.len.min(clip.len - n.start),
            ..note(clip.start, n)
        })
}

fn note(at: MusicalTime, n: &applause_model::note::Note) -> PhraseNote {
    PhraseNote {
        pitch: n.pitch,
        velocity: n.velocity,
        start: at + n.start,
        len: n.len,
        channel: n.expression.channel,
    }
}
