//! **Notes edited on the timeline**: a track opened up under its clips' names,
//! with a keyboard, the roll's tools and the velocities, on the arrangement's own
//! time axis.
//!
//! It is the same [`Roll`] as the one in the pane, with its keys at the edge of
//! the header column and all of the track's clips in it at once. Any number of
//! tracks can be open, each as tall as it was dragged; the others keep their
//! height. The clips' names stay over the notes, and are the arrangement's, so
//! that a clip is still moved, pulled longer and right-clicked where it is.

use std::collections::BTreeMap;

use egui::{pos2, CursorIcon, Rect, Sense, Ui};

use applause_edit::action::Edit;
use applause_edit::drums::Kit;
use applause_edit::focus::PianoTarget;
use applause_model::clip::ClipCommand;
use applause_model::ids::{ClipId, TrackId};
use applause_model::track::Track;
use applause_time::MusicalTime;

use super::Arrange;
use crate::clicks::Twice as _;
use crate::intent::Intent;
use crate::piano::{LaneView, More, Roll, RollState, KEYS_W};
use crate::rows::{self, Band, Row, TITLES_H};
use crate::theme;

/// How tall the notes of a track are when they are opened, and how far they can
/// be dragged.
pub const NOTES_H: f32 = 240.0;
pub const SPAN: std::ops::RangeInclusive<f32> = 90.0..=900.0;

/// The velocities under them, lower than in a pane.
const LANE_H: f32 = 40.0;
/// What a header needs for its switches, beside the names of drums.
const SWITCHES_W: f32 = 104.0;
/// The names of drums, at their narrowest and widest.
const DRUMS_W: (f32, f32) = (64.0, 112.0);
/// The edge along the bottom they are dragged taller by.
const GRIP: f32 = 4.0;

/// What the window remembers of one track whose notes are open.
#[derive(Clone, Debug)]
pub struct Open {
    pub h: f32,
    pub state: RollState,
    pub lane: LaneView,
    /// It was opened just now, and is to be scrolled into sight.
    sought: bool,
    /// The clip last pressed in: what is pasted goes there.
    clip: Option<ClipId>,
    /// With no clip yet, the one that is to be, and where.
    begins: Option<(ClipId, MusicalTime)>,
}

impl Open {
    pub fn new(h: f32) -> Self {
        Self {
            h: h.clamp(*SPAN.start(), *SPAN.end()),
            state: RollState::default(),
            lane: LaneView { h: LANE_H, ..LaneView::default() },
            sought: true,
            clip: None,
            begins: None,
        }
    }
}

/// The tracks whose notes are open.
pub type Rows = BTreeMap<TrackId, Open>;

/// What the app knows of a track whose notes are open, worked out each frame.
pub struct Written {
    pub track: TrackId,
    pub kit: Option<Kit>,
    pub scale: Option<applause_model::prefs::Scale>,
    pub harmony: Option<crate::harmony::InRoll>,
    pub more: More,
}

/// How wide the keys are, or the names of a kit's drums, in a header column this
/// wide.
fn gutter(header_w: f32, drums: bool) -> f32 {
    match drums {
        true => (header_w - SWITCHES_W).clamp(DRUMS_W.0, DRUMS_W.1),
        false => KEYS_W,
    }
}

impl Arrange<'_> {
    /// Where the header of `b`'s track goes, if its notes are open: over both of
    /// its rows, up to the keys. `None` where the other of the two says it.
    pub(super) fn beside_notes(&self, rows: &rows::Rows, b: &Band, r: Rect) -> Option<Rect> {
        let t = self.strip(b.row);
        let Some(open) = self.note_rows.get(&t.id) else {
            return Some(r);
        };
        let track = b.row.track();
        let r = match b.row {
            Row::Track(_) if rows.find(Row::Notes { track }).is_some() => return None,
            Row::Track(_) => r.with_max_y(r.max.y + open.h),
            _ => r.with_min_y(r.min.y - TITLES_H),
        };
        Some(r)
    }

    /// Scroll by the least that has all of the notes opened just now in sight, or
    /// their top if they are taller than there is room for.
    pub(super) fn show_opened(&mut self, height: f32, content: f32) {
        let sought = self.note_rows.iter().filter(|(_, n)| n.sought).map(|(t, _)| *t);
        let Some(id) = sought.last() else {
            return;
        };
        self.note_rows.values_mut().for_each(|n| n.sought = false);
        let all = self.rows(0.0, f32::INFINITY);
        let on = |b: &&Band| b.row.is_notes() && self.strip(b.row).id == id;
        if let Some(b) = all.bands().iter().find(on) {
            let to = self.view.scroll_y.max(b.bottom() - height).min(b.top - TITLES_H);
            self.view.pan_v(to - self.view.scroll_y, height, content);
        }
    }

    /// How much of a header its keys have, if its notes are open.
    pub(super) fn keys_w(&self, t: TrackId, header_w: f32) -> f32 {
        let open = self.note_rows.contains_key(&t);
        let drums = self.written.iter().any(|w| w.track == t && w.kit.is_some());
        if open { gutter(header_w, drums) } else { 0.0 }
    }

    /// The notes of every track that has them open, over the headers and the
    /// canvas, which together are `area`.
    pub(super) fn open_notes(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        canvas_x: f32,
        rows: &rows::Rows,
        content: f32,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("open-notes"));
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        for b in rows.bands().iter().filter(|b| b.row.is_notes()) {
            let id = self.strip(b.row).id;
            let top = area.min.y + b.top;
            let rect = Rect::from_min_max(pos2(canvas_x, top), pos2(area.max.x, top + b.h - 1.0));
            if let Some(mut open) = self.note_rows.remove(&id) {
                out.extend(self.notes_of(&mut ui, id, rect, area, content, &mut open));
                self.note_rows.insert(id, open);
            }
        }
        out
    }

    fn notes_of(
        &mut self,
        ui: &mut Ui,
        id: TrackId,
        rect: Rect,
        area: Rect,
        content: f32,
        open: &mut Open,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let doc = self.doc;
        let Some(t) = doc.track(id) else {
            return out;
        };
        let Some(known) = self.written.iter().position(|w| w.track == id) else {
            return out;
        };
        let written = self.written.swap_remove(known);
        let clips: Vec<ClipId> = t.clips.iter().map(|c| c.id).collect();
        let press = ui.input(|i| {
            let at = i.pointer.interact_pos().filter(|_| i.pointer.any_pressed())?;
            Some((at, i.modifiers.command || i.modifiers.shift))
        });
        let press = press.filter(|(at, _)| {
            rect.contains(*at) && ui.ctx().layer_id_at(*at) == Some(ui.layer_id())
        });

        // The clip under the press is the one it is about, and with it its track.
        let mut sel = self.sel.clone();
        if let Some((at, more)) = press {
            let at = self.view.tick_at(at.x - rect.min.x);
            let under = t.clips.iter().rev().find(|c| c.start <= at && at < c.start + c.len);
            open.clip = under.map(|c| c.id).or(open.clip);
            if let Some(c) = under.filter(|c| !more && !sel.clips().contains(c.id)) {
                sel.select_clip(id, c.id);
                out.push(Intent::cursor(Edit::Selection(sel.clone())));
            }
        }
        let at = self.transient.playhead;
        let off = |c: &&applause_model::clip::Clip| {
            (c.start.0 - at.0).max(at.0 - (c.start + c.len).0 + 1).max(0)
        };
        let target = (open.clip.filter(|c| clips.contains(c)))
            .or_else(|| clips.iter().copied().find(|c| sel.clips().contains(*c)))
            .or_else(|| t.clips.iter().min_by_key(off).map(|c| c.id));

        // A track with no clip yet is written on all the same: the bar under the
        // pointer is as if it were one, and is once something is written.
        let begun = match target {
            Some(_) => None,
            None => {
                let (id, start, len) = self.to_begin(ui, rect, t, open.begins);
                open.begins = Some((id, start));
                let clip = ClipCommand::AddMidi { track: t.id, clip: id, start, len };
                let mut with = doc.clone();
                with.apply(clip.clone());
                Some((with, clip, id))
            }
        };
        let clips = begun.as_ref().map_or(clips, |(_, _, id)| vec![*id]);
        let target = target.or(begun.as_ref().map(|(_, _, id)| *id));
        let mut wrote = Vec::new();

        let was = (open.state.pitch, open.state.drums.y);
        match target {
            Some(clip) => {
                let doc = begun.as_ref().map_or(doc, |(with, _, _)| with);
                let wide = gutter(rect.min.x - area.min.x, written.kit.is_some());
                let roll = Roll {
                    doc,
                    sel: &sel,
                    transient: self.transient,
                    snap: self.notes,
                    tools: self.tools,
                    open: &clips,
                    target: PianoTarget { track: id, clip },
                    view: self.view,
                    state: &mut open.state,
                    own_time: false,
                    ids: self.ids,
                    focus: self.focus,
                    gutter: wide,
                    velocity: true,
                    lane: &mut open.lane,
                    lanes: self.lanes,
                    param_names: Some(self.param_names),
                    detached: false,
                    scale: written.scale,
                    harmony: written.harmony,
                    fit: self.fit,
                    growing: self.growing,
                    kit: written.kit.as_ref(),
                    more: More { strip: true, in_row: true, ..written.more },
                };
                let whole = rect.with_min_x(rect.min.x - wide);
                wrote = roll.show_in(ui, whole);
            }
            None => {}
        }
        if let Some((_, clip, _)) = begun {
            ui.painter_at(rect).text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "No notes here yet: click where the first should be",
                egui::FontId::proportional(12.0),
                theme::text_dim(),
            );
            // Until then nothing is to know of it, and then it comes before all else.
            match wrote.iter().position(|i| matches!(i, Intent::Command(_))) {
                Some(k) => {
                    let mut first = wrote.remove(k);
                    if let Intent::Command(cmds) = &mut first {
                        cmds.insert(0, clip.into());
                    }
                    wrote.insert(0, first);
                }
                None => wrote.retain(|i| !matches!(i, Intent::Cursor(_))),
            }
        }
        out.extend(wrote);

        // The wheel moves the notes up and down; once they are at their end, or
        // all of them are in sight, it moves the tracks.
        let wheel = ui.input(|i| match i.modifiers.any() {
            true => 0.0,
            false => i.smooth_scroll_delta.y,
        });
        let still = was == (open.state.pitch, open.state.drums.y);
        if still && wheel != 0.0 && ui.rect_contains_pointer(rect) {
            self.view.pan_v(-wheel, area.height(), content);
        }

        let edge = Rect::from_min_max(pos2(area.min.x, rect.max.y - GRIP), rect.max);
        let grip = ui
            .interact(edge, crate::pane::id(("notes-height", id.0)), Sense::click_and_drag())
            .on_hover_cursor(CursorIcon::ResizeVertical)
            .on_hover_text("Drag for taller notes; double-click for the usual height");
        crate::a11y::button(&grip, format!("Height of the notes of {}", t.name));
        if let Some(at) = grip.interact_pointer_pos().filter(|_| grip.dragged()) {
            open.h = (at.y - rect.min.y).clamp(*SPAN.start(), *SPAN.end());
        }
        if grip.twice() {
            open.h = NOTES_H;
        }
        if grip.hovered() || grip.dragged() {
            ui.painter().rect_filled(edge, 0.0, theme::selected().gamma_multiply(0.6));
        }
        out
    }

    /// Where the first clip of `t` would be: the bar under the pointer, or the one
    /// it was in last, and always the same clip.
    fn to_begin(
        &mut self,
        ui: &Ui,
        rect: Rect,
        t: &Track,
        was: Option<(ClipId, MusicalTime)>,
    ) -> (ClipId, MusicalTime, MusicalTime) {
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|at| rect.contains(*at));
        let at = over.map(|at| self.view.tick_at(at.x - rect.min.x));
        let at = at.or(was.map(|w| w.1)).unwrap_or_default();
        let (start, len) = self.free_bar(t, at);
        (was.map_or_else(|| self.ids.clip(), |w| w.0), start, len)
    }

    /// An empty clip on `t`, of the bar `at` is in or what is free of it, and
    /// selected.
    pub(super) fn new_clip(&mut self, t: &Track, at: MusicalTime) -> Vec<Intent> {
        let (start, len) = self.free_bar(t, at);
        let (track, clip) = (t.id, self.ids.clip());
        let mut sel = self.sel.clone();
        sel.select_clip(track, clip);
        vec![
            Intent::Command(vec![ClipCommand::AddMidi { track, clip, start, len }.into()]),
            Intent::cursor(Edit::Selection(sel)),
        ]
    }
}
