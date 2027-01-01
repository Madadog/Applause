//! **What a hand does to the notes without leaving them**: how hard they are
//! struck, by dragging one up or down with Ctrl; hearing what is written at a
//! place, by dragging along the ruler with Shift; and hearing the first of the
//! selected notes, or the first chord, as they are moved.

use egui::{pos2, CursorIcon, Pos2, Rect, Response, Stroke, Ui};

use applause_model::ids::{ClipId, NoteId};
use applause_edit::ops;
use applause_model::note::{Note, NoteCommand};
use applause_time::{MusicalTime, PPQN};

use super::ratios::{Going, Put};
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

    /// What is heard of the selection as it is moved, where the move has it: its
    /// first note or chord — see [`ops::notes::lead`].
    fn lead(&self, parts: &[Part], Going { dt, dp, by }: Going) -> Vec<Note> {
        let held = parts.iter().filter_map(|p| Some((p, self.sel.notes(p.clip)?)));
        let held = held.flat_map(|(p, set)| {
            let of = p.notes.iter().filter(move |n| set.contains(n.id));
            of.map(move |n| (p.start + n.start, n))
        });
        let first = held.clone().map(|h| h.0).min();
        // Only those by the first are copied, whatever number are selected.
        let Some(near) = first.map(|t| t + MusicalTime(PPQN * 16)) else {
            return Vec::new();
        };
        let near: Vec<_> = held.filter(|h| h.0 < near).map(|(at, n)| (at, n.clone())).collect();
        let mut led = ops::notes::lead(near.into_iter(), &self.doc.tempo);
        for (at, n) in &mut led {
            match by {
                Some(by) => {
                    let put = self.shifted(n, by, &[]);
                    (n.pitch, n.expression.tune) = (put.key, put.tune);
                }
                None => n.pitch = self.lands((*at + dt).max(MusicalTime::ZERO), n.pitch, dp),
            }
        }
        led.into_iter().map(|(_, n)| n).collect()
    }

    /// That chord held down, for as long as the hand holds them.
    pub(super) fn holding_lead(&self, parts: &[Part], to: Going) -> Vec<Intent> {
        self.sounding_together(&self.lead(parts, to))
    }

    /// That chord struck, after a key has moved them.
    pub(super) fn strike_lead(&self, ui: &Ui, parts: &[Part]) {
        let led = self.lead(parts, Default::default());
        let Some(first) = led.first() else {
            return;
        };
        self.strike_note(ui, first);
        self.strike_with(ui, &on_keys(&led));
    }

    /// Several notes sounding at once, as hard as the first of them.
    fn sounding_together(&self, notes: &[Note]) -> Vec<Intent> {
        let Some(first) = notes.first() else {
            return Vec::new();
        };
        let all = on_keys(notes);
        let first = Intent::Audition(applause_session::Audition {
            track: self.target.track,
            pitch: first.pitch,
            velocity: first.velocity,
            channel: first.expression.channel,
        });
        let with = (all.len() > 1)
            .then(|| Intent::AuditionWith(all[1..].iter().map(|p| p.key).collect()));
        with.into_iter().chain(Self::off_keys(&all)).chain([first]).collect()
    }

    /// Held on the ruler with Shift at `at`: the notes there sound for as long
    /// as the pointer is over them, and a line down the roll says where. The
    /// playhead stays where it is.
    pub(super) fn listen(&self, ui: &Ui, ruler: Rect, at: MusicalTime, parts: &[Part]) -> Vec<Intent> {
        let x = ruler.min.x + self.view.x_of(at);
        let foot = self.more.foot.max(ruler.max.y);
        let p = ui.painter();
        p.line_segment([pos2(x, ruler.min.y), pos2(x, foot)], Stroke::new(1.0, theme::selected()));
        let sounds = |p: &Part, n: &Note| {
            let start = p.start + n.start;
            !n.expression.muted && n.start < p.len && start <= at && at < start + n.len
        };
        let here = each(parts).filter(|(p, n)| sounds(p, n)).map(|(_, n)| n.clone());
        let mut here: Vec<Note> = here.collect();
        here.sort_by_key(|n| n.pitch);
        here.dedup_by_key(|n| n.pitch);
        self.sounding_together(&here)
    }
}

/// The keys of a chord, and what its notes are off them, less those on the first's.
fn on_keys(notes: &[Note]) -> Vec<Put> {
    let first = notes.first().map(Put::from);
    let rest = notes.iter().skip(1).map(Put::from);
    first.into_iter().chain(rest.filter(|p| first.is_none_or(|f| f.key != p.key))).collect()
}
