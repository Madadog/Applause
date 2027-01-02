//! **`transport.*`** — rolling, locating, looping, and the click.
//!
//! Two state classes meet here and the ids do not distinguish them, because a
//! user does not care. Play, stop and locate are
//! [`Transient`](applause_model::transport::Transient) and go out as
//! [`Request`]s; the loop region is in the document and goes out as a
//! [`TransportCommand`]; the metronome and count-in are preferences and go out
//! as [`Request::Prefs`]. Three destinations, one namespace.

use crate::many;
use applause_model::command::Category;
use applause_model::prefs::{Passes, PrefsCommand};
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_model::transport::TransportCommand;
use applause_time::MusicalTime;

use super::*;
use crate::action::{Action, ActionParam, Ctx, Edit, Outcome, Registry, Request};
use crate::ops;

pub fn install(r: &mut Registry) {
    let t = Category::Transport;
    r.extend([
        Action::new("transport.play-stop", "Play/Stop", t, |_| {
            Outcome::request(Request::TogglePlay)
        }),
        Action::new("transport.play", "Play", t, |_| {
            Outcome::request(Request::Play)
        })
        .needs(|c| !c.transient.playing, "The song is playing"),
        Action::new("transport.stop", "Stop", t, |_| {
            Outcome::request(Request::Stop)
        })
        .needs(|c| c.transient.playing, "The song is not playing"),
        Action::new("transport.rewind", "Return to Start", t, |_| {
            Outcome::request(Request::Locate(MusicalTime::ZERO))
        }),
        Action::new("transport.go-to-end", "Go to End", t, |c| {
            Outcome::request(Request::Locate(super::song_end(c.doc)))
        }),
        Action::new(
            "transport.nudge-playhead-left",
            "Nudge Playhead Left",
            t,
            |c| {
                let at = MusicalTime((c.playhead() - c.step_here()).0.max(0));
                Outcome::request(Request::Locate(at))
            },
        ),
        Action::new(
            "transport.nudge-playhead-right",
            "Nudge Playhead Right",
            t,
            |c| Outcome::request(Request::Locate(c.playhead() + c.step_here())),
        ),
        Action::new(
            "transport.play-from-selection",
            "Play from Selection",
            t,
            |c| match selection_start(c) {
                Some(at) => Outcome::request(Request::Locate(at)).asking(Request::Play),
                None => Outcome::refused("nothing selected to play from"),
            },
        )
        .needs(|c| selection_start(c).is_some(), "Nothing is selected"),
        Action::new("transport.record", "Record", t, record)
        .switch(|c| c.transient.recording),
        Action::new("transport.record-takes", "Recording Over Makes Takes", t, |_| {
            set_passes(Passes::Takes)
        })
        .switch(|c| c.prefs.passes == Passes::Takes),
        Action::new("transport.record-layers", "Recording Over Makes Layers", t, |_| {
            set_passes(Passes::Layers)
        })
        .switch(|c| c.prefs.passes == Passes::Layers),
        Action::new("transport.record-replace", "Recording Over Replaces", t, |_| {
            set_passes(Passes::Replace)
        })
        .switch(|c| c.prefs.passes == Passes::Replace),
        Action::new("transport.cycle-passes", "Takes, Layers or Replace", t, |c| {
            let at = Passes::ALL.iter().position(|p| *p == c.prefs.passes);
            let next = Passes::ALL[(at.unwrap_or(0) + 1) % Passes::ALL.len()];
            set_passes(next)
        }),
        Action::new("transport.go-to-bar", "Go to Bar…", t, go_to_bar).asking(
            ActionParam::Number {
                prompt: "Bar",
                // Prefill where you are, so the prompt is a nudge and not a
                // blank you have to work out from the ruler.
                default: Some(|c| c.doc.tempo.bar_beat_at(c.playhead()).bar as f64),
            },
        ),
        Action::new("transport.toggle-loop", "Loop", t, toggle_loop)
            .switch(|c| c.doc.loop_region.is_some()),
        Action::new(
            "transport.toggle-auto-loop",
            "Automatic Loop Region",
            t,
            |c| {
                let mut looping = c.edit.looping;
                looping.auto = !looping.auto;
                let mut out = Outcome::edit(Edit::Looping(looping)).saying(match looping.auto {
                    true => "The loop follows the selection",
                    false => "Automatic loop region off",
                });
                // Turning it on takes effect at once rather than at the next click:
                // a mode that waits for you to do something else before it does
                // anything looks like a mode that did not turn on.
                if looping.auto {
                    if let Some((start, end)) = region_from(c) {
                        out.commands
                            .push(TransportCommand::SetLoop { start, end }.into());
                    }
                }
                out
            },
        )
        .switch(|c| c.edit.looping.auto),
        Action::new("transport.clear-loop", "Clear Loop", t, |c| {
            Outcome::command(TransportCommand::ClearLoop).with(manual(c))
        })
        .needs(|c| c.doc.loop_region.is_some(), "No loop has been set"),
        Action::new(
            "transport.loop-selection",
            "Loop the Selection",
            t,
            loop_selection,
        )
        .needs(|c| has_clip(c) || c.edit.selection.span().is_some(), "Select a clip first, or drag over a stretch of time"),
        Action::new("transport.toggle-metronome", "Metronome", t, |c| {
            Outcome::request(Request::Prefs(PrefsCommand::SetMetronome {
                on: !c.prefs.metronome,
            }))
            .saying(match c.prefs.metronome {
                true => "Metronome off",
                false => "Metronome on",
            })
        })
        .switch(|c| c.prefs.metronome),
        Action::new("transport.set-count-in", "Set Count-In…", t, |c| {
            let bars = c.number().unwrap_or(0.0).clamp(0.0, 8.0) as u32;
            Outcome::request(Request::Prefs(PrefsCommand::SetCountIn { bars }))
        })
        .asking(ActionParam::Number {
            prompt: "Count-in bars",
            default: Some(|c| c.prefs.count_in_bars as f64),
        }),
        Action::new("transport.cycle-count-in", "Cycle Count-In", t, |c| {
            // Off, one bar, two bars, four.
            let bars = match c.prefs.count_in_bars {
                0 => 1,
                1 => 2,
                2 => 4,
                _ => 0,
            };
            Outcome::request(Request::Prefs(PrefsCommand::SetCountIn { bars }))
                .saying(format!("Count-in: {}", many(bars, "bar")))
        }),
        Action::new("transport.quantize-recorded", "Quantize as It Is Recorded", t, |c| {
            let on = !c.prefs.quantize_recorded;
            Outcome::request(Request::Prefs(PrefsCommand::SetQuantizeRecorded { on })).saying(match on {
                true => "Notes go on the grid as they are recorded",
                false => "Notes are recorded as they are played",
            })
        })
        .switch(|c| c.prefs.quantize_recorded),
        Action::new("transport.keep-record-on", "Keep Record On After a Take", t, |c| {
            let on = !c.prefs.record_stays;
            Outcome::request(Request::Prefs(PrefsCommand::SetRecordStays { on })).saying(match on {
                true => "Record stays on until it is switched off: every Play records",
                false => "Record goes off with Stop, so that the next Play is to listen",
            })
        })
        .switch(|c| c.prefs.record_stays),
        Action::new("transport.set-metronome-level", "Set Metronome Level…", t, |c| {
            let db = c.number().unwrap_or(0.0) as f32;
            Outcome::request(Request::Prefs(PrefsCommand::SetMetronomeLevel { db }))
        })
        .asking(ActionParam::Number {
            prompt: "Metronome level, in decibels",
            default: Some(|c| f64::from(c.prefs.metronome_db)),
        }),
        Action::new("transport.panic", "MIDI Panic", t, |_| {
            Outcome::request(Request::Panic).saying("All notes off")
        }),
    ]);
}

/// Have a recording become this, over what is there.
/// Record, on or off. With no track armed it arms one, and disarms it again.
/// What is said when record is on and there is nothing for it to record on.
pub const NONE_ARMED: &str = "No track is armed, so nothing will be recorded: press R on one";

fn record(c: &mut Ctx) -> Outcome {
    let on = !c.transient.recording;
    let out = Outcome::request(Request::Record(on));
    let arm = |id, arm| TrackCommand::SetArm { id, arm }.into();
    match on {
        true => {
            // The button is lit, and while the song stands still nothing else happens.
            let begin = if c.transient.playing { "" } else { ": press Play to begin" };
            let armed: Vec<&str> =
                c.doc.tracks.iter().filter(|t| t.arm).map(|t| t.name.as_str()).collect();
            match (to_arm(c), &armed[..]) {
                (Some(t), _) => Outcome { commands: vec![arm(t.id, true)], ..out }
                    .with(Edit::Arming(Some(t.id)))
                    .saying(format!("{} is armed to record{begin}", t.name)),
                (None, []) => out
                    .with(Edit::Arming(None))
                    .saying(NONE_ARMED),
                (None, [one]) => out
                    .with(Edit::Arming(None))
                    .saying(format!("{one} is armed to record{begin}")),
                (None, all) => out
                    .with(Edit::Arming(None))
                    .saying(format!("{} are armed to record{begin}", many(all.len(), "track"))),
            }
        }
        false => {
            let armed = c.doc.tracks.iter().filter(|t| t.arm);
            let own = armed.map(|t| t.id).filter(|t| Some(*t) == c.edit.arming);
            Outcome { commands: own.map(|t| arm(t, false)).collect(), ..out }
        }
    }
}

/// The track that record was surely meant for when none is armed: the one
/// last touched, or the only one there is.
fn to_arm<'a>(c: &Ctx<'a>) -> Option<&'a Track> {
    let can = |t: &&Track| t.kind != TrackKind::Bus && !t.reference;
    let tracks = &c.doc.tracks;
    if tracks.iter().any(|t| t.arm) {
        return None;
    }
    let mut all = tracks.iter().filter(can);
    match c.track() {
        Some(id) => c.doc.track(id).filter(can),
        None => all.next().filter(|_| all.next().is_none()),
    }
}

fn set_passes(passes: Passes) -> Outcome {
    Outcome::request(Request::Prefs(PrefsCommand::SetPasses { passes })).saying(match passes {
        Passes::Takes => "Takes: what is recorded is heard, and what was there can be chosen again",
        Passes::Layers => "Layers: what is recorded sounds together with what is there",
        Passes::Replace => "Replace: what is recorded goes in place of what is there",
    })
}

/// Where the selection begins on the timeline: its earliest clip, else its
/// earliest note (clip start plus the note's place in it), else the selected
/// marker.
fn selection_start(c: &Ctx) -> Option<MusicalTime> {
    let clips = crate::ops::clips::of(c.doc, &c.edit.selection);
    if let Some(at) = clips.iter().map(|r| r.start).min() {
        return Some(at);
    }
    let notes = crate::ops::notes::of(c.doc, &c.edit.selection);
    let note = notes
        .iter()
        .filter_map(|g| {
            let clip = crate::ops::clips::find(c.doc, g.clip)?;
            Some(clip.start + g.first())
        })
        .min();
    note.or_else(|| {
        c.doc
            .markers
            .iter()
            .filter(|m| c.edit.selection.markers().contains(m.id))
            .map(|m| m.at)
            .min()
    })
}

fn go_to_bar(c: &mut Ctx) -> Outcome {
    let Some(bar) = c.number() else {
        return Outcome::refused("no bar given");
    };
    // Counted as the clock counts them, through every change of meter.
    let bar = bar.round().clamp(1.0, f64::from(u32::MAX)) as u32;
    Outcome::request(Request::Locate(c.doc.tempo.start_of_bar(bar)))
}

/// What "loop this" means right now, or nothing if it means nothing.
///
/// With clips selected the region is their extent; otherwise it is the bar the
/// playhead is in — the two things the phrase can mean, and neither of them is
/// an empty region.
///
/// One function because three callers have to agree: the toggle, the automatic
/// mode, and `transport.loop-selection`.
pub fn region_from(c: &Ctx) -> Option<(MusicalTime, MusicalTime)> {
    // A stretch of time picked out is the plainest "this" there is.
    if let Some(span) = c.edit.selection.span() {
        return Some(span);
    }
    let sel = clips(c);
    let (start, end) = match sel.is_empty() {
        false => (
            sel.iter()
                .map(|r| r.start)
                .min()
                .unwrap_or(MusicalTime::ZERO),
            sel.iter()
                .map(ops::clips::Ref::end)
                .max()
                .unwrap_or(MusicalTime::ZERO),
        ),
        true => {
            // The bar the playhead is in, wherever the meter changed before it.
            let tempo = &c.doc.tempo;
            let bar = tempo.bar_beat_at(c.playhead()).bar;
            (tempo.start_of_bar(bar), tempo.next_bar(c.playhead()))
        }
    };
    (end > start).then_some((start, end))
}

/// The cursor edit that says "a hand did this": automatic mode off.
///
/// Every manual loop edit carries it — that is what "manual changes untoggle
/// it" is, expressed once rather than at each site that could forget. The
/// *stash* is not set here; it is kept by [`EditState::prune`], which sees
/// every change to the document whoever made it.
///
/// [`EditState::prune`]: crate::EditState::prune
fn manual(c: &Ctx) -> Edit {
    Edit::Looping(crate::Looping {
        auto: false,
        ..c.edit.looping
    })
}

/// Set the loop, or clear it if one is already set.
///
/// Turning it back on returns to the region it had, not to a fresh one derived
/// from wherever the selection has since moved: a toggle that comes back
/// somewhere else is a toggle you cannot use to compare two things.
fn toggle_loop(c: &mut Ctx) -> Outcome {
    if c.doc.loop_region.is_some() {
        return Outcome::command(TransportCommand::ClearLoop).with(manual(c));
    }
    let region = c.edit.looping.stash.or_else(|| region_from(c));
    match region {
        Some((start, end)) => {
            Outcome::command(TransportCommand::SetLoop { start, end }).with(manual(c))
        }
        None => Outcome::refused("nothing to loop"),
    }
}

fn loop_selection(c: &mut Ctx) -> Outcome {
    if let Some((start, end)) = c.edit.selection.span() {
        return Outcome::command(TransportCommand::SetLoop { start, end }).with(manual(c));
    }
    let sel = clips(c);
    let start = sel
        .iter()
        .map(|r| r.start)
        .min()
        .unwrap_or(MusicalTime::ZERO);
    let end = sel
        .iter()
        .map(ops::clips::Ref::end)
        .max()
        .unwrap_or(MusicalTime::ZERO);
    match end > start {
        true => Outcome::command(TransportCommand::SetLoop { start, end }).with(manual(c)),
        false => Outcome::refused("the selection has no length"),
    }
}
