//! **A knob for what is in the map**, or a small number: a zone's root, a
//! group's cutoff. It looks and turns as a parameter's does, and it is not one:
//! there can be thousands of zones, and no host wants a parameter for each.

use applause_session::sampler::map::{Map, Zone};
use applause_session::ParamInfo;
use egui::{vec2, Align2, CursorIcon, FontId, Id, Rect, Response, Sense, Stroke, TextEdit, Ui};

use super::{book, State};
use crate::clicks::Twice as _;
use crate::faces::controls::{self, angle, arc, NAME, VALUE};
use crate::faces::desk::{Desk, Unit};
use crate::{a11y, intent, theme};

/// How far a hand moves for the whole of it, and how much slower with Shift.
const TURN: f32 = 170.0;
const FINE: f32 = 0.12;

/// What it looks like, and where.
#[derive(Clone, Copy)]
pub enum Look {
    Knob(Rect),
    /// A number with its name before it, or by itself in the middle.
    Field(Rect),
}

/// What a hand did to it this frame.
pub enum Turned {
    Still,
    /// It is being dragged, and is here now.
    To(f32),
    /// A notch of the wheel.
    Notch(f32),
    /// Set at once: typed in, or put back.
    Set(f32),
}

/// Draw one that stands at `value`.
pub fn dial(
    desk: &Desk<'_, '_>,
    ui: &Ui,
    id: Id,
    look: Look,
    info: &ParamInfo,
    (name, unit): (&str, Unit),
    value: f32,
) -> (Response, Turned) {
    let (Look::Knob(rect) | Look::Field(rect)) = look;
    let sense = match desk.dim {
        true => Sense::hover(),
        false => Sense::click_and_drag(),
    };
    let resp = ui.interact(rect, id, sense);
    a11y::slider(&resp, &info.name, value.into());
    let turned = match desk.dim {
        true => Turned::Still,
        false => turn(ui, &resp, id, info, unit, value),
    };
    let shown = match turned {
        Turned::Still => value,
        Turned::To(v) | Turned::Notch(v) | Turned::Set(v) => v,
    };
    let faint = |c: egui::Color32| match desk.dim {
        true => c.gamma_multiply(0.4),
        false => c,
    };
    let lit = !desk.dim && (resp.hovered() || resp.dragged());
    if let Look::Field(rect) = look {
        let ink = match lit || (shown - info.default).abs() > 1e-6 {
            true => theme::text(),
            false => theme::text_dim(),
        };
        desk.entry(ui, rect, name, &unit.say(info, shown), lit, ink);
        return (resp.on_hover_cursor(CursorIcon::ResizeVertical), turned);
    }
    let p = ui.painter();
    let (small, large) = (FontId::proportional(NAME), FontId::proportional(VALUE));
    let quiet = faint(theme::text_dim());
    p.text(rect.center_top(), Align2::CENTER_TOP, name, small, quiet);
    let (centre, radius) = controls::dial(rect);
    let at = |v: f32| angle(info.travel(v));
    let (now, home) = (at(shown), at(info.default));
    let track = Stroke::new(3.0, faint(theme::grid_bar()));
    p.add(arc(centre, radius, angle(0.0), angle(1.0), track));
    if (now - home).abs() > 0.01 {
        let lit = Stroke::new(3.0, faint(desk.accent));
        p.add(arc(centre, radius, home, now, lit));
    }
    let face = match lit {
        true => theme::row_focus(),
        false => theme::slot(),
    };
    let edge = Stroke::new(1.0, faint(theme::grid_bar()));
    p.circle(centre, radius - 4.0, faint(face), edge);
    let hand = vec2(now.sin(), -now.cos());
    let ends = [centre + hand * 4.5, centre + hand * (radius - 5.0)];
    p.line_segment(ends, Stroke::new(2.0, faint(theme::text())));
    let moved = (shown - info.default).abs() > 1e-6 || lit;
    let ink = match moved {
        true => faint(theme::text()),
        false => quiet,
    };
    let said = unit.say(info, shown);
    p.text(
        rect.center_bottom(),
        Align2::CENTER_BOTTOM,
        said,
        large,
        ink,
    );
    (resp.on_hover_cursor(CursorIcon::ResizeVertical), turned)
}

fn turn(ui: &Ui, resp: &Response, id: Id, info: &ParamInfo, unit: Unit, value: f32) -> Turned {
    if let Some(v) = typed(resp, id, info, unit, value) {
        return Turned::Set(v);
    }
    if resp.twice() {
        intent::end_drag(ui, id);
        return Turned::Set(info.default);
    }
    let kept = id.with("travel");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(kept, info.travel(value)));
    }
    if resp.dragged() {
        let (d, fine) = ui.input(|i| (i.pointer.delta(), i.modifiers.shift));
        let slow = if fine { FINE } else { 1.0 };
        let was: f32 = ui.data(|d| d.get_temp(kept)).unwrap_or(info.travel(value));
        let now = (was + (d.x - d.y) / TURN * slow).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(kept, now));
        return Turned::To(info.at(now));
    }
    if resp.drag_stopped() {
        intent::end_drag(ui, id);
    }
    if !resp.hovered() {
        return Turned::Still;
    }
    let (mut notches, fine) = controls::wheel(ui);
    if info.stepped {
        let kept = id.with("notches");
        let sum = notches + ui.data(|d| d.get_temp(kept)).unwrap_or(0.0);
        notches = sum.round();
        ui.data_mut(|d| d.insert_temp(kept, sum - notches));
    }
    if notches == 0.0 {
        return Turned::Still;
    }
    let v = match info.stepped {
        true => value + notches,
        false => {
            let step = if fine { 0.004 } else { 0.02 };
            info.at((info.travel(value) + notches * step).clamp(0.0, 1.0))
        }
    };
    Turned::Notch(v.clamp(info.min, info.max))
}

/// The menu under the right button: a number typed in, or back to where it
/// rests.
fn typed(resp: &Response, id: Id, info: &ParamInfo, unit: Unit, value: f32) -> Option<f32> {
    let mut to = None;
    resp.context_menu(|ui| {
        ui.set_min_width(140.0);
        ui.label(&info.name);
        let kept = id.with("typed");
        let mut text: String = ui
            .data(|d| d.get_temp(kept))
            .unwrap_or_else(|| unit.say(info, value));
        let field = ui.add(TextEdit::singleline(&mut text).desired_width(120.0));
        a11y::text(&field, format!("Type {}", info.name), &text);
        ui.data_mut(|d| d.insert_temp(kept, text.clone()));
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            to = unit.read(info, &text);
        }
        if ui.button("Back to where it rests").clicked() {
            to = Some(info.default);
        }
        if to.is_some() {
            ui.data_mut(|d| d.remove_temp::<String>(kept));
            ui.close();
        }
    });
    to
}

/// One number of the zones that are picked: turning it moves each of them as
/// far.
#[allow(clippy::too_many_arguments)]
pub fn zones(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    state: &State,
    look: Look,
    info: ParamInfo,
    named: (&str, Unit),
    get: fn(&Zone) -> f32,
    put: fn(&mut Zone, f32),
) {
    let rest = get(&Zone::default());
    let info = ParamInfo {
        default: rest.clamp(info.min, info.max),
        ..info
    };
    let now = state.zone().map_or(info.default, get);
    let id = desk.id_of(("zone", info.name.clone()));
    let was = desk.dim;
    desk.dim |= state.zone().is_none();
    let (resp, turned) = dial(desk, ui, id, look, &info, named, now);
    desk.dim = was;
    let (v, together) = match turned {
        Turned::Still => return,
        // Back to where it rests is that for all of them, and not as far.
        Turned::Set(v) => (v, false),
        Turned::To(v) | Turned::Notch(v) => (v, true),
    };
    let map = state.book.with(|m| {
        state.each(m, |z| {
            let to = match together {
                true => get(z) + v - now,
                false => v,
            };
            put(z, to.clamp(info.min, info.max));
        })
    });
    give(desk, ui, &resp, id, turned, &map);
}

/// Put what a knob has made of the map where it goes.
pub fn give(desk: &mut Desk<'_, '_>, ui: &Ui, resp: &Response, id: Id, turned: Turned, map: &Map) {
    match turned {
        Turned::Still => {}
        Turned::To(_) => book::drag(desk, ui, resp, id, map),
        Turned::Set(_) => book::put(desk, map),
        Turned::Notch(_) => {
            let patch = book::patch(desk, map);
            desk.nudge_by(ui, id, vec![patch]);
        }
    }
}
