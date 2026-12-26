//! **What moves what.** The LFO, the lane, the follower and chance each have a
//! chip along the bottom of the window, filled as far as it is up. Click one
//! for its own controls. Drag it on to a knob, or pick from the list under its
//! `+`, and it moves that: an arc round the knob in the chip's colour as far as
//! it reaches, a dot on it where it is now, and a tag beside the chips to turn
//! it up or down with and to pull it out.

use applause_session::effects::glitch::moves::{Dest, Source};
use applause_session::effects::glitch::params::param as p;
use applause_session::effects::glitch::told;
use applause_session::ParamInfo;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, DragAndDrop, FontId, Painter, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, Ui,
};

use super::super::controls::{angle, arc, dial, small, KNOB, NAME, VALUE};
use super::super::desk::{Desk, Unit};
use super::Pick;
use crate::{a11y, theme};

const CHIPS: [Source; 4] = [Source::Lfo, Source::Lane, Source::Follower, Source::Chance];
const CHIP: f32 = 76.0;
const ROW: f32 = 18.0;
/// The chips over one another, two and two, with the tags beside them.
pub const HEIGHT: f32 = 2.0 * ROW + 4.0;

pub fn colour(from: Source) -> Color32 {
    crate::visualiser::tint([11, 0, 1, 2, 5][from as usize])
}

/// One thing moving another, `by` so much in the other's own measure (see
/// [`Dest::reach`]).
#[derive(Clone, Copy, Debug)]
pub struct Lead {
    pub slot: u32,
    pub from: Source,
    pub to: Dest,
    pub by: f32,
}

/// All of them, and where what they come from is now.
pub struct Leads {
    all: Vec<Lead>,
    now: [Option<f32>; 5],
    lit: Option<u32>,
}

impl Leads {
    pub fn read(desk: &Desk<'_, '_>, now: Option<&[f32]>, lit: Option<u32>) -> Self {
        let lead = |n| {
            let (from, to) = (
                Source::at(desk.value(p::source(n))),
                Dest::at(desk.value(p::dest(n))),
            );
            (from != Source::Off).then(|| Lead {
                slot: n,
                from,
                to,
                by: desk.value(p::amount(n)) * to.reach(),
            })
        };
        let at = |k: usize| now.map(|r| r[k]);
        Self {
            all: (0..p::SLOTS).filter_map(lead).collect(),
            now: [
                None,
                at(told::LFO),
                at(told::LANE),
                at(told::FOLLOWER),
                None,
            ],
            lit,
        }
    }

    pub fn on(&self, to: Dest) -> impl Iterator<Item = &Lead> {
        self.all.iter().filter(move |l| l.to == to)
    }

    /// Whether anything is moved by this.
    pub fn used(&self, from: Source) -> bool {
        self.all.iter().any(|l| l.from == from)
    }

    /// How far everything together has moved it, if that is known.
    fn moved(&self, to: Dest) -> Option<f32> {
        let mut any = None;
        for l in self.on(to) {
            *any.get_or_insert(0.0) += l.by * self.now[l.from as usize]?;
        }
        any
    }
}

/// How far along its travel something is when it has been moved by so much.
pub fn travel(info: &ParamInfo, value: f32, to: Dest, by: f32) -> f32 {
    let v = match to {
        Dest::Filter => value * by.exp2(),
        _ => value + by,
    };
    info.travel(v.clamp(info.min, info.max)).clamp(0.0, 1.0)
}

fn carried(ui: &Ui) -> Option<Source> {
    DragAndDrop::payload::<Source>(ui.ctx()).map(|s| *s)
}

/// A knob that other things can move: what they make of it is drawn round it.
pub fn knob(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    param: u32,
    name: &str,
    unit: Unit,
    to: Dest,
    leads: &Leads,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
    let resp = desk.knob_at(ui, rect, param, name, unit);
    if desk.dim {
        return resp;
    }
    let (info, value) = (desk.info(param), desk.value(param));
    let (centre, radius) = dial(rect);
    let painter = ui.painter();
    let mut out = radius + 3.5;
    for l in leads.on(to) {
        let far = angle(travel(info, value, to, l.by));
        let near = match l.from.both_ways() {
            true => angle(travel(info, value, to, -l.by)),
            false => angle(info.travel(value)),
        };
        let wide = if Some(l.slot) == leads.lit { 3.0 } else { 1.8 };
        let line = Stroke::new(wide, colour(l.from));
        painter.add(arc(centre, out, near.min(far), near.max(far), line));
        out += 2.6;
    }
    if let Some(by) = leads.moved(to) {
        let at = angle(travel(info, value, to, by));
        let dot = centre + (radius + 3.5) * vec2(at.sin(), -at.cos());
        painter.circle_filled(dot, 2.2, theme::text());
    }
    catch(desk, ui, &resp, Some((centre, radius + 5.0)), to, leads);
    resp
}

/// Take a chip that is let go of over `resp`, and show that it could be.
pub fn catch(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    resp: &Response,
    ring: Option<(Pos2, f32)>,
    to: Dest,
    leads: &Leads,
) {
    let Some(from) = carried(ui) else { return };
    let over = resp.dnd_hover_payload::<Source>().is_some();
    let (wide, faint) = if over { (2.5, 1.0) } else { (1.0, 0.5) };
    let line = Stroke::new(wide, colour(from).gamma_multiply(faint));
    match ring {
        Some((centre, radius)) => {
            ui.painter().circle_stroke(centre, radius, line);
        }
        None => {
            let p = ui.painter();
            p.rect_stroke(resp.rect, 4.0, line, StrokeKind::Inside);
        }
    }
    if resp.dnd_release_payload::<Source>().is_some() {
        connect(desk, from, to, leads);
    }
}

/// How far something that has only just been led anywhere moves it: enough to
/// hear, and not a surprise.
fn first(to: Dest) -> f32 {
    match to {
        Dest::Chop => 1.0 / 7.0,
        Dest::Repeats => 0.2,
        Dest::Pitch => 0.5,
        Dest::Filter => 0.33,
        _ => 0.35,
    }
}

fn connect(desk: &mut Desk<'_, '_>, from: Source, to: Dest, leads: &Leads) {
    if leads.on(to).any(|l| l.from == from) {
        return;
    }
    let free = |n: &u32| Source::at(desk.value(p::source(*n))) == Source::Off;
    if let Some(n) = (0..p::SLOTS).find(free) {
        desk.set(&[
            (p::source(n), f32::from(from as u8)),
            (p::dest(n), f32::from(to as u8)),
            (p::amount(n), first(to)),
        ]);
    }
}

/// How far it reaches, in words.
fn say(to: Dest, by: f32) -> String {
    match to {
        Dest::Chop => format!("{by:+.1}"),
        Dest::Repeats => format!("{by:+.0}"),
        Dest::Pitch => format!("{by:+.1} st"),
        Dest::Filter => format!("{by:+.1} oct"),
        _ => format!("{:+.0} %", by * 100.0),
    }
}

/// The chips and the tags. The slot whose tag the pointer is on, for its arc to
/// light up in the next frame.
pub fn strip(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    picked: &mut Pick,
    leads: &Leads,
) -> Option<u32> {
    for (k, from) in CHIPS.into_iter().enumerate() {
        let at = vec2((k % 2) as f32 * (CHIP + 4.0), (k / 2) as f32 * (ROW + 4.0));
        let chip = Rect::from_min_size(rect.min + at, vec2(CHIP, ROW));
        chip_at(desk, ui, chip, from, picked, leads);
    }
    if let (Some(from), Some(at)) = (carried(ui), ui.input(|i| i.pointer.hover_pos())) {
        let over = egui::LayerId::new(egui::Order::Tooltip, desk.id_of("carried"));
        let q = ui.ctx().layer_painter(over);
        let line = Stroke::new(1.5, colour(from));
        q.circle(at, 6.0, colour(from).gamma_multiply(0.6), line);
        let beside = at + vec2(10.0, 0.0);
        small(&q, beside, Align2::LEFT_CENTER, from.name(), theme::text());
    }
    let mut beside = rect;
    beside.min.x += 2.0 * CHIP + 14.0;
    tags(desk, ui, beside, leads)
}

fn chip_at(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    chip: Rect,
    from: Source,
    picked: &mut Pick,
    leads: &Leads,
) {
    const PLUS: f32 = 16.0;
    let name = from.name();
    let hand = Rect::from_min_max(chip.min, chip.max - vec2(PLUS, 0.0));
    let resp = ui.interact(hand, desk.id_of(("chip", name)), Sense::click_and_drag());
    let on = *picked == Pick::Source(from);
    a11y::toggle(&resp, format!("{name} controls"), on);
    let more = Rect::from_min_max(pos2(hand.max.x, chip.min.y), chip.max);
    let plus = ui.interact(more, desk.id_of(("moves", name)), Sense::click());
    a11y::button(&plus, format!("{name} moves"));

    let (tint, p) = (colour(from), ui.painter());
    let lit = resp.hovered() || resp.dragged();
    let fill = match lit || on {
        true => theme::row_focus(),
        false => theme::slot(),
    };
    let edge = tint.gamma_multiply(if lit || on { 1.0 } else { 0.6 });
    let wide = if on { 1.5 } else { 1.0 };
    let line = Stroke::new(wide, edge);
    p.rect(chip, CornerRadius::same(4), fill, line, StrokeKind::Inside);
    if let Some(v) = leads.now[from as usize].filter(|v| v.abs() > 0.01) {
        let well = hand.shrink(1.0);
        let part = |v: f32| well.min.x + well.width() * v.clamp(0.0, 1.0);
        let (a, b) = match from.both_ways() {
            true => (part(0.5), part(0.5 + 0.5 * v)),
            false => (well.min.x, part(v)),
        };
        let fill = Rect::from_x_y_ranges(a.min(b)..=a.max(b), well.y_range());
        p.rect_filled(fill, CornerRadius::same(2), tint.gamma_multiply(0.35));
    }
    let font = FontId::proportional(NAME);
    let middle = Align2::CENTER_CENTER;
    p.text(hand.center(), middle, name, font.clone(), theme::text());
    let ink = match plus.hovered() {
        true => theme::text(),
        false => theme::text_dim(),
    };
    p.text(more.center(), middle, "+", font, ink);
    if resp.clicked() {
        *picked = Pick::Source(from);
    }
    if resp.drag_started() {
        resp.dnd_set_drag_payload(from);
    }
    egui::Popup::menu(&plus).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for to in Dest::ALL {
            let had = leads.on(to).any(|l| l.from == from);
            if ui.selectable_label(had, to.name()).clicked() {
                connect(desk, from, to, leads);
                ui.close();
            }
        }
    });
    resp.on_hover_text("Click for its controls. Drag it on to a knob, and it moves that");
    plus.on_hover_text("What it moves, from a list");
}

fn tags(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, leads: &Leads) -> Option<u32> {
    if leads.all.is_empty() {
        let text = "Drag one of these on to a knob, and it moves it. Up to six at once.";
        let at = pos2(rect.min.x, rect.min.y + ROW * 0.5);
        small(
            ui.painter(),
            at,
            Align2::LEFT_CENTER,
            text,
            theme::text_dim(),
        );
        return None;
    }
    let mut lit = None;
    let wide = (rect.width() - 8.0) / 3.0;
    for (k, l) in leads.all.iter().enumerate() {
        let at = vec2((k % 3) as f32 * (wide + 4.0), (k / 3) as f32 * (ROW + 4.0));
        let tag = Rect::from_min_size(rect.min + at, vec2(wide, ROW));
        if tag_at(desk, ui, tag, l) {
            lit = Some(l.slot);
        }
    }
    lit
}

/// One lead's tag. Whether the pointer is on it.
fn tag_at(desk: &mut Desk<'_, '_>, ui: &mut Ui, tag: Rect, l: &Lead) -> bool {
    let knob = p::amount(l.slot);
    let hand = Rect::from_min_max(tag.min, tag.max - vec2(16.0, 0.0));
    let resp = ui.interact(hand, desk.id(knob), Sense::click_and_drag());
    let value = desk.value(knob);
    a11y::slider(&resp, &desk.info(knob).name, value.into());
    let shown = desk.turn(ui, &resp, knob, value);
    desk.menu(&resp, knob, Unit::Percent);
    let over = resp.hovered() || resp.dragged();
    let q: &Painter = ui.painter();
    let fill = if over {
        theme::row_focus()
    } else {
        theme::slot()
    };
    let line = Stroke::new(1.0, theme::grid_bar());
    q.rect(tag, CornerRadius::same(4), fill, line, StrokeKind::Inside);
    q.circle_filled(tag.left_center() + vec2(8.0, 0.0), 2.5, colour(l.from));
    let font = FontId::proportional(VALUE);
    let text = format!("{} to {}", l.from.name(), l.to.name().to_lowercase());
    let at = tag.left_center() + vec2(15.0, 0.0);
    q.text(at, Align2::LEFT_CENTER, text, font.clone(), theme::text());
    let at = hand.right_center() - vec2(2.0, 0.0);
    let amount = say(l.to, shown * l.to.reach());
    q.text(at, Align2::RIGHT_CENTER, amount, font, desk.accent);

    let out = Rect::from_min_max(pos2(hand.max.x, tag.min.y), tag.max);
    let away = ui.interact(out, desk.id_of(("unplug", l.slot)), Sense::click());
    let name = format!("Disconnect {} from {}", l.from.name(), l.to.name());
    a11y::button(&away, name);
    let ink = match away.hovered() {
        true => theme::text(),
        false => theme::text_dim(),
    };
    small(ui.painter(), out.center(), Align2::CENTER_CENTER, "×", ink);
    if away.clicked() {
        let n = l.slot;
        desk.set(&[(p::source(n), 0.0), (p::dest(n), 0.0), (p::amount(n), 0.0)]);
    }
    resp.on_hover_text("How far: drag it up or down");
    over
}
