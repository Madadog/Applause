//! **`section.*`** — the parts of the song, put in another order.
//!
//! The one meant is the section of the selected marker, or else the one the
//! playhead is in — see [`crate::ops::sections`].

use applause_model::command::Category;
use applause_model::ids::{ClipId, TrackId};
use applause_model::transport::TransportCommand;
use applause_model::prefs::PrefsCommand;
use applause_session::Going;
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
        // While the song plays. These are about the section that plays and not
        // about the marker that is selected, which nobody looks at on a stage.
        Action::new("section.go-next", "Go On to the Next Section", m, |c| onward(c, 1))
            .needs(|c| beside(c, 1).is_some(), "There is no section after this"),
        Action::new("section.go-previous", "Go On to the Section Before", m, |c| onward(c, -1))
            .needs(|c| beside(c, -1).is_some(), "There is no section before this"),
        Action::new("section.go-here", "Go On to the Selected Section", m, |c| match chosen(c) {
            Some((all, i)) => go_to(c, &all, i),
            None => Outcome::refused("select the marker of a section first"),
        })
        .needs(|c| chosen(c).is_some(), "Select the marker of a section first"),
        Action::new("section.go-to", "Go On to Section Number…", m, |c| {
            let all = sections::sections(c.doc);
            let Some(n) = c.number() else {
                return Outcome::refused("no number given");
            };
            match (n as usize).checked_sub(1).filter(|i| *i < all.len()) {
                Some(i) => go_to(c, &all, i),
                None => Outcome::refused(format!("there are {} sections", all.len())),
            }
        })
        .needs(there_are, "Put a marker where a section of the song begins first")
        .asking(ActionParam::Number { prompt: "Which section, counted from 1", default: Some(|_| 1.0) }),
        Action::new("section.stay", "Stay in This Section", m, |c| {
            if stays(c) {
                return Outcome::request(Request::GoOn(None)).saying("The song goes on when the section ends");
            }
            let Some((all, i)) = playing(c) else {
                return Outcome::refused(NONE);
            };
            let going = Going { at: all[i].end, to: Some(all[i].start), stays: true };
            Outcome::request(Request::GoOn(Some(going))).saying(format!("Round {} until told to go on", name(&all[i])))
        })
        .needs(rolling, "Play a song with sections in it first")
        .switch(stays),
        Action::new("section.stop-after", "Stop After This Section", m, |c| {
            if stops(c) {
                return Outcome::request(Request::GoOn(None)).saying("The song plays on");
            }
            let Some((all, i)) = playing(c) else {
                return Outcome::refused(NONE);
            };
            let going = Going { at: all[i].end, to: None, stays: false };
            Outcome::request(Request::GoOn(Some(going))).saying(format!("Stops when {} ends", name(&all[i])))
        })
        .needs(rolling, "Play a song with sections in it first")
        .switch(stops),
        Action::new("section.leave-at-bar", "Leave a Section at the Next Bar", m, |c| {
            let on = !c.prefs.sections_at_bar;
            Outcome::request(Request::Prefs(PrefsCommand::SetSectionsAtBar { on })).saying(match on {
                true => "Another section begins at the next bar",
                false => "Another section begins when the one that plays ends",
            })
        })
        .switch(|c| c.prefs.sections_at_bar),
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

fn there_are(c: &Ctx) -> bool {
    !c.doc.markers.is_empty()
}

fn stays(c: &Ctx) -> bool {
    c.going.is_some_and(|g| g.stays)
}

fn stops(c: &Ctx) -> bool {
    c.going.is_some_and(|g| g.to.is_none())
}

fn rolling(c: &Ctx) -> bool {
    c.transient.playing && playing(c).is_some()
}

/// The sections, and which of them the playhead is in.
fn playing(c: &Ctx) -> Option<(Vec<Section>, usize)> {
    let all = sections::sections(c.doc);
    let at = c.playhead();
    let i = all.iter().position(|s| s.contains(at))?;
    Some((all, i))
}

/// The sections, and the one whose marker is selected.
fn chosen(c: &Ctx) -> Option<(Vec<Section>, usize)> {
    let all = sections::sections(c.doc);
    let held = c.edit.selection.markers();
    let i = all.iter().position(|s| s.marker.is_some_and(|m| held.contains(m)))?;
    Some((all, i))
}

/// The section so many on from the one that plays, or from the one the song has been told
/// to go to: pressed twice, it is the one after the next.
fn beside(c: &Ctx, by: isize) -> Option<(Vec<Section>, usize)> {
    let all = sections::sections(c.doc);
    let told = c.going.filter(|g| !g.stays).and_then(|g| g.to);
    let at = told.unwrap_or(c.playhead());
    // After the last of them there is only the way back.
    let from = all.iter().rposition(|s| s.start <= at)?;
    let past = at >= all[from].end;
    let i = match by < 0 && past {
        true => from,
        false => from.checked_add_signed(by)?,
    };
    (i < all.len()).then_some((all, i))
}

fn onward(c: &mut Ctx, by: isize) -> Outcome {
    match beside(c, by) {
        Some((all, i)) => go_to(c, &all, i),
        None => Outcome::refused(match by > 0 {
            true => "there is no section after this",
            false => "there is no section before this",
        }),
    }
}

/// To a section: at once in a song that is stopped, and in one that plays when what plays
/// now has come to its end.
fn go_to(c: &Ctx, all: &[Section], i: usize) -> Outcome {
    let (to, called) = (all[i].start, name(&all[i]));
    if !c.transient.playing {
        return Outcome::request(Request::Locate(to)).saying(called);
    }
    let bar = c.doc.tempo.next_bar(c.playhead());
    let now = all.iter().find(|s| s.contains(c.playhead()));
    let (at, when) = match now.filter(|s| !c.prefs.sections_at_bar || s.end <= bar) {
        Some(s) => (s.end, format!("when {} ends", name(s))),
        None => (bar, "at the next bar".into()),
    };
    Outcome::request(Request::GoOn(Some(Going { at, to: Some(to), stays: false }))).saying(format!("{called} {when}"))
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
