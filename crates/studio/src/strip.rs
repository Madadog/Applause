//! **A track's gain, pan and width, wherever they are drawn**: on its mixer strip, and
//! on its header in the arrangement when there is room ([`crate::header`]). The
//! master channel's fader is the same one.
//!
//! One control in two places rather than two that look alike, so a drag, a
//! double-click, the right-click menu, the undo entry and a lane being written
//! are the same thing in both. What differs is which way a fader lies.
//!
//! # Fine with Shift
//!
//! A fader goes where the pointer is, which on a short one is a decibel a
//! point. With Shift held it moves a tenth as far as the pointer does, and it
//! stays where that left it when Shift is let go.

use egui::{pos2, vec2, Color32, Pos2, Rect, Response, Sense, Stroke, Ui};

use applause_edit::action::Edit;
use applause_edit::ops::groups::Shown;
use applause_edit::Selection;
use applause_model::automation::AutomationTarget;
use applause_model::document::{Command, Document};
use applause_model::ids::TrackId;
use applause_model::routing::RoutingCommand;
use applause_model::track::{Shelf, Shelves, Track, TrackCommand, SHELF_DB, WIDTH_MAX};
use applause_session::shelf_response as response;

use crate::clicks::Twice as _;
use crate::intent::{self, Intent};
use crate::meter::Ballistics;
use crate::mixer::{db_to_travel, travel_to_db};
use crate::theme;

/// How far a control moves for a point of the pointer while Shift is held.
const FINE: f32 = 0.1;

/// How tall a panner has to be for its width to have a bar of its own, and how
/// much of it that is.
pub const PANNER_H: f32 = 16.0;
const WIDTH_H: f32 = 6.0;

/// How much of a metered fader its scale takes, and how wide the whole of it
/// has to be to have one.
const SCALE_W: f32 = 12.0;
const SCALE_AT: f32 = 50.0;

/// Which way a fader lies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Along {
    /// Louder is up: a console's.
    Up,
    /// Louder is to the right: a track header's.
    Right,
}

/// What the two controls read.
#[derive(Clone, Copy)]
pub struct Controls<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    /// Where the transport is: a control whose lane has it shows what the
    /// lane reads there, since that is what is heard.
    pub playhead: applause_time::MusicalTime,
    /// The tracks there are on this surface, where some can be folded away.
    pub shown: Option<&'a Shown>,
}

/// What a track's control reads where the transport is, and whether a lane is
/// what says so.
pub fn reads(t: &Track, target: AutomationTarget, at: applause_time::MusicalTime) -> (f32, bool) {
    let (value, driven) = t.reads(target, at).unwrap_or((0.0, false));
    (value as f32, driven)
}

/// What moves a strip's fader.
fn gain_of(id: TrackId, db: f32) -> Command {
    match id {
        TrackId::MASTER => RoutingCommand::SetMasterGain { db }.into(),
        id => TrackCommand::SetGain { id, db }.into(),
    }
}

impl Controls<'_> {
    /// The selection change a strip control makes before running a verb on
    /// the selection: none if this track is already in it, else this track.
    pub fn selecting(&self, t: &Track) -> Option<Intent> {
        if self.sel.has_strip(t.id) {
            return None;
        }
        let mut sel = self.sel.clone();
        sel.select_track(t.id);
        Some(Intent::cursor(Edit::Selection(sel)))
    }

    /// What a click on a track's name picks: it alone, or with Ctrl it as
    /// well or no longer, or with Shift everything up to it.
    pub fn picked(&self, ui: &Ui, t: &Track) -> Intent {
        let held = ui.input(|i| i.modifiers);
        let sel = match (held.shift, held.command) {
            (true, keep) => {
                let all = || Shown::of(self.doc, &Default::default());
                let shown = self.shown.cloned().unwrap_or_else(all);
                applause_edit::ops::reach::tracks(shown.order(), self.sel, t.id, keep)
            }
            (false, true) => {
                let mut sel = self.sel.clone();
                sel.toggle_track(t.id);
                sel
            }
            (false, false) => {
                let mut sel = self.sel.clone();
                sel.select_track(t.id);
                sel
            }
        };
        Intent::cursor(Edit::Selection(sel))
    }

    /// A channel's fader. `called` is what it is to a screen reader, with the
    /// track's name after it: two on screen at once have two names. With a
    /// `meter` the two are one thing: they stand in one well, on one scale.
    #[allow(clippy::too_many_arguments)]
    pub fn gain(
        &self,
        ui: &Ui,
        t: &Track,
        rect: Rect,
        id: egui::Id,
        along: Along,
        called: &str,
        meter: Option<&Ballistics>,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        // What is heard: the lane's value where the transport is, if a lane
        // has the fader, and then moving it moves the ride.
        let (db, driven) = reads(t, AutomationTarget::TrackGain, self.playhead);
        let (muted, _) = reads(t, AutomationTarget::TrackMute, self.playhead);
        crate::a11y::slider(&resp, format!("{called} {}", t.name), f64::from(db));
        let fill = match (muted >= 0.5, driven) {
            (true, _) => theme::clip_muted(),
            (false, true) => theme::lane_curve().gamma_multiply(0.8),
            (false, false) => theme::clip_audio(),
        };
        let resp = match driven {
            true => resp.on_hover_text(
                "Automated: this shows the lane where the transport is.\nDrag to move the whole ride — or the stretch picked out on its lane",
            ),
            false => resp,
        };
        // The handle of one lying down stands a point out of its track.
        let clip = match along {
            Along::Up => rect,
            Along::Right => rect.expand(1.0),
        };
        let p = ui.painter_at(clip);
        match meter {
            Some(b) => {
                // The handle says what the fill did.
                let ink = match (muted >= 0.5, driven) {
                    (true, _) => theme::text_dim(),
                    (false, true) => theme::lane_curve(),
                    (false, false) => theme::text(),
                };
                paint_metered(&p, rect, db, b, (fill, ink));
            }
            None => paint_fader(&p, rect, db, fill, true, along),
        }

        out.extend(self.menu(&resp, t, AutomationTarget::TrackGain));

        // Double-click is unity. Checked before the drag arms, so the reset is
        // not immediately overwritten by the frame's pointer position.
        if resp.twice() {
            out.push(Intent::Command(vec![gain_of(t.id, 0.0)]));
            intent::end_drag(ui, id);
            return out;
        }
        out.extend(drag(ui, &resp, id, |pos| {
            let travel = match along {
                Along::Up => (rect.max.y - pos.y) / rect.height(),
                Along::Right => (pos.x - rect.min.x) / rect.width(),
            };
            gain_of(t.id, travel_to_db(travel.clamp(0.0, 1.0)))
        }));
        out
    }

    /// A channel's panner: where it is, as a horizontal bar rather than a knob,
    /// whose rotary gesture nobody agrees on, and how wide it is. On one tall
    /// enough the width is a bar of its own underneath, wider for wider. On any
    /// other it is on the same bar with Ctrl held, and a line along its foot
    /// once it is not what came in.
    pub fn pan(&self, ui: &Ui, t: &Track, rect: Rect, id: egui::Id, called: &str) -> Vec<Intent> {
        let mut out = Vec::new();
        let (rect, own) = match rect.height() >= PANNER_H {
            true => {
                let (pan, width) = rect.split_top_bottom_at_y(rect.max.y - WIDTH_H);
                (pan.with_max_y(pan.max.y - 1.0), Some(width))
            }
            false => (rect, None),
        };
        if let Some(bar) = own {
            out.extend(self.width(ui, t, bar, id.with("width")));
        }
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let (pan, driven) = reads(t, AutomationTarget::TrackPan, self.playhead);
        let (width, wide_driven) = reads(t, AutomationTarget::TrackWidth, self.playhead);
        crate::a11y::slider(&resp, format!("{called} {}", t.name), f64::from(pan));
        let resp = resp.on_hover_text(format!(
            "Pan {}, width {}\nDrag to pan, with Ctrl for the width; double-click to centre",
            pan_text(pan),
            width_text(width)
        ));
        let p = ui.painter_at(rect);

        p.rect_filled(rect, 2.0, theme::void());
        let mid = rect.center().x;
        let x = mid + pan * rect.width() * 0.5;
        p.rect_filled(
            Rect::from_min_max(pos2(mid.min(x), rect.min.y), pos2(mid.max(x), rect.max.y)),
            0.0,
            match driven {
                true => theme::lane_curve().gamma_multiply(0.8),
                false => theme::clip_midi(),
            },
        );
        p.line_segment(
            [pos2(mid, rect.min.y), pos2(mid, rect.max.y)],
            Stroke::new(1.0, theme::grid_bar()),
        );
        if own.is_none() && width != 1.0 {
            let foot = rect.with_min_y(rect.max.y - 2.0);
            p.rect_filled(spread(foot, width), 0.0, width_fill(wide_driven));
        }

        out.extend(self.menu(&resp, t, AutomationTarget::TrackPan));

        // What a drag moves is settled where it begins, whatever is held after.
        let ctrl = ui.input(|i| i.modifiers.command);
        let id_wide = id.with("wide");
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(id_wide, ctrl));
        }
        if resp.twice() {
            let at_rest = match ctrl {
                true => TrackCommand::SetWidth { id: t.id, width: 1.0 },
                false => TrackCommand::SetPan { id: t.id, pan: 0.0 },
            };
            out.push(Intent::Command(vec![at_rest.into()]));
            intent::end_drag(ui, id);
            return out;
        }
        if ui.data(|d| d.get_temp(id_wide)).unwrap_or(false) {
            let to = |from, at, by| pulled(rect, t.id, (from, at, by));
            out.extend(pull(ui, &resp, id, width, to));
            return out;
        }
        out.extend(drag(ui, &resp, id, |pos| {
            let pan = ((pos.x - mid) / (rect.width() * 0.5)).clamp(-1.0, 1.0);
            TrackCommand::SetPan { id: t.id, pan }.into()
        }));
        out
    }

    /// How wide a channel's stereo is: a bar from the middle out to both
    /// sides, half of it for what came in and all of it for twice that.
    fn width(&self, ui: &Ui, t: &Track, rect: Rect, id: egui::Id) -> Vec<Intent> {
        let mut out = Vec::new();
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let (width, driven) = reads(t, AutomationTarget::TrackWidth, self.playhead);
        crate::a11y::slider(&resp, format!("Width {}", t.name), f64::from(width));
        let resp = resp.on_hover_text(format!(
            "Stereo width {}\nDrag either end in for mono, out for wider; double-click for 100%",
            width_text(width)
        ));
        let resp = resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, theme::void());
        // Where it is as it came in.
        let rest = spread(rect, 1.0);
        for x in [rest.min.x, rest.max.x] {
            p.vline(x, rect.y_range(), Stroke::new(1.0, theme::grid_bar()));
        }
        // Two ends to take hold of and a line between them, and not a block,
        // which would be a scroll bar's.
        let ink = match (driven, resp.hovered() || resp.dragged()) {
            (true, _) => theme::lane_curve(),
            (false, true) => theme::text(),
            (false, false) => theme::text_dim(),
        };
        let between = spread(rect.shrink2(vec2(1.0, 0.0)), width);
        p.hline(between.x_range(), rect.center().y, Stroke::new(1.0, ink));
        for x in [between.min.x, between.max.x] {
            p.rect_filled(Rect::from_x_y_ranges(x - 1.0..=x + 1.0, rect.y_range()), 0.0, ink);
        }

        out.extend(self.menu(&resp, t, AutomationTarget::TrackWidth));
        if resp.twice() {
            let at_rest = TrackCommand::SetWidth { id: t.id, width: 1.0 };
            out.push(Intent::Command(vec![at_rest.into()]));
            intent::end_drag(ui, id);
            return out;
        }
        let to = |from, at, by| pulled(rect, t.id, (from, at, by));
        out.extend(pull(ui, &resp, id, width, to));
        out
    }

    /// The shelves at the end of a channel's chain: the curve they make, and a
    /// point for each to drag, sideways for its frequency and up and down for
    /// its gain. All of the well is one or the other's, whichever is nearer.
    pub fn shelves(
        &self,
        ui: &Ui,
        t: &Track,
        rect: Rect,
        id: impl Fn(Shelf) -> egui::Id,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let plot = Curve(rect.shrink2(vec2(1.0, 2.0)));
        let points = Shelf::BOTH.map(|shelf| {
            let (db, db_driven) = reads(t, AutomationTarget::TrackShelf { shelf }, self.playhead);
            let to = AutomationTarget::ShelfFrequency { shelf };
            let (hz, hz_driven) = reads(t, to, self.playhead);
            Point { shelf, db, hz, driven: db_driven || hz_driven }
        });
        let [low, high] = points.map(|p| (p.hz, p.db));
        let (low_x, high_x) = (plot.x(low.0), plot.x(high.0));
        let between = (low_x + high_x) * 0.5;
        let (left, right) = (rect.with_max_x(between), rect.with_min_x(between));
        let sides = match low_x <= high_x {
            true => [left, right],
            false => [right, left],
        };
        let held = [0, 1].map(|k| {
            let point = points[k];
            let id = id(point.shelf);
            let resp = ui.interact(sides[k], id, Sense::click_and_drag());
            out.extend(self.point(ui, t, &resp, id, point, plot));
            resp.hovered() || resp.dragged()
        });

        let p = ui.painter_at(rect);
        p.rect_filled(rect, 2.0, theme::void());
        for hz in [100.0, 1_000.0, 10_000.0] {
            p.vline(plot.x(hz), rect.y_range(), Stroke::new(1.0, theme::grid()));
        }
        let rest = plot.y(0.0);
        p.hline(rect.x_range(), rest, Stroke::new(1.0, theme::grid_bar()));
        let flat = low.1 == 0.0 && high.1 == 0.0;
        let ink = match points.iter().any(|p| p.driven) {
            true => theme::lane_curve(),
            false if flat => theme::text_dim(),
            false => theme::trim(),
        };
        let steps = plot.0.width().ceil().max(1.0) as usize;
        let curve: Vec<Pos2> = (0..=steps)
            .map(|i| {
                let x = plot.0.min.x + plot.0.width() * i as f32 / steps as f32;
                pos2(x, plot.y(response(plot.hz(x), low, high)))
            })
            .collect();
        if !flat {
            let mut fill = egui::Mesh::default();
            for (i, at) in curve.iter().enumerate() {
                fill.colored_vertex(*at, ink.gamma_multiply(0.35));
                fill.colored_vertex(pos2(at.x, rest), ink.gamma_multiply(0.35));
                if i > 0 {
                    let n = 2 * i as u32;
                    fill.add_triangle(n - 2, n - 1, n);
                    fill.add_triangle(n - 1, n, n + 1);
                }
            }
            p.add(fill);
        }
        p.add(egui::Shape::line(curve, Stroke::new(1.0, ink)));
        for (point, held) in points.into_iter().zip(held) {
            let ink = match (point.driven, held) {
                (true, _) => theme::lane_curve(),
                (false, false) if point.db == 0.0 => theme::text_dim(),
                _ => theme::text(),
            };
            let at = pos2(plot.x(point.hz), plot.y(point.db));
            p.circle_filled(at, if held { 3.0 } else { 2.5 }, ink);
            if held {
                // On the side of the line the point is not.
                let (at, align) = match point.db > 0.0 {
                    true => (rect.center_bottom(), egui::Align2::CENTER_BOTTOM),
                    false => (rect.center_top(), egui::Align2::CENTER_TOP),
                };
                let says = format!("{} {:+.1}", hz_text(point.hz), point.db);
                p.text(at, align, says, egui::FontId::proportional(8.5), theme::text());
            }
        }
        out
    }

    /// What is done to one of the shelves' points, whose half of the well
    /// `resp` is.
    fn point(
        &self,
        ui: &Ui,
        t: &Track,
        resp: &Response,
        id: egui::Id,
        Point { shelf, db, hz, .. }: Point,
        plot: Curve,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let called = match shelf {
            Shelf::Low => "Low shelf",
            Shelf::High => "High shelf",
        };
        crate::a11y::slider(resp, format!("{called} {}", t.name), f64::from(db));
        let resp = resp.clone().on_hover_cursor(egui::CursorIcon::Move).on_hover_text(format!(
            "{called} {db:+.1} dB at {} Hz, after the effects\n\
             Drag sideways for the frequency, up and down for the gain;\n\
             double-click to put it back",
            hz.round()
        ));
        out.extend(self.menu(&resp, t, AutomationTarget::TrackShelf { shelf }));

        let gain = |db: f32| TrackCommand::SetShelf { id: t.id, shelf, db }.into();
        let frequency = |hz: f32| TrackCommand::SetShelfFrequency { id: t.id, shelf, hz }.into();
        if resp.twice() {
            let rest = Shelves::default();
            out.push(Intent::Command(vec![gain(0.0), frequency(rest.hz(shelf))]));
            intent::end_drag(ui, id);
            return out;
        }

        // Either way is left alone until the pointer has clearly gone it: a
        // hand going up is not asking for another frequency.
        let id_from = id.with("from");
        if resp.drag_started() {
            let at = ui.input(|i| i.pointer.press_origin());
            let at = at.or(resp.interact_pointer_pos()).unwrap_or_default();
            ui.data_mut(|d| d.insert_temp(id_from, Taken { at, db, hz, ..Taken::default() }));
        }
        let mut from: Taken = ui.data(|d| d.get_temp(id_from)).unwrap_or_default();
        if let (true, Some(at)) = (resp.dragged(), resp.interact_pointer_pos()) {
            from.sideways |= (at.x - from.at.x).abs() >= 3.0;
            from.upright |= (at.y - from.at.y).abs() >= 3.0;
            ui.data_mut(|d| d.insert_temp(id_from, from));
        }
        out.extend(drags(ui, &resp, id, |pos| {
            let by = pos - from.at;
            let mut cmds = Vec::new();
            if from.upright || !from.sideways {
                let db = plot.db(plot.y(from.db) + by.y);
                cmds.push(gain((db * 10.0).round() / 10.0));
            }
            if from.sideways {
                let (lo, hi) = shelf.reach();
                let hz = plot.hz(plot.x(from.hz) + by.x);
                // In three figures.
                let figure = 10f32.powf(hz.log10().floor() - 2.0);
                cmds.push(frequency(((hz / figure).round() * figure).clamp(lo, hi)));
            }
            cmds
        }));
        out
    }

    /// Right-click a fader or a panner: type its value, put it back where it
    /// rests, hand it to a hardware controller, or take it back from one.
    ///
    /// Typing was only in the Track menu, and the reset only a double-click
    /// nobody is told about; the control itself is where a hand goes looking.
    /// The bound CC number is shown here too, which is the only place a user
    /// can see which knob drives this control.
    fn menu(&self, resp: &egui::Response, t: &Track, target: AutomationTarget) -> Vec<Intent> {
        let mut out = Vec::new();
        resp.context_menu(|ui| {
            out.extend(self.rows(ui, t, target));
            // What the same control moves the other way.
            let other = match target {
                AutomationTarget::TrackPan => Some(("Width", AutomationTarget::TrackWidth)),
                AutomationTarget::TrackShelf { shelf } => {
                    Some(("Frequency", AutomationTarget::ShelfFrequency { shelf }))
                }
                _ => None,
            };
            if let Some((called, target)) = other {
                ui.separator();
                ui.menu_button(called, |ui| out.extend(self.rows(ui, t, target)));
            }
        });
        out
    }

    /// The rows of that menu that are about `target`.
    fn rows(&self, ui: &mut Ui, t: &Track, target: AutomationTarget) -> Vec<Intent> {
        let mut out = Vec::new();
        let existing = self
            .doc
            .cc_bindings
            .iter()
            .find(|b| b.track == t.id && b.target == target);
        // What this control's own two rows are. The verb asks for the number
        // in the palette, prefilled with what the control reads now.
        let own: Option<(&str, &str, &str, applause_model::document::Command)> = match target {
            AutomationTarget::TrackGain => Some((
                "Set Gain…",
                match t.id {
                    TrackId::MASTER => "master.set-gain",
                    _ => "track.set-gain-selected",
                },
                "Reset to 0 dB",
                gain_of(t.id, 0.0),
            )),
            AutomationTarget::TrackPan => Some((
                "Set Pan…",
                "track.set-pan-selected",
                "Centre",
                TrackCommand::SetPan { id: t.id, pan: 0.0 }.into(),
            )),
            AutomationTarget::TrackWidth => Some((
                "Set Width…",
                "track.set-width-selected",
                "As It Came (100%)",
                TrackCommand::SetWidth { id: t.id, width: 1.0 }.into(),
            )),
            AutomationTarget::TrackShelf { shelf } => Some((
                match shelf {
                    Shelf::Low => "Set Low Shelf…",
                    Shelf::High => "Set High Shelf…",
                },
                match shelf {
                    Shelf::Low => "track.set-low-shelf-selected",
                    Shelf::High => "track.set-high-shelf-selected",
                },
                "Reset to 0 dB",
                TrackCommand::SetShelf { id: t.id, shelf, db: 0.0 }.into(),
            )),
            AutomationTarget::ShelfFrequency { shelf } => Some(match shelf {
                Shelf::Low => (
                    "Set Low Shelf Frequency…",
                    "track.set-low-shelf-frequency-selected",
                    "Reset to 150 Hz",
                    TrackCommand::SetShelfFrequency { id: t.id, shelf, hz: 150.0 }.into(),
                ),
                Shelf::High => (
                    "Set High Shelf Frequency…",
                    "track.set-high-shelf-frequency-selected",
                    "Reset to 6 kHz",
                    TrackCommand::SetShelfFrequency { id: t.id, shelf, hz: 6_000.0 }.into(),
                ),
            }),
            _ => None,
        };
        if let Some((set, verb, rest, at_rest)) = own {
            if ui.button(set).clicked() {
                // On this strip, unless it is one of several selected —
                // then on all of them, as the strip's other controls are.
                out.extend(self.selecting(t));
                out.push(Intent::act(verb));
                ui.close();
            }
            if ui.button(rest).clicked() {
                out.push(Intent::Command(vec![at_rest]));
                ui.close();
            }
            if target == AutomationTarget::TrackWidth && ui.button("Mono (0%)").clicked() {
                let mono = TrackCommand::SetWidth { id: t.id, width: 0.0 };
                out.push(Intent::Command(vec![mono.into()]));
                ui.close();
            }
            ui.separator();
        }
        // Its lane, made if there is none yet, and shown.
        let has = applause_edit::ops::lanes::on(self.doc, t.id, target).is_some();
        let automate = match has {
            true => "Show Automation",
            false => "Automate",
        };
        if ui.button(automate).clicked() {
            out.push(Intent::Automate(t.id, target));
            ui.close();
        }
        out.extend(crate::modulation::menu(ui, self.doc, t.id, target));
        if ui.button("Follow a Sound…").clicked() {
            out.push(Intent::Follow(t.id, target));
            ui.close();
        }
        if ui.button("Learn MIDI CC").clicked() {
            out.push(Intent::Learn(Some(applause_edit::learn::Arm::on(
                t.id, target,
            ))));
            ui.close();
        }
        if let Some(b) = existing {
            if ui.button(format!("Forget CC {}", b.cc)).clicked() {
                out.push(Intent::Command(vec![
                    applause_model::learn::LearnCommand::ClearCcBinding { cc: b.cc }.into(),
                ]));
                ui.close();
            }
        }
        out
    }
}

/// How far the control is from the pointer dragging it, once Shift has held it
/// back.
#[derive(Clone, Copy, Default)]
struct Behind(egui::Vec2);

/// The plot the shelves are drawn on: 20 Hz to 20 kHz, and a little more than
/// they go up and down.
#[derive(Clone, Copy)]
struct Curve(Rect);

impl Curve {
    const DB: f32 = SHELF_DB + 1.5;
    /// Lowest, and how many times that the highest is.
    const HZ: (f32, f32) = (20.0, 1_000.0);

    fn x(self, hz: f32) -> f32 {
        self.0.min.x + (hz / Self::HZ.0).log(Self::HZ.1) * self.0.width()
    }

    fn hz(self, x: f32) -> f32 {
        Self::HZ.0 * Self::HZ.1.powf((x - self.0.min.x) / self.0.width())
    }

    /// Two that add up to more than there is room for stop at the edge.
    fn y(self, db: f32) -> f32 {
        let y = self.0.center().y - db / Self::DB * self.0.height() * 0.5;
        y.clamp(self.0.min.y, self.0.max.y)
    }

    fn db(self, y: f32) -> f32 {
        let db = (self.0.center().y - y) / (self.0.height() * 0.5) * Self::DB;
        db.clamp(-SHELF_DB, SHELF_DB)
    }
}

/// One of the shelves as it is where the transport is.
#[derive(Clone, Copy)]
struct Point {
    shelf: Shelf,
    db: f32,
    hz: f32,
    driven: bool,
}

/// Where a drag of a [`Point`] began, what it read then, and which ways it has
/// gone since.
#[derive(Clone, Copy, Default)]
struct Taken {
    at: Pos2,
    db: f32,
    hz: f32,
    sideways: bool,
    upright: bool,
}

/// [`intent::drag`], a tenth as fast while Shift is held.
fn drag(
    ui: &Ui,
    resp: &Response,
    id: egui::Id,
    value: impl FnOnce(Pos2) -> Command,
) -> Option<Intent> {
    drags(ui, resp, id, |pos| vec![value(pos)])
}

/// [`drag`] for a control that moves two things at once.
fn drags(
    ui: &Ui,
    resp: &Response,
    id: egui::Id,
    values: impl FnOnce(Pos2) -> Vec<Command>,
) -> Option<Intent> {
    let id_behind = id.with("behind");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(id_behind, Behind::default()));
    }
    let mut behind = ui
        .data(|d| d.get_temp::<Behind>(id_behind))
        .unwrap_or_default();
    if resp.dragged() && ui.input(|i| i.modifiers.shift) {
        behind.0 += resp.drag_delta() * (1.0 - FINE);
        ui.data_mut(|d| d.insert_temp(id_behind, behind));
    }
    intent::gesture(ui, resp, id, |pos| values(pos - behind.0))
}

/// A fader: its track, the fill up to `db`, the unity line if asked for, and
/// the handle.
pub fn paint_fader(
    p: &egui::Painter,
    rect: Rect,
    db: f32,
    fill: Color32,
    unity: bool,
    along: Along,
) {
    p.rect_filled(rect, 2.0, theme::void());
    let travel = db_to_travel(db);
    let at_rest = db_to_travel(0.0);
    let line = Stroke::new(1.0, theme::grid_bar());
    match along {
        Along::Up => {
            let y = rect.max.y - travel * rect.height();
            p.rect_filled(Rect::from_min_max(pos2(rect.min.x, y), rect.max), 2.0, fill);
            if unity {
                let u = rect.max.y - at_rest * rect.height();
                p.line_segment([pos2(rect.min.x, u), pos2(rect.max.x, u)], line);
            }
            p.rect_filled(
                Rect::from_min_size(
                    pos2(rect.min.x - 2.0, y - 3.0),
                    vec2(rect.width() + 4.0, 6.0),
                ),
                1.0,
                theme::text(),
            );
        }
        Along::Right => {
            let x = rect.min.x + travel * rect.width();
            p.rect_filled(Rect::from_min_max(rect.min, pos2(x, rect.max.y)), 2.0, fill);
            if unity {
                let u = rect.min.x + at_rest * rect.width();
                p.line_segment([pos2(u, rect.min.y), pos2(u, rect.max.y)], line);
            }
            // Inside the track at either end, where there is a neighbour.
            let x = x.clamp(rect.min.x + 2.0, rect.max.x - 2.0);
            p.rect_filled(
                Rect::from_center_size(pos2(x, rect.center().y), vec2(4.0, rect.height() + 2.0)),
                1.0,
                theme::text(),
            );
        }
    }
}

/// A fader and its meter, standing up in one well: the fader's slot on the
/// left, filled up to the gain in `fill` as any fader is; the meter beside it,
/// and the scale the two of them share on the right. The handle is on the slot,
/// and the line out of it is the gain on the meter and on the scale.
fn paint_metered(p: &egui::Painter, rect: Rect, db: f32, b: &Ballistics, (fill, ink): (Color32, Color32)) {
    p.rect_filled(rect, 2.0, theme::void());
    let w = rect.width();
    let lane = (w * 0.34).clamp(8.0, 26.0);
    let scale = if w >= SCALE_AT { SCALE_W } else { 0.0 };
    let place = |db: f32| rect.max.y - db_to_travel(db) * rect.height();

    // The slot, and how much of it is below the handle.
    let mid = rect.min.x + 1.0 + lane * 0.5;
    let slot = Rect::from_x_y_ranges(mid - 2.0..=mid + 2.0, rect.shrink(2.0).y_range());
    let y = place(db);
    p.rect_filled(slot, 2.0, theme::row());
    p.rect_filled(slot.with_min_y(y.clamp(slot.min.y, slot.max.y)), 2.0, fill);

    let meter = Rect::from_x_y_ranges(
        rect.min.x + lane + 4.0..=rect.max.x - scale - 1.0,
        rect.y_range(),
    );
    crate::meter::draw(p, meter, b, db_to_travel);

    // The scale: as many of its numbers as there is height for.
    if scale > 0.0 {
        let font = egui::FontId::proportional(7.5);
        let mut last = f32::NEG_INFINITY;
        for tick in crate::meter::TICKS {
            let at = place(tick);
            if at - last < 9.0 || at + 4.0 > rect.max.y {
                continue;
            }
            last = at;
            p.text(
                pos2(rect.max.x - 2.0, at),
                egui::Align2::RIGHT_CENTER,
                format!("{:.0}", tick.abs()),
                font.clone(),
                theme::text_dim(),
            );
        }
    }
    // Where nothing is turned up or down, on the slot; the meter has a notch.
    let unity = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.7));
    p.hline(rect.min.x + 1.0..=meter.min.x - 1.0, place(0.0), unity);

    // The line, with an edge to stand out from a loud meter by.
    let y = y.clamp(rect.min.y + 1.0, rect.max.y - 1.0);
    let line = Rect::from_x_y_ranges(mid..=meter.max.x, y - 0.75..=y + 0.75);
    p.rect_filled(line.expand2(vec2(0.0, 1.0)), 0.0, theme::void());
    p.rect_filled(line, 0.0, ink);
    // The handle, inside the well at either end.
    let h = (rect.height() * 0.2).clamp(7.0, 12.0);
    let at = y.clamp(rect.min.y + h * 0.5, rect.max.y - h * 0.5);
    let cap = Rect::from_center_size(pos2(mid, at), vec2(lane, h));
    p.rect_filled(cap.expand(1.0), 2.5, theme::void());
    p.rect_filled(cap, 2.0, ink);
    p.hline(cap.shrink(2.0).x_range(), at, Stroke::new(1.0, theme::void()));
}

/// What a width covers of a bar, from its middle out.
fn spread(rect: Rect, width: f32) -> Rect {
    let across = rect.width() * (width / WIDTH_MAX).clamp(0.0, 1.0);
    Rect::from_center_size(rect.center(), vec2(across, rect.height()))
}

fn width_fill(driven: bool) -> Color32 {
    match driven {
        true => theme::lane_curve().gamma_multiply(0.8),
        false => theme::text_dim().gamma_multiply(0.6),
    }
}

/// Where a drag began: the pointer then, and what the control read.
#[derive(Clone, Copy, Default)]
struct Began(Pos2, f32);

/// [`drag`] for a control that is taken hold of where it is and does not go to
/// the pointer. `value` has what it read when the drag began, where that was,
/// and how far to the right the pointer has come since. What it makes of a
/// pointer past the end of its range is the end.
fn pull(
    ui: &Ui,
    resp: &Response,
    id: egui::Id,
    reads: f32,
    value: impl FnOnce(f32, Pos2, f32) -> Command,
) -> Option<Intent> {
    let id_began = id.with("began");
    if resp.drag_started() {
        let at = ui.input(|i| i.pointer.press_origin());
        let at = at.or(resp.interact_pointer_pos()).unwrap_or_default();
        ui.data_mut(|d| d.insert_temp(id_began, Began(at, reads)));
    }
    let Began(at, from) = ui.data(|d| d.get_temp(id_began)).unwrap_or_default();
    drag(ui, resp, id, |pos| value(from, at, pos.x - at.x))
}

/// A width pulled `by` points from `from`, by whichever half of the bar was
/// taken hold of: outwards is wider. It stops at mono, and does not come out
/// again on the other side. In whole per cents, and holding on to 100 a
/// little, since that is where most of them belong.
fn pulled(rect: Rect, id: TrackId, (from, at, by): (f32, Pos2, f32)) -> Command {
    let out = match at.x >= rect.center().x {
        true => by,
        false => -by,
    };
    let width = from + out / (rect.width() * 0.5) * WIDTH_MAX;
    let width = (width * 100.0).round() / 100.0;
    let width = match (width - 1.0).abs() < 0.04 {
        true => 1.0,
        false => width.clamp(0.0, WIDTH_MAX),
    };
    TrackCommand::SetWidth { id, width }.into()
}

/// A frequency in few letters: 150, 1.2k, 12k.
pub fn hz_text(hz: f32) -> String {
    match hz.round() {
        hz if hz < 1_000.0 => format!("{hz}"),
        hz if hz < 9_950.0 => format!("{}k", (hz / 100.0).round() / 10.0),
        hz => format!("{:.0}k", hz / 1_000.0),
    }
}

/// A width as it is read: per cent of what came in.
pub fn width_text(width: f32) -> String {
    match (width * 100.0).round() as i32 {
        0 => "mono".into(),
        n => format!("{n}%"),
    }
}

/// A pan as a header writes it: C, or how far to which side out of a hundred.
pub fn pan_text(pan: f32) -> String {
    match (pan * 100.0).round() as i32 {
        0 => "C".into(),
        n if n < 0 => format!("L{}", -n),
        n => format!("R{n}"),
    }
}

/// What the mute button of a track that another's solo is silencing says.
pub const SILENCED: &str = "Silent while another track is soloed";

/// The ring round that button: not lit, since the track is not muted, and not
/// the same as one that is heard either.
pub fn silenced(p: &egui::Painter, chip: egui::Rect) {
    let edge = egui::Stroke::new(1.0, crate::theme::mute_on());
    p.rect_stroke(chip, 2.0, edge, egui::StrokeKind::Inside);
}
