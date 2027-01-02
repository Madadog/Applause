//! **`automation.*`** — lanes, the points on them, and stretches of them.
//!
//! A [`Selection`](crate::Selection) holds points (as `(lane, position)` — a
//! breakpoint has no id) and at most one stretch of a lane, so the verbs here
//! are ordinary actions and a keymap can bind them. Where a verb makes sense
//! for either, a selected stretch wins: nudging one up is a ride trimmed, with
//! its ramps, where nudging points moves just the points.

use crate::many;
use applause_model::track::Shelf;
use applause_model::automation::{
    AutoMode, AutomationCommand, AutomationLane, AutomationTarget, Message,
};
use applause_model::note::CHANNELS;
use applause_model::command::Category;
use applause_model::curve::Interp;
use applause_model::document::Command;
use applause_model::fit::Sight;
use applause_model::ids::LaneId;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Registry};
use crate::clipboard::Clipboard;
use crate::ops::points::{self, Shaping};
use crate::ops::shapes::{self, Shape};
use crate::selection::LaneRange;

const LANES: &str = "gain, pan, mute, send <bus>, cc 74, bend or aftertouch";

pub fn install(r: &mut Registry) {
    let a = Category::Automation;
    r.extend([
        // --- lanes ----------------------------------------------------------
        Action::new("automation.add-lane", "Add Automation Lane…", a, add_lane)
            .needs(|c| c.strip().is_some(), "Select a track first")
            .asking(ActionParam::Text {
                prompt: "What to automate (gain, pan, mute, send <bus>, cc 74, bend, aftertouch)",
                default: Some(|_| "gain".into()),
            }),
        Action::new(
            "automation.remove-lane",
            "Remove Automation Lane…",
            a,
            |c| {
                let Some(track) = c.strip() else {
                    return Outcome::refused("no track selected");
                };
                match named_lane(c) {
                    Some(lane) => Outcome::command(AutomationCommand::RemoveLane { track, lane }),
                    None => Outcome::refused("that track has no such lane"),
                }
            },
        )
        .needs(has_lane, "The selected track has no automation lane")
        .asking(ActionParam::Text {
            prompt: "Which lane (gain, pan, mute, send <bus>, cc 74, bend, aftertouch)",
            default: Some(|_| "gain".into()),
        }),
        Action::new(
            "automation.cycle-mode",
            "Cycle Automation Mode",
            a,
            cycle_mode,
        )
        .needs(has_lane, "The selected track has no automation lane"),
        Action::new(
            "automation.toggle-bypass",
            "Bypass Automation",
            a,
            toggle_bypass,
        )
        .needs(has_lane, "The selected track has no automation lane")
        .switch(|c| {
            (c.strip().and_then(|id| c.doc.track(id)))
                .is_some_and(|t| !t.lanes.is_empty() && t.lanes.iter().all(|l| l.bypass))
        }),
        Action::new("automation.clear-track", "Clear Track Automation", a, |c| {
            let Some(track) = c.strip() else {
                return Outcome::refused("no track selected");
            };
            let Some(t) = c.doc.track(track) else {
                return Outcome::refused("no track selected");
            };
            Outcome::commands(
                t.lanes
                    .iter()
                    .map(|l| AutomationCommand::RemoveLane { track, lane: l.id }.into())
                    .collect(),
            )
        })
        .needs(has_lane, "The selected track has no automation lane"),
        // --- points ---------------------------------------------------------
        Action::new("automation.delete-points", "Delete Points", a, |c| {
            Outcome::commands(points::delete(&points(c)))
        })
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new(
            "automation.set-point-value",
            "Set Point Value…",
            a,
            |c| match c.number() {
                Some(v) => {
                    let mine = points(c);
                    // Each to its own lane's range: a selection can span lanes.
                    let cmds = mine.iter().flat_map(|p| {
                        let v = points::find(c.doc, p.lane).map_or(v, |(_, l)| l.clamp(v));
                        points::set_value(std::slice::from_ref(p), v)
                    });
                    Outcome::commands(cmds.collect())
                }
                None => Outcome::refused("no value given"),
            },
        )
        .needs(has_points, "Select some points of an automation lane first")
        .asking(ActionParam::Number {
            prompt: "Value",
            default: Some(|c| points(c).first().map_or(0.0, |p| p.value)),
        }),
        Action::new(
            "automation.nudge-points-left",
            "Nudge Points Left",
            a,
            |c| move_points(c, MusicalTime::ZERO - c.step()),
        )
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new(
            "automation.nudge-points-right",
            "Nudge Points Right",
            a,
            |c| move_points(c, c.step()),
        )
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new("automation.nudge-up", "Nudge Automation Up", a, |c| {
            nudge(c, 1.0)
        })
        .needs(has_points_or_stretch, "Select points of an automation lane first, or a stretch of it"),
        Action::new("automation.nudge-down", "Nudge Automation Down", a, |c| {
            nudge(c, -1.0)
        })
        .needs(has_points_or_stretch, "Select points of an automation lane first, or a stretch of it"),
        Action::new("automation.quantize-points", "Quantize Points", a, |c| {
            let (cmds, landed) = points::quantize(&points(c), c.edit.snap.grid);
            reseated(c, cmds, landed)
        })
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new(
            "automation.toggle-point-shape",
            "Next Point Shape",
            a,
            |c| {
                // A breakpoint's interp shapes the segment *after* it, so the lead
                // point decides and the rest follow — same rule as the strip
                // toggles, for the same reason.
                let interp = match points(c).first().map(|p| p.interp) {
                    Some(Interp::Linear) => Interp::Smooth,
                    Some(Interp::Smooth) => Interp::Hold,
                    _ => Interp::Linear,
                };
                Outcome::commands(points::set_interp(&points(c), interp))
                    .saying(format!("Shape: {}", shape_name(interp)))
            },
        )
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new("automation.shape-line", "Shape: Line", a, |c| {
            Outcome::commands(points::set_interp(&points(c), Interp::Linear))
        })
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new("automation.shape-smooth", "Shape: S-Curve", a, |c| {
            Outcome::commands(points::set_interp(&points(c), Interp::Smooth))
        })
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new("automation.shape-hold", "Shape: Step", a, |c| {
            Outcome::commands(points::set_interp(&points(c), Interp::Hold))
        })
        .needs(has_points, "Select some points of an automation lane first"),
        Action::new(
            "automation.bend-points",
            "Bend Segment…",
            a,
            |c| match c.number() {
                Some(v) => Outcome::commands(points::set_tension(&points(c), v / 100.0)),
                None => Outcome::refused("no bend given"),
            },
        )
        .needs(has_points, "Select some points of an automation lane first")
        .asking(ActionParam::Number {
            prompt: "Bend, −100 to 100 (0 is straight)",
            default: Some(|c| points(c).first().map_or(0.0, |p| (p.tension * 100.0).round())),
        }),
        Action::new("automation.thin-points", "Simplify Points", a, |c| {
            // Judged at the size it is drawn but never more roughly than at this:
            // a verb that took out more the further away one was looking from
            // would be a surprise.
            const LEAST: f64 = 96.0;
            let sight = Sight {
                beat: c.edit.beat_drawn.max(LEAST),
                height: 200.0,
            };
            let (cmds, gone) = points::simplify(c.doc, &points(c), sight);
            if gone == 0 {
                return Outcome::nothing().saying("It takes this many points to follow the line");
            }
            let mut selection = c.edit.selection.clone();
            let range = selection.range();
            selection.clear_points();
            selection.set_range(range);
            Outcome::selecting(cmds, selection).saying(format!("Took out {}", many(gone, "point")))
        })
        .needs(|c| points::to_simplify(&points(c)), "Select points of an automation lane that more than a few are needed for"),
        Action::new("automation.copy-points", "Copy Automation", a, copy)
            .needs(has_points_or_stretch, "Select points of an automation lane first, or a stretch of it"),
        Action::new(
            "automation.paste-points",
            "Paste Automation",
            a,
            paste_clipboard,
        )
        .needs(|c| {
            matches!(c.edit.clipboard, Clipboard::Points(ref v) if !v.points.is_empty())
                && paste_site(c).is_some()
        }, "No automation has been copied, or there is no lane to put it on"),
        Action::new("automation.duplicate", "Duplicate Automation", a, duplicate)
            .needs(has_points_or_stretch, "Select points of an automation lane first, or a stretch of it"),
        // --- a stretch --------------------------------------------------------
        Action::new(
            "automation.select-loop",
            "Select Loop on Lane",
            a,
            |c| {
                let (Some((from, to)), Some((t, l))) = (c.doc.loop_region, a_lane(c))
                else {
                    return Outcome::refused("set a loop and pick a lane first");
                };
                let mut selection = c.edit.selection.clone();
                selection.select_range(c.doc, LaneRange::new(t, l, from, to));
                Outcome::edit(Edit::Selection(selection))
            },
        )
        .needs(|c| c.doc.loop_region.is_some() && a_lane(c).is_some(), "Set a loop, and select a track with an automation lane"),
        Action::new(
            "automation.set-stretch-value",
            "Set Stretch to Value…",
            a,
            |c| {
                let (Some(range), Some(v)) = (c.edit.selection.range(), c.number()) else {
                    return Outcome::refused("select a stretch of a lane first");
                };
                reshaped(c, range, Shaping::Flat { value: v })
            },
        )
        .needs(has_stretch, "Drag over a stretch of an automation lane first")
        .asking(ActionParam::Number {
            prompt: "Value (the control's own, as it stands)",
            default: Some(|c| {
                let lane = c.edit.selection.range().and_then(|r| points::find(c.doc, r.lane));
                lane.map_or(0.0, |(t, l)| t.rest(l))
            }),
        }),
        Action::new(
            "automation.write-current",
            "Write the Current Value over the Stretch or Loop",
            a,
            write_current,
        )
        .needs(|c| written_over(c).is_ok(), "Drag over a stretch of an automation lane first, or set a loop"),
        Action::new(
            "automation.scale-stretch",
            "Scale Stretch…",
            a,
            |c| {
                let (Some(range), Some(pct)) = (c.edit.selection.range(), c.number()) else {
                    return Outcome::refused("select a stretch of a lane first");
                };
                let Some(about) = points::middle(c.doc, range) else {
                    return Outcome::refused("that lane is gone");
                };
                let by = (pct / 100.0).clamp(0.0, 100.0);
                reshaped(c, range, Shaping::Scale { about, by })
            },
        )
        .needs(has_stretch, "Drag over a stretch of an automation lane first")
        .asking(ActionParam::Number {
            prompt: "Strength, % (50 halves the ride, 200 doubles it, 0 flattens)",
            default: Some(|_| 50.0),
        }),
        Action::new("automation.fill-shape", "Fill Stretch with Shape…", a, fill_shape)
            .needs(has_stretch, "Drag over a stretch of an automation lane first")
            .asking(ActionParam::Text {
                prompt: "Shape (sine, triangle, saw, square, duck, random, drift)",
                default: Some(|_| "sine".into()),
            }),
    ]);
}

// ---------------------------------------------------------------------------

/// `"gain"`, `"pan"`, `"mute"`, `"cc 74"`, `"bend"`, `"aftertouch"`, `"program"`
/// — the lane kinds a text prompt can name without looking anything up. A MIDI
/// one can be for one channel: `"cc 74 ch 10"`.
///
/// A plugin-parameter lane is deliberately absent: naming one means naming a
/// processor *and* a parameter index, and the thing that knows both is the
/// plugin's own editor. It builds its `AddLane` directly.
fn target_named(s: &str) -> Option<AutomationTarget> {
    let s = s.trim().to_ascii_lowercase();
    if let Some((what, channel)) = s.rsplit_once(" ch ") {
        let channel = channel.trim().parse::<u8>().ok()?.checked_sub(1)?;
        let (message, _) = target_named(what)?.midi()?;
        return (channel < CHANNELS).then(|| message.on(Some(channel)));
    }
    match s.as_str() {
        "program" | "patch" | "sound" => return Some(Message::Program.on(None)),
        "gain" | "volume" | "fader" => return Some(AutomationTarget::TrackGain),
        "pan" => return Some(AutomationTarget::TrackPan),
        "width" => return Some(AutomationTarget::TrackWidth),
        "low" | "low shelf" => {
            return Some(AutomationTarget::TrackShelf { shelf: Shelf::Low })
        }
        "high" | "high shelf" => {
            return Some(AutomationTarget::TrackShelf { shelf: Shelf::High })
        }
        "low frequency" => return Some(AutomationTarget::ShelfFrequency { shelf: Shelf::Low }),
        "high frequency" => return Some(AutomationTarget::ShelfFrequency { shelf: Shelf::High }),
        "mute" => return Some(AutomationTarget::TrackMute),
        // Both are recorded from a performance rather than usually drawn, but a
        // lane you can only get by playing one is a lane you cannot fix.
        "bend" | "pitch" | "pitchbend" | "pitch bend" => return Some(AutomationTarget::PitchBend),
        "aftertouch" | "touch" | "pressure" => return Some(AutomationTarget::Aftertouch),
        _ => {}
    }
    let cc = s.strip_prefix("cc")?.trim().parse::<u8>().ok()?;
    (cc <= 127).then_some(AutomationTarget::MidiCc { controller: cc })
}

/// [`target_named`], and `"send <bus>"` too, which takes the document to say
/// which track a name is.
fn target_in(c: &Ctx, s: &str) -> Option<AutomationTarget> {
    if let Some(found) = target_named(s) {
        return Some(found);
    }
    let lower = s.trim().to_ascii_lowercase();
    let name = lower.strip_prefix("send")?.trim();
    let name = name.strip_prefix("to").map_or(name, str::trim);
    let me = c.track().and_then(|id| c.doc.track(id))?;
    // The only send there is needs no name.
    let dest = match name.is_empty() {
        true => (me.sends.len() == 1).then(|| me.sends[0].dest),
        false => track_named(c.doc, name),
    }?;
    Some(AutomationTarget::SendLevel { dest })
}

fn has_lane(c: &Ctx) -> bool {
    c.strip()
        .and_then(|id| c.doc.track(id))
        .is_some_and(|t| !t.lanes.is_empty())
}

fn has_stretch(c: &Ctx) -> bool {
    c.edit.selection.range().is_some()
}

fn has_points_or_stretch(c: &Ctx) -> bool {
    has_points(c) || has_stretch(c)
}

fn lane_of(c: &Ctx, target: AutomationTarget) -> Option<LaneId> {
    let t = c.doc.track(c.strip()?)?;
    t.lanes.iter().find(|l| l.target == target).map(|l| l.id)
}

fn named_lane(c: &Ctx) -> Option<LaneId> {
    lane_of(c, target_in(c, c.text()?)?)
}

/// The lane a verb with no stretch to go by means: the one the selected
/// points are on, or the selected stretch is, or else the selected track's
/// first.
fn a_lane(c: &Ctx) -> Option<(applause_model::ids::TrackId, LaneId)> {
    if let Some(r) = c.edit.selection.range() {
        return Some((r.track, r.lane));
    }
    if let Some(p) = points(c).first() {
        return Some((p.track, p.lane));
    }
    let t = c.doc.track(c.strip()?)?;
    t.lanes.first().map(|l| (t.id, l.id))
}

fn add_lane(c: &mut Ctx) -> Outcome {
    let Some(track) = c.strip() else {
        return Outcome::refused("no track selected");
    };
    let Some(target) = c.text().and_then(|s| target_in(c, s)) else {
        return Outcome::refused(format!("what to automate: {LANES}"));
    };
    if lane_of(c, target).is_some() {
        return Outcome::refused("that track already has that lane");
    }
    let lane = c.ids.lane();
    Outcome::commands(crate::ops::lanes::add(c.doc, track, lane, target, None))
}

fn cycle_mode(c: &mut Ctx) -> Outcome {
    let Some(track) = c.strip() else {
        return Outcome::refused("no track selected");
    };
    let Some(t) = c.doc.track(track) else {
        return Outcome::refused("no track selected");
    };
    // The lanes something is picked out on — a stretch, or points — are the
    // ones meant, as the chip on a lane's own header is that lane's. With
    // nothing picked out, every lane on the track moves together, to one
    // mode: Read/Touch/Latch/Write is "am I recording moves right now", and
    // a track half in Write is the state nobody means.
    let sel = &c.edit.selection;
    let picked: Vec<&AutomationLane> = (t.lanes.iter())
        .filter(|l| sel.range_on(l.id).is_some() || sel.points(l.id).next().is_some())
        .collect();
    let (lanes, whose): (Vec<&AutomationLane>, String) = match picked.len() {
        0 => (t.lanes.iter().collect(), format!("every lane of {}", t.name)),
        1 => (picked, "the lane picked out".to_string()),
        n => (picked, format!("the {n} lanes picked out")),
    };
    let mode = lanes.first().map_or(AutoMode::Read, |l| l.mode).next();
    Outcome::commands(
        lanes
            .iter()
            .map(|l| {
                AutomationCommand::SetLaneMode {
                    track,
                    lane: l.id,
                    mode,
                }
                .into()
            })
            .collect(),
    )
    .saying(format!("Automation: {mode:?} on {whose}"))
}

/// Bypass every lane of the selected track, or bring them all back if they
/// all already are: the track played by hand for a moment, and then not.
fn toggle_bypass(c: &mut Ctx) -> Outcome {
    let Some(t) = c.strip().and_then(|id| c.doc.track(id)) else {
        return Outcome::refused("no track selected");
    };
    let bypass = !t.lanes.iter().all(|l| l.bypass);
    let cmds = t.lanes.iter().filter(|l| l.bypass != bypass).map(|l| {
        AutomationCommand::SetLaneBypass {
            track: t.id,
            lane: l.id,
            bypass,
        }
        .into()
    });
    Outcome::commands(cmds.collect()).saying(match bypass {
        true => "Automation bypassed",
        false => "Automation on",
    })
}

fn shape_name(interp: Interp) -> &'static str {
    match interp {
        Interp::Linear => "line",
        Interp::Smooth => "S-curve",
        Interp::Hold => "step",
    }
}

fn move_points(c: &Ctx, delta: MusicalTime) -> Outcome {
    let (cmds, landed) = points::move_by(&points(c), delta);
    reseated(c, cmds, landed)
}

/// What one press of a nudge is worth on a lane: half a decibel, a
/// controller's step, a hundredth of anything else.
pub fn nudge_step(lane: &AutomationLane) -> f64 {
    match lane.target {
        AutomationTarget::TrackGain
        | AutomationTarget::TrackShelf { .. }
        | AutomationTarget::SendLevel { .. } => 0.5,
        AutomationTarget::MidiCc { .. } | AutomationTarget::Aftertouch => 1.0,
        AutomationTarget::PitchBend
        | AutomationTarget::OnChannel { message: Message::PitchBend, .. } => 128.0,
        AutomationTarget::OnChannel { .. } => 1.0,
        AutomationTarget::TrackMute | AutomationTarget::PluginBypass { .. } => 1.0,
        AutomationTarget::TrackPan
        | AutomationTarget::TrackWidth
        | AutomationTarget::ShelfFrequency { .. }
        | AutomationTarget::Mover { .. }
        | AutomationTarget::PluginParam { .. } => {
            let (lo, hi) = lane.range();
            (hi - lo) / 100.0
        }
    }
}

/// How long the ramp either side of a reshaped stretch is: a thirty-second
/// note, and no more than a quarter of the stretch, so a short one is not all
/// ramp.
pub fn ramp_for(range: LaneRange) -> MusicalTime {
    let most = MusicalTime::note(32);
    MusicalTime((range.len().0 / 4).clamp(1, most.0.max(1)))
}

fn nudge(c: &Ctx, sign: f64) -> Outcome {
    if let Some(range) = c.edit.selection.range() {
        let Some((_, l)) = points::find(c.doc, range.lane) else {
            return Outcome::refused("that lane is gone");
        };
        let by = sign * nudge_step(l);
        let how = Shaping::Offset {
            left: by,
            right: by,
        };
        return reshaped(c, range, how);
    }
    let mine = points(c);
    let cmds = mine.iter().flat_map(|p| {
        let lane = points::find(c.doc, p.lane).map(|(_, l)| l);
        let step = lane.map_or(0.0, nudge_step);
        let range = lane.map_or((p.value, p.value), |l| l.range());
        points::nudge_value(std::slice::from_ref(p), sign * step, range)
    });
    Outcome::commands(cmds.collect())
}

/// Reshape the selected stretch and keep it, and what is now in it, selected.
/// Hold what a control reads now over a whole stretch: park where the level
/// is right, and make the chorus that level.
///
/// Over the stretch picked out, on its lane. With none, over the loop: on
/// the lanes that have points picked out, else the ones set to record
/// (Touch, Latch, Write), else the track's only lane. "What it reads now" is
/// what the control shows — the lane where the transport is, or the control
/// itself while the lane has nothing on it.
fn write_current(c: &mut Ctx) -> Outcome {
    let at = c.transient.playhead;
    let ranges = match written_over(c) {
        Ok(ranges) => ranges,
        Err(why) => return Outcome::refused(why),
    };
    let mut cmds = Vec::new();
    let mut said = Vec::new();
    for range in &ranges {
        let Some((t, l)) = points::find(c.doc, range.lane) else {
            continue;
        };
        let value = t.reads(l.target, at).map_or(t.rest(l), |(v, _)| v);
        if let Some(edit) =
            points::reshape(c.doc, *range, ramp_for(*range), Shaping::Flat { value })
        {
            cmds.push(edit.command(range.track, range.lane));
            said.push(value);
        }
    }
    if cmds.is_empty() {
        return Outcome::refused("that lane is gone");
    }
    let mut selection = c.edit.selection.clone();
    selection.clear_points();
    selection.set_range(ranges.first().copied());
    let what = match said.len() {
        1 => "The value at the playhead is written over the stretch".to_string(),
        n => format!("The values at the playhead are written over the loop on {n} lanes"),
    };
    Outcome::selecting(cmds, selection).saying(what)
}

/// The stretches [`write_current`] writes over, or why there are none.
fn written_over(c: &Ctx) -> Result<Vec<LaneRange>, &'static str> {
    if let Some(range) = c.edit.selection.range() {
        return Ok(vec![range]);
    }
    let Some((from, to)) = c.doc.loop_region else {
        return Err("pick out a stretch on a lane, or set the loop");
    };
    let Some(t) = c.strip().and_then(|id| c.doc.track(id)) else {
        return Err("no track selected");
    };
    let sel = &c.edit.selection;
    let of = |keep: &dyn Fn(&AutomationLane) -> bool| -> Vec<LaneRange> {
        (t.lanes.iter())
            .filter(|l| keep(l))
            .map(|l| LaneRange::new(t.id, l.id, from, to))
            .collect()
    };
    let picked = of(&|l| sel.points(l.id).next().is_some());
    let armed = of(&|l| l.mode.is_armed());
    match (picked.is_empty(), armed.is_empty(), t.lanes.len()) {
        (false, _, _) => Ok(picked),
        (true, false, _) => Ok(armed),
        (true, true, 1) => Ok(of(&|_| true)),
        (true, true, 0) => Err("that track has no lanes"),
        _ => Err("which lane? pick out a stretch on it, or set it to Touch"),
    }
}

fn reshaped(c: &Ctx, range: LaneRange, how: Shaping) -> Outcome {
    let Some(edit) = points::reshape(c.doc, range, ramp_for(range), how) else {
        return Outcome::refused("that lane is gone");
    };
    let inside: Vec<MusicalTime> = edit
        .points
        .iter()
        .map(|p| p.at)
        .filter(|at| range.contains(*at))
        .collect();
    let mut selection = c.edit.selection.clone();
    selection.clear_points();
    selection.set_range(Some(range));
    selection.reseat_points(range.lane, inside);
    Outcome::selecting(vec![edit.command(range.track, range.lane)], selection)
}

/// Points are addressed by *position*, so moving one changes its name. The
/// selection has to be re-seated at where they landed or the next verb aims at
/// where they used to be.
fn reseated(c: &Ctx, cmds: Vec<Command>, landed: Vec<(LaneId, MusicalTime)>) -> Outcome {
    if cmds.is_empty() {
        return Outcome::nothing();
    }
    let mut selection = c.edit.selection.clone();
    selection.clear_points();
    for (lane, at) in landed {
        selection.add_point(lane, at);
    }
    Outcome::selecting(cmds, selection)
}

pub(crate) fn copy(c: &mut Ctx) -> Outcome {
    let copied = match c.edit.selection.range() {
        Some(range) => points::copy_range(c.doc, range),
        None => points::copy(c.doc, &points(c)),
    };
    match copied {
        Some(cb) => {
            let what = match cb.len {
                Some(_) => "Copied a stretch of automation".to_string(),
                None => format!("Copied {}", many(cb.points.len(), "point")),
            };
            Outcome::edit(Edit::Clipboard(Clipboard::Points(cb))).saying(what)
        }
        None => Outcome::refused("nothing to copy"),
    }
}

/// Where a paste goes: the start of the selected stretch, or the first
/// selected point, on that lane; or the playhead, on the selected track's
/// lane of the kind that was copied.
pub(crate) fn paste_site(c: &Ctx) -> Option<(LaneId, MusicalTime)> {
    if let Some(r) = c.edit.selection.range() {
        return Some((r.lane, r.from));
    }
    if let Some(p) = points(c).first() {
        return Some((p.lane, c.edit.snap.floor(p.at)));
    }
    let Clipboard::Points(cb) = &c.edit.clipboard else {
        return None;
    };
    Some((lane_of(c, cb.target)?, c.playhead()))
}

pub(crate) fn paste_clipboard(c: &mut Ctx) -> Outcome {
    let Clipboard::Points(cb) = c.edit.clipboard.clone() else {
        return Outcome::refused("the clipboard has no automation");
    };
    let Some((lane, at)) = paste_site(c) else {
        return Outcome::refused("select a point or a stretch on the lane to paste onto");
    };
    let (cmds, landed) = points::paste(c.doc, lane, &cb, at);
    landing(c, cmds, landed)
}

pub(crate) fn duplicate(c: &mut Ctx) -> Outcome {
    if let Some(range) = c.edit.selection.range() {
        let (cmds, landed) = points::duplicate_range(c.doc, range);
        return landing(c, cmds, landed);
    }
    let (cmds, fresh) = points::duplicate(&points(c), c.step());
    reseated(c, cmds, fresh)
}

/// A stretch was written somewhere: select it there. Its points are found
/// once the commands have been applied, by the selection's own pruning
/// leaving the stretch in place.
fn landing(c: &Ctx, cmds: Vec<Command>, landed: Option<LaneRange>) -> Outcome {
    if cmds.is_empty() {
        return Outcome::nothing();
    }
    let Some(range) = landed else {
        return Outcome::commands(cmds);
    };
    let mut selection = c.edit.selection.clone();
    selection.clear_points();
    selection.set_range(Some(range));
    Outcome::selecting(cmds, selection)
}

fn fill_shape(c: &mut Ctx) -> Outcome {
    let Some(range) = c.edit.selection.range() else {
        return Outcome::refused("select a stretch of a lane first");
    };
    // A shape, and after it — for a menu that knows — how many ticks a cycle
    // is. Without one a cycle is a step of the grid.
    let text = c.text().unwrap_or_default().trim().to_ascii_lowercase();
    let mut words = text.split_whitespace();
    let Some(shape) = words.next().and_then(Shape::named) else {
        return Outcome::refused("a shape: sine, triangle, saw, square, duck, random or drift");
    };
    let every = words.next().and_then(|w| w.parse::<i64>().ok());
    let Some((t, l)) = points::find(c.doc, range.lane) else {
        return Outcome::refused("that lane is gone");
    };
    // Between the lowest and highest the stretch already reads; a flat one
    // gets a quarter of the lane's travel either side of where it is.
    let mut curve = l.curve.clone();
    curve.pin(range.from);
    curve.pin(range.to);
    let rest = t.rest(l);
    let read = curve.between(range.from, range.to).iter().map(|p| p.value);
    let (mut lo, mut hi) = read.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    });
    if lo > hi {
        (lo, hi) = (rest, rest);
    }
    if l.travel(hi) - l.travel(lo) < 0.02 {
        let mid = l.travel((lo + hi) * 0.5).clamp(0.25, 0.75);
        (lo, hi) = (l.value(mid - 0.25), l.value(mid + 0.25));
    }
    let cycle = match every {
        Some(ticks) if ticks > 0 => MusicalTime(ticks),
        _ => c.step(),
    };
    let wave = shapes::wave(shape, range.from, range.to, cycle, lo, hi, c.entropy);
    match points::write(c.doc, range, wave) {
        Some(cmd) => landing(c, vec![cmd], Some(range)),
        None => Outcome::refused("that stretch has no length"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lane_a_performance_can_record_can_also_be_named() {
        // A lane you can only get by playing one is a lane you cannot fix: the
        // wheel and the pedal are recorded from a MIDI take, and somebody who
        // wants to *draw* one has to be able to ask for it.
        assert_eq!(target_named("bend"), Some(AutomationTarget::PitchBend));
        assert_eq!(
            target_named("Pitch Bend"),
            Some(AutomationTarget::PitchBend)
        );
        assert_eq!(
            target_named("aftertouch"),
            Some(AutomationTarget::Aftertouch)
        );
        assert_eq!(target_named("pressure"), Some(AutomationTarget::Aftertouch));
        assert_eq!(target_named("program"), Some(Message::Program.on(Some(0))));
        let third = Message::Cc { controller: 74 }.on(Some(2));
        assert_eq!(target_named("CC 74 ch 3"), Some(third));
        assert_eq!(target_named("pan ch 3"), None, "which is no message");
        assert_eq!(target_named("cc 74 ch 17"), None);
        assert_eq!(target_named("cc 74 ch 0"), None);
        assert_eq!(
            target_named("cc 74"),
            Some(AutomationTarget::MidiCc { controller: 74 })
        );
        assert_eq!(target_named("gain"), Some(AutomationTarget::TrackGain));
        assert_eq!(target_named("nonsense"), None);
        assert_eq!(target_named("cc 200"), None, "there are 128 controllers");
    }
}
