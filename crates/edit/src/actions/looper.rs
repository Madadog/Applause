//! **`looper.*`** — the looper, from the keyboard, a foot switch or a menu.
//!
//! Every verb is about one slot: the one the looper's cursor is on, which is
//! the selected track's, in the row [`EditState::slot`](crate::EditState::slot)
//! says. The verbs for everything at once say so.

use applause_model::command::Category;
use applause_model::ids::TrackId;
use applause_model::looper::SLOTS;
use applause_model::track::TrackKind;
use applause_session::{LoopAsk, Tweak};

use super::{clips, has_clip};
use crate::action::{Action, Ctx, Edit, Outcome, Registry, Request};

const NO_TRACK: &str = "Select a track that is no bus first";
const NO_LOOP: &str = "There is no loop in this slot of the selected track";

pub fn install(r: &mut Registry) {
    let k = Category::Transport;
    let new = |id, title, resolve| Action::new(id, title, k, resolve);
    r.extend([
        new("looper.press", "Looper: Record, Play, Overdub", |c| {
            ask(c, |track, slot| LoopAsk::Press { track, slot })
        })
        .needs(can_loop, NO_TRACK),
        new("looper.launch", "Looper: Play from the Top", |c| {
            ask(c, |track, slot| LoopAsk::Launch { track, slot })
        })
        .needs(has_loop, NO_LOOP),
        new("looper.overdub", "Looper: Start or Stop Overdubbing", |c| {
            ask(c, |track, _| LoopAsk::Overdub(track))
        })
        .needs(can_loop, NO_TRACK),
        new("looper.stop", "Looper: Stop the Track", |c| {
            ask(c, |track, _| LoopAsk::Stop(Some(track)))
        })
        .needs(can_loop, NO_TRACK),
        new("looper.mute", "Looper: Mute the Track's Loop", |c| {
            ask(c, |track, _| LoopAsk::Mute(track))
        })
        .needs(can_loop, NO_TRACK),
        new("looper.fade", "Looper: Fade the Track Out", |c| {
            ask(c, |track, _| LoopAsk::Fade(Some(track)))
        })
        .needs(can_loop, NO_TRACK),
    ]);
    r.extend([
        new("looper.stop-all", "Looper: Stop Everything", |_| {
            run(LoopAsk::Stop(None))
        }),
        new("looper.fade-all", "Looper: Fade Everything Out", |_| {
            run(LoopAsk::Fade(None))
        }),
        new("looper.scene", "Looper: Play This Scene", |c| {
            run(LoopAsk::Scene(c.edit.slot))
        })
        .needs(has_any, "There is no loop in the looper yet"),
        new("looper.next-slot", "Looper: Next Slot", |c| step(c, 1)),
        new("looper.previous-slot", "Looper: Previous Slot", |c| {
            step(c, -1)
        }),
    ]);
    r.extend([
        tweak("looper.step-back", "Looper: Take Back the Last Layer"),
        tweak("looper.step-forward", "Looper: Put the Layer Back"),
        tweak("looper.half-length", "Looper: Half as Long"),
        tweak("looper.double-length", "Looper: Twice as Long"),
        tweak("looper.half-speed", "Looper: Half Speed"),
        tweak("looper.double-speed", "Looper: Double Speed"),
        tweak("looper.reverse", "Looper: Backwards"),
        tweak("looper.clear", "Looper: Clear the Slot"),
    ]);
    r.extend([
        new("looper.put", "Looper: Put the Loop at the Playhead", |c| {
            let at = c.playhead();
            ask(c, |track, slot| LoopAsk::Put {
                track,
                slot,
                layer: None,
                onto: None,
                at,
                laps: 1,
            })
        })
        .needs(has_loop, NO_LOOP),
        new(
            "looper.put-playing",
            "Looper: Put What Is Playing at the Playhead",
            |_| run(LoopAsk::PutPlaying),
        )
        .needs(has_any, "There is no loop in the looper yet"),
        new("looper.capture", "Looper: Capture the Performance", |_| {
            run(LoopAsk::Capture)
        })
        .needs(has_any, "There is no loop in the looper yet"),
        new("looper.send", "Send to the Looper", send)
            .when(can_send)
            .or_say(|_| Some("Select some clips, or set the loop around them")),
    ]);
    r.extend([
        slot("looper.slot-1", "Looper: Slot 1", |c| nth(c, 0)),
        slot("looper.slot-2", "Looper: Slot 2", |c| nth(c, 1)),
        slot("looper.slot-3", "Looper: Slot 3", |c| nth(c, 2)),
        slot("looper.slot-4", "Looper: Slot 4", |c| nth(c, 3)),
        slot("looper.slot-5", "Looper: Slot 5", |c| nth(c, 4)),
        slot("looper.slot-6", "Looper: Slot 6", |c| nth(c, 5)),
    ]);
}

fn slot(id: &'static str, title: &'static str, resolve: fn(&mut Ctx) -> Outcome) -> Action {
    Action::new(id, title, Category::Transport, resolve).needs(can_loop, NO_TRACK)
}

/// What each of the verbs that change a loop does to it.
const TWEAKS: &[(&str, Tweak)] = &[
    ("looper.step-back", Tweak::StepBack),
    ("looper.step-forward", Tweak::StepForward),
    ("looper.half-length", Tweak::HalfLength),
    ("looper.double-length", Tweak::DoubleLength),
    ("looper.half-speed", Tweak::HalfSpeed),
    ("looper.double-speed", Tweak::DoubleSpeed),
    ("looper.reverse", Tweak::Reverse),
    ("looper.clear", Tweak::Clear),
];

/// The verb that does `how`, for a menu on the loop itself.
pub fn verb_of(how: Tweak) -> &'static str {
    let mut all = TWEAKS.iter();
    all.find(|t| t.1 == how).map_or("", |t| t.0)
}

fn tweak(id: &'static str, title: &'static str) -> Action {
    macro_rules! of {
        ($how:expr) => {
            |c| {
                ask(c, |track, slot| LoopAsk::Tweak {
                    track,
                    slot,
                    how: $how,
                })
            }
        };
    }
    let how = TWEAKS.iter().find(|t| t.0 == id).map(|t| t.1);
    let resolve: fn(&mut Ctx) -> Outcome = match how.unwrap_or(Tweak::Clear) {
        Tweak::StepBack => of!(Tweak::StepBack),
        Tweak::StepForward => of!(Tweak::StepForward),
        Tweak::HalfLength => of!(Tweak::HalfLength),
        Tweak::DoubleLength => of!(Tweak::DoubleLength),
        Tweak::HalfSpeed => of!(Tweak::HalfSpeed),
        Tweak::DoubleSpeed => of!(Tweak::DoubleSpeed),
        Tweak::Reverse => of!(Tweak::Reverse),
        Tweak::Clear => of!(Tweak::Clear),
    };
    // A recording being made can be taken back, and is not in the document yet.
    let action = Action::new(id, title, Category::Transport, resolve);
    match how {
        Some(Tweak::StepBack | Tweak::Clear) => action.needs(can_loop, NO_TRACK),
        _ => action.needs(has_loop, NO_LOOP),
    }
}

fn run(ask: LoopAsk) -> Outcome {
    Outcome::request(Request::Looper(ask))
}

/// Ask it of the slot the cursor is on.
fn ask(c: &Ctx, f: impl FnOnce(TrackId, usize) -> LoopAsk) -> Outcome {
    match c.track() {
        Some(track) => run(f(track, c.edit.slot)),
        None => Outcome::refused("no track selected"),
    }
}

fn nth(c: &mut Ctx, slot: usize) -> Outcome {
    ask(c, |track, _| LoopAsk::Press { track, slot }).with(Edit::Slot(slot))
}

fn step(c: &Ctx, by: isize) -> Outcome {
    let to = c.edit.slot.saturating_add_signed(by).min(SLOTS - 1);
    Outcome::edit(Edit::Slot(to))
}

fn can_loop(c: &Ctx) -> bool {
    let track = c.track().and_then(|id| c.doc.track(id));
    track.is_some_and(|t| t.kind != TrackKind::Bus)
}

fn has_loop(c: &Ctx) -> bool {
    let track = c.track().and_then(|id| c.doc.track(id));
    track.is_some_and(|t| t.loop_in(c.edit.slot).is_some())
}

fn has_any(c: &Ctx) -> bool {
    c.doc.tracks.iter().any(|t| !t.loops.is_empty())
}

fn can_send(c: &Ctx) -> bool {
    has_clip(c) || c.doc.loop_region.is_some()
}

/// The selected clips; or with none, what is in the song's loop, on the
/// selected tracks or on all of them.
fn send(c: &mut Ctx) -> Outcome {
    let picked = clips(c);
    if !picked.is_empty() {
        let clips = picked.iter().map(|r| (r.track, r.id)).collect();
        return run(LoopAsk::Send { clips, to: None });
    }
    let Some((from, until)) = c.doc.loop_region else {
        return Outcome::refused("select some clips, or set the loop around them");
    };
    let mut tracks = super::tracks(c);
    if tracks.is_empty() {
        tracks = c.doc.tracks.iter().map(|t| t.id).collect();
    }
    run(LoopAsk::SendRange {
        tracks,
        from,
        until,
    })
}
