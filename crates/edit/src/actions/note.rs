//! **`note.*`** — named for the thing, not the window.
//!
//! The piano roll is a *surface*; notes are the thing. Every one of these works
//! on whatever notes are selected, regardless of which surface you are looking
//! at.
//!
//! A selection spans clips; each op transforms each clip's notes **within that
//! clip**, because a note's position is clip-local and no command can move one
//! across a boundary. See [`ops::notes`].

use crate::many;
use applause_model::command::Category;
use applause_model::note::{Expression, Note, CHANNELS};
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Registry, Value};
use crate::clipboard::Clipboard;
use crate::focus::Focus;
use crate::ops::{bends, loud, notes, tuned};
use applause_music::notation::dynamics::Level;
use crate::snap::SHORTEST;
use crate::Selection;

/// What the arrow keys leave of a note they shorten: a step of the grid, but no
/// more than a thirty-second, so that a beat taken off a beat leaves a short
/// note and not a sliver.
fn least(c: &Ctx) -> MusicalTime {
    let most = MusicalTime::note(32);
    c.note_step().clamp(SHORTEST, most)
}

pub fn install(r: &mut Registry) {
    let n = Category::Note;
    r.extend([
        Action::new(
            "note.split-at-playhead",
            "Split Notes at Playhead",
            n,
            |c| {
                let groups = notes(c);
                // Worked out before the allocator is borrowed for the new notes.
                let cuts: Vec<_> = groups.iter().map(|g| (g.clip, local(c, g))).collect();
                let at = |g: &notes::Group| {
                    cuts.iter()
                        .find(|(clip, _)| *clip == g.clip)
                        .map_or(MusicalTime::ZERO, |(_, at)| *at)
                };
                let (cmds, fresh) = notes::split_at(&groups, at, c.ids);
                if cmds.is_empty() {
                    return Outcome::refused("the playhead is not inside a selected note");
                }
                // Both halves held, as a clip split holds both.
                let mut selection = c.edit.selection.clone();
                for (clip, id) in fresh {
                    selection.add_note(clip, id);
                }
                Outcome::selecting(cmds, selection)
            },
        )
        .needs(|c| {
            notes(c).iter().any(|g| {
                let at = local(c, g);
                g.notes.iter().any(|n| n.start < at && at < n.start + n.len)
            })
        }, "Put the playhead over a selected note first"),
        Action::new(
            "note.select-same-pitch",
            "Select Notes of the Same Pitch",
            n,
            select_same_pitch,
        )
        .needs(has_notes, "Select some notes first"),
        Action::new("note.quantize", "Quantize Notes", n, |c| {
            Outcome::commands(notes::quantize(c.doc, &notes_or_all(c), c.edit.notes.grid, false))
        })
        .needs(has_notes_or_clip, "Select some notes, or a clip of them, first"),
        Action::new(
            "note.quantize-lengths",
            "Quantize Notes and Lengths",
            n,
            |c| Outcome::commands(notes::quantize(c.doc, &notes_or_all(c), c.edit.notes.grid, true)),
        )
        .needs(has_notes_or_clip, "Select some notes, or a clip of them, first"),
        Action::new("note.transpose", "Transpose…", n, |c| match c.number() {
            Some(s) => Outcome::commands(notes::transpose(&notes_or_all(c), s as i32)),
            None => Outcome::refused("no interval given"),
        })
        .needs(has_notes_or_clip, "Select some notes, or a clip of them, first")
        .asking(ActionParam::Number {
            prompt: "Semitones",
            default: Some(|_| 0.0),
        }),
        Action::new(
            "note.select-same-channel",
            "Select Notes on the Same MIDI Channel",
            n,
            |c| {
                let on = |n: &Note| n.expression.channel;
                select_alike(c, |n, held| held.iter().any(|h| on(h) == on(n)))
            },
        )
        .needs(has_notes, "Select some notes first"),
        Action::new("note.select-channel", "Select Notes on MIDI Channel…", n, |c| {
            let Some(channel) = asked_channel(c) else {
                return Outcome::refused("MIDI channels are 1 to 16");
            };
            let Focus::Piano(at) = c.edit.focus else {
                return Outcome::refused("no piano roll is open");
            };
            // Of all the roll has, those.
            let mut selection = all_in_clip(c, at.track, at.clip);
            for g in notes::of(c.doc, &selection) {
                for n in g.notes.iter().filter(|n| n.expression.channel != channel) {
                    selection.toggle_note(g.clip, n.id);
                }
            }
            let n = selection.note_count();
            Outcome::edit(Edit::Selection(selection)).saying(format!("Selected {}", many(n, "note")))
        })
        .needs(|c| matches!(c.edit.focus, Focus::Piano(_)), "Click in a piano roll first")
        .asking(CHANNEL),
        Action::new("note.set-channel", "Put Notes on MIDI Channel…", n, |c| {
            let Some(channel) = asked_channel(c) else {
                return Outcome::refused("MIDI channels are 1 to 16");
            };
            let cmds: Vec<_> = (notes(c).iter())
                .flat_map(|g| {
                    g.notes.iter().flat_map(|n| {
                        let to = Expression {
                            channel,
                            ..n.expression.clone()
                        };
                        notes::express(g, n, &to)
                    })
                })
                .collect();
            let said = match cmds.len() {
                0 => format!("The notes are on MIDI channel {} already", channel + 1),
                1 => format!("1 note put on MIDI channel {}", channel + 1),
                n => format!("{n} notes put on MIDI channel {}", channel + 1),
            };
            Outcome::commands(cmds).saying(said)
        })
        .needs(has_notes, "Select some notes first")
        .asking(CHANNEL),
        Action::new("note.toggle-mute", "Mute / Unmute Notes", n, |c| {
            let groups = notes(c);
            // All of them the same way: silent unless every one already is.
            let muted = !groups.iter().flat_map(|g| &g.notes).all(|n| n.expression.muted);
            let cmds: Vec<_> = (groups.iter())
                .flat_map(|g| g.notes.iter().map(move |n| (g, n)))
                .filter(|(_, n)| n.expression.muted != muted)
                .map(|(g, n)| {
                    applause_model::note::NoteCommand::SetMuted {
                        track: g.track,
                        clip: g.clip,
                        note: n.id,
                        muted,
                    }
                    .into()
                })
                .collect();
            let n = cmds.len();
            Outcome::commands(cmds).saying(match (muted, n) {
                (true, 1) => "1 note muted: written, and not played".to_string(),
                (true, n) => format!("{n} notes muted: written, and not played"),
                (false, 1) => "1 note plays again".to_string(),
                (false, n) => format!("{n} notes play again"),
            })
        })
        .needs(has_notes, "Select some notes first")
        .switch(|c| {
            let groups = notes(c);
            let mut all = groups.iter().flat_map(|g| &g.notes).peekable();
            all.peek().is_some() && all.all(|n| n.expression.muted)
        }),
        Action::new("note.transpose-octave-up", "Transpose Octave Up", n, |c| {
            Outcome::commands(notes::transpose_each(&notes_or_all(c), |g| tuned::octave(c.doc, g)))
        })
        .needs(has_notes_or_clip, "Select some notes, or a clip of them, first"),
        Action::new(
            "note.transpose-octave-down",
            "Transpose Octave Down",
            n,
            |c| Outcome::commands(notes::transpose_each(&notes_or_all(c), |g| -tuned::octave(c.doc, g))),
        )
        .needs(has_notes_or_clip, "Select some notes, or a clip of them, first"),
        Action::new("note.nudge-up", "Nudge Notes Up", n, |c| {
            super::drums::step_lanes(c, -1)
                .unwrap_or_else(|| Outcome::commands(notes::transpose(&notes(c), 1)))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.nudge-down", "Nudge Notes Down", n, |c| {
            super::drums::step_lanes(c, 1)
                .unwrap_or_else(|| Outcome::commands(notes::transpose(&notes(c), -1)))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.nudge-left", "Nudge Notes Left", n, |c| {
            Outcome::commands(notes::nudge(&notes(c), MusicalTime::ZERO - c.note_step()))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.nudge-right", "Nudge Notes Right", n, |c| {
            Outcome::commands(notes::nudge(&notes(c), c.note_step()))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.bar-left", "Move Notes a Bar Left", n, |c| {
            Outcome::commands(by_bar(c, false).unwrap_or_default())
        })
        .needs(|c| has_notes(c) && by_bar(c, false).is_some(), "Select notes that have a bar before them"),
        Action::new("note.bar-right", "Move Notes a Bar Right", n, |c| {
            Outcome::commands(by_bar(c, true).unwrap_or_default())
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.lengthen", "Lengthen Notes", n, |c| {
            Outcome::commands(notes::resize_by(&notes(c), c.note_step(), SHORTEST, false))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.shorten", "Shorten Notes", n, |c| {
            Outcome::commands(notes::resize_by(
                &notes(c),
                MusicalTime::ZERO - c.note_step(),
                least(c),
                false,
            ))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.set-velocity", "Set Velocity…", n, |c| {
            match c.number() {
                Some(v) => Outcome::commands(notes::set_velocity(&notes_or_all(c), v as f32)),
                None => Outcome::refused("no velocity given"),
            }
        })
        .needs(has_notes_or_clip, "Select some notes, or a clip of them, first")
        .asking(ActionParam::Number {
            prompt: "Velocity (0 … 1)",
            default: Some(|c| {
                notes_or_all(c)
                    .first()
                    .and_then(|g| g.notes.first())
                    .map_or(0.8, |n| n.velocity as f64)
            }),
        }),
        Action::new("note.reverse", "Retrograde", n, |c| {
            Outcome::commands(notes::reverse(&notes(c)))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.invert-pitch", "Invert Pitch", n, |c| {
            Outcome::commands(notes::invert_pitch(&notes(c)))
        })
        .needs(has_notes, "Select some notes first"),
        Action::new("note.legato", "Legato", n, |c| {
            Outcome::commands(notes::legato(&notes_or_all(c)))
        })
        // A chord by itself has no next note to reach.
        .needs(|c| !notes::legato(&notes_or_all(c)).is_empty(), "Select notes, or a clip of them, with a gap before the next"),
        Action::new("note.remove-overlaps", "Remove Overlaps", n, |c| {
            Outcome::commands(notes::remove_overlaps(&notes_or_all(c), SHORTEST))
        })
        .needs(
            |c| !notes::remove_overlaps(&notes_or_all(c), SHORTEST).is_empty(),
            "Select notes, or a clip of them, that lie over one another",
        ),
        Action::new("note.glue", "Glue Notes", n, |c| {
            Outcome::commands(notes::glue(&notes(c), c.note_step()))
        })
        .when(|c| !notes::glue(&notes(c), c.note_step()).is_empty())
        .or_say(|c| {
            Some(match c.edit.selection.note_count() {
                0 | 1 => "Select two or more notes of one pitch to glue them",
                _ => "No two of these notes are of one pitch and a grid step apart or less",
            })
        }),
        Action::new("note.phrase", "Play as One Phrase", n, phrase)
            .when(can_phrase)
            .or_say(|c| {
                Some(match c.edit.selection.note_count() {
                    0 | 1 => "Select two or more notes to play them as one phrase",
                    _ => "A phrase is notes of one clip: select two or more in the same clip",
                })
            })
            .switch(|c| one_phrase(&notes(c))),
        Action::new(
            "note.select-phrase",
            "Select the Whole Phrase",
            n,
            select_phrase,
        )
        .when(|c| notes(c).iter().flat_map(|g| &g.notes).any(|n| n.expression.phrase.is_some()))
        .or_say(|_| Some("None of the selected notes is in a phrase")),
        Action::new("note.clear-bends", "Clear Bends and Modulation", n, |c| {
            Outcome::commands(bends::clear(&notes(c)))
        })
        .when(|c| !bends::clear(&notes(c)).is_empty())
        .or_say(|c| {
            Some(match c.edit.selection.note_count() {
                0 => "Select the notes to take the bends and the modulation off",
                _ => "None of the selected notes has a bend or modulation of its own",
            })
        }),
        Action::new("note.stretch", "Stretch Notes…", n, |c| {
            let Some(factor) = c.number() else {
                return Outcome::refused("no factor given");
            };
            match (0.05..=20.0).contains(&factor) {
                true => Outcome::commands(notes::stretch(&notes(c), factor, SHORTEST)),
                false => Outcome::refused("a factor outside 0.05–20 is not a passage any more"),
            }
        })
        .needs(has_notes, "Select some notes first")
        .asking(ActionParam::Number {
            prompt: "Factor (2 = twice as long)",
            default: Some(|_| 2.0),
        }),
        // **compound** — a ramp is two ends, and one end is not a ramp.
        Action::new("note.velocity-ramp", "Velocity Ramp…", n, velocity_ramp)
            .needs(has_notes, "Select some notes first")
            .asking(ActionParam::Text {
                prompt: "From, to (0 … 1)",
                default: Some(|_| "0.4, 1".into()),
            }),
        // -- how loud, as a score has it ------------------------------------
        Action::new("note.level-ppp", "Dynamics: ppp", n, |c| Outcome::commands(loud::level(&notes(c), Level::Ppp)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.level-pp", "Dynamics: pp", n, |c| Outcome::commands(loud::level(&notes(c), Level::Pp)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.level-p", "Dynamics: p", n, |c| Outcome::commands(loud::level(&notes(c), Level::P)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.level-mp", "Dynamics: mp", n, |c| Outcome::commands(loud::level(&notes(c), Level::Mp)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.level-mf", "Dynamics: mf", n, |c| Outcome::commands(loud::level(&notes(c), Level::Mf)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.level-f", "Dynamics: f", n, |c| Outcome::commands(loud::level(&notes(c), Level::F)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.level-ff", "Dynamics: ff", n, |c| Outcome::commands(loud::level(&notes(c), Level::Ff)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.level-fff", "Dynamics: fff", n, |c| Outcome::commands(loud::level(&notes(c), Level::Fff)))
            .needs(has_notes, "Select some notes first"),
        Action::new("note.crescendo", "Crescendo", n, |c| Outcome::commands(loud::swell(&notes(c), true)))
            .needs(two_moments, "Select notes that are struck one after another first"),
        Action::new("note.diminuendo", "Diminuendo", n, |c| Outcome::commands(loud::swell(&notes(c), false)))
            .needs(two_moments, "Select notes that are struck one after another first"),
        Action::new("note.accent", "Accent", n, |c| Outcome::commands(loud::accent(c.doc, &notes(c))))
            .needs(has_notes, "Select some notes first"),
        // **compound** — timing and velocity are humanized by different amounts,
        // and one number for both is the setting nobody wants.
        Action::new("note.humanize", "Humanize…", n, humanize)
            .needs(has_notes_or_clip, "Select some notes, or a clip of them, first")
            .asking(ActionParam::Text {
                prompt: "Timing ticks, velocity amount",
                default: Some(|_| "40, 0.08".into()),
            }),
    ]);
}

// ---------------------------------------------------------------------------

/// Where a note paste lands: the focused piano roll's clip.
///
/// A selected MIDI clip is not enough. It may belong to the simultaneously
/// visible arrangement while the keyboard is aimed elsewhere.
fn target_clip(c: &Ctx) -> Option<(TrackId, applause_model::ids::ClipId)> {
    c.edit.focus.piano().map(|t| (t.track, t.clip))
}

/// Whether the generic Paste action has a valid note destination.
pub(crate) fn can_paste(c: &Ctx) -> bool {
    matches!(c.edit.clipboard, Clipboard::Notes(ref v) if !v.is_empty()) && target_clip(c).is_some()
}

pub(crate) fn paste_clipboard(c: &mut Ctx) -> Outcome {
    let Clipboard::Notes(cb) = c.edit.clipboard.clone() else {
        return Outcome::refused("the clipboard has no notes");
    };
    let Some((track, clip)) = target_clip(c) else {
        return Outcome::refused("no clip to paste into");
    };
    // On a line of the song, and counted from the clip, as the notes in it are.
    let Some(start) = c
        .doc
        .track(track)
        .and_then(|t| t.clips.iter().find(|x| x.id == clip))
    else {
        return Outcome::refused("that clip is gone");
    };
    let at = c.edit.notes.floor(c.playhead()).max(start.start);
    if let Some(kit) = super::drums::several(c) {
        return super::drums::paste(c, &kit, &cb, at);
    }
    let at = at - start.start;
    let mut cmds = notes::paste(track, clip, &cb, at, c.ids);
    let end = cb.iter().map(|n| at + n.at + n.len).max();
    cmds.extend(end.and_then(|end| notes::grow(c.doc, track, clip, end)));
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    for cmd in &cmds {
        if let applause_model::Command::Note(applause_model::note::NoteCommand::Add { note, .. }) = cmd {
            selection.add_note(clip, *note);
        }
    }
    let n = cb.len();
    Outcome::selecting(cmds, selection).saying(format!("Pasted {}", many(n, "note")))
}

pub(crate) fn duplicate_selection(c: &mut Ctx) -> Outcome {
    let groups = notes(c);
    let offset = notes::span(&groups);
    let (mut cmds, fresh) = notes::duplicate(&groups, offset, c.ids);
    if cmds.is_empty() {
        return Outcome::refused("nothing to duplicate");
    }
    // A copy of the clip's last notes lands past its end: the clip grows to
    // hold it, in the same undo step.
    for g in &groups {
        cmds.extend(notes::grow(c.doc, g.track, g.clip, g.last() + offset));
    }
    // Hold the copy, so repeating the verb chains.
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    for (clip, id) in fresh {
        selection.add_note(clip, id);
    }
    Outcome::selecting(cmds, selection)
}

fn two_moments(c: &Ctx) -> bool {
    !loud::swell(&notes(c), true).is_empty()
}

fn velocity_ramp(c: &mut Ctx) -> Outcome {
    let value = c
        .value
        .clone()
        .unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let [a, b] = fields.as_slice() else {
        return Outcome::refused("write it as: from, to");
    };
    let (Ok(from), Ok(to)) = (a.parse::<f32>(), b.parse::<f32>()) else {
        return Outcome::refused("two velocities, as numbers between 0 and 1");
    };
    Outcome::commands(notes::velocity_ramp(&notes(c), from, to))
}

fn humanize(c: &mut Ctx) -> Outcome {
    let value = c
        .value
        .clone()
        .unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let [t, v] = fields.as_slice() else {
        return Outcome::refused("write it as: timing ticks, velocity amount");
    };
    let (Ok(ticks), Ok(vel)) = (t.parse::<i64>(), v.parse::<f32>()) else {
        return Outcome::refused("a tick count and a velocity amount, as numbers");
    };
    // The randomness is an *input* — see `Ctx::rand`. That is what lets this
    // stay a function while still rolling differently each time you press it.
    let rand = c.rand();
    Outcome::commands(notes::humanize(
        &notes_or_all(c),
        MusicalTime(ticks.abs()),
        vel.abs(),
        rand,
    ))
}

/// Re-exported so a frontend labelling a piano key does not have to reach into
/// [`crate::ops`] for it.
pub use crate::ops::notes::pitch_name;

/// The selection a "select every note in this clip" gesture produces. Not an
/// action — [`super::edit`] owns the generic Select All and dispatches here.
/// The selected notes a bar on or back, if there is a bar to go back.
fn by_bar(c: &Ctx, later: bool) -> Option<Vec<applause_model::Command>> {
    notes::by_bar(&c.doc.tempo, &notes(c), later)
}

/// The playhead, in a group's clip's own time.
fn local(c: &Ctx, g: &notes::Group) -> MusicalTime {
    let start = crate::ops::clips::find(c.doc, g.clip).map_or(MusicalTime::ZERO, |r| r.start);
    c.playhead() - start
}

/// Whether the notes held in each clip are, all of them, one phrase already.
/// One note says nothing of the others, unless it is by itself in its clip.
fn one_phrase(groups: &[notes::Group]) -> bool {
    !groups.is_empty()
        && groups.iter().all(|g| {
            let first = g.notes.first().and_then(|n| n.expression.phrase);
            first.is_some() && g.notes.iter().all(|n| n.expression.phrase == first)
        })
}

/// Two notes of one clip can be made a phrase, and one that is in a phrase can
/// be taken out of it.
fn can_phrase(c: &Ctx) -> bool {
    let groups = notes(c);
    one_phrase(&groups) || groups.iter().any(|g| 1 < g.notes.len())
}

/// Make the notes held in each clip one phrase, or no phrase if that is what
/// they already are.
fn phrase(c: &mut Ctx) -> Outcome {
    use applause_model::note::NoteCommand;
    let groups = notes(c);
    let apart = one_phrase(&groups);
    let mut cmds = Vec::new();
    let mut together = false;
    for g in groups.iter().filter(|g| apart || 1 < g.notes.len()) {
        let phrase = (!apart).then(|| c.ids.phrase());
        together |= g.notes.windows(2).any(|w| w[0].start == w[1].start);
        cmds.extend(g.notes.iter().map(|n| {
            NoteCommand::SetPhrase {
                track: g.track,
                clip: g.clip,
                note: n.id,
                phrase,
            }
            .into()
        }));
    }
    let n = cmds.len();
    Outcome::commands(cmds).saying(match (apart, together) {
        (true, _) if n == 1 => "1 note taken out of its phrase".to_string(),
        (true, _) => format!("{n} notes are struck one by one again"),
        (false, false) => format!("{n} notes are played as one phrase"),
        (false, true) => {
            format!("{n} notes are played as one phrase: where some begin together, the highest")
        }
    })
}

/// Hold every note of the phrases that the held notes are in.
fn select_phrase(c: &mut Ctx) -> Outcome {
    let mut selection = c.edit.selection.clone();
    for g in &notes(c) {
        let of: Vec<_> = g.notes.iter().filter_map(|n| n.expression.phrase).collect();
        let all = notes::all_in(c.doc, g.track, g.clip);
        for n in all.iter().flat_map(|a| &a.notes) {
            if n.expression.phrase.is_some_and(|p| of.contains(&p)) {
                selection.add_note(g.clip, n.id);
            }
        }
    }
    let n = selection.note_count();
    Outcome::edit(Edit::Selection(selection)).saying(format!("Selected {}", many(n, "note")))
}

/// Add every note of the same pitch as a selected one, in the same clip — the
/// kick, all of it, from one kick.
/// What a channel is asked for with, as people count them.
const CHANNEL: ActionParam = ActionParam::Number {
    prompt: "MIDI channel, 1 to 16",
    default: Some(|c| {
        let groups = notes(c);
        let first = groups.iter().flat_map(|g| &g.notes).next();
        first.map_or(1.0, |n| f64::from(n.expression.channel) + 1.0)
    }),
};

/// The channel asked for, as MIDI counts them.
fn asked_channel(c: &Ctx) -> Option<u8> {
    let n = c.number()?.round();
    (1.0..=f64::from(CHANNELS)).contains(&n).then(|| n as u8 - 1)
}

fn select_same_pitch(c: &mut Ctx) -> Outcome {
    select_alike(c, |n, held| held.iter().any(|h| h.pitch == n.pitch))
}

/// Add to the selection every note, in the clips that have some of it, that is
/// like the ones of its clip held already.
fn select_alike(c: &mut Ctx, like: impl Fn(&Note, &[Note]) -> bool) -> Outcome {
    let groups = notes(c);
    let mut selection = c.edit.selection.clone();
    for g in &groups {
        let Some(all) = notes::all_in(c.doc, g.track, g.clip) else {
            continue;
        };
        for n in all.notes.iter().filter(|n| like(n, &g.notes)) {
            selection.add_note(g.clip, n.id);
        }
    }
    let n = selection.note_count();
    Outcome::edit(Edit::Selection(selection)).saying(format!("Selected {}", many(n, "note")))
}

pub(crate) fn all_in_clip(c: &Ctx, track: TrackId, clip: applause_model::ids::ClipId) -> Selection {
    let mut selection = c.edit.selection.clone();
    selection.clear_notes();
    // The selected clips of a track are one roll, and all of it is all of them.
    let mut open = vec![clip];
    if selection.clips().contains(clip) {
        let on = c.doc.track(track).into_iter().flat_map(|t| &t.clips);
        open.extend(on.map(|c| c.id).filter(|id| *id != clip && selection.clips().contains(*id)));
    }
    for clip in open {
        if let Some(g) = notes::all_in(c.doc, track, clip) {
            g.notes.iter().for_each(|n| selection.add_note(clip, n.id));
        }
    }
    selection
}
