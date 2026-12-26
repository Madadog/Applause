//! **The face of the granular effect.** The tape with the grains on it is the
//! picture ([`cloud`]); where they are cut from and how far they are transposed
//! is taken hold of there. Under it is everything else about them, and along
//! the bottom the LFO with what it moves.

mod cloud;

use applause_session::effects::granular::params::param as p;
use applause_session::effects::granular::told;
use egui::{
    pos2, vec2, Align2, CornerRadius, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui,
};

use super::controls::{angle, arc, dial, KNOB, VALUE};
use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use super::{Head, GAP};
use crate::{a11y, theme};

pub const WIDTH: f32 = 836.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

#[derive(Default)]
pub struct State {
    cloud: cloud::State,
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    cloud::show(desk, ui, live, &mut state.granular.cloud, heard);
    let lfo = live.told.last().and_then(|r| r.get(told::LFO).copied());
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        place(desk, ui, lfo);
        grains(desk, ui, lfo);
        pitch(desk, ui, lfo);
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        shape(desk, ui);
        again(desk, ui);
        out(desk, ui);
    });
    ui.add_space(GAP);
    moving(desk, ui, lfo);
}

/// A knob that the LFO can move, with how far it does so drawn round it. `to`
/// is where it is with so much of the LFO.
fn moved(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    knob: (u32, &str, Unit),
    lfo: Option<f32>,
    by: u32,
    to: impl Fn(f32) -> f32,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
    let (param, name, unit) = knob;
    let resp = desk.knob_at(ui, rect, param, name, unit);
    if desk.value(by) == 0.0 || desk.dim {
        return resp;
    }
    let info = desk.info(param);
    let at = |lfo: f32| angle(info.travel(to(lfo).clamp(info.min, info.max)));
    let (centre, radius) = dial(rect);
    let (a, b) = (at(-1.0), at(1.0));
    let line = Stroke::new(1.8, crate::visualiser::tint(0));
    let q = ui.painter();
    q.add(arc(centre, radius + 3.5, a.min(b), a.max(b), line));
    if let Some(lfo) = lfo {
        let at = at(lfo);
        let dot = centre + (radius + 3.5) * vec2(at.sin(), -at.cos());
        q.circle_filled(dot, 2.2, theme::text());
    }
    resp
}

/// Two switches, one over the other, level with the knobs beside them.
fn switches(desk: &mut Desk<'_, '_>, ui: &mut Ui, all: &[(u32, &str, &str)]) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(12.0);
        for (param, name, help) in all {
            desk.switch(ui, *param, name).on_hover_text(*help);
        }
    });
}

fn place(desk: &mut Desk<'_, '_>, ui: &mut Ui, lfo: Option<f32>) {
    desk.section(ui, "Where", |desk, ui| {
        let hold = "Hold the tape: every grain from now on is cut from what is on it";
        let sync = "Keep time with the song";
        let all = [(p::FREEZE, "Freeze", hold), (p::SYNC, "Sync", sync)];
        switches(desk, ui, &all);
        match desk.is_on(p::SYNC) {
            true => desk.choice(ui, p::BEHIND, "how far back", 66.0),
            false => {
                let (v, by) = (desk.value(p::POSITION), desk.value(p::TO_POSITION));
                let knob = (p::POSITION, "how far back", Unit::Seconds);
                moved(desk, ui, knob, lfo, p::TO_POSITION, |l| v * (1.0 + by * l));
            }
        }
        desk.knob(ui, p::SPRAY, "spray", Unit::Seconds)
            .on_hover_text("How much further back than that each grain may be");
    });
}

fn grains(desk: &mut Desk<'_, '_>, ui: &mut Ui, lfo: Option<f32>) {
    desk.section(ui, "Grains", |desk, ui| {
        let (v, by) = (desk.value(p::SIZE), desk.value(p::TO_SIZE));
        let knob = (p::SIZE, "size", Unit::Ms);
        moved(desk, ui, knob, lfo, p::TO_SIZE, |l| {
            v * (2.0 * by * l).exp2()
        });
        switches(
            desk,
            ui,
            &[(p::EVERY_SYNC, "Sync", "Keep time with the song")],
        );
        match desk.is_on(p::EVERY_SYNC) {
            true => desk.choice(ui, p::EVERY, "one every", 62.0),
            false => {
                let (v, by) = (desk.value(p::DENSITY), desk.value(p::TO_DENSITY));
                let knob = (p::DENSITY, "a second", Unit::Plain);
                moved(desk, ui, knob, lfo, p::TO_DENSITY, |l| {
                    v * (2.0 * by * l).exp2()
                });
            }
        }
        desk.knob(ui, p::JITTER, "jitter", Unit::Percent)
            .on_hover_text("How far from its turn each grain may begin");
        desk.knob(ui, p::REVERSE, "reversed", Unit::Percent)
            .on_hover_text("How many of them are played backwards");
    });
}

fn pitch(desk: &mut Desk<'_, '_>, ui: &mut Ui, lfo: Option<f32>) {
    desk.section(ui, "Pitch", |desk, ui| {
        ui.set_min_width(ui.available_width());
        let (v, by) = (desk.value(p::PITCH), desk.value(p::TO_PITCH));
        let knob = (p::PITCH, "pitch", Unit::Tune);
        moved(desk, ui, knob, lfo, p::TO_PITCH, |l| v + 12.0 * by * l);
        desk.knob(ui, p::SPREAD, "spread", Unit::Tune)
            .on_hover_text("How far up or down from that each grain may be");
        desk.choice(ui, p::SCALE, "and lands on", 118.0);
    });
}

fn shape(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    desk.section(ui, "Each of them", |desk, ui| {
        desk.choice(ui, p::WINDOW, "window", 78.0);
        desk.knob(ui, p::WIDTH, "width", Unit::Percent)
            .on_hover_text("How far to the left or right each may be");
        desk.knob(ui, p::LEVELS, "uneven", Unit::Percent)
            .on_hover_text("How much quieter some are than others");
        desk.knob(ui, p::SEED, "seed", Unit::Plain)
            .on_hover_text("The same seed falls the same way every time");
    });
}

fn again(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    desk.section(ui, "Back on to the tape", |desk, ui| {
        desk.knob(ui, p::FEEDBACK, "feedback", Unit::Percent);
        desk.knob(ui, p::LOW_CUT, "low cut", Unit::Hz);
        desk.knob(ui, p::HIGH_CUT, "high cut", Unit::Hz);
    });
}

fn out(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    desk.section(ui, "Smear", |desk, ui| {
        desk.knob(ui, p::SMEAR, "smear", Unit::Percent)
            .on_hover_text("The grains run into one another, and further up ring on");
        desk.dim = desk.value(p::SMEAR) == 0.0;
        desk.knob(ui, p::SMEAR_SIZE, "size", Unit::Percent);
        desk.dim = false;
    });
    desk.section(ui, "Output", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, p::MIX, "mix", Unit::Percent);
        desk.knob(ui, p::OUTPUT, "output", Unit::Db);
    });
}

/// The LFO, and how far it moves each of four things.
fn moving(desk: &mut Desk<'_, '_>, ui: &mut Ui, lfo: Option<f32>) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        desk.choice(ui, p::LFO_SHAPE, "LFO", 92.0);
        ui.vertical(|ui| {
            ui.add_space(15.0);
            desk.switch(ui, p::LFO_SYNC, "Sync")
                .on_hover_text("Keep time with the song");
        });
        match desk.is_on(p::LFO_SYNC) {
            true => desk.choice(ui, p::LFO_ROUND, "once round in", 84.0),
            false => {
                let (rect, _) = ui.allocate_exact_size(vec2(84.0, 35.0), Sense::hover());
                tag(desk, ui, lower(rect), p::LFO_RATE, "rate", Unit::Hz, None);
            }
        }
        let wide = (ui.available_width() - 18.0) / 4.0;
        for (param, name) in [
            (p::TO_POSITION, "how far back"),
            (p::TO_PITCH, "pitch"),
            (p::TO_SIZE, "size"),
            (p::TO_DENSITY, "density"),
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(wide, 35.0), Sense::hover());
            tag(desk, ui, lower(rect), param, name, Unit::Percent, lfo);
        }
    });
}

/// Level with the lists beside it, under their names.
fn lower(rect: Rect) -> Rect {
    Rect::from_min_max(pos2(rect.min.x, rect.max.y - 20.0), rect.max)
}

/// A number to drag, as wide as its name: filled from the middle as far as it
/// is turned, with a mark where the LFO has it now.
fn tag(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    rect: Rect,
    param: u32,
    name: &str,
    unit: Unit,
    lfo: Option<f32>,
) {
    let resp = ui.interact(rect, desk.id(param), Sense::click_and_drag());
    let (info, value) = (desk.info(param), desk.value(param));
    a11y::slider(&resp, &info.name, value.into());
    let shown = desk.turn(ui, &resp, param, value);
    desk.menu(&resp, param, unit);
    let over = resp.hovered() || resp.dragged();
    let q = ui.painter();
    let fill = if over {
        theme::row_focus()
    } else {
        theme::slot()
    };
    let line = Stroke::new(1.0, theme::grid_bar());
    let both = info.min < 0.0;
    q.rect(rect, CornerRadius::same(4), fill, line, StrokeKind::Inside);
    if both && shown != 0.0 {
        // Along the foot, clear of the words.
        let mut well = rect.shrink(2.0);
        well.min.y = well.max.y - 3.0;
        let x = |v: f32| well.center().x + 0.5 * well.width() * v;
        let (a, b) = (x(0.0), x(shown));
        let full = Rect::from_x_y_ranges(a.min(b)..=a.max(b), well.y_range());
        let tint = crate::visualiser::tint(0);
        q.rect_filled(full, 1.0, tint.gamma_multiply(0.8));
        if let Some(lfo) = lfo {
            let at = pos2(x(shown.abs() * lfo), well.center().y);
            q.circle_filled(at, 2.5, theme::text());
        }
    }
    let font = FontId::proportional(VALUE);
    let at = rect.left_center() + vec2(7.0, 0.0);
    q.text(at, Align2::LEFT_CENTER, name, font.clone(), theme::text());
    let ink = match shown == info.default {
        true => theme::text_dim(),
        false => desk.accent,
    };
    let at = rect.right_center() - vec2(7.0, 0.0);
    q.text(at, Align2::RIGHT_CENTER, unit.say(info, shown), font, ink);
    if both {
        resp.on_hover_text("How far the LFO moves it");
    }
}
