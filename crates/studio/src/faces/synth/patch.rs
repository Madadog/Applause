//! **The graph inside a note, and its short form.**
//!
//! | | |
//! |---|---|
//! | [`strip`] | on the first page, a row for what is done most: a sound sent past the filter, and an effect before the filter, after it or after the amplifier |
//! | [`canvas`] | the other page: every box and every wire |
//! | [`chosen`] | under that, the knobs of the box that was clicked, and where it goes |
//!
//! Both are drawn from the same knobs ([`graph`]), so what one does the other
//! shows. Nothing here keeps a picture of its own: where the boxes stand is
//! worked out from what goes into what ([`lay`]).

use applause_session::synth::graph::{
    self, fx, fx_of, is_source, Feed, Kind, Plan, Sketch, AMP, BOXES, FILTER, FX, NOISE, OSC_1,
    OSC_2, OUT, RING, SOURCES, SUB,
};
use applause_session::synth::matrix::{Dest, Source};
use applause_session::synth::param as p;
use applause_session::ParamInfo;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};

use super::super::controls::{small, NAME, VALUE};
use super::super::desk::{Desk, Unit};
use super::cords::{self, Cords};
use super::{cell, divide, panel, State, CELL, EDGE};
use crate::{a11y, theme};

/// How high the row is.
pub const STRIP: f32 = 22.0;

/// The level of something that makes a sound, and its name where there is
/// little room.
const SOUNDS: [(u8, u32, &str, Dest); 5] = [
    (OSC_1, p::OSC_LEVEL, "osc 1", Dest::Level),
    (OSC_2, p::OSC_LEVEL_2, "osc 2", Dest::Level2),
    (SUB, p::SUB_LEVEL, "sub", Dest::Sub),
    (NOISE, p::NOISE, "noise", Dest::Noise),
    (RING, p::RING, "ring", Dest::Ring),
];

fn sketch(desk: &Desk<'_, '_>) -> Sketch {
    Sketch::read(|id| desk.value(id))
}

/// What an effect is called: what it is, and which if there are two.
fn title(kinds: &[Kind; FX], n: usize) -> String {
    let same = |k: &&Kind| **k == kinds[n];
    let name = kinds[n].name();
    match kinds.iter().filter(same).count() {
        0 | 1 => name.into(),
        _ => format!("{name} {}", 1 + kinds[..n].iter().filter(same).count()),
    }
}

fn name_of(kinds: &[Kind; FX], of: u8) -> String {
    match fx_of(of) {
        Some(n) => title(kinds, n),
        None => graph::NAMES[of as usize].into(),
    }
}

/// What something that can be moved is called, an effect's knob by what the
/// effect is; nothing if there is no such effect.
pub fn called(desk: &Desk<'_, '_>, to: Dest) -> Option<String> {
    let of = |all: &[Dest; FX]| all.iter().position(|d| *d == to);
    let kinds = || std::array::from_fn(|n| Kind::at(desk.value(p::fx_kind(n))));
    let (n, mix) = match (of(&Dest::FX), of(&Dest::MIX)) {
        (Some(n), _) => (n, false),
        (_, Some(n)) => (n, true),
        _ => return Some(to.name().into()),
    };
    let kinds: [Kind; FX] = kinds();
    let knob = if mix { "mix" } else { kinds[n].knobs().0[0].name };
    (kinds[n] != Kind::None).then(|| format!("{} {knob}", title(&kinds, n)))
}

/// Turn the knobs to what has been drawn, as one thing to undo. What moved an
/// effect that is gone goes with it.
fn commit(desk: &mut Desk<'_, '_>, drawn: &Sketch) {
    let mut all = drawn.changes();
    let kinds = drawn.plan().kinds;
    for n in 0..p::SLOTS {
        let from = Source::at(desk.value(p::source(n)));
        let to = Dest::at(desk.value(p::dest(n)));
        let gone = |k: usize| {
            let had = Kind::at(desk.value(p::fx_kind(k))) != Kind::None;
            had && kinds[k] == Kind::None && (to == Dest::FX[k] || to == Dest::MIX[k])
        };
        if from != Source::Off && (0..FX).any(gone) {
            all.extend([(p::source(n), 0.0), (p::dest(n), 0.0), (p::amount(n), 0.0)]);
        }
    }
    if !all.is_empty() {
        desk.set(&all);
    }
}

/// The effects there are, to pick one of.
fn kinds(ui: &mut Ui, now: Kind) -> Option<Kind> {
    let mut to = None;
    for kind in &Kind::ALL[1..] {
        let row = ui.selectable_label(now == *kind, kind.name());
        if row.on_hover_text(kind.says()).clicked() {
            to = Some(*kind);
            ui.close();
        }
    }
    to
}

/// A small button, lit while it is `on`.
fn key(ui: &Ui, desk: &Desk<'_, '_>, rect: Rect, id: egui::Id, name: &str, on: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    let q = ui.painter();
    let fill = match (on, resp.hovered()) {
        (true, _) => desk.accent.gamma_multiply(0.45),
        (_, true) => theme::row_focus(),
        _ => theme::slot(),
    };
    let edge = Stroke::new(1.0, theme::grid_bar());
    q.rect(rect, CornerRadius::same(4), fill, edge, StrokeKind::Inside);
    let ink = match on || resp.hovered() {
        true => theme::text(),
        false => theme::text_dim(),
    };
    small(q, rect.center(), Align2::CENTER_CENTER, name, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Where an effect can be put on the first page.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
    Before,
    After,
    Last,
}

impl Spot {
    const ALL: [(Self, &'static str, &'static str); 3] = [
        (Self::Before, "before filter", "Effect before the filter"),
        (Self::After, "after filter", "Effect after the filter"),
        (Self::Last, "after amp", "Effect after the amp"),
    ];

    /// The effect that is there, if one is.
    fn holds(self, plan: &Plan) -> Option<usize> {
        let only = |to: u8| match plan.feeding(to) {
            [one] => fx_of(one.from),
            _ => None,
        };
        match self {
            Self::Before => only(FILTER),
            Self::Last => only(OUT),
            Self::After => {
                let mut from = plan.feeds().iter().filter(|f| f.from == FILTER);
                let first = from.next().filter(|_| from.next().is_none())?;
                fx_of(first.to).filter(|_| !plan.is_after(first.to))
            }
        }
    }

    fn put(self, s: &mut Sketch, kind: Kind) -> Option<usize> {
        match self {
            Self::Before => s.insert_before(FILTER, kind),
            Self::Last => s.insert_before(OUT, kind),
            Self::After => {
                let plan = s.plan();
                let on = plan.feeds().iter().find(|f| f.from == FILTER)?;
                s.insert(*on, kind)
            }
        }
    }
}

/// The row under the filter: what goes past it, and an effect in each of three
/// places.
pub fn strip(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, cords: &Cords) {
    let mut drawn = sketch(desk);
    let plan = drawn.plan();
    let quiet = |ui: &Ui, x: f32, text: &str| {
        let at = pos2(x, rect.center().y);
        small(ui.painter(), at, Align2::LEFT_CENTER, text, theme::text_dim());
    };
    let mut x = rect.min.x + EDGE;
    quiet(ui, x, "Past the filter");
    x += 78.0;
    let gate = match Spot::Before.holds(&plan) {
        Some(n) => fx(n),
        None => FILTER,
    };
    for (of, _, name, _) in SOUNDS {
        let goes = |to: u8| plan.feeds().iter().any(|f| f.from == of && f.to == to);
        let past = !goes(gate) && !goes(FILTER);
        let at = Rect::from_min_size(pos2(x, rect.min.y + 3.0), vec2(38.0, 16.0));
        let id = desk.id_of(("past", of));
        let resp = key(ui, desk, at, id, name, past);
        let whole = graph::NAMES[of as usize];
        a11y::toggle(&resp, format!("{whole} past the filter"), past);
        if resp.clicked() {
            drawn.send(of, if past { gate } else { AMP });
            drawn.tidy();
        }
        resp.on_hover_text(format!("Whether {whole} leaves the filter out"));
        x += 41.0;
    }
    x += 12.0;
    let wide = (rect.max.x - x) / 3.0;
    for (spot, name, whole) in Spot::ALL {
        let holds = spot.holds(&plan);
        let words = match spot {
            Spot::Last => 54.0,
            Spot::After => 60.0,
            Spot::Before => 68.0,
        };
        quiet(ui, x, name);
        let at = Rect::from_min_size(pos2(x + words, rect.min.y + 3.0), vec2(62.0, 16.0));
        let says = holds.map_or("+", |n| plan.kinds[n].name());
        let id = desk.id_of(("spot", name));
        let resp = key(ui, desk, at, id, says, holds.is_some());
        a11y::button(&resp, whole);
        egui::Popup::menu(&resp).show(|ui| {
            let now = holds.map_or(Kind::None, |n| plan.kinds[n]);
            if let Some(kind) = kinds(ui, now) {
                match holds {
                    Some(n) => drawn.pick(n, kind),
                    None => drop(spot.put(&mut drawn, kind)),
                }
            }
            if let Some(n) = holds {
                ui.separator();
                if ui.button("Take it out").clicked() {
                    drawn.remove(n);
                    ui.close();
                }
            }
        });
        resp.on_hover_text("An effect that every note goes through by itself");
        if let Some(n) = holds {
            let kind = plan.kinds[n];
            let left = at.max.x + 4.0;
            let field = Rect::from_min_max(pos2(left, at.min.y), pos2(x + wide - 6.0, at.max.y));
            let say = move |_: &ParamInfo, v: f32| kind.say(0, v);
            let knob = p::fx_knob(n, 0);
            desk.field_at(ui, field, knob, "", &say, Unit::Percent)
                .on_hover_text(kind.knobs().0[0].about);
            cords::under(desk, ui, field, Dest::FX[n], cords);
        }
        x += wide;
    }
    commit(desk, &drawn);
}

const BOX: egui::Vec2 = vec2(86.0, 24.0);

/// Where every box stands, and the points each wire goes by.
struct Laid {
    boxes: Vec<(u8, Rect)>,
    wires: Vec<(Feed, Vec<Pos2>)>,
}

impl Laid {
    fn of(&self, of: u8) -> Option<Rect> {
        self.boxes.iter().find(|b| b.0 == of).map(|b| b.1)
    }

    fn under(&self, at: Pos2) -> Option<u8> {
        let over = |b: &&(u8, Rect)| b.1.expand(4.0).contains(at);
        self.boxes.iter().find(over).map(|b| b.0)
    }
}

/// Column by column from left to right, each box as far along as the longest way
/// to it, and about as high as what comes into it. A wire that goes past a
/// column has a place in it like a box, so that it goes round those.
fn lay(plan: &Plan, rect: Rect) -> Laid {
    #[derive(Clone, Copy)]
    enum Thing {
        Box(u8),
        Wire(usize),
    }
    let mut column = [0usize; BOXES];
    for b in plan.order() {
        let before = plan.feeding(*b).iter().map(|f| column[f.from as usize]);
        column[*b as usize] = before.max().map_or(0, |c| c + 1);
    }
    let columns = column[OUT as usize] + 1;
    let inner = rect.shrink2(vec2(10.0 + BOX.x * 0.5, 6.0));
    let x = |c: usize| inner.min.x + inner.width() * c as f32 / (columns - 1).max(1) as f32;
    let feeds = plan.feeds();
    let mut high = [0.0f32; BOXES];
    let mut ways: Vec<Vec<f32>> = vec![Vec::new(); feeds.len()];
    let apart = (inner.height() / SOURCES.len() as f32).min(34.0);
    for (k, s) in [OSC_1, OSC_2, RING, SUB, NOISE].into_iter().enumerate() {
        high[s as usize] = inner.center().y + (k as f32 - 2.0) * apart;
    }
    for c in 1..columns {
        let mut here: Vec<(f32, Thing)> = Vec::new();
        for b in plan.order().iter().filter(|b| column[**b as usize] == c) {
            let into = plan.feeding(*b);
            let sum: f32 = feeds
                .iter()
                .zip(&ways)
                .filter(|(f, _)| f.to == *b)
                .map(|(f, way)| *way.last().unwrap_or(&high[f.from as usize]))
                .sum();
            here.push((sum / into.len().max(1) as f32, Thing::Box(*b)));
        }
        for (k, f) in feeds.iter().enumerate() {
            if column[f.from as usize] < c && column[f.to as usize] > c {
                let y = *ways[k].last().unwrap_or(&high[f.from as usize]);
                here.push((y, Thing::Wire(k)));
            }
        }
        here.sort_by(|a, b| a.0.total_cmp(&b.0));
        let half = |t: &Thing| match t {
            Thing::Box(_) => BOX.y * 0.5 + 4.0,
            Thing::Wire(_) => 6.0,
        };
        let mut floor = rect.min.y;
        for (y, t) in &mut here {
            *y = y.max(floor + half(t));
            floor = *y + half(t);
        }
        let mut roof = rect.max.y;
        for (y, t) in here.iter_mut().rev() {
            *y = y.min(roof - half(t));
            roof = *y - half(t);
        }
        for (y, t) in here {
            match t {
                Thing::Box(b) => high[b as usize] = y,
                Thing::Wire(k) => ways[k].push(y),
            }
        }
    }
    let at = |b: u8| Rect::from_center_size(pos2(x(column[b as usize]), high[b as usize]), BOX);
    let mut boxes: Vec<(u8, Rect)> = SOURCES.iter().map(|s| (*s, at(*s))).collect();
    boxes.extend(plan.order().iter().map(|b| (*b, at(*b))));
    // What nothing goes into stands by, at the foot.
    let loose = (0..FX).filter(|n| plan.kinds[*n] != Kind::None);
    let loose = loose.map(fx).filter(|b| !plan.order().contains(b));
    for (k, b) in loose.enumerate() {
        let at = pos2(x(1) + k as f32 * (BOX.x + 8.0), rect.max.y - 16.0);
        boxes.push((b, Rect::from_center_size(at, BOX)));
    }
    let wires = feeds.iter().zip(ways).map(|(f, way)| {
        let mut via = vec![at(f.from).right_center()];
        for (k, y) in way.into_iter().enumerate() {
            let x = x(column[f.from as usize] + 1 + k);
            via.extend([pos2(x - BOX.x * 0.5, y), pos2(x + BOX.x * 0.5, y)]);
        }
        via.push(at(f.to).left_center());
        (*f, via)
    });
    Laid {
        wires: wires.collect(),
        boxes,
    }
}

/// A wire from one point to the next, bent at every other stretch.
fn curve(via: &[Pos2]) -> Vec<Pos2> {
    const STEPS: usize = 16;
    let mut out = Vec::with_capacity(via.len() * STEPS);
    for pair in via.chunks_exact(2) {
        let (from, to) = (pair[0], pair[1]);
        let half = ((to.x - from.x).abs() * 0.5).max(14.0);
        let (a, b) = (from + vec2(half, 0.0), to - vec2(half, 0.0));
        out.extend((0..=STEPS).map(|s| {
            let t = s as f32 / STEPS as f32;
            let u = 1.0 - t;
            let sum = from.to_vec2() * (u * u * u)
                + a.to_vec2() * (3.0 * u * u * t)
                + b.to_vec2() * (3.0 * u * t * t)
                + to.to_vec2() * (t * t * t);
            sum.to_pos2()
        }));
    }
    out
}

fn tint(of: u8) -> Color32 {
    let from = match of {
        OSC_1 => Source::Osc1,
        OSC_2 => Source::Osc2,
        SUB => Source::Sub,
        NOISE => Source::Noise,
        _ => return theme::text_dim(),
    };
    cords::colour(from)
}

/// Every box and every wire.
pub fn canvas(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &mut State, cords: &Cords) {
    let mut drawn = sketch(desk);
    let plan = drawn.plan();
    let clear = Rect::from_min_size(rect.right_top() + vec2(-74.0, 5.0), vec2(66.0, 16.0));
    let q = ui.painter().clone();
    let line = Stroke::new(1.0, theme::grid());
    q.rect(rect, CornerRadius::same(5), theme::void(), line, StrokeKind::Inside);
    let laid = lay(&plan, rect);
    let heard = |of: u8| {
        let level = SOUNDS.iter().find(|s| s.0 == of);
        level.is_none_or(|(_, level, _, to)| desk.reads(*level).0 > 0.0 || cords.on(*to).next().is_some())
    };
    let hover = ui.input(|i| i.pointer.latest_pos());

    // A wire that is being pulled: from a box, or one that is there by its middle.
    let mut pulled: Option<(u8, Pos2, bool)> = None;
    for (k, (f, via)) in laid.wires.iter().enumerate() {
        let points = curve(via);
        // Two from one box begin in one place: each is held further along.
        let twins = laid.wires[..k].iter().filter(|w| w.0.from == f.from);
        let mid = points[(6 + 4 * twins.count()).min(14)];
        let level = f.wire().map_or(1.0, |n| desk.value(p::wire_level(n)));
        let ink = match heard(f.from) && level != 0.0 {
            true => tint(f.from),
            false => theme::grid_bar(),
        };
        let wide = 1.0 + 1.2 * level.abs();
        let hand = Rect::from_center_size(mid, vec2(13.0, 13.0));
        let id = desk.id_of(("wire", f.from, f.to));
        let resp = ui.interact(hand, id, Sense::click_and_drag());
        let lit = resp.hovered() || resp.dragged();
        match f.wire() {
            Some(_) => q.line(points, Stroke::new(if lit { wide + 1.0 } else { wide }, ink)),
            // Its usual way, which nobody has drawn.
            None => q.line(points, Stroke::new(wide * 0.6, ink)),
        };
        q.circle(mid, if lit { 6.0 } else { 3.0 }, theme::slot(), Stroke::new(1.0, ink));
        if lit {
            small(&q, mid, Align2::CENTER_CENTER, "+", theme::text());
        }
        let (from, to) = (name_of(&plan.kinds, f.from), name_of(&plan.kinds, f.to));
        a11y::button(&resp, format!("{from} to {to}"));
        egui::Popup::menu(&resp).show(|ui| {
            ui.label(egui::RichText::new("Put in between").color(theme::text_dim()).size(NAME));
            if let Some(kind) = kinds(ui, Kind::None) {
                if let Some(n) = drawn.insert(*f, kind) {
                    state.chosen = fx(n);
                }
            }
            if let Some(n) = f.wire() {
                ui.separator();
                if ui.button("Take the wire out").clicked() {
                    drawn.cut(n);
                    ui.close();
                }
            }
        });
        if let Some(at) = hover.filter(|_| resp.dragged() || resp.drag_stopped()) {
            pulled = Some((f.from, at, resp.drag_stopped()));
            if resp.drag_stopped() {
                if let Some(to) = laid.under(at) {
                    drawn.turn(*f, to);
                }
            }
        }
        resp.on_hover_text("Click to put an effect here; drag to another box to send it there");
    }
    let mut from_box = None;
    for (of, at) in &laid.boxes {
        let of = *of;
        if of == OUT {
            continue;
        }
        let port = Rect::from_center_size(at.right_center(), vec2(12.0, BOX.y));
        let resp = ui.interact(port, desk.id_of(("port", of)), Sense::drag());
        a11y::button(&resp, format!("Wire from {}", name_of(&plan.kinds, of)));
        if let Some(to) = hover.filter(|_| resp.dragged() || resp.drag_stopped()) {
            pulled = Some((of, to, resp.drag_stopped()));
            if resp.drag_stopped() {
                if let Some(to) = laid.under(to) {
                    drawn.also(of, to);
                }
            }
        }
        if resp.hovered() {
            from_box = Some(of);
        }
        resp.on_hover_text("Drag to another box for a wire to it as well")
            .on_hover_cursor(egui::CursorIcon::Crosshair);
    }
    for (of, at) in &laid.boxes {
        let of = *of;
        let body = Rect::from_min_max(at.min, at.max - vec2(7.0, 0.0));
        let resp = ui.interact(body, desk.id_of(("box", of)), Sense::click());
        let name = name_of(&plan.kinds, of);
        a11y::button(&resp, format!("{name} box"));
        if resp.clicked() {
            state.chosen = of;
        }
        let takes = pulled.is_some_and(|(from, _, _)| plan.can(from, of));
        let over = takes && pulled.is_some_and(|(_, to, _)| at.expand(4.0).contains(to));
        let (fill, mut edge) = match fx_of(of) {
            Some(_) => (desk.accent.gamma_multiply(0.3), theme::grid_bar()),
            None => (theme::slot(), theme::grid_bar()),
        };
        if is_source(of) {
            edge = tint(of).gamma_multiply(if heard(of) { 1.0 } else { 0.4 });
        }
        let edge = match (over, takes, state.chosen == of || resp.hovered()) {
            (true, _, _) => Stroke::new(2.5, desk.accent),
            (_, true, _) => Stroke::new(1.5, desk.accent),
            (_, _, true) => Stroke::new(1.5, theme::text()),
            _ => Stroke::new(1.0, edge),
        };
        q.rect_filled(*at, CornerRadius::same(4), theme::void());
        q.rect(*at, CornerRadius::same(4), fill, edge, StrokeKind::Inside);
        let ink = if heard(of) { theme::text() } else { theme::text_dim() };
        small(&q, at.center(), Align2::CENTER_CENTER, &name, ink);
        if of != OUT {
            let big = if from_box == Some(of) { 4.5 } else { 2.5 };
            q.circle_filled(at.right_center(), big, theme::text_dim());
        }
        if let Some(n) = fx_of(of) {
            resp.context_menu(|ui| {
                if ui.button("Take it out").clicked() {
                    drawn.remove(n);
                    ui.close();
                }
            });
        }
    }
    if let (Some((from, to, false)), true) = (pulled, pulled.is_some()) {
        if let Some(at) = laid.of(from) {
            let line = Stroke::new(2.0, desk.accent);
            q.line(curve(&[at.right_center(), to]), line);
        }
    }
    if plan.used || plan.kinds.iter().any(|k| *k != Kind::None) {
        let resp = key(ui, desk, clear, desk.id_of("as it was"), "Clear", false);
        a11y::button(&resp, "Take the whole graph out");
        if resp.clicked() {
            drawn.clear();
        }
        resp.on_hover_text("Every wire and every effect out, and the synth is as it always was");
    }
    commit(desk, &drawn);
}

/// The box that was clicked: its knobs, and where it goes.
pub fn chosen(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &mut State, cords: &Cords) {
    let mut drawn = sketch(desk);
    let plan = drawn.plan();
    let there = |of: u8| fx_of(of).is_none_or(|n| plan.kinds[n] != Kind::None);
    if state.chosen == graph::NONE || !there(state.chosen) {
        // An effect before anything else: that is what somebody came here for.
        let first = plan.order().iter().copied().find(|b| fx_of(*b).is_some());
        state.chosen = first.unwrap_or(FILTER);
    }
    let of = state.chosen;
    let name = name_of(&plan.kinds, of);
    let inner = panel(ui, rect, &name);
    let at = |k| cell(inner, k);
    let mut about = String::new();
    let knobs = match fx_of(of) {
        Some(n) => {
            let kind = plan.kinds[n];
            about = kind.says().into();
            let pick = Rect::from_min_size(rect.min + vec2(112.0, 3.0), vec2(70.0, 16.0));
            let resp = key(ui, desk, pick, desk.id_of("another"), "another…", false);
            a11y::button(&resp, "What it is");
            egui::Popup::menu(&resp).show(|ui| {
                if let Some(kind) = kinds(ui, kind) {
                    drawn.pick(n, kind);
                }
            });
            let out = Rect::from_min_size(pick.min + vec2(74.0, 0.0), vec2(56.0, 16.0));
            let resp = key(ui, desk, out, desk.id_of("out"), "take out", false);
            a11y::button(&resp, "Take it out");
            if resp.clicked() {
                drawn.remove(n);
            }
            let (own, _) = kind.knobs();
            for (k, knob) in own.iter().enumerate() {
                let (id, say) = (p::fx_knob(n, k), move |_: &ParamInfo, v| kind.say(k, v));
                let resp = match k {
                    0 => cords::knob_saying(
                        desk, ui, at(k), id, knob.name, Unit::Percent, &say, Dest::FX[n], cords,
                    ),
                    _ => desk.knob_saying(ui, at(k), id, knob.name, Unit::Percent, &|v| {
                        kind.say(k, v)
                    }),
                };
                resp.on_hover_text(knob.about);
            }
            let id = p::fx_knob(n, 3);
            cords::knob(desk, ui, at(3), id, "mix", Unit::Percent, Dest::MIX[n], cords);
            4
        }
        None if of == FILTER => {
            about = "The synth's own filter, with its drive and its low cut".into();
            for (k, (id, name, unit, to)) in [
                (p::CUTOFF, "cutoff", Unit::Hz, Dest::Cutoff),
                (p::RESONANCE, "peak", Unit::Plain, Dest::Resonance),
                (p::DRIVE, "drive", Unit::Percent, Dest::Drive),
            ]
            .into_iter()
            .enumerate()
            {
                cords::knob(desk, ui, at(k), id, name, unit, to, cords);
            }
            4
        }
        None if of == AMP => {
            about = "As loud as the note is: its envelope, its velocity and where it stands. \
                     What comes after it rings on when the note is over"
                .into();
            4
        }
        None if of == OUT => {
            about = "All notes together, and then the chorus".into();
            cords::knob(desk, ui, at(0), p::LEVEL, "level", Unit::Percent, Dest::Volume, cords);
            4
        }
        None => {
            if let Some((_, level, _, to)) = SOUNDS.iter().find(|s| s.0 == of) {
                cords::knob(desk, ui, at(0), *level, "level", Unit::Percent, *to, cords);
            }
            4
        }
    };
    let side = knobs as f32 * CELL.x + 8.0;
    let words = ui.painter().layout(
        about,
        FontId::proportional(VALUE),
        theme::text_dim(),
        side - 16.0,
    );
    ui.painter().galley(inner.min + vec2(0.0, 6.0), words, theme::text_dim());
    if of == OUT {
        commit(desk, &drawn);
        return;
    }
    divide(ui, inner, side);

    // Where it goes, and how much of it.
    let left = inner.min.x + side + 10.0;
    let quiet = |ui: &Ui, at: Pos2, text: &str| {
        small(ui.painter(), at, Align2::LEFT_CENTER, text, theme::text_dim());
    };
    quiet(ui, pos2(left, inner.min.y + 10.0), "goes to");
    let out: Vec<Feed> = plan.feeds().iter().filter(|f| f.from == of).copied().collect();
    let mut y = inner.min.y + 20.0;
    for f in &out {
        let row = Rect::from_min_max(pos2(left, y), pos2(inner.max.x - 18.0, y + 17.0));
        let to = name_of(&plan.kinds, f.to);
        match f.wire() {
            Some(n) => {
                let say = |i: &ParamInfo, v| Unit::Percent.say(i, v);
                let level = p::wire_level(n);
                desk.field_at(ui, row, level, &to, &say, Unit::Percent)
                    .on_hover_text("How much of it: under nothing, it is turned over");
                let away = Rect::from_min_size(pos2(inner.max.x - 15.0, y), vec2(15.0, 17.0));
                let resp = ui.interact(away, desk.id_of(("cut", n)), Sense::click());
                a11y::button(&resp, format!("Take out the wire to {to}"));
                let ink = match resp.hovered() {
                    true => theme::text(),
                    false => theme::text_dim(),
                };
                small(ui.painter(), away.center(), Align2::CENTER_CENTER, "×", ink);
                if resp.clicked() {
                    drawn.cut(n);
                }
            }
            None => quiet(ui, row.left_center(), &format!("{to}, as it always does")),
        }
        y += 20.0;
        if y > inner.max.y - 20.0 {
            break;
        }
    }
    let add = Rect::from_min_size(pos2(left, inner.max.y - 19.0), vec2(70.0, 16.0));
    let resp = key(ui, desk, add, desk.id_of("as well"), "and to…", false);
    a11y::button(&resp, format!("Send {name} to another as well"));
    egui::Popup::menu(&resp).show(|ui| {
        let boxes = (FILTER..BOXES as u8).filter(|b| there(*b) && plan.can(of, *b));
        for to in boxes.filter(|b| !out.iter().any(|f| f.to == *b)) {
            if ui.button(name_of(&plan.kinds, to)).clicked() {
                drawn.also(of, to);
                ui.close();
            }
        }
    });
    commit(desk, &drawn);
}
