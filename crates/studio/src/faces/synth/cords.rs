//! **What moves what, where it can be seen.** Everything that can move
//! something can be dragged: the tabs of what is made in here ([`tabs`]: the
//! envelopes and the LFOs), a chip along the bottom of the window for each
//! thing that is played, and the names of what makes a sound ([`source`]). They
//! fill as they move. Drop one on a knob, or pick
//! from its list, and there is a cord between them: an arc round the knob in its
//! colour as far as it reaches, a dot on it where the note now sounding is, and
//! a tag beside the chips to turn it up or down with and to pull it out.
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

use super::super::controls::{angle, arc, dial, small, VALUE};
use super::super::desk::{Desk, Unit};
use super::patch;
use crate::{a11y, theme};

/// What is made in here: a tab each, over what it is set with.
pub const MADE: [(Source, &str); 5] = [
    (Source::AmpEnv, "Amp env"),
    (Source::FilterEnv, "Filter env"),
    (Source::FreeEnv, "Env 3"),
    (Source::Lfo1, "LFO 1"),
    (Source::Lfo2, "LFO 2"),
];

/// And what is played: a chip each, for there is nothing to set.
const PLAYED: [(Source, &str); 6] = [
    (Source::Velocity, "Velocity"),
    (Source::Key, "Key"),
    (Source::Wheel, "Wheel"),
    (Source::Pressure, "Pressure"),
    (Source::NoteBend, "Note bend"),
    (Source::Chance, "Chance"),
];

/// And what makes a sound, which is where that is set: heard or not, it moves
/// what it is dropped on.
const SOUNDS: [(Source, &str); 4] = [
    (Source::Osc1, "Osc 1"),
    (Source::Osc2, "Osc 2"),
    (Source::Sub, "Sub"),
    (Source::Noise, "Noise"),
];

pub fn colour(from: Source) -> Color32 {
    // Not the window's own colour, which is for what a hand has turned.
    let at = [0, 2, 1, 3, 4, 6, 7, 8, 9, 10, 11, 0, 5, 9, 7, 10][from as usize];
    crate::visualiser::tint(at)
}

fn short(from: Source) -> &'static str {
    let mut all = MADE.iter().chain(&PLAYED).chain(&SOUNDS);
    all.find(|(s, _)| *s == from)
        .map_or("Off", |(_, name)| name)
}

/// One thing moving another, `by` so much in the other's own measure (see
/// [`Dest::reach`]).
#[derive(Clone, Copy, Debug)]
pub struct Cord {
    /// Which of the slots it is in, unless it is a knob of its own.
    pub slot: Option<u32>,
    pub from: Source,
    pub to: Dest,
    pub by: f32,
}

/// All of them, and where what they come from is now.
pub struct Cords {
    all: Vec<Cord>,
    /// By [`Source`], while a note is sounding.
    now: Option<[Option<f32>; Source::COUNT]>,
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
            let mut at = [None; Source::COUNT];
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
            // Round the middle, and too quick to be seen anywhere else.
            for (from, _) in SOUNDS {
                at[from as usize] = Some(0.0);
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

    /// Whether it moves anything.
    pub fn used(&self, from: Source) -> bool {
        self.all.iter().any(|c| c.from == from)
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
        Dest::Cutoff | Dest::LowCut => info.travel(value * by.exp2()),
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
    let say = |info: &ParamInfo, v| unit.say(info, v);
    knob_saying(desk, ui, rect, param, name, unit, &say, to, cords)
}

/// The same, saying its number as `say` does.
#[allow(clippy::too_many_arguments)]
pub fn knob_saying(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    param: u32,
    name: &str,
    unit: Unit,
    say: &dyn Fn(&ParamInfo, f32) -> String,
    to: Dest,
    cords: &Cords,
) -> Response {
    let info = desk.info(param);
    let resp = desk.knob_saying(ui, rect, param, name, unit, &|v| say(info, v));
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

/// A level, as a fader as high as `rect` is under its name and over its
/// number, with what moves it beside it.
pub fn fader(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    param: u32,
    name: &str,
    to: Dest,
    cords: &Cords,
) -> Response {
    let (info, (value, driven)) = (desk.info(param), desk.reads(param));
    let resp = ui.interact(rect, desk.id(param), Sense::click_and_drag());
    a11y::slider(&resp, &info.name, value.into());
    let track = Rect::from_min_max(
        pos2(rect.center().x - 2.0, rect.min.y + 18.0),
        pos2(rect.center().x + 2.0, rect.max.y - 18.0),
    );
    // As far as the pointer goes, the thumb goes.
    let shown = desk.turn_by(ui, &resp, param, value, &|d| -d.y / track.height());
    desk.menu(&resp, param, Unit::Percent);
    let lit = resp.hovered() || resp.dragged();
    let y = |v: f32| track.max.y - v.clamp(0.0, 1.0) * track.height();
    let p = ui.painter();
    p.rect_filled(track, CornerRadius::same(2), theme::grid_bar());
    let accent = match driven {
        true => theme::lane_curve(),
        false => desk.accent,
    };
    let at = y(info.travel(shown));
    let full = Rect::from_min_max(pos2(track.min.x, at), track.max);
    p.rect_filled(full, CornerRadius::same(2), accent);
    let mut out = track.max.x + 6.0;
    for c in cords.on(to) {
        let bold = c.slot.is_some() && c.slot == cords.lit;
        let end = |by: f32| y(info.travel(value) + by);
        let from = end(if c.from.both_ways() { -c.by } else { 0.0 });
        let line = Stroke::new(if bold { 3.0 } else { 1.8 }, colour(c.from));
        p.vline(out, from.min(end(c.by))..=from.max(end(c.by)), line);
        out += 2.6;
    }
    let size = vec2(if lit { 18.0 } else { 16.0 }, 6.0);
    let thumb = Rect::from_center_size(pos2(track.center().x, at), size);
    p.rect_filled(thumb, CornerRadius::same(2), theme::text());
    if let Some(by) = cords.moved(to) {
        let at = pos2(track.max.x + 6.0, y(info.travel(value) + by));
        p.circle_filled(at, 2.2, theme::text());
    }
    if desk.automated(param) {
        p.circle_filled(
            pos2(track.min.x - 5.0, track.min.y),
            2.0,
            theme::lane_curve(),
        );
    }
    small(
        p,
        rect.center_top(),
        Align2::CENTER_TOP,
        name,
        theme::text_dim(),
    );
    let (said, ink) = match (shown > 0.0, lit) {
        (true, _) => (Unit::Percent.say(info, shown), theme::text()),
        (false, true) => ("off".into(), theme::text()),
        (false, false) => ("off".into(), theme::text_dim()),
    };
    small(p, rect.center_bottom(), Align2::CENTER_BOTTOM, &said, ink);
    catch(desk, ui, &resp, None, to, cords);
    resp.on_hover_cursor(egui::CursorIcon::ResizeVertical)
}

/// The cords on something that has no knob, as a line under `rect` for each;
/// and a place to drop another.
pub fn under(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, to: Dest, cords: &Cords) {
    lines(ui, rect, to, cords);
    // Only while there is something to drop, or it would be over what is there.
    if carried(ui).is_some() {
        let id = desk.id_of(("drop", to as u8));
        let resp = ui.interact(rect.expand(3.0), id, Sense::hover());
        catch(desk, ui, &resp, None, to, cords);
    }
}

/// Only the lines.
pub fn lines(ui: &Ui, rect: Rect, to: Dest, cords: &Cords) {
    let mut y = rect.max.y + 1.5;
    for c in cords.on(to) {
        let bold = c.slot.is_some() && c.slot == cords.lit;
        let line = Stroke::new(if bold { 3.0 } else { 1.8 }, colour(c.from));
        ui.painter().hline(rect.x_range(), y, line);
        y += 2.6;
    }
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

/// While something is being dragged: a place for it to be dropped for each of
/// `to`, side by side all over `rect`.
pub fn places(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    to: [(Dest, &str); 2],
    cords: &Cords,
) {
    let Some(from) = carried(ui) else { return };
    let p = ui.painter().clone();
    p.rect_filled(rect, 4.0, theme::slot().gamma_multiply(0.75));
    let (left, right) = rect.split_left_right_at_fraction(0.5);
    for ((to, name), place) in to.into_iter().zip([left, right]) {
        let place = place.shrink(1.0);
        let id = desk.id_of(("place", to as u8));
        let resp = ui.interact(place, id, Sense::hover());
        a11y::button(&resp, format!("Drop for {}", to.name()));
        let over = resp.dnd_hover_payload::<Source>().is_some();
        if over {
            p.rect_filled(place, 4.0, colour(from).gamma_multiply(0.25));
        }
        let ink = match over {
            true => theme::text(),
            false => theme::text_dim(),
        };
        small(&p, place.center(), Align2::CENTER_CENTER, name, ink);
        catch(desk, ui, &resp, None, to, cords);
    }
}

/// How far a new cord reaches: enough to hear, and not a surprise.
fn first(from: Source, to: Dest) -> f32 {
    match to {
        Dest::Phase | Dest::Phase2 => 0.25,
        Dest::Pitch | Dest::Pitch2 if from.sounds() => 2.0,
        Dest::Pitch | Dest::Pitch2 => match from {
            Source::Lfo1 | Source::Lfo2 | Source::Chance => 0.5,
            _ => 12.0,
        },
        Dest::Cutoff | Dest::LowCut => 2.0,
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
        Dest::Cutoff | Dest::LowCut => format!("{by:+.1} oct"),
        Dest::Wave | Dest::Wave2 => format!("{:+.0} %", by * 25.0),
        Dest::Phase | Dest::Phase2 => format!("{by:+.2} turns"),
        _ => format!("{:+.0} %", by * 100.0),
    }
}

/// Everything `from` can move, each with a mark if it does.
fn targets(desk: &mut Desk<'_, '_>, ui: &mut Ui, from: Source, cords: &Cords) {
    ui.spacing_mut().item_spacing.y = 0.0;
    for to in Dest::ALL {
        let Some(name) = patch::called(desk, to) else {
            continue;
        };
        let had = cords.on(to).any(|c| c.slot.is_some() && c.from == from);
        if ui.selectable_label(had, name).clicked() {
            connect(desk, from, to, cords);
            ui.close();
        }
    }
}

/// A button with that list, for whatever tab is open.
pub fn adder(desk: &mut Desk<'_, '_>, ui: &mut Ui, from: Source, cords: &Cords) {
    let id = desk.id_of("connect");
    let resp = desk.lamp(ui, id, "Connect to…", false);
    a11y::button(&resp, format!("{} moves", short(from)));
    egui::Popup::menu(&resp).show(|ui| targets(desk, ui, from, cords));
    resp.on_hover_text("What this moves: pick it here, or drag the tab on to its knob");
}

/// Something that can be dragged on to a knob, filled as far as it is up.
fn chip(
    desk: &Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    from: Source,
    name: &str,
    open: bool,
    cords: &Cords,
) -> Response {
    let id = desk.id_of(("chip", from as u8));
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let (tint, p) = (colour(from), ui.painter());
    let lit = resp.hovered() || resp.dragged();
    let (fill, edge) = match (open, lit) {
        (true, _) => (theme::row_focus(), Stroke::new(1.5, tint)),
        (_, true) => (theme::row_focus(), Stroke::new(1.0, tint)),
        _ => (theme::slot(), Stroke::new(1.0, tint.gamma_multiply(0.5))),
    };
    p.rect(rect, CornerRadius::same(4), fill, edge, StrokeKind::Inside);
    // As much of it filled as the thing is up, from the middle if it goes down
    // as well.
    if let Some(v) = cords.at(from).filter(|v| v.abs() > 0.01) {
        let well = rect.shrink(1.0);
        let part = |v: f32| well.min.x + well.width() * v.clamp(0.0, 1.0);
        let (a, b) = match from.both_ways() {
            true => (part(0.5), part(0.5 + 0.5 * v)),
            false => (well.min.x, part(v)),
        };
        let fill = Rect::from_x_y_ranges(a.min(b)..=a.max(b), well.y_range());
        p.rect_filled(fill, CornerRadius::same(2), tint.gamma_multiply(0.35));
    }
    let ink = match open || lit || resp.dragged() {
        true => theme::text(),
        false => theme::text_dim().lerp_to_gamma(theme::text(), 0.5),
    };
    small(p, rect.center(), Align2::CENTER_CENTER, name, ink);
    if resp.drag_started() {
        resp.dnd_set_drag_payload(from);
    }
    resp
}

/// The tabs of what is made in here, each so wide. Returns the one that is
/// open, `open` until another is clicked.
pub fn tabs(
    desk: &Desk<'_, '_>,
    ui: &mut Ui,
    row: Rect,
    wide: f32,
    open: usize,
    cords: &Cords,
) -> usize {
    let mut to = open;
    for (k, (from, name)) in MADE.into_iter().enumerate() {
        let at = row.min + vec2(k as f32 * (wide + 4.0), 0.0);
        let rect = Rect::from_min_size(at, vec2(wide, row.height()));
        let resp = chip(desk, ui, rect, from, name, k == open, cords);
        a11y::toggle(&resp, from.name(), k == open);
        if resp.clicked() {
            to = k;
        }
        resp.on_hover_text("Click it to set it, or drag it on to a knob for it to move that");
    }
    to
}

/// The name of something that makes a sound, over where it is set: `rect` of it
/// is a chip like the others.
pub fn source(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    from: Source,
    name: &str,
    cords: &Cords,
) {
    let resp = chip(desk, ui, rect, from, name, false, cords);
    moves(desk, resp, from, cords);
}

/// A chip that has nothing of its own to open: it has its list for that.
fn moves(desk: &mut Desk<'_, '_>, resp: Response, from: Source, cords: &Cords) {
    a11y::button(&resp, format!("{} moves", short(from)));
    egui::Popup::menu(&resp).show(|ui| targets(desk, ui, from, cords));
    resp.on_hover_text(match from.sounds() {
        true => "Drag it on to a knob for its sound to move that, or click for the list. It need not be heard",
        false => "Drag it on to a knob for it to move that, or click for the list",
    });
}

/// What is being dragged, beside the pointer.
fn carry(desk: &Desk<'_, '_>, ui: &Ui) {
    let at = ui.input(|i| i.pointer.hover_pos());
    let (Some(from), Some(at)) = (carried(ui), at) else {
        return;
    };
    let over = egui::LayerId::new(egui::Order::Tooltip, desk.id_of("carried"));
    let p = ui.ctx().layer_painter(over);
    let tint = colour(from);
    p.circle(at, 6.0, tint.gamma_multiply(0.6), Stroke::new(1.5, tint));
    let beside = at + vec2(10.0, 0.0);
    small(&p, beside, Align2::LEFT_CENTER, short(from), theme::text());
}

/// The chips of what is played and then a tag for every cord, in as many rows
/// as they take. Returns the slot whose tag the pointer is on, for the arc to
/// light up in the next frame.
pub fn strip(desk: &mut Desk<'_, '_>, ui: &mut Ui, wide: f32, cords: &Cords) -> Option<u32> {
    const HIGH: f32 = 18.0;
    const ROW: f32 = 22.0;
    const BETWEEN: f32 = 4.0;
    const CHIP: f32 = 58.0;
    let font = FontId::proportional(VALUE);
    let lay = |ui: &Ui, text: String, ink| ui.painter().layout_no_wrap(text, font.clone(), ink);
    // The tags begin where the chips end.
    let chips = PLAYED.len() as f32 * (CHIP + BETWEEN) + 6.0;
    let (mut x, mut row) = (chips, 0);
    let mut tags = Vec::new();
    for c in &cords.all {
        let Some(n) = c.slot else { continue };
        let to = patch::called(desk, c.to).unwrap_or_else(|| c.to.name().into());
        let text = format!("{} → {to}", short(c.from));
        let text = lay(ui, text, theme::text());
        // Room for the longest there is, so that nothing moves as it is turned.
        let amount = match c.to {
            Dest::Phase | Dest::Phase2 => 58.0,
            _ => 46.0,
        };
        let size = 12.0 + text.size().x + 8.0 + amount + 16.0;
        if x + size > wide {
            (x, row) = (0.0, row + 1);
        }
        tags.push((n, c, text, vec2(x, row as f32 * ROW), size));
        x += size + BETWEEN;
    }
    let size = vec2(wide, row as f32 * ROW + HIGH + 2.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());

    for (k, (from, name)) in PLAYED.into_iter().enumerate() {
        let at = rect.min + vec2(k as f32 * (CHIP + BETWEEN), 0.0);
        let chip_at = Rect::from_min_size(at, vec2(CHIP, HIGH));
        let resp = chip(desk, ui, chip_at, from, name, false, cords);
        moves(desk, resp, from, cords);
    }
    carry(desk, ui);

    let mut lit = None;
    if tags.is_empty() {
        small(
            ui.painter(),
            rect.min + vec2(chips + 2.0, HIGH * 0.5),
            Align2::LEFT_CENTER,
            "Drag any of these on to a knob for it to move that: a tab or an oscillator's name too",
            theme::text_dim(),
        );
    }
    for (n, c, text, at, wide) in tags {
        let tag = Rect::from_min_size(rect.min + at, vec2(wide, HIGH));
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
        let amount = lay(ui, say(c.to, c.to.reach(shown)), desk.accent);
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
    lit
}
