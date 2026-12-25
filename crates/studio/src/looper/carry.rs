//! **Loops and clips from hand to hand**: a loop dragged to the timeline is
//! clips, and clips dragged to a slot are a loop.
//!
//! | dragged | onto a slot | onto the timeline |
//! |---|---|---|
//! | a loop | it moves there, or with Ctrl a copy of it | a lap of it, as a clip |
//! | a layer of one (Alt) | — | the layer alone, as a clip |
//! | clips | a loop of them, and they stay where they are | they move, as ever |
//! | an audio file | a loop of it, on an audio track | as [`crate::sidebar`] |
//! | a MIDI file, a loop of the library | a loop of it, on a MIDI track | as [`crate::sidebar`] |
//!
//! A drag is one window's: to bring something into or out of a looper in its
//! own window there is "Send to the Looper" in a clip's menu and "To the
//! timeline" in a slot's.

use egui::{vec2, Align2, Context, FontId, Id, Rect, Stroke, StrokeKind, Ui};

use applause_model::ids::TrackId;
use applause_model::track::{Track, TrackKind};
use applause_session::LoopAsk;
use applause_time::MusicalTime;

use crate::intent::Intent;
use crate::sidebar::Onto;
use crate::theme;

/// A loop in somebody's hand.
#[derive(Clone, Debug, PartialEq)]
pub struct Carried {
    pub track: TrackId,
    pub slot: usize,
    /// One of its layers, alone.
    pub layer: Option<usize>,
    pub audio: bool,
    pub len: MusicalTime,
    pub name: String,
}

/// The loop that is being dragged, if one is.
pub fn dragging(ctx: &Context) -> Option<std::sync::Arc<Carried>> {
    egui::DragAndDrop::payload::<Carried>(ctx)
}

/// It, if it was let go this frame. Only for whoever is under the pointer and
/// would take it.
pub fn released(ctx: &Context) -> Option<Carried> {
    let up = ctx.input(|i| i.pointer.any_released());
    let it = up.then(|| egui::DragAndDrop::take_payload::<Carried>(ctx));
    it.flatten().map(|c| (*c).clone())
}

type Slots = Vec<(Rect, TrackId, usize)>;

/// Where this window's slots are, for a drag that began somewhere else. Kept
/// apart for each window: places in one mean nothing in another.
fn key(ctx: &Context) -> Id {
    Id::new(("looper-slots", ctx.viewport_id()))
}

/// Before anything else in a frame: there are no slots, until some are drawn.
pub fn forget(ctx: &Context) {
    let key = key(ctx);
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Slots>(key).clear());
}

pub(super) fn remember(ui: &Ui, r: Rect, track: TrackId, slot: usize) {
    let seen = r.intersect(ui.clip_rect());
    let it = (seen, track, slot);
    let key = key(ui.ctx());
    ui.data_mut(|d| d.get_temp_mut_or_default::<Slots>(key).push(it));
}

/// The slot the pointer is over, and where it is drawn.
pub fn under(ctx: &Context) -> Option<(Rect, TrackId, usize)> {
    let p = ctx.input(|i| i.pointer.latest_pos())?;
    let key = key(ctx);
    ctx.data(|d| {
        let all = d.get_temp::<Slots>(key)?;
        all.into_iter().find(|(r, ..)| r.contains(p))
    })
}

/// Show that letting go here does something, and what.
pub fn light(ctx: &Context, r: Rect, says: &str) {
    let layer = egui::LayerId::new(egui::Order::Foreground, Id::new("looper-drop"));
    let p = ctx.layer_painter(layer);
    p.rect_filled(r, 4.0, theme::selected().gamma_multiply(0.18));
    let edge = Stroke::new(2.0, theme::selected());
    p.rect_stroke(r, 4.0, edge, StrokeKind::Inside);
    let font = FontId::proportional(11.5);
    let galley = p.layout_no_wrap(says.to_string(), font, theme::text());
    let back = Align2::CENTER_BOTTOM.anchor_size(
        r.center_bottom() - vec2(0.0, 4.0),
        galley.size() + vec2(10.0, 4.0),
    );
    p.rect_filled(back, 3.0, theme::void());
    p.galley(back.min + vec2(5.0, 2.0), galley, theme::text());
}

/// Anything that can go in a slot, over one: light it up, and take it when it
/// is let go.
pub(super) fn onto_slot(ui: &Ui, r: Rect, t: &Track, slot: usize) -> Vec<Intent> {
    let ctx = ui.ctx();
    let over = ctx.input(|i| i.pointer.latest_pos());
    let seen = r.intersect(ui.clip_rect());
    if !over.is_some_and(|p| seen.contains(p)) {
        return Vec::new();
    }
    let refuse = || ctx.set_cursor_icon(egui::CursorIcon::NoDrop);
    if let Some(what) = dragging(ctx) {
        let same = (what.track, what.slot) == (t.id, slot);
        if same {
            return Vec::new();
        }
        if what.layer.is_some() || what.audio != (t.kind == TrackKind::Audio) {
            refuse();
            return Vec::new();
        }
        let copy = ctx.input(|i| i.modifiers.command);
        ctx.set_cursor_icon(match copy {
            true => egui::CursorIcon::Copy,
            false => egui::CursorIcon::Grabbing,
        });
        light(ctx, r, if copy { "Copy here" } else { "Move here" });
        let Some(what) = released(ctx) else {
            return Vec::new();
        };
        let from = (what.track, what.slot);
        let to = (t.id, slot);
        return vec![LoopAsk::Move { from, to, copy }.into()];
    }
    let Some(what) = crate::sidebar::dragging(ctx) else {
        return Vec::new();
    };
    let onto = Onto::Slot { track: t.id, slot };
    if !crate::sidebar::loops(&what, t.kind) {
        refuse();
        return Vec::new();
    }
    ctx.set_cursor_icon(egui::CursorIcon::Copy);
    light(ctx, r, "Loop this");
    match crate::sidebar::released(ctx) {
        Some(what) => vec![Intent::Drop { what, onto }],
        None => Vec::new(),
    }
}
