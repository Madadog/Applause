//! **Two things a hand does to the notes without leaving them**: how hard they
//! are struck, by dragging one up or down with Ctrl; and hearing what is
//! written at a place, by dragging along the ruler with Shift.

use egui::{pos2, CursorIcon, Pos2, Rect, Response, Stroke, Ui};

use applause_model::ids::{ClipId, NoteId};
use applause_model::note::NoteCommand;
use applause_time::MusicalTime;

use super::{each, Hit, Part, Roll};
use crate::intent::Intent;
use crate::theme;

/// How far a hand goes for all there is of it, in points: one step of 127 a
/// point.
const FULL: f32 = 127.0;

/// How hard each of them was struck when the button went down.
type Before = Vec<(ClipId, NoteId, f32)>;

impl Roll<'_> {
    /// One frame of a selected note dragged up or down with Ctrl: every selected
    /// note struck as much harder, as one undo step however long it goes on.
    pub(super) fn strike_harder(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        parts: &[Part],
        (hit, from): (Hit, Pos2),
    ) -> Vec<Intent> {
        let key = self.grab_key(ui).with("harder");
        let before = key.with("before");
        let mut out = Vec::new();
        if resp.drag_started() {
            // One given up with Escape has left its own.
            ui.data_mut(|d| d.remove::<Before>(before));
        }
        if resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
            let was: Before = ui.data(|d| d.get_temp(before)).unwrap_or_else(|| {
                each(parts)
                    .filter(|(p, n)| self.held(Hit { clip: p.clip, note: n.id, edge: None }))
                    .map(|(p, n)| (p.clip, n.id, n.velocity))
                    .collect()
            });
            ui.data_mut(|d| d.insert_temp(before, was.clone()));
            out.extend(crate::intent::gesture(ui, resp, key, |now| {
                let by = (from.y - now.y) / FULL;
                let of = |v: f32| (v + by).clamp(0.0, 1.0);
                if let Some((_, _, v)) = was.iter().find(|w| (w.0, w.1) == (hit.clip, hit.note)) {
                    let said = format!("velocity {}", (of(*v) * 127.0).round() as u8);
                    crate::auto::readout_at(ui, canvas, now, &said);
                }
                let set = |&(clip, note, v): &(ClipId, NoteId, f32)| {
                    let (track, velocity) = (self.track_of(clip), of(v));
                    NoteCommand::SetVelocity { track, clip, note, velocity }.into()
                };
                was.iter().map(set).collect()
            }));
        }
        if resp.drag_stopped() {
            crate::intent::end_drag(ui, key);
            ui.data_mut(|d| d.remove::<Before>(before));
            // What it came to is heard as the button comes up.
            if let Some((_, n)) = self.note(parts, hit) {
                self.strike_note(ui, n);
            }
        }
        out
    }

    /// Held on the ruler with Shift at `at`: the notes there sound for as long
    /// as the pointer is over them, and a line down the roll says where. The
    /// playhead stays where it is.
    pub(super) fn listen(&self, ui: &Ui, ruler: Rect, at: MusicalTime, parts: &[Part]) -> Vec<Intent> {
        let x = ruler.min.x + self.view.x_of(at);
        let foot = self.more.foot.max(ruler.max.y);
        let p = ui.painter();
        p.line_segment([pos2(x, ruler.min.y), pos2(x, foot)], Stroke::new(1.0, theme::selected()));
        let sounds = |p: &Part, n: &applause_model::note::Note| {
            let start = p.start + n.start;
            !n.expression.muted && n.start < p.len && start <= at && at < start + n.len
        };
        let mut here: Vec<_> = each(parts).filter(|(p, n)| sounds(p, n)).map(|(_, n)| n).collect();
        here.sort_by_key(|n| n.pitch);
        here.dedup_by_key(|n| n.pitch);
        let Some((first, rest)) = here.split_first() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if !rest.is_empty() {
            out.push(Intent::AuditionWith(rest.iter().map(|n| n.pitch).collect()));
        }
        out.push(self.holding_note(first));
        out
    }
}
