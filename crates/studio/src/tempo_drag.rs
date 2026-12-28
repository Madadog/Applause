//! **A tempo dragged by its number**, in the transport bar and on the tempo
//! lane.
//!
//! Up is faster: a beat a minute for every two points, in whole ones, and with
//! Shift a tenth of that in tenths, as the other numbers of the program go. A
//! drag is one undo entry.
//!
//! # Not every frame
//!
//! A change of tempo puts every note of the song on another sample, so it is
//! the one drag that has the whole song prepared again. In a big one that takes
//! longer than a frame. So the number follows the hand and the song follows the
//! number, as soon as it can without taking more than about a [`SHARE`]th of the
//! time, and in any case where the hand lets go.

use egui::{Response, Ui};

use applause_edit::actions::tempo::{FASTEST, SLOWEST};
use applause_model::tempo::TempoCommand;
use applause_time::MusicalTime;

use crate::intent::Intent;

/// Beats a minute for a point of the pointer.
const SPEED: f64 = 0.5;

/// What Shift leaves of that.
const FINE: f64 = 0.1;

/// The song is given one part in so many of the time while a tempo is dragged.
const SHARE: f64 = 4.0;

/// The least and the most seconds between one tempo the song is given and the
/// next.
const APART: (f64, f64) = (1.0 / 30.0, 0.5);

/// A tempo in a hand.
#[derive(Clone, Copy)]
struct Held {
    /// The change of tempo it belongs to.
    at: MusicalTime,
    /// Where the hand has it, before it is rounded.
    bpm: f64,
    /// What it shows.
    shown: f64,
    /// What the song was given last, and when.
    given: f64,
    when: f64,
    /// How long that took, once it is known.
    took: Option<f64>,
    /// Whether the undo entry is there.
    opened: bool,
}

/// One frame of a drag on `resp`, which shows `bpm`, the tempo of the change at
/// `at`: what it is to show, and what comes of it. `up` is how far the hand went
/// since the last frame.
pub fn drag(ui: &Ui, resp: &Response, at: MusicalTime, bpm: f64, up: f32) -> (f64, Option<Intent>) {
    let id = resp.id.with("tempo-held");
    let (now, fine) = ui.input(|i| (i.time, i.modifiers.shift));
    if resp.drag_started() {
        let held = Held {
            at,
            bpm,
            shown: bpm,
            given: bpm,
            when: f64::NEG_INFINITY,
            took: None,
            opened: false,
        };
        ui.data_mut(|d| d.insert_temp(id, held));
    }
    let Some(mut held) = ui.data(|d| d.get_temp::<Held>(id)) else {
        return (bpm, None);
    };
    if !resp.dragged() && !resp.drag_stopped() {
        // Let go of where nobody was looking.
        ui.data_mut(|d| d.remove::<Held>(id));
        return (bpm, None);
    }

    let (speed, steps) = if fine {
        (SPEED * FINE, 10.0)
    } else {
        (SPEED, 1.0)
    };
    if up != 0.0 {
        held.bpm = (held.bpm + f64::from(up) * speed).clamp(SLOWEST, FASTEST);
        held.shown = (held.bpm * steps).round() / steps;
    }
    // The frame after one that gave the song a tempo comes when that is done.
    let since = now - held.when;
    let took = *held.took.get_or_insert(since);
    let wait = (took * SHARE).clamp(APART.0, APART.1);

    let stopped = resp.drag_stopped();
    let dropped = stopped && crate::keys::abandoned(ui.ctx());
    let mut out = None;
    if held.shown != held.given && !dropped {
        if stopped || since >= wait {
            let (at, bpm) = (held.at, held.shown);
            let cmds = vec![TempoCommand::SetSegment { at, bpm }.into()];
            out = Some(match held.opened {
                true => Intent::Amend(cmds),
                false => Intent::Command(cmds),
            });
            held = Held {
                given: bpm,
                when: now,
                took: None,
                opened: true,
                ..held
            };
        } else {
            let left = std::time::Duration::from_secs_f64(wait - since);
            ui.ctx().request_repaint_after(left);
        }
    }
    ui.data_mut(|d| match stopped {
        true => d.remove::<Held>(id),
        false => {
            d.insert_temp(id, held);
        }
    });
    (held.shown, out)
}

/// The tempo `resp` shows while it is held, for whoever draws it before the
/// hand is asked where it is.
pub fn held(ui: &Ui, id: egui::Id) -> Option<f64> {
    let held = ui.data(|d| d.get_temp::<Held>(id.with("tempo-held")));
    held.map(|h| h.shown)
}
