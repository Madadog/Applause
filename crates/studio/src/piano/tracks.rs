//! **From one track's notes to another's**, without going back to the
//! arrangement: the name over the keyboard is a menu of the tracks that have
//! notes, a key goes to the next of them, and a note drawn behind this track's
//! is a way to its own.

use egui::{pos2, vec2, Align2, CursorIcon, FontId, Rect, Sense, Ui};

use applause_edit::action::{Edit, Value};
use applause_edit::focus::PianoTarget;
use applause_edit::{Focus, Selection};
use applause_model::clip::Clip;
use applause_model::document::Document;
use applause_model::ids::{ClipId, TrackId};
use applause_time::MusicalTime;

use super::{Behind, Part, Roll};
use crate::intent::Intent;
use crate::theme;

/// The verb that takes a track's number, asked by the menu and a note behind.
pub const GO: &str = "roll.go-to-track";

fn go(track: TrackId) -> Intent {
    Intent::Action(GO.into(), Some(Value::Number(track.get() as f64)))
}

/// What puts `track`'s notes in the roll in place of the clips `open`: its
/// clips over the same bars, or the nearest where there is none.
pub fn go_to(doc: &Document, open: &[PianoTarget], track: TrackId) -> Option<Vec<Edit>> {
    let clips = &doc.track(track)?.clips;
    let clip_of = |t: &PianoTarget| doc.track(t.track)?.clips.iter().find(|c| c.id == t.clip);
    let (mut from, mut to) = (MusicalTime(i64::MAX), MusicalTime::ZERO);
    for c in open.iter().filter_map(clip_of) {
        (from, to) = (from.min(c.start), to.max(c.start + c.len));
    }
    if to <= from {
        (from, to) = (MusicalTime::ZERO, MusicalTime(1));
    }
    let over = |c: &&Clip| c.start < to && from < c.start + c.len;
    let mut found: Vec<ClipId> = clips.iter().filter(over).map(|c| c.id).collect();
    if found.is_empty() {
        let off = |c: &&Clip| (c.start - to).0.max((from - c.start - c.len).0);
        found.extend(clips.iter().min_by_key(off).map(|c| c.id));
    }
    let first = *found.first()?;
    let mut sel = Selection::new();
    for c in found {
        sel.add_clip(track, c);
    }
    let on = Focus::Piano(PianoTarget { track, clip: first });
    Some(vec![Edit::Selection(sel), Edit::Focus(on)])
}

/// The track with notes `by` places down from those the roll is `on`, going
/// round at either end.
pub fn beside(doc: &Document, on: &[TrackId], down: bool) -> Option<TrackId> {
    let at = |id: &TrackId| doc.tracks.iter().position(|t| t.id == *id);
    let here = on.iter().filter_map(at);
    let here = if down { here.max() } else { here.min() }?;
    let n = doc.tracks.len();
    let step = |k: usize| if down { (here + k) % n } else { (here + n - k) % n };
    let others = (1..n).map(|k| &doc.tracks[step(k)]);
    let mut others = others.filter(|t| !t.clips.is_empty() && !on.contains(&t.id));
    others.next().map(|t| t.id)
}

impl Roll<'_> {
    /// The name of what is being edited, at `at` over the keyboard, which opens
    /// the menu of tracks.
    pub(super) fn track_menu(&self, ui: &Ui, at: Rect, parts: &[Part]) -> Vec<Intent> {
        let mut out = Vec::new();
        let track = self.target.track;
        let name = match parts.len() {
            // Its track's, where it has none of its own.
            1 => (self.clip().and_then(|c| c.name.clone()))
                .or_else(|| Some(self.doc.track(track)?.name.clone()))
                .unwrap_or_default(),
            n => format!("{n} clips"),
        };
        let resp = ui.interact(at, super::zoom_id(self.key(), "tracks"), Sense::click());
        crate::a11y::button(&resp, "Track in the Roll");
        let p = ui.painter_at(at);
        let ink = match resp.hovered() {
            true => theme::text(),
            false => theme::text_dim(),
        };
        if resp.hovered() {
            p.rect_filled(at, 2.0, theme::row_focus());
        }
        let r = p.text(
            at.min + vec2(3.0, 1.0),
            Align2::LEFT_TOP,
            name,
            FontId::proportional(11.0),
            ink,
        );
        // A small arrow after it, if there is room: this opens.
        let tip = pos2((r.max.x + 7.0).min(at.max.x - 5.0), at.center().y + 1.5);
        let arrow = vec![tip + vec2(-3.0, -2.5), tip + vec2(3.0, -2.5), tip + vec2(0.0, 1.5)];
        p.add(egui::Shape::convex_polygon(arrow, ink, egui::Stroke::NONE));
        egui::Popup::menu(&resp).show(|ui| {
            for t in self.doc.tracks.iter().filter(|t| !t.clips.is_empty()) {
                if ui.selectable_label(t.id == track, &t.name).clicked() {
                    out.push(go(t.id));
                    ui.close();
                }
            }
            ui.separator();
            for (label, verb) in [
                ("Previous Track", "roll.previous-track"),
                ("Next Track", "roll.next-track"),
            ] {
                if crate::offer::row(ui, label, verb) {
                    out.push(Intent::act(verb));
                }
            }
        });
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        resp.on_hover_text("Go to another track's notes");
        out
    }

    /// The other track whose note, drawn behind this one's, is at a point of
    /// the canvas.
    pub(super) fn behind_at(&self, canvas: Rect, x: f32, y: f32) -> Option<&Behind> {
        let at = self.view.tick_at(x);
        let pitch = self.state.pitch.at(y, canvas.height())?;
        let over = |b: &&Behind| {
            let from = b.notes.partition_point(|n| n.0 + b.longest < at);
            let near = b.notes[from..].iter().take_while(|n| n.0 <= at);
            near.into_iter().any(|n| n.2.key == pitch && at < n.0 + n.1)
        };
        // The last drawn is on top.
        self.more.behind.iter().rev().find(over)
    }

    /// Ctrl over a note behind says whose it is, and a click then goes there.
    pub(super) fn over_behind(&self, ui: &Ui, canvas: Rect, x: f32, y: f32) {
        let Some(b) = self.behind_at(canvas, x, y).filter(|_| self.more.again) else {
            return;
        };
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        let name = self.doc.track(b.track).map_or("", |t| &t.name);
        let at = canvas.min + vec2(x, y);
        crate::auto::readout_at(ui, canvas, at, &format!("click to edit {name}"));
    }

    pub(super) fn to_behind(&self, canvas: Rect, x: f32, y: f32) -> Option<Intent> {
        self.behind_at(canvas, x, y).map(|b| go(b.track))
    }
}
