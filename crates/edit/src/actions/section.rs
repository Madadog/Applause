//! **`section.*`** — the parts of the song, put in another order.
//!
//! The one meant is the section of the selected marker, or else the one the
//! playhead is in — see [`crate::ops::sections`].

use applause_model::command::Category;
use applause_model::ids::{ClipId, TrackId};
use applause_model::transport::TransportCommand;
use applause_time::MusicalTime;

use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Registry, Request};
use crate::ops::sections::{self, Section};
use crate::selection::Selection;

/// From where the section meant begins to where it ends.
fn span(c: &Ctx) -> Option<(MusicalTime, MusicalTime)> {
    here(c).map(|(all, i)| (all[i].start, all[i].end))
}

pub fn install(r: &mut Registry) {
    let m = Category::Marker;
    r.extend([
        Action::new("section.select", "Select Section", m, select).needs(there, "Put a marker where a section of the song begins first"),
        Action::new("section.loop", "Loop Section", m, |c| match here(c) {
            Some((all, i)) => Outcome::command(TransportCommand::SetLoop {
                start: all[i].start,
                end: all[i].end,
            })
            .saying(format!("Looping {}", name(&all[i]))),
            None => Outcome::refused(NONE),
        })
        .needs(there, "Put a marker where a section of the song begins first"),
        Action::new("section.duplicate", "Duplicate Section", m, duplicate).needs(there, "Put a marker where a section of the song begins first"),
        Action::new("section.change-key", "Put Section in Another Key…", m, |c| match span(c) {
            Some(over) => super::harmony::another_key(c, Some(over)),
            None => Outcome::refused(NONE),
        })
        .needs(there, "Put a marker where a section of the song begins first")
        .asking(ActionParam::Text {
            prompt: "The new key of this section (D, F# minor), or how many semitones (2, -3)",
            default: Some(|c| {
                let key = span(c).and_then(|over| super::harmony::key_over(c, Some(over)));
                key.map_or(String::new(), |k| k.name())
            }),
        }),
        Action::new("section.move-earlier", "Move Section Earlier", m, |c| go(c, false))
            .needs(|c| here(c).is_some_and(|(_, i)| i > 0), "It is the first section"),
        Action::new("section.move-later", "Move Section Later", m, |c| go(c, true))
            .needs(|c| here(c).is_some_and(|(all, i)| i + 1 < all.len()), "It is the last section"),
        Action::new("section.songs-in-a-row", "Songs in a Row…", m, |c| {
            let Some(gap) = c.number() else {
                return Outcome::refused("no gap given");
            };
            Outcome::request(Request::InARow { clips: songs(c), gap: gap.clamp(0.0, 60.0) })
        })
        .needs(|c| songs(c).len() > 1, "Select the songs first: two audio clips or more")
        .asking(ActionParam::Number {
            prompt: "Seconds between one song and the next",
            default: Some(|_| 2.0),
        }),
        Action::new("section.delete", "Delete Section and Its Time", m, delete).needs(there, "Put a marker where a section of the song begins first"),
    ]);
}

const NONE: &str = "put a marker where a section of the song begins first";

/// The audio clips that are selected, or where that is not several the only ones of their
/// tracks, which finished songs are when they have just been brought in.
fn songs(c: &Ctx) -> Vec<(TrackId, ClipId)> {
    let tracks = || c.doc.tracks.iter().filter(|t| t.in_song() && !t.audio_clips.is_empty());
    let all = tracks().flat_map(|t| t.audio_clips.iter().map(|a| (t.id, a.id)));
    let chosen: Vec<_> = all.clone().filter(|(_, id)| c.edit.selection.clips().contains(*id)).collect();
    match chosen.len() > 1 {
        true => chosen,
        false if tracks().all(|t| t.audio_clips.len() == 1) => all.collect(),
        false => Vec::new(),
    }
}

fn there(c: &Ctx) -> bool {
    here(c).is_some()
}

/// The sections, and which of them is meant.
fn here(c: &Ctx) -> Option<(Vec<Section>, usize)> {
    let all = sections::sections(c.doc);
    let held = c.edit.selection.markers();
    let marked = all.iter().position(|s| s.marker.is_some_and(|m| held.contains(m)));
    let at = c.playhead();
    let i = marked.or_else(|| all.iter().position(|s| s.contains(at)))?;
    Some((all, i))
}

fn name(s: &Section) -> String {
    match s.name.is_empty() {
        true => "the beginning".into(),
        false => s.name.clone(),
    }
}

/// Its time, and the clips that are wholly in it.
fn select(c: &mut Ctx) -> Outcome {
    let Some((all, i)) = here(c) else {
        return Outcome::refused(NONE);
    };
    let s = &all[i];
    let within = |start: MusicalTime, len: MusicalTime| start >= s.start && start + len <= s.end;
    let mut sel = Selection::new();
    for t in &c.doc.tracks {
        for clip in t.clips.iter().filter(|k| within(k.start, k.len)) {
            sel.add_clip(t.id, clip.id);
        }
        for clip in t.audio_clips.iter().filter(|k| within(k.start, k.len)) {
            sel.add_clip(t.id, clip.id);
        }
    }
    sel.set_span(Some((s.start, s.end)));
    Outcome::edit(Edit::Selection(sel)).saying(format!("{} selected", name(s)))
}

fn duplicate(c: &mut Ctx) -> Outcome {
    let Some((all, i)) = here(c) else {
        return Outcome::refused(NONE);
    };
    let s = &all[i];
    let (rate, tempo) = (c.sample_rate, &c.doc.tempo);
    let samples = |t| tempo.ticks_to_samples(t, rate);
    let (cmds, made) = sections::copy(c.doc, (s.start, s.end), s.end, c.ids, samples);
    let mut sel = c.edit.selection.clone();
    if let Some(m) = made {
        sel.select_marker(m);
    }
    Outcome::selecting(cmds, sel).saying(format!("{} is there twice", name(s)))
}

/// Past the next one, or the one before.
fn go(c: &mut Ctx, later: bool) -> Outcome {
    let Some((all, i)) = here(c) else {
        return Outcome::refused(NONE);
    };
    let past = match later {
        true => all.get(i + 1).map(|s| (s, s.end)),
        false => i.checked_sub(1).map(|i| (&all[i], all[i].start)),
    };
    let Some((past, before)) = past else {
        return Outcome::refused(match later {
            true => "it is the last section already",
            false => "it is the first section already",
        });
    };
    let s = &all[i];
    let (rate, tempo) = (c.sample_rate, &c.doc.tempo);
    let samples = |t| tempo.ticks_to_samples(t, rate);
    let cmds = sections::rearrange(c.doc, (s.start, s.end), before, c.ids, samples);
    let mut sel = c.edit.selection.clone();
    // Held, so that the verb again moves the same one on.
    if let Some(m) = s.marker {
        sel.select_marker(m);
    }
    let side = if later { "after" } else { "before" };
    Outcome::selecting(cmds, sel).saying(format!("{} is now {side} {}", name(s), name(past)))
}

fn delete(c: &mut Ctx) -> Outcome {
    let Some((all, i)) = here(c) else {
        return Outcome::refused(NONE);
    };
    let s = &all[i];
    let (rate, tempo) = (c.sample_rate, &c.doc.tempo);
    let samples = |t| tempo.ticks_to_samples(t, rate);
    let cmds = crate::ops::time::delete(c.doc, s.start, s.end - s.start, c.ids, samples);
    let mut sel = c.edit.selection.clone();
    sel.set_span(None);
    Outcome::selecting(cmds, sel).saying(format!("Deleted {}", name(s)))
}
