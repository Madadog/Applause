//! **The whole part in a strip** under the notes: the clips the roll has open
//! with every note in them, the playhead, and a window over what is on screen.
//!
//! It is the roll's scrollbar in time, and is used as the song's strip under the
//! arrangement is: the window drags, its two ends drag to zoom, a press anywhere
//! else brings the roll there, and two fit the clips. It goes from a bar before
//! the first of them to a bar after the last, or as far as is on screen.
//!
//! The notes are one mesh of as many cells as there is room for, whatever number
//! of notes there is.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use egui::{pos2, vec2, CursorIcon, Mesh, Rect, Sense, Shape, Stroke, Ui};

use applause_time::{MusicalTime, PPQN};

use super::{scroll_id, Part, Roll};
use crate::clicks::Twice as _;
use crate::theme;
use crate::view::{MAX_PX_PER_BEAT, MIN_PX_PER_BEAT};

/// How tall the strip is, and in a roll too low to spare that.
pub const PART_H: f32 = 20.0;
const LOW_H: f32 = super::SCROLL_W;
/// The least height of a roll that can spare it.
const MIN_ROLL_H: f32 = 260.0;
/// How close to an end of the window takes hold of it.
const GRIP: f32 = 5.0;
const LEAST_W: f32 = 10.0;
/// How large a cell of the picture of the notes is.
const CELL: egui::Vec2 = vec2(1.5, 1.5);

/// How tall the strip is under a roll `h` tall.
pub fn height(h: f32) -> f32 {
    if h >= MIN_ROLL_H { PART_H } else { LOW_H }
}

/// The part of the window being dragged, and the extent as it was taken hold
/// of: the strip does not shrink under the hand.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Grab {
    what: What,
    extent: (f64, f64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    /// The whole of it, held this far from its start.
    Body(f64),
    Left,
    Right,
}

/// Where things are along the strip, in [`View::place`](crate::view::View::place)s.
#[derive(Clone, Copy)]
struct Along {
    bar: Rect,
    from: f64,
    to: f64,
}

impl Along {
    fn x(&self, place: f64) -> f32 {
        let part = (place - self.from) / (self.to - self.from).max(1.0);
        self.bar.min.x + part as f32 * self.bar.width()
    }

    fn place(&self, x: f32) -> f64 {
        let part = f64::from((x - self.bar.min.x) / self.bar.width().max(1.0));
        self.from + part.clamp(0.0, 1.0) * (self.to - self.from)
    }
}

impl Roll<'_> {
    fn along(&self, ui: &Ui, bar: Rect, width: f32, parts: &[Part]) -> Along {
        let key = scroll_id(self.key(), "time").with("grab");
        let held: Option<Grab> = ui.data(|d| d.get_temp(key));
        let first = parts.iter().map(|p| p.start).min().unwrap_or_default();
        let last = parts.iter().map(Part::end).max().unwrap_or_default();
        let tempo = &self.doc.tempo;
        let first = (first - tempo.ticks_per_bar(first)).max(MusicalTime::ZERO);
        let last = last + tempo.ticks_per_bar(last);
        let vis = self.view.visible(width);
        let (from, to) = match held {
            Some(g) => g.extent,
            None => (self.view.place(first.min(vis.start)), self.view.place(last.max(vis.end))),
        };
        Along { bar, from, to }
    }

    /// The window over what is on screen.
    fn part_window(&self, along: Along, width: f32) -> Rect {
        let vis = self.view.visible(width);
        let (a, b) = (along.x(self.view.place(vis.start)), along.x(self.view.place(vis.end)));
        let a = a.clamp(along.bar.min.x, along.bar.max.x - LEAST_W);
        Rect::from_x_y_ranges(a..=b.min(along.bar.max.x).max(a + LEAST_W), along.bar.y_range())
    }

    /// Take a drag or a press on the strip, before anything is drawn. It moves
    /// the shared [`View`](crate::view::View): the arrangement above a split roll
    /// goes along.
    pub(super) fn scroll_part(&mut self, ui: &Ui, bar: Rect, width: f32, parts: &[Part]) {
        let id = scroll_id(self.key(), "time");
        let key = id.with("grab");
        let resp = ui.interact(bar, id, Sense::click_and_drag());
        crate::a11y::button(&resp, "Overview of the Part");
        if !resp.dragged() {
            ui.data_mut(|d| d.remove::<Grab>(key));
        }
        let along = self.along(ui, bar, width, parts);
        let window = self.part_window(along, width);
        let end_at = |x: f32| match () {
            _ if (x - window.min.x).abs() <= GRIP => Some(What::Left),
            _ if (x - window.max.x).abs() <= GRIP => Some(What::Right),
            _ => None,
        };
        if let Some(x) = resp.hover_pos().map(|p| p.x).filter(|_| !resp.dragged()) {
            ui.ctx().set_cursor_icon(match end_at(x) {
                Some(_) => CursorIcon::ResizeHorizontal,
                None if window.x_range().contains(x) => CursorIcon::Grab,
                None => CursorIcon::PointingHand,
            });
        }
        if resp.twice() {
            let first = parts.iter().map(|p| p.start).min().unwrap_or_default();
            let last = parts.iter().map(Part::end).max().unwrap_or_default();
            self.fit_time(first, last - first, width);
            return;
        }
        let vis = self.view.visible(width);
        let (start, end) = (self.view.place(vis.start), self.view.place(vis.end));
        let half = (end - start) * 0.5;
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let x = ui.input(|i| i.pointer.press_origin()).map_or(bar.min.x, |p| p.x);
            let what = end_at(x).unwrap_or(match window.x_range().contains(x) {
                true => What::Body(along.place(x) - start),
                // Anywhere else brings the window there and takes hold of it.
                false => What::Body(half),
            });
            let extent = (along.from, along.to);
            ui.data_mut(|d| d.insert_temp(key, Grab { what, extent }));
        }
        let Some(p) = resp.interact_pointer_pos() else {
            return;
        };
        let at = along.place(p.x);
        if resp.clicked() && !window.x_range().contains(p.x) {
            self.begin_at(at - half);
        }
        if !resp.dragged_by(egui::PointerButton::Primary) {
            return;
        }
        match ui.data(|d| d.get_temp::<Grab>(key)).map(|g| g.what) {
            Some(What::Body(held)) => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                self.begin_at(at - held);
            }
            Some(What::Left) => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                self.zoom_to(end - at, width);
                let now = self.view.visible(width);
                self.begin_at(end - (self.view.place(now.end) - self.view.place(now.start)));
            }
            Some(What::Right) => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                self.zoom_to(at - start, width);
            }
            None => {}
        }
    }

    fn begin_at(&mut self, place: f64) {
        let tick = self.view.at_place(place).round() as i64;
        self.view.origin = MusicalTime(tick.max(0));
    }

    /// Zoom so that this much of the song fills the canvas.
    fn zoom_to(&mut self, places: f64, width: f32) {
        let beats = places.max(1.0) / PPQN as f64;
        let wide = (f64::from(width) / beats) as f32;
        self.view.px_per_beat = wide.clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
    }

    pub(super) fn paint_part(&self, ui: &Ui, bar: Rect, width: f32, parts: &[Part]) {
        let along = self.along(ui, bar, width, parts);
        let p = ui.painter_at(bar);
        p.rect_filled(bar, 0.0, theme::void());
        let x = |t: MusicalTime| along.x(self.view.place(t));
        if let Some((from, to)) = self.doc.loop_region {
            let r = Rect::from_x_y_ranges(x(from)..=x(to), bar.y_range()).intersect(bar);
            if r.is_positive() {
                p.rect_filled(r, 0.0, theme::loop_region());
            }
        }
        for part in parts {
            let r = Rect::from_x_y_ranges(x(part.start)..=x(part.end()), bar.shrink(1.0).y_range());
            p.rect_filled(r.intersect(bar), 1.0, theme::row_focus());
        }
        p.add(Shape::Mesh(self.part_notes(ui, along, parts)));
        let window = self.part_window(along, width);
        let veil = theme::void().gamma_multiply(0.45);
        p.rect_filled(bar.with_max_x(window.min.x), 0.0, veil);
        p.rect_filled(bar.with_min_x(window.max.x), 0.0, veil);
        let id = scroll_id(self.key(), "time");
        let live = ui.ctx().read_response(id).is_some_and(|r| r.hovered() || r.dragged());
        let ink = if live { theme::text() } else { theme::text_dim() };
        p.rect_stroke(window.shrink(0.5), 2.0, Stroke::new(1.0, ink), egui::StrokeKind::Inside);
        let at = x(self.transient.playhead).round();
        if bar.x_range().contains(at) {
            p.line_segment([pos2(at, bar.min.y), pos2(at, bar.max.y)], Stroke::new(1.0, theme::playhead()));
        }
    }

    /// The notes, by cells: a cell is lit where there is a note, brighter where
    /// one is selected.
    ///
    /// Kept until the notes, the selection or the strip change: scrolling along
    /// ten thousand notes costs none of them.
    fn part_notes(&self, ui: &Ui, along: Along, parts: &[Part]) -> Arc<Mesh> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let r = along.bar;
        let shape = [r.min.x, r.min.y, r.width(), r.height()].map(f32::to_bits);
        (self.more.revision, along.from.to_bits(), along.to.to_bits(), shape).hash(&mut h);
        [theme::note(), theme::selected()].hash(&mut h);
        for p in parts {
            let held = self.sel.notes(p.clip);
            let held = held.map(|s| (s.len(), s.lead().map(|id| id.get())));
            (p.clip, p.start, p.len, p.notes.len(), held).hash(&mut h);
        }
        let (stamp, id) = (h.finish(), crate::pane::id(("roll-overview", self.key())));
        let kept: Option<(u64, Arc<Mesh>)> = ui.data(|d| d.get_temp(id));
        if let Some((_, mesh)) = kept.filter(|(was, _)| *was == stamp) {
            return mesh;
        }
        let mesh = Arc::new(self.draw_part(along, parts));
        ui.data_mut(|d| d.insert_temp(id, (stamp, mesh.clone())));
        mesh
    }

    fn draw_part(&self, along: Along, parts: &[Part]) -> Mesh {
        let area = along.bar.shrink2(vec2(0.0, 2.0));
        let across = (area.width() / CELL.x).ceil().max(1.0) as usize;
        let down = (area.height() / CELL.y).floor().max(1.0) as usize;
        let notes = || parts.iter().flat_map(|p| p.notes.iter());
        let lo = notes().map(|n| n.pitch).min().unwrap_or(0);
        let hi = notes().map(|n| n.pitch).max().unwrap_or(0);
        // A part of a few pitches is in the middle.
        let range = f32::from(hi - lo);
        let span = range.max(11.0);
        let top = f32::from(hi) + (span - range) * 0.5;
        let mut cells = vec![0u8; across * down];
        for part in parts {
            let held = self.sel.notes(part.clip);
            for n in part.notes.iter() {
                let start = part.start + n.start;
                let a = (along.x(self.view.place(start)) - area.min.x) / CELL.x;
                let b = (along.x(self.view.place(start + n.len)) - area.min.x) / CELL.x;
                if b < 0.0 || a >= across as f32 {
                    continue;
                }
                let row = ((top - f32::from(n.pitch)) / span * (down - 1) as f32).round() as usize;
                let a = a.max(0.0) as usize;
                let b = (b.ceil() as usize).clamp(a + 1, across.max(a + 1));
                let lit = if held.is_some_and(|h| h.contains(n.id)) { 2 } else { 1 };
                let from = row.min(down - 1) * across;
                for cell in &mut cells[from + a..from + b.min(across)] {
                    *cell = lit.max(*cell);
                }
            }
        }
        let inks = [theme::note().gamma_multiply(0.8), theme::selected()];
        let mut mesh = Mesh::default();
        for (row, line) in cells.chunks(across).enumerate() {
            let y = area.min.y + row as f32 * CELL.y;
            let mut at = 0;
            for run in line.chunk_by(|a, b| a == b) {
                let x = area.min.x + at as f32 * CELL.x;
                at += run.len();
                if run[0] > 0 {
                    let wide = run.len() as f32 * CELL.x;
                    let r = Rect::from_min_size(pos2(x, y), vec2(wide, CELL.y));
                    mesh.add_colored_rect(r, inks[usize::from(run[0]) - 1]);
                }
            }
        }
        mesh
    }
}
