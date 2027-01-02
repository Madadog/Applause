//! **`edit.*`** — undo, the grid, and the five verbs that dispatch on focus.
//!
//! # Why Delete is one action and not four
//!
//! Copy, Delete and friends are each one action that asks [`what`] the keyboard
//! is aimed at — the [`Focus`](crate::Focus) — and forwards, so a keymap binds
//! Ctrl+C once and a copy never goes to the wrong clipboard. The clip- and
//! note-specific implementations stay private resolver helpers rather than
//! becoming a second user-facing action vocabulary.
//!
//! # The grid is not a view setting
//!
//! It changes where a clip or a note lands and how far a nudge moves — it is
//! an edit setting that happens to be drawn, and it lives in [`Snap`]
//! beside the selection. The pref is the saved
//! copy; the [`Edit::Snap`] is the live one, which also carries the momentary
//! bypass a modifier key holds. Both go out, because a grid that only changed
//! after a round trip through the session would lag the key that changed it.

use crate::many;
use applause_model::command::Category;
use applause_model::prefs::PrefsCommand;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Registry, Request};
use crate::focus::Scope;
use crate::snap::Step::{self, Coarser, Finer};
use crate::snap::{label, step, Feel};
use crate::GridOf::{self, Notes, Timeline};
use crate::{Selection, Snap};

/// What a generic verb is aimed at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Notes,
    Clips,
    Points,
    Markers,
    Nothing,
}

/// Resolve a generic verb's target from the focused surface.
///
/// The piano roll owns notes outright — that is what having focus *means*, and
/// it is why Delete there cannot remove the clip being edited. The arrangement
/// owns clips and automation points, with clips first because they are the
/// coarser selection. Mixer and frontend panels own none of these edit kinds.
pub fn what(c: &Ctx) -> What {
    match c.edit.focus.scope() {
        Scope::Piano if c.edit.selection.note_count() > 0 => What::Notes,
        Scope::Arrange if c.edit.selection.marker_was_last() => What::Markers,
        Scope::Arrange if elsewhere(c) => What::Nothing,
        Scope::Arrange if !c.edit.selection.clips().is_empty() => What::Clips,
        Scope::Arrange
            if c.edit.selection.point_count() > 0 || c.edit.selection.range().is_some() =>
        {
            What::Points
        }
        _ => What::Nothing,
    }
}

/// Whether the header of a track was clicked with clips selected on others: it
/// is the track that was pointed at, and the clips may not even be on screen.
fn elsewhere(c: &Ctx) -> bool {
    let sel = &c.edit.selection;
    sel.track_was_last()
        && !sel.clips().is_empty()
        && !clips(c).iter().any(|r| sel.tracks().contains(r.track))
}

/// Whether there is something here that can be copied.
fn copies(c: &Ctx) -> bool {
    !matches!(what(c), What::Nothing | What::Markers)
}

fn why_not_delete(c: &Ctx) -> Option<&'static str> {
    match c.edit.focus.scope() {
        Scope::Arrange | Scope::Mixer if c.track().is_some() => {
            Some("Delete takes clips and points: for the track itself, Track > Remove Tracks")
        }
        Scope::Piano => Some("No notes are selected"),
        Scope::Arrange => Some("Nothing is selected"),
        _ => None,
    }
}

/// Whether the piano roll has the keyboard with no notes picked, over a
/// selection of clips — where Ctrl+D means "another one of this clip", as it
/// would in the arrangement. Only Duplicate reads this: Delete there must
/// still never remove the clip being edited.
fn clips_in_roll(c: &Ctx) -> bool {
    c.edit.focus.scope() == Scope::Piano
        && c.edit.selection.note_count() == 0
        && !c.edit.selection.clips().is_empty()
}

/// Whether the selection is tracks and nothing finer, on a surface where a
/// track is the thing being pointed at.
fn tracks_only(c: &Ctx) -> bool {
    what(c) == What::Nothing
        && c.track().is_some()
        && matches!(c.edit.focus.scope(), Scope::Arrange | Scope::Mixer)
}

/// Whether Copy and Cut are about tracks: they are all that is selected, or a
/// header was clicked after whatever else is. Not Duplicate or Delete, which
/// take the clips while there are any.
fn takes_tracks(c: &Ctx) -> bool {
    tracks_only(c)
        || (c.edit.selection.track_was_last()
            && matches!(c.edit.focus.scope(), Scope::Arrange | Scope::Mixer))
}

pub fn install(r: &mut Registry) {
    let p = Category::Project;
    r.extend([
        Action::new("edit.undo", "Undo", p, |_| Outcome::request(Request::Undo)),
        Action::new("edit.redo", "Redo", p, |_| Outcome::request(Request::Redo)),
        Action::new("edit.undo-steps", "Undo Several Steps…", p, |c| {
            match c.number() {
                Some(n) => Outcome::request(Request::Step(-(n.round() as isize))),
                None => Outcome::refused("how many steps?"),
            }
        })
        .asking(ActionParam::Number {
            prompt: "Steps to undo (negative to redo)",
            default: Some(|_| 1.0),
        }),
        // --- the generic five -----------------------------------------------
        Action::new("edit.delete", "Delete", p, |c| match only_time(c) {
            true => on_tracks(c, false),
            false => forward(c, "delete"),
        })
            .when(|c| only_time(c) || what(c) != What::Nothing)
            .or_say(why_not_delete),
        // …except that Copy and Cut take whole tracks when tracks are what is
        // selected. Delete does not: Delete on a track header is
        // `track.delete`, and a track should not go because a clip that was
        // selected had already gone.
        Action::new("edit.copy", "Copy", p, |c| match takes_tracks(c) {
            _ if only_time(c) => copy_time(c),
            true => super::track::copy(c),
            false => forward(c, "copy"),
        })
        .needs(|c| copies(c) || tracks_only(c), "Nothing is selected"),
        Action::new("edit.cut", "Cut", p, |c| match takes_tracks(c) {
            _ if only_time(c) => {
                let copied = copy_time(c);
                let mut cut = on_tracks(c, false);
                cut.edits.extend(copied.edits);
                cut
            }
            true => super::track::cut(c),
            false => forward(c, "cut"),
        })
        .needs(|c| copies(c) || tracks_only(c), "Nothing is selected"),
        // Clips or notes when there are some; otherwise, in the arrangement
        // or the mixer, the selected tracks — so Ctrl+D on a track does what
        // it does in every other DAW.
        Action::new("edit.duplicate", "Duplicate", p, |c| match what(c) {
            What::Clips | What::Notes | What::Points => forward(c, "duplicate"),
            What::Nothing | What::Markers if clips_in_roll(c) => super::clip::duplicate_selection(c),
            What::Nothing | What::Markers => super::track::duplicate(c),
        })
        .needs(|c| copies(c) || tracks_only(c) || clips_in_roll(c), "Nothing is selected"),
        // Duplicate, N times over: copies laid end to end after the selection.
        Action::new("edit.repeat", "Repeat…", p, repeat)
            .needs(|c| matches!(what(c), What::Clips | What::Notes), "Select clips or notes first")
            .asking(ActionParam::Number {
                prompt: "Copies",
                default: Some(|_| 3.0),
            }),
        // Paste is available only when the focused surface accepts the typed
        // clipboard. A split piano roll must not send a clip paste through the
        // visible-but-unfocused arrangement (or vice versa).
        Action::new("edit.paste", "Paste", p, paste).needs(can_paste, "Nothing that goes here has been copied"),
        Action::new("edit.insert-bars", "Insert Bars at Playhead…", p, |c| {
            bars(c, true)
        })
        .asking(ActionParam::Number {
            prompt: "Bars to insert",
            default: Some(|_| 1.0),
        }),
        Action::new("edit.delete-bars", "Delete Bars at Playhead…", p, |c| {
            bars(c, false)
        })
        .needs(|c| !c.doc.tracks.is_empty() || !c.doc.markers.is_empty(), "There is nothing in the song yet")
        .asking(ActionParam::Number {
            prompt: "Bars to delete",
            default: Some(|_| 1.0),
        }),
        // --- a stretch of the song ------------------------------------------
        // What a rubber band over the tracks leaves selected, or else the
        // loop: the two ways a stretch of time is pointed at.
        Action::new(
            "edit.split-at-ends",
            "Split at the Selection's Ends",
            p,
            split_at_ends,
        )
        .needs(|c| c.edit.selection.span().is_some(), "Drag over a stretch of time first"),
        Action::new("edit.repeat-time", "Repeat Time", p, repeat_time)
            .needs(|c| stretch(c).is_some(), "Drag over a stretch of time first, or set a loop"),
        Action::new("edit.insert-silence", "Insert Silence", p, |c| {
            time(c, true)
        })
        .needs(|c| stretch(c).is_some(), "Drag over a stretch of time first, or set a loop"),
        Action::new("edit.delete-time", "Delete Time", p, |c| time(c, false))
            .needs(|c| stretch(c).is_some(), "Drag over a stretch of time first, or set a loop"),
        Action::new("edit.delete-time-here", "Delete Time on Selected Tracks", p, |c| on_tracks(c, true))
            .needs(has_time, "Drag over a stretch of time first, or with Ctrl over a clip"),
        Action::new("edit.clear-time", "Clear Time on Selected Tracks", p, |c| on_tracks(c, false))
            .needs(has_time, "Drag over a stretch of time first, or with Ctrl over a clip"),
        Action::new("edit.select-loop", "Select the Loop's Time", p, |c| {
            let mut s = c.edit.selection.clone();
            s.set_span(c.doc.loop_region);
            Outcome::edit(Edit::Selection(s))
        })
        .needs(|c| c.doc.loop_region.is_some(), "No loop has been set"),
        Action::new("edit.select-all", "Select All", p, select_all),
        Action::new(
            "edit.select-track-clips",
            "Select All Clips on Track",
            p,
            |c| select_clips(c, MusicalTime::ZERO),
        )
        .needs(|c| c.track().is_some(), "Select a track first"),
        Action::new(
            "edit.select-after-playhead",
            "Select Clips After Playhead",
            p,
            |c| select_clips(c, c.playhead()),
        ),
        Action::new("edit.select-none", "Select None", p, |_| {
            Outcome::edit(Edit::Selection(Selection::new()))
        })
        .needs(|c| !c.edit.selection.is_empty(), "Nothing is selected"),
        // --- the grids ------------------------------------------------------
        // Two of them, and the same verbs for each. An id with `snap` in it is
        // the timeline's and one with `quantize` or `note-grid` the notes';
        // which of the two a key means is the keymap's to say.
        Action::new("edit.cycle-snap", "Finer Timeline Grid", p, |c| {
            walk(c, Timeline, Finer)
        }),
        Action::new("edit.cycle-snap-back", "Coarser Timeline Grid", p, |c| {
            walk(c, Timeline, Coarser)
        }),
        Action::new("edit.snap-triplet", "Timeline Grid in Triplets", p, |c| {
            feel(c, Timeline, Feel::Triplet)
        })
        .switch(|c| Feel::of(c.edit.snap.grid) == Feel::Triplet),
        Action::new("edit.snap-dotted", "Timeline Grid Dotted", p, |c| {
            feel(c, Timeline, Feel::Dotted)
        })
        .switch(|c| Feel::of(c.edit.snap.grid) == Feel::Dotted),
        Action::new("edit.toggle-snap", "Snap to the Timeline Grid", p, |c| {
            turn(c, Timeline)
        })
        .switch(|c| c.edit.snap.on),
        Action::new("edit.snap-follows-zoom", "Timeline Grid Follows the Zoom", p, |c| {
            follow(c, Timeline)
        })
        .switch(|c| c.edit.follows(Timeline)),
        Action::new("edit.set-snap", "Set Timeline Grid…", p, |c| typed(c, Timeline)).asking(
            ActionParam::Text {
                prompt: ASK_SIZE,
                default: Some(|c| c.edit.snap.label()),
            },
        ),
        Action::new("edit.cycle-quantize", "Finer Note Grid", p, |c| {
            walk(c, Notes, Finer)
        }),
        Action::new("edit.cycle-quantize-back", "Coarser Note Grid", p, |c| {
            walk(c, Notes, Coarser)
        }),
        Action::new("edit.note-grid-triplet", "Note Grid in Triplets", p, |c| {
            feel(c, Notes, Feel::Triplet)
        })
        .switch(|c| Feel::of(c.edit.notes.grid) == Feel::Triplet),
        Action::new("edit.note-grid-dotted", "Note Grid Dotted", p, |c| {
            feel(c, Notes, Feel::Dotted)
        })
        .switch(|c| Feel::of(c.edit.notes.grid) == Feel::Dotted),
        Action::new("edit.toggle-note-grid", "Snap to the Note Grid", p, |c| turn(c, Notes))
            .switch(|c| c.edit.notes.on),
        Action::new("edit.note-grid-follows-zoom", "Note Grid Follows the Zoom", p, |c| {
            follow(c, Notes)
        })
        .switch(|c| c.edit.follows(Notes)),
        Action::new("edit.set-quantize", "Set Note Grid…", p, |c| typed(c, Notes)).asking(
            ActionParam::Text {
                prompt: ASK_SIZE,
                default: Some(|c| c.edit.notes.label()),
            },
        ),
        Action::new(
            "edit.link-grids",
            "Same Grid in the Timeline and the Notes",
            p,
            link,
        )
        .switch(|c| c.edit.linked),
        // The key the piano roll shows. A preference, so not undoable.
        Action::new("edit.set-scale", "Set Scale…", p, |c| {
            let text = c.text().unwrap_or_default().trim().to_string();
            let scale = match text.to_ascii_lowercase().as_str() {
                "" | "none" | "off" => None,
                _ => match applause_model::prefs::Scale::parse(&text) {
                    Some(s) => Some(s),
                    None => {
                        return Outcome::refused(format!(
                            "`{text}` is not a scale: a root and a kind, like D minor"
                        ))
                    }
                },
            };
            Outcome::request(Request::Prefs(PrefsCommand::SetScale { scale })).saying(match scale {
                Some(s) => format!("Scale: {}", s.name()),
                None => "No scale".into(),
            })
        })
        .asking(ActionParam::Text {
            prompt: "Scale (D minor, F# dorian, none)",
            default: Some(|c| c.prefs.scale.map_or("none".into(), |s| s.name())),
        }),
    ]);
}

// ---------------------------------------------------------------------------

const ASK_SIZE: &str = "Grid (1 bar, 1/8, 1/8t triplets, 1/8. dotted)";

/// Which of the grids a change to `of` is a change to: both, where they are
/// one.
fn changed(c: &Ctx, of: GridOf) -> impl Iterator<Item = GridOf> {
    std::iter::once(of).chain(c.edit.linked.then_some(of.other()))
}

/// What a change is said to have been done to.
fn called(c: &Ctx, of: GridOf) -> &'static str {
    match (c.edit.linked, of) {
        (true, _) => "Grid",
        (false, Timeline) => "Timeline grid",
        (false, Notes) => "Note grid",
    }
}

/// One grid as it is to be, live and saved. `saved` is the size to save, which
/// is not the live one where that follows the zoom.
fn put(c: &Ctx, out: Outcome, of: GridOf, to: Snap, follows: bool, saved: MusicalTime) -> Outcome {
    use PrefsCommand as P;
    let (live, grid, on, zoom) = match of {
        Timeline => (
            Edit::Snap(to),
            P::SetSnap { grid: saved },
            P::SetSnapOn { on: to.on },
            P::SetSnapFollows { on: follows },
        ),
        Notes => (
            Edit::Notes(to),
            P::SetQuantize { grid: saved },
            P::SetQuantizeOn { on: to.on },
            P::SetQuantizeFollows { on: follows },
        ),
    };
    let mut out = out.with(live).asking(Request::Prefs(grid));
    if to.on != c.edit.grid(of).on {
        out = out.asking(Request::Prefs(on));
    }
    if follows != c.edit.follows(of) {
        out = out
            .with(Edit::Follows(of, follows))
            .asking(Request::Prefs(zoom));
    }
    out
}

/// A size chosen for a grid. It is on from then on, since a size chosen is one
/// to be gone by, and no longer the zoom's to choose.
fn size(c: &Ctx, of: GridOf, grid: MusicalTime) -> Outcome {
    let on = |snap: Snap| Snap { grid, on: true, ..snap };
    changed(c, of).fold(Outcome::nothing(), |out, of| {
        put(c, out, of, on(c.edit.grid(of)), false, grid)
    })
}

fn walk(c: &mut Ctx, of: GridOf, dir: Step) -> Outcome {
    let was = c.edit.grid(of);
    let grid = step(was.grid, dir);
    let end = match (grid == was.grid, dir) {
        (false, _) => "",
        (true, Finer) => ", the finest there is",
        (true, Coarser) => ", the coarsest there is",
    };
    size(c, of, grid).saying(format!("{}: {}{end}", called(c, of), label(grid)))
}

fn typed(c: &mut Ctx, of: GridOf) -> Outcome {
    let Some(grid) = c.text().and_then(grid_named) else {
        return Outcome::refused("a size like 1 bar, 1/8, 1/8t, 1/8. or a number of ticks");
    };
    size(c, of, grid).saying(format!("{}: {}", called(c, of), label(grid)))
}

/// Triplets, or dotted, or back to plain ones. A grid that follows the zoom
/// goes on doing so, in triplets.
fn feel(c: &mut Ctx, of: GridOf, feel: Feel) -> Outcome {
    let out = changed(c, of).fold(Outcome::nothing(), |out, of| {
        let was = c.edit.grid(of);
        let to = Snap {
            grid: feel.toggled(was.grid),
            on: true,
            ..was
        };
        let follows = c.edit.follows(of);
        let saved = match follows {
            true => feel.toggled(crate::saved_grid(&c.prefs, of)),
            false => to.grid,
        };
        put(c, out, of, to, follows, saved)
    });
    let now = label(feel.toggled(c.edit.grid(of).grid));
    out.saying(format!("{}: {now}", called(c, of)))
}

/// Turn a grid on or off. Its size is kept for when it is on again.
fn turn(c: &mut Ctx, of: GridOf) -> Outcome {
    let on = !c.edit.grid(of).on;
    let out = changed(c, of).fold(Outcome::nothing(), |out, of| {
        let to = Snap { on, ..c.edit.grid(of) };
        out.with(match of {
            Timeline => Edit::Snap(to),
            Notes => Edit::Notes(to),
        })
        .asking(Request::Prefs(match of {
            Timeline => PrefsCommand::SetSnapOn { on },
            Notes => PrefsCommand::SetQuantizeOn { on },
        }))
    });
    out.saying(match on {
        true => format!("{}: {}", called(c, of), c.edit.grid(of).label()),
        false => format!("{} off", called(c, of)),
    })
}

/// Let a grid follow the zoom, or go back to the size it was before.
fn follow(c: &mut Ctx, of: GridOf) -> Outcome {
    let follows = !c.edit.follows(of);
    let out = changed(c, of).fold(Outcome::nothing(), |out, of| {
        let (was, saved) = (c.edit.grid(of), crate::saved_grid(&c.prefs, of));
        let grid = if follows { was.grid } else { saved };
        put(c, out, of, Snap { grid, on: true, ..was }, follows, saved)
    });
    out.saying(match follows {
        true => format!("{}: as fine as can be aimed at", called(c, of)),
        false => format!("{}: {}", called(c, of), label(crate::saved_grid(&c.prefs, of))),
    })
}

/// Make the two grids one, or two again. The one that both become is the named
/// one's, or with nothing named that of the place the keys go to.
fn link(c: &mut Ctx) -> Outcome {
    let linked = !c.edit.linked;
    let of = match c.text() {
        Some("timeline") => Timeline,
        Some("notes") => Notes,
        _ => GridOf::at(c.edit.focus),
    };
    let out = Outcome::edit(Edit::Linked(linked))
        .asking(Request::Prefs(PrefsCommand::SetGridsLinked { on: linked }));
    if !linked {
        return out.saying("The timeline and the notes each have a grid of their own");
    }
    let (from, follows) = (c.edit.grid(of), c.edit.follows(of));
    let saved = crate::saved_grid(&c.prefs, of);
    put(c, out, of.other(), from, follows, if follows { saved } else { from.grid })
        .saying(format!("One grid for the timeline and the notes: {}", from.label()))
}

/// Run the specific action this generic one stands for.
///
/// Calling into the same functions the named actions use rather than through
/// the registry: an action must not need a registry to resolve, or every one of
/// these would be a lookup that can fail at runtime for a typo the compiler
/// could have caught.
fn forward(c: &mut Ctx, verb: &str) -> Outcome {
    use crate::ops::{clips, notes, points};
    use crate::Clipboard;

    match (what(c), verb) {
        (What::Markers, "delete") => {
            use applause_model::marker::MarkerCommand;
            let gone: Vec<_> = c.edit.selection.markers().iter().collect();
            let said = format!("Deleted {}", many(gone.len(), "marker"));
            Outcome::commands(gone.into_iter().map(|id| MarkerCommand::Remove { id }.into()).collect())
                .saying(said)
        }
        (What::Clips, "delete") => {
            let sel = clips(c);
            Outcome::commands(clips::delete(&sel)).saying(format!("Deleted {}", many(sel.len(), "clip")))
        }
        (What::Clips, "copy") => {
            Outcome::edit(Edit::Clipboard(Clipboard::Clips(clips::copy(&clips(c)))))
                .saying(format!("Copied {}", many(c.edit.selection.clips().len(), "clip")))
        }
        (What::Clips, "cut") => {
            let sel = clips(c);
            Outcome::commands(clips::delete(&sel))
                .with(Edit::Clipboard(Clipboard::Clips(clips::copy(&sel))))
                .saying(format!("Cut {}", many(sel.len(), "clip")))
        }
        (What::Clips, "duplicate") => super::clip::duplicate_selection(c),

        (What::Notes, "delete") => Outcome::commands(notes::delete(&notes(c)))
            .saying(format!("Deleted {}", many(c.edit.selection.note_count(), "note"))),
        (What::Notes, "copy") => {
            Outcome::edit(Edit::Clipboard(Clipboard::Notes(notes::copy(&notes(c)))))
                .saying(format!("Copied {}", many(c.edit.selection.note_count(), "note")))
        }
        (What::Notes, "cut") => {
            let g = notes(c);
            Outcome::commands(notes::delete(&g))
                .with(Edit::Clipboard(Clipboard::Notes(notes::copy(&g))))
                .saying(format!("Cut {}", many(c.edit.selection.note_count(), "note")))
        }
        (What::Notes, "duplicate") => super::note::duplicate_selection(c),

        (What::Points, "duplicate") => super::automation::duplicate(c),
        (What::Points, "delete") => Outcome::commands(points::delete(&points(c)))
            .saying(format!("Deleted {}", many(c.edit.selection.point_count(), "point"))),
        (What::Points, "copy") => super::automation::copy(c),
        (What::Points, "cut") => {
            let copied = super::automation::copy(c);
            let mut out = Outcome::commands(points::delete(&points(c)));
            out.edits = copied.edits;
            out.status = Some(format!("Cut {}", many(c.edit.selection.point_count(), "point")));
            out
        }

        _ => Outcome::refused("nothing selected"),
    }
}

/// Whether the focused surface accepts the typed clipboard.
fn can_paste(c: &Ctx) -> bool {
    use crate::Clipboard;
    match (c.edit.focus.scope(), &c.edit.clipboard) {
        (Scope::Arrange, Clipboard::Clips(v)) => !v.is_empty(),
        (Scope::Piano, Clipboard::Notes(_)) => super::note::can_paste(c),
        (Scope::Arrange, Clipboard::Points(v)) => {
            !v.points.is_empty() && super::automation::paste_site(c).is_some()
        }
        (Scope::Arrange | Scope::Mixer, Clipboard::Tracks(v)) => !v.is_empty(),
        _ => false,
    }
}

/// Paste into the focused surface; the clipboard type chooses the operation
/// only after focus has chosen the editor.
/// Paste what was copied. A song with nothing in it, whose tempo nobody has set either, goes
/// at the tempo of the song this is from: it is the same music, begun somewhere else.
fn paste(c: &mut Ctx) -> Outcome {
    use crate::Clipboard;
    use applause_model::tempo::TempoCommand;
    let music = matches!(c.edit.clipboard, Clipboard::Clips(_) | Clipboard::Tracks(_));
    let free = music && applause_session::own_tempo::is_free(c.doc);
    let theirs = c.from.map(|from| &from.tempo);
    let Some(tempo) = theirs.filter(|t| free && t.segments().len() == 1 && **t != c.doc.tempo) else {
        return paste_here(c);
    };
    let mut doc = c.doc.clone();
    doc.tempo = tempo.clone();
    let mut there = Ctx {
        doc: &doc,
        transient: c.transient.clone(),
        going: c.going,
        prefs: c.prefs.clone(),
        value: c.value.clone(),
        ids: &mut *c.ids,
        ..*c
    };
    let mut out = paste_here(&mut there);
    if !out.commands.is_empty() {
        let s = &tempo.segments()[0];
        let (at, bpm, numer, denom) = (MusicalTime::ZERO, s.bpm, s.numer, s.denom);
        let set = [
            TempoCommand::SetSegment { at, bpm },
            TempoCommand::SetTimeSignature { at, numer, denom },
        ];
        out.commands.splice(0..0, set.map(Into::into));
        let bpm = (bpm * 100.0).round() / 100.0;
        let goes = format!("The song goes at {bpm} bpm now, as the one it was copied from");
        out.status = Some(match out.status.take() {
            Some(said) => format!("{goes}; {said}"),
            None => goes,
        });
    }
    out
}

fn paste_here(c: &mut Ctx) -> Outcome {
    use crate::Clipboard;
    match (c.edit.focus.scope(), &c.edit.clipboard) {
        (Scope::Arrange, Clipboard::Clips(_)) => super::clip::paste_clipboard(c),
        (Scope::Piano, Clipboard::Notes(_)) => super::note::paste_clipboard(c),
        (Scope::Arrange, Clipboard::Points(_)) => super::automation::paste_clipboard(c),
        (Scope::Arrange | Scope::Mixer, Clipboard::Tracks(_)) => super::track::paste_clipboard(c),
        (_, Clipboard::Empty) => Outcome::refused("the clipboard is empty"),
        _ => Outcome::refused("the focused editor cannot paste this clipboard"),
    }
}

/// `n` copies of the selected clips or notes, end to end after it, in one
/// undo step; the last copy is what is held after. Notes grow their clip to
/// hold them, as a duplicate does.
fn repeat(c: &mut Ctx) -> Outcome {
    use crate::ops::{clips, notes};
    let n = c.number().unwrap_or(1.0).round();
    if !(1.0..=256.0).contains(&n) {
        return Outcome::refused("from 1 to 256 copies");
    }
    let n = n as i64;
    let mut cmds = Vec::new();
    let mut selection = c.edit.selection.clone();
    match what(c) {
        What::Clips => {
            let sel = super::clips(c);
            let span = clips::span(&sel);
            selection = Selection::new();
            for k in 1..=n {
                let (batch, created) = clips::duplicate(c.doc, &sel, span * k, c.ids);
                cmds.extend(batch);
                if k == n {
                    for (r, id) in sel.iter().zip(&created) {
                        selection.add_clip(r.track, *id);
                    }
                }
            }
        }
        What::Notes => {
            let groups = super::notes(c);
            let span = notes::span(&groups);
            selection.clear_notes();
            for k in 1..=n {
                let (batch, fresh) = notes::duplicate(&groups, span * k, c.ids);
                cmds.extend(batch);
                if k == n {
                    for (clip, id) in fresh {
                        selection.add_note(clip, id);
                    }
                }
            }
            for g in &groups {
                cmds.extend(notes::grow(c.doc, g.track, g.clip, g.last() + span * n));
            }
        }
        _ => return Outcome::refused("select clips or notes to repeat"),
    }
    match cmds.is_empty() {
        true => Outcome::refused("nothing to repeat"),
        false => Outcome::selecting(cmds, selection).saying(format!("Repeated {}", many(n, "time"))),
    }
}

/// Put whole bars into the song, or take them out, from the bar line at or
/// before the playhead — see [`crate::ops::time`].
fn bars(c: &mut Ctx, insert: bool) -> Outcome {
    let n = c.number().unwrap_or(1.0).round();
    if !(1.0..=999.0).contains(&n) {
        return Outcome::refused("a number of bars from 1 to 999");
    }
    let n = n as u32;
    let tempo = &c.doc.tempo;
    let bar = tempo.bar_beat_at(c.playhead()).bar;
    let at = tempo.start_of_bar(bar);
    let len = match insert {
        // In the meter at the cut: the new bars are that meter's.
        true => tempo.ticks_per_bar(at) * i64::from(n),
        false => tempo.start_of_bar(bar + n) - at,
    };
    let rate = c.sample_rate;
    let samples = |t: MusicalTime| tempo.ticks_to_samples(t, rate);
    let cmds = match insert {
        true => crate::ops::time::insert(c.doc, at, len, c.ids, samples),
        false => crate::ops::time::delete(c.doc, at, len, c.ids, samples),
    };
    let plural = if n == 1 { "" } else { "s" };
    let what = match insert {
        true => format!("Inserted {n} bar{plural} at bar {bar}"),
        false => format!("Deleted {n} bar{plural} from bar {bar}"),
    };
    match cmds.is_empty() {
        true => Outcome::refused("there is nothing there to move"),
        false => Outcome::commands(cmds).saying(what),
    }
}

/// The stretch of the song a verb about time means: the one selected, or else
/// the loop.
pub fn stretch(c: &Ctx) -> Option<(MusicalTime, MusicalTime)> {
    c.edit.selection.span().or(c.doc.loop_region)
}

/// A stretch in words: "bar 5 to bar 9", and the beat where it is not on a
/// bar line.
pub fn in_words(tempo: &applause_time::TempoMap, (from, to): (MusicalTime, MusicalTime)) -> String {
    format!("{} to {}", place(tempo, from), place(tempo, to))
}

/// One place in the song in words: "bar 5", "bar 5 beat 3", and with a plus
/// where it is between two beats.
pub fn place(tempo: &applause_time::TempoMap, at: MusicalTime) -> String {
    let b = tempo.bar_beat_at(at);
    match (b.beat, b.tick) {
        (1, 0) => format!("bar {}", b.bar),
        (beat, 0) => format!("bar {} beat {beat}", b.bar),
        (beat, _) => format!("bar {} beat {beat}+", b.bar),
    }
}

/// How long `len` is from `at`, in that bar's bars and beats: "2 bars",
/// "1 bar 2.5 beats".
pub fn length(tempo: &applause_time::TempoMap, at: MusicalTime, len: MusicalTime) -> String {
    let bar = tempo.ticks_per_bar(at).0.max(1);
    let beat = MusicalTime::note(tempo.time_sig_at_tick(at).1 as u32)
        .0
        .max(1);
    let (bars, rest) = (len.0 / bar, len.0 % bar);
    let beats = (rest as f64 / beat as f64 * 100.0).round() / 100.0;
    let many = |n: f64, what: &str| match n == 1.0 {
        true => format!("1 {what}"),
        false => format!("{n} {what}s"),
    };
    match (bars, beats) {
        (0, _) => many(beats, "beat"),
        (_, 0.0) => many(bars as f64, "bar"),
        _ => format!("{} {}", many(bars as f64, "bar"), many(beats, "beat")),
    }
}

/// Cut the selected tracks' clips at the two ends of the selected stretch —
/// every track's, when none is selected — and leave the pieces inside it
/// selected: the stretch as clips, to move, copy or delete.
fn split_at_ends(c: &mut Ctx) -> Outcome {
    let Some(span) = c.edit.selection.span() else {
        return Outcome::refused("drag over the tracks to select a stretch of time first");
    };
    let mut tracks: Vec<_> = c.edit.selection.tracks().sorted().collect();
    if tracks.is_empty() {
        tracks = c.doc.tracks.iter().map(|t| t.id).collect();
    }
    let rate = c.sample_rate;
    let tempo = &c.doc.tempo;
    let (cmds, inside) = crate::ops::time::split_span(c.doc, &tracks, span, c.ids, |t| {
        tempo.ticks_to_samples(t, rate)
    });
    if inside.is_empty() && cmds.is_empty() {
        return Outcome::refused("there are no clips in the selected time");
    }
    let mut selection = Selection::new();
    for t in &tracks {
        selection.add_track(*t);
    }
    for (track, clip) in &inside {
        selection.add_clip(*track, *clip);
    }
    selection.set_span(Some(span));
    let n = inside.len();
    let plural = if n == 1 { "" } else { "s" };
    Outcome::selecting(cmds, selection)
        .saying(format!("{n} clip{plural} in {}", in_words(tempo, span)))
}

/// Play the stretch twice: everything after it moves on by its length, on
/// every track, and what is in it is there again. The second time is what is
/// then selected, so the verb again is a third time.
fn repeat_time(c: &mut Ctx) -> Outcome {
    let Some((from, to)) = stretch(c) else {
        return Outcome::refused("select a stretch of time, or set the loop, first");
    };
    let rate = c.sample_rate;
    let tempo = &c.doc.tempo;
    let len = to - from;
    let (cmds, made) =
        crate::ops::time::repeat(c.doc, from, len, c.ids, |t| tempo.ticks_to_samples(t, rate));
    if cmds.is_empty() {
        return Outcome::refused("there is nothing there to repeat");
    }
    // On the tracks that were selected, or on all of them when none was.
    let chosen = c.edit.selection.tracks();
    let mut selection = Selection::new();
    for t in chosen.sorted() {
        selection.add_track(t);
    }
    for (track, clip) in &made {
        if chosen.is_empty() || chosen.contains(*track) {
            selection.add_clip(*track, *clip);
        }
    }
    selection.set_span(Some((to, to + len)));
    Outcome::selecting(cmds, selection).saying(format!("Repeated {}", in_words(tempo, (from, to))))
}

/// Put silence the length of the stretch in where it begins, or take the
/// stretch out of the song — see [`crate::ops::time`].
fn time(c: &mut Ctx, insert: bool) -> Outcome {
    let Some((from, to)) = stretch(c) else {
        return Outcome::refused("select a stretch of time, or set the loop, first");
    };
    let rate = c.sample_rate;
    let tempo = &c.doc.tempo;
    let samples = |t: MusicalTime| tempo.ticks_to_samples(t, rate);
    let len = to - from;
    let cmds = match insert {
        true => crate::ops::time::insert(c.doc, from, len, c.ids, samples),
        false => crate::ops::time::delete(c.doc, from, len, c.ids, samples),
    };
    if cmds.is_empty() {
        return Outcome::refused("there is nothing there to move");
    }
    let mut selection = c.edit.selection.clone();
    // The silence is where the stretch was; a stretch taken out is nowhere.
    selection.set_span(insert.then_some((from, to)));
    let what = match insert {
        true => format!("Inserted silence: {}", in_words(tempo, (from, to))),
        false => format!("Deleted {}", in_words(tempo, (from, to))),
    };
    Outcome::selecting(cmds, selection).saying(what)
}

/// A stretch of time is selected, and tracks with it.
fn has_time(c: &Ctx) -> bool {
    c.edit.selection.span().is_some() && !c.edit.selection.tracks().is_empty()
}

/// The time alone is selected, and no clip with it: it was drawn inside one.
fn only_time(c: &Ctx) -> bool {
    c.edit.focus.scope() == Scope::Arrange && has_time(c) && c.edit.selection.clips().is_empty() && what(c) == What::Nothing
}

/// What is in the selected stretch on the selected tracks, for a paste.
fn copy_time(c: &mut Ctx) -> Outcome {
    let Some(span) = c.edit.selection.span() else {
        return Outcome::refused("select a stretch of time first");
    };
    let rate = c.sample_rate;
    let tempo = &c.doc.tempo;
    let samples = |t: MusicalTime| tempo.ticks_to_samples(t, rate);
    let tracks: Vec<_> = c.edit.selection.tracks().sorted().collect();
    let copied = crate::ops::time::inside(c.doc, &tracks, span, c.ids, samples);
    if copied.is_empty() {
        return Outcome::refused("there is nothing there on those tracks");
    }
    let said = format!("Copied {}", in_words(tempo, span));
    Outcome::edit(Edit::Clipboard(crate::Clipboard::Clips(copied))).saying(said)
}

/// Take the selected stretch out of the selected tracks, and with `close` close up what
/// is after it there.
fn on_tracks(c: &mut Ctx, close: bool) -> Outcome {
    let Some(span) = c.edit.selection.span() else {
        return Outcome::refused("select a stretch of time first");
    };
    let rate = c.sample_rate;
    let tempo = &c.doc.tempo;
    let samples = |t: MusicalTime| tempo.ticks_to_samples(t, rate);
    let tracks: Vec<_> = c.edit.selection.tracks().sorted().collect();
    let cmds = crate::ops::time::take_out(c.doc, &tracks, &[span], close, c.ids, samples);
    if cmds.is_empty() {
        return Outcome::refused("there is nothing there on those tracks");
    }
    let mut selection = c.edit.selection.clone();
    if close {
        selection.set_span(None);
    }
    let what = if close { "Deleted" } else { "Cleared" };
    let said = format!("{what} {} on {}", in_words(tempo, span), many(tracks.len(), "track"));
    Outcome::selecting(cmds, selection).saying(said)
}

/// Every clip that starts at or after `from` on the selected tracks — or on
/// every track, when none is selected. The tracks stay selected, so a second
/// verb aimed at them still is.
fn select_clips(c: &mut Ctx, from: MusicalTime) -> Outcome {
    let chosen: Vec<_> = c.edit.selection.tracks().sorted().collect();
    let mut s = Selection::new();
    for t in &c.doc.tracks {
        if !chosen.is_empty() && !chosen.contains(&t.id) {
            continue;
        }
        let starts = t
            .clips
            .iter()
            .map(|x| (x.id, x.start))
            .chain(t.audio_clips.iter().map(|x| (x.id, x.start)));
        for (id, start) in starts {
            if start >= from {
                s.add_clip(t.id, id);
            }
        }
        if chosen.contains(&t.id) {
            s.add_track(t.id);
        }
    }
    let n = s.clips().len();
    Outcome::edit(Edit::Selection(s)).saying(format!("Selected {}", many(n, "clip")))
}

fn select_all(c: &mut Ctx) -> Outcome {
    let selection = match c.edit.focus.scope() {
        Scope::Piano => match (super::drums::several(c), c.edit.focus.piano()) {
            (Some(kit), _) => super::drums::all_hits(c, &kit),
            (None, Some(t)) => super::note::all_in_clip(c, t.track, t.clip),
            (None, None) => return Outcome::refused("no clip open"),
        },
        Scope::Mixer => {
            let mut s = c.edit.selection.clone();
            for t in &c.doc.tracks {
                s.add_track(t.id);
            }
            s
        }
        // In the arrangement "all" means every clip on every track — and the
        // tracks come with them, because selecting a clip selects its track.
        _ => {
            let mut s = Selection::new();
            for t in &c.doc.tracks {
                for clip in &t.clips {
                    s.add_clip(t.id, clip.id);
                }
                for clip in &t.audio_clips {
                    s.add_clip(t.id, clip.id);
                }
                for lane in &t.lanes {
                    for clip in &lane.clips {
                        s.add_clip(t.id, clip.id);
                    }
                }
            }
            s
        }
    };
    // In the arrangement the ruler is part of "all", so the markers come too.
    let selection = match c.edit.focus.scope() {
        Scope::Arrange => {
            let mut s = selection;
            for m in &c.doc.markers {
                s.add_marker(m.id);
            }
            s
        }
        _ => selection,
    };
    match selection == c.edit.selection {
        true => Outcome::nothing(),
        false => Outcome::edit(Edit::Selection(selection)),
    }
}
