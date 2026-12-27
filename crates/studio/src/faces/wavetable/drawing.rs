//! **A line that is drawn by hand**, for an LFO or for the keys: points to take
//! hold of, and between two of them a smaller ring that bends the line.
//!
//! A double click where nothing is puts a point there, and one on a point takes
//! it away; one on the ring between two makes the line stay where it is until
//! the next, or go there again. With *Steps* on, whatever is drawn over is a
//! row of steps.

use applause_session::wavetable::lfo::{Drawn, Point, Wave, POINTS};
use egui::{pos2, vec2, CursorIcon, Pos2, Rect, Response, Sense, Stroke, Ui};

use super::super::desk::Desk;
use super::super::places::faded;
use super::super::plot;
use crate::clicks::Twice as _;
use crate::{a11y, theme};

/// Into how many parts a line can be drawn by; the first is none.
pub const GRIDS: [usize; 6] = [0, 3, 4, 8, 12, 16];

/// What there is to show.
pub struct Look<'a> {
    pub name: &'a str,
    pub drawn: &'a Drawn,
    /// Whether it may be drawn on as it is. What is no drawing becomes one with
    /// the first double click.
    pub open: bool,
    pub grid: usize,
    /// Whether it is drawn in steps.
    pub steps: bool,
    /// Whether the middle of it is nothing.
    pub both_ways: bool,
    /// Where it is now: how far along, and how high.
    pub now: Option<Pos2>,
}

/// What was done to it.
pub enum Edit {
    /// By dragging: one thing to undo from beginning to end.
    Stroke(Response, egui::Id, Drawn),
    Once(Drawn),
}

/// A drawing in its place.
#[derive(Clone, Copy)]
struct Place(Rect);

impl Place {
    fn to(self, x: f32, y: f32) -> Pos2 {
        let r = self.0;
        pos2(r.min.x + x * r.width(), r.max.y - y * r.height())
    }
    fn from(self, at: Pos2) -> (f32, f32) {
        let r = self.0;
        let x = (at.x - r.min.x) / r.width().max(1.0);
        let y = (r.max.y - at.y) / r.height().max(1.0);
        (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
    }
}

fn snapped(x: f32, grid: usize) -> f32 {
    match grid {
        0 => x,
        n => (x * n as f32).round() / n as f32,
    }
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, look: &Look<'_>) -> Option<Edit> {
    let id = desk.id_of(("drawing", look.name));
    let sense = if desk.dim {
        Sense::hover()
    } else {
        Sense::click_and_drag()
    };
    let resp = ui.interact(rect, id, sense);
    a11y::button(&resp, format!("{} drawing", look.name));
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let inner = Place(rect.shrink2(vec2(7.0, 8.0)));
    let parts = if look.grid == 0 { 4 } else { look.grid };
    for k in 0..=parts {
        let x = inner.to(k as f32 / parts as f32, 0.0).x;
        well.vline(x, rect.y_range(), plot::rule());
    }
    let floor = if look.both_ways { 0.5 } else { 0.0 };
    for y in [0.0, 0.5, 1.0] {
        let quiet = if y == floor { 1.0 } else { 0.5 };
        let line = Stroke::new(1.0, theme::grid().gamma_multiply(quiet));
        well.hline(rect.x_range(), inner.to(0.0, y).y, line);
    }
    let accent = faded(desk.accent, desk.dim);
    let line = line(inner, look.drawn);
    let middle = inner.to(0.0, floor).y;
    if look.both_ways {
        let mut mesh = egui::epaint::Mesh::default();
        let between = line
            .iter()
            .map(|at| (at.x, at.y.min(middle), at.y.max(middle)));
        crate::visualiser::plot::ribbon(&mut mesh, between, accent.gamma_multiply(0.12));
        well.add(egui::Shape::mesh(mesh));
    } else {
        plot::area(&well, &line, middle, accent.gamma_multiply(0.12));
    }
    plot::fine_line(&well, line, Stroke::new(1.8, accent));
    if let Some(now) = look.now {
        well.circle_filled(inner.to(now.x, now.y), 3.2, theme::text());
    }
    plot::rim(&well, rect);
    if desk.dim {
        return None;
    }
    if look.steps {
        return paint(ui, &resp, id, inner, look);
    }
    let taken = match look.open {
        true => handles(desk, ui, &well, inner, look),
        false => None,
    };
    if taken.is_some() {
        return taken;
    }
    if resp.twice() {
        let at = resp.interact_pointer_pos()?;
        let (x, y) = inner.from(at);
        let mut new = look.drawn.clone();
        if new.points.len() < POINTS {
            let x = snapped(x, look.grid).clamp(0.001, 0.999);
            new.points.push(Point::new(x, y));
            new.mend();
        }
        return Some(Edit::Once(new));
    }
    resp.on_hover_text("Double-click for a point, and on a point to take it away");
    None
}

fn line(place: Place, d: &Drawn) -> Vec<Pos2> {
    const BETWEEN: usize = 12;
    let mut out = Vec::with_capacity(d.points.len() * BETWEEN);
    for two in d.points.windows(2) {
        let [a, b] = [two[0], two[1]];
        out.push(place.to(a.x, a.y));
        if a.step {
            out.push(place.to(b.x, a.y));
        } else if a.bend != 0.0 {
            for k in 1..BETWEEN {
                let x = a.x + (b.x - a.x) * k as f32 / BETWEEN as f32;
                out.push(place.to(x, d.at(x)));
            }
        }
        out.push(place.to(b.x, b.y));
    }
    out
}

/// The points, and the rings between them.
fn handles(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    well: &egui::Painter,
    place: Place,
    look: &Look<'_>,
) -> Option<Edit> {
    let all = &look.drawn.points;
    let mut out = None;
    // Under the points, so that where both are the point is taken.
    for k in 0..all.len() - 1 {
        let (a, b) = (all[k], all[k + 1]);
        if place.to(b.x, 0.0).x - place.to(a.x, 0.0).x < 22.0 {
            continue;
        }
        let x = 0.5 * (a.x + b.x);
        let at = place.to(x, look.drawn.at(x));
        let id = desk.id_of(("bend", look.name, k));
        let reach = Rect::from_center_size(at, vec2(16.0, 16.0));
        let resp = ui.interact(reach, id, Sense::click_and_drag());
        a11y::button(&resp, format!("{} bend {}", look.name, k + 1));
        let lit = resp.hovered() || resp.dragged();
        let ink = desk.accent.gamma_multiply(if lit { 1.0 } else { 0.6 });
        well.circle(at, 3.0, super::super::well(), Stroke::new(1.2, ink));
        if resp.twice() {
            let mut new = look.drawn.clone();
            new.points[k].step = !a.step;
            new.points[k].bend = 0.0;
            out = Some(Edit::Once(new));
        } else if resp.dragged() && !a.step {
            let mut new = look.drawn.clone();
            let up = if b.y >= a.y { 1.0 } else { -1.0 };
            let by = -resp.drag_delta().y / place.0.height().max(1.0) * 2.0 * up;
            new.points[k].bend = (a.bend + by).clamp(-1.0, 1.0);
            out = Some(Edit::Stroke(resp.clone(), id, new));
        } else if resp.drag_stopped() {
            crate::intent::end_drag(ui, id);
        }
        resp.on_hover_cursor(CursorIcon::ResizeVertical)
            .on_hover_text("Drag it to bend the line; double-click for a step");
    }
    let last = all.len() - 1;
    for (k, p) in all.iter().enumerate() {
        let id = desk.id_of(("point", look.name, k));
        let name = format!("{} point {}", look.name, k + 1);
        let (resp, to) = desk.handle(ui, well, &name, place.to(p.x, p.y), id);
        if resp.twice() && k > 0 && k < last {
            let mut new = look.drawn.clone();
            new.points.remove(k);
            crate::intent::end_drag(ui, id);
            return Some(Edit::Once(new));
        }
        if let Some(to) = to {
            let (x, y) = place.from(to);
            let mut new = look.drawn.clone();
            // Between its neighbours, so that it stays the one that is held.
            let low = if k == 0 { 0.0 } else { all[k - 1].x };
            let high = if k == last { 1.0 } else { all[k + 1].x };
            let x = snapped(x, look.grid).clamp(low, high);
            let x = if k == 0 {
                0.0
            } else if k == last {
                1.0
            } else {
                x
            };
            (new.points[k].x, new.points[k].y) = (x, y);
            out = Some(Edit::Stroke(resp, id, new));
        }
    }
    out
}

/// Draw in steps: each part of the grid the pointer goes over is as high as the
/// pointer is.
fn paint(ui: &Ui, resp: &Response, id: egui::Id, place: Place, look: &Look<'_>) -> Option<Edit> {
    if resp.drag_stopped() {
        crate::intent::end_drag(ui, id);
    }
    let at = resp.interact_pointer_pos()?;
    let clicked = resp.clicked();
    if !resp.dragged() && !clicked {
        return None;
    }
    let n = if look.grid == 0 { 16 } else { look.grid };
    let level = |k: usize| look.drawn.at((k as f32 + 0.5) / n as f32);
    let mut all: Vec<f32> = (0..n).map(level).collect();
    let (x, y) = place.from(at);
    let to = ((x * n as f32) as usize).min(n - 1);
    let (was, _) = place.from(at - resp.drag_delta());
    let was = ((was * n as f32) as usize).min(n - 1);
    for level in &mut all[to.min(was)..=to.max(was)] {
        *level = y;
    }
    let new = stepped(&all);
    Some(match clicked {
        true => Edit::Once(new),
        false => Edit::Stroke(resp.clone(), id, new),
    })
}

/// A row of steps.
fn stepped(all: &[f32]) -> Drawn {
    let n = all.len() as f32;
    let each = all.iter().enumerate();
    let mut points: Vec<Point> = each.map(|(k, y)| Point::stay(k as f32 / n, *y)).collect();
    points.push(Point::new(1.0, all[all.len() - 1]));
    Drawn::of(&points)
}

/// The wave an LFO has anyway, drawn: to look at, and to go on from.
pub fn like(wave: Wave, drawn: &Drawn) -> Drawn {
    let p = Point::new;
    let b = Point::bent;
    let chance = |k: usize| {
        let x = (k as f32 * 78.233 + 12.9898).sin() * 43_758.547;
        x - x.floor()
    };
    match wave {
        Wave::Drawn => drawn.clone(),
        Wave::Sine => Drawn::of(&[
            b(0.0, 0.5, 0.32),
            b(0.25, 1.0, -0.32),
            b(0.5, 0.5, 0.32),
            b(0.75, 0.0, -0.32),
            p(1.0, 0.5),
        ]),
        Wave::Triangle => Drawn::of(&[p(0.0, 0.5), p(0.25, 1.0), p(0.75, 0.0), p(1.0, 0.5)]),
        Wave::Rise => Drawn::of(&[p(0.0, 0.0), p(1.0, 1.0)]),
        Wave::Fall => Drawn::of(&[p(0.0, 1.0), p(1.0, 0.0)]),
        Wave::Square => Drawn::of(&[Point::stay(0.0, 1.0), Point::stay(0.5, 0.0), p(1.0, 0.0)]),
        Wave::Chance => stepped(&(0..8).map(chance).collect::<Vec<_>>()),
        Wave::Wander => {
            let each = (0..=8).map(|k| p(k as f32 / 8.0, chance(k)));
            Drawn::of(&each.collect::<Vec<_>>())
        }
    }
}
