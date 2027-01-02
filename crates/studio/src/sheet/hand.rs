//! The pointer on a sheet.
//!
//! A press on a note takes it, as in the roll: it sounds while it is held, a
//! click selects it, a drag moves everything selected up or down the staff by
//! the step, and a right-click erases it. A drag from nowhere is a rubber
//! band. A click on nothing puts the playhead there, or while notes are being
//! written, a note.

use applause_edit::action::Edit;
use applause_edit::ops::{notes as ops_notes, score as ops_score};
use applause_edit::score::engrave::{y_of, HeadAt};
use applause_edit::score::{clip_of, kit, kit_of, note_of, Bar, Clef, NoteRef};
use applause_edit::{Focus, PianoTarget, Selection};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::note::NoteCommand;
use applause_model::transport::TransientCommand;
use applause_session::Audition;
use applause_time::MusicalTime;
use egui::{pos2, CursorIcon, PointerButton, Pos2, Rect, Response, Stroke, Ui};

use super::font::Pen;
use super::plan::Placed;
use super::write::Writer;
use super::{paint, Page, Spot, State};
use crate::intent::Intent;
use crate::theme;

/// How long a click lets a note sound, in seconds.
const ONE_SHOT: f64 = 0.25;

/// What a drag took hold of.
#[derive(Clone, Debug, Default)]
pub(super) enum Grab {
    #[default]
    None,
    /// The selected notes, by one of them: where it was pressed.
    Notes { lead: Lead, y: f32 },
    /// A number of the tablature, to another string.
    String { lead: Lead, from: u8 },
    /// A rubber band, from a place on the canvas with the scrolling taken out,
    /// and the notes selected before it.
    Band { from: Pos2, kept: Selection },
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Lead {
    id: NoteRef,
    track: TrackId,
    pitch: u8,
    at: i64,
    velocity: f32,
}

/// A notehead under the pointer.
struct Hit {
    head: HeadAt,
    track: TrackId,
    /// When it is written, in the song.
    at: i64,
    /// It was its number in the tablature, on this string.
    string: Option<u8>,
}

/// A place a note could be written.
struct Slot {
    line: usize,
    staff: usize,
    at: i64,
    x: f32,
    pos: i16,
}

impl Page<'_> {
    /// A press on the ruler or among the chords: the playhead goes there.
    pub(super) fn locate(&self, ui: &Ui, spot: &Spot) -> Vec<Intent> {
        if self.pages {
            return Vec::new();
        }
        let strip = Rect::from_min_max(self.ruler.min, self.chords.max);
        let resp = ui.interact(
            strip,
            crate::pane::id(("sheet-ruler", self.whole)),
            egui::Sense::click_and_drag(),
        );
        crate::a11y::button(&resp, "Sheet ruler");
        let pressed = resp.clicked() || resp.dragged_by(PointerButton::Primary);
        let Some(p) = resp.interact_pointer_pos().filter(|_| pressed) else {
            return Vec::new();
        };
        let line = spot.lines.first();
        (line.and_then(|l| l.tick_at(p.x - spot.canvas.min.x, spot.score.bars(), spot.sp)))
            .map(go)
            .into_iter()
            .collect()
    }

    pub(super) fn hand(
        &self,
        ui: &Ui,
        resp: &Response,
        spot: &mut Spot,
        state: &mut State,
        ids: &mut IdAlloc,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let mods = ui.input(|i| i.modifiers);
        let many = mods.shift || mods.command;

        if let Some(p) = resp.hover_pos().filter(|_| !resp.dragged()) {
            match self.hit(spot, p) {
                Some(h) => {
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                    let say = self.describe(spot, &h);
                    resp.clone().on_hover_text_at_pointer(say);
                }
                None if state.writing => self.offer(ui, spot, state, p),
                None => {}
            }
        }

        // A press anywhere gives the sheet the keyboard.
        if resp.drag_started() || resp.clicked() || resp.secondary_clicked() {
            let hit = (resp.interact_pointer_pos()).and_then(|p| self.hit(spot, p));
            let target = hit.map(|h| PianoTarget {
                track: h.track,
                clip: clip_of(h.head.id),
            });
            if let Some(t) = target.filter(|t| self.focus != Focus::Piano(*t)) {
                out.push(Intent::cursor(Edit::Focus(Focus::Piano(t))));
            }
        }

        if resp.secondary_clicked() {
            let hit = (resp.interact_pointer_pos()).and_then(|p| self.hit(spot, p));
            if let Some(h) = hit {
                let gone = NoteCommand::Remove {
                    track: h.track,
                    clip: clip_of(h.head.id),
                    note: note_of(h.head.id),
                };
                out.push(Intent::Command(vec![gone.into()]));
            }
            return out;
        }

        if resp.drag_started_by(PointerButton::Primary) {
            // Where the button went down, not where the pointer had to get to
            // for it to be a drag.
            if let Some(p) = ui.input(|i| i.pointer.press_origin()) {
                spot.grab = match self.hit(spot, p) {
                    Some(h) => {
                        if !self.selected(h.head.id) {
                            out.push(self.select(&h, many));
                        }
                        let lead = self.lead(&h);
                        match h.string {
                            Some(from) => Grab::String { lead, from },
                            None => Grab::Notes { lead, y: p.y },
                        }
                    }
                    None => Grab::Band {
                        from: p + egui::vec2(0.0, spot.scroll),
                        kept: match many {
                            true => self.sel.clone(),
                            false => {
                                let mut s = self.sel.clone();
                                s.clear_notes();
                                s
                            }
                        },
                    },
                };
            }
        }

        let Some(p) = resp.interact_pointer_pos() else {
            spot.grab = Grab::None;
            return out;
        };
        match spot.grab.clone() {
            Grab::None => {
                let hit = self.hit(spot, p);
                if let Some(h) = hit.as_ref().filter(|_| resp.is_pointer_button_down_on()) {
                    let lead = self.lead(h);
                    out.push(Intent::Audition(lead.sound(lead.pitch)));
                }
                if resp.clicked() {
                    out.extend(self.click(ui, spot, state, ids, hit, p, many));
                }
            }
            Grab::Notes { lead, y } => {
                let by = ((y - p.y) / (spot.sp * 0.5)).round() as i32;
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let map = kit_of(self.doc, self.heard, lead.track);
                let at = MusicalTime(lead.at);
                let pitch = ops_score::stepped(self.heard, map.as_ref(), at, lead.pitch, by);
                out.push(Intent::Audition(lead.sound(pitch)));
                self.drag(ui, spot, lead, by, pitch);
                if resp.drag_stopped() {
                    spot.grab = Grab::None;
                    let groups = ops_notes::of(self.doc, self.sel);
                    let cmds = ops_score::step(self.doc, &groups, by, self.heard);
                    if by != 0 && !cmds.is_empty() {
                        out.push(Intent::Command(cmds));
                    }
                }
            }
            Grab::String { lead, from } => {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                out.push(Intent::Audition(lead.sound(lead.pitch)));
                let to = self.string_at(spot, lead, p);
                if let Some((at, _, fret)) = to {
                    self.moved(ui, spot, at, fret);
                }
                if resp.drag_stopped() {
                    spot.grab = Grab::None;
                    let to = to.filter(|(_, s, fret)| *s != from && fret.is_some());
                    if let Some((_, string, _)) = to {
                        let set = NoteCommand::SetString {
                            track: lead.track,
                            clip: clip_of(lead.id),
                            note: note_of(lead.id),
                            string: Some(string),
                        };
                        out.push(Intent::Command(vec![set.into()]));
                    }
                }
            }
            Grab::Band { from, kept } => {
                let band = Rect::from_two_pos(from - egui::vec2(0.0, spot.scroll), p);
                let painter = ui.painter_at(spot.canvas);
                painter.rect_filled(band, 0.0, theme::selected().gamma_multiply(0.12));
                let edge = Stroke::new(1.0, theme::selected());
                painter.rect_stroke(band, 0.0, edge, egui::StrokeKind::Inside);
                let mut sel = kept;
                for (at, _, h) in spot.heads() {
                    if band.contains(at) && self.live(h.id) {
                        sel.add_note(clip_of(h.id), note_of(h.id));
                    }
                }
                if &sel != self.sel {
                    out.push(Intent::cursor(Edit::Selection(sel)));
                }
                if resp.drag_stopped() {
                    spot.grab = Grab::None;
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn click(
        &self,
        ui: &Ui,
        spot: &Spot,
        state: &mut State,
        ids: &mut IdAlloc,
        hit: Option<Hit>,
        p: Pos2,
        many: bool,
    ) -> Vec<Intent> {
        let until = ui.input(|i| i.time) + ONE_SHOT;
        if let Some(h) = hit {
            let lead = self.lead(&h);
            state.shot = Some((lead.sound(lead.pitch), until));
            return vec![self.select(&h, many)];
        }
        if state.writing {
            let Some(s) = self.slot(spot, state, p) else {
                return Vec::new();
            };
            let staff = &spot.frame.staves[s.staff];
            let pitch = self.pitch_at(staff.track, staff.clef, s.pos, s.at);
            let mut writer = Writer {
                doc: self.doc,
                heard: self.heard,
                sel: self.sel,
                ids,
                state,
                open: self.open,
                swing: spot.score.swing(),
                until,
            };
            return writer.put(staff.track, s.at, pitch, many);
        }
        let mut out = Vec::new();
        if !many && self.sel.note_count() > 0 {
            let mut sel = self.sel.clone();
            sel.clear_notes();
            out.push(Intent::cursor(Edit::Selection(sel)));
        }
        let line = self.line_at(spot, p);
        let at = line.and_then(|l| {
            spot.lines[l].tick_at(p.x - spot.canvas.min.x, spot.score.bars(), spot.sp)
        });
        out.extend(at.map(go));
        out
    }

    /// A note that a click struck, for as long as it lasts.
    pub(super) fn shot(&self, ui: &Ui, state: &mut State) -> Option<Intent> {
        let (sound, until) = state.shot?;
        let left = until - ui.input(|i| i.time);
        if left <= 0.0 {
            state.shot = None;
            return None;
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(left));
        Some(Intent::Audition(sound))
    }

    // -- what is under the pointer -----------------------------------------

    /// Which line of music is nearest.
    fn line_at(&self, spot: &Spot, p: Pos2) -> Option<usize> {
        let each = spot.frame.height * spot.sp;
        let far = |y: f32| (spot.canvas.min.y + y + each * 0.5 - p.y).abs();
        (0..spot.lines.len()).min_by(|a, b| far(spot.lines[*a].y).total_cmp(&far(spot.lines[*b].y)))
    }

    fn hit(&self, spot: &Spot, p: Pos2) -> Option<Hit> {
        if !spot.canvas.contains(p) {
            return None;
        }
        let sp = spot.sp;
        let line = &spot.lines[self.line_at(spot, p)?];
        let x = p.x - spot.canvas.min.x;
        let placed = line.bar_at(x)?;
        let mut best: Option<(f32, Hit)> = None;
        for (s, ink) in placed.laid.staves.iter().enumerate() {
            let top = spot.top(line, s);
            for h in ink.heads.iter().filter(|h| self.live(h.id)) {
                let dx = (placed.x + h.x * sp - x).abs() / sp - h.w * 0.5;
                let dy = (top + h.y * sp - p.y).abs() / sp;
                if dx > 0.25 || dy > 0.62 {
                    continue;
                }
                let d = dx.max(0.0) + dy;
                if best.as_ref().is_none_or(|(b, _)| d < *b) {
                    let hit = Hit {
                        head: *h,
                        track: spot.frame.staves[s].track,
                        at: spot.score.bars()[placed.bar].at + h.at,
                        string: None,
                    };
                    best = Some((d, hit));
                }
            }
        }
        for n in spot.numbers(line).filter(|n| self.live(n.head.id)) {
            let (dx, dy) = ((n.at.x - p.x).abs() / sp, (n.at.y - p.y).abs() / sp);
            let d = dx + dy;
            if dx < 0.9 && dy < 0.75 && best.as_ref().is_none_or(|(b, _)| d < *b) {
                let hit = Hit {
                    head: *n.head,
                    track: n.group.track,
                    at: spot.score.bars()[n.bar].at + n.head.at,
                    string: Some(n.place.string),
                };
                best = Some((d, hit));
            }
        }
        best.map(|(_, h)| h)
    }

    /// The string of a note's tablature that is nearest to the pointer: where its
    /// number would stand there, which string, and the fret, if it has the note.
    fn string_at(&self, spot: &mut Spot, lead: Lead, p: Pos2) -> Option<(Pos2, u8, Option<u8>)> {
        let neck = spot.score.neck(lead.track)?;
        let line = &spot.lines[self.line_at(spot, p)?];
        let all = spot.lines.iter().flat_map(|l| spot.numbers(l));
        let x = all.into_iter().find(|n| n.head.id == lead.id)?.at.x;
        let g = spot.frame.groups.iter().find(|g| g.track == lead.track)?;
        let far = |s: &usize| (spot.string(line, g, *s) - p.y).abs();
        let s = (0..neck.strings()).min_by(|a, b| far(a).total_cmp(&far(b)))?;
        Some((pos2(x, spot.string(line, g, s)), s as u8, neck.there(s, lead.pitch)))
    }

    /// A number where a drag has got it to. A string without the note says so.
    fn moved(&self, ui: &Ui, spot: &Spot, at: Pos2, fret: Option<u8>) {
        let p = ui.painter_at(spot.canvas);
        let (says, ink) = match fret {
            Some(f) => (f.to_string(), theme::note_selected()),
            None => ("–".to_string(), theme::meter_clip()),
        };
        let font = egui::FontId::proportional(spot.sp * 1.75);
        let galley = p.layout_no_wrap(says, font, ink);
        let r = Rect::from_center_size(at, galley.size() + egui::vec2(6.0, 2.0));
        p.rect_filled(r, 3.0, theme::row_focus());
        p.rect_stroke(r, 3.0, Stroke::new(1.0, ink), egui::StrokeKind::Inside);
        p.galley(at - galley.size() * 0.5, galley, ink);
    }

    fn lead(&self, h: &Hit) -> Lead {
        let (clip, note) = (clip_of(h.head.id), note_of(h.head.id));
        let velocity = (self.doc.track(h.track))
            .and_then(|t| t.clips.iter().find(|c| c.id == clip))
            .and_then(|c| c.notes.iter().find(|n| n.id == note))
            .map_or(crate::piano::DEFAULT_VELOCITY, |n| n.velocity);
        Lead {
            id: h.head.id,
            track: h.track,
            pitch: h.head.pitch,
            at: h.at,
            velocity,
        }
    }

    fn select(&self, h: &Hit, many: bool) -> Intent {
        let (clip, note) = (clip_of(h.head.id), note_of(h.head.id));
        let mut sel = self.sel.clone();
        match many {
            true => sel.toggle_note(clip, note),
            false => {
                // In the whole score the clip comes along, so that the piano
                // roll opens on what was clicked.
                if self.whole && !sel.clips().contains(clip) {
                    sel.select_clip(h.track, clip);
                }
                sel.clear_notes();
                sel.select_note(clip, note);
            }
        }
        Intent::cursor(Edit::Selection(sel))
    }

    /// What a note is, in words.
    fn describe(&self, spot: &Spot, h: &Hit) -> String {
        let drum = kit_of(self.doc, self.heard, h.track)
            .and_then(|map| map[h.head.pitch.min(127) as usize])
            .map(|p| p.name().to_string());
        let name = drum.unwrap_or_else(|| applause_edit::ops::notes::pitch_name(h.head.pitch));
        let bars = spot.score.bars();
        let b = &bars[applause_edit::score::metre::bar_at(bars, h.at)];
        let beat = (b.metre.beats.iter())
            .rposition(|x| x.at <= h.at - b.at)
            .map_or(1, |i| i + 1);
        let group = spot.frame.groups.iter().find(|g| g.track == h.track);
        let tab = group.and_then(|g| g.tab.as_ref());
        let fret = match (tab, spot.score.place(h.track, h.head.id)) {
            (None, _) => String::new(),
            (Some(t), Some(p)) => {
                let string = t.names.len() - p.string as usize;
                format!("\nstring {string}, {}", match p.fret {
                    0 => "open".to_string(),
                    n => format!("fret {n}"),
                })
            }
            (Some(_), None) => "\nnot to be had on these strings".into(),
        };
        format!("{name}\nbar {}, beat {beat}{fret}", b.n)
    }

    // -- writing -----------------------------------------------------------

    /// The place a note would go if the pointer were clicked here.
    fn slot(&self, spot: &Spot, state: &State, p: Pos2) -> Option<Slot> {
        let l = self.line_at(spot, p)?;
        let line = &spot.lines[l];
        let y = (p.y - spot.canvas.min.y - line.y) / spot.sp;
        if spot.frame.in_tab(y) {
            return None;
        }
        let staff = spot.frame.nearest(y)?;
        let pos = 8 - ((p.y - spot.top(line, staff)) / (spot.sp * 0.5)).round() as i16;
        let x = p.x - spot.canvas.min.x;
        let placed = line.bar_at(x)?;
        let b = &spot.score.bars()[placed.bar];
        let at = b.at + within(placed, b, (x - placed.x) / spot.sp, state.length.grid());
        Some(Slot {
            line: l,
            staff,
            at,
            x: placed.x + placed.laid.x_of(at - b.at) * spot.sp,
            pos: pos.clamp(-12, 20),
        })
    }

    /// The note a place on a staff stands for, in the key there.
    fn pitch_at(&self, track: TrackId, clef: Clef, pos: i16, at: i64) -> u8 {
        if let Some(map) = kit_of(self.doc, self.heard, track) {
            return kit::drum_at(&map, pos).unwrap_or(38);
        }
        let (fifths, _, _) = ops_score::harmony_at(self.heard, MusicalTime(at));
        ops_score::on_step(clef.bottom() + pos, 0, fifths)
    }

    /// Show where a click would write.
    fn offer(&self, ui: &Ui, spot: &Spot, state: &State, p: Pos2) {
        let Some(s) = self.slot(spot, state, p) else {
            return;
        };
        let top = spot.top(&spot.lines[s.line], s.staff);
        let at = pos2(spot.canvas.min.x + s.x, top + y_of(s.pos) * spot.sp);
        let mut pen = Pen::new(ui.painter_at(spot.canvas), spot.sp);
        let clef = spot.frame.staves[s.staff].clef;
        paint::ghost(&mut pen, at, s.pos, top, None, clef);
    }

    /// The selected notes where a drag has got them to.
    fn drag(&self, ui: &Ui, spot: &Spot, lead: Lead, by: i32, pitch: u8) {
        if by == 0 {
            return;
        }
        let mut pen = Pen::new(ui.painter_at(spot.canvas), spot.sp);
        for line in &spot.lines {
            for p in &line.bars {
                for (s, ink) in p.laid.staves.iter().enumerate() {
                    let top = spot.top(line, s);
                    for h in ink.heads.iter().filter(|h| self.selected(h.id)) {
                        let pos = h.pos + by as i16;
                        let x = spot.canvas.min.x + p.x + h.x * spot.sp;
                        let at = pos2(x, top + y_of(pos) * spot.sp);
                        let clef = spot.frame.staves[s].clef;
                        paint::ghost(&mut pen, at, pos, top, Some(h), clef);
                        if h.id == lead.id && !h.tied_in {
                            let name = applause_edit::ops::notes::pitch_name(pitch);
                            let font = egui::FontId::proportional(12.0);
                            let g = pen.painter().layout_no_wrap(name, font, theme::selected());
                            let at = at + egui::vec2(spot.sp * 1.4, -g.size().y * 0.5);
                            let back = Rect::from_min_size(at, g.size()).expand(2.0);
                            pen.shape(egui::Shape::rect_filled(back, 2.0, theme::roll_white()));
                            pen.shape(egui::Shape::galley(at, g, theme::selected()));
                        }
                    }
                }
            }
        }
    }
}

impl Lead {
    fn sound(&self, pitch: u8) -> Audition {
        Audition {
            track: self.track,
            pitch,
            velocity: self.velocity,
            channel: 0,
        }
    }
}

/// Where in a bar a note goes that is written at `x`: with the notes already
/// there if it is close to some, and otherwise on the grid.
fn within(placed: &Placed, b: &Bar, x: f32, grid: i64) -> i64 {
    if let Some(at) = placed.laid.column_at(x) {
        return at;
    }
    let at = placed.laid.tick_at(x);
    let last = (b.len - 1) / grid * grid;
    ((at + grid / 2) / grid * grid).min(last)
}

fn go(at: i64) -> Intent {
    Intent::Live(TransientCommand::Locate {
        at: MusicalTime(at),
    })
}
