//! **The controls**: a knob, a switch, a choice and the labelled box they stand
//! in. One look for every processor: a name over it, the number under it, and
//! one colour for whatever has been moved from where it rests.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontId, Rect, Response, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2,
};
use std::f32::consts::PI;

use super::desk::{Desk, Unit};
use super::{ink, GAP};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

/// What a knob takes up, its name and its number included.
pub const KNOB: Vec2 = vec2(58.0, 66.0);
const DIAL: f32 = 15.0;
/// What the controls in a labelled box take up: room for two rows of choices,
/// so that boxes side by side are as high as one another.
const SHELF: f32 = 78.0;
/// How far the pointer travels for a whole turn, in points, and how much
/// slower with Shift.
const TURN: f32 = 170.0;
const FINE: f32 = 0.12;
/// Either end of a knob's travel, from straight up.
const SWEEP: f32 = 0.75 * PI;

pub const NAME: f32 = 10.0;
pub const VALUE: f32 = 10.5;
/// A switch or a choice, and the line its name is on.
const ROW: f32 = 20.0;
const LABEL: f32 = 14.0;

fn faint(c: Color32, dim: bool) -> Color32 {
    match dim {
        true => c.gamma_multiply(0.4),
        false => c,
    }
}

/// Where the dial of a knob in `rect` is, and how big.
pub fn dial(rect: Rect) -> (egui::Pos2, f32) {
    let radius = DIAL.min((rect.height() - (KNOB.y - 2.0 * DIAL)) / 2.0);
    let centre = pos2(rect.center().x, rect.min.y + LABEL + radius + 3.0);
    (centre, radius)
}

/// Which way a knob points that is so much of the way round, from straight up.
pub fn angle(travel: f32) -> f32 {
    (travel * 2.0 - 1.0) * SWEEP
}

/// Part of a circle, as a line: from `a` to `b`, clockwise from straight up.
pub fn arc(centre: egui::Pos2, radius: f32, a: f32, b: f32, stroke: Stroke) -> Shape {
    bent(centre, radius, a, b, 2.5, stroke)
}

/// The same with a corner every so many points along it.
fn bent(centre: egui::Pos2, radius: f32, a: f32, b: f32, every: f32, stroke: Stroke) -> Shape {
    let steps = (((b - a).abs() * radius / every).ceil() as usize).max(2);
    let at = |k: usize| {
        let t = a + (b - a) * k as f32 / steps as f32;
        centre + radius * vec2(t.sin(), -t.cos())
    };
    Shape::line((0..=steps).map(at).collect(), stroke)
}

impl Desk<'_, '_> {
    /// A knob for one parameter. Drag it up or sideways, slower with Shift;
    /// the wheel nudges it; a double click puts it back.
    pub fn knob(&mut self, ui: &mut Ui, param: u32, name: &str, unit: Unit) -> Response {
        let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
        self.knob_at(ui, rect, param, name, unit)
    }

    /// The same in a place of its own, as big as there is room for.
    pub fn knob_at(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        param: u32,
        name: &str,
        unit: Unit,
    ) -> Response {
        let info = self.info(param);
        self.knob_saying(ui, rect, param, name, unit, &|v| unit.say(info, v))
    }

    /// The same, saying its number as `say` does: for a parameter that holds
    /// a place on another knob's scale.
    pub fn knob_saying(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        param: u32,
        name: &str,
        unit: Unit,
        say: &dyn Fn(f32) -> String,
    ) -> Response {
        let info = self.info(param);
        let (value, driven) = self.reads(param);
        let id = self.id(param);
        let sense = match self.dim {
            true => Sense::hover(),
            false => Sense::click_and_drag(),
        };
        let resp = ui.interact(rect, id, sense);
        let said = if self.twice { name } else { &info.name };
        a11y::slider(&resp, said, value.into());
        let mut shown = value;
        if !self.dim {
            shown = self.turn(ui, &resp, param, value);
            self.menu(&resp, param, unit);
        }

        let dim = self.dim;
        let p = ui.painter();
        let held = resp.dragged();
        let lit = !dim && (resp.hovered() || held);
        p.text(
            rect.center_top(),
            Align2::CENTER_TOP,
            name,
            FontId::proportional(NAME),
            faint(theme::text_dim(), dim),
        );
        let (centre, dial) = dial(rect);
        let angle = |v: f32| angle(info.travel(v));
        let (at, home) = (angle(shown), angle(info.default));
        let track = Stroke::new(3.0, faint(theme::grid_bar(), dim));
        let every = if self.many { 4.0 } else { 2.5 };
        p.add(bent(centre, dial, -SWEEP, SWEEP, every, track));
        // From where it rests to where it is: nothing has been moved, nothing
        // is lit.
        // A knob its lane has wears the lane's colour, as a fader does.
        let accent = match driven {
            true => faint(theme::lane_curve(), dim),
            false => faint(self.accent, dim),
        };
        if (at - home).abs() > 0.01 {
            let lit = Stroke::new(3.0, accent);
            p.add(bent(centre, dial, home, at, every, lit));
            let tick = vec2(home.sin(), -home.cos());
            let mark = [centre + tick * (dial + 2.0), centre + tick * (dial + 4.5)];
            p.line_segment(mark, Stroke::new(1.5, accent));
        }
        let face = match lit {
            true => theme::row_focus(),
            false => theme::slot(),
        };
        p.circle(
            centre,
            dial - 4.0,
            faint(face, dim),
            Stroke::new(1.0, faint(theme::grid_bar(), dim)),
        );
        let hand = vec2(at.sin(), -at.cos());
        p.line_segment(
            [centre + hand * 4.5, centre + hand * (dial - 5.0)],
            Stroke::new(
                2.0,
                match driven {
                    true => accent,
                    false => faint(theme::text(), dim),
                },
            ),
        );
        if self.automated(param) {
            p.circle_filled(
                centre + vec2(dial + 4.0, -dial + 1.0),
                2.0,
                faint(theme::lane_curve(), dim),
            );
        }
        let moved = (shown - info.default).abs() > 1e-6 || lit;
        p.text(
            rect.center_bottom(),
            Align2::CENTER_BOTTOM,
            say(shown),
            FontId::proportional(VALUE),
            faint(
                match moved {
                    true => theme::text(),
                    false => theme::text_dim(),
                },
                dim,
            ),
        );
        resp.on_hover_cursor(CursorIcon::ResizeVertical)
    }

    /// A number with its name before it, for what is counted and seldom
    /// changed: the same hand turns it as a knob, and it is quieter on the page.
    /// With no name the number is in the middle.
    pub fn field_at(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        param: u32,
        name: &str,
        say: &dyn Fn(&applause_session::ParamInfo, f32) -> String,
        unit: Unit,
    ) -> Response {
        let info = self.info(param);
        let (value, driven) = self.reads(param);
        let sense = match self.dim {
            true => Sense::hover(),
            false => Sense::click_and_drag(),
        };
        let resp = ui.interact(rect, self.id(param), sense);
        a11y::slider(&resp, &info.name, value.into());
        let mut shown = value;
        if !self.dim {
            shown = self.turn(ui, &resp, param, value);
            self.menu(&resp, param, unit);
        }
        let lit = resp.hovered() || resp.dragged();
        let ink = match (driven, lit || (shown - info.default).abs() > 1e-6) {
            (true, _) => theme::lane_curve(),
            (_, true) => theme::text(),
            _ => theme::text_dim(),
        };
        self.entry(ui, rect, name, &say(info, shown), lit, ink);
        resp.on_hover_cursor(CursorIcon::ResizeVertical)
    }

    /// One of a few, in as little room as [`field_at`](Self::field_at) takes: a
    /// click has the list.
    pub fn picked_at(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        param: u32,
        name: &str,
        say: &dyn Fn(&str) -> String,
    ) -> Response {
        let info = self.info(param);
        let now = self.value(param);
        let resp = ui.interact(rect, self.id(param), Sense::click());
        let label = info.choice_at(now).map_or("", |(_, l)| l.as_str());
        a11y::button(&resp, &info.name);
        self.entry(ui, rect, name, &say(label), resp.hovered(), theme::text());
        self.menu(&resp, param, Unit::Plain);
        egui::Popup::menu(&resp).show(|ui| {
            for (v, l) in &info.choices {
                if ui.selectable_label(l == label, say(l)).clicked() {
                    self.set(&[(param, *v)]);
                    ui.close();
                }
            }
        });
        resp.on_hover_cursor(CursorIcon::PointingHand)
    }

    /// How a field looks: its name, and what it says in a well.
    pub fn entry(&self, ui: &Ui, rect: Rect, name: &str, said: &str, lit: bool, ink: Color32) {
        let p = ui.painter();
        let font = FontId::proportional(NAME);
        let dim = faint(theme::text_dim(), self.dim);
        let named = p.layout_no_wrap(name.into(), font, dim);
        let mut well = rect;
        if !name.is_empty() {
            let at = pos2(rect.min.x, rect.center().y - named.size().y * 0.5);
            well.min.x += named.size().x + 3.0;
            p.galley(at, named, dim);
        }
        let fill = match lit {
            true => theme::row_focus(),
            false => theme::slot(),
        };
        p.rect(
            well,
            CornerRadius::same(3),
            faint(fill, self.dim),
            Stroke::new(1.0, faint(theme::grid_bar(), self.dim)),
            StrokeKind::Inside,
        );
        p.text(
            well.center(),
            Align2::CENTER_CENTER,
            said,
            FontId::proportional(NAME),
            faint(ink, self.dim),
        );
    }

    /// The gestures of a knob on `resp`, whatever it looks like. Returns where
    /// the parameter is now.
    pub fn turn(&mut self, ui: &Ui, resp: &Response, param: u32, value: f32) -> f32 {
        self.turn_by(ui, resp, param, value, &|d| (d.x - d.y) / TURN)
    }

    /// The same where a hand goes some other way: `along` is how much of the
    /// whole travel a movement of the pointer is.
    pub fn turn_by(
        &mut self,
        ui: &Ui,
        resp: &Response,
        param: u32,
        value: f32,
        along: &dyn Fn(Vec2) -> f32,
    ) -> f32 {
        let info = self.info(param);
        let id = self.id(param);
        if resp.twice() {
            self.reset(ui, param);
            return info.default;
        }
        // How far round it is while it is held, kept apart from the value so
        // that a stepped one can be turned slowly, and a hand that went past
        // the end comes back at once.
        let at = id.with("travel");
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(at, info.travel(value)));
        }
        if resp.dragged() {
            let (d, fine) = ui.input(|i| (i.pointer.delta(), i.modifiers.shift));
            let slow = if fine { FINE } else { 1.0 };
            let was: f32 = ui.data(|d| d.get_temp(at)).unwrap_or(info.travel(value));
            let now = (was + along(d) * slow).clamp(0.0, 1.0);
            ui.data_mut(|d| d.insert_temp(at, now));
            let v = info.at(now);
            self.drag(ui, resp, id, &[(param, v)]);
            return v;
        }
        // The first frame of a drag is told from a click by how far it went,
        // so the gesture is closed whether or not anything moved.
        if resp.drag_stopped() {
            intent::end_drag(ui, id);
        }
        if resp.hovered() {
            let (mut notches, fine) = wheel(ui);
            if info.stepped {
                // One notch is one step, however many frames it is spread over.
                let at = id.with("notches");
                let sum = notches + ui.data(|d| d.get_temp(at)).unwrap_or(0.0);
                notches = sum.round();
                ui.data_mut(|d| d.insert_temp(at, sum - notches));
            }
            if notches != 0.0 {
                let v = match info.stepped {
                    true => value + notches,
                    false => {
                        let step = if fine { 0.004 } else { 0.02 };
                        info.at((info.travel(value) + notches * step).clamp(0.0, 1.0))
                    }
                }
                .clamp(info.min, info.max);
                if v != value {
                    self.nudge(ui, id, &[(param, v)]);
                }
                return v;
            }
        }
        value
    }

    /// A switch with its name in it, lit while it is on.
    pub fn switch(&mut self, ui: &mut Ui, param: u32, name: &str) -> Response {
        let on = self.is_on(param);
        let resp = self.lamp(ui, self.id(param), name, on);
        a11y::toggle(&resp, &self.info(param).name, on);
        self.menu(&resp, param, Unit::Plain);
        if resp.clicked() {
            self.set(&[(param, !on as u8 as f32)]);
        }
        resp
    }

    /// How a switch looks, for one that is not a parameter.
    pub fn lamp(&self, ui: &mut Ui, id: egui::Id, name: &str, on: bool) -> Response {
        let dim = self.dim;
        let font = FontId::proportional(VALUE);
        let galley = ui
            .painter()
            .layout_no_wrap(name.into(), font, Color32::PLACEHOLDER);
        let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 16.0, ROW), Sense::hover());
        let sense = match dim {
            true => Sense::hover(),
            false => Sense::click(),
        };
        let resp = ui.interact(rect, id, sense);
        let fill = match on {
            true => self.accent,
            false if resp.hovered() => theme::row_focus(),
            false => theme::slot(),
        };
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(4),
            faint(fill, dim),
            Stroke::new(1.0, faint(theme::grid_bar(), dim || on)),
            StrokeKind::Inside,
        );
        let text = match on {
            true => ink(self.accent),
            false => theme::text(),
        };
        p.galley(
            rect.center() - galley.size() * 0.5,
            galley,
            faint(text, dim),
        );
        resp
    }

    /// One of a few, side by side.
    pub fn pills(&mut self, ui: &mut Ui, param: u32, names: &[&str]) {
        let now = self.value(param).round() as usize;
        let whole = self.info(param).name.clone();
        let font = FontId::proportional(VALUE);
        let galleys: Vec<_> = names
            .iter()
            .map(|n| {
                ui.painter()
                    .layout_no_wrap((*n).into(), font.clone(), Color32::PLACEHOLDER)
            })
            .collect();
        let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 14.0).collect();
        let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum(), ROW), Sense::hover());
        let dim = self.dim;
        ui.painter().rect(
            rect,
            CornerRadius::same(4),
            faint(theme::slot(), dim),
            Stroke::new(1.0, faint(theme::grid_bar(), dim)),
            StrokeKind::Inside,
        );
        let mut x = rect.min.x;
        for (k, (galley, w)) in galleys.into_iter().zip(widths).enumerate() {
            let cell = Rect::from_min_size(pos2(x, rect.min.y), vec2(w, ROW));
            x += w;
            let sense = match dim {
                true => Sense::hover(),
                false => Sense::click(),
            };
            let resp = ui.interact(cell, self.id(param).with(k), sense);
            let on = k == now;
            a11y::toggle(&resp, format!("{whole}: {}", names[k]), on);
            self.menu(&resp, param, Unit::Plain);
            if on || resp.hovered() {
                let fill = match on {
                    true => self.accent,
                    false => theme::row_focus(),
                };
                ui.painter()
                    .rect_filled(cell.shrink(1.0), 3.0, faint(fill, dim));
            }
            let text = match on {
                true => ink(self.accent),
                false => theme::text(),
            };
            ui.painter().galley(
                cell.center() - galley.size() * 0.5,
                galley,
                faint(text, dim),
            );
            if resp.clicked() && !on {
                self.set(&[(param, k as f32)]);
            }
        }
    }

    /// One of many, in a list that drops down. Its name is over it, and has
    /// the menu: a widget with a list of its own cannot have another.
    pub fn choice(&mut self, ui: &mut Ui, param: u32, name: &str, width: f32) {
        self.choice_among(ui, param, name, width, &|_| true);
    }

    /// The same, with only those of them in the list that `among` says can be
    /// had as things stand, and the one it is.
    pub fn choice_among(
        &mut self,
        ui: &mut Ui,
        param: u32,
        name: &str,
        width: f32,
        among: &dyn Fn(f32) -> bool,
    ) {
        let info = self.info(param);
        let now = self.value(param);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let (rect, _) = ui.allocate_exact_size(vec2(width, LABEL), Sense::hover());
            let label = ui.interact(rect, self.id(param), Sense::click());
            self.menu(&label, param, Unit::Plain);
            ui.painter().text(
                // Level with the names over the knobs beside it.
                rect.left_center() - vec2(0.0, 2.0),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(NAME),
                faint(theme::text_dim(), self.dim),
            );
            let label = info.choice_at(now).map_or("", |(_, l)| l.as_str());
            let mut to = None;
            ui.add_enabled_ui(!self.dim, |ui| {
                let combo =
                    egui::ComboBox::from_id_salt(("face choice", self.instance.id.get(), param))
                        .selected_text(egui::RichText::new(label).size(VALUE))
                        .width(width)
                        .height(340.0)
                        .show_ui(ui, |ui| {
                            for (v, label) in &info.choices {
                                let on = info.choice_at(now).is_some_and(|(n, _)| n == v);
                                if !on && !among(*v) {
                                    continue;
                                }
                                if ui.selectable_label(on, label).clicked() {
                                    to = Some(*v);
                                }
                            }
                        })
                        .response;
                combo.widget_info(|| {
                    let mut w = egui::WidgetInfo::labeled(
                        egui::WidgetType::ComboBox,
                        true,
                        info.name.clone(),
                    );
                    w.current_text_value = Some(label.into());
                    w
                });
            });
            if let Some(v) = to {
                self.set(&[(param, v)]);
            }
        });
    }

    /// Something in a picture to take hold of: a ring at `at`, with a name for
    /// whoever cannot see it. Returns where it has been dragged to while it is
    /// held, slower with Shift; what that means is the caller's.
    pub fn handle(
        &mut self,
        ui: &Ui,
        p: &egui::Painter,
        name: &str,
        at: egui::Pos2,
        id: egui::Id,
    ) -> (Response, Option<egui::Pos2>) {
        let reach = Rect::from_center_size(at, vec2(20.0, 20.0));
        let resp = ui.interact(reach, id, Sense::click_and_drag());
        a11y::button(&resp, name);
        let lit = resp.hovered() || resp.dragged();
        p.circle(
            at,
            if lit { 6.0 } else { 5.0 },
            match lit {
                true => self.accent,
                false => super::well().lerp_to_gamma(self.accent, 0.35),
            },
            Stroke::new(1.5, if lit { theme::text() } else { self.accent }),
        );
        let held = id.with("held");
        if resp.drag_started() {
            ui.data_mut(|d| d.insert_temp(held, at));
        }
        let mut to = None;
        if resp.dragged() {
            let was = ui.data(|d| d.get_temp(held)).unwrap_or(at);
            let fine = ui.input(|i| i.modifiers.shift);
            let now = was + resp.drag_delta() * if fine { 0.15 } else { 1.0 };
            ui.data_mut(|d| d.insert_temp(held, now));
            to = Some(now);
        } else if resp.drag_stopped() {
            intent::end_drag(ui, id);
        }
        (resp.on_hover_cursor(CursorIcon::Grab), to)
    }

    /// A labelled box with controls side by side in it.
    pub fn section(&mut self, ui: &mut Ui, title: &str, add: impl FnOnce(&mut Self, &mut Ui)) {
        egui::Frame::new()
            .fill(theme::row_alt())
            .stroke(Stroke::new(1.0, theme::grid()))
            .corner_radius(5)
            .inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 5,
                bottom: 6,
            })
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    ui.label(
                        egui::RichText::new(title)
                            .size(NAME)
                            .strong()
                            .color(theme::text()),
                    );
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = vec2(GAP * 0.5, 4.0);
                        ui.set_min_height(SHELF);
                        add(self, ui);
                    });
                });
            });
    }
}

/// How many notches the wheel was turned over what is under the pointer, and
/// whether Shift says finely. It is taken: nothing behind scrolls too.
pub fn wheel(ui: &Ui) -> (f32, bool) {
    /// Points of scrolling in a notch.
    const NOTCH: f32 = 50.0;
    ui.input_mut(|i| {
        // Shift turns a wheel sideways.
        let d = i.smooth_scroll_delta;
        let d = if d.y != 0.0 { d.y } else { d.x };
        i.smooth_scroll_delta = Vec2::ZERO;
        (d / NOTCH, i.modifiers.shift)
    })
}

/// Text in a picture: small, and dim unless it is what matters.
pub fn small(
    p: &egui::Painter,
    at: egui::Pos2,
    align: Align2,
    text: &str,
    colour: Color32,
) -> Rect {
    p.text(at, align, text, FontId::proportional(NAME), colour)
}
