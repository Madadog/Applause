//! **The moments of a recording moved by hand**: a thin line on an audio clip at every
//! hit that is heard in it, to be taken hold of and put where it ought to have been.
//!
//! Shown by a switch of the window's (`view.toggle-timing`), because a line that answers to
//! the hand every few points is in the way of whoever means to move the clip. What
//! was moved has a mark at its head, whether the switch is on or not.
//!
//! What a drag does is [`applause_edit::ops::tighten`]'s: the hit before and the one after
//! stay where they are heard, and the sound between them gives way. Where the clip is
//! selected with others, all of them are changed together, as several microphones at one
//! playing have to be.

use applause_edit::ops::stretch::Placed;
use applause_edit::ops::tighten;
use applause_model::timing::Timing;

use super::*;

/// How far from a line the hand may be to take hold of it, in points.
const REACH: f32 = 4.0;
/// Lines closer together than this are not drawn, nor answered to.
const LEAST_APART: f32 = 5.0;
/// The mark on one that is held.
const MARK: f32 = 4.0;
/// The lowest clip that shows them.
const MIN_H: f32 = 24.0;

/// What the arrangement knows of them.
#[derive(Default)]
pub struct Moments {
    /// Whether they are shown, and can be moved.
    pub on: bool,
    /// The clips as they are while one is dragged.
    pub(super) now: Vec<AudioClip>,
}

impl Moments {
    pub fn shown(on: bool) -> Self {
        Self { on, now: Vec::new() }
    }
}

/// A moment of a clip's recording that can be taken hold of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Moment {
    /// Where it is in the recording, in seconds.
    pub at: f64,
    /// Where it is heard, in seconds of the song, and how far along the canvas that is.
    pub heard: f64,
    pub x: f32,
    /// Whether it is held where it is.
    pub held: bool,
}

/// A drag of one of them.
#[derive(Clone, Debug)]
pub(super) struct Carried {
    /// Each clip's timing as it is to be.
    now: Vec<(TrackId, ClipId, Timing)>,
    /// From where to where it was heard, in seconds.
    from: f64,
    to: f64,
}

impl Arrange<'_> {
    /// The moments of `clip` that are in it, in the order of the recording. Those too close
    /// together to be told apart are left out, unless they are held.
    pub(super) fn moments(&self, clip: &AudioClip) -> Vec<Moment> {
        let struck = self.waves.struck(&clip.source).filter(|_| self.moments.on);
        let held = clip.timing.held();
        let is_held = |at: f64| held.iter().any(|h| (h.at - at).abs() < 1e-3);
        let hits = struck.unwrap_or_default().iter().copied().filter(|at| !is_held(*at));
        let mut all: Vec<(f64, bool)> = hits.map(|at| (at, false)).collect();
        all.extend(held.iter().map(|h| (h.at, true)));
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let tempo = &self.doc.tempo;
        let (begins, ends) =
            (tempo.seconds_at(clip.start), tempo.seconds_at(clip.start + clip.len));
        let mut out: Vec<Moment> = Vec::new();
        for (at, held) in all {
            let heard = tighten::heard_at(self.doc, self.rate, clip, at);
            if heard < begins - 1e-6 || heard > ends + 1e-6 {
                continue;
            }
            let x = self.view.x_of(MusicalTime::from_beats(tempo.beat_at_seconds(heard)));
            out.push(Moment { at, heard, x, held });
        }
        out
    }

    /// The one that is at `x` on the canvas.
    pub(super) fn moment_at(&self, clip: &AudioClip, x: f32) -> Option<Moment> {
        if !self.moments.on {
            return None;
        }
        let off = |m: &Moment| (m.x - x).abs();
        let all = self.moments(clip);
        let near = |m: &&Moment| off(m) <= REACH;
        let found = all.iter().filter(near).min_by(|a, b| off(a).total_cmp(&off(b)))?;
        // Where they are a blur nobody can mean one of them.
        let close = all.iter().filter(|m| m.at != found.at && off(m) < LEAST_APART).count();
        (close < 2).then_some(*found)
    }

    /// Every clip that is changed when one of `clip`'s moments is: those that are one
    /// recording with it, and every selected audio clip if it is one of them, with theirs.
    fn moved_with(&self, track: TrackId, clip: ClipId) -> Vec<Placed> {
        let mut these = vec![(track, clip)];
        if self.sel.clips().contains(clip) {
            these.extend(ops::clips::of(self.doc, self.sel).iter().map(|r| (r.track, r.id)));
        }
        let mut out: Vec<Placed> = Vec::new();
        for (track, clip) in these {
            if out.iter().all(|(_, c)| c.id != clip) {
                out.extend(tighten::with_its_run(self.doc, self.rate, track, clip));
            }
        }
        out
    }

    /// The drag under way, from where the pointer is this frame.
    pub(super) fn carrying_moment(&self, ui: &Ui, resp: &Response, canvas: Rect) -> Option<Carried> {
        let grab: Grab = ui.data(|d| d.get_temp(grab_key(ui)))?;
        let Grab::Moment { track, clip, at, off } = grab else {
            return None;
        };
        let x = resp.interact_pointer_pos()?.x - canvas.min.x + off;
        let (c, tempo) = (self.audio(track, clip)?, &self.doc.tempo);
        let mut snap = self.snap;
        snap.suspended |= free(ui);
        let all = self.moments(c);
        let from = tighten::heard_at(self.doc, self.rate, c, at);
        let ends = (tempo.seconds_at(c.start), tempo.seconds_at(c.start + c.len));
        let others = || all.iter().filter(|m| (m.at - at).abs() > 1e-3).map(|m| m.heard);
        let before = others().filter(|t| *t < from).fold(ends.0, f64::max);
        let after = others().filter(|t| *t > from).fold(ends.1, f64::min);
        let raw = self.view.tick_at(x);
        let line = tempo.seconds_at(snap.nearest(raw));
        // Onto the grid where that is near by and there is room, and otherwise along with
        // the hand.
        let near = (self.view.x_of(snap.nearest(raw)) - x).abs() <= 2.0 * REACH;
        let to = match near && snap.active() && !free(ui) {
            true => line,
            false => tempo.seconds_at(raw),
        };
        let to = tighten::between(to, (before, after));
        let these = self.moved_with(track, clip);
        let now = tighten::carried(self.doc, self.rate, &these, (from, to), (before, after));
        Some(Carried { now, from, to })
    }

    /// Have the clips drawn as they are to be.
    pub(super) fn show_carried(&mut self, going: Option<&Carried>) {
        let of = |(track, clip, timing): &(TrackId, ClipId, Timing)| {
            let c = self.audio(*track, *clip)?;
            Some(AudioClip { timing: timing.clone(), ..c.clone() })
        };
        self.moments.now = going.map_or(Vec::new(), |g| g.now.iter().filter_map(of).collect());
    }

    /// One frame of it: the words by the pointer, and when it is let go, the edit.
    pub(super) fn carry_moment(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        going: &Carried,
    ) -> Vec<Intent> {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        if !resp.drag_stopped() {
            hold::say(ui, canvas, &[hold::FREE]);
            if let Some(p) = resp.interact_pointer_pos() {
                let tempo = &self.doc.tempo;
                let to = MusicalTime::from_beats(tempo.beat_at_seconds(going.to));
                let by = (going.to - going.from) * 1000.0;
                let words = format!("{}  ({by:+.0} ms)", place(tempo, to)).replace('-', "−");
                crate::beside::show(ui, canvas, p, &words);
            }
            return Vec::new();
        }
        self.timed(&going.now)
    }

    /// The edit that gives clips these timings.
    fn timed(&self, now: &[(TrackId, ClipId, Timing)]) -> Vec<Intent> {
        let other = now.iter().filter(|(track, clip, timing)| {
            self.audio(*track, *clip).is_some_and(|c| c.timing != *timing)
        });
        let set = |(track, clip, timing): &(TrackId, ClipId, Timing)| {
            let (track, clip, timing) = (*track, *clip, timing.clone());
            ClipCommand::SetAudioTiming { track, clip, timing }.into()
        };
        let cmds: Vec<_> = other.map(set).collect();
        match cmds.is_empty() {
            true => Vec::new(),
            false => vec![Intent::Command(cmds)],
        }
    }

    /// A double-click on a clip while they are shown: what is held there is let go of, a hit
    /// that is not is held, and where there is neither the sound is held as it is.
    pub(super) fn hold_or_let_go(&self, track: TrackId, clip: ClipId, x: f32) -> Vec<Intent> {
        let Some(c) = self.audio(track, clip) else {
            return Vec::new();
        };
        let on = self.moment_at(c, x);
        let these = self.moved_with(track, clip);
        if let Some(m) = on.filter(|m| m.held) {
            let now = these.iter().filter_map(|(track, o)| {
                let at = tighten::moment_at(self.doc, self.rate, o, m.heard);
                let near = o.timing.held().iter().find(|h| (h.at - at).abs() < 1e-3)?;
                Some((*track, o.id, tighten::let_go(&o.timing, near.at)))
            });
            return self.timed(&now.collect::<Vec<_>>());
        }
        let tempo = &self.doc.tempo;
        let heard = on.map_or_else(|| tempo.seconds_at(self.view.tick_at(x)), |m| m.heard);
        let now = these.iter().map(|(track, o)| {
            let at = tighten::moment_at(self.doc, self.rate, o, heard);
            (*track, o.id, tighten::held_at(&o.timing, at))
        });
        self.timed(&now.collect::<Vec<_>>())
    }

    /// The lines on a clip, and the marks of those that are held.
    pub(super) fn paint_moments(&self, p: &egui::Painter, canvas: Rect, r: Rect, c: &AudioClip) {
        if r.height() < MIN_H || !self.moments.on && c.timing.is_plain() {
            return;
        }
        let ink = theme::clip_mix();
        let mut last = f32::MIN;
        for m in self.moments(c) {
            let x = (canvas.min.x + m.x).round();
            if x < r.min.x || x > r.max.x || !m.held && x - last < LEAST_APART {
                continue;
            }
            last = x;
            if self.moments.on {
                let strength = if m.held { 0.9 } else { 0.35 };
                let line = Stroke::new(1.0, ink.gamma_multiply(strength));
                p.line_segment([pos2(x, r.min.y + 1.0), pos2(x, r.max.y - 1.0)], line);
            }
            if m.held {
                let top = r.min.y + 1.0;
                let mark = vec![pos2(x - MARK, top), pos2(x + MARK, top), pos2(x, top + 1.5 * MARK)];
                p.add(egui::Shape::convex_polygon(mark, ink, Stroke::NONE));
            }
        }
    }
}
