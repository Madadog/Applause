//! **The split's face**: where the sound is taken apart, and what is on every
//! part of it.
//!
//! With bands, the spectrum is in as many colours as there are bands, and the
//! crossovers between them are dragged sideways. Under it each part has a box in
//! the same colour: how loud it is, whether it is heard, and the effects that
//! are on it, to be opened, switched off, or added to. The mixer strip shows the
//! same effects in the same colours ([`crate::rack`]), and that is where they are
//! dragged from one part to another.

use applause_model::plugin::{PluginCommand, PluginInstance, PluginSlot};
use applause_model::split::Within;
use applause_session::effects::split::{
    crossovers, param, response, Field, Split as S, Way, FLOOR, READINGS,
};
use applause_session::PARTS;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Stroke, Ui};

use super::controls::small;
use super::desk::{self, Desk, Unit};
use super::plot::{self, Pitches};
use super::signal::{Heard, Live};
use super::{spectra, Head, GAP};
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::theme;

pub const WIDTH: f32 = 720.0;
const HEIGHT: f32 = 170.0;
/// The box of a part: its head, its meter, and how many effects it has room for.
const NAMES: f32 = 20.0;
const METER: f32 = 6.0;
const ROW: f32 = 17.0;
const ROWS: usize = 5;
/// The quietest the meters show, in dB.
const BOTTOM: f32 = -60.0;

pub const HEAD: Option<Head> = None;

#[derive(Default)]
pub struct State {
    top: spectra::Top,
}

/// How `split` takes the sound apart, by the document. A lane that changes it is
/// heard and not shown here: which effects are on which part stays as it is.
pub fn way(split: &PluginInstance) -> Way {
    let set = split.params.iter().find(|(id, _)| *id == S::WAY);
    Way::of(set.map_or(0.0, |(_, v)| *v as f32))
}

/// What part `part` of `split` is called, or `None` if there is none now.
pub fn part_name(split: &PluginInstance, part: u8) -> Option<&'static str> {
    way(split).parts().get(usize::from(part)).copied()
}

/// Whether part `part` of `split` is let through, by the document.
pub fn part_heard(split: &PluginInstance, part: u8) -> bool {
    let on = |part: usize, field| {
        let id = param(part, field);
        split.params.iter().any(|(p, v)| *p == id && *v >= 0.5)
    };
    let n = way(split).parts().len();
    let part = usize::from(part);
    let any = (0..n).any(|k| on(k, Field::Alone));
    part < n && !on(part, Field::Muted) && (!any || on(part, Field::Alone))
}

/// The colour of a part, wherever it is drawn.
pub fn part_colour(part: u8) -> Color32 {
    crate::visualiser::tint([1, 2, 0, 5][usize::from(part) % 4])
}

/// Whether `part` is let through, of `n`.
fn heard(desk: &Desk<'_, '_>, part: usize, n: usize) -> bool {
    let on = |k, field| desk.is_on(param(k, field));
    let any = (0..n).any(|k| on(k, Field::Alone));
    !on(part, Field::Muted) && (!any || on(part, Field::Alone))
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    sound: &Heard,
) {
    let way = Way::of(desk.value(S::WAY));
    ui.horizontal(|ui| desk.pills(ui, S::WAY, &Way::ALL.map(Way::name)));
    ui.add_space(GAP * 0.5);

    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(whole);
    plot::sink(&p, whole);
    picture(desk, ui, live, &mut state.split, sound, way, whole);
    plot::rim(&p, whole);
    live.settles = READINGS as usize / 2;
    ui.add_space(GAP);

    let n = way.parts().len();
    let high = NAMES + METER + 8.0 + ROW * ROWS as f32 + 8.0;
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
    let wide = (row.width() - GAP * (n - 1) as f32) / n as f32;
    let now = lately(live);
    for (k, now) in now.into_iter().enumerate().take(n) {
        let x = row.min.x + k as f32 * (wide + GAP);
        let rect = Rect::from_min_size(pos2(x, row.min.y), vec2(wide, high));
        part(desk, ui, rect, k, way, now);
    }
    left_over(desk, ui, n);
}

/// The spectrum, and with bands which of them each frequency is in.
fn picture(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    live: &mut Live,
    state: &mut State,
    sound: &Heard,
    way: Way,
    whole: Rect,
) {
    let p = ui.painter_at(whole);
    let rect = Rect::from_min_max(whole.min, whole.max - vec2(0.0, plot::GUTTER.y));
    let across = Pitches { rect };
    across.grid(&p);
    across.names(&p);
    spectra::listen(live, sound, 0.12);
    state.top.follow(live);
    spectra::draw(&p, live, &across, &state.top.levels(&across));

    let n = way.crossovers();
    if n == 0 {
        let says = match way {
            Way::MidSide => "What both sides share is the middle, and what differs is the sides",
            _ => "Left and right are worked on apart",
        };
        let at = rect.center_top() + vec2(0.0, 8.0);
        small(&p, at, Align2::CENTER_TOP, says, theme::text_dim());
        return;
    }
    let at = crossovers(S::CROSS.map(|id| desk.value(id)), n, sound.rate());
    // The bands as they fall off into one another.
    let level = |db: f32| rect.min.y + 6.0 + rect.height() * (-db / 42.0);
    for (k, name) in way.parts().iter().enumerate() {
        let colour = part_colour(k as u8);
        let much = if heard(desk, k, n + 1) { 1.0 } else { 0.3 };
        let columns = (0..=rect.width() as usize / 3).map(|c| rect.min.x + c as f32 * 3.0);
        let curve: Vec<_> = columns
            .map(|x| pos2(x, level(response(way, k, across.hz(x), at))))
            .filter(|at| at.y <= rect.max.y)
            .collect();
        plot::area(&p, &curve, rect.max.y, colour.gamma_multiply(0.13 * much));
        plot::line(&p, curve, Stroke::new(1.5, colour.gamma_multiply(0.9 * much)));
        let from = if k == 0 { rect.min.x } else { across.x(at[k - 1]) };
        let to = if k == n { rect.max.x } else { across.x(at[k]) };
        if to - from > 34.0 {
            let at = pos2((from + to) * 0.5, rect.min.y + 14.0);
            small(&p, at, Align2::CENTER_TOP, name, colour.gamma_multiply(much));
        }
    }
    for (k, hz) in at.into_iter().enumerate().take(n) {
        crossover(desk, ui, &p, &across, k, hz);
    }
}

/// The line between two bands, to take hold of anywhere along it.
fn crossover(desk: &mut Desk<'_, '_>, ui: &Ui, p: &egui::Painter, across: &Pitches, k: usize, hz: f32) {
    let rect = across.rect;
    let (x, id) = (across.x(hz), S::CROSS[k]);
    let reach = Rect::from_x_y_ranges(x - 4.0..=x + 4.0, rect.min.y..=rect.max.y - 24.0);
    let along = ui.interact(reach, desk.id(id).with("edge"), Sense::drag());
    let at = pos2(x, rect.max.y - 14.0);
    let name = format!("crossover {} handle", k + 1);
    let (resp, moved) = desk.handle(ui, p, &name, at, desk.id(id).with("node"));
    let lit = along.hovered() || along.dragged() || resp.hovered() || resp.dragged();
    let line = match lit {
        true => Stroke::new(2.0, theme::text()),
        false => Stroke::new(1.2, theme::text_dim()),
    };
    p.vline(x, rect.min.y..=rect.max.y - 20.0, line);
    let set = |desk: &mut Desk<'_, '_>, resp: &egui::Response, x: f32| {
        let info = desk.info(id);
        let hz = across.hz(x).clamp(info.min, info.max);
        desk.drag(ui, resp, resp.id, &[(id, hz)]);
    };
    if let Some(moved) = moved {
        set(desk, &resp, moved.x);
    }
    if along.dragged() {
        if let Some(at) = along.interact_pointer_pos() {
            set(desk, &along, at.x);
        }
    } else if along.drag_stopped() {
        crate::intent::end_drag(ui, along.id);
    }
    if resp.twice() {
        desk.reset(ui, id);
    }
    desk.menu(&resp, id, Unit::Hz);
    let (x, align) = match x > rect.max.x - 60.0 {
        true => (x - 9.0, Align2::RIGHT_CENTER),
        false => (x + 9.0, Align2::LEFT_CENTER),
    };
    let ink = if lit { theme::text() } else { theme::text_dim() };
    small(p, pos2(x, at.y), align, &desk::hz(hz), ink);
    along.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
}

/// How loud each part was at its loudest in the last fifth of a second.
fn lately(live: &Live) -> [f32; PARTS] {
    let mut out = [FLOOR; PARTS];
    for row in live.told.back(READINGS as usize / 5) {
        for (out, now) in out.iter_mut().zip(row) {
            *out = out.max(*now);
        }
    }
    out
}

/// One part: its name and its switches, its level, and what is on it.
fn part(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, k: usize, way: Way, now: f32) {
    let colour = part_colour(k as u8);
    let name = way.parts()[k];
    let on = heard(desk, k, way.parts().len());
    let p = ui.painter_at(rect);
    p.rect(
        rect,
        CornerRadius::same(5),
        theme::row_alt(),
        Stroke::new(1.0, theme::grid()),
        egui::StrokeKind::Inside,
    );
    let inside = rect.shrink2(vec2(8.0, 5.0));
    let top = Rect::from_min_size(inside.min, vec2(inside.width(), NAMES - 4.0));
    p.circle_filled(top.left_center() + vec2(3.0, 0.0), 3.5, colour);
    let ink = if on { theme::text() } else { theme::text_dim() };
    small(&p, top.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, name, ink);
    let mut x = top.max.x;
    let switches = [(Field::Alone, "S", "hear alone"), (Field::Muted, "M", "mute")];
    for (field, letter, says) in switches {
        let id = param(k, field);
        let on = desk.is_on(id);
        let at = Rect::from_min_max(pos2(x - 16.0, top.min.y), pos2(x, top.max.y));
        x -= 19.0;
        let resp = ui.interact(at, desk.id(id), Sense::click());
        crate::a11y::toggle(&resp, format!("{name} {says}"), on);
        let fill = match (on, resp.hovered()) {
            (true, _) => colour,
            (_, true) => theme::row_focus(),
            _ => theme::slot(),
        };
        p.rect_filled(at, CornerRadius::same(3), fill);
        let ink = if on { super::ink(colour) } else { theme::text_dim() };
        small(&p, at.center(), Align2::CENTER_CENTER, letter, ink);
        desk.menu(&resp, id, Unit::Plain);
        if resp.clicked() {
            desk.set(&[(id, f32::from(!on))]);
        }
        resp.on_hover_text(says);
    }

    let meter = Rect::from_min_size(
        pos2(inside.min.x, inside.min.y + NAMES),
        vec2(inside.width(), METER),
    );
    p.rect_filled(meter, 2.0, super::well());
    let full = ((now - BOTTOM) / -BOTTOM).clamp(0.0, 1.0);
    let lit = Rect::from_min_size(meter.min, vec2(meter.width() * full, METER));
    p.rect_filled(lit, 2.0, colour.gamma_multiply(if on { 0.9 } else { 0.35 }));

    let under = Rect::from_min_max(pos2(inside.min.x, meter.max.y + 8.0), inside.max);
    let knob = Rect::from_min_size(pos2(under.max.x - 54.0, under.min.y), vec2(54.0, 64.0));
    desk.knob_at(ui, knob, param(k, Field::Level), "level", Unit::Db);
    let list = Rect::from_min_max(under.min, pos2(knob.min.x - 6.0, under.max.y));
    effects(desk, ui, list, k as u8, name);
}

/// What is on a part, in the order it goes through it, and a row to add to it.
fn effects(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, part: u8, name: &str) {
    let split = desk.instance.id;
    let within = Within { split, part };
    let Some(t) = desk.doc().track(desk.track) else {
        return;
    };
    let track = t.id;
    let all: Vec<usize> = t.row_of(Some(within)).collect();
    let row = |n: usize| {
        let at = rect.min + vec2(0.0, n as f32 * ROW);
        Rect::from_min_size(at, vec2(rect.width(), ROW - 2.0))
    };
    // The last row is to add to it, and the one before says how many more there
    // are where there is not room for all.
    let most = ROWS - 1;
    let shown = if all.len() > most { most - 1 } else { all.len() };
    for (n, i) in all.iter().copied().enumerate().take(shown) {
        let (p, slot) = (&t.fx[i], PluginSlot::Fx(i));
        effect(desk, ui, row(n), p, slot);
    }
    let painter = ui.painter_at(rect);
    if all.len() > shown {
        let says = format!("and {} more, in the mixer", all.len() - shown);
        let at = row(shown).left_center() + vec2(6.0, 0.0);
        small(&painter, at, Align2::LEFT_CENTER, &says, theme::text_dim());
    }
    let last = row(all.len().min(most));
    let resp = ui.interact(last, desk.id_of(("add", part)), Sense::click());
    crate::a11y::button(&resp, format!("Add an effect to {name}"));
    let fill = if resp.hovered() { theme::row_focus() } else { theme::slot() };
    painter.rect_filled(last, 3.0, fill);
    let at = last.left_center() + vec2(6.0, 0.0);
    small(&painter, at, Align2::LEFT_CENTER, "+ effect", theme::text_dim());
    if resp.clicked() {
        desk.out.push(Intent::FillPart(track, within));
    }
}

/// One effect of a part: a dot that switches it off, and its name, which opens it.
fn effect(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, i: &PluginInstance, slot: PluginSlot) {
    let track = desk.track;
    let called = crate::rack::name(i);
    let resp = ui.interact(rect, desk.id_of(("on it", i.id)), Sense::click());
    let dot = Rect::from_min_size(rect.min, vec2(16.0, rect.height()));
    let switch = ui.interact(dot, desk.id_of(("dot", i.id)), Sense::click());
    crate::a11y::button(&resp, format!("Open {called}"));
    crate::a11y::toggle(&switch, format!("{called} on"), !i.bypass);
    let p = ui.painter_at(rect);
    let fill = match (i.bypass, resp.hovered()) {
        (true, _) => theme::slot_bypass(),
        (_, true) => theme::row_focus(),
        _ => theme::slot_fx(),
    };
    p.rect_filled(rect, 3.0, fill);
    let (lamp, ink) = match i.bypass {
        true => (theme::text_dim(), theme::text_dim()),
        false => (theme::meter(), theme::text()),
    };
    p.circle_filled(dot.center(), 2.5, lamp);
    let at = pos2(dot.max.x, rect.center().y);
    small(&p, at, Align2::LEFT_CENTER, &called, ink);
    let flip = || Intent::Command(vec![PluginCommand::SetBypass { track, slot, bypass: !i.bypass }.into()]);
    let open = || Intent::Ask(applause_edit::action::Request::OpenPluginGui(i.id));
    if switch.clicked() {
        desk.out.push(flip());
    }
    if resp.clicked() {
        desk.out.push(open());
    }
    resp.context_menu(|ui| {
        let rows = [
            ("Open Editor", open()),
            (if i.bypass { "Enable" } else { "Bypass" }, flip()),
            ("Remove", Intent::Command(vec![PluginCommand::Remove { track, slot }.into()])),
        ];
        for (label, intent) in rows {
            if ui.button(label).clicked() {
                desk.out.push(intent);
                ui.close();
            }
        }
    });
}

/// Say so when there is something on a part there is no more.
fn left_over(desk: &Desk<'_, '_>, ui: &mut Ui, n: usize) {
    let split = desk.instance.id;
    let Some(t) = desk.doc().track(desk.track) else {
        return;
    };
    let on = |part: usize| t.row_of(Some(Within { split, part: part as u8 })).count();
    let left: usize = (n..PARTS).map(on).sum();
    if left > 0 {
        let says = match left {
            1 => "One effect is on a part that is not there now, and is not heard".into(),
            _ => format!("{left} effects are on parts that are not there now, and are not heard"),
        };
        let says = egui::RichText::new(says).size(10.5).color(theme::text_dim());
        ui.label(says);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::ProcessorId;
    use applause_model::plugin::{BuiltinId, PluginRef};

    #[test]
    fn a_part_is_called_what_the_split_makes_of_it() {
        let mut split = PluginInstance::new(ProcessorId(1), PluginRef::Builtin(BuiltinId::Split));
        assert_eq!((0..4).map(|k| part_name(&split, k)).collect::<Vec<_>>(), [
            Some("Low"),
            Some("High"),
            None,
            None
        ]);
        split.params = vec![(S::WAY, Way::MidSide as u8 as f64)];
        assert_eq!(part_name(&split, 1), Some("Sides"));
    }
}
