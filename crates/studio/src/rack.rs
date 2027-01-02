//! **The processor box** — a track's instrument and its insert chain, at the
//! top of its mixer strip; and the master channel's effects, at the top of its.
//!
//! # A slot is a position, an editor is an identity
//!
//! The model draws that line already ([`PluginSlot`] vs `ProcessorId`) and this
//! surface is where it becomes visible. Everything a *row* does — bypass,
//! remove, reorder — names a slot, because "the second insert" is what the user
//! is pointing at. The editor a row opens names the `ProcessorId`, because a
//! window must survive the chain being reordered underneath it.
//!
//! # A split has its parts under it
//!
//! Under a [split](applause_model::split) there is a line for each part of the
//! sound, in that part's colour, and under that the effects that are on it, set
//! in a little. The line is what a part with nothing on it is clicked or dropped
//! on, and a drop anywhere among a part's effects is into that part.
//!
//! # Why every strip's box is the same height
//!
//! A console is read across: faders at different heights are much harder to
//! scan than a little wasted space. So the box is sized once from the longest
//! chain in the session ([`rows_for`]) and every strip gets that. It grows as
//! plugins are added, up to [`MAX_ROWS`], after which the chain scrolls rather
//! than squeeze the fader.

use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke, Ui, Vec2};

use applause_edit::ops::{self, plugins::Dest};
use applause_edit::Selection;
use applause_model::automation::AutomationTarget;
use applause_model::document::Document;
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{PluginCommand, PluginInstance, PluginSlot};
use applause_model::split::Within;
use applause_model::track::{Track, TrackKind};

use crate::apart::Marks;
use crate::intent::Intent;
use crate::theme;

/// One slot's height. Small: this is a list of names, and the strip's space
/// belongs to the fader.
pub const ROW_H: f32 = 13.0;
/// The gap between the box and what is under it.
pub const PAD: f32 = 2.0;
/// The fewest slots a box shows, so a session with no plugins still has
/// somewhere to click.
pub const MIN_ROWS: usize = 3;
/// How much wheel makes one row. A notch is about 50 points on most mice, and
/// `smooth_scroll_delta` reports a flick across many frames — see the accrual
/// in [`Rack::show`].
const NOTCH: f32 = 40.0;
/// The most it shows before the chain scrolls inside it — unless the split
/// between the box and the fader is dragged lower, up to [`USER_MAX_ROWS`].
pub const MAX_ROWS: usize = 8;
/// The most rows dragging the split can give the box.
pub const USER_MAX_ROWS: usize = 32;
/// How far what is in a split is set in, for every split it is in.
const INSET: f32 = 5.0;
/// The bypass dot's radius.
const DOT: f32 = 2.5;

/// One slot row's widget id.
///
/// Absolute rather than derived from the enclosing `Ui`: a track has exactly
/// one processor box, so `(track, index)` already names the row uniquely, and
/// an id that does not depend on where the box was drawn is one a drop can
/// look up (`slot_at`) and a test can find.
pub fn slot_id(track: TrackId, index: usize) -> egui::Id {
    egui::Id::new(("rack-slot", track.get(), index))
}

/// How tall a box with `rows` slots is.
pub fn height(rows: usize) -> f32 {
    rows as f32 * ROW_H + PAD
}

/// How many slots every strip's box should show, for this document.
///
/// The longest chain plus its empty slot, so there is always somewhere to add
/// the next plugin without scrolling first.
pub fn rows_for(doc: &Document) -> usize {
    doc.strips()
        .map(|t| slots(t).len())
        .max()
        .unwrap_or(0)
        .clamp(MIN_ROWS, MAX_ROWS)
}

/// What a line of a box is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum What {
    Slot(PluginSlot),
    /// The head of a part of a split.
    Part(Within),
}

/// A line of a box, and how many splits what it shows is in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Line {
    what: What,
    depth: usize,
}

impl Line {
    fn slot(self) -> Option<PluginSlot> {
        match self.what {
            What::Slot(slot) => Some(slot),
            What::Part(_) => None,
        }
    }
}

/// What a track's box lists, top to bottom: its instrument (if it can have
/// one), each insert, and one empty slot to add to — a position in the same
/// column as the others, clicked like any other.
fn slots(track: &Track) -> Vec<Line> {
    let mut out = Vec::with_capacity(track.fx.len() + 2);
    let on_strip = |slot| Line { what: What::Slot(slot), depth: 0 };
    let all = || (0..track.fx.len()).map(PluginSlot::Fx);
    out.extend(all().filter(|s| for_notes(track, *s)).map(on_strip));
    if track.kind == TrackKind::Midi {
        out.push(on_strip(PluginSlot::Instrument));
    }
    chain(track, None, 0, &mut out);
    out.push(on_strip(PluginSlot::Fx(track.fx.len())));
    out
}

/// The effects right in `within`, and under each split its parts: those it has,
/// and those it has no more but that there is still something on.
fn chain(track: &Track, within: Option<Within>, depth: usize, out: &mut Vec<Line>) {
    for i in track.row_of(within) {
        let slot = PluginSlot::Fx(i);
        if for_notes(track, slot) {
            continue;
        }
        out.push(Line { what: What::Slot(slot), depth });
        let p = &track.fx[i];
        for part in 0..p.plugin.parts() as u8 {
            let w = Within { split: p.id, part };
            let used = crate::faces::split::part_name(p, part).is_some();
            if used || track.row_of(Some(w)).next().is_some() {
                out.push(Line { what: What::Part(w), depth: depth + 1 });
                chain(track, Some(w), depth + 1, out);
            }
        }
    }
}

/// What a part of a split is called, and whether it is one the split has now.
fn part_of(track: &Track, w: Within) -> (String, bool) {
    let split = track.fx.iter().find(|p| p.id == w.split);
    match split.and_then(|p| crate::faces::split::part_name(p, w.part)) {
        Some(name) => (name.into(), true),
        None => (format!("Part {}", w.part + 1), false),
    }
}

/// Whether what is in a slot is an effect for notes, which is drawn where it
/// works: over the instrument.
fn for_notes(track: &Track, slot: PluginSlot) -> bool {
    filled(track, slot).is_some_and(|i| i.plugin.shapes_notes())
}

/// What sits in a slot, if anything.
fn filled(track: &Track, slot: PluginSlot) -> Option<&PluginInstance> {
    match slot {
        PluginSlot::Instrument => track.instrument.as_ref(),
        PluginSlot::Fx(i) => track.fx.get(i),
    }
}

/// A processor on the end of the pointer: the drag-and-drop payload a row
/// sets, which every strip's box can take.
#[derive(Clone, PartialEq, Debug)]
pub struct Carried {
    pub track: TrackId,
    pub slot: PluginSlot,
    pub name: String,
}

/// A processor dropped somewhere it can go: the app turns this into
/// [`ops::plugins::carry`](applause_edit::ops::plugins::carry).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Carry {
    pub from_track: TrackId,
    pub from: PluginSlot,
    pub to_track: TrackId,
    pub to: Dest,
    /// Shift held at the drop: a copy, and the original stays.
    pub copy: bool,
}

/// Whether the hand is copying rather than moving: Shift, as for a clip or
/// a note.
pub(crate) fn copying(ui: &Ui) -> bool {
    ui.input(|i| i.modifiers.shift)
}

/// One track's processor box.
pub struct Rack<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    pub track: TrackId,
    /// How many slots to draw, from [`rows_for`] — the same for every strip.
    pub rows: usize,
    /// The first slot on screen, when the chain is longer than the box.
    pub scroll: usize,
    /// What is wrong with whom, so a plugin that is not playing does not look as
    /// if it were.
    pub marks: &'a Marks,
    /// Processors with an editor open, drawn lit.
    pub open: &'a [ProcessorId],
    /// Where a slot's presets are kept, or `None` to offer none.
    pub presets: Option<&'a crate::presets::Library>,
}

/// What a click on the box asked for, beyond what an [`Intent`] can say: how
/// the boxes themselves are to be drawn, and what was dropped on one.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Asked {
    pub intents: Vec<Intent>,
    /// Scroll this track's chain to start here.
    pub scroll: Option<(TrackId, usize)>,
    /// Show this many slots in every box — the split between the boxes and
    /// the faders, dragged. `Some(None)` goes back to fitting the longest
    /// chain.
    pub rows: Option<Option<usize>>,
    /// A processor dropped on this box.
    pub carry: Option<Carry>,
}

impl Asked {
    /// Fold another box's answer into this one. The mixer draws one per strip
    /// and hands the frame back at once; a later strip would win a conflict,
    /// though only one box is ever under the pointer.
    pub fn absorb(&mut self, other: Asked) {
        self.intents.extend(other.intents);
        self.scroll = other.scroll.or(self.scroll.take());
        self.rows = other.rows.or(self.rows.take());
        self.carry = other.carry.or(self.carry.take());
    }
}

impl Rack<'_> {
    pub fn show(self, ui: &mut Ui, rect: Rect) -> Asked {
        let mut out = Asked::default();
        let Some(track) = self.doc.track(self.track) else {
            return out;
        };

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, theme::slot());

        let all = slots(track);
        // Clamped: removing the last inserts while the box is scrolled to the
        // bottom would otherwise leave it looking at nothing.
        let first = self.scroll.min(all.len().saturating_sub(self.rows));
        let shown = all.iter().copied().enumerate().skip(first).take(self.rows);

        let band_of = |n: usize| {
            Rect::from_min_size(
                pos2(rect.min.x + 1.0, rect.min.y + 1.0 + n as f32 * ROW_H),
                vec2(rect.width() - 2.0, ROW_H - 1.0),
            )
        };
        let mut bands = Vec::with_capacity(self.rows);
        for (n, (index, line)) in shown.enumerate() {
            let mut band = band_of(n);
            // A line in its colour down the side of a part and what is on it.
            for k in 0..line.depth {
                let up = all[..=index].iter().rev().find_map(|l| match l.what {
                    What::Part(w) if l.depth == k + 1 => Some(w.part),
                    _ => None,
                });
                let ink = crate::faces::split::part_colour(up.unwrap_or(0));
                let x = band.min.x + k as f32 * INSET + 1.0;
                p.vline(x, rect.min.y + n as f32 * ROW_H..=band.max.y, Stroke::new(2.0, ink));
            }
            band.min.x += line.depth as f32 * INSET;
            match line.what {
                What::Slot(slot) => {
                    self.row(ui, band, track, slot, index, &mut out);
                }
                What::Part(w) => self.head(ui, band, track, w, index, &mut out),
            }
            bands.push((line, band));
        }

        // A processor being carried: drawn last, so over every row.
        if let Some(c) = egui::DragAndDrop::payload::<Carried>(ui.ctx()) {
            out.carry = self.carried(ui, rect, track, &bands, &c);
        }

        // The wheel scrolls the chain when there is more of it than fits —
        // over the box as a whole, not per row. Three rules:
        //
        // * **Not with a modifier held**: ctrl+wheel is the console's zoom.
        // * **One step per notch, not per frame**: `smooth_scroll_delta` stays
        //   nonzero for many frames after one trackpad flick, so it accumulates.
        // * **Only when there is somewhere to go**, because reading an input
        //   does not consume it, and the console's own `ScrollArea` sees the
        //   same wheel.
        let hidden = all.len().saturating_sub(self.rows);
        if hidden > 0 && ui.rect_contains_pointer(rect) {
            let (dy, mods) = ui.input(|i| (i.smooth_scroll_delta.y, i.modifiers));
            if !mods.any() && dy != 0.0 {
                let key = egui::Id::new(("rack-wheel", self.track.get()));
                let acc: f32 = ui.data(|d| d.get_temp(key).unwrap_or(0.0)) + dy;
                let steps = (acc / NOTCH) as i32;
                ui.data_mut(|d| d.insert_temp(key, acc - steps as f32 * NOTCH));
                if steps != 0 {
                    let at = (first as i32 - steps).clamp(0, hidden as i32);
                    out.scroll = Some((self.track, at as usize));
                }
            }
        }
        // A chain longer than the box says so, with two marks rather than a
        // scrollbar the narrow box has no room for.
        if hidden > 0 {
            let p = ui.painter_at(rect);
            if first > 0 {
                p.text(
                    pos2(rect.max.x - 3.0, rect.min.y),
                    Align2::RIGHT_TOP,
                    "▴",
                    egui::FontId::proportional(8.0),
                    theme::text_dim(),
                );
            }
            if first < hidden {
                p.text(
                    pos2(rect.max.x - 3.0, rect.max.y - 8.0),
                    Align2::RIGHT_TOP,
                    "▾",
                    egui::FontId::proportional(8.0),
                    theme::text_dim(),
                );
            }
        }
        out
    }

    /// The head of a part of a split: its name, and somewhere to click to put
    /// something on it.
    fn head(&self, ui: &Ui, band: Rect, track: &Track, w: Within, index: usize, out: &mut Asked) {
        let resp = ui.interact(band, slot_id(self.track, index), Sense::click());
        let (name, used) = part_of(track, w);
        crate::a11y::button(&resp, format!("Add to {name}"));
        let p = ui.painter_at(band);
        let lit = resp.hovered();
        if lit {
            p.rect_filled(band, 1.0, theme::row_focus());
        }
        let ink = match (used, lit) {
            (false, _) => theme::text_dim(),
            (_, true) => theme::text(),
            _ => crate::faces::split::part_colour(w.part).lerp_to_gamma(theme::text(), 0.35),
        };
        let small = || FontId::proportional(8.5);
        let at = band.left_center() + vec2(3.0, 0.0);
        p.text(at, Align2::LEFT_CENTER, &name, small(), ink);
        let at = band.right_center() - vec2(4.0, 0.0);
        p.text(at, Align2::RIGHT_CENTER, "+", small(), if lit { ink } else { theme::text_dim() });
        if resp.clicked() {
            out.intents.push(Intent::FillPart(self.track, w));
        }
        resp.context_menu(|ui| {
            if ui.button("Insert…").clicked() {
                out.intents.push(Intent::FillPart(self.track, w));
                ui.close();
            }
        });
        resp.on_hover_text(match used {
            true => format!("{name}: click to add an effect that works on this part of the sound only"),
            false => format!("{name}: the split has no such part now, so what is here is not heard"),
        });
    }

    /// One slot. Returns its response so the caller can find the drop target.
    fn row(
        &self,
        ui: &mut Ui,
        band: Rect,
        track: &Track,
        slot: PluginSlot,
        index: usize,
        out: &mut Asked,
    ) -> egui::Response {
        let id = slot_id(self.track, index);
        let resp = ui.interact(band, id, Sense::click_and_drag());
        let p = ui.painter_at(band);
        let instance = filled(track, slot);

        let trouble = instance.and_then(|i| self.marks.trouble(i.id));
        let fill = match (instance, trouble) {
            (None, _) => theme::slot(),
            (Some(_), Some(_)) => theme::slot_missing(),
            (Some(i), _) if i.bypass => theme::slot_bypass(),
            (Some(_), _) if slot == PluginSlot::Instrument => theme::slot_instrument(),
            _ if for_notes(track, slot) => for_notes_colour(),
            _ => theme::slot_fx(),
        };
        p.rect_filled(band, 1.0, fill);
        if instance.is_some_and(|i| self.open.contains(&i.id)) {
            p.rect_stroke(
                band,
                1.0,
                Stroke::new(1.0, theme::selected()),
                egui::StrokeKind::Inside,
            );
        }

        match instance {
            None => {
                p.text(
                    band.left_center() + vec2(4.0, 0.0),
                    Align2::LEFT_CENTER,
                    match slot {
                        PluginSlot::Instrument => "+ instrument",
                        PluginSlot::Fx(_) => "+ insert",
                    },
                    FontId::proportional(9.0),
                    theme::text_dim(),
                );
                if resp.clicked() {
                    out.intents.push(Intent::Fill(self.track, slot));
                }
            }
            Some(i) => {
                // The bypass dot is its own hit target inside the row: toggling
                // a plugin off is the thing done most often to one.
                let dot = Rect::from_center_size(
                    pos2(band.min.x + 6.0, band.center().y),
                    Vec2::splat(ROW_H - 2.0),
                );
                let hit = ui.interact(dot, id.with("bypass"), Sense::click());
                // What is heard: the lane where the transport is, if a lane
                // has the bypass, and then a click flips the lane from there.
                let target = AutomationTarget::PluginBypass { processor: i.id };
                let (value, driven) = track
                    .reads(target, crate::auto::now(ui.ctx()))
                    .unwrap_or((0.0, false));
                let out_of_circuit = value >= 0.5;
                p.circle_filled(
                    dot.center(),
                    DOT,
                    match (out_of_circuit, driven) {
                        (true, _) => theme::text_dim(),
                        (false, true) => theme::lane_curve(),
                        (false, false) => theme::meter(),
                    },
                );
                if driven {
                    p.circle_stroke(dot.center(), DOT + 1.5, Stroke::new(1.0, theme::lane_curve()));
                }
                if hit.clicked() {
                    out.intents
                        .push(Intent::Command(vec![PluginCommand::SetBypass {
                            track: self.track,
                            slot,
                            bypass: !out_of_circuit,
                        }
                        .into()]));
                }
                hit.context_menu(|ui| {
                    let has = track.lanes.iter().any(|l| l.target == target);
                    let row = match has {
                        true => "Show Bypass Automation",
                        false => "Automate Bypass",
                    };
                    if ui.button(row).clicked() {
                        out.intents.push(Intent::Automate(self.track, target));
                        ui.close();
                    }
                });

                p.text(
                    pos2(band.min.x + 12.0, band.center().y),
                    Align2::LEFT_CENTER,
                    theme::elide(&name(i), 10),
                    FontId::proportional(9.0),
                    if i.bypass {
                        theme::text_dim()
                    } else {
                        theme::text()
                    },
                );

                // No "unless the dot was hit" guard: the dot is registered
                // *after* the row and is therefore on top, so egui gives the
                // click to it (see `clicking_the_bypass_dot_bypasses_only_that_slot`).
                if resp.clicked() {
                    out.intents.extend(open(self.sel, self.track, slot));
                }
                resp.dnd_set_drag_payload(Carried {
                    track: self.track,
                    slot,
                    name: name(i),
                });
            }
        }

        // The menu on every row, filled or not.
        resp.context_menu(|ui| {
            let rows = slot_rows(ui, track, slot, self.sel, self.marks, self.presets);
            out.intents.extend(rows);
        });
        resp.on_hover_text(match (instance, trouble) {
            (Some(i), Some(t)) => format!("{} {}", name(i), crate::apart::said(t)),
            (Some(i), None) if for_notes(track, slot) => {
                format!("{}: changes the notes before the instrument plays them", name(i))
            }
            (Some(i), None) => match crate::plate::oversampled(i) {
                Some(how) => format!("{}, oversampled {how}", name(i)),
                None => name(i),
            },
            (None, _) => "click to insert a plugin".into(),
        })
    }

    /// A processor on the end of the pointer, seen from this box: where it
    /// came from, if that is here, and where it would land, if the pointer is
    /// here. Returns the drop on the frame the button comes up over a place
    /// it can go.
    fn carried(
        &self,
        ui: &Ui,
        rect: Rect,
        track: &Track,
        bands: &[(Line, Rect)],
        c: &Carried,
    ) -> Option<Carry> {
        let copy = copying(ui);
        let p = ui.painter_at(rect.expand(2.0));

        // Where it was: lifted out (a hole the shape of the row), or, for a
        // copy, still there with a ring round it.
        if c.track == self.track {
            if let Some((_, band)) = bands.iter().find(|(l, _)| l.slot() == Some(c.slot)) {
                if !copy {
                    p.rect_filled(*band, 1.0, theme::slot().gamma_multiply(0.85));
                }
                dashed(&p, *band, theme::slot_drop());
            }
            tag(ui, c, copy);
        } else if !self.is_source_shown(ui, c) {
            // The box it came from may be scrolled out of view or culled: the
            // label still follows the pointer.
            tag(ui, c, copy);
        }

        let pos = ui.ctx().pointer_hover_pos().filter(|p| rect.contains(*p) && on_top(ui, *p))?;
        let to = dest_at(track, bands, pos);
        let notes = self.doc.track(c.track).is_some_and(|t| for_notes(t, c.slot));
        let fits = to.is_some_and(|to| {
            let on_a_part = match to {
                Dest::Instrument => false,
                Dest::Before(b) => track.fx.get(b).is_some_and(|p| p.within.is_some()),
                Dest::In(..) => true,
            };
            ops::plugins::fits(c.slot, track.kind, to) && !(notes && on_a_part)
        });
        let Some(to) = to.filter(|_| fits) else {
            ui.ctx().set_cursor_icon(egui::CursorIcon::NoDrop);
            return None;
        };
        if !copy && ops::plugins::stays(self.doc, c.track, c.slot, self.track, to) {
            return None;
        }
        ui.ctx().set_cursor_icon(match copy {
            true => egui::CursorIcon::Copy,
            false => egui::CursorIcon::Grabbing,
        });

        // Where it is going, live: a gap opened in the chain with the
        // processor's name in it, or the instrument slot it would take.
        let ink = theme::slot_drop();
        let fg = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new(("rack-drop", self.track.get())),
        ));
        match to {
            Dest::Instrument => {
                let band = bands
                    .iter()
                    .find(|(l, _)| l.slot() == Some(PluginSlot::Instrument))
                    .map_or(rect, |(_, b)| *b);
                fg.rect_filled(band, 1.0, ink.gamma_multiply(0.35));
                fg.rect_stroke(band, 1.0, Stroke::new(1.5, ink), egui::StrokeKind::Inside);
                fg.text(
                    band.left_center() + vec2(4.0, 0.0),
                    Align2::LEFT_CENTER,
                    theme::elide(&c.name, 12),
                    FontId::proportional(9.0),
                    theme::text(),
                );
            }
            Dest::Before(_) | Dest::In(..) => {
                let (y, inset) = match to {
                    Dest::In(w, n) => part_gap(rect, track, bands, w, n),
                    Dest::Before(b) => {
                        let line = bands.iter().find(|(l, _)| l.slot() == Some(PluginSlot::Fx(b)));
                        let inset = line.map_or(0.0, |(l, _)| l.depth as f32 * INSET);
                        (gap_y(rect, track, bands, b, notes), inset)
                    }
                    Dest::Instrument => return None,
                };
                let mut chip = Rect::from_center_size(
                    pos2(rect.center().x, y),
                    vec2(rect.width() - 2.0, ROW_H - 2.0),
                );
                chip.min.x += inset;
                fg.line_segment(
                    [pos2(rect.min.x - 1.0 + inset, y), pos2(rect.max.x + 1.0, y)],
                    Stroke::new(2.0, ink),
                );
                fg.rect_filled(chip, 2.0, theme::slot_fx().gamma_multiply(0.9));
                fg.rect_stroke(chip, 2.0, Stroke::new(1.0, ink), egui::StrokeKind::Inside);
                fg.text(
                    chip.left_center() + vec2(4.0, 0.0),
                    Align2::LEFT_CENTER,
                    format!(
                        "{}{}",
                        if copy { "+ " } else { "" },
                        theme::elide(&c.name, 11)
                    ),
                    FontId::proportional(9.0),
                    theme::text(),
                );
            }
        }

        if !ui.input(|i| i.pointer.any_released()) {
            return None;
        }
        let c = egui::DragAndDrop::take_payload::<Carried>(ui.ctx())?;
        Some(Carry {
            from_track: c.track,
            from: c.slot,
            to_track: self.track,
            to,
            copy,
        })
    }

    /// Whether the box a carried processor came from was drawn, and so draws
    /// the label on the pointer itself (once).
    fn is_source_shown(&self, ui: &Ui, c: &Carried) -> bool {
        let Some(t) = self.doc.track(c.track) else {
            return false;
        };
        (0..slots(t).len()).any(|i| ui.ctx().read_response(slot_id(c.track, i)).is_some())
    }
}

/// Whether what `ui` draws at `at` is what the pointer is over there, and not a
/// window that lies over it.
pub(crate) fn on_top(ui: &Ui, at: egui::Pos2) -> bool {
    ui.ctx().layer_id_at(at).is_none_or(|l| l == ui.layer_id())
}

/// The label on the pointer: what is being carried, and whether it is a
/// move or a copy.
pub(crate) fn tag(ui: &Ui, c: &Carried, copy: bool) {
    let Some(at) = ui.input(|i| i.pointer.latest_pos()) else {
        return;
    };
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("rack-carried"),
    ));
    let text = match copy {
        true => format!("Copy {}", c.name),
        false => format!("Move {}  (Shift: copy)", c.name),
    };
    let galley = painter.layout_no_wrap(text, FontId::proportional(11.0), theme::text());
    let at = at + vec2(12.0, 6.0);
    let r = Rect::from_min_size(at, galley.size()).expand(3.0);
    painter.rect_filled(r, 3.0, theme::row_focus());
    painter.rect_stroke(
        r,
        3.0,
        Stroke::new(1.0, theme::slot_drop()),
        egui::StrokeKind::Inside,
    );
    painter.galley(at, galley, theme::text());
}

/// What can be done with a slot, as the rows of a menu: replaced, opened,
/// bypassed, given a side-chain, set to one of its presets, removed. The same
/// wherever the slot is drawn.
pub(crate) fn slot_rows(
    ui: &mut Ui,
    track: &Track,
    slot: PluginSlot,
    sel: &Selection,
    marks: &Marks,
    presets: Option<&crate::presets::Library>,
) -> Vec<Intent> {
    let mut out = Vec::new();
    let id = track.id;
    let picked = || Intent::cursor(select(sel, id));
    // Verbs about a slot, said of this track.
    let here = |verbs: Vec<Intent>| {
        let first = (!verbs.is_empty()).then(picked);
        first.into_iter().chain(verbs)
    };
    let instance = filled(track, slot);
    if let Some(i) = instance {
        out.extend(here(crate::apart::trouble_rows(ui, marks, i, slot)));
    }
    let fill = match instance {
        Some(_) => "Replace…",
        None => "Insert…",
    };
    if ui.button(fill).clicked() {
        out.push(Intent::Fill(id, slot));
        ui.close();
    }
    if slot == PluginSlot::Instrument && ui.button("Add an Effect for Its Notes…").clicked() {
        out.push(Intent::FillNotes(id));
        ui.close();
    }
    let Some(i) = instance else { return out };
    ui.separator();
    if ui.button("Open Editor").clicked() {
        out.extend(open(sel, id, slot));
        ui.close();
    }
    if let PluginSlot::Fx(n) = slot {
        if ui.button("Duplicate").clicked() {
            out.push(picked());
            out.push(Intent::act_with(
                "plugin.duplicate",
                applause_edit::action::Value::Text(format!("fx {}", n + 1)),
            ));
            ui.close();
        }
    }
    if ui
        .button(if i.bypass { "Enable" } else { "Bypass" })
        .clicked()
    {
        out.push(Intent::Command(vec![PluginCommand::SetBypass {
            track: id,
            slot,
            bypass: !i.bypass,
        }
        .into()]));
        ui.close();
    }
    let target = AutomationTarget::PluginBypass { processor: i.id };
    let has = track.lanes.iter().any(|l| l.target == target);
    let row = match has {
        true => "Show Bypass Automation",
        false => "Automate Bypass",
    };
    if ui.button(row).clicked() {
        out.push(Intent::Automate(id, target));
        ui.close();
    }
    if i.plugin.oversamples() {
        let name = match crate::plate::oversampled(i) {
            Some(how) => format!("Oversampling: {how}"),
            None => "Oversampling".into(),
        };
        ui.menu_button(name, |ui| {
            out.extend(crate::plate::oversampling_rows(ui, id, slot, i));
        });
    }
    if i.plugin.hears_another() {
        let others = || marks.tracks.iter().filter(|(t, _)| *t != id);
        let now = others().find(|(t, _)| i.sidechain == Some(*t));
        let name = now.map_or("Listens to".into(), |(_, n)| format!("Listens to {n}"));
        ui.menu_button(name, |ui| {
            for (source, name) in others() {
                let on = i.sidechain == Some(*source);
                if ui.selectable_label(on, name).clicked() {
                    let (track, source) = (id, *source);
                    out.push(Intent::Command(vec![
                        PluginCommand::SetSidechain { track, slot, source }.into()
                    ]));
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Its side-chain: the track it goes by instead of its own");
    }
    if i.plugin.shapes_notes() && !i.bypass && !track.clips.is_empty() {
        let row = ui.button("Write Down What It Plays").on_hover_text(
            "The notes on the track become what this and the other effects for notes make of them, to be changed by hand",
        );
        if row.clicked() {
            out.push(picked());
            out.push(Intent::act("plugin.write-notes"));
            ui.close();
        }
    }
    if i.sidechain.is_some() && ui.button("Clear Side-chain").clicked() {
        out.push(Intent::Command(vec![PluginCommand::ClearSidechain {
            track: id,
            slot,
        }
        .into()]));
        ui.close();
    }
    let comes_with = crate::faces::presets::factory(&i.plugin);
    if presets.is_some() || !comes_with.is_empty() {
        ui.menu_button("Presets", |ui| {
            crate::faces::presets::menu(ui, i, presets, &mut out);
        });
    }
    out.extend(here(crate::apart::switch_row(ui, marks, i, slot)));
    ui.separator();
    if ui.button("Remove").clicked() {
        out.push(Intent::Command(vec![PluginCommand::Remove {
            track: id,
            slot,
        }
        .into()]));
        ui.close();
    }
    out
}

/// What a surface that draws one slot and not a whole box needs to know of
/// every track's.
#[derive(Clone, Copy)]
pub struct Slots<'a> {
    pub marks: &'a Marks,
    /// Processors with an editor open, drawn lit.
    pub open: &'a [ProcessorId],
    pub presets: Option<&'a crate::presets::Library>,
}

impl Slots<'_> {
    /// A track's instrument as a button at `rect`: a click opens it, or, where
    /// there is none, the list to choose one from. A track with no instrument
    /// is silent and looks like any other, so that is said in a warning's
    /// colour.
    pub fn instrument(&self, ui: &Ui, rect: Rect, track: &Track, sel: &Selection) -> Vec<Intent> {
        let slot = PluginSlot::Instrument;
        let id = instrument_id(track.id);
        let resp = ui.interact(rect, id, Sense::click());
        let instance = track.instrument.as_ref();
        let trouble = instance.and_then(|i| self.marks.trouble(i.id));
        let said = instance.map_or("+ instrument".to_string(), name);
        let (fill, ink) = match instance {
            None => (theme::slot(), theme::meter_hot()),
            Some(_) if trouble.is_some() => (theme::slot_missing(), theme::text()),
            Some(i) if i.bypass => (theme::slot_bypass(), theme::text_dim()),
            Some(_) => (theme::slot_instrument(), theme::text()),
        };
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, fill);
        let lit = instance.is_some_and(|i| self.open.contains(&i.id));
        if resp.hovered() || lit {
            let line = Stroke::new(1.0, if lit { theme::selected() } else { theme::text_dim() });
            p.rect_stroke(rect, 2.0, line, egui::StrokeKind::Inside);
        }
        let mut job =
            egui::text::LayoutJob::simple_singleline(said.clone(), FontId::proportional(10.0), ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 8.0);
        let text = p.layout_job(job);
        let at = pos2(rect.min.x + 4.0, rect.center().y - text.size().y * 0.5);
        p.galley(at, text, ink);
        crate::a11y::button(&resp, format!("Instrument of {}", track.name));

        let mut out = Vec::new();
        if resp.clicked() {
            match instance {
                Some(_) => out.extend(open(sel, track.id, slot)),
                None => out.push(Intent::Fill(track.id, slot)),
            }
        }
        resp.context_menu(|ui| {
            out.extend(slot_rows(ui, track, slot, sel, self.marks, self.presets));
        });
        resp.on_hover_text(match (instance, trouble) {
            (Some(_), Some(t)) => format!("{said} {}", crate::apart::said(t)),
            (Some(i), None) => {
                let plugin = plugin_name(&i.plugin);
                let of = if plugin == said { String::new() } else { format!(", of {plugin}") };
                format!("{said}{of}\nClick to open it; right-click to replace it")
            }
            (None, _) => "This track has nothing to play its notes. Click to choose an instrument".into(),
        });
        out
    }

    /// A track's instrument and effects as the rows of its own menu: what
    /// there is, to open, and what to add.
    pub fn rows(&self, ui: &mut Ui, track: &Track, sel: &Selection) -> Vec<Intent> {
        let mut out = Vec::new();
        for line in slots(track) {
            let slot = match line.what {
                What::Slot(slot) => slot,
                What::Part(w) => {
                    let (name, used) = part_of(track, w);
                    if used && ui.button(format!("Add to {name}…")).clicked() {
                        out.push(Intent::FillPart(track.id, w));
                        ui.close();
                    }
                    continue;
                }
            };
            let instance = filled(track, slot);
            let label = match (slot, instance) {
                (_, Some(i)) => match i.within {
                    Some(w) => format!("{}: {}", part_of(track, w).0, name(i)),
                    None => name(i),
                },
                (PluginSlot::Instrument, None) => "Choose an Instrument…".into(),
                (PluginSlot::Fx(_), None) => "Add an Effect…".into(),
            };
            let Some(_) = instance else {
                if ui.button(label).clicked() {
                    out.push(Intent::Fill(track.id, slot));
                    ui.close();
                }
                continue;
            };
            ui.menu_button(label, |ui| {
                out.extend(slot_rows(ui, track, slot, sel, self.marks, self.presets));
            });
        }
        out
    }
}

/// A track header's instrument, by pane.
pub fn instrument_id(track: TrackId) -> egui::Id {
    crate::pane::id(("hdr-instrument", track.get()))
}

/// Selecting the track and then asking for the editor, in that order:
/// `plugin.open-gui` resolves its slot against the *selected* track, and
/// `App::dispatch` applies intents in order.
pub(crate) fn open(sel: &Selection, track: TrackId, slot: PluginSlot) -> Vec<Intent> {
    vec![
        Intent::cursor(select(sel, track)),
        Intent::act_with(
            "plugin.open-gui",
            applause_edit::action::Value::Text(slot.to_string()),
        ),
    ]
}

fn select(sel: &Selection, track: TrackId) -> applause_edit::action::Edit {
    let mut sel = sel.clone();
    sel.select_track(track);
    applause_edit::action::Edit::Selection(sel)
}

/// Where a point in a box would put a processor. Over the instrument row,
/// that slot. Over an effect, the gap above it in its top half and below it
/// in its bottom half, in the same part of a split as it is in. Over the head of
/// a part, or the bottom half of a split, which has its first part under it, the
/// start of the part. Over the empty row, or below the rows, the chain's end.
fn dest_at(track: &Track, bands: &[(Line, Rect)], pos: egui::Pos2) -> Option<Dest> {
    let end = Dest::Before(track.fx.len());
    let above = |line: Line| match line.what {
        What::Slot(PluginSlot::Instrument) => Dest::Instrument,
        What::Slot(PluginSlot::Fx(i)) => Dest::Before(i),
        What::Part(w) => Dest::In(w, 0),
    };
    let Some((line, band)) = bands.iter().find(|(_, b)| b.y_range().contains(pos.y)) else {
        // Between rows (the one-point gaps) or under the last.
        let next = bands.iter().find(|(_, b)| b.min.y > pos.y);
        return Some(next.map_or(end, |(l, _)| above(*l)));
    };
    Some(match line.slot() {
        Some(PluginSlot::Fx(i)) if i >= track.fx.len() => end,
        Some(PluginSlot::Fx(i)) if pos.y >= band.center().y => {
            let p = &track.fx[i];
            match p.plugin.parts() {
                0 => Dest::after(track, i),
                _ => Dest::In(Within { split: p.id, part: 0 }, 0),
            }
        }
        _ => above(*line),
    })
}

/// The height the gap with `n` of a part's effects before it is drawn at, and
/// how far in.
fn part_gap(rect: Rect, track: &Track, bands: &[(Line, Rect)], w: Within, n: usize) -> (f32, f32) {
    let band = |what: What| bands.iter().find(|(l, _)| l.what == what);
    let slot = |i: usize| band(What::Slot(PluginSlot::Fx(i)));
    let next = track.row_of(Some(w)).nth(n).and_then(slot);
    let last = track.row_of(Some(w)).take(n).last();
    // Under the last one and all there is in it.
    let last = last.and_then(|i| track.whole_of(i).rev().find_map(slot));
    let head = band(What::Part(w));
    let inset = |l: &Line| l.depth as f32 * INSET;
    match (next, last.or(head)) {
        (Some((l, r)), _) => (r.min.y - 0.5, inset(l)),
        (None, Some((_, r))) => (r.max.y + 0.5, head.map_or(INSET, |(l, _)| inset(l))),
        (None, None) => (rect.max.y - 1.0, INSET),
    }
}

/// The height a gap before effect `b` is drawn at: the top of its row, or
/// the bottom of the row before it when that is the one on screen. One for
/// `notes` lands among the others of those, and any other below them.
fn gap_y(rect: Rect, track: &Track, bands: &[(Line, Rect)], b: usize, notes: bool) -> f32 {
    let of = |l: Line| match l.slot()? {
        s @ PluginSlot::Fx(i) if for_notes(track, s) == notes => Some(i),
        _ => None,
    };
    let own = || bands.iter().filter_map(|(s, r)| Some((of(*s)?, *r)));
    let head = bands.iter().find(|(l, _)| l.slot() == Some(PluginSlot::Instrument));
    if let (true, None, Some((_, head))) = (notes, own().next(), head) {
        return head.min.y - 0.5;
    }
    let next = own().find(|(i, _)| *i >= b).map(|(_, r)| r);
    let last = own().filter(|(i, _)| *i < b).last().map(|(_, r)| r);
    match (next, last) {
        (Some(r), _) => r.min.y - 0.5,
        (None, Some(r)) => r.max.y + 0.5,
        // Scrolled away: whichever edge of the box it is past.
        (None, None) => match bands.first().and_then(|(l, _)| l.slot()) {
            Some(PluginSlot::Fx(first)) if b < first => rect.min.y + 1.0,
            _ => rect.max.y - 1.0,
        },
    }
}

/// The colour of an effect for notes: between an instrument's and an effect's.
pub(crate) fn for_notes_colour() -> egui::Color32 {
    theme::slot_instrument().lerp_to_gamma(theme::slot_fx(), 0.5)
}

/// A rectangle outlined in dashes: where a processor is being carried from.
fn dashed(p: &egui::Painter, r: Rect, color: egui::Color32) {
    let stroke = Stroke::new(1.0, color);
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    for w in corners.windows(2) {
        p.extend(egui::Shape::dashed_line(&[w[0], w[1]], stroke, 3.0, 2.0));
    }
}

/// What a row is labelled. The plugin's own name for a built-in; for a hosted
/// one, the last meaningful part of its key rather than a whole path. The strings
/// and the winds are many instruments each, and go by which it is.
pub fn name(instance: &PluginInstance) -> String {
    match crate::faces::which(instance) {
        Some(which) => which.into(),
        None => plugin_name(&instance.plugin),
    }
}

/// The same, of a plugin that is in no slot.
pub fn plugin_name(plugin: &applause_model::plugin::PluginRef) -> String {
    plugin.called()
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::plugin::{BuiltinId, PluginRef};

    fn track(kind: TrackKind, fx: usize) -> Track {
        let mut t = Track::new(TrackId(1), kind, "t".into());
        for i in 0..fx {
            t.fx.push(PluginInstance::new(
                ProcessorId(i as u64 + 1),
                PluginRef::Builtin(BuiltinId::Gain),
            ));
        }
        t
    }

    #[test]
    fn a_plugin_that_is_many_instruments_goes_by_which_it_is() {
        let mut i = PluginInstance::new(ProcessorId(1), PluginRef::Builtin(BuiltinId::Strings));
        for (called, sets) in crate::faces::strings::SETS.iter() {
            i.params = sets.iter().map(|(id, v)| (*id, f64::from(*v))).collect();
            assert_eq!(name(&i), *called);
        }
        i.plugin = PluginRef::Builtin(BuiltinId::PolySynth);
        assert_eq!(name(&i), "PolySynth");
    }

    #[test]
    fn a_midi_track_has_an_instrument_slot_and_an_audio_track_does_not() {
        // An instrument on an audio track is one the model would accept and the
        // engine would never call.
        let slots = |t: &Track| -> Vec<PluginSlot> {
            slots(t).into_iter().map(|l| l.slot().unwrap()).collect()
        };
        assert_eq!(
            slots(&track(TrackKind::Midi, 0)),
            vec![PluginSlot::Instrument, PluginSlot::Fx(0)]
        );
        assert_eq!(slots(&track(TrackKind::Audio, 0)), vec![PluginSlot::Fx(0)]);
        assert_eq!(
            slots(&track(TrackKind::Bus, 2)),
            vec![PluginSlot::Fx(0), PluginSlot::Fx(1), PluginSlot::Fx(2)]
        );
    }

    #[test]
    fn there_is_always_one_empty_slot_to_add_to() {
        for n in 0..6 {
            let t = track(TrackKind::Audio, n);
            let last = slots(&t).last().and_then(|l| l.slot()).expect("a slot");
            assert_eq!(
                last,
                PluginSlot::Fx(n),
                "the chain of {n} had nowhere to grow"
            );
            assert!(filled(&t, last).is_none());
        }
    }

    #[test]
    fn the_box_is_as_tall_as_the_longest_chain_and_no_taller() {
        let mut doc = Document::default();
        assert_eq!(
            rows_for(&doc),
            MIN_ROWS,
            "an empty session still needs somewhere to click"
        );

        doc.tracks.push(track(TrackKind::Audio, 4));
        doc.tracks.push(track(TrackKind::Audio, 0));
        assert_eq!(rows_for(&doc), 5, "four inserts plus the empty one");

        doc.tracks.push(track(TrackKind::Audio, 40));
        assert_eq!(
            rows_for(&doc),
            MAX_ROWS,
            "past the cap the chain scrolls instead"
        );
    }

    /// A gain, a split with a gain on its high band, and a gain.
    fn split() -> Track {
        let mut t = track(TrackKind::Audio, 4);
        t.fx[1].plugin = PluginRef::Builtin(BuiltinId::Split);
        t.fx[2].within = Some(HIGH);
        t
    }

    const LOW: Within = Within { split: ProcessorId(2), part: 0 };
    const HIGH: Within = Within { part: 1, ..LOW };

    #[test]
    fn a_split_has_a_line_for_every_part_and_what_is_on_it_under_that() {
        let fx = |i| What::Slot(PluginSlot::Fx(i));
        let lines = |t: &Track| -> Vec<_> {
            slots(t).into_iter().map(|l| (l.what, l.depth)).collect()
        };
        let mut t = split();
        let there = [
            (fx(0), 0),
            (fx(1), 0),
            (What::Part(LOW), 1),
            (What::Part(HIGH), 1),
            (fx(2), 1),
            (fx(3), 0),
            (fx(4), 0),
        ];
        assert_eq!(lines(&t), there);
        // One that is not a part any more is there while something is on it.
        t.fx[2].within = Some(Within { part: 3, ..LOW });
        assert_eq!(lines(&t)[4], (What::Part(Within { part: 3, ..LOW }), 1));
        assert_eq!(part_of(&t, t.fx[2].within.unwrap()), ("Part 4".into(), false));
        t.fx[2].within = None;
        assert_eq!(lines(&t).len(), 7);
    }

    #[test]
    fn a_drop_among_a_parts_effects_is_into_that_part() {
        let t = split();
        let band = |n: usize| {
            Rect::from_min_size(pos2(0.0, n as f32 * ROW_H), vec2(60.0, ROW_H - 1.0))
        };
        let bands: Vec<_> = slots(&t).into_iter().enumerate().map(|(n, l)| (l, band(n))).collect();
        let at = |row: f32| dest_at(&t, &bands, pos2(5.0, row * ROW_H)).unwrap();
        // The split's own top half is before it, and its bottom half in it.
        assert_eq!((at(1.2), at(1.8)), (Dest::Before(1), Dest::In(LOW, 0)));
        assert_eq!((at(2.5), at(3.5)), (Dest::In(LOW, 0), Dest::In(HIGH, 0)));
        assert_eq!((at(4.2), at(4.8)), (Dest::Before(2), Dest::In(HIGH, 1)));
        assert_eq!((at(5.2), at(5.8), at(6.5)), (Dest::Before(3), Dest::Before(4), Dest::Before(4)));
        // The gap is drawn where it lands.
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(60.0, 8.0 * ROW_H));
        let gap = |w, n| part_gap(rect, &t, &bands, w, n);
        assert_eq!(gap(LOW, 0), (band(2).max.y + 0.5, INSET));
        assert_eq!(gap(HIGH, 0), (band(4).min.y - 0.5, INSET));
        assert_eq!(gap(HIGH, 1), (band(4).max.y + 0.5, INSET));
    }

    #[test]
    fn a_hosted_plugins_row_says_its_name_and_not_its_path() {
        let long = PluginInstance::new(
            ProcessorId(1),
            PluginRef::Clap {
                bundle: "/home/x/.clap/Vital.clap".into(),
                id: "audio.vital.synth".into(),
            },
        );
        assert_eq!(name(&long), "Vital");
        let lv2 = PluginInstance::new(
            ProcessorId(2),
            PluginRef::Lv2 {
                uri: "http://calf.sourceforge.net/plugins/Compressor".into(),
            },
        );
        assert_eq!(name(&lv2), "Compressor");
        let builtin = PluginInstance::new(ProcessorId(3), PluginRef::Builtin(BuiltinId::Reverb));
        assert_eq!(name(&builtin), "Reverb");
    }
}
