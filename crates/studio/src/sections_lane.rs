//! **The sections lane** — the parts of the song, under the ruler, and put in
//! another order there.
//!
//! A section is what is between a marker and the next (see
//! [`applause_edit::ops::sections`]), drawn as a block with the marker's name on
//! it. Two of one name have one colour, whatever numbers are after it, so the
//! shape of the song can be read from across the room.
//!
//! The block is dragged to where the section should be in the song, and
//! everything in it goes along; with Shift a copy goes there. Its left side is
//! the marker itself, and dragging that moves only where the one section ends
//! and the other begins. A marker with nothing after it is a small flag, which
//! is dragged like a side.

use egui::{pos2, vec2, Color32, CursorIcon, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui};

use applause_edit::action::Edit;
use applause_edit::actions::track::SWATCHES;
use applause_edit::ops::sections::{self, Section};
use applause_edit::{Selection, Snap};
use applause_model::document::Document;
use applause_model::ids::{IdAlloc, MarkerId};
use applause_model::marker::MarkerCommand;
use applause_model::transport::TransientCommand;
use applause_time::MusicalTime;

use crate::clicks::Twice as _;
use crate::hold::{self, COPY, FREE};
use crate::intent::Intent;
use crate::looper::Does;
use crate::offer;
use crate::theme;
use crate::view::View;

/// How tall the lane is.
pub const SECTIONS_H: f32 = 18.0;

/// How near the left side of a block is the side and not the block.
const EDGE_W: f32 = 5.0;
/// The widest a flag gets, for a marker with no time after it.
const FLAG_W: f32 = 90.0;

/// Everything the lane reads.
pub struct SectionsLane<'a> {
    pub doc: &'a Document,
    pub sel: &'a Selection,
    pub view: &'a View,
    pub snap: Snap,
    pub playhead: MusicalTime,
    /// Where the song goes on from next, if it has been told.
    pub told: Option<applause_session::Going>,
    /// What recordings are counted in.
    pub rate: u32,
}

/// Where a section that is being dragged would go.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Going {
    before: MusicalTime,
    copy: bool,
}

fn carried_key(ui: &Ui) -> egui::Id {
    ui.id().with("section-carried")
}

/// Whether a section or a marker was being dragged when the lane was last
/// drawn, and the canvas is to be scrolled by it.
pub fn carried(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.primary_down()) && ui.data(|d| d.get_temp(carried_key(ui))).unwrap_or(false)
}

impl SectionsLane<'_> {
    /// Draw the lane in `rect`; `canvas` is the tracks under it, over which
    /// what is being dragged is shown.
    pub fn show(&self, ui: &Ui, rect: Rect, canvas: Rect, ids: &mut IdAlloc) -> Vec<Intent> {
        let mut out = Vec::new();
        ui.data_mut(|d| d.remove_temp::<bool>(carried_key(ui)));
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, theme::lane());
        p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, theme::grid()));
        out.extend(self.empty(ui, rect));

        let all = sections::sections(self.doc);
        let x_of = |t: MusicalTime| rect.min.x + self.view.x_of(t);
        for s in &all {
            let block = Rect::from_x_y_ranges(x_of(s.start)..=x_of(s.end), rect.y_range());
            if block.max.x > rect.min.x && block.min.x < rect.max.x {
                out.extend(self.section(ui, rect, canvas, block, &all, s, ids));
            }
        }
        // The markers with no time after them, and what they are not drawn over:
        // each other.
        let begins = |m: MarkerId| all.iter().any(|s| s.marker == Some(m));
        let markers = &self.doc.markers;
        for (i, m) in markers.iter().enumerate().filter(|(_, m)| !begins(m.id)) {
            let x = x_of(m.at);
            // Two in one place: the later is the section, and hides this one.
            let hidden = markers.get(i + 1).is_some_and(|n| n.at == m.at);
            if hidden || !rect.x_range().contains(x) {
                continue;
            }
            let g = p.layout_no_wrap(m.name.clone(), FontId::proportional(10.0), theme::marker());
            let next = markers.get(i + 1).map_or(f32::INFINITY, |n| x_of(n.at) - x - 1.0);
            let w = (g.size().x + 8.0).min(FLAG_W).min(next).max(EDGE_W);
            let flag = Rect::from_min_size(pos2(x, rect.min.y + 1.0), vec2(w, rect.height() - 3.0));
            let picked = self.sel.markers().contains(m.id);
            let line = if picked { theme::selected() } else { theme::marker() };
            p.rect_stroke(flag, 2.0, Stroke::new(1.0, line), StrokeKind::Inside);
            let inside = p.with_clip_rect(flag.intersect(rect));
            inside.galley(pos2(x + 4.0, flag.center().y - g.size().y * 0.5), g, theme::marker());
            let id = ui.id().with(("marker", m.id.get()));
            let resp = ui.interact(flag, id, Sense::click_and_drag());
            let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
            crate::a11y::button(&resp, format!("Marker {}", m.name));
            out.extend(self.pick(&resp, m.id, m.at));
            out.extend(self.side(ui, rect, canvas, &resp, m.id, m.at));
            self.menu(rect, &resp, m.id, false, &mut out);
        }

        let x = x_of(self.playhead);
        if rect.x_range().contains(x) {
            p.line_segment([pos2(x, rect.min.y), pos2(x, rect.max.y)], Stroke::new(1.5, theme::playhead()));
        }
        if let Some(told) = self.told {
            self.show_told(&p, rect, &all, told);
        }
        out
    }

    /// What the song goes on with: a frame round that section, and beside the playhead,
    /// where whoever plays is looking, what it is and how long until then.
    fn show_told(&self, p: &egui::Painter, rect: Rect, all: &[Section], told: applause_session::Going) {
        let x_of = |t: MusicalTime| rect.min.x + self.view.x_of(t);
        let to = told.to.and_then(|to| all.iter().find(|s| s.start == to));
        if let Some(s) = to {
            let block = Rect::from_x_y_ranges(x_of(s.start)..=x_of(s.end), rect.y_range());
            let line = Stroke::new(2.0, theme::playhead());
            p.rect_stroke(block.shrink2(vec2(0.5, 1.0)), 2.0, line, StrokeKind::Inside);
        }
        let left = (told.at - self.playhead).at_least_zero();
        let bars = (left.0 as f64 / self.doc.tempo.ticks_per_bar(self.playhead).0 as f64 - 0.02).ceil().max(1.0);
        let when = format!("in {}", applause_edit::many(bars as usize, "bar"));
        let words = match to {
            Some(_) if told.stays => "stays here".to_string(),
            Some(s) => format!("{} {when}", said(s)),
            None => format!("stops {when}"),
        };
        let ink = crate::faces::ink(theme::playhead());
        let g = p.layout_no_wrap(words, FontId::proportional(10.5), ink);
        let size = vec2(g.size().x + 8.0, rect.height() - 2.0);
        let x = x_of(self.playhead).clamp(rect.min.x, rect.max.x);
        let left = if x + size.x > rect.max.x { x - size.x } else { x };
        let chip = Rect::from_min_size(pos2(left, rect.min.y + 1.0), size);
        p.rect_filled(chip, 2.0, theme::playhead());
        p.galley(pos2(left + 4.0, chip.center().y - g.size().y * 0.5), g, ink);
    }

    /// The lane where there is no section: a click goes there, and two put a
    /// marker there.
    fn empty(&self, ui: &Ui, rect: Rect) -> Vec<Intent> {
        let mut out = Vec::new();
        let lane = ui.interact(rect, ui.id().with("sections-lane"), Sense::click());
        crate::a11y::button(&lane, "Sections");
        if self.doc.markers.is_empty() {
            let ink = theme::text_dim().gamma_multiply(0.7);
            let words = "Double-click where a part of the song begins to name it";
            let p = ui.painter_at(rect);
            let at = pos2(rect.min.x + 6.0, rect.center().y);
            p.text(at, egui::Align2::LEFT_CENTER, words, FontId::proportional(10.0), ink);
        }
        let Some(pos) = lane.interact_pointer_pos() else {
            return out;
        };
        let at = self.view.tick_at(pos.x - rect.min.x).max(MusicalTime::ZERO);
        if lane.twice() {
            out.extend(self.begin(self.bar_line(ui, at)));
        } else if lane.clicked() {
            out.push(Intent::Live(TransientCommand::Locate { at }));
        }
        out
    }

    /// The bar line nearest to `at`, or `at` itself with Alt.
    fn bar_line(&self, ui: &Ui, at: MusicalTime) -> MusicalTime {
        let tempo = &self.doc.tempo;
        let bar = tempo.start_of_bar(tempo.bar_beat_at(at).bar);
        let next = tempo.next_bar(at);
        match ui.input(|i| i.modifiers.alt) {
            true => at,
            false if at - bar <= next - at => bar,
            false => next,
        }
    }

    /// Ask for the name of a section that begins at `at`.
    fn begin(&self, at: MusicalTime) -> [Intent; 2] {
        [
            Intent::Live(TransientCommand::Locate { at }),
            Intent::act("marker.add-at-playhead"),
        ]
    }

    /// A click on a marker selects it and goes there. Selecting is what makes
    /// "Rename Marker…" mean this one.
    fn pick(&self, resp: &Response, marker: MarkerId, at: MusicalTime) -> Vec<Intent> {
        if !resp.clicked() {
            return Vec::new();
        }
        vec![self.picked(marker), Intent::Live(TransientCommand::Locate { at })]
    }

    fn picked(&self, marker: MarkerId) -> Intent {
        let mut sel = self.sel.clone();
        sel.select_marker(marker);
        Intent::cursor(Edit::Selection(sel))
    }

    #[allow(clippy::too_many_arguments)]
    fn section(
        &self,
        ui: &Ui,
        rect: Rect,
        canvas: Rect,
        block: Rect,
        all: &[Section],
        s: &Section,
        ids: &mut IdAlloc,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let key = s.marker.map_or(0, |m| m.get());
        let shown = block.shrink2(vec2(0.5, 1.0)).intersect(rect);
        let resp = ui.interact(shown, ui.id().with(("section", key)), Sense::click_and_drag());
        let name = said(s);
        crate::a11y::button(&resp, format!("Marker {name}"));

        let dragged = resp.dragged() || resp.drag_stopped();
        let going = dragged.then(|| self.going(ui, rect, all)).flatten();
        let picked = s.marker.is_some_and(|m| self.sel.markers().contains(m));
        paint(&ui.painter_at(rect), block, rect, s, picked, resp.hovered());

        let pointed = resp.interact_pointer_pos().map(|p| self.view.tick_at(p.x - rect.min.x));
        let line = pointed.map(|at| self.bar_line(ui, at)).filter(|at| (s.start < *at) && *at < s.end);
        if let (true, Some(at)) = (resp.twice(), line) {
            // Further along in it another part of the song begins.
            out.extend(self.begin(at));
        } else if resp.twice() && s.marker.is_none() {
            // What comes before the first has no name yet, and is given one.
            out.extend(self.begin(s.start));
        } else if resp.twice() {
            out.extend(s.marker.map(|m| self.picked(m)));
            out.push(Intent::act("section.select"));
        } else if let (true, Some(m)) = (resp.clicked(), s.marker) {
            out.extend(self.pick(&resp, m, s.start));
        } else if resp.clicked() {
            out.push(Intent::Live(TransientCommand::Locate { at: s.start }));
        }
        if let Some(going) = going {
            if resp.dragged() {
                ui.data_mut(|d| d.insert_temp(carried_key(ui), true));
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                self.show_going(ui, rect, canvas, s, all, going);
            }
            if resp.drag_stopped() && !crate::keys::abandoned(ui.ctx()) {
                out.extend(self.put(s, going, ids));
            }
        }
        let first = if s.marker.is_some() { "select" } else { "name" };
        let resp = resp.on_hover_text(format!(
            "{name}: {}\nDrag to move this part of the song; double-click its first bar to {first} it, \
             and further along to begin another part there",
            applause_edit::actions::edit::in_words(&self.doc.tempo, (s.start, s.end)),
        ));

        // The side is on top of the block.
        if let Some(m) = s.marker.filter(|_| rect.x_range().contains(block.min.x)) {
            self.menu(rect, &resp, m, true, &mut out);
            let side = block.with_max_x(block.min.x + EDGE_W.min(block.width() * 0.4));
            let side = ui
                .interact(side, ui.id().with(("section-side", key)), Sense::click_and_drag())
                .on_hover_cursor(CursorIcon::ResizeHorizontal);
            out.extend(self.pick(&side, m, s.start));
            out.extend(self.side(ui, rect, canvas, &side, m, s.start));
            self.menu(rect, &side, m, true, &mut out);
        } else if let Some(m) = s.marker {
            self.menu(rect, &resp, m, true, &mut out);
        }
        out
    }

    /// Which boundary between sections the pointer is nearest to.
    fn going(&self, ui: &Ui, rect: Rect, all: &[Section]) -> Option<Going> {
        let (pos, copy) = ui.input(|i| (i.pointer.latest_pos(), i.modifiers.shift));
        let x = pos?.x - rect.min.x;
        let ends = all.iter().map(|s| s.start).chain(all.last().map(|s| s.end));
        let far = |t: &MusicalTime| (self.view.x_of(*t) - x).abs();
        let before = ends.min_by(|a, b| far(a).total_cmp(&far(b)))?;
        Some(Going { before, copy })
    }

    /// The section where it is going: a line down the tracks, its block at the
    /// hand, and in words.
    fn show_going(
        &self,
        ui: &Ui,
        rect: Rect,
        canvas: Rect,
        s: &Section,
        all: &[Section],
        going: Going,
    ) {
        hold::say(ui, rect, &[COPY]);
        let both = rect.union(canvas);
        let p = ui.painter_at(both);
        let x_of = |t: MusicalTime| rect.min.x + self.view.x_of(t);
        let own = Rect::from_x_y_ranges(x_of(s.start)..=x_of(s.end), canvas.y_range());
        let wash = tint(&s.name);
        p.rect_filled(own.intersect(canvas), 0.0, wash.gamma_multiply(0.18));
        let stays = !going.copy && (going.before == s.start || going.before == s.end);
        if !stays {
            let x = x_of(going.before);
            let line = Stroke::new(2.0, theme::selected());
            p.line_segment([pos2(x, rect.min.y), pos2(x, canvas.max.y)], line);
        }
        let Some(at) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
        let ghost = Rect::from_x_y_ranges(x_of(s.start)..=x_of(s.end), rect.y_range());
        let ghost = ghost.translate(vec2(at.x - from.x, 0.0));
        paint(&ui.painter_at(rect), ghost, rect, s, false, true);
        p.rect_stroke(ghost, 2.0, Stroke::new(1.0, theme::selected()), StrokeKind::Inside);
        let name = said(s);
        let next = all.iter().find(|o| o.start == going.before).map(said);
        let words = match (stays, next) {
            (true, _) => format!("{name} stays"),
            (_, Some(next)) if going.copy => format!("a copy of {name}, before {next}"),
            (_, None) if going.copy => format!("a copy of {name}, at the end"),
            (_, Some(next)) => format!("{name}, before {next}"),
            (_, None) => format!("{name}, at the end"),
        };
        crate::beside::show(ui, both, at, &words);
    }

    fn put(&self, s: &Section, going: Going, ids: &mut IdAlloc) -> Vec<Intent> {
        let samples = |t| self.doc.tempo.ticks_to_samples(t, self.rate);
        let span = (s.start, s.end);
        let (cmds, held) = match going.copy {
            true => sections::copy(self.doc, span, going.before, ids, samples),
            false => (sections::rearrange(self.doc, span, going.before, ids, samples), s.marker),
        };
        if cmds.is_empty() {
            return Vec::new();
        }
        let mut out = vec![Intent::Command(cmds)];
        out.extend(held.map(|m| self.picked(m)));
        out
    }

    /// A marker dragged by itself, which previews and commits once, like a
    /// clip. Anchored on the tick the press started at, so that one held by its
    /// far end does not jump.
    fn side(
        &self,
        ui: &Ui,
        rect: Rect,
        canvas: Rect,
        resp: &Response,
        marker: MarkerId,
        was: MusicalTime,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let key = resp.id.with("from");
        let tick = |x: f32| self.snap.nearest(self.view.tick_at(x - rect.min.x));
        if resp.drag_started() {
            // `press_origin`, not the pointer, which has already moved past the
            // drag threshold.
            if let Some(origin) = ui.input(|i| i.pointer.press_origin()) {
                let from = self.view.tick_at(origin.x - rect.min.x);
                ui.data_mut(|d| d.insert_temp(key, from.0));
            }
        }
        let from: Option<i64> = ui.data(|d| d.get_temp(key));
        let (Some(pos), Some(from)) = (resp.interact_pointer_pos(), from) else {
            return out;
        };
        let at = (was + tick(pos.x) - self.snap.nearest(MusicalTime(from))).max(MusicalTime::ZERO);
        if resp.dragged() {
            ui.data_mut(|d| d.insert_temp(carried_key(ui), true));
            hold::say(ui, rect, &[FREE]);
            let x = rect.min.x + self.view.x_of(at);
            let both = rect.union(canvas);
            let line = Stroke::new(1.5, theme::selected());
            ui.painter_at(both).line_segment([pos2(x, rect.min.y), pos2(x, canvas.max.y)], line);
            crate::beside::show(ui, both, pos, &crate::punch::place(&self.doc.tempo, at));
        }
        if resp.drag_stopped() {
            ui.data_mut(|d| d.remove_temp::<i64>(key));
            if at != was && !crate::keys::abandoned(ui.ctx()) {
                out.push(Intent::Command(vec![MarkerCommand::Move { id: marker, at }.into()]));
            }
        }
        out
    }

    /// The verbs about a marker and the section it begins. Each runs through
    /// the registry, like its menu row and palette entry.
    fn menu(
        &self,
        rect: Rect,
        resp: &Response,
        marker: MarkerId,
        section: bool,
        out: &mut Vec<Intent>,
    ) {
        // Where the press was, kept while the menu is open.
        let key = resp.id.with("menu-at");
        if resp.secondary_clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let at = self.view.tick_at(pos.x - rect.min.x);
                resp.ctx.data_mut(|d| d.insert_temp(key, at.0));
            }
        }
        let mut begin = None;
        let mut also = Vec::new();
        resp.context_menu(|ui| {
            let mut row = |ui: &mut Ui, label: &str, id: &'static str| {
                if offer::row(ui, label, id) {
                    // The selection first: these verbs act on it.
                    out.push(self.picked(marker));
                    out.push(Intent::act(id));
                }
            };
            row(ui, "Rename…", "marker.rename-selected");
            if section {
                if ui.button("New Section Here…").clicked() {
                    let at = ui.data(|d| d.get_temp(key)).unwrap_or_default();
                    begin = Some(self.begin(self.bar_line(ui, MusicalTime(at))));
                    ui.close();
                }
                ui.separator();
                row(ui, "Select This Section", "section.select");
                row(ui, "Loop This Section", "section.loop");
                row(ui, "Duplicate Section", "section.duplicate");
                row(ui, "Make a Song of a Loop…", "section.make-song");
                row(ui, "Another Key…", "section.change-key");
                ui.menu_button("While the Song Plays", |ui| {
                    row(ui, "Go On to This Section", "section.go-here");
                    row(ui, "Stay in the Section That Plays", "section.stay");
                    row(ui, "Stop After the Section That Plays", "section.stop-after");
                    if offer::tick(ui, "Leave a Section at the Next Bar", "section.leave-at-bar") {
                        also.push(Intent::act("section.leave-at-bar"));
                    }
                    if ui.button("Teach a Pad to Go Here…").on_hover_text(crate::looper::TEACH).clicked() {
                        let all = sections::sections(self.doc);
                        let which = all.iter().position(|s| s.marker == Some(marker));
                        also.extend(which.map(|i| crate::looper::teach(Does::Section(i))));
                        ui.close();
                    }
                });
                row(ui, "Move Section Earlier", "section.move-earlier");
                row(ui, "Move Section Later", "section.move-later");
                row(ui, "Delete Section and Its Time", "section.delete");
            }
            ui.separator();
            row(ui, "Move to Playhead", "marker.move-selected-to-playhead");
            let remove = if section { "Remove Only Its Name" } else { "Remove" };
            row(ui, remove, "marker.remove-selected");
            if section {
                ui.separator();
                row(ui, "Hide the Song Sections", "view.toggle-sections");
            }
        });
        out.extend(begin.into_iter().flatten());
        out.extend(also);
    }
}

/// What a section is called, also one without a name.
fn said(s: &Section) -> String {
    match s.marker {
        Some(_) => s.name.clone(),
        None => "the beginning".into(),
    }
}

fn paint(p: &egui::Painter, block: Rect, rect: Rect, s: &Section, picked: bool, over: bool) {
    let r = block.shrink2(vec2(0.5, 1.0));
    let fill = match s.marker {
        Some(_) => tint(&s.name),
        None => theme::row(),
    };
    let fill = if over { fill.lerp_to_gamma(Color32::WHITE, 0.12) } else { fill };
    p.rect_filled(r.intersect(rect), 2.0, fill);
    if s.marker.is_some() {
        p.rect_filled(r.with_max_x(r.min.x + 2.0), 1.0, theme::marker());
    }
    if picked {
        p.rect_stroke(r.intersect(rect), 2.0, Stroke::new(1.5, theme::selected()), StrokeKind::Inside);
    }
    // The name stays in sight for as long as the section is.
    let from = r.min.x.max(rect.min.x) + 5.0;
    let room = r.max.x.min(rect.max.x) - from - 2.0;
    if room >= 8.0 {
        let ink = crate::faces::ink(fill);
        let g = p.layout_no_wrap(s.name.clone(), FontId::proportional(10.5), ink);
        let clip = Rect::from_x_y_ranges(from..=from + room, rect.y_range());
        let at = pos2(from, r.center().y - g.size().y * 0.5);
        p.with_clip_rect(clip.intersect(rect)).galley(at, g, ink);
    }
}

/// What the parts of a song are usually called, in the order they come, each with the
/// colour it has.
const USUAL: [(&str, usize); 9] = [
    ("Intro", 5),
    ("Verse", 7),
    ("Pre-Chorus", 9),
    ("Chorus", 1),
    ("Bridge", 4),
    ("Solo", 0),
    ("Break", 10),
    ("Drop", 2),
    ("Outro", 8),
];

/// The usual names to press, under the field that asks what a part is called. The one
/// that was.
pub(crate) fn usual(ui: &mut Ui) -> Option<&'static str> {
    let mut picked = None;
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for (name, _) in USUAL {
            let fill = tint(name);
            let text = egui::RichText::new(name).color(crate::faces::ink(fill));
            if ui.add(egui::Button::new(text).fill(fill).small()).clicked() {
                picked = Some(name);
            }
        }
    });
    picked
}

/// The colour of a name: the same for all of one name, and for *Verse 1* and
/// *Verse 2*.
pub(crate) fn tint(name: &str) -> Color32 {
    let word = name.trim_end_matches(|c: char| !c.is_alphabetic()).to_lowercase();
    // The last of the colours is grey, which is no colour to know one by.
    let colours = &SWATCHES[..SWATCHES.len() - 1];
    // The usual ones each have their own; any other falls where it falls.
    if let Some((_, i)) = USUAL.iter().find(|(usual, _)| usual.eq_ignore_ascii_case(&word)) {
        return theme::rgb(colours[*i].1);
    }
    let hash = word.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let (_, colour) = colours[((hash ^ (hash >> 15)) as usize) % colours.len()];
    theme::rgb(colour)
}

#[cfg(test)]
mod tests {
    use super::tint;

    #[test]
    fn the_same_part_has_the_same_colour_whatever_its_number() {
        assert_eq!(tint("Verse 1"), tint("verse 2"));
        assert_eq!(tint("Chorus"), tint("Chorus "));
        let usual = ["Intro", "Verse", "Chorus", "Bridge", "Outro"];
        let mut all: Vec<_> = usual.iter().map(|n| tint(n)).collect();
        all.sort_by_key(|c| c.to_array());
        all.dedup();
        assert_eq!(all.len(), usual.len(), "the usual five can be told apart");
    }
}
