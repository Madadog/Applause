//! **The graph inside a note, as a picture**: for every synthesiser that has one.
//!
//! | | |
//! |---|---|
//! | [`canvas`] | every box and every wire |
//! | [`chosen`] | the knobs of the box that was clicked, and where it goes |
//!
//! What is an instrument's own (its knobs, its colours, what it says of a box) is
//! an [`Instrument`]; the rest is drawn from the knobs of the graph
//! ([`applause_session::parts::graph`]). Nothing here keeps a picture of its own:
//! where the boxes stand is worked out from what goes into what ([`lay`]).

use applause_session::parts::graph::{Feed, Kind, Plan, Shape, Sketch, FX, MOST, NONE};
use applause_session::parts::routes::Board;
use applause_session::ParamInfo;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};

use super::controls::{small, NAME, VALUE};
use super::desk::{Desk, Unit};
use super::places::{panel, CELL};
use super::wires::{self, Wires};
use crate::{a11y, theme};

/// A knob of a box: which, what is over it, and what its number is of.
pub type Knob = (u32, &'static str, Unit);

/// What the graph of one instrument has that the others do not.
pub trait Instrument {
    fn sketch(&self, desk: &Desk<'_, '_>) -> Sketch;
    /// What makes a sound, from the top of the picture down.
    fn sources(&self) -> &[u8];
    /// Whether anything comes out of something that makes a sound.
    fn heard(&self, desk: &Desk<'_, '_>, of: u8) -> bool;
    fn tint(&self, of: u8) -> Color32;
    /// What there is to say of a box that is no effect, and its knobs, up to four.
    fn says(&self, desk: &Desk<'_, '_>, of: u8) -> String;
    fn knobs(&self, desk: &Desk<'_, '_>, of: u8) -> Vec<Knob>;
    /// Draw a knob, with what moves it round it.
    fn knob(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &mut Ui,
        rect: Rect,
        knob: (u32, &str, Unit),
        say: Option<&dyn Fn(f32) -> String>,
    ) -> Response;
    /// Empty the slots that move effects that are gone.
    fn let_go(&self, desk: &Desk<'_, '_>, gone: &[bool; FX]) -> Vec<(u32, f32)>;
}

/// What an effect is called: what it is, and which if there are two.
pub fn title(kinds: &[Kind; FX], n: usize) -> String {
    let same = |k: &&Kind| **k == kinds[n];
    let name = kinds[n].name();
    match kinds.iter().filter(same).count() {
        0 | 1 => name.into(),
        _ => format!("{name} {}", 1 + kinds[..n].iter().filter(same).count()),
    }
}

/// What a box is called.
pub fn name_of(plan: &Plan, of: u8) -> String {
    match plan.shape.fx_of(of) {
        Some(n) => title(&plan.kinds, n),
        None => plan.shape.names[of as usize].into(),
    }
}

/// Turn the knobs to what has been drawn, as one thing to undo. What moved an
/// effect that is gone goes with it.
pub fn commit(desk: &mut Desk<'_, '_>, drawn: &Sketch, of_whom: &dyn Instrument) {
    let mut all = drawn.changes();
    let plan = drawn.plan();
    let gone = std::array::from_fn(|n| {
        let had = Kind::at(desk.value(plan.shape.fx_kind(n))) != Kind::None;
        had && plan.kinds[n] == Kind::None
    });
    if gone.contains(&true) {
        all.extend(of_whom.let_go(desk, &gone));
    }
    if !all.is_empty() {
        desk.set(&all);
    }
}

/// A box that something is heard of: a bit for each.
fn alive(drawn: &Sketch, plan: &Plan, ways: &[Feed], heard: impl Fn(u8) -> bool) -> u32 {
    let sources = 1..=plan.shape.sources;
    let mut all = sources.filter(|s| heard(*s)).fold(0, |all, s| all | 1u32 << s);
    for b in plan.order() {
        let comes = |f: &&Feed| f.to == *b && all >> f.from & 1 != 0 && drawn.level(f) != 0.0;
        if ways.iter().any(|f| comes(&f)) {
            all |= 1 << b;
        }
    }
    all
}

// -- for those whose slots are a [`Board`] --

/// The slots of `board` in which an effect that is gone is moved, emptied.
pub fn emptied(
    desk: &Desk<'_, '_>,
    board: &Board,
    shape: &Shape,
    gone: &[bool; FX],
) -> Vec<(u32, f32)> {
    let mut all = Vec::new();
    for n in 0..board.slots {
        let moved = board.dests[board.dest_at(desk.value(board.dest(n)))].knob;
        let is_of = |k: usize| [0, 3].map(|knob| Some(shape.fx_knob(k, knob))).contains(&moved);
        if board.source_at(desk.value(board.source(n))) != 0 && (0..FX).any(|k| gone[k] && is_of(k)) {
            all.extend(board.nothing(n));
        }
    }
    all
}

/// Call what moves an effect by what the effect is.
pub fn names(wires: &mut Wires<'_>, board: &Board, plan: &Plan) {
    for n in (0..FX).filter(|n| plan.kinds[*n] != Kind::None) {
        let of = title(&plan.kinds, n);
        for (k, what) in [(0, plan.kinds[n].knobs().0[0].name), (3, "mix")] {
            if let Some(to) = board.moves(plan.shape.fx_knob(n, k)) {
                wires.call(to, format!("{of} {what}"));
            }
        }
    }
}

/// The colour of source `from` of a board, or none.
pub fn tint(from: Option<usize>) -> Color32 {
    from.map_or(theme::text_dim(), wires::colour)
}

/// A line between the knobs before `x` and what is after it.
fn divide(ui: &Ui, inner: Rect, x: f32) {
    let y = inner.max.y - CELL.y + 6.0..=inner.max.y - 6.0;
    let line = Stroke::new(1.0, theme::grid());
    ui.painter().vline(inner.min.x + x, y, line);
}

/// Where the `k`th knob along the bottom goes.
fn cell(inner: Rect, k: usize) -> Rect {
    let left = pos2(inner.min.x + k as f32 * CELL.x, inner.max.y - CELL.y);
    Rect::from_min_size(left, CELL)
}

/// The effects there are, to pick one of.
pub fn kinds(ui: &mut Ui, now: Kind) -> Option<Kind> {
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
pub fn key(ui: &Ui, desk: &Desk<'_, '_>, rect: Rect, id: egui::Id, name: &str, on: bool) -> Response {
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
fn lay(plan: &Plan, feeds: &[Feed], sources: &[u8], rect: Rect) -> Laid {
    #[derive(Clone, Copy)]
    enum Thing {
        Box(u8),
        Wire(usize),
    }
    let mut column = [0usize; MOST];
    for b in plan.order() {
        let before = feeds.iter().filter(|f| f.to == *b);
        column[*b as usize] = before.map(|f| column[f.from as usize] + 1).max().unwrap_or(1);
    }
    let columns = column[plan.shape.out() as usize] + 1;
    // Where there are many they are narrower, for the wires between to be seen.
    let room = rect.width() - 20.0 - 14.0 * (columns - 1) as f32;
    let size = vec2(BOX.x.min(room / columns as f32), BOX.y);
    let inner = rect.shrink2(vec2(10.0 + size.x * 0.5, 6.0));
    let x = |c: usize| inner.min.x + inner.width() * c as f32 / (columns - 1).max(1) as f32;
    let mut high = [0.0f32; MOST];
    let mut ways: Vec<Vec<f32>> = vec![Vec::new(); feeds.len()];
    let apart = (inner.height() / sources.len() as f32).min(34.0);
    let middle = (sources.len() - 1) as f32 * 0.5;
    for (k, s) in sources.iter().enumerate() {
        high[*s as usize] = inner.center().y + (k as f32 - middle) * apart;
    }
    for c in 1..columns {
        let mut here: Vec<(f32, Thing)> = Vec::new();
        for b in plan.order().iter().filter(|b| column[**b as usize] == c) {
            let into = feeds.iter().zip(&ways).filter(|(f, _)| f.to == *b);
            let all = into.map(|(f, way)| *way.last().unwrap_or(&high[f.from as usize]));
            let (many, sum) = all.fold((0.0, 0.0), |(n, sum), y| (n + 1.0, sum + y));
            // What nothing goes into stands at the foot.
            let y = if many > 0.0 { sum / many } else { rect.max.y };
            here.push((y, Thing::Box(*b)));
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
    let at = |b: u8| Rect::from_center_size(pos2(x(column[b as usize]), high[b as usize]), size);
    let mut boxes: Vec<(u8, Rect)> = sources.iter().map(|s| (*s, at(*s))).collect();
    boxes.extend(plan.order().iter().map(|b| (*b, at(*b))));
    // What nothing goes into stands by, at the foot.
    let loose = (0..FX).filter(|n| plan.kinds[*n] != Kind::None);
    let loose = loose.map(|n| plan.shape.fx(n)).filter(|b| !plan.order().contains(b));
    for (k, b) in loose.enumerate() {
        let at = pos2(x(1) + k as f32 * (size.x + 8.0), rect.max.y - 16.0);
        boxes.push((b, Rect::from_center_size(at, size)));
    }
    let wires = feeds.iter().zip(ways).map(|(f, way)| {
        let mut via = vec![at(f.from).right_center()];
        for (k, y) in way.into_iter().enumerate() {
            let x = x(column[f.from as usize] + 1 + k);
            via.extend([pos2(x - size.x * 0.5, y), pos2(x + size.x * 0.5, y)]);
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

/// Every box and every wire.
pub fn canvas(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    chosen: &mut u8,
    of_whom: &dyn Instrument,
) {
    let mut drawn = of_whom.sketch(desk);
    let (plan, ways) = (drawn.plan(), drawn.ways());
    let shape = plan.shape;
    let clear = Rect::from_min_size(rect.right_top() + vec2(-74.0, 5.0), vec2(66.0, 16.0));
    let q = ui.painter().clone();
    let line = Stroke::new(1.0, theme::grid());
    q.rect(rect, CornerRadius::same(5), theme::void(), line, StrokeKind::Inside);
    let laid = lay(&plan, &ways, of_whom.sources(), rect);
    let alive = alive(&drawn, &plan, &ways, |of| of_whom.heard(desk, of));
    let heard = |of: u8| alive >> of & 1 != 0;
    let hover = ui.input(|i| i.pointer.latest_pos());

    // A wire that is being pulled: from a box, or one that is there by its middle.
    let mut pulled: Option<(u8, Pos2, bool)> = None;
    for (k, (f, via)) in laid.wires.iter().enumerate() {
        let points = curve(via);
        // Two from one box begin in one place: each is held further along.
        let twins = laid.wires[..k].iter().filter(|w| w.0.from == f.from);
        let mid = points[(6 + 4 * twins.count()).min(14)];
        let level = drawn.level(f);
        let ink = match heard(f.from) && level != 0.0 {
            true => of_whom.tint(f.from),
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
        let (from, to) = (name_of(&plan, f.from), name_of(&plan, f.to));
        a11y::button(&resp, format!("{from} to {to}"));
        egui::Popup::menu(&resp).show(|ui| {
            ui.label(egui::RichText::new("Put in between").color(theme::text_dim()).size(NAME));
            if let Some(kind) = kinds(ui, Kind::None) {
                if let Some(n) = drawn.insert(*f, kind) {
                    *chosen = shape.fx(n);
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
        if of == shape.out() {
            continue;
        }
        let port = Rect::from_center_size(at.right_center(), vec2(12.0, BOX.y));
        let resp = ui.interact(port, desk.id_of(("port", of)), Sense::drag());
        a11y::button(&resp, format!("Wire from {}", name_of(&plan, of)));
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
        let name = name_of(&plan, of);
        a11y::button(&resp, format!("{name} box"));
        if resp.clicked() {
            *chosen = of;
        }
        let takes = pulled.is_some_and(|(from, _, _)| plan.can(from, of));
        let over = takes && pulled.is_some_and(|(_, to, _)| at.expand(4.0).contains(to));
        let (fill, mut edge) = match shape.fx_of(of) {
            Some(_) => (desk.accent.gamma_multiply(0.3), theme::grid_bar()),
            None => (theme::slot(), theme::grid_bar()),
        };
        if shape.is_source(of) {
            edge = of_whom.tint(of).gamma_multiply(if heard(of) { 1.0 } else { 0.4 });
        }
        let edge = match (over, takes, *chosen == of || resp.hovered()) {
            (true, _, _) => Stroke::new(2.5, desk.accent),
            (_, true, _) => Stroke::new(1.5, desk.accent),
            (_, _, true) => Stroke::new(1.5, theme::text()),
            _ => Stroke::new(1.0, edge),
        };
        q.rect_filled(*at, CornerRadius::same(4), theme::void());
        q.rect(*at, CornerRadius::same(4), fill, edge, StrokeKind::Inside);
        let ink = if heard(of) { theme::text() } else { theme::text_dim() };
        small(&q, at.center(), Align2::CENTER_CENTER, &name, ink);
        if of != shape.out() {
            let big = if from_box == Some(of) { 4.5 } else { 2.5 };
            q.circle_filled(at.right_center(), big, theme::text_dim());
        }
        if let Some(n) = shape.fx_of(of) {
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
    commit(desk, &drawn, of_whom);
}

/// The box that was clicked: its knobs, and where it goes.
pub fn chosen(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, chosen: &mut u8, of_whom: &dyn Instrument) {
    let mut drawn = of_whom.sketch(desk);
    let (plan, ways) = (drawn.plan(), drawn.ways());
    let shape = plan.shape;
    let there = |of: u8| shape.fx_of(of).is_none_or(|n| plan.kinds[n] != Kind::None);
    if *chosen == NONE || !there(*chosen) {
        // An effect before anything else: that is what somebody came here for.
        let first = plan.order().iter().copied().find(|b| shape.fx_of(*b).is_some());
        *chosen = first.unwrap_or(shape.filter(0));
    }
    let of = *chosen;
    let name = name_of(&plan, of);
    let inner = panel(ui, rect, &name);
    let at = |k| cell(inner, k);
    let about = match shape.fx_of(of) {
        Some(n) => {
            let kind = plan.kinds[n];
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
                let id = shape.fx_knob(n, k);
                let say = |v: f32| kind.say(k, v);
                let resp = of_whom.knob(desk, ui, at(k), (id, knob.name, Unit::Percent), Some(&say));
                resp.on_hover_text(knob.about);
            }
            let id = shape.fx_knob(n, 3);
            of_whom.knob(desk, ui, at(3), (id, "mix", Unit::Percent), None);
            kind.says().into()
        }
        None => {
            for (k, knob) in of_whom.knobs(desk, of).into_iter().enumerate() {
                of_whom.knob(desk, ui, at(k), knob, None);
            }
            of_whom.says(desk, of)
        }
    };
    let side = 4.0 * CELL.x + 8.0;
    let words = ui.painter().layout(
        about,
        FontId::proportional(VALUE),
        theme::text_dim(),
        side - 16.0,
    );
    ui.painter().galley(inner.min + vec2(0.0, 6.0), words, theme::text_dim());
    if of == shape.out() {
        commit(desk, &drawn, of_whom);
        return;
    }
    divide(ui, inner, side);

    // Where it goes, and how much of it.
    let left = inner.min.x + side + 10.0;
    let quiet = |ui: &Ui, at: Pos2, text: &str| {
        small(ui.painter(), at, Align2::LEFT_CENTER, text, theme::text_dim());
    };
    quiet(ui, pos2(left, inner.min.y + 10.0), "goes to");
    let out: Vec<Feed> = ways.iter().filter(|f| f.from == of).copied().collect();
    let mut y = inner.min.y + 20.0;
    for f in &out {
        let row = Rect::from_min_max(pos2(left, y), pos2(inner.max.x - 18.0, y + 17.0));
        let to = name_of(&plan, f.to);
        match f.wire() {
            Some(n) => {
                let say = |i: &ParamInfo, v| Unit::Percent.say(i, v);
                let level = shape.wire_level(n);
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
            None => {
                let text = match drawn.level(f) {
                    1.0 => format!("{to}, as it always does"),
                    part => format!("{to}, {:.0} % as it is set", part * 100.0),
                };
                quiet(ui, row.left_center(), &text);
            }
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
        let boxes = (shape.sources + 1..shape.boxes() as u8).filter(|b| there(*b) && plan.can(of, *b));
        for to in boxes.filter(|b| !out.iter().any(|f| f.to == *b)) {
            if ui.button(name_of(&plan, to)).clicked() {
                drawn.also(of, to);
                ui.close();
            }
        }
    });
    commit(desk, &drawn, of_whom);
}
