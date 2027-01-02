//! **`project.*`, `file.*`, `take.*`, `midi.*`** — the session as a whole.
//!
//! Almost everything here is a [`Request`]: opening a file, bouncing a render,
//! importing MIDI. None of it is a document edit, and none of it can be done
//! without something that owns a filesystem and an engine, so an action names
//! what it wants and `crate::drive` performs it.
//!
//! # One Save As for both package forms
//!
//! The *path* decides — `package::classify` saves a folder if a folder is
//! there and an archive otherwise — so the way to opt out of the single-file
//! default is to point Save As at a folder.
//!
//! # What a frontend still owns
//!
//! `project.open-unsaved` (the autosave-recovery browser) is not here. It is a
//! *list of candidates with timestamps*, which is a surface; whichever frontend
//! draws it registers its own action and sends [`Request::Open`] with the path
//! the user picked.

use applause_model::automation::AutomationTarget;
use applause_model::track::Shelf;
use applause_model::command::Category;
use applause_model::ids::ClipId;
use applause_model::learn::LearnCommand;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Outcome, Picking, Registry, Request, Value};

/// What a project is called on disk. Both forms of package end in `.applause`
/// — the archive is a file with that name and the unpacked form is a *folder*
/// with it — which is why [`Picking`] treats a directory with a listed
/// extension as a thing to choose rather than a place to look inside.
pub(super) const PROJECT: &[&str] = &["applause"];
/// Open takes more than Save offers. `package::open` reads a bare document too,
/// which is how a 1.0 project or a hand-written `project.json` gets in; saving
/// to one would write a *zip* with a `.json` on it, so Save does not offer it.
const PROJECT_OPEN: &[&str] = &["applause", "json"];
const SONG: &[&str] = &["dawproject"];
const MIDI: &[&str] = &["mid", "midi"];
const WAV: &[&str] = &["wav"];

pub fn install(r: &mut Registry) {
    let p = Category::Project;
    r.extend([
        Action::new("project.new", "New Project", p, |_| {
            Outcome::request(Request::New)
        })
        .discarding(),
        Action::new("project.open", "Open Project…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::Open(v)),
            )
        })
        .discarding()
        .asking(ActionParam::Path {
            prompt: "Project path",
            default: None,
            picking: Picking::open("Open", PROJECT_OPEN),
        }),
        Action::new("project.save", "Save", p, |_| {
            Outcome::request(Request::Save)
        }),
        Action::new("project.save-as", "Save As…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::SaveAs(v)),
            )
        })
        .asking(ActionParam::Path {
            prompt: "Save to (.applause)",
            default: None,
            picking: Picking::save("Save", PROJECT),
        }),
        Action::new("project.new-from-template", "New from Template…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::NewFrom(v)),
            )
        })
        .discarding()
        .asking(ActionParam::Path {
            prompt: "Template path",
            default: None,
            picking: Picking::open("Begin", PROJECT),
        }),
        Action::new("project.save-as-template", "Save as Template…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::SaveTemplate(v)),
            )
        })
        .asking(ActionParam::Path {
            prompt: "Save template to (.applause)",
            default: None,
            picking: Picking::save("Save Template", PROJECT),
        }),
        Action::new("project.export-midi", "Export MIDI…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::ExportMidi(v)),
            )
        })
        .needs(has_tracks_at_all, "There are no tracks yet")
        .asking(ActionParam::Path {
            prompt: "Export to (.mid)",
            default: None,
            picking: Picking::save("Export", MIDI),
        }),
        Action::new("project.import-midi", "Import MIDI…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::ImportMidi(v)),
            )
        })
        .asking(ActionParam::Path {
            prompt: "MIDI file",
            default: None,
            picking: Picking::open("Import", MIDI),
        }),
        Action::new("project.export-daw", "Export for Another DAW…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::ExportDawProject(v)),
            )
        })
        .needs(has_tracks_at_all, "There are no tracks yet")
        .asking(ActionParam::Path {
            prompt: "Export to (.dawproject)",
            default: None,
            picking: Picking::save("Export for Another DAW", SONG),
        }),
        Action::new("project.import-daw", "Import from Another DAW…", p, |c| {
            path(c).map_or_else(
                || Outcome::refused("no path given"),
                |v| Outcome::request(Request::ImportDawProject(v)),
            )
        })
        .asking(ActionParam::Path {
            prompt: "Song from another DAW (.dawproject)",
            default: None,
            picking: Picking::open("Import", SONG),
        }),
        Action::new("file.export-wav", "Bounce to WAV…", p, |c| {
            bounce(c, false)
        })
        .needs(has_tracks_at_all, "There are no tracks yet")
        .asking(ActionParam::Path {
            prompt: "Bounce to (.wav)",
            default: None,
            picking: Picking::save("Bounce", WAV),
        }),
        // For going on with elsewhere: nothing is rounded, and what is past full
        // scale is there still.
        Action::new("file.export-wav-float", "Bounce to 32-bit WAV…", p, |c| {
            bounce(c, true)
        })
        .needs(has_tracks_at_all, "There are no tracks yet")
        .asking(ActionParam::Path {
            prompt: "Bounce to (.wav, 32-bit float)",
            default: None,
            picking: Picking::save("Bounce", WAV),
        }),
        Action::new("file.export-stems", "Export Stems…", p, |c| {
            let Some(to) = path(c) else {
                return Outcome::refused("no directory given");
            };
            match render_range(c) {
                Some((from, until)) => Outcome::request(Request::Stems { from, until, to }),
                None => Outcome::refused("there is nothing to export yet"),
            }
        })
        .needs(has_tracks_at_all, "There are no tracks yet")
        .asking(ActionParam::Path {
            prompt: "Stems directory",
            default: None,
            picking: Picking::directory("Export"),
        }),
        // --- takes ----------------------------------------------------------
        Action::new("take.next", "Next Take", Category::Take, |c| take(c, 1)).needs(has_comp, "The selected clip has no other takes"),
        Action::new("take.prev", "Previous Take", Category::Take, |c| {
            take(c, -1)
        })
        .needs(has_comp, "The selected clip has no other takes"),
        Action::new("take.delete", "Delete Take", Category::Take, delete_take).needs(has_comp, "The selected clip has no other takes"),
        // --- MIDI learn -----------------------------------------------------
        //
        // Two ways in, because they answer different questions. `bind-cc` is for
        // a controller whose number you know — a document edit, complete when it
        // runs. `learn-cc` is for one you do not, which is nearly always: it
        // decides *what* is to be bound and then waits, and the binding is made
        // by `Driver::cc_tick` when a knob moves. The target is the parameter,
        // so it is one verb; pointing at a control is a third way in that needs
        // no verb at all.
        //
        // **compound** — a binding names a controller *and* what it drives.
        Action::new("midi.bind-cc", "Bind MIDI CC…", p, bind_cc)
            .needs(has_track, "Select a track first")
            .asking(ActionParam::Text {
                prompt: "CC number, gain or pan",
                default: None,
            }),
        Action::new("midi.learn-cc", "Learn MIDI CC…", p, learn_cc)
            .needs(has_track, "Select a track first")
            .asking(ActionParam::Text {
                prompt: "gain or pan",
                default: None,
            }),
        // Always available, and deliberately so. Whether anything is waiting is
        // live client state that `Ctx` cannot see, and the alternatives were a
        // seventh field on it — which its own docs say should feel like a
        // decision — or a menu entry that greys out for a reason nobody can
        // check. Cancelling nothing costs nothing.
        Action::new("midi.learn-cancel", "Cancel MIDI Learn", p, |_| {
            Outcome::request(Request::LearnCc(None)).saying("Not waiting for a controller")
        }),
        Action::new("midi.clear-cc", "Clear MIDI CC…", p, |c| {
            match c.number() {
                Some(cc) if (0.0..=127.0).contains(&cc) => {
                    Outcome::command(LearnCommand::ClearCcBinding { cc: cc as u8 })
                }
                _ => Outcome::refused("a CC number between 0 and 127"),
            }
        })
        .needs(|c| !c.doc.cc_bindings.is_empty(), "No knob of a controller has been given anything to do")
        .asking(ActionParam::Number {
            prompt: "CC number",
            default: None,
        }),
    ]);
}

// ---------------------------------------------------------------------------

/// A render of what [`render_range`] says to the file that was picked.
fn bounce(c: &Ctx, float: bool) -> Outcome {
    let Some(to) = path(c) else {
        return Outcome::refused("no path given");
    };
    match render_range(c) {
        Some((from, until)) => Outcome::request(Request::Bounce {
            from,
            until,
            to,
            float,
        }),
        None => Outcome::refused("there is nothing to bounce yet"),
    }
}

/// What a render covers: the loop region if there is one, else the whole song.
/// `None` for an empty project, which is refused rather than written as a
/// zero-length file that looks like a broken render.
fn render_range(c: &Ctx) -> Option<(MusicalTime, MusicalTime)> {
    let (from, until) = match c.doc.loop_region {
        Some((a, b)) => (a, b),
        None => (MusicalTime::ZERO, song_end(c.doc)),
    };
    (until > from).then_some((from, until))
}

fn path(c: &Ctx) -> Option<std::path::PathBuf> {
    c.text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(Into::into)
}

/// The comp group a take verb acts on.
///
/// The active take is the one on the timeline; the alternates are parked in
/// `Track::takes` / `Track::midi_takes` and are not in the selection, so they
/// are gathered from the document here.
struct Comp {
    track: TrackId,
    /// The take currently on the timeline — the one you are hearing.
    active: ClipId,
    /// Every take in the group, active and stashed, in a stable order.
    takes: Vec<ClipId>,
}

fn comp_group(c: &Ctx) -> Option<Comp> {
    // Any selected clip that is *in* a comp group, not just the lead one: a
    // selection spans clips and kinds, and a take verb that only looked at the
    // last thing clicked would be greyed out with the comped clip plainly
    // selected next to it.
    let (clip, group) = c.edit.selection.clips().iter().find_map(|clip| {
        let t = c.doc.tracks.iter().find(|t| {
            t.clips.iter().any(|x| x.id == clip) || t.audio_clips.iter().any(|x| x.id == clip)
        })?;
        let g = t
            .clips
            .iter()
            .find(|x| x.id == clip)
            .map(|x| x.comp)
            .or_else(|| t.audio_clips.iter().find(|x| x.id == clip).map(|x| x.comp))
            .flatten()?;
        Some((clip, g))
    })?;
    let track = c.doc.tracks.iter().find(|t| {
        t.clips.iter().any(|x| x.id == clip) || t.audio_clips.iter().any(|x| x.id == clip)
    })?;

    // In a stable order, so "next" means the same thing twice.
    let mut takes: Vec<ClipId> = track
        .clips
        .iter()
        .filter(|x| x.comp == Some(group))
        .map(|x| x.id)
        .chain(
            track
                .audio_clips
                .iter()
                .filter(|x| x.comp == Some(group))
                .map(|x| x.id),
        )
        .chain(
            track
                .midi_takes
                .iter()
                .filter(|x| x.comp == Some(group))
                .map(|x| x.id),
        )
        .chain(
            track
                .takes
                .iter()
                .filter(|x| x.comp == Some(group))
                .map(|x| x.id),
        )
        .collect();
    takes.sort();
    Some(Comp {
        track: track.id,
        active: clip,
        takes,
    })
}

fn has_comp(c: &Ctx) -> bool {
    comp_group(c).is_some_and(|g| g.takes.len() > 1)
}

fn take(c: &mut Ctx, step: isize) -> Outcome {
    let Some(g) = comp_group(c) else {
        return Outcome::refused("no comped clip selected");
    };
    if g.takes.len() < 2 {
        return Outcome::refused("this clip has only one take");
    }
    let Some(i) = g.takes.iter().position(|id| *id == g.active) else {
        return Outcome::refused("this clip is not in its own comp group");
    };
    let next = (i as isize + step).rem_euclid(g.takes.len() as isize) as usize;
    let cmds = crate::ops::takes::choose(c.doc, g.track, g.takes[next], c.ids, c.sample_rate);
    let mut selection = c.edit.selection.clone();
    selection.drop_clip(g.active);
    selection.add_clip(g.track, g.takes[next]);
    Outcome::selecting(cmds, selection)
    .saying(format!("Take {} of {}", next + 1, g.takes.len()))
}

/// Throw away the take you are hearing, and hear what was under it.
fn delete_take(c: &mut Ctx) -> Outcome {
    let Some(g) = comp_group(c) else {
        return Outcome::refused("no comped clip selected");
    };
    if g.takes.len() < 2 {
        return Outcome::refused("this is the only take");
    }
    let Some(i) = g.takes.iter().position(|id| *id == g.active) else {
        return Outcome::refused("this clip is not in its own comp group");
    };
    let cmds = crate::ops::takes::discard(c.doc, g.track, g.active, c.ids, c.sample_rate);
    Outcome::commands(cmds)
    .saying(format!("Deleted take {} of {}", i + 1, g.takes.len()))
}

fn bind_cc(c: &mut Ctx) -> Outcome {
    let Some(track) = c.track() else {
        return Outcome::refused("no track selected");
    };
    let value = c
        .value
        .clone()
        .unwrap_or_else(|| Value::Text(String::new()));
    let fields = value.fields();
    let [cc, what] = fields.as_slice() else {
        return Outcome::refused("write it as: CC number, gain or pan");
    };
    let Ok(cc) = cc.parse::<u8>() else {
        return Outcome::refused("a CC number between 0 and 127");
    };
    if cc > 127 {
        return Outcome::refused("a CC number between 0 and 127");
    }
    let Some(target) = target_named(what) else {
        return Outcome::refused("bind it to gain or pan");
    };
    // The range is the control's own, so a full-throw knob sweeps the whole
    // fader rather than a slice of it a user then has to discover — and it is
    // *asked for* rather than written out, because a second copy of a number
    // like +6 dB is a second copy that can be wrong. This one was: it said +12,
    // which is six decibels past where the fader stops, so the top of a bound
    // knob's throw was a stretch of travel that changed nothing.
    let (min, max) = target.range();
    Outcome::command(LearnCommand::SetCcBinding {
        cc,
        track,
        target,
        min,
        max,
    })
}

fn learn_cc(c: &mut Ctx) -> Outcome {
    let Some(track) = c.track() else {
        return Outcome::refused("no track selected");
    };
    let what = c.text().unwrap_or_default();
    let Some(target) = target_named(what) else {
        return Outcome::refused("learn it onto gain, pan, width, low or high");
    };
    Outcome::request(Request::LearnCc(Some(crate::learn::Arm::on(track, target))))
}

/// The controls a CC may be bound to *by name*, which is a smaller set than the
/// ones it may be bound to at all: a plugin parameter has no name a prompt could
/// take, so it is bound by pointing at it instead (`learn.cc-here`).
pub(crate) fn target_named(what: &str) -> Option<AutomationTarget> {
    match what.trim().to_ascii_lowercase().as_str() {
        "gain" | "volume" | "fader" => Some(AutomationTarget::TrackGain),
        "pan" => Some(AutomationTarget::TrackPan),
        "width" => Some(AutomationTarget::TrackWidth),
        "low" | "low shelf" => Some(AutomationTarget::TrackShelf { shelf: Shelf::Low }),
        "low frequency" => Some(AutomationTarget::ShelfFrequency { shelf: Shelf::Low }),
        "high frequency" => Some(AutomationTarget::ShelfFrequency { shelf: Shelf::High }),
        "high" | "high shelf" => Some(AutomationTarget::TrackShelf { shelf: Shelf::High }),
        _ => None,
    }
}
