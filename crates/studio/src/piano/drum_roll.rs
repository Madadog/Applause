//! **The drum roll** — the piano roll of a track that is drums: a lane to each
//! drum, by name, and a hit drawn where it starts.
//!
//! It is the same roll. The time axis, the ruler, the lane underneath, the
//! tools and the notes are the piano roll's, and this is only what differs: the
//! rows, how a hit looks, and gestures that are about steps rather than
//! lengths.
//!
//! # One grid for a kit, however it is stored
//!
//! What is drawn is a [`Kit`]: every track that is part of it, one after the
//! other. A hit knows its track and clip, and so does a lane, so a hit can be
//! put on, or carried to, any lane whichever track that is on. Where the track
//! has no clip there yet, [`ops::drums::Room`] makes one.
//!
//! # Hits are blocks that begin where the hit does
//!
//! Not diamonds centred on it, which is how drum notation has them: half of one
//! on the first beat of a clip would be outside it, and a press between two
//! would be as near one as the other. How hard a hit is, is how tall and how
//! bright it is. How long, which most kits ignore, is a thin tail, drawn when
//! it is longer than a beat or when Lengths is on.
//!
//! # The pencil is a step button
//!
//! A click fills a step and a click on a full one empties it; a drag fills
//! every step it passes, on the lane it began on. The repeat tool is the same
//! following the pointer from lane to lane. The right button erases, as in the
//! piano roll.

use std::borrow::Cow;

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Mesh, Pos2, Rect, Response, Sense, Stroke, Ui,
};

use applause_edit::action::{Edit, Value};
use applause_edit::actions::drums::lane_ref;
use applause_edit::drums::{Kit, Lane};
use applause_edit::focus::{Focus, PianoTarget};
use applause_edit::{ops, GridOf};
use applause_edit::ops::drums::{Carried, Room};
use applause_model::document::Command;
use applause_model::drums::{map, MapRef};
use applause_model::ids::{ClipId, NoteId, TrackId};
use applause_model::note::{Note, NoteCommand};
use applause_model::plugin::PluginRef;
use applause_model::track::TrackKind;
use applause_time::MusicalTime;

use super::{
    chip, chip_at, draw_len, each, hint, part_at, path, scroll_id, tool_icon, tool_id, zoom_id,
    LaneShows, Part, Roll, Stroke2, DEFAULT_VELOCITY,
    RULER_H, SCROLL_W, ZOOM_STEP,
};
use crate::clicks::Twice as _;
use crate::grid;
use crate::grids::{spot, Spot};
use crate::hold::{self, COPY, FREE};
use crate::intent::Intent;
use crate::settings::Tool;
use crate::theme;

/// The column of lane names, at the right of the gutter.
const NAMES_W: f32 = 112.0;
/// The row over a track's lanes that says which track, in a kit of several.
const HEAD_H: f32 = 14.0;
/// How tall a lane may be, and how tall one is made when it is framed.
const ROW: (f32, f32) = (10.0, 64.0);
const ROW_FITS: (f32, f32) = (16.0, 28.0);
/// A hit this long shows its length without being asked.
const LONG: MusicalTime = MusicalTime::BEAT;
/// How near a tail's end takes hold of it.
const END_W: f32 = 5.0;

/// Which lanes are drawn.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Shown {
    /// The map's, and any other note there is.
    #[default]
    Map,
    /// Only those with a hit on them.
    Used,
    /// Every note there is, of the track being edited.
    All,
}

/// How a drum roll looks, kept beside the piano roll's keyboard in a
/// [`RollState`](super::RollState).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Looks {
    /// How far down it is scrolled, in points.
    pub y: f32,
    /// A lane's height. Zero is as tall as fits, whatever the pane's height is
    /// now, until somebody says.
    pub row: f32,
    /// What that came to, for zooming to start from.
    fitted: f32,
    pub shown: Shown,
    /// Draw how long every hit is, and let its end be dragged.
    pub lengths: bool,
    /// The lane last pressed, which the velocity lane is about. `None` is all
    /// of them.
    pub lane: Option<(TrackId, u8)>,
}

/// One row of the grid: a lane, or (with `lane` `None`) the name of the track
/// the ones under it are on.
struct Row<'k> {
    /// From the top of the first row.
    y: f32,
    h: f32,
    track: TrackId,
    lane: Option<Cow<'k, Lane>>,
}

/// The rows, and where they are.
struct Grid<'k> {
    rows: Vec<Row<'k>>,
    /// Screen position of `y == 0`.
    top: f32,
    /// For each track, which row each note is on.
    index: Vec<(TrackId, [u16; 128])>,
}

const NO_ROW: u16 = u16::MAX;

impl<'k> Grid<'k> {
    fn new(kit: &'k Kit, shown: Shown, editing: TrackId, row: f32) -> Self {
        let mut rows = Vec::new();
        let mut index = Vec::new();
        let mut y = 0.0;
        for part in &kit.parts {
            let own = kit.lanes.iter().filter(|l| l.track == part.track);
            let mut lanes: Vec<Cow<Lane>> = own
                .filter(|l| l.shows(shown == Shown::Used))
                .map(Cow::Borrowed)
                .collect();
            if shown == Shown::All && part.track == editing {
                for note in (0..128)
                    .rev()
                    .filter(|n| kit.lane(part.track, *n).is_none())
                {
                    lanes.push(Cow::Owned(Lane {
                        track: part.track,
                        note,
                        name: ops::notes::pitch_name(note),
                        piece: None,
                        alt: false,
                        hidden: false,
                        known: false,
                        hits: 0,
                    }));
                }
            }
            // A track that is one drum needs no second name.
            if kit.parts.len() > 1 && lanes.len() != 1 {
                rows.push(Row {
                    y,
                    h: HEAD_H.min(row),
                    track: part.track,
                    lane: None,
                });
                y += HEAD_H.min(row);
            }
            let mut at = [NO_ROW; 128];
            for lane in lanes {
                at[lane.note as usize & 127] = rows.len() as u16;
                rows.push(Row {
                    y,
                    h: row,
                    track: part.track,
                    lane: Some(lane),
                });
                y += row;
            }
            index.push((part.track, at));
        }
        Self {
            rows,
            top: 0.0,
            index,
        }
    }

    fn height(&self) -> f32 {
        self.rows.last().map_or(0.0, |r| r.y + r.h)
    }

    fn lanes(&self) -> usize {
        self.rows.iter().filter(|r| r.lane.is_some()).count()
    }

    fn row(&self, track: TrackId, note: u8) -> Option<usize> {
        let (_, at) = self.index.iter().find(|(t, _)| *t == track)?;
        Some(at[note as usize & 127])
            .filter(|r| *r != NO_ROW)
            .map(usize::from)
    }

    /// The row at a screen position.
    fn at(&self, y: f32) -> Option<usize> {
        let y = y - self.top;
        let i = self.rows.partition_point(|r| r.y + r.h <= y);
        (y >= 0.0 && i < self.rows.len()).then_some(i)
    }

    /// The lane at a screen position, if there is one right there.
    fn lane_at(&self, y: f32) -> Option<&Lane> {
        self.rows[self.at(y)?].lane.as_deref()
    }

    /// Which lane a drag at `y` is over, counted among the lanes alone: the
    /// nearest, since a drag may go past either end or over a track's name.
    fn nth_near(&self, y: f32) -> usize {
        let y = y - self.top;
        let lanes = self.rows.iter().filter(|r| r.lane.is_some());
        let above = lanes.take_while(|r| r.y + r.h <= y).count();
        above.min(self.lanes().saturating_sub(1))
    }

    fn nth(&self, n: usize) -> Option<&Lane> {
        self.rows.iter().filter_map(|r| r.lane.as_deref()).nth(n)
    }

    fn nth_of(&self, track: TrackId, note: u8) -> Option<usize> {
        let row = self.row(track, note)?;
        Some(self.rows[..row].iter().filter(|r| r.lane.is_some()).count())
    }

    fn span(&self, r: &Row) -> egui::Rangef {
        egui::Rangef::new(self.top + r.y, self.top + r.y + r.h)
    }
}

/// A gesture in flight, in temp memory.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
enum Hold {
    #[default]
    None,
    /// Carrying the selected hits, from the tick and lane first taken.
    Move {
        tick: MusicalTime,
        nth: usize,
        velocity: f32,
    },
    /// Dragging the ends of the selected hits.
    Stretch { tick: MusicalTime },
    /// Filling steps: on `lane`, or on whichever the pointer is over.
    Fill { lane: Option<(TrackId, u8)> },
    /// A rubber band, from a tick and a place down the rows.
    Band {
        tick: MusicalTime,
        y: f32,
        xor: bool,
    },
}

/// What the pointer is on.
#[derive(Clone, Copy)]
struct On<'p> {
    track: TrackId,
    clip: ClipId,
    note: &'p Note,
    at: MusicalTime,
    /// On the end of its tail.
    end: bool,
}

impl<'a> Roll<'a> {
    /// [`show_in`](Roll::show_in) for a kit.
    pub(super) fn show_drums(mut self, ui: &mut Ui, rect: Rect, kit: &'a Kit) -> Vec<Intent> {
        let mut out = Vec::new();
        let (parts, ghosts) = self.kit_parts(kit);
        let Some(last) = parts.iter().map(Part::end).max() else {
            hint(ui, rect, "no MIDI clip to edit");
            return out;
        };
        let first = parts.iter().map(|p| p.start).min().unwrap_or_default();

        let gutter_w = self.gutter.clamp(0.0, rect.width() * 0.5);
        // The strip along the top, as a piano roll has it.
        let strip_h =
            match self.more.strip && gutter_w > 0.0 && rect.height() >= super::strip::MIN_ROLL_H {
                true => super::STRIP_H,
                false => 0.0,
            };
        let whole = rect;
        let rect = Rect::from_min_max(pos2(rect.min.x, rect.min.y + strip_h), rect.max);
        self.more.foot = rect.max.y;
        // Alt lets a hit go free of the grid, as it does a note.
        self.more.free = ui.input(|i| i.modifiers.alt);
        self.snap.suspended = self.more.free;
        let lanes = self.lane_heights(rect.height());
        let lane_h: f32 = lanes.iter().sum();
        let (bar, ruler_h) = match gutter_w > 0.0 {
            true => (SCROLL_W, RULER_H),
            false => (0.0, 0.0),
        };
        let foot = if bar > 0.0 { super::overview::height(rect.height()) } else { 0.0 };
        let canvas = Rect::from_min_max(
            pos2(rect.min.x + gutter_w, rect.min.y + ruler_h),
            pos2(rect.max.x - bar, rect.max.y - lane_h - foot),
        );
        if canvas.width() < 8.0 || canvas.height() < 8.0 {
            return out;
        }
        spot(ui, GridOf::Notes, Spot::Canvas(canvas));

        let resp = ui.interact(
            canvas,
            ui.id().with(("drums", self.key())),
            Sense::click_and_drag(),
        );
        self.navigate_drums(ui, &resp, canvas, rect);
        let held: Hold = ui
            .data(|d| d.get_temp(self.hold_key(ui)))
            .unwrap_or_default();
        if held != Hold::None && resp.dragged_by(egui::PointerButton::Primary) {
            let was = self.view.clone();
            self.view.pan(crate::edge::push(ui, canvas).x);
            if *self.view != was {
                ui.ctx().request_repaint();
            }
        }
        let grid = self.grid(kit, canvas);
        let sides = Rect::from_min_max(canvas.right_top(), pos2(rect.max.x, canvas.max.y));
        let under =
            Rect::from_min_max(canvas.left_bottom(), pos2(canvas.max.x, canvas.max.y + foot));
        if bar > 0.0 {
            self.scroll_part(ui, under, canvas.width(), &parts);
        }

        let hold: Hold = ui
            .data(|d| d.get_temp(self.hold_key(ui)))
            .unwrap_or_default();
        self.paint_drums(ui, canvas, &grid, &parts, &ghosts, kit, hold, &resp);
        out.extend(self.drum_gestures(ui, &resp, canvas, &grid, &parts, &ghosts, kit, hold));
        self.hush(&mut out);
        out.extend(self.shaping(ui, canvas, &parts));
        if strip_h > 0.0 {
            let strip = Rect::from_min_max(whole.min, pos2(whole.max.x, rect.min.y));
            out.extend(self.switches(ui, strip, gutter_w, &parts));
        }

        if ruler_h > 0.0 {
            let ruler = Rect::from_min_max(
                pos2(canvas.min.x, rect.min.y),
                pos2(canvas.max.x, canvas.min.y),
            );
            let asked = self.ruler(ui, ruler, &one_each(&parts), &one_each(&ghosts), None);
            out.extend(asked.into_iter().map(|i| together(i, &parts)));
        }
        if !out.iter().any(|i| matches!(i, Intent::Audition(_))) {
            out.extend(self.shot(ui));
        }
        if lane_h > 0.0 {
            let lane = Rect::from_min_max(pos2(rect.min.x, canvas.max.y + foot), rect.max);
            let of = (rect, Some(kit));
            out.extend(self.lanes_under(ui, lane, &lanes, gutter_w, canvas, &parts, of));
        }
        if bar > 0.0 {
            self.paint_part(ui, under, canvas.width(), &parts);
            self.scroll_lanes(ui, sides, &grid);
        }
        match gutter_w > 0.0 {
            true => {
                let column = Rect::from_min_max(
                    pos2(rect.min.x, canvas.min.y),
                    pos2(canvas.min.x, canvas.max.y),
                );
                out.extend(self.names(ui, column, &grid, &parts, kit));
                let strip = Rect::from_min_max(
                    pos2(rect.min.x, rect.min.y),
                    pos2((column.max.x - NAMES_W).max(column.min.x), canvas.max.y),
                );
                out.extend(self.strip(ui, strip, canvas, kit, first..last));
            }
            false => self.names_inline(ui, canvas, &grid),
        }

        if self.has_focus() {
            ui.painter().rect_stroke(
                rect,
                0.0,
                Stroke::new(1.0, theme::selected()),
                egui::StrokeKind::Inside,
            );
        }
        out
    }

    /// The clips being edited and the kit's others, whichever track they are
    /// on.
    fn kit_parts(&self, kit: &Kit) -> (Vec<Part<'a>>, Vec<Part<'a>>) {
        let doc = self.doc;
        (kit.tracks().filter_map(|id| doc.track(id)))
            .flat_map(|t| t.clips.iter().map(|c| self.seen(Part::of(t.id, c))))
            .partition(|p| p.clip == self.target.clip || self.open.contains(&p.clip))
    }

    /// The rows for this frame, the first time framed and always scrolled
    /// somewhere there is something.
    fn grid<'k>(&mut self, kit: &'k Kit, canvas: Rect) -> Grid<'k> {
        let looks = &mut self.state.drums;
        let build = |row: f32| Grid::new(kit, looks.shown, self.target.track, row);
        let h = canvas.height();
        let mut row = looks.row;
        if row <= 0.0 {
            let probe = build(ROW_FITS.0);
            let heads = probe.rows.len() - probe.lanes();
            let room = h - heads as f32 * HEAD_H;
            row = (room / probe.lanes().max(1) as f32).clamp(ROW_FITS.0, ROW_FITS.1);
        }
        looks.fitted = row;
        let mut grid = Grid::new(kit, looks.shown, self.target.track, row);
        looks.y = looks.y.clamp(0.0, (grid.height() - h).max(0.0));
        grid.top = canvas.min.y - looks.y;
        grid
    }

    fn hold_key(&self, ui: &Ui) -> egui::Id {
        ui.id().with(("drum-hold", self.key()))
    }

    // -- getting about -----------------------------------------------------

    /// As the piano roll's wheel: plain scrolls the lanes, Shift the time,
    /// Ctrl zooms time and Alt the lanes.
    fn navigate_drums(&mut self, ui: &Ui, resp: &Response, canvas: Rect, rect: Rect) {
        // Over the names as well as over the hits.
        let names = Rect::from_min_max(rect.min, canvas.left_bottom());
        let over = resp.hovered() || (ui.rect_contains_pointer(names) && names.width() > 1.0);
        if !over && !resp.dragged() {
            return;
        }
        let (scroll, zoom, mods, pointer) = ui.input(|i| {
            let at = i.pointer.hover_pos();
            (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers, at)
        });
        let at = pointer.unwrap_or(canvas.center()) - canvas.min;
        let w = canvas.width();
        let factor = 1.0015f32.powf(scroll.y);
        match resp.hovered() {
            true if zoom != 1.0 => self.view.zoom_at(at.x, zoom, w),
            true if mods.command => self.view.zoom_at(at.x, factor, w),
            _ if mods.alt || mods.command => self.zoom_rows(at.y, factor),
            true if mods.shift => self.view.pan(-scroll.y - scroll.x),
            _ => {
                self.view.pan(-scroll.x);
                self.state.drums.y -= scroll.y;
            }
        }
        if resp.dragged_by(egui::PointerButton::Middle) {
            let d = resp.drag_delta();
            self.view.pan(-d.x);
            self.state.drums.y -= d.y;
        }
    }

    /// Taller or shorter lanes, the one `at` points down the canvas staying
    /// there.
    fn zoom_rows(&mut self, at: f32, by: f32) {
        let looks = &mut self.state.drums;
        let was = looks.fitted.max(ROW.0);
        looks.row = (was * by).clamp(ROW.0, ROW.1);
        looks.y = (looks.y + at) * looks.row / was - at;
        looks.fitted = looks.row;
    }

    fn scroll_lanes(&mut self, ui: &Ui, bar: Rect, grid: &Grid) {
        let (h, total) = (bar.height(), grid.height().max(bar.height()));
        let id = scroll_id(self.key(), "lanes");
        let resp = ui.interact(bar, id, Sense::click_and_drag());
        let looks = &mut self.state.drums;
        if resp.dragged() {
            looks.y += resp.drag_delta().y / h * total;
        } else if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
            looks.y = (p.y - bar.min.y) / h * total - h * 0.5;
        }
        looks.y = looks.y.clamp(0.0, total - h);
        let y_of = |y: f32| bar.min.y + y / total * h;
        let thumb = Rect::from_min_max(
            pos2(bar.min.x + 2.0, y_of(looks.y)),
            pos2(bar.max.x - 2.0, y_of(looks.y + h)),
        );
        super::paint_scrollbar(ui, bar, thumb, id);
    }

    // -- where things are ----------------------------------------------------

    /// How wide the block of a hit at `at` is, on rows this tall: never so wide
    /// that two on neighbouring steps touch.
    fn block_w(&self, row: f32, at: MusicalTime) -> f32 {
        let step = draw_len(self.snap).0 as f32 * self.view.px_per_tick_at(at) as f32;
        (row * 0.55).clamp(4.0, 13.0).min((step - 1.0).max(3.0))
    }

    fn block(&self, canvas: Rect, y: egui::Rangef, at: MusicalTime, velocity: f32) -> Rect {
        let x = canvas.min.x + self.view.x_of(at);
        let full = (y.span() - 3.0).max(2.0);
        let h = (full * (0.4 + 0.6 * velocity.clamp(0.0, 1.0))).max(2.0);
        let c = y.center();
        Rect::from_min_max(
            pos2(x, c - h * 0.5),
            pos2(x + self.block_w(y.span(), at), c + h * 0.5),
        )
    }

    fn tail_shows(&self, n: &Note) -> bool {
        self.state.drums.lengths || n.len > LONG
    }

    /// The hit at a point. Later ones are drawn on top, and found first.
    fn on<'p>(&self, canvas: Rect, grid: &Grid, parts: &'p [Part], p: Pos2) -> Option<On<'p>> {
        let row = &grid.rows[grid.at(p.y)?];
        let lane = row.lane.as_deref()?;
        let mine = parts.iter().rev().filter(|part| part.track == lane.track);
        for part in mine {
            for n in part.notes.iter().rev().filter(|n| n.pitch == lane.note) {
                let at = part.start + n.start;
                let x = canvas.min.x + self.view.x_of(at);
                let w = self.block_w(row.h, at);
                let tail = match self.tail_shows(n) {
                    true => canvas.min.x + self.view.x_of(at + n.len),
                    false => x,
                };
                if p.x >= x - 1.0 && p.x <= (x + w + 1.0).max(tail + END_W * 0.5) {
                    let end = tail > x + w && p.x > tail - END_W;
                    return Some(On {
                        track: lane.track,
                        clip: part.clip,
                        note: n,
                        at,
                        end,
                    });
                }
            }
        }
        None
    }

    /// Whether a hit is selected.
    fn picked(&self, clip: ClipId, note: NoteId) -> bool {
        self.sel.notes(clip).is_some_and(|n| n.contains(note))
    }

    /// The step a tick is in, and how long a step is.
    fn cell(&self, t: MusicalTime) -> (MusicalTime, MusicalTime) {
        (self.snap.floor(t), draw_len(self.snap))
    }

    /// What is in the step at `at` on a lane.
    fn filled<'p>(
        &self,
        parts: &'p [Part],
        (track, note): (TrackId, u8),
        at: MusicalTime,
    ) -> Vec<(ClipId, &'p Note)> {
        let (from, step) = self.cell(at);
        let there = |part: &Part, n: &Note| {
            let t = part.start + n.start;
            n.pitch == note && from <= t && t < from + step
        };
        each(parts)
            .filter(|(part, n)| part.track == track && there(part, n))
            .map(|(part, n)| (part.clip, n))
            .collect()
    }

    // -- painting ------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn paint_drums(
        &self,
        ui: &Ui,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
        ghosts: &[Part],
        kit: &Kit,
        hold: Hold,
        resp: &Response,
    ) {
        let p = ui.painter_at(canvas);
        p.rect_filled(canvas, 0.0, theme::roll_white());
        let vis = self.view.visible(canvas.width());
        let seen = |r: &Row| {
            let y = grid.span(r);
            y.max > canvas.min.y && y.min < canvas.max.y
        };
        let across = |y: egui::Rangef| Rect::from_x_y_ranges(canvas.x_range(), y);
        for (i, r) in grid.rows.iter().enumerate().filter(|(_, r)| seen(r)) {
            let y = grid.span(r);
            let (fill, line) = match &r.lane {
                None => (Some(theme::row()), theme::grid_bar()),
                Some(l) if self.state.drums.lane == Some((l.track, l.note)) => {
                    (Some(theme::roll_root()), theme::grid_sub())
                }
                Some(_) => ((i % 2 == 1).then(theme::roll_black), theme::grid_sub()),
            };
            if let Some(fill) = fill {
                p.rect_filled(across(y), 0.0, fill);
            }
            p.hline(canvas.x_range(), y.max.round(), Stroke::new(1.0, line));
        }

        let subs = grid::subdivisions(&self.doc.tempo, &vis, self.view, self.snap);
        let lines = grid::lines(&self.doc.tempo, &vis, self.view);
        grid::paint(&p, canvas, self.view, &lines, &subs);

        // Where no clip of the kit is, dimmed; where the others have one and
        // this track has not, half as much: a hit there starts one.
        for part in &kit.parts {
            let mut rows = grid.rows.iter().filter(|r| r.track == part.track);
            let (Some(last), Some(first)) = (rows.clone().next_back(), rows.next()) else {
                continue;
            };
            let y = egui::Rangef::new(grid.span(first).min, grid.span(last).max);
            for (from, to) in self.gaps(canvas, parts.iter()) {
                let r = Rect::from_x_y_ranges(from..=to, y);
                p.rect_filled(r.intersect(canvas), 0.0, theme::outside());
            }
            if kit.parts.len() > 1 {
                let own = parts.iter().filter(|o| o.track == part.track);
                for (from, to) in self.gaps(canvas, own) {
                    let r = Rect::from_x_y_ranges(from..=to, y);
                    let dim = theme::outside().gamma_multiply(0.45);
                    p.rect_filled(r.intersect(canvas), 0.0, dim);
                }
            }
        }
        if canvas.max.y > grid.top + grid.height() {
            let rest = Rect::from_min_max(pos2(canvas.min.x, grid.top + grid.height()), canvas.max);
            p.rect_filled(rest, 0.0, theme::void());
        }

        // Every hit as two triangles of one mesh: a dense part is thousands of
        // them, and a shape each is what a frame would then be spent on.
        let mut mesh = Mesh::default();
        let carry = self.carried(hold, resp, canvas, grid, ui);
        let copying = ui.input(|i| i.modifiers.shift);
        for g in ghosts
            .iter()
            .filter(|g| self.view.spans(&vis, g.start, g.len))
        {
            for n in g.notes.iter().filter(|n| n.start < g.len) {
                self.hit(&mut mesh, canvas, grid, g, n, theme::roll_note(), 0.3);
            }
        }
        // What is being played into the kit at the moment.
        for part in &kit.parts {
            for c in crate::growing::notes(self.growing, part.track) {
                for n in &c.notes {
                    let Some(row) = grid.row(part.track, n.pitch) else {
                        continue;
                    };
                    let y = grid.span(&grid.rows[row]);
                    let r = self.block(canvas, y, c.start + n.start, n.velocity);
                    if r.intersects(canvas) {
                        mesh.add_colored_rect(r, theme::arm_on());
                    }
                }
            }
        }
        for part in parts
            .iter()
            .filter(|g| self.view.spans(&vis, g.start, g.len))
        {
            let sel = self.sel.notes(part.clip);
            for n in part.notes.iter() {
                let on = sel.is_some_and(|s| s.contains(n.id));
                let faint = match () {
                    _ if n.start >= part.len => 0.35,
                    _ if on && carry.is_some() && !copying => 0.25,
                    _ => 1.0,
                };
                let ink = match on {
                    true => theme::note_selected(),
                    false => theme::roll_note(),
                };
                self.hit(&mut mesh, canvas, grid, part, n, ink, faint);
            }
        }
        for (track, note, at, n) in carry.into_iter().flatten() {
            if let Some(row) = grid.row(track, note) {
                let y = grid.span(&grid.rows[row]);
                let r = self.block(canvas, y, at, n.velocity);
                mesh.add_colored_rect(r, theme::note_selected());
            }
        }
        if let (Hold::Stretch { tick }, Some(pos)) = (hold, resp.interact_pointer_pos()) {
            let d = self.snap.nearest(self.view.tick_at(pos.x - canvas.min.x))
                - self.snap.nearest(tick);
            for (part, n) in each(parts).filter(|(part, n)| self.picked(part.clip, n.id)) {
                let len = (n.len + d).max(self.snap.shortest().min(n.len));
                let n = Note { len, ..n.clone() };
                self.hit(
                    &mut mesh,
                    canvas,
                    grid,
                    part,
                    &n,
                    theme::note_selected(),
                    1.0,
                );
            }
        }
        p.add(mesh);

        let x = (canvas.min.x + self.view.x_of(self.transient.playhead)).round();
        if canvas.x_range().contains(x) {
            p.vline(x, canvas.y_range(), Stroke::new(1.5, theme::playhead()));
        }
        if let (Hold::Band { tick, y, .. }, Some(pos)) = (hold, resp.interact_pointer_pos()) {
            let from = pos2(canvas.min.x + self.view.x_of(tick), grid.top + y);
            let r = Rect::from_two_pos(from, pos).intersect(canvas);
            p.rect_filled(r, 0.0, theme::loop_region());
            p.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, theme::selected()),
                egui::StrokeKind::Inside,
            );
        }
    }

    /// The stretches of the canvas no clip of `parts` covers.
    fn gaps<'p>(&self, canvas: Rect, parts: impl Iterator<Item = &'p Part<'p>>) -> Vec<(f32, f32)> {
        let x_of = |t: MusicalTime| {
            (canvas.min.x + self.view.x_of(t)).clamp(canvas.min.x - 1.0, canvas.max.x + 1.0)
        };
        let mut spans: Vec<(f32, f32)> = parts.map(|p| (x_of(p.start), x_of(p.end()))).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        let mut x = canvas.min.x;
        for (a, b) in spans.into_iter().chain([(canvas.max.x, canvas.max.x)]) {
            if a > x {
                out.push((x, a));
            }
            x = x.max(b);
        }
        out
    }

    /// One hit into the mesh: a block, and its tail if that shows.
    #[allow(clippy::too_many_arguments)]
    fn hit(
        &self,
        mesh: &mut Mesh,
        canvas: Rect,
        grid: &Grid,
        part: &Part,
        n: &Note,
        ink: Color32,
        faint: f32,
    ) {
        // What is out of sight first, and by the cheapest question there is: a
        // long part is thousands of hits of which a screenful is dozens.
        let at = part.start + n.start;
        let x = canvas.min.x + self.view.x_of(at);
        let wide = canvas.min.x + self.view.x_of(at + n.len);
        if x > canvas.max.x || wide.max(x + ROW.1) < canvas.min.x {
            return;
        }
        let Some(row) = grid.row(part.track, n.pitch) else {
            return;
        };
        let y = grid.span(&grid.rows[row]);
        if y.max <= canvas.min.y || y.min >= canvas.max.y {
            return;
        }
        let r = self.block(canvas, y, at, n.velocity);
        let tail = self.tail_shows(n);
        let end = match tail {
            true => wide,
            false => r.max.x,
        };
        if r.min.x > canvas.max.x || end.max(r.max.x) < canvas.min.x {
            return;
        }
        // One that is not played, by itself or with its lane, is hardly there.
        let hushed = || self.doc.track(part.track).is_some_and(|t| t.hushed.contains(&n.pitch));
        let faint = if n.expression.muted || hushed() { faint * 0.35 } else { faint };
        let shade = (0.45 + 0.55 * n.velocity.clamp(0.0, 1.0)) * faint;
        if tail && end > r.max.x {
            let mid = r.center().y;
            let line = Rect::from_min_max(pos2(r.max.x, mid - 1.0), pos2(end, mid + 1.0));
            mesh.add_colored_rect(line, ink.gamma_multiply(shade * 0.6));
            if self.state.drums.lengths {
                let cap = Rect::from_min_max(pos2(end - 1.5, mid - 4.0), pos2(end, mid + 4.0));
                mesh.add_colored_rect(cap, ink.gamma_multiply(shade));
            }
        }
        mesh.add_colored_rect(r, ink.gamma_multiply(shade));
    }

    /// Where the hits being moved would land: one function for the painter and
    /// for the commit.
    fn carried(
        &self,
        hold: Hold,
        resp: &Response,
        canvas: Rect,
        grid: &Grid,
        _ui: &Ui,
    ) -> Option<Vec<(TrackId, u8, MusicalTime, Note)>> {
        let Hold::Move { .. } = hold else { return None };
        let pos = resp.interact_pointer_pos()?;
        let moved = self.moved(hold, pos, canvas, grid);
        Some(
            moved
                .into_iter()
                .map(|(c, n)| (c.to.0, c.to.1, c.at, n))
                .collect(),
        )
    }

    /// The selected hits as a move has them now: as many lanes along as the
    /// pointer, but the whole lot no further than the first or the last.
    fn moved(&self, hold: Hold, pos: Pos2, canvas: Rect, grid: &Grid) -> Vec<(Carried, Note)> {
        let Hold::Move { tick, nth, .. } = hold else {
            return Vec::new();
        };
        let raw = self.view.tick_at(pos.x - canvas.min.x);
        let at = self.snap.nearest(raw);
        let mut dt = at - self.snap.nearest(tick);
        let mut held = Vec::new();
        for g in ops::notes::of(self.doc, self.sel) {
            let Some(start) = self.start_of(g.track, g.clip) else {
                continue;
            };
            for n in g.notes {
                if let Some(i) = grid.nth_of(g.track, n.pitch) {
                    held.push((g.track, g.clip, start + n.start, i, n));
                }
            }
        }
        let (lo, hi) = (held.iter()).fold((usize::MAX, 0), |(l, h), x| (l.min(x.3), h.max(x.3)));
        if held.is_empty() {
            return Vec::new();
        }
        // Onto the grid, the first of them lands on a line: the roll's Snap.
        let was = held.iter().map(|h| h.2).min().unwrap_or_default();
        if self.tools.snap_to == crate::settings::SnapTo::Lines && self.snap.active() && dt.0 != 0 {
            dt = self.snap.nearest(was + (raw - tick)) - was;
        }
        let d = grid.nth_near(pos.y) as isize - nth as isize;
        let d = d.clamp(-(lo as isize), (grid.lanes() - 1 - hi) as isize);
        (held.into_iter())
            .filter_map(|(track, clip, at, i, n)| {
                let to = grid.nth((i as isize + d) as usize)?;
                let carried = Carried {
                    from: (track, clip, n.id),
                    to: (to.track, to.note),
                    at: MusicalTime((at + dt).0.max(0)),
                };
                Some((carried, n))
            })
            .collect()
    }

    fn start_of(&self, track: TrackId, clip: ClipId) -> Option<MusicalTime> {
        let t = self.doc.track(track)?;
        t.clips.iter().find(|c| c.id == clip).map(|c| c.start)
    }

    // -- gestures ------------------------------------------------------------

    fn sound(&self, track: TrackId, pitch: u8, velocity: f32) -> Intent {
        Intent::Audition(applause_session::Audition {
            track,
            pitch,
            velocity,
            channel: 0,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn drum_gestures(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
        ghosts: &[Part],
        kit: &Kit,
        hold: Hold,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let key = self.hold_key(ui);
        let mods = ui.input(|i| i.modifiers);
        let adds = mods.command || mods.shift;
        let tick_at = |p: Pos2| self.view.tick_at(p.x - canvas.min.x);

        if let Some(p) = resp.hover_pos().filter(|_| !resp.dragged()) {
            self.hover(ui, resp, canvas, grid, parts, ghosts, p);
        }

        // Pressing anywhere gives the roll the keyboard, on the track whose
        // lane it was, and makes that the lane the velocities are for.
        let (down, origin) = ui.input(|i| {
            let any = i.pointer.primary_pressed() || i.pointer.secondary_pressed();
            (any && resp.hovered(), i.pointer.interact_pos())
        });
        if let Some(p) = origin.filter(|_| down) {
            if let Some(l) = grid.lane_at(p.y) {
                self.state.drums.lane = Some((l.track, l.note));
            }
            let t = tick_at(p);
            let lane = grid.lane_at(p.y).map(|l| l.track);
            let own = parts
                .iter()
                .rev()
                .find(|c| Some(c.track) == lane && c.holds(t));
            let at = own.or_else(|| part_at(parts, t));
            let target = at.map_or(self.target, |c| PianoTarget {
                track: c.track,
                clip: c.clip,
            });
            if self.focus != Focus::Piano(target) {
                out.push(Intent::cursor(Edit::Focus(Focus::Piano(target))));
            }
        }

        out.extend(self.erase(ui, resp, canvas, grid, parts));

        // The press: a hit is selected as the button goes down, and a clip that
        // is not open is opened.
        let fresh = key.with("fresh");
        if let Some(p) = origin.filter(|_| down && ui.input(|i| i.pointer.primary_pressed())) {
            ui.data_mut(|d| d.remove_temp::<Option<(ClipId, NoteId)>>(fresh));
            ui.data_mut(|d| d.remove_temp::<bool>(key.with("opened")));
            match self.on(canvas, grid, parts, p) {
                Some(on) => {
                    if !self.picked(on.clip, on.note.id) {
                        let mut sel = self.sel.clone();
                        match adds {
                            true => sel.add_note(on.clip, on.note.id),
                            false => sel.select_note(on.clip, on.note.id),
                        }
                        ui.data_mut(|d| d.insert_temp(fresh, Some((on.clip, on.note.id))));
                        out.push(Intent::cursor(Edit::Selection(sel)));
                    }
                }
                None => {
                    let t = tick_at(p);
                    if let Some(g) = part_at(ghosts, t).filter(|_| part_at(parts, t).is_none()) {
                        ui.data_mut(|d| d.insert_temp(key.with("opened"), true));
                        out.extend(self.open_drums(g, parts, adds));
                    }
                }
            }
        }
        let opened = ui
            .data(|d| d.get_temp::<bool>(key.with("opened")))
            .unwrap_or(false);

        let mut hold = hold;
        if resp.drag_started_by(egui::PointerButton::Primary) && !opened {
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                hold = self.take_hold(canvas, grid, parts, p, mods);
                ui.data_mut(|d| d.insert_temp(key, hold));
            }
        }

        if hold == Hold::None {
            if let Some(p) = resp
                .interact_pointer_pos()
                .filter(|_| resp.is_pointer_button_down_on() && !opened)
            {
                if let Some(on) = self.on(canvas, grid, parts, p).filter(|on| !on.end) {
                    if ui.input(|i| i.pointer.primary_down()) {
                        out.push(self.sound(on.track, on.note.pitch, on.note.velocity));
                    }
                }
            }
            if resp.clicked() && !opened {
                if let Some(p) = resp.interact_pointer_pos() {
                    let was = ui
                        .data_mut(|d| d.remove_temp::<Option<(ClipId, NoteId)>>(fresh))
                        .flatten();
                    out.extend(self.click(ui, resp, canvas, grid, parts, kit, p, was));
                }
            }
            return out;
        }

        let Some(p) = resp.interact_pointer_pos() else {
            ui.data_mut(|d| d.remove_temp::<Hold>(key));
            return out;
        };
        match hold {
            Hold::Move { .. } => hold::say(ui, canvas, &[FREE, COPY]),
            Hold::Stretch { .. } => hold::say(ui, canvas, &[FREE]),
            _ => {}
        }
        match hold {
            Hold::Fill { lane } => out.extend(self.fill(ui, canvas, grid, parts, kit, p, lane)),
            Hold::Move { velocity, .. } => {
                if mods.shift {
                    ui.ctx().set_cursor_icon(CursorIcon::Copy);
                }
                // The first of them where it has got to, with what is struck
                // with it on its track: of many hits, not all.
                let moved = self.moved(hold, p, canvas, grid);
                let first = moved.iter().map(|(c, _)| c).min_by_key(|c| c.at);
                if let Some(first) = first {
                    let with = moved.iter().map(|(c, _)| c);
                    let with = with.filter(|c| c.at == first.at && c.to.0 == first.to.0);
                    let with: Vec<u8> = with.map(|c| c.to.1).filter(|n| *n != first.to.1).collect();
                    if !with.is_empty() {
                        out.push(Intent::AuditionWith(with));
                    }
                    out.push(self.sound(first.to.0, first.to.1, velocity));
                }
            }
            _ => {}
        }
        if resp.drag_stopped() {
            ui.data_mut(|d| {
                d.remove_temp::<Hold>(key);
                d.remove::<Stroke2>(key.with("fill"));
            });
            if !crate::keys::abandoned(ui.ctx()) {
                out.extend(self.let_go(canvas, grid, parts, kit, hold, p, mods.shift));
            }
        }
        out
    }

    /// What a drag from `p` does.
    fn take_hold(
        &self,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
        p: Pos2,
        mods: egui::Modifiers,
    ) -> Hold {
        let tick = self.view.tick_at(p.x - canvas.min.x);
        if let Some(on) = self.on(canvas, grid, parts, p) {
            return match on.end {
                true => Hold::Stretch { tick },
                false => Hold::Move {
                    tick,
                    nth: grid.nth_near(p.y),
                    velocity: on.note.velocity,
                },
            };
        }
        let lane = grid.lane_at(p.y).map(|l| (l.track, l.note));
        match (self.tools.tool, lane) {
            (Tool::Pencil, Some(lane)) if !mods.command => Hold::Fill { lane: Some(lane) },
            (Tool::Repeat, Some(_)) if !mods.command => Hold::Fill { lane: None },
            _ => Hold::Band {
                tick,
                y: p.y - grid.top,
                xor: mods.command && mods.shift,
            },
        }
    }

    /// A press and release in one place.
    #[allow(clippy::too_many_arguments)]
    fn click(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
        kit: &Kit,
        p: Pos2,
        fresh: Option<(ClipId, NoteId)>,
    ) -> Vec<Intent> {
        let mods = ui.input(|i| i.modifiers);
        let tick = self.view.tick_at(p.x - canvas.min.x);
        let steps = matches!(self.tools.tool, Tool::Pencil | Tool::Repeat);
        let lane = grid.lane_at(p.y).map(|l| (l.track, l.note));
        if let Some(on) = self.on(canvas, grid, parts, p) {
            // Ctrl and Shift are about the selection, whatever the tool.
            if mods.command || mods.shift {
                let mut sel = self.sel.clone();
                if fresh != Some((on.clip, on.note.id)) && mods.command {
                    sel.toggle_note(on.clip, on.note.id);
                }
                return vec![Intent::cursor(Edit::Selection(sel))];
            }
            if steps {
                return vec![Intent::Command(vec![gone(on.track, on.clip, on.note.id)])];
            }
            if self.tools.tool == Tool::Knife {
                let at = self.snap.nearest(tick);
                return self.cut(&[(on.clip, on.note.clone())], at);
            }
            self.strike_on(ui, on.track, (on.note.expression.channel, on.note.pitch), on.note.velocity);
            let mut sel = self.sel.clone();
            sel.select_note(on.clip, on.note.id);
            return vec![Intent::cursor(Edit::Selection(sel))];
        }
        let writes = match self.tools.tool {
            Tool::Pencil | Tool::Repeat => !mods.command,
            Tool::Cursor | Tool::Bend | Tool::Modulation => resp.twice(),
            Tool::Knife => false,
        };
        if let Some(lane) = lane.filter(|_| writes) {
            // The whole step is the button, not only the block drawn in it.
            let there = match self.snap.active() {
                true => self.filled(parts, lane, tick),
                false => Vec::new(),
            };
            if !there.is_empty() {
                let cmds = there.iter().map(|(clip, n)| gone(lane.0, *clip, n.id));
                return vec![Intent::Command(cmds.collect())];
            }
            let (cmds, sel) = self.put(kit, &[(lane, self.cell(tick).0)], false);
            if cmds.is_empty() {
                return Vec::new();
            }
            self.strike_on(ui, lane.0, (self.tools.channel, lane.1), DEFAULT_VELOCITY);
            return vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(sel))];
        }
        if mods.command {
            return Vec::new();
        }
        let mut sel = self.sel.clone();
        parts.iter().for_each(|p| sel.clear_notes_in(p.clip));
        match &sel == self.sel {
            true => Vec::new(),
            false => vec![Intent::cursor(Edit::Selection(sel))],
        }
    }

    /// The commands that put a hit on each of some steps, and the selection
    /// with them in it: alone, or with what was there if `keep`.
    fn put(
        &mut self,
        kit: &Kit,
        steps: &[((TrackId, u8), MusicalTime)],
        keep: bool,
    ) -> (Vec<Command>, applause_edit::Selection) {
        let mut sel = self.sel.clone();
        if !keep {
            sel.clear_notes();
        }
        let mut room = Room::new(self.doc, kit.tracks()).preferring(self.open);
        // Short: nothing most kits can hear, and it leaves the next step free.
        let len = draw_len(self.snap).min(MusicalTime(MusicalTime::BEAT.0 / 4));
        for ((track, note), at) in steps {
            let mut n = Note::plain(NoteId(0), *note, *at, len, DEFAULT_VELOCITY);
            n.expression.channel = self.tools.channel;
            if let Some((clip, id)) = room.add(self.ids, *track, &n) {
                sel.add_note(clip, id);
            }
        }
        (room.commands, sel)
    }

    /// Fill the steps between where the pointer was and where it is. Written as
    /// it goes, so it is seen and heard, and one undo step in the end.
    #[allow(clippy::too_many_arguments)]
    fn fill(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
        kit: &Kit,
        p: Pos2,
        lane: Option<(TrackId, u8)>,
    ) -> Vec<Intent> {
        let key = self.hold_key(ui).with("fill");
        let was: Stroke2 = ui.data(|d| d.get_temp(key)).unwrap_or(Stroke2 {
            last: ui.input(|i| i.pointer.press_origin()).unwrap_or(p),
            opened: false,
        });
        let mut steps: Vec<((TrackId, u8), MusicalTime)> = Vec::new();
        for q in path(was.last, p) {
            let over = grid.lane_at(q.y).map(|l| (l.track, l.note));
            let Some(lane) = lane.or(over) else { continue };
            let t = self.view.tick_at(q.x - canvas.min.x);
            // With no grid there are no steps: as close as the block is wide.
            let at = match self.snap.active() {
                true => self.cell(t).0,
                false => {
                    let block = f64::from(self.block_w(16.0, t) + 2.0);
                    let w = self.view.ticks_over(t, block) as i64;
                    MusicalTime(t.0.div_euclid(w.max(1)) * w.max(1))
                }
            };
            let taken = steps.contains(&(lane, at)) || !self.filled(parts, lane, at).is_empty();
            if !taken && at.0 >= 0 {
                steps.push((lane, at));
            }
        }
        let (cmds, sel) = self.put(kit, &steps, was.opened);
        let opened = was.opened || !cmds.is_empty();
        ui.data_mut(|d| d.insert_temp(key, Stroke2 { last: p, opened }));
        let mut out = Vec::new();
        if !cmds.is_empty() {
            let (track, note) = steps[steps.len() - 1].0;
            self.strike_on(ui, track, (self.tools.channel, note), DEFAULT_VELOCITY);
            out.push(match was.opened {
                true => Intent::Amend(cmds),
                false => Intent::Command(cmds),
            });
            out.push(Intent::cursor(Edit::Selection(sel)));
        }
        out
    }

    /// The end of a drag.
    #[allow(clippy::too_many_arguments)]
    fn let_go(
        &mut self,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
        kit: &Kit,
        hold: Hold,
        p: Pos2,
        copy: bool,
    ) -> Vec<Intent> {
        match hold {
            Hold::Move { .. } => {
                let onto = grid.nth(grid.nth_near(p.y));
                self.state.drums.lane = onto.map(|l| (l.track, l.note));
                let moved = self.moved(hold, p, canvas, grid);
                let still = |(c, n): &(Carried, Note)| {
                    let was = self.start_of(c.from.0, c.from.1).map(|s| s + n.start);
                    c.to == (c.from.0, n.pitch) && Some(c.at) == was
                };
                if moved.iter().all(still) {
                    return Vec::new();
                }
                let hits: Vec<Carried> = moved.into_iter().map(|(c, _)| c).collect();
                let tracks: Vec<TrackId> = kit.tracks().collect();
                let (cmds, now) = ops::drums::carry_hits(self.doc, self.ids, &tracks, &hits, copy);
                let mut sel = self.sel.clone();
                sel.clear_notes();
                for (clip, id) in now {
                    sel.add_note(clip, id);
                }
                vec![Intent::Command(cmds), Intent::cursor(Edit::Selection(sel))]
            }
            Hold::Stretch { tick } => {
                let at = self.snap.nearest(self.view.tick_at(p.x - canvas.min.x));
                let d = at - self.snap.nearest(tick);
                let groups = ops::notes::of(self.doc, self.sel);
                match d.0 {
                    0 => Vec::new(),
                    _ => vec![Intent::Command(ops::notes::resize_by(
                        &groups,
                        d,
                        self.snap.shortest(),
                        false,
                    ))],
                }
            }
            Hold::Band { tick, y, xor } => {
                let from = pos2(canvas.min.x + self.view.x_of(tick), grid.top + y);
                let band = Rect::from_two_pos(from, p);
                let mut sel = self.sel.clone();
                if !xor {
                    parts.iter().for_each(|p| sel.clear_notes_in(p.clip));
                }
                for (part, n) in each(parts) {
                    let Some(row) = grid.row(part.track, n.pitch) else {
                        continue;
                    };
                    let y = grid.span(&grid.rows[row]);
                    let r = self.block(canvas, y, part.start + n.start, 1.0);
                    if r.intersects(band) {
                        match xor {
                            true => sel.toggle_note(part.clip, n.id),
                            false => sel.add_note(part.clip, n.id),
                        }
                    }
                }
                vec![Intent::cursor(Edit::Selection(sel))]
            }
            Hold::Fill { .. } | Hold::None => Vec::new(),
        }
    }

    /// The right button: a click erases the hit under it, and a drag every one
    /// it passes over, as one undo step.
    fn erase(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
    ) -> Vec<Intent> {
        let key = self.hold_key(ui).with("erase");
        if resp.drag_stopped_by(egui::PointerButton::Secondary) {
            ui.data_mut(|d| d.remove::<Stroke2>(key));
            return Vec::new();
        }
        let dragging = resp.dragged_by(egui::PointerButton::Secondary);
        let Some(p) = resp
            .interact_pointer_pos()
            .filter(|_| dragging || resp.secondary_clicked())
        else {
            return Vec::new();
        };
        let was: Stroke2 = ui.data(|d| d.get_temp(key)).unwrap_or(Stroke2 {
            last: match dragging {
                true => ui.input(|i| i.pointer.press_origin()).unwrap_or(p),
                false => p,
            },
            opened: false,
        });
        let mut hits: Vec<(TrackId, ClipId, NoteId)> = Vec::new();
        for q in path(was.last, p) {
            if let Some(on) = self.on(canvas, grid, parts, q) {
                let hit = (on.track, on.clip, on.note.id);
                if !hits.contains(&hit) {
                    hits.push(hit);
                }
            }
        }
        if dragging {
            let opened = was.opened || !hits.is_empty();
            ui.data_mut(|d| d.insert_temp(key, Stroke2 { last: p, opened }));
        }
        if hits.is_empty() {
            return Vec::new();
        }
        let cmds = hits.into_iter().map(|(t, c, n)| gone(t, c, n)).collect();
        vec![match was.opened {
            true => Intent::Amend(cmds),
            false => Intent::Command(cmds),
        }]
    }

    /// Open another clip of the kit, in place of these or beside them.
    fn open_drums(&self, ghost: &Part, parts: &[Part], add: bool) -> Vec<Intent> {
        let mut sel = self.sel.clone();
        for p in parts {
            match add {
                true => sel.add_clip(p.track, p.clip),
                false => {
                    if sel.clips().contains(p.clip) {
                        sel.toggle_clip(p.track, p.clip);
                    }
                    sel.clear_notes_in(p.clip);
                }
            }
        }
        sel.add_clip(ghost.track, ghost.clip);
        let (track, clip) = (ghost.track, ghost.clip);
        vec![
            Intent::cursor(Edit::Selection(sel)),
            Intent::cursor(Edit::Focus(Focus::Piano(PianoTarget { track, clip }))),
        ]
    }

    /// What the pointer is over, before it does anything.
    #[allow(clippy::too_many_arguments)]
    fn hover(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        grid: &Grid,
        parts: &[Part],
        ghosts: &[Part],
        p: Pos2,
    ) {
        let t = self.view.tick_at(p.x - canvas.min.x);
        let painter = ui.painter_at(canvas);
        if let Some(on) = self.on(canvas, grid, parts, p) {
            ui.ctx().set_cursor_icon(match on.end {
                true => CursorIcon::ResizeHorizontal,
                false => CursorIcon::Grab,
            });
            if let Some(row) = grid.row(on.track, on.note.pitch) {
                let r = self.block(canvas, grid.span(&grid.rows[row]), on.at, on.note.velocity);
                let line = Stroke::new(1.0, theme::text());
                painter.rect_stroke(r.expand(1.0), 1.0, line, egui::StrokeKind::Outside);
                let name = grid.rows[row].lane.as_ref().map_or("", |l| &l.name[..]);
                resp.clone().on_hover_text_at_pointer(format!(
                    "{name}  {}  velocity {}",
                    self.doc.tempo.bar_beat_at(on.at),
                    (on.note.velocity.clamp(0.0, 1.0) * 127.0).round() as u8
                ));
            }
            return;
        }
        let inside = part_at(parts, t).is_some();
        if !inside {
            if let Some(g) = part_at(ghosts, t) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                let r = Rect::from_x_y_ranges(
                    canvas.min.x + self.view.x_of(g.start)..=canvas.min.x + self.view.x_of(g.end()),
                    canvas.y_range(),
                );
                let tint = theme::clip_midi().gamma_multiply(0.12);
                painter.rect_filled(r.intersect(canvas), 0.0, tint);
            }
            return;
        }
        // The step a click would fill.
        let writes = matches!(self.tools.tool, Tool::Pencil | Tool::Repeat);
        if let (true, Some(row)) = (writes, grid.at(p.y)) {
            let row = &grid.rows[row];
            if row.lane.is_some() {
                let at = self.cell(t).0;
                let r = self.block(canvas, grid.span(row), at, DEFAULT_VELOCITY);
                painter.rect_filled(r, 0.0, theme::roll_note().gamma_multiply(0.25));
            }
        }
    }

    // -- under the hits ------------------------------------------------------

    /// The lane underneath, the piano roll's own: the velocities of the lane
    /// last pressed, or of every one until one is.
    pub(super) fn under_drums(
        &mut self,
        ui: &mut Ui,
        full: Rect,
        gutter_w: f32,
        canvas: Rect,
        parts: &[Part],
        kit: &Kit,
    ) -> Vec<Intent> {
        let about = self.state.drums.lane.and_then(|(t, n)| kit.lane(t, n));
        let notes = !matches!(self.lane.shows, LaneShows::Automation(_));
        let Some(lane) = about.filter(|l| notes && l.hits > 0) else {
            return self.under(ui, full, gutter_w, canvas, parts);
        };
        let only: Vec<Part> = (parts.iter().filter(|p| p.track == lane.track))
            .map(|p| Part {
                notes: p
                    .notes
                    .iter()
                    .filter(|n| n.pitch == lane.note)
                    .cloned()
                    .collect(),
                ..p.clone()
            })
            .collect();
        let out = self.under(ui, full, gutter_w, canvas, &only);
        ui.painter_at(full).text(
            pos2(canvas.min.x + 4.0, full.min.y + 3.0),
            Align2::LEFT_TOP,
            &lane.name,
            FontId::proportional(9.5),
            theme::text_dim(),
        );
        out
    }

    // -- the gutter ----------------------------------------------------------

    /// The lanes' names. Pressing one sounds it and makes it the lane the
    /// velocities are for; its menu is about the lane.
    fn names(
        &mut self,
        ui: &mut Ui,
        column: Rect,
        grid: &Grid,
        parts: &[Part],
        kit: &Kit,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let p = ui.painter_at(column);
        p.rect_filled(column, 0.0, theme::void());
        let rect = Rect::from_min_max(
            pos2((column.max.x - NAMES_W).max(column.min.x), column.min.y),
            column.max,
        );
        let clip = ui.clip_rect().intersect(rect);
        for r in &grid.rows {
            let y = grid.span(r);
            let row = Rect::from_x_y_ranges(rect.x_range(), y.min..=y.max - 1.0);
            let seen = row.intersect(clip);
            if !seen.is_positive() {
                continue;
            }
            let colour = self.doc.track(r.track).and_then(|t| t.colour);
            let p = ui.painter_at(seen);
            let Some(lane) = r.lane.as_deref() else {
                let name = kit.part(r.track).map_or("", |p| &p.name[..]);
                p.rect_filled(row, 0.0, theme::row());
                p.text(
                    row.left_center() + vec2(4.0, 0.0),
                    Align2::LEFT_CENTER,
                    theme::elide(name, 20),
                    FontId::proportional(9.5),
                    theme::text(),
                );
                let id = crate::pane::id(("drum-track", r.track.0));
                let resp = ui.interact(seen, id, Sense::click());
                crate::a11y::button(&resp, format!("Track {name}"));
                if resp.on_hover_text("Select this track").clicked() {
                    let mut sel = self.sel.clone();
                    sel.select_track(r.track);
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
                continue;
            };
            let about = (lane.track, lane.note);
            let now = self.state.drums.lane == Some(about);
            let id = crate::pane::id(("drum-lane", lane.track.0, lane.note));
            let resp = ui.interact(seen, id, Sense::click_and_drag());
            crate::a11y::button(&resp, format!("Lane {}", lane.name));
            let fill = match (now, resp.hovered()) {
                (true, _) => theme::row_focus(),
                (false, true) => theme::row_alt(),
                (false, false) => theme::row(),
            };
            let light = (self.more.lit.get(&lane.track))
                .map_or(0.0, |l| l[usize::from(lane.note & 127)]);
            // Not all the way, or its name would be lost in it.
            let fill = crate::clavier::lit(fill, light * 0.6);
            p.rect_filled(row, 0.0, fill);
            if kit.parts.len() > 1 {
                let edge = Rect::from_min_max(row.min, pos2(row.min.x + 3.0, row.max.y));
                let tint = theme::clip_body(colour, false, false);
                p.rect_filled(edge, 0.0, tint);
            }
            let hushed = self.doc.track(lane.track).map(|t| &t.hushed);
            let silent = hushed.is_some_and(|h| h.contains(&lane.note));
            // All the others are: this one alone is heard.
            let alone = !silent && hushed.is_some_and(|h| h.len() == 127);
            let ink = match (lane.hits > 0 && !silent, now) {
                _ if silent => theme::text_dim(),
                (_, true) => theme::text(),
                (true, _) => theme::text(),
                (false, _) => theme::text_dim(),
            };
            let size = (row.height() - 4.0).clamp(7.0, 11.0);
            p.text(
                row.left_center() + vec2(7.0, 0.0),
                Align2::LEFT_CENTER,
                theme::elide(&lane.name, 18),
                FontId::proportional(size),
                ink,
            );
            // Its own mute and solo, where the pointer is or where they are on.
            let near = ui.rect_contains_pointer(seen);
            let wide = row.width() >= 90.0 && row.height() >= 11.0;
            for (k, name, on, verb, tip) in [
                (1.0, "M", silent, "drums.mute-lane", "Mute this lane on the whole track"),
                (0.0, "S", alone, if alone { "drums.hear-all" } else { "drums.solo-lane" }, "Hear this lane alone"),
            ] {
                // Beside one that is alone it goes without saying.
                let said = k > 0.0 && hushed.is_some_and(|h| h.len() > 100);
                if !wide || !(near || on && !said) {
                    continue;
                }
                let right = pos2(row.max.x - 8.0 - k * 15.0, row.center().y);
                let b = Rect::from_center_size(right, vec2(13.0, (row.height() - 2.0).min(13.0)));
                let lamp = if k > 0.0 { theme::mute_on() } else { theme::solo_on() };
                p.rect_filled(b, 2.0, if on { lamp } else { theme::row_alt() });
                let ink = if on { theme::void() } else { theme::text_dim() };
                p.text(b.center(), Align2::CENTER_CENTER, name, FontId::proportional(9.0), ink);
                let r = ui.interact(b.intersect(clip), id.with(name), Sense::click());
                crate::a11y::button(&r, format!("{} {}", if k > 0.0 { "Mute" } else { "Solo" }, lane.name));
                if r.on_hover_text(tip).clicked() {
                    out.push(Intent::cursor(Edit::Focus(Focus::Piano(self.target))));
                    out.push(Intent::act_with(verb, Value::Text(lane_ref(lane.track, lane.note))));
                }
            }
            let tip = format!("{}  (note {})", lane.name, lane.note);
            let resp = resp.on_hover_text(tip);
            if resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down()) {
                out.push(self.sound(lane.track, lane.note, DEFAULT_VELOCITY));
            }
            if resp.clicked() {
                // Again for all of them.
                self.state.drums.lane = (!now).then_some(about);
            }
            if resp.twice() {
                self.state.drums.lane = Some(about);
                out.extend(self.select_lane(parts, lane));
            }
            resp.context_menu(|ui| out.extend(self.lane_menu_of(ui, lane, parts, kit)));
        }
        out
    }

    /// Inline there is no gutter: the names are written over the lanes, each on
    /// a pane of its own so that a hit under it does not cross it out.
    fn names_inline(&self, ui: &Ui, canvas: Rect, grid: &Grid) {
        let p = ui.painter_at(canvas);
        for r in &grid.rows {
            let y = grid.span(r);
            let seen = y.max > canvas.min.y && y.min < canvas.max.y;
            let Some(lane) = r.lane.as_deref().filter(|_| seen && r.h >= 8.0) else {
                continue;
            };
            let font = FontId::proportional((r.h - 4.0).clamp(7.0, 10.0));
            let text = p.layout_no_wrap(lane.name.clone(), font, theme::text());
            let at = pos2(canvas.min.x + 4.0, y.center() - text.size().y * 0.5);
            let pane = Rect::from_min_size(at, text.size()).expand2(vec2(2.0, 0.0));
            p.rect_filled(pane, 2.0, theme::void().gamma_multiply(0.6));
            p.galley(at, text, theme::text());
        }
    }

    fn select_lane(&self, parts: &[Part], lane: &Lane) -> Vec<Intent> {
        let mut sel = self.sel.clone();
        parts.iter().for_each(|p| sel.clear_notes_in(p.clip));
        let on = |p: &Part, n: &Note| p.track == lane.track && n.pitch == lane.note;
        for (p, n) in each(parts).filter(|(p, n)| on(p, n)) {
            sel.add_note(p.clip, n.id);
        }
        vec![
            Intent::cursor(Edit::Focus(Focus::Piano(self.target))),
            Intent::cursor(Edit::Selection(sel)),
        ]
    }

    fn lane_menu_of(&mut self, ui: &mut Ui, lane: &Lane, parts: &[Part], kit: &Kit) -> Vec<Intent> {
        let mut out = Vec::new();
        let this = lane_ref(lane.track, lane.note);
        let act = |id: &str, value: String| {
            let here = Intent::cursor(Edit::Focus(Focus::Piano(self.target)));
            vec![here, Intent::act_with(id, Value::Text(value))]
        };
        let key = ui.id().with("name");
        let mut name: String = ui
            .data(|d| d.get_temp(key))
            .unwrap_or_else(|| lane.name.clone());
        ui.horizontal(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut name).desired_width(110.0));
            field.widget_info(|| {
                egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Lane name")
            });
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button("Rename").clicked() || entered {
                out.extend(act("drums.rename-lane", format!("{this}={name}")));
                ui.close();
            }
        });
        ui.data_mut(|d| d.insert_temp(key, name));
        ui.separator();
        if ui.button("Select Its Hits").clicked() {
            out.extend(self.select_lane(parts, lane));
            ui.close();
        }
        let hushed = self.doc.track(lane.track).map(|t| &t.hushed);
        let silent = hushed.is_some_and(|h| h.contains(&lane.note));
        for (label, id, on) in [
            (if silent { "Hear It Again" } else { "Mute" }, "drums.mute-lane", true),
            ("Hear Only This", "drums.solo-lane", true),
            ("Hear All Lanes", "drums.hear-all", hushed.is_some_and(|h| !h.is_empty())),
        ] {
            if on && ui.button(label).clicked() {
                out.extend(act(id, this.clone()));
                ui.close();
            }
        }
        ui.separator();
        let more = kit
            .lanes
            .iter()
            .filter(|l| l.track == lane.track && l.hits > 0);
        let apart = lane.hits > 0 && more.count() > 1;
        for (label, id, on) in [
            ("Move to Own Track", "drums.move-lane-out", apart),
            ("Move Up", "drums.lane-up", lane.known),
            ("Move Down", "drums.lane-down", lane.known),
            (
                match lane.hidden {
                    true => "Show While Empty",
                    false => "Hide While Empty",
                },
                "drums.hide-lane",
                lane.known,
            ),
            ("Remove from Map", "drums.remove-lane", lane.known),
        ] {
            if ui.add_enabled(on, egui::Button::new(label)).clicked() {
                out.extend(act(id, this.clone()));
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Add a Lane…").clicked() {
            out.push(Intent::cursor(Edit::Focus(Focus::Piano(self.target))));
            out.push(Intent::act("drums.add-lane"));
            ui.close();
        }
        out
    }

    /// The buttons left of the names: the way back, the kit's menu, the piano
    /// roll, the tools, and zooming.
    fn strip(
        &mut self,
        ui: &mut Ui,
        strip: Rect,
        canvas: Rect,
        kit: &Kit,
        span: std::ops::Range<MusicalTime>,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        ui.painter_at(strip).rect_filled(strip, 0.0, theme::void());
        if strip.width() < 50.0 {
            return out;
        }
        let key = self.key();
        let focus = Intent::cursor(Edit::Focus(Focus::Piano(self.target)));
        let (x0, w) = (strip.min.x + 3.0, strip.width() - 6.0);
        let half = (w - 2.0) * 0.5;
        let mut y = strip.min.y + 2.0;
        // The next place down, whole or as two, while there is room.
        let mut next = |h: f32| -> Option<[Rect; 3]> {
            let at = |x: f32, w: f32| Rect::from_min_size(pos2(x, y), vec2(w, h));
            let out = [at(x0, w), at(x0, half), at(x0 + half + 2.0, half)];
            y += h + 3.0;
            (y <= strip.max.y + 2.0).then_some(out)
        };

        if let Some([r, ..]) = next(14.0) {
            let (label, verb, tip) = match self.detached {
                true => (
                    "Dock",
                    "view.detach-piano",
                    "Put the drum roll back in the main window",
                ),
                false => (
                    "‹ back",
                    "view.editor-back",
                    "Back to the arrangement  (Esc)",
                ),
            };
            if chip(ui, r, zoom_id(key, "back"), label, tip) {
                out.push(Intent::act(verb));
            }
        }
        if let Some([r, ..]) = next(14.0) {
            let id = zoom_id(key, "kit");
            let map = kit
                .part(self.target.track)
                .map(|p| p.map.get().name.clone());
            let tip = format!("Drum map: {}", map.unwrap_or_default());
            let resp = chip_at(ui, r, id, "Kit ▾", &tip);
            egui::Popup::menu(&resp).show(|ui| {
                let asked = self.kit_menu(ui, kit);
                if !asked.is_empty() {
                    out.push(focus.clone());
                    out.extend(asked);
                    ui.close();
                }
            });
        }
        for tools in Tool::HITS.chunks(2) {
            let Some([_, a, b]) = next(18.0) else { break };
            for (tool, r) in tools.iter().zip([a, b]) {
                self.tool_button(ui, r, *tool);
            }
        }
        let two = |ui: &Ui, rs: [Rect; 3], a: (&str, &str, &str), b: (&str, &str, &str)| {
            let one = |r, (what, label, tip): (&str, &str, &str)| {
                chip(ui, r, zoom_id(key, what), label, tip)
            };
            (one(rs[1], a), one(rs[2], b))
        };
        let h = canvas.height();
        if let Some(rs) = next(14.0) {
            let less = ("time-out", "−", "Zoom out in time");
            let more = ("time-in", "+", "Zoom in in time");
            let (out_, in_) = two(ui, rs, less, more);
            if out_ || in_ {
                let by = if in_ { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
                self.view.zoom_around(canvas.width() * 0.5, by);
            }
        }
        if let Some(rs) = next(14.0) {
            let less = ("keys-out", "−", "Lower lanes");
            let more = ("keys-in", "+", "Taller lanes");
            let (out_, in_) = two(ui, rs, less, more);
            if out_ || in_ {
                let by = if in_ { ZOOM_STEP } else { 1.0 / ZOOM_STEP };
                self.zoom_rows(h * 0.5, by);
            }
        }
        if let Some(rs) = next(14.0) {
            let fit = (
                "fit",
                "Fit",
                "Fit the lanes, and the clips where the time axis is the roll's own",
            );
            let keys = ("keys", "Keys", "Show as a piano roll");
            let (fit, keys) = two(ui, rs, fit, keys);
            if fit {
                self.state.drums.row = 0.0;
                self.state.drums.y = 0.0;
                match self.own_time {
                    true => self.fit_time(span.start, span.end - span.start, canvas.width()),
                    false => self.view.reveal(span.start, canvas.width()),
                }
            }
            if keys {
                out.push(focus.clone());
                out.push(Intent::act("drums.toggle-roll"));
            }
        }
        if let Some([whole, left, right]) = next(14.0) {
            // In its own window there is nowhere to pop out to.
            let r = if self.detached { whole } else { left };
            let on = self.state.drums.shown == Shown::Used;
            let tip = "Only the lanes with a hit on them, or all of the map";
            if switch(ui, r, zoom_id(key, "used"), "Used", tip, on) {
                self.state.drums.shown = if on { Shown::Map } else { Shown::Used };
            }
            let tip = "Move the drum roll into a window of its own";
            if !self.detached && chip(ui, right, zoom_id(key, "pop-out"), "Pop", tip) {
                out.push(Intent::act("view.detach-piano"));
            }
        }
        if let Some([r, ..]) = next(14.0) {
            let on = self.state.drums.lengths;
            let tip = "Draw how long each hit is, with an end to drag";
            if switch(ui, r, zoom_id(key, "lengths"), "Lengths", tip, on) {
                self.state.drums.lengths = !on;
            }
        }
        out
    }

    fn tool_button(&mut self, ui: &Ui, r: Rect, tool: Tool) {
        let i = Tool::ALL.iter().position(|t| *t == tool).unwrap_or(0);
        let does = match tool {
            Tool::Pencil => "Pencil: click a step to fill or empty it, drag to fill a row of them",
            Tool::Cursor | Tool::Bend | Tool::Modulation => {
                "Cursor: drag to select; double-click to add a hit"
            }
            Tool::Repeat => "Repeat: fill steps on whichever lane the pointer is over",
            Tool::Knife => "Knife: click along a long hit to make it two",
        };
        let resp = ui
            .interact(r, tool_id(self.key(), tool), Sense::click())
            .on_hover_text(format!("{does}  ({})", i + 1))
            .on_hover_cursor(CursorIcon::PointingHand);
        crate::a11y::button(&resp, format!("{} tool", tool.name()));
        // A tool that draws on notes selects hits, as the cursor does.
        let on = match self.tools.line() {
            Some(_) => tool == Tool::Cursor,
            None => self.tools.tool == tool,
        };
        let p = ui.painter_at(r);
        let fill = match (on, resp.hovered()) {
            (true, _) => theme::selected().gamma_multiply(0.85),
            (false, true) => theme::row_focus(),
            (false, false) => theme::row(),
        };
        p.rect_filled(r, 3.0, fill);
        let ink = if on { theme::void() } else { theme::text_dim() };
        let icon = Rect::from_center_size(r.center(), vec2(16.0, 11.0));
        tool_icon(&p, icon, tool, ink);
        if resp.clicked() {
            self.tools.tool = tool;
        }
    }

    /// What can be done with the kit as a whole.
    fn kit_menu(&mut self, ui: &mut Ui, kit: &Kit) -> Vec<Intent> {
        let mut out = Vec::new();
        let mine = kit.part(self.target.track).map(|p| p.map.clone());
        let many = kit.parts.len() > 1;
        for (id, title, what) in [
            ("drums.set-map", "Drum Map", "How the notes are read"),
            (
                "drums.retarget",
                "Retarget To",
                "Rewrite the notes to play the same drums on another kit",
            ),
        ] {
            let menu = ui.menu_button(title, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for b in map::builtins() {
                            let on = mine == Some(MapRef::builtin(b.id));
                            if ui.selectable_label(on, &b.map.name).clicked() {
                                out.push(Intent::act_with(id, Value::Text(b.id.into())));
                            }
                        }
                    });
            });
            menu.response.on_hover_text(what);
        }
        let mut item = |ui: &mut Ui, label: &str, id: &str, on: bool| {
            if ui.add_enabled(on, egui::Button::new(label)).clicked() {
                out.push(Intent::act(id));
            }
        };
        item(ui, "Map of the Notes Played", "drums.learn-map", true);
        let clap = (self.doc.track(self.target.track)).and_then(|t| t.instrument.as_ref());
        if clap.is_some_and(|i| matches!(i.plugin, PluginRef::Clap { .. })) {
            item(ui, "The Plugin's Own Names", "drums.plugin-map", true);
        }
        item(ui, "Import Map…", "drums.import-map", true);
        item(ui, "Export Map…", "drums.export-map", true);
        item(ui, "Add a Lane…", "drums.add-lane", true);
        ui.separator();
        item(ui, "Split, One Track per Drum", "drums.split-each", true);
        item(
            ui,
            "Split, One Track per Family",
            "drums.split-families",
            true,
        );
        item(ui, "Split…", "drums.split", true);
        item(ui, "Merge Tracks", "drums.merge", many);
        item(ui, "Merge Tracks, Keeping…", "drums.merge-keeping", many);
        item(ui, "Select Its Tracks", "drums.select-kit", many);
        item(ui, "Ungroup", "drums.ungroup", many);
        ui.separator();
        item(ui, "Show as Piano Roll", "drums.toggle-roll", true);
        let mut all = self.state.drums.shown == Shown::All;
        if ui
            .checkbox(&mut all, "Every Note")
            .on_hover_text("A lane for every note of this track, named or not")
            .changed()
        {
            self.state.drums.shown = match all {
                true => Shown::All,
                false => Shown::Map,
            };
        }
        out
    }
}

/// A chip that stays in, edged while it is.
fn switch(ui: &Ui, r: Rect, id: egui::Id, label: &str, tip: &str, on: bool) -> bool {
    let resp = chip_at(ui, r, id, label, tip);
    crate::a11y::toggle(&resp, label, on);
    if on {
        let line = Stroke::new(1.0, theme::selected());
        let p = ui.painter_at(r.expand(1.0));
        p.rect_stroke(r, 2.0, line, egui::StrokeKind::Inside);
    }
    resp.clicked()
}

fn gone(track: TrackId, clip: ClipId, note: NoteId) -> Command {
    NoteCommand::Remove { track, clip, note }.into()
}

/// One clip of those that cover the same bars: the ruler has one end to drag,
/// not one on top of another for every track of the kit.
fn one_each<'p>(parts: &[Part<'p>]) -> Vec<Part<'p>> {
    let mut out: Vec<Part> = Vec::new();
    for p in parts {
        if !out.iter().any(|o| o.start == p.start && o.len == p.len) {
            out.push(p.clone());
        }
    }
    out
}

/// What the ruler asks of one clip, asked of every clip over the same bars.
fn together(intent: Intent, parts: &[Part]) -> Intent {
    use applause_model::clip::ClipCommand;
    let wider = |cmds: Vec<Command>| -> Vec<Command> {
        let mut out = Vec::new();
        for cmd in cmds {
            let Command::Clip(ClipCommand::Resize { clip, len, .. }) = cmd else {
                out.push(cmd);
                continue;
            };
            let Some(it) = parts.iter().find(|p| p.clip == clip) else {
                continue;
            };
            let same = parts
                .iter()
                .filter(|p| p.start == it.start && p.len == it.len);
            out.extend(same.map(|p| {
                let (track, clip) = (p.track, p.clip);
                ClipCommand::Resize { track, clip, len }.into()
            }));
        }
        out
    };
    match intent {
        Intent::Command(cmds) => Intent::Command(wider(cmds)),
        Intent::Amend(cmds) => Intent::Amend(wider(cmds)),
        other => other,
    }
}

/// Whether a track can be shown as a drum roll at all.
pub fn can_be(kind: TrackKind) -> bool {
    kind == TrackKind::Midi
}
