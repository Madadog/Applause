//! **`note.*`, the chords and the choosing** — what is done to the chords
//! among the selected notes, and the verbs that select notes by a rule.
//!
//! Both are filed under their own menus inside Notes, so that menu stays
//! short enough to read.

use applause_model::command::Category;
use applause_model::ids::{ClipId, NoteId};
use applause_model::note::Note;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Registry};
use crate::ops::chords::{self, Arp, Order};
use crate::ops::notes::{self, Group};
use crate::ops::tonal::{Ground, Voicing};

/// As in [`super::note`]: nothing these make is shorter than a thirty-second.
const MIN_LEN: MusicalTime = MusicalTime(applause_time::PPQN / 8);

pub fn install(r: &mut Registry) {
    let n = Category::Note;
    r.extend([
        Action::new(
            "note.name-chord",
            "Name the Chord",
            n,
            |c| match chord_name(c) {
                // The selection as it is: saying something is not doing nothing.
                Some(name) => Outcome::edit(Edit::Selection(c.edit.selection.clone())).saying(name),
                None => Outcome::refused("these notes are not one chord there is a name for"),
            },
        )
        .when(|c| chord_name(c).is_some()),
        Action::new("note.invert-up", "Turn Chords Over, Upwards", n, |c| {
            changed(
                chords::invert(&notes(c), true),
                "there is no chord selected",
            )
        })
        .when(has_chord),
        Action::new("note.invert-down", "Turn Chords Over, Downwards", n, |c| {
            changed(
                chords::invert(&notes(c), false),
                "there is no chord selected",
            )
        })
        .when(has_chord),
        Action::new("note.voice-close", "Voice Chords Close", n, |c| {
            changed(
                chords::revoice(&notes(c), Voicing::Close),
                "they are close already",
            )
        })
        .when(|c| !chords::revoice(&notes(c), Voicing::Close).is_empty()),
        Action::new("note.voice-open", "Voice Chords Open", n, |c| {
            changed(
                chords::revoice(&notes(c), Voicing::Open),
                "they are open already",
            )
        })
        .when(|c| !chords::revoice(&notes(c), Voicing::Open).is_empty()),
        Action::new("note.voice-drop2", "Voice Chords Drop 2", n, |c| {
            changed(
                chords::revoice(&notes(c), Voicing::Drop2),
                "they are voiced so already",
            )
        })
        .when(|c| !chords::revoice(&notes(c), Voicing::Drop2).is_empty()),
        Action::new("note.strum", "Strum Chords…", n, |c| match c.number() {
            Some(t) => changed(
                chords::strum(&notes(c), MusicalTime(t as i64), MIN_LEN),
                "there is no chord selected",
            ),
            None => Outcome::refused("no amount given"),
        })
        .when(has_chord)
        .asking(ActionParam::Number {
            prompt: "Ticks from each note to the next (negative strums downwards, 0 squares up)",
            default: Some(|_| 60.0),
        }),
        // **compound** — a rate and an order, as `note.humanize` is two amounts.
        Action::new("note.arpeggiate", "Arpeggiate Chords…", n, arpeggiate)
            .when(has_chord)
            .asking(ActionParam::Text {
                prompt: "Note value, order (up, down, updown, downup, pedal, random), octaves",
                default: Some(|_| "16, up, 1".into()),
            }),
        // -- by hand, from the keyboard ------------------------------------
        Action::new("note.louder", "Make Notes Louder", n, |c| {
            louder(c, 8.0 / 127.0)
        })
        .when(has_notes),
        Action::new("note.softer", "Make Notes Softer", n, |c| {
            louder(c, -8.0 / 127.0)
        })
        .when(has_notes),
        Action::new(
            "note.nudge-left-fine",
            "Nudge Notes Left, off the Grid",
            n,
            |c| Outcome::commands(notes::nudge(&notes(c), MusicalTime::ZERO - fine(c))),
        )
        .when(has_notes),
        Action::new(
            "note.nudge-right-fine",
            "Nudge Notes Right, off the Grid",
            n,
            |c| Outcome::commands(notes::nudge(&notes(c), fine(c))),
        )
        .when(has_notes),
        Action::new("note.divide", "Divide Notes into…", n, |c| {
            let parts = c.number().map_or(2, |n| n as i64).clamp(1, 64) as u32;
            divide(c, parts)
        })
        .when(|c| divides(c, 2))
        .asking(ActionParam::Number {
            prompt: "How many",
            default: Some(|_| 2.0),
        }),
        // The three a ratchet is usually made of, a key each.
        Action::new("note.divide-2", "Divide Notes in Two", n, |c| divide(c, 2))
            .when(|c| divides(c, 2)),
        Action::new("note.divide-3", "Divide Notes in Three", n, |c| divide(c, 3))
            .when(|c| divides(c, 3)),
        Action::new("note.divide-4", "Divide Notes in Four", n, |c| divide(c, 4))
            .when(|c| divides(c, 4)),
        // -- choosing ----------------------------------------------------
        Action::new(
            "note.select-top-line",
            "Select the Top Note of Each Chord",
            n,
            |c| pick_ids(c, |g| chords::line(std::slice::from_ref(g), true)),
        )
        .when(can_pick),
        Action::new(
            "note.select-bottom-line",
            "Select the Bottom Note of Each Chord",
            n,
            |c| pick_ids(c, |g| chords::line(std::slice::from_ref(g), false)),
        )
        .when(can_pick),
        Action::new(
            "note.select-same-note",
            "Select the Same Note in Every Octave",
            n,
            |c| {
                let held = notes(c);
                let classes = |clip: ClipId| -> Vec<u8> {
                    held.iter()
                        .filter(|g| g.clip == clip)
                        .flat_map(|g| g.notes.iter().map(|n| n.pitch % 12))
                        .collect()
                };
                let mut selection = c.edit.selection.clone();
                for g in &held {
                    let want = classes(g.clip);
                    let Some(all) = notes::all_in(c.doc, g.track, g.clip) else {
                        continue;
                    };
                    for n in all.notes.iter().filter(|n| want.contains(&(n.pitch % 12))) {
                        selection.add_note(g.clip, n.id);
                    }
                }
                said(selection)
            },
        )
        .when(has_notes),
        Action::new("note.select-on-beat", "Select Notes on the Beat", n, |c| {
            on_beat(c, true)
        })
        .when(can_pick),
        Action::new(
            "note.select-off-beat",
            "Select Notes off the Beat",
            n,
            |c| on_beat(c, false),
        )
        .when(can_pick),
        Action::new("note.select-every", "Select Every Nth Note…", n, |c| {
            let nth = c.number().map_or(2, |n| n as i64).clamp(1, 1 << 20) as usize;
            pick_ids(c, |g| {
                // Chords count as one: every other chord, not every other
                // finger.
                let chords = chords::chords(g).into_iter().step_by(nth);
                chords.flatten().map(|i| (g.clip, g.notes[i].id)).collect()
            })
        })
        .when(can_pick)
        .asking(ActionParam::Number {
            prompt: "Keep one in every",
            default: Some(|_| 2.0),
        }),
        Action::new(
            "note.select-louder",
            "Select Notes Louder Than…",
            n,
            |c| {
                let Some(v) = c.number() else {
                    return Outcome::refused("no velocity given");
                };
                pick(c, |_, n| n.velocity as f64 * 127.0 >= v)
            },
        )
        .when(can_pick)
        .asking(ActionParam::Number {
            prompt: "Velocity, 1 to 127",
            default: Some(|_| 100.0),
        }),
        Action::new(
            "note.select-quieter",
            "Select Notes Quieter Than…",
            n,
            |c| {
                let Some(v) = c.number() else {
                    return Outcome::refused("no velocity given");
                };
                pick(c, |_, n| (n.velocity as f64 * 127.0) < v)
            },
        )
        .when(can_pick)
        .asking(ActionParam::Number {
            prompt: "Velocity, 1 to 127",
            default: Some(|_| 64.0),
        }),
        Action::new(
            "note.select-shorter",
            "Select Notes Shorter Than…",
            n,
            |c| {
                let Some(beats) = c.number() else {
                    return Outcome::refused("no length given");
                };
                let len = MusicalTime::from_beats(beats);
                pick(c, |_, n| n.len < len)
            },
        )
        .when(can_pick)
        .asking(ActionParam::Number {
            prompt: "Beats",
            default: Some(|_| 0.25),
        }),
        Action::new(
            "note.select-longer",
            "Select Notes Longer Than…",
            n,
            |c| {
                let Some(beats) = c.number() else {
                    return Outcome::refused("no length given");
                };
                let len = MusicalTime::from_beats(beats);
                pick(c, |_, n| n.len > len)
            },
        )
        .when(can_pick)
        .asking(ActionParam::Number {
            prompt: "Beats",
            default: Some(|_| 1.0),
        }),
        Action::new(
            "note.select-out-of-key",
            "Select Notes out of the Key",
            n,
            |c| {
                let ground = Ground {
                    scale: c.prefs.scale,
                    heard: Some(&c.edit.heard),
                };
                let starts: Vec<(ClipId, MusicalTime)> = pool(c)
                    .iter()
                    .map(|g| {
                        let at = crate::ops::clips::find(c.doc, g.clip);
                        (g.clip, at.map_or(MusicalTime::ZERO, |r| r.start))
                    })
                    .collect();
                pick(c, |g, n| {
                    let start = starts.iter().find(|(c, _)| *c == g.clip);
                    let at = start.map_or(MusicalTime::ZERO, |(_, s)| *s) + n.start;
                    ground.key(at).is_some_and(|k| !k.has(n.pitch))
                })
            },
        )
        .when(can_pick),
        Action::new("note.select-inverse", "Select the Other Notes", n, |c| {
            let mut selection = c.edit.selection.clone();
            selection.clear_notes();
            for g in &clips_in_play(c) {
                let held = c.edit.selection.notes(g.clip);
                for n in &g.notes {
                    if !held.is_some_and(|h| h.contains(n.id)) {
                        selection.add_note(g.clip, n.id);
                    }
                }
            }
            said(selection)
        })
        .when(can_pick),
        Action::new("note.select-next", "Select the Next Note", n, |c| {
            walk(c, 1)
        })
        .when(can_pick),
        Action::new("note.select-previous", "Select the Previous Note", n, |c| {
            walk(c, -1)
        })
        .when(can_pick),
    ]);
}

/// Whether any selected note is long enough to be cut in `parts`.
fn divides(c: &Ctx, parts: i64) -> bool {
    let groups = notes(c);
    let mut all = groups.iter().flat_map(|g| &g.notes);
    all.any(|n| n.len.0 >= parts.min(2) * MIN_LEN.0)
}

fn divide(c: &mut Ctx, parts: u32) -> Outcome {
    let (cmds, fresh) = notes::divide(&notes(c), parts, MIN_LEN, c.ids);
    if cmds.is_empty() {
        return Outcome::refused("they are too short to divide");
    }
    // Every piece held, to be divided again or shaped.
    let mut selection = c.edit.selection.clone();
    for (clip, id) in fresh {
        selection.add_note(clip, id);
    }
    Outcome::selecting(cmds, selection)
}

/// What the selected notes make, spelt as the key where they are spells it.
fn chord_name(c: &Ctx) -> Option<String> {
    let ground = Ground {
        scale: None,
        heard: Some(&c.edit.heard),
    };
    let groups = notes(c);
    let g = groups.first()?;
    let at = crate::ops::clips::find(c.doc, g.clip).map_or(MusicalTime::ZERO, |r| r.start);
    let first = g.notes.iter().map(|n| n.start).min()?;
    chords::name(&groups, ground.key_at(at + first))
}

/// A nudge that is not the grid's: an eighth of a step, and never less than
/// a tick nor more than a sixty-fourth, so it is a push and not a move.
fn fine(c: &Ctx) -> MusicalTime {
    MusicalTime((c.step().0 / 8).clamp(1, applause_time::PPQN / 16))
}

/// Every selected note louder by `by`, each from where it is, so a shaped
/// phrase keeps its shape. Nothing is pushed to silence: a note at no
/// velocity is a note that does not sound.
fn louder(c: &Ctx, by: f32) -> Outcome {
    let mut cmds = Vec::new();
    for g in &notes(c) {
        for n in &g.notes {
            let v = (n.velocity + by).clamp(1.0 / 127.0, 1.0);
            if v != n.velocity {
                let one = Group {
                    track: g.track,
                    clip: g.clip,
                    start: g.start,
                    notes: vec![n.clone()],
                };
                cmds.extend(notes::set_velocity(std::slice::from_ref(&one), v));
            }
        }
    }
    changed(cmds, "they are as far as they go")
}

/// Whether any of the selected notes are struck together.
fn has_chord(c: &Ctx) -> bool {
    let groups = notes(c);
    groups
        .iter()
        .any(|g| chords::chords(g).iter().any(|c| c.len() >= 2))
}

/// A rule nothing fits leaves what was selected as it was, and says so.
fn none_like_that(c: &Ctx) -> Outcome {
    Outcome::edit(Edit::Selection(c.edit.selection.clone())).saying("no note is like that")
}

fn changed(cmds: Vec<applause_model::document::Command>, why: &str) -> Outcome {
    match cmds.is_empty() {
        true => Outcome::refused(why),
        false => Outcome::commands(cmds),
    }
}

fn said(selection: crate::Selection) -> Outcome {
    let n = selection.note_count();
    Outcome::edit(Edit::Selection(selection)).saying(format!("Selected {n} note(s)"))
}

fn arpeggiate(c: &mut Ctx) -> Outcome {
    let text = c.text().unwrap_or("16, up, 1").to_owned();
    let mut fields = text.split(',').map(str::trim);
    let rate = match fields.next().map(str::parse::<u32>) {
        Some(Ok(d)) if (1..=128).contains(&d) => MusicalTime(4 * applause_time::PPQN / d as i64),
        _ => return Outcome::refused("a note value first: 8 for eighths, 16 for sixteenths"),
    };
    let order = match fields.next().unwrap_or("up").to_lowercase().as_str() {
        "" | "up" => Order::Up,
        "down" => Order::Down,
        "updown" | "up down" => Order::UpDown,
        "downup" | "down up" => Order::DownUp,
        "pedal" => Order::Pedal,
        "random" => Order::Random,
        other => return Outcome::refused(format!("no order is called \"{other}\"")),
    };
    let octaves = fields
        .next()
        .and_then(|o| o.parse::<u8>().ok())
        .unwrap_or(1);
    let arp = Arp {
        order,
        rate,
        octaves,
        seed: c.entropy,
        ..Arp::default()
    };
    let groups = notes(c);
    let (cmds, fresh) = chords::arpeggiate(&groups, arp, MIN_LEN, c.ids);
    if cmds.is_empty() {
        return Outcome::refused("nothing selected is held long enough to break up");
    }
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    for (clip, id) in fresh {
        selection.add_note(clip, id);
    }
    Outcome::selecting(cmds, selection)
}

/// Every note of the clips a choosing verb looks in: those with a note
/// selected, or else the one the roll in focus shows.
fn clips_in_play(c: &Ctx) -> Vec<Group> {
    let held = notes(c);
    if !held.is_empty() {
        return held
            .iter()
            .filter_map(|g| notes::all_in(c.doc, g.track, g.clip))
            .collect();
    }
    (c.edit.focus.piano())
        .and_then(|t| notes::all_in(c.doc, t.track, t.clip))
        .into_iter()
        .collect()
}

/// What a rule chooses *from*: the selected notes when there are several,
/// since a rule then narrows them, and every note of the clip otherwise.
fn pool(c: &Ctx) -> Vec<Group> {
    match c.edit.selection.note_count() >= 2 {
        true => notes(c),
        false => clips_in_play(c),
    }
}

fn can_pick(c: &Ctx) -> bool {
    clips_in_play(c).iter().any(|g| !g.notes.is_empty())
}

/// Select the notes of the pool a rule keeps.
fn pick(c: &Ctx, keep: impl Fn(&Group, &Note) -> bool) -> Outcome {
    pick_ids(c, |g| {
        let kept = g.notes.iter().filter(|n| keep(g, n));
        kept.map(|n| (g.clip, n.id)).collect()
    })
}

fn pick_ids(c: &Ctx, of: impl Fn(&Group) -> Vec<(ClipId, NoteId)>) -> Outcome {
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    for g in &pool(c) {
        for (clip, id) in of(g) {
            selection.add_note(clip, id);
        }
    }
    match selection.note_count() {
        0 => none_like_that(c),
        _ => said(selection),
    }
}

fn on_beat(c: &Ctx, on: bool) -> Outcome {
    let pool = pool(c);
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    for g in &pool {
        let at = crate::ops::clips::find(c.doc, g.clip).map_or(MusicalTime::ZERO, |r| r.start);
        for n in &g.notes {
            // The meter's own beat: an eighth in 6/8.
            let is = c.doc.tempo.bar_beat_at(at + n.start).tick == 0;
            if is == on {
                selection.add_note(g.clip, n.id);
            }
        }
    }
    match selection.note_count() {
        0 => none_like_that(c),
        _ => said(selection),
    }
}

/// Move the selection one note on, or back: from the last note selected (the
/// first, going back), in time and then pitch. With none selected, the first
/// note at or after the playhead.
fn walk(c: &Ctx, by: i32) -> Outcome {
    let Some(all) = clips_in_play(c).into_iter().find(|g| !g.notes.is_empty()) else {
        return Outcome::refused("there are no notes here");
    };
    let mut order: Vec<&Note> = all.notes.iter().collect();
    order.sort_by_key(|n| (n.start, n.pitch, n.id));
    let held = c.edit.selection.notes(all.clip);
    let is_held = |n: &&Note| held.is_some_and(|h| h.contains(n.id));
    let from = match by > 0 {
        true => order.iter().rposition(is_held),
        false => order.iter().position(is_held),
    };
    let to = match from {
        Some(i) => i as i64 + by as i64,
        None => {
            let start = crate::ops::clips::find(c.doc, all.clip);
            let at = c.playhead() - start.map_or(MusicalTime::ZERO, |r| r.start);
            let first = order.iter().position(|n| n.start >= at);
            first.unwrap_or(order.len() - 1) as i64
        }
    };
    let Some(n) = usize::try_from(to).ok().and_then(|i| order.get(i)) else {
        let stay = Edit::Selection(c.edit.selection.clone());
        return Outcome::edit(stay).saying("there is no note further that way");
    };
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    selection.add_note(all.clip, n.id);
    let name = notes::pitch_name(n.pitch);
    Outcome::edit(Edit::Selection(selection)).saying(name)
}
