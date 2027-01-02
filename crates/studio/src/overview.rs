//! **The whole song in a strip** under the arrangement: every clip on every
//! track, the loop, the markers and the playhead, and a window over the part
//! that is on screen.
//!
//! It is the arrangement's scrollbar as well. The window drags, its two ends
//! drag to zoom, and a press anywhere else brings the arrangement there.
//!
//! The clips are one mesh, built when the song changes or the strip does and
//! not once a frame: this is the one place that draws the project and not the
//! part of it on screen.
//!
//! It is even in what the arrangement is even in, beats or seconds: everything
//! here is measured in [`View::place`]s, a whole number of them.

use std::sync::Arc;

use egui::{pos2, vec2, Color32, CursorIcon, Mesh, Rect, Sense, Shape, Stroke, Ui};

use applause_model::document::Document;
use applause_time::{MusicalTime, PPQN};

use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::theme;
use crate::view::{View, MAX_PX_PER_BEAT, MIN_PX_PER_BEAT};

/// How tall the strip is, in points.
pub const OVERVIEW_H: f32 = 30.0;
/// How close to one end of the window takes hold of it.
const GRIP: f32 = 5.0;
/// The narrowest the window is drawn, however short the part on screen.
const LEAST_W: f32 = 10.0;

pub struct Overview<'a> {
    pub doc: &'a Document,
    pub view: &'a mut View,
    pub playhead: MusicalTime,
    /// How wide the arrangement's canvas is, which the window stands for.
    pub width: f32,
    /// Changes whenever the document does.
    pub version: (u64, u64),
}

/// How large the buttons beside the strip are.
const BUTTON: egui::Vec2 = vec2(20.0, 18.0);

/// What the strip is, before it, and the buttons that zoom the timeline: out,
/// in, and out to the whole song.
pub fn buttons(ui: &Ui, gutter: Rect) -> Vec<Intent> {
    let mut out = Vec::new();
    let mut right = gutter.max.x - 8.0;
    for (name, verb, tip) in [
        ("Fit", "view.zoom-fit", "Zoom to the whole song"),
        ("+", "view.zoom-in", "Zoom in"),
        ("-", "view.zoom-out", "Zoom out"),
    ] {
        let w = if name == "Fit" { 28.0 } else { BUTTON.x };
        let r = Rect::from_center_size(pos2(right - w / 2.0, gutter.center().y), vec2(w, BUTTON.y));
        right = r.min.x - 2.0;
        let resp = ui.interact(r, crate::pane::id(("song-zoom", verb)), Sense::click());
        crate::a11y::button(&resp, tip);
        let look = ui.style().interact(&resp);
        let (fill, ink) = (look.weak_bg_fill, look.text_color());
        let p = ui.painter();
        p.rect_filled(r, 2.0, fill);
        // The signs are drawn, so that they are the same size and in the middle.
        let (c, line) = (r.center(), Stroke::new(1.5, ink));
        match name {
            "Fit" => {
                let font = egui::FontId::proportional(10.0);
                p.text(c, egui::Align2::CENTER_CENTER, name, font, ink);
            }
            _ => {
                p.hline(c.x - 4.0..=c.x + 4.0, c.y, line);
                if name == "+" {
                    p.vline(c.x, c.y - 4.0..=c.y + 4.0, line);
                }
            }
        }
        if resp.on_hover_text(tip).clicked() {
            out.push(Intent::act(verb));
        }
    }
    ui.painter().text(
        pos2(right - 6.0, gutter.center().y),
        egui::Align2::RIGHT_CENTER,
        "Song",
        egui::FontId::proportional(10.0),
        theme::text_dim(),
    );
    out
}

/// The part of the window being dragged.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    /// The whole of it, held this far from its start.
    Body(i64),
    Left,
    Right,
}

/// What the clips were last drawn as, and for what.
#[derive(Clone)]
struct Drawn {
    key: (u64, u64, [u32; 4], (i64, bool), Color32),
    mesh: Arc<Mesh>,
}

impl Overview<'_> {
    pub fn show(mut self, ui: &mut Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let resp = ui.interact(rect, strip_id(), Sense::click_and_drag());
        crate::a11y::button(&resp, "Song Overview");
        // Held while a drag is on, so that the song does not shrink under the
        // hand as the window comes back from past its end.
        let held = strip_id().with("total");
        let before: Option<i64> = ui.data(|d| d.get_temp(held)).filter(|_| resp.dragged());
        let vis = self.view.visible(self.width);
        let end = self.end(ui);
        let bar = self.doc.tempo.ticks_per_bar(end).0;
        let total = self.place(end + MusicalTime(bar)).max(self.place(vis.end));
        let total = total.max(before.unwrap_or(0));
        ui.data_mut(|d| d.insert_temp(held, total));
        self.drag(ui, &resp, rect, total);
        if resp.twice() {
            out.push(Intent::act("view.zoom-fit"));
        }
        resp.context_menu(|ui| {
            for (label, verb) in [
                ("Zoom to Fit Project", "view.zoom-fit"),
                ("Zoom to Selection", "view.zoom-selection"),
                ("Hide the Song Overview", "view.toggle-overview"),
            ] {
                if crate::offer::row(ui, label, verb) {
                    out.push(Intent::act(verb));
                }
            }
        });
        self.paint(ui, rect, total);
        out
    }

    fn place(&self, at: MusicalTime) -> i64 {
        self.view.place(at).round() as i64
    }

    /// Have the arrangement begin at a place.
    fn begin_at(&mut self, place: i64) {
        let tick = self.view.at_place(place as f64).round() as i64;
        self.view.origin = MusicalTime(tick.max(0));
    }

    /// Where the last clip ends, or the last marker is, kept until the song changes.
    fn end(&self, ui: &Ui) -> MusicalTime {
        let id = strip_id().with(("end", self.version.0));
        type Known = ((u64, u64), MusicalTime);
        if let Some((_, end)) = ui
            .data(|d| d.get_temp::<Known>(id))
            .filter(|k| k.0 == self.version)
        {
            return end;
        }
        let of = |t: &applause_model::track::Track| {
            let midi = t.clips.iter().map(|c| c.start + c.len);
            midi.chain(t.audio_clips.iter().map(|c| c.start + c.len))
                .max()
        };
        let clips = self.doc.tracks.iter().filter_map(of);
        let marks = self.doc.markers.iter().map(|m| m.at);
        let end = clips.chain(marks).max().unwrap_or_default();
        ui.data_mut(|d| d.insert_temp::<Known>(id, (self.version, end)));
        end
    }

    /// The window over what is on screen.
    fn window(&self, rect: Rect, total: i64) -> Rect {
        let vis = self.view.visible(self.width);
        let x = |t: i64| rect.min.x + (t as f64 / total as f64) as f32 * rect.width();
        let (a, b) = (x(self.place(vis.start)), x(self.place(vis.end)));
        let b = b.min(rect.max.x);
        let a = a.min(rect.max.x - LEAST_W);
        Rect::from_x_y_ranges(a..=b.max(a + LEAST_W), rect.y_range())
    }

    fn drag(&mut self, ui: &Ui, resp: &egui::Response, rect: Rect, total: i64) {
        let window = self.window(rect, total);
        let place = |x: f32| {
            let part = f64::from((x - rect.min.x) / rect.width().max(1.0));
            (part.clamp(0.0, 1.0) * total as f64) as i64
        };
        let end_at = |x: f32| match () {
            _ if (x - window.min.x).abs() <= GRIP => Some(Grab::Left),
            _ if (x - window.max.x).abs() <= GRIP => Some(Grab::Right),
            _ => None,
        };
        let hover = resp.hover_pos().map(|p| p.x);
        if let Some(x) = hover.filter(|_| !resp.dragged()) {
            let icon = match end_at(x) {
                Some(_) => CursorIcon::ResizeHorizontal,
                None if window.x_range().contains(x) => CursorIcon::Grab,
                None => CursorIcon::PointingHand,
            };
            ui.ctx().set_cursor_icon(icon);
            let cuts = [
                window.min.x - GRIP,
                window.min.x + GRIP,
                window.max.x - GRIP,
                window.max.x + GRIP,
            ];
            if let Some(calm) = crate::calm::between(rect, x, cuts) {
                crate::calm::here(ui, calm);
            }
        }
        let vis = self.view.visible(self.width);
        let (start, end) = (self.place(vis.start), self.place(vis.end));
        let half = (end - start) / 2;
        let key = strip_id().with("grab");
        if resp.drag_started_by(egui::PointerButton::Primary) {
            let x = ui
                .input(|i| i.pointer.press_origin())
                .map_or(rect.min.x, |p| p.x);
            let grab = end_at(x).unwrap_or(match window.x_range().contains(x) {
                true => Grab::Body(place(x) - start),
                // Anywhere else brings the window there and takes hold of it.
                false => Grab::Body(half),
            });
            ui.data_mut(|d| d.insert_temp(key, grab));
        }
        let Some(p) = resp.interact_pointer_pos() else {
            return;
        };
        if resp.clicked() && !window.x_range().contains(p.x) {
            self.begin_at(place(p.x) - half);
        }
        if !resp.dragged_by(egui::PointerButton::Primary) {
            return;
        }
        match ui.data(|d| d.get_temp::<Grab>(key)) {
            Some(Grab::Body(held)) => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                self.begin_at(place(p.x) - held);
            }
            Some(Grab::Left) => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                self.zoom_to(end - place(p.x));
                let span = self.view.visible(self.width);
                let wide = self.place(span.end) - self.place(span.start);
                self.begin_at(end - wide);
            }
            Some(Grab::Right) => {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                self.zoom_to(place(p.x) - start);
            }
            None => {}
        }
    }

    /// Zoom so that this much of the song fills the canvas.
    fn zoom_to(&mut self, places: i64) {
        let beats = places.max(1) as f64 / PPQN as f64;
        let wide = (f64::from(self.width) / beats) as f32;
        self.view.px_per_beat = wide.clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
    }

    fn paint(&self, ui: &Ui, rect: Rect, total: i64) {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::row());
        let x =
            |t: MusicalTime| rect.min.x + (self.view.place(t) / total as f64) as f32 * rect.width();
        if let Some((from, to)) = self.doc.loop_region {
            let r = Rect::from_x_y_ranges(x(from)..=x(to), rect.y_range());
            p.rect_filled(r, 0.0, theme::loop_region());
        }
        p.add(Shape::Mesh(self.clips(ui, rect, total)));
        // What is off the screen is a little back.
        let window = self.window(rect, total);
        let veil = theme::void().gamma_multiply(0.45);
        p.rect_filled(rect.with_max_x(window.min.x), 0.0, veil);
        p.rect_filled(rect.with_min_x(window.max.x), 0.0, veil);
        for m in &self.doc.markers {
            let line = Stroke::new(1.0, theme::marker());
            p.line_segment(
                [pos2(x(m.at), rect.min.y), pos2(x(m.at), rect.min.y + 6.0)],
                line,
            );
        }
        let live = (ui.ctx().read_response(strip_id())).is_some_and(|r| r.hovered() || r.dragged());
        let ink = match live {
            true => theme::text(),
            false => theme::text_dim(),
        };
        p.rect_stroke(
            window.shrink(0.5),
            2.0,
            Stroke::new(1.0, ink),
            egui::StrokeKind::Inside,
        );
        let at = x(self.playhead).round();
        p.line_segment(
            [pos2(at, rect.min.y), pos2(at, rect.max.y)],
            Stroke::new(1.0, theme::playhead()),
        );
    }

    fn clips(&self, ui: &Ui, rect: Rect, total: i64) -> Arc<Mesh> {
        let id = strip_id().with(("clips", self.version.0));
        let bits = [rect.min.x, rect.min.y, rect.max.x, rect.max.y].map(f32::to_bits);
        let key = (
            self.version.0,
            self.version.1,
            bits,
            (total, self.view.clock.is_some()),
            theme::clip_midi(),
        );
        if let Some(d) = ui
            .data(|d| d.get_temp::<Drawn>(id))
            .filter(|d| d.key == key)
        {
            return d.mesh;
        }
        let mut mesh = Mesh::default();
        let area = rect.shrink2(vec2(0.0, 3.0));
        let tall = area.height() / self.doc.tracks.len().max(1) as f32;
        let gap = if tall >= 3.0 { 1.0 } else { 0.0 };
        let scale = f64::from(rect.width()) / total as f64;
        let mut one = |row: usize, start: MusicalTime, len: MusicalTime, ink: Color32| {
            let y = area.min.y + row as f32 * tall;
            let (start, end) = (self.view.place(start), self.view.place(start + len));
            let at = rect.min.x + (start * scale) as f32;
            // A line for the shortest, and a seam between the rest.
            let wide = (((end - start) * scale) as f32 - 0.5).max(1.0);
            mesh.add_colored_rect(
                Rect::from_min_size(pos2(at, y), vec2(wide, (tall - gap).max(1.0))),
                ink,
            );
        };
        for (row, t) in self.doc.tracks.iter().enumerate() {
            for c in &t.clips {
                one(
                    row,
                    c.start,
                    c.len,
                    theme::clip_body(t.colour, false, c.muted),
                );
            }
            for c in &t.audio_clips {
                one(
                    row,
                    c.start,
                    c.len,
                    theme::clip_body(t.colour, true, c.muted),
                );
            }
        }
        let mesh = Arc::new(mesh);
        let drawn = Drawn {
            key,
            mesh: mesh.clone(),
        };
        ui.data_mut(|d| d.insert_temp(id, drawn));
        mesh
    }
}

/// The strip's widget id, by pane, so that a test can find it.
pub fn strip_id() -> egui::Id {
    crate::pane::id("song-overview")
}
