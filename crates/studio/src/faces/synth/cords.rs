//! **What moves what, where it can be seen.** Everything that can move
//! something has a chip along the bottom of the window, which fills as it
//! moves. Drag a chip on to a knob, or click it and pick from the list, and
//! there is a cord between them: an arc round the knob in the chip's colour as
//! far as it reaches, a dot on it where the note now sounding is, and a tag
//! beside the chips to turn it up or down with and to pull it out.
//!
//! The knobs that have always moved one thing (the filter's envelope, the first
//! LFO's two) are drawn as arcs too. They have no tag: they are knobs already.

use applause_session::synth::matrix::{Dest, Source};
use applause_session::synth::{param as p, told};
use applause_session::ParamInfo;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, DragAndDrop, FontId, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, Ui,
};

use super::super::controls::{angle, arc, dial, small, NAME, VALUE};
use super::super::desk::{Desk, Unit};
use crate::{a11y, theme};

/// The chips, from left to right: what is made in here, and what is played.
const CHIPS: [(Source, &str); 11] = [
    (Source::Lfo1, "LFO 1"),
    (Source::Lfo2, "LFO 2"),
    (Source::FilterEnv, "Filter env"),
    (Source::FreeEnv, "Free env"),
    (Source::AmpEnv, "Amp env"),
    (Source::Velocity, "Velocity"),
    (Source::Key, "Key"),
    (Source::Wheel, "Wheel"),
    (Source::Pressure, "Pressure"),
    (Source::NoteBend, "Note bend"),
    (Source::Chance, "Chance"),
];

pub fn colour(from: Source) -> Color32 {
    // Not the window's own colour, which is for what a hand has turned.
    let at = [0, 2, 1, 3, 4, 6, 7, 8, 9, 10, 11, 0][from as usize];
    crate::visualiser::tint(at)
}

fn short(from: Source) -> &'static str {
    let chip = CHIPS.iter().find(|(s, _)| *s == from);
    chip.map_or("Off", |(_, name)| name)
}

/// One thing moving another, `by` so much in the other's own measure (see
/// [`Dest::reach`]).
#[derive(Clone, Copy, Debug)]
pub struct Cord {
    /// Which of the eight it is in, unless it is a knob of its own.
    pub slot: Option<u32>,
    pub from: Source,
    pub to: Dest,
    pub by: f32,
}

/// All of them, and where what they come from is now.
pub struct Cords {
    all: Vec<Cord>,
    /// By [`Source`], while a note is sounding.
    now: Option<[Option<f32>; 12]>,
    /// The one the pointer is on the tag of.
    lit: Option<u32>,
}

impl Cords {
    pub fn read(desk: &Desk<'_, '_>, now: Option<&[f32]>, lit: Option<u32>) -> Self {
        let mut all: Vec<Cord> = [
            (p::LFO_PITCH, Source::Lfo1, Dest::Pitch),
            (p::LFO_CUTOFF, Source::Lfo1, Dest::Cutoff),
            (p::ENV_AMOUNT, Source::FilterEnv, Dest::Cutoff),
            (p::VEL_FILTER, Source::Velocity, Dest::Cutoff),
        ]
        .map(|(knob, from, to)| Cord {
            slot: None,
            from,
            to,
            by: desk.value(knob),
        })
        .into_iter()
        .filter(|c| c.by != 0.0)
        .collect();
        for n in 0..p::SLOTS {
            let from = Source::at(desk.value(p::source(n)));
            if from != Source::Off {
                let to = Dest::at(desk.value(p::dest(n)));
                let by = to.reach(desk.value(p::amount(n)));
                let slot = Some(n);
                all.push(Cord { slot, from, to, by });
            }
        }
        let now = now.map(|r| {
            let env = |n: usize| Some(r[told::ENV + 3 * n + 2]);
            let mut at = [None; 12];
            for (from, v) in [
                (Source::Lfo1, Some(r[told::LFO])),
                (Source::Lfo2, Some(r[told::LFO + 1])),
                (Source::AmpEnv, env(0)),
                (Source::FilterEnv, env(1)),
                (Source::FreeEnv, env(2)),
                (Source::Velocity, Some(r[told::VELOCITY])),
                (Source::Key, Some((r[told::TONE] - 60.0) / 60.0)),
                (Source::Wheel, Some(r[told::WHEEL])),
                (Source::Pressure, Some(r[told::PRESSURE])),
            ] {
                at[from as usize] = v;
            }
            at
        });
        Self { all, now, lit }
    }

    fn at(&self, from: Source) -> Option<f32> {
        self.now.and_then(|now| now[from as usize])
    }

    pub fn on(&self, to: Dest) -> impl Iterator<Item = &Cord> {
        self.all.iter().filter(move |c| c.to == to)
    }

    /// How far everything together has moved it, if anything does and that is
    /// known.
    pub fn moved(&self, to: Dest) -> Option<f32> {
        let mut any = None;
        for c in self.on(to) {
            *any.get_or_insert(0.0) += c.by * self.at(c.from)?;
        }
        any
    }
}

/// How far round its knob something is when it has been moved by so much.
fn round(info: &ParamInfo, value: f32, to: Dest, by: f32) -> f32 {
    match to {
        Dest::Cutoff => info.travel(value * by.exp2()),
        Dest::Pitch | Dest::Pitch2 | Dest::Width | Dest::Width2 => info.travel(value + by),
        _ => (info.travel(value) + by).clamp(0.0, 1.0),
    }
}

/// Whether a chip is being dragged about.
fn carried(ui: &Ui) -> Option<Source> {
    DragAndDrop::payload::<Source>(ui.ctx()).map(|s| *s)
}

/// A knob that other things can move: what they make of it is drawn round it.
#[allow(clippy::too_many_arguments)]
pub fn knob(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    param: u32,
    name: &str,
    unit: Unit,
    to: Dest,
    cords: &Cords,
) -> Response {
    let resp = desk.knob_at(ui, rect, param, name, unit);
    let (info, value) = (desk.info(param), desk.value(param));
    let (centre, radius) = dial(rect);
    let painter = ui.painter();
    let mut out = radius + 3.5;
    for c in cords.on(to) {
        let lit = c.slot.is_some() && c.slot == cords.lit;
        let far = angle(round(info, value, to, c.by));
        let near = match c.from.both_ways() {
            true => angle(round(info, value, to, -c.by)),
            false => angle(info.travel(value)),
        };
        let wide = if lit { 3.0 } else { 1.8 };
        let line = Stroke::new(wide, colour(c.from));
        painter.add(arc(centre, out, near.min(far), near.max(far), line));
        out += 2.6;
    }
    if let Some(by) = cords.moved(to) {
        let at = angle(round(info, value, to, by));
        let dot = centre + (radius + 3.5) * vec2(at.sin(), -at.cos());
        painter.circle_filled(dot, 2.2, theme::text());
    }
    catch(desk, ui, &resp, Some((centre, radius + 5.0)), to, cords);
    resp
}

/// Take a chip that is let go of over `resp`, and show that it could be.
pub fn catch(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    resp: &Response,
    ring: Option<(Pos2, f32)>,
    to: Dest,
    cords: &Cords,
) {
    let Some(from) = carried(ui) else { return };
    let over = resp.dnd_hover_payload::<Source>().is_some();
    let line = Stroke::new(
        if over { 2.5 } else { 1.0 },
        colour(from).gamma_multiply(if over { 1.0 } else { 0.5 }),
    );
    match ring {
        Some((centre, radius)) => {
            ui.painter().circle_stroke(centre, radius, line);
        }
        None => {
            ui.painter()
                .rect_stroke(resp.rect, 4.0, line, StrokeKind::Inside);
        }
    }
    if resp.dnd_release_payload::<Source>().is_some() {
        connect(desk, from, to, cords);
    }
}

/// How far a new cord reaches: enough to hear, and not a surprise.
fn first(from: Source, to: Dest) -> f32 {
    match to {
        Dest::Pitch | Dest::Pitch2 => match from {
            Source::Lfo1 | Source::Lfo2 | Source::Chance => 0.5,
            _ => 12.0,
        },
        Dest::Cutoff => 2.0,
        Dest::Wave | Dest::Wave2 => 1.0,
        Dest::Width | Dest::Width2 => 0.25,
        _ => 0.35,
    }
}

/// Put a cord between two things, in the first free slot.
fn connect(desk: &mut Desk<'_, '_>, from: Source, to: Dest, cords: &Cords) {
    let had = |c: &Cord| c.slot.is_some() && c.from == from && c.to == to;
    if cords.all.iter().any(had) {
        return;
    }
    let free = |n: &u32| Source::at(desk.value(p::source(*n))) == Source::Off;
    if let Some(n) = (0..p::SLOTS).find(free) {
        desk.set(&[
            (p::source(n), from as u8 as f32),
            (p::dest(n), to as u8 as f32),
            (p::amount(n), to.amount(first(from, to))),
        ]);
    }
}

/// How far a cord reaches, in words.
fn say(to: Dest, by: f32) -> String {
    match to {
        Dest::Pitch | Dest::Pitch2 if by.abs() < 0.995 => format!("{:+.0} ct", by * 100.0),
        Dest::Pitch | Dest::Pitch2 => format!("{by:+.1} st"),
        Dest::Cutoff => format!("{by:+.1} oct"),
        Dest::Wave | Dest::Wave2 => format!("{:+.0} %", by * 25.0),
        _ => format!("{:+.0} %", by * 100.0),
    }
}

/// The row of chips and the tags under it. Returns the slot whose tag the
/// pointer is on, for the arc to light up in the next frame.
pub fn strip(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, cords: &Cords) -> Option<u32> {
    const CHIP: f32 = 18.0;
    const ROW: f32 = 21.0;
    let font = FontId::proportional(VALUE);
    let mut x = rect.min.x;
    let wide = (rect.width() - 4.0 * (CHIPS.len() - 1) as f32) / CHIPS.len() as f32;
    for (from, name) in CHIPS {
        let chip = Rect::from_min_size(pos2(x, rect.min.y), vec2(wide, CHIP));
        x += wide + 4.0;
        let id = desk.id_of(("chip", from as u8));
        let resp = ui.interact(chip, id, Sense::click_and_drag());
        a11y::button(&resp, format!("{name} moves"));
        let (tint, p) = (colour(from), ui.painter());
        let lit = resp.hovered() || resp.dragged();
        let edge = tint.gamma_multiply(if lit { 1.0 } else { 0.6 });
        p.rect(
            chip,
            CornerRadius::same(4),
            if lit {
                theme::row_focus()
            } else {
                theme::slot()
            },
            Stroke::new(1.0, edge),
            StrokeKind::Inside,
        );
        // As much of it filled as the thing is up, from the middle if it goes
        // down as well.
        if let Some(v) = cords.at(from).filter(|v| v.abs() > 0.01) {
            let well = chip.shrink(1.0);
            let part = |v: f32| well.min.x + well.width() * v.clamp(0.0, 1.0);
            let (a, b) = match from.both_ways() {
                true => (part(0.5), part(0.5 + 0.5 * v)),
                false => (well.min.x, part(v)),
            };
            let fill = Rect::from_x_y_ranges(a.min(b)..=a.max(b), well.y_range());
            p.rect_filled(fill, CornerRadius::same(2), tint.gamma_multiply(0.35));
        }
        p.text(
            chip.center(),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(NAME),
            theme::text(),
        );
        if resp.drag_started() {
            resp.dnd_set_drag_payload(from);
        }
        egui::Popup::menu(&resp).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for to in Dest::ALL {
                let had = cords.on(to).any(|c| c.slot.is_some() && c.from == from);
                if ui.selectable_label(had, to.name()).clicked() {
                    connect(desk, from, to, cords);
                    ui.close();
                }
            }
        });
        resp.on_hover_text("Drag it on to a knob for it to move that, or click for the list");
    }
    if let (Some(from), Some(at)) = (carried(ui), ui.input(|i| i.pointer.hover_pos())) {
        let over = egui::LayerId::new(egui::Order::Tooltip, desk.id_of("carried"));
        let p = ui.ctx().layer_painter(over);
        p.circle(
            at,
            6.0,
            colour(from).gamma_multiply(0.6),
            Stroke::new(1.5, colour(from)),
        );
        let text = short(from);
        small(
            &p,
            at + vec2(10.0, 0.0),
            Align2::LEFT_CENTER,
            text,
            theme::text(),
        );
    }

    let (mut x, mut y) = (rect.min.x, rect.min.y + CHIP + 5.0);
    let mut lit = None;
    let mut none = true;
    for c in &cords.all {
        let Some(n) = c.slot else { continue };
        none = false;
        let text = format!("{} → {}", short(c.from), c.to.name());
        let lay = |text: String, colour| ui.painter().layout_no_wrap(text, font.clone(), colour);
        let text = lay(text, theme::text());
        // Room for the longest there is, so that nothing moves as it is turned.
        let wide = 12.0 + text.size().x + 8.0 + 46.0 + 16.0;
        if x + wide > rect.max.x {
            (x, y) = (rect.min.x, y + ROW);
        }
        let tag = Rect::from_min_size(pos2(x, y), vec2(wide, 18.0));
        x += wide + 4.0;
        let knob = p::amount(n);
        let hand = Rect::from_min_max(tag.min, tag.max - vec2(16.0, 0.0));
        let resp = ui.interact(hand, desk.id(knob), Sense::click_and_drag());
        let value = desk.value(knob);
        a11y::slider(&resp, &desk.info(knob).name, value.into());
        let shown = desk.turn(ui, &resp, knob, value);
        desk.menu(&resp, knob, Unit::Percent);
        let over = resp.hovered() || resp.dragged();
        if over {
            lit = Some(n);
        }
        let q = ui.painter();
        q.rect(
            tag,
            CornerRadius::same(4),
            if over {
                theme::row_focus()
            } else {
                theme::slot()
            },
            Stroke::new(1.0, theme::grid_bar()),
            StrokeKind::Inside,
        );
        q.circle_filled(tag.left_center() + vec2(7.0, 0.0), 2.5, colour(c.from));
        let mid = |g: &egui::Galley| tag.center().y - g.size().y * 0.5;
        let at = pos2(tag.min.x + 12.0, mid(&text));
        q.galley(at, text, theme::text());
        let amount = lay(say(c.to, c.to.reach(shown)), desk.accent);
        let at = pos2(hand.max.x - amount.size().x - 2.0, mid(&amount));
        q.galley(at, amount, desk.accent);

        let out = Rect::from_min_max(pos2(hand.max.x, tag.min.y), tag.max);
        let away = ui.interact(out, desk.id_of(("unplug", n)), Sense::click());
        a11y::button(
            &away,
            format!("Disconnect {} from {}", short(c.from), c.to.name()),
        );
        let ink = match away.hovered() {
            true => theme::text(),
            false => theme::text_dim(),
        };
        small(ui.painter(), out.center(), Align2::CENTER_CENTER, "×", ink);
        if away.clicked() {
            desk.set(&[(p::source(n), 0.0), (p::dest(n), 0.0), (p::amount(n), 0.0)]);
        }
        resp.on_hover_text("How far: drag it up or down");
    }
    if none {
        small(
            ui.painter(),
            pos2(rect.min.x + 2.0, y + 9.0),
            Align2::LEFT_CENTER,
            "Drag one of these on to a knob, and it moves it. Up to eight at once.",
            theme::text_dim(),
        );
    }
    lit
}
