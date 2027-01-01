//! **Bends and modulation, drawn on the notes they belong to.**
//!
//! With the Bend tool a drag from a note draws where its pitch goes, and the
//! pointer's height is the pitch: a line drawn up to the row of D sounds D.
//! With the Modulation tool the line is in the note's bar, its foot nothing and
//! its top all of it; a row is too low to draw in, so the bar opens taller under
//! the hand for as long as the button is down.
//!
//! A stroke is made a few points by the fitter the automation pencil uses
//! ([`applause_model::fit`]), and a point is dragged, or taken out by a
//! double-click or the right button. If the note pressed is one of several
//! selected, all of them are drawn on, each as much as the stroke is over it: a
//! chord bends as one.
//!
//! Instead of the hand's own line a drag can make one slide, or waves
//! ([`LineBy`]), and a stretch of any line is curved by dragging it with Alt.
//! The note is heard at what the pointer says all the while.
//!
//! As with the roll's other gestures nothing is in the song until the button
//! comes up, and then it is one step of undo.

use egui::{pos2, Color32, CursorIcon, Pos2, Rect, Response, Stroke, Ui};

use applause_edit::action::Edit;
use applause_edit::ops::{bends, gestures};
use applause_model::document::Command;
use applause_model::fit::{fit, Joins, Sight};
use applause_model::ids::{ClipId, NoteId};
use applause_model::curve::tension_for_midpoint;
use applause_model::note::{value_at, Expr, ExprPoint, Join, Note};
use applause_time::MusicalTime;

use super::ratios::Put;
use super::{each, path, Hit, Part, Roll, Stroke2};
use crate::clicks::Twice as _;
use crate::hold::{self, Key};
use crate::intent::Intent;
use crate::settings::LineBy;
use applause_session::{AuditionOwn, AuditionTunes};
use crate::{pitch, theme};

/// How near the pointer has to be to a point of a line, or to the line itself,
/// to have it.
const REACH: f32 = 6.0;

/// How tall a note's bar is while modulation is drawn in it, if its row is not
/// taller already.
const OPEN_H: f32 = 72.0;

/// A stroke that begins or ends this near an end of its note goes to that end.
const TO_THE_END: f32 = 8.0;

/// A bend this near a key on the screen, and no more than a quarter of the way
/// to the next, is meant to be on it.
const ON_A_KEY: f32 = 3.0;

/// How much closer a stroke is followed than one in an automation lane: a key
/// is a dozen points tall, where a lane is fifty or more.
const CLOSER: f64 = 1.6;

/// What a press would take hold of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct OnLine {
    clip: ClipId,
    note: NoteId,
    /// A point of its line, by its place among them. Anywhere else a stroke
    /// begins.
    point: Option<usize>,
    /// Alt is down over the line between two points: a press curves it. By the
    /// place of the first of them.
    curve: Option<usize>,
}

impl OnLine {
    fn hit(self) -> Hit {
        Hit {
            clip: self.clip,
            note: self.note,
            edge: None,
        }
    }
}

/// What the tool has hold of, from the press to the release.
#[derive(Clone, Debug)]
struct Hand {
    on: OnLine,
    /// The press is what selected the note.
    fresh: bool,
    /// Where the button went down, and what is said there.
    at: MusicalTime,
    y: f32,
    value: f32,
    /// The bar opened to draw modulation in.
    open: Option<Rect>,
    /// What the hand has drawn, in time order: song time, and the value.
    stroke: Vec<(MusicalTime, f64)>,
    last: MusicalTime,
    /// When the button went down, in seconds: a wave is heard from there.
    since: f64,
}

/// The tool this frame, for the rest of the roll and the painter.
#[derive(Clone, Debug, Default)]
pub(crate) struct Lines {
    /// What the pointer is on or has hold of. The press is then the tool's, and
    /// not the roll's.
    pub on: Option<OnLine>,
    /// The lines as they would be if the button came up now.
    drawn: Vec<(ClipId, NoteId, Vec<ExprPoint>)>,
    open: Option<Rect>,
    /// What the note in hand is heard at.
    heard: Option<f32>,
    /// The hand's own line while a wave is drawn, in song time and semitones or
    /// modulation: what its crests come up to.
    guide: Vec<(MusicalTime, f32)>,
}

/// A line's value in words, of a note that sounds `from` without it.
fn label(which: Expr, from: f32, v: f32) -> String {
    match which {
        Expr::Pitch => {
            format!("{v:+.2} st  {}", pitch::name(pitch::nearest(from + v)))
        }
        Expr::Modulation => format!("mod {:.0}%", v * 100.0),
        Expr::Pressure => format!("pressure {:.0}%", v * 100.0),
    }
}

impl Roll<'_> {
    /// The Bend and Modulation tools' gestures, before the canvas is painted.
    pub(super) fn draw_lines(
        &mut self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        parts: &[Part],
    ) -> Vec<Intent> {
        self.more.lines = Lines::default();
        let Some(which) = self.tools.line() else {
            return Vec::new();
        };
        let mut out = self.rub_out(ui, resp, canvas, parts, which);
        let key = self.grab_key(ui).with("line");
        let pressed = ui.input(|i| i.pointer.primary_pressed()) && resp.hovered();
        if pressed {
            let at = ui.input(|i| i.pointer.interact_pos());
            let hand = at.and_then(|p| self.take_line(canvas, parts, which, p));
            let since = ui.input(|i| i.time);
            let hand = hand.map(|h| Hand { since, ..h });
            if let Some(hand) = hand.as_ref().filter(|h| h.fresh) {
                let mut sel = self.sel.clone();
                match ui.input(|i| i.modifiers.command) {
                    true => sel.add_note(hand.on.clip, hand.on.note),
                    false => sel.select_note(hand.on.clip, hand.on.note),
                }
                out.push(Intent::cursor(Edit::Selection(sel)));
            }
            ui.data_mut(|d| d.insert_temp(key, hand));
        }
        let hand: Option<Hand> = ui.data(|d| d.get_temp(key)).flatten();
        let found = hand.and_then(|h| {
            let (part, n) = self.note(parts, h.on.hit())?;
            Some((h, part, n))
        });
        let Some((mut hand, part, n)) = found else {
            self.over_line(ui, resp, canvas, parts, which);
            return out;
        };
        self.more.lines.on = Some(hand.on);
        let gone = !resp.is_pointer_button_down_on();
        if resp.dragged() || resp.drag_stopped() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.carry(ui, canvas, parts, which, (&mut hand, part, n), p);
            }
            ui.ctx().set_cursor_icon(match hand.on.point {
                Some(_) => CursorIcon::Grabbing,
                None if hand.on.curve.is_some() => CursorIcon::ResizeVertical,
                None => CursorIcon::Crosshair,
            });
        }
        if !gone {
            let heard = self.more.lines.heard.unwrap_or(hand.value);
            out.extend(self.sounding_at(parts, &hand, n, which, heard));
        }
        if resp.drag_stopped() && !crate::keys::abandoned(ui.ctx()) {
            let cmds = self.settings_of(parts, which);
            if !cmds.is_empty() {
                out.push(Intent::Command(cmds));
            }
        }
        if resp.clicked() {
            out.extend(self.click_line(ui, resp, parts, which, &hand, (part, n)));
        }
        self.more.lines.open = hand.open.filter(|_| !gone);
        let kept = (!gone).then_some(hand);
        ui.data_mut(|d| d.insert_temp(key, kept));
        out
    }

    /// The note in hand, and those drawn on with it that begin when it does, as
    /// they sound where the line says `value`.
    fn sounding_at(
        &self,
        parts: &[Part],
        hand: &Hand,
        n: &Note,
        which: Expr,
        value: f32,
    ) -> Vec<Intent> {
        let mut out = Vec::new();
        let mut all = vec![Put::from(n)];
        if self.held(hand.on.hit()) {
            let with = each(parts).filter(|(p, m)| {
                p.clip == hand.on.clip && m.start == n.start && m.pitch != n.pitch
            });
            let with = with.filter(|(p, m)| self.held(hit_of(p, m)));
            all.extend(with.map(|(_, m)| Put::from(m)));
            if all.len() > 1 {
                let with = all[1..].iter().map(|p| p.key).collect();
                out.push(Intent::AuditionWith(with));
            }
        }
        let mut own = AuditionOwn {
            tunes: AuditionTunes::new(all.iter().map(|p| (p.key, p.tune / 100.0))),
            ..AuditionOwn::default()
        };
        match which {
            Expr::Pitch => own.tuning = value,
            Expr::Modulation => own.modulation = value,
            Expr::Pressure => own.pressure = value,
        }
        out.push(Intent::AuditionOwn(own));
        // The last of these is the note; what it is off its key is said above.
        out.extend(self.holding_note(n).pop());
        out
    }

    /// The commands that make the notes say what is drawn on them.
    fn settings_of(&self, parts: &[Part], which: Expr) -> Vec<Command> {
        let lines = self.more.lines.drawn.iter();
        let changed = lines.filter_map(|(clip, note, points)| {
            let (part, n) = each(parts).find(|(p, n)| (p.clip, n.id) == (*clip, *note))?;
            let same = n.expression.get(which) == points;
            (!same).then(|| bends::set(part.track, *clip, *note, which, points.clone()))
        });
        changed.collect()
    }

    /// A press and release in one place: on a note it puts a point on its line,
    /// to be dragged, and on those selected with it. Twice on a point that was
    /// there takes it out. On a point, or with Ctrl or Shift, it is about the
    /// selection, as with the other tools.
    fn click_line(
        &self,
        ui: &Ui,
        resp: &Response,
        parts: &[Part],
        which: Expr,
        hand: &Hand,
        (part, n): (&Part, &Note),
    ) -> Vec<Intent> {
        let on = hand.on;
        // The point the first of two clicks made, which the second is then on.
        let made = self.grab_key(ui).with("made");
        let twice = resp.twice();
        if twice && (on.point.is_some() || on.curve.is_some()) {
            if ui.data_mut(|d| d.remove_temp::<bool>(made)).is_some() {
                return Vec::new();
            }
            let mut points = n.expression.get(which).to_vec();
            if let Some(p) = on.curve.and_then(|i| points.get_mut(i)) {
                if p.join.is_straight() {
                    return Vec::new();
                }
                p.join = Join::STRAIGHT;
                let cmd = bends::set(part.track, part.clip, n.id, which, points);
                return vec![Intent::Command(vec![cmd])];
            }
            match on.point.filter(|i| *i < points.len()) {
                Some(i) => drop(points.remove(i)),
                None => return Vec::new(),
            }
            let cmd = bends::set(part.track, part.clip, n.id, which, points);
            return vec![Intent::Command(vec![cmd])];
        }
        self.strike_note(ui, n);
        ui.data_mut(|d| d.remove_temp::<bool>(made));
        let mods = ui.input(|i| i.modifiers);
        if on.point.is_none() && on.curve.is_none() && !mods.shift && !mods.command {
            let at = match self.tools.stroke {
                LineBy::Free => hand.at,
                _ if mods.alt => hand.at,
                _ => {
                    let song = part.start + n.start;
                    self.snap.nearest(hand.at).clamp(song, song + n.len)
                }
            };
            let picked = self.held(on.hit());
            let mut cmds = Vec::new();
            for (part, m) in each(parts) {
                let hit = hit_of(part, m);
                let own = at - part.start - m.start;
                let over = MusicalTime::ZERO <= own && own <= m.len;
                if over && (hit == on.hit() || picked && self.held(hit)) {
                    let was = m.expression.get(which);
                    let line = bends::pointed(was, own, which);
                    if line != was {
                        cmds.push(bends::set(part.track, part.clip, m.id, which, line));
                    }
                }
            }
            ui.data_mut(|d| d.insert_temp(made, true));
            return match cmds.is_empty() {
                true => Vec::new(),
                false => vec![Intent::Command(cmds)],
            };
        }
        if hand.fresh || mods.shift {
            return Vec::new();
        }
        let mut sel = self.sel.clone();
        match mods.command {
            true => sel.toggle_note(on.clip, on.note),
            false => sel.select_note(on.clip, on.note),
        }
        vec![Intent::cursor(Edit::Selection(sel))]
    }

    /// The pointer over the canvas with nothing in hand: what a press would do.
    fn over_line(&mut self, ui: &Ui, resp: &Response, canvas: Rect, parts: &[Part], which: Expr) {
        let Some(p) = resp.hover_pos() else {
            return;
        };
        let Some(on) = self.line_at(canvas, parts, which, p) else {
            return;
        };
        self.more.lines.on = Some(on);
        ui.ctx().set_cursor_icon(match on.point {
            Some(_) => CursorIcon::Grab,
            None if on.curve.is_some() => CursorIcon::ResizeVertical,
            None => CursorIcon::Crosshair,
        });
        let Some((part, n)) = self.note(parts, on.hit()) else {
            return;
        };
        let line = n.expression.get(which);
        if line.is_empty() {
            resp.clone().on_hover_text_at_pointer(match (self.tools.stroke, which) {
                (LineBy::Free, Expr::Pitch) => {
                    "Drag from here to bend the note: it goes where the pointer goes. \
                     Shift keeps to whole keys"
                }
                (LineBy::Free, _) => "Drag from here to draw the note's modulation, up for more",
                (LineBy::Slide, Expr::Pitch) => {
                    "Drag from where a slide begins to where it ends, on the key it goes to"
                }
                (LineBy::Slide, _) => "Drag from where a swell begins to where it ends",
                (LineBy::Wave, _) => "Drag along the note: the wave is as deep as the line you draw",
            });
            return;
        }
        let at = self.view.tick_at(p.x - canvas.min.x) - part.start - n.start;
        let v = match on.point {
            Some(i) => line[i].value,
            None => n.expression.value(which, at),
        };
        crate::auto::readout_at(ui, canvas, p, &label(which, sounds(n), v));
    }

    /// What of the lines is under `p`: a point before a bar before the line
    /// between, and those of selected notes before any others.
    fn line_at(&self, canvas: Rect, parts: &[Part], which: Expr, p: Pos2) -> Option<OnLine> {
        let mut best: Option<((u8, f32), OnLine)> = None;
        for (part, n) in each(parts) {
            let bar = self.note_rect(canvas, part.start + n.start, n.len, n);
            if !bar.x_range().expand(REACH).contains(p.x) {
                continue;
            }
            let mut on = OnLine {
                clip: part.clip,
                note: n.id,
                point: None,
                curve: None,
            };
            let held = u8::from(!self.held(on.hit()));
            let points = self.points_drawn(canvas, part, n, which, bar);
            let near = points.iter().map(|(i, dot)| (dot.distance(p), *i));
            let near = near.filter(|(d, _)| *d <= REACH);
            let near = near.min_by(|a, b| a.0.total_cmp(&b.0));
            let rank = match near {
                Some((d, i)) => {
                    on.point = Some(i);
                    (held, d)
                }
                None if bar.x_range().contains(p.x) => {
                    let at = self.view.tick_at(p.x - canvas.min.x) - part.start - n.start;
                    let line = n.expression.get(which);
                    let v = value_at(line, at).unwrap_or(which.rest());
                    let off = (self.value_y(canvas, sounds(n), which, bar, v) - p.y).abs();
                    let there = !line.is_empty() && off < REACH;
                    if there && self.more.free {
                        let of = |w: &[ExprPoint]| w[0].at <= at && at < w[1].at;
                        let bends = |w: &[ExprPoint]| w[0].value != w[1].value;
                        on.curve = line.windows(2).position(|w| of(w) && bends(w));
                    }
                    match bar.expand(0.5).contains(p) {
                        _ if there && held == 0 => (2, off),
                        true => (3, 0.0),
                        false if there => (4, off),
                        false => continue,
                    }
                }
                None => continue,
            };
            if best.is_none_or(|(b, _)| rank.0 < b.0 || rank.0 == b.0 && rank.1 <= b.1) {
                best = Some((rank, on));
            }
        }
        best.map(|(_, on)| on)
    }

    /// Take hold of what is under `p`.
    fn take_line(&self, canvas: Rect, parts: &[Part], which: Expr, p: Pos2) -> Option<Hand> {
        let on = self.line_at(canvas, parts, which, p)?;
        let (part, n) = self.note(parts, on.hit())?;
        let song = part.start + n.start;
        let at = (self.view.tick_at(p.x - canvas.min.x)).clamp(song, song + n.len);
        let bar = self.note_rect(canvas, song, n.len, n);
        let said = match on.point {
            Some(i) => n.expression.get(which).get(i)?.value,
            None => n.expression.value(which, at - song),
        };
        if which == Expr::Pitch {
            return Some(Hand {
                on,
                fresh: !self.held(on.hit()),
                at,
                y: p.y,
                value: said,
                open: None,
                stroke: vec![(at, f64::from(said))],
                last: at,
                since: 0.0,
            });
        }
        // The bar opens about the pointer, which goes on saying what it said.
        let kept = on.point.is_some() || on.curve.is_some();
        let said = match kept {
            true => said,
            // A bar is some ten points tall: near its foot is nothing, and near
            // its top all of it, so that both can be begun from.
            false => ((bar.max.y - p.y) / bar.height() - 0.2).clamp(0.0, 0.6) / 0.6,
        };
        let h = OPEN_H.max(bar.height()).min(canvas.height());
        let top = (p.y - (1.0 - said) * h).clamp(canvas.min.y, canvas.max.y - h);
        let open = Rect::from_x_y_ranges(bar.x_range(), top..=top + h);
        let value = match kept {
            true => said,
            false => self.value_at_y(canvas, sounds(n), which, open, p.y),
        };
        Some(Hand {
            on,
            fresh: !self.held(on.hit()),
            at,
            y: p.y,
            value,
            open: Some(open),
            stroke: vec![(at, f64::from(value))],
            last: at,
            since: 0.0,
        })
    }

    /// The pointer is at `p` with a line in hand: what the notes would say.
    fn carry(
        &mut self,
        ui: &Ui,
        canvas: Rect,
        parts: &[Part],
        which: Expr,
        (hand, part, n): (&mut Hand, &Part, &Note),
        p: Pos2,
    ) {
        let mods = ui.input(|i| i.modifiers);
        hold::say(
            ui,
            canvas,
            match (hand.on.point, self.tools.stroke, which) {
                _ if hand.on.curve.is_some() => &[],
                (None, LineBy::Slide, Expr::Pitch) => &[(Key::Alt, "off the grid and the keys")],
                (None, LineBy::Slide, _) => &[hold::FREE],
                (None, LineBy::Wave, Expr::Pitch) => &[hold::FREE, (Key::Shift, "whole keys deep")],
                (None, LineBy::Wave, _) => &[hold::FREE],
                (_, _, Expr::Pitch) => {
                    &[(Key::Alt, "between the keys"), (Key::Shift, "from key to key")]
                }
                _ => &[(Key::Alt, "exactly here")],
            },
        );
        let song = part.start + n.start;
        let end = song + n.len;
        let at = (self.view.tick_at(p.x - canvas.min.x)).clamp(song, end);
        let v = self.pointed(canvas, which, hand, n, p.y);
        // The notes drawn on: the one in hand, and the selected ones with it.
        let picked = self.held(hand.on.hit());
        let with: Vec<(&Part, &Note)> = each(parts)
            .filter(|(part, m)| {
                let hit = hit_of(part, m);
                hit == hand.on.hit() || picked && self.held(hit)
            })
            .collect();
        let mut drawn = Vec::with_capacity(with.len());
        let mut says = None;
        match (hand.on.point, self.tools.stroke) {
            _ if hand.on.curve.is_some() => {
                let line = n.expression.get(which);
                let ends = hand.on.curve.and_then(|i| line.get(i).zip(line.get(i + 1)));
                let Some((a, b)) = ends else {
                    return;
                };
                // The line goes through the pointer half way along.
                let rect = hand.open.unwrap_or(canvas);
                let to = self.value_at_y(canvas, sounds(n), which, rect, p.y);
                let mid = f64::from((to - a.value) / (b.value - a.value)).clamp(0.02, 0.98);
                let tension = (tension_for_midpoint(mid) * 100.0).round() as f32 / 100.0;
                let join = Join::bent(if tension.abs() < 0.04 { 0.0 } else { tension });
                let there = song + a.at;
                for (part, m) in with {
                    let start = part.start + m.start;
                    let mut line = m.expression.get(which).to_vec();
                    let found = line.iter().rposition(|p| start + p.at == there);
                    if let Some(i) = found.filter(|i| i + 1 < line.len()) {
                        line[i].join = join;
                        drawn.push((part.clip, m.id, line));
                    }
                }
                says = Some(format!("curve {:+.0}", join.tension * 100.0));
            }
            (None, by @ (LineBy::Slide | LineBy::Wave)) => {
                // From line to line of the grid, if the hand went that far.
                let snap = |t| self.snap.nearest(t).clamp(song, end);
                let mut ends = (snap(hand.at), snap(at));
                if ends.0 == ends.1 || mods.alt {
                    ends = (hand.at, at);
                }
                let (mut from, mut to) = ends;
                let back = to < from;
                if back {
                    std::mem::swap(&mut from, &mut to);
                }
                let v = match which {
                    _ if mods.alt => v,
                    Expr::Pitch if by == LineBy::Slide => self.on_a_key(song, at, n, v),
                    Expr::Pitch if mods.shift => hand.value + (v - hand.value).round(),
                    Expr::Pitch => v,
                    Expr::Modulation | Expr::Pressure => self.settled(canvas, which, sounds(n), v),
                };
                let pressed = match which {
                    Expr::Pitch => n.expression.value(which, ends.0 - song),
                    Expr::Modulation | Expr::Pressure => hand.value,
                };
                let join = gestures::eased(self.tools.ease);
                let line = match back {
                    false => [(from, pressed), (to, v)],
                    true => [(from, v), (to, pressed)],
                };
                // A wave is as deep, all along, as the hand was from where it
                // began: its crests are on the line that was drawn.
                let mut deep: Vec<(MusicalTime, f32)> = Vec::new();
                if by == LineBy::Wave {
                    crate::auto::draw_on(&mut hand.stroke, hand.last, (at, f64::from(v)));
                    hand.last = at;
                    let (a, b) = (hand.at.min(at), hand.at.max(at));
                    let within = hand.stroke.iter().filter(|s| a <= s.0 && s.0 <= b);
                    deep = within.map(|s| (s.0, s.1 as f32 - hand.value)).collect();
                    let first = n.expression.get(which);
                    let base = |at| value_at(first, at - song).unwrap_or(which.rest());
                    let guide = deep.iter().map(|(at, d)| (*at, base(*at) + d));
                    self.more.lines.guide = guide.collect();
                }
                let depth = v - hand.value;
                // Up first or down first is one thing for the whole of it.
                let total: f32 = deep.iter().map(|d| d.1).sum();
                let sign = if total < 0.0 { -1.0 } else { 1.0 };
                let deep_at = |t: MusicalTime| {
                    let d = depth_at(&deep, t);
                    match which {
                        Expr::Pitch => sign * d.abs(),
                        Expr::Modulation | Expr::Pressure => d,
                    }
                };
                for (part, m) in with {
                    let start = part.start + m.start;
                    let was = m.expression.get(which);
                    let line = match by {
                        LineBy::Wave => {
                            let over = (
                                (from - start).max(MusicalTime::ZERO),
                                (to - start).min(m.len),
                            );
                            match over.0 < over.1 {
                                true => {
                                    let span = (over.1 - over.0).0 as f64;
                                    let place = |u: f32| (f64::from(u) * span).round() as i64;
                                    let deep = |u| deep_at(start + over.0 + MusicalTime(place(u)));
                                    let every = self.tools.wave;
                                    gestures::waved(was, over, m.len, every, 1.0, which, deep)
                                }
                                false => was.to_vec(),
                            }
                        }
                        _ => {
                            let point = |(at, v): (MusicalTime, f32)| ExprPoint::new(at - start, v);
                            let line = line.map(point).map(|p| p.joined(join));
                            bends::across(was, &line, m.len)
                        }
                    };
                    drawn.push((part.clip, m.id, line));
                }
                if by == LineBy::Wave {
                    says = Some(match which {
                        Expr::Pitch => format!("±{:.2} st", depth.abs()),
                        Expr::Modulation => format!("mod {:+.0}%", depth * 100.0),
                        Expr::Pressure => format!("pressure {:+.0}%", depth * 100.0),
                    });
                    let line = (drawn.iter()).find(|l| (l.0, l.1) == (hand.on.clip, hand.on.note));
                    self.more.lines.heard = line.map(|(_, _, line)| {
                        // Over and over, as fast as it will be played.
                        let tempo = &self.doc.tempo;
                        let (a, b) = (tempo.seconds_at(from), tempo.seconds_at(to));
                        let gone = (ui.input(|i| i.time) - hand.since).rem_euclid((b - a).max(0.01));
                        let beat = tempo.beat_at_seconds(a + gone);
                        ui.ctx().request_repaint();
                        value_at(line, MusicalTime::from_beats(beat) - song).unwrap_or(hand.value)
                    });
                } else {
                    says = Some(label(which, sounds(n), v));
                    self.more.lines.heard = Some(v);
                }
            }
            (Some(i), _) => {
                let v = match which == Expr::Pitch && mods.shift {
                    true => v.round(),
                    false if mods.alt => v,
                    false => self.settled(canvas, which, sounds(n), v),
                };
                let there = n.expression.get(which).get(i).map_or(at, |p| song + p.at);
                let by = (at - hand.at, v - hand.value);
                for (part, m) in with {
                    let line = m.expression.get(which);
                    let start = part.start + m.start;
                    let same = |p: &ExprPoint| start + p.at == there;
                    let own = (m.id == n.id && part.clip == hand.on.clip).then_some(i);
                    if let Some(i) = own.or_else(|| line.iter().position(same)) {
                        drawn.push((part.clip, m.id, bends::moved(line, i, by, m.len, which)));
                    }
                }
            }
            (None, LineBy::Free) => {
                crate::auto::draw_on(&mut hand.stroke, hand.last, (at, f64::from(v)));
                hand.last = at;
                let line = self.fitted(canvas, which, hand, n, (song, end), mods);
                for (part, m) in with {
                    let start = part.start + m.start;
                    let own = |p: &ExprPoint| ExprPoint::new(p.at - start, p.value);
                    let own: Vec<ExprPoint> = line.iter().map(own).collect();
                    let was = m.expression.get(which);
                    drawn.push((part.clip, m.id, bends::over(was, &own, m.len, which)));
                }
            }
        }
        let mine = drawn
            .iter()
            .find(|l| (l.0, l.1) == (hand.on.clip, hand.on.note));
        let reads = mine.and_then(|(_, _, line)| value_at(line, at - song));
        let reads = reads.unwrap_or(which.rest());
        let says = says.unwrap_or_else(|| label(which, sounds(n), reads));
        self.more.lines.heard = self.more.lines.heard.or(Some(reads));
        crate::auto::readout_at(ui, canvas, p, &says);
        self.more.lines.drawn = drawn;
    }

    /// What the pointer says with a line in hand.
    ///
    /// A press is hardly ever on the very middle of a bar. A stroke starts from
    /// the line all the same, and has come to be where the pointer is by the
    /// time it is a row away; a point keeps its distance from the pointer.
    fn pointed(&self, canvas: Rect, which: Expr, hand: &Hand, n: &Note, y: f32) -> f32 {
        let rect = hand.open.unwrap_or(canvas);
        let read = |y| self.value_at_y(canvas, sounds(n), which, rect, y);
        let off = read(hand.y) - hand.value;
        let kept = match hand.on.point {
            Some(_) => 1.0,
            None => (1.0 - (y - hand.y).abs() / self.state.pitch.key_h).max(0.0),
        };
        let (lo, hi) = which.range();
        (read(y) - off * kept).clamp(lo, hi)
    }

    /// The stroke in hand as the few points that follow it, in song time.
    fn fitted(
        &self,
        canvas: Rect,
        which: Expr,
        hand: &Hand,
        n: &Note,
        (song, end): (MusicalTime, MusicalTime),
        mods: egui::Modifiers,
    ) -> Vec<ExprPoint> {
        let mut stroke = hand.stroke.clone();
        let near = |at, px: f32| self.view.ticks_over(at, f64::from(px)) as i64;
        let (from, to) = (near(song, TO_THE_END), near(end, -TO_THE_END));
        if let Some(first) = stroke.first_mut().filter(|s| (s.0 - song).0 <= from) {
            first.0 = song;
        }
        if let Some(last) = stroke
            .last_mut()
            .filter(|s| (s.0 - end).0 >= to && s.0 > song)
        {
            last.0 = end;
        }
        let point = |(at, v): (MusicalTime, f64)| ExprPoint::new(at, v as f32);
        if which == Expr::Pitch && mods.shift {
            return bends::keys(&stroke).into_iter().map(point).collect();
        }
        // The fitter works from the foot of what was drawn to its top.
        let rect = hand.open.unwrap_or(canvas);
        let y = |v: f64| self.value_y(canvas, sounds(n), which, rect, v as f32);
        let (top, foot) = match hand.open {
            Some(open) => (open.min.y, open.max.y),
            None => {
                let ys = stroke.iter().map(|s| y(s.1));
                let (top, foot) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
                const ROOM: f32 = 12.0;
                (top - ROOM, foot + ROOM)
            }
        };
        let high = f64::from(foot - top);
        let travel = |v: f64| f64::from(foot - y(v)) / high;
        let value = |t: f64| {
            let y = foot - (t * high) as f32;
            f64::from(self.value_at_y(canvas, sounds(n), which, rect, y))
        };
        let sight = Sight {
            beat: self.view.beat_at(song) * CLOSER,
            height: high * CLOSER,
        };
        let seen: Vec<_> = stroke.iter().map(|(at, v)| (*at, travel(*v))).collect();
        let points = fit(&seen, sight, Joins::Straight, value, travel);
        let mut line: Vec<ExprPoint> = points.iter().map(|p| point((p.at, p.value))).collect();
        if !mods.alt {
            for p in &mut line {
                p.value = self.settled(canvas, which, sounds(n), p.value);
            }
        }
        // It starts from what the note said where it was pressed.
        let pressed = stroke[0].1 == f64::from(hand.value);
        if let Some(first) = line.first_mut().filter(|_| pressed) {
            first.value = hand.value;
        }
        line
    }

    /// The bend that takes a note to the key nearest to it bent by `v`, and to one
    /// of those notes are held to at song time `at`.
    fn on_a_key(&self, song: MusicalTime, at: MusicalTime, n: &Note, v: f32) -> f32 {
        let from = sounds(n);
        let key = pitch::nearest(from + v);
        if key == n.pitch {
            return 0.0;
        }
        let key = self.ground().held(at.max(song), self.hold(), key, v.signum() as i32);
        let (lo, hi) = Expr::Pitch.range();
        (pitch::sounds(key) - from).clamp(lo, hi)
    }

    /// A value that is all but on a key, or on nothing or everything for
    /// modulation, is on it.
    fn settled(&self, canvas: Rect, which: Expr, from: f32, v: f32) -> f32 {
        match which {
            Expr::Pitch => {
                let key = pitch::sounds(pitch::nearest(from + v)) - from;
                let y = |v| self.value_y(canvas, from, which, canvas, v);
                match (key - v).abs() <= 0.25 && (y(key) - y(v)).abs() <= ON_A_KEY {
                    true => key,
                    false => v,
                }
            }
            Expr::Modulation | Expr::Pressure => match v {
                v if v < 0.04 => 0.0,
                v if v > 0.96 => 1.0,
                v => v,
            },
        }
    }

    /// Where a value of a note's line is: a bend in the rows of the roll, and
    /// modulation in `bar`, the note's or the one that is open.
    fn value_y(&self, canvas: Rect, from: f32, which: Expr, bar: Rect, v: f32) -> f32 {
        match which {
            Expr::Pitch => {
                let sounds = from + v;
                // A bar is a point short of its row, and its middle with it.
                canvas.min.y + self.state.pitch.y_sounding(sounds, canvas.height()) - 0.5
            }
            Expr::Modulation | Expr::Pressure => bar.max.y - v * bar.height(),
        }
    }

    /// And back, however far off the pointer is.
    fn value_at_y(&self, canvas: Rect, from: f32, which: Expr, bar: Rect, y: f32) -> f32 {
        match which {
            Expr::Pitch => {
                let y = y - canvas.min.y + 0.5;
                self.state.pitch.sounding_at(y, canvas.height()) - from
            }
            Expr::Modulation | Expr::Pressure => ((bar.max.y - y) / bar.height().max(1.0)).clamp(0.0, 1.0),
        }
    }

    /// The right button rubs out the points it passes over, as it does notes
    /// with the other tools: one step of undo for the stroke.
    fn rub_out(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        parts: &[Part],
        which: Expr,
    ) -> Vec<Intent> {
        let key = self.grab_key(ui).with("rub");
        if resp.drag_stopped_by(egui::PointerButton::Secondary) {
            ui.data_mut(|d| d.remove::<Stroke2>(key));
            return Vec::new();
        }
        let dragged = resp.dragged_by(egui::PointerButton::Secondary);
        let Some(now) = resp.interact_pointer_pos() else {
            return Vec::new();
        };
        if !dragged && !resp.secondary_clicked() {
            return Vec::new();
        }
        let was: Stroke2 = ui.data(|d| d.get_temp(key)).unwrap_or(Stroke2 {
            last: ui.input(|i| i.pointer.press_origin()).unwrap_or(now),
            opened: false,
        });
        let over = path(was.last, now);
        // A click is on a point. A sweep need not be: it takes those it passes
        // over or under, between the note and where its line is there, so that one
        // straight along a wave takes all of it.
        let swept = |line: &[ExprPoint], i: usize, part: &Part, n: &Note, bar: Rect| {
            let y = |p: &ExprPoint| self.value_y(canvas, sounds(n), which, bar, p.value);
            let x = canvas.min.x + self.view.x_of(part.start + n.start + line[i].at);
            let beside = &line[i.saturating_sub(1)..line.len().min(i + 2)];
            let ys = beside.iter().map(y).chain([bar.min.y, bar.max.y]);
            let (top, foot) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
            let tall = top - REACH..=foot + REACH;
            over.iter().any(|p| (p.x - x).abs() <= REACH && tall.contains(&p.y))
        };
        let mut cmds = Vec::new();
        for (part, n) in each(parts) {
            let line = n.expression.get(which);
            let bar = self.note_rect(canvas, part.start + n.start, n.len, n);
            let gone: Vec<usize> = match dragged {
                true => (0..line.len()).filter(|i| swept(line, *i, part, n, bar)).collect(),
                false => {
                    let dots = self.points_drawn(canvas, part, n, which, bar);
                    let near = dots.iter().map(|d| (d.1.distance(now), d.0));
                    let near = near.filter(|d| d.0 <= REACH);
                    near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|d| d.1).into_iter().collect()
                }
            };
            if !gone.is_empty() {
                let left = line.iter().enumerate().filter(|(i, _)| !gone.contains(i));
                let left = left.map(|(_, p)| *p).collect();
                cmds.push(bends::set(part.track, part.clip, n.id, which, left));
            }
        }
        if dragged {
            let next = Stroke2 {
                last: now,
                opened: was.opened || !cmds.is_empty(),
            };
            ui.data_mut(|d| d.insert_temp(key, next));
        }
        match (cmds.is_empty(), was.opened) {
            (true, _) => Vec::new(),
            (false, true) => vec![Intent::Amend(cmds)],
            (false, false) => vec![Intent::Command(cmds)],
        }
    }

    // -- the picture ---------------------------------------------------------

    /// The line of a note as it is to be drawn: what is in hand, or its own.
    fn line_of<'n>(&'n self, clip: ClipId, n: &'n Note, which: Expr) -> &'n [ExprPoint] {
        let mut drawn = match self.tools.line() == Some(which) {
            true => self.more.lines.drawn.iter(),
            false => [].iter(),
        };
        let mine = drawn.find(|(c, id, _)| (*c, *id) == (clip, n.id));
        mine.map_or(n.expression.get(which), |(_, _, points)| points)
    }

    /// The points of a note's line that are drawn, and so can be pressed: all
    /// of them where there is room, and else as many as there is room for.
    fn points_drawn(
        &self,
        canvas: Rect,
        part: &Part,
        n: &Note,
        which: Expr,
        bar: Rect,
    ) -> Vec<(usize, Pos2)> {
        const APART: f32 = 5.0;
        let line = self.line_of(part.clip, n, which);
        let mut out: Vec<(usize, Pos2)> = Vec::new();
        for (i, p) in line.iter().enumerate().take_while(|(_, p)| p.at <= n.len) {
            let x = canvas.min.x + self.view.x_of(part.start + n.start + p.at);
            let dot = pos2(x, self.value_y(canvas, sounds(n), which, bar, p.value));
            let room = |(_, last): &(usize, Pos2)| last.distance(dot) >= APART;
            if canvas.x_range().expand(REACH).contains(x) && out.last().is_none_or(room) {
                out.push((i, dot));
            }
        }
        out
    }

    /// Draw what a note has of its own over its `bar`, which is at `pitch` and
    /// starts at `at`: the modulation in the bar, and the bend on the rows it
    /// goes through. With the points of the one the tool in hand draws.
    pub(super) fn paint_lines(
        &self,
        p: &egui::Painter,
        canvas: Rect,
        (part, n): (&Part, &Note),
        (at, bar): (MusicalTime, Rect),
        ink: Color32,
    ) {
        if bar.width() < 4.0 {
            return;
        }
        let tool = self.tools.line();
        for which in [Expr::Pressure, Expr::Modulation, Expr::Pitch] {
            let line = self.line_of(part.clip, n, which);
            if line.is_empty() {
                continue;
            }
            let on = self.more.lines.on.filter(|on| on.hit() == hit_of(part, n));
            let open = self.more.lines.open.filter(|_| tool == Some(which));
            let bar = match open.filter(|_| on.is_some()) {
                Some(open) => {
                    p.rect_filled(open, 2.0, theme::roll_black());
                    let edge = Stroke::new(1.0, theme::selected());
                    p.rect_stroke(open, 2.0, edge, egui::StrokeKind::Outside);
                    open
                }
                None => bar,
            };
            let trace = self.trace(canvas, line, (at, sounds(n)), which, bar);
            // Dark on the bar and light on the open one.
            let (dark, light) = match open.is_some() && on.is_some() {
                true => (ink, ink),
                false => (theme::note_ink(), ink),
            };
            match which {
                // A line alone, broken, so that it is told from the modulation
                // in the same bar.
                Expr::Pressure => {
                    p.extend(egui::Shape::dashed_line(&trace, Stroke::new(1.5, dark), 4.0, 2.0));
                }
                Expr::Modulation => {
                    p.add(under(&trace, bar.max.y, dark.gamma_multiply(0.3)));
                    p.add(egui::Shape::line(trace, Stroke::new(1.5, dark)));
                }
                Expr::Pitch => {
                    // The note's colour over a dark edge: readable across its
                    // own bar and off it, on the rows it bends through.
                    let edge = theme::note_ink().gamma_multiply(0.8);
                    p.add(egui::Shape::line(trace.clone(), Stroke::new(3.5, edge)));
                    p.add(egui::Shape::line(trace, Stroke::new(1.5, light)));
                }
            }
            if tool != Some(which) {
                continue;
            }
            for (i, dot) in self.points_drawn(canvas, part, n, which, bar) {
                let over = on.is_some_and(|on| on.point == Some(i));
                let r = if over { 4.5 } else { 3.0 };
                p.circle_filled(dot, r + 1.0, theme::note_ink());
                p.circle_filled(dot, r, if over { theme::text() } else { light });
            }
        }
    }

    /// Outline the note the pointer is on, which is the one a stroke is for.
    pub(super) fn paint_on_line(&self, p: &egui::Painter, canvas: Rect, parts: &[Part]) {
        if let Some((part, n)) = self.more.lines.on.and_then(|on| self.note(parts, on.hit())) {
            let which = self.tools.line().unwrap_or(Expr::Pitch);
            let bar = self.note_rect(canvas, part.start + n.start, n.len, n);
            let bar = self.more.lines.open.unwrap_or(bar);
            let place = |(at, v): &(MusicalTime, f32)| {
                let x = canvas.min.x + self.view.x_of(*at);
                pos2(x, self.value_y(canvas, sounds(n), which, bar, *v))
            };
            let guide: Vec<Pos2> = self.more.lines.guide.iter().map(place).collect();
            if guide.len() > 1 {
                let ink = theme::text().gamma_multiply(0.6);
                p.extend(egui::Shape::dashed_line(&guide, Stroke::new(1.0, ink), 4.0, 3.0));
            }
        }
        let on = self
            .more
            .lines
            .on
            .filter(|_| self.more.lines.open.is_none());
        if let Some((part, n)) = on.and_then(|on| self.note(parts, on.hit())) {
            let bar = self.note_rect(canvas, part.start + n.start, n.len, n);
            let edge = Stroke::new(1.0, theme::text());
            p.rect_stroke(bar, 1.0, edge, egui::StrokeKind::Inside);
        }
    }

    /// The line of a note as points of the screen, from one side of its bar to
    /// the other.
    fn trace(
        &self,
        canvas: Rect,
        line: &[ExprPoint],
        (at, stands): (MusicalTime, f32),
        which: Expr,
        bar: Rect,
    ) -> Vec<Pos2> {
        let tick = |x: f32| self.view.tick_at(x - canvas.min.x) - at;
        let (from, to) = (tick(bar.min.x), tick(bar.max.x));
        let reads = |at| (at, value_at(line, at).unwrap_or(which.rest()));
        let mut all = vec![reads(from)];
        all.extend(
            line.iter()
                .filter(|p| from < p.at && p.at < to)
                .map(|p| (p.at, p.value)),
        );
        all.push(reads(to));
        let place = |(t, v): (MusicalTime, f32)| {
            let x = canvas.min.x + self.view.x_of(at + t);
            pos2(x, self.value_y(canvas, stands, which, bar, v))
        };
        // Where some rows are folded away, or the keys are unlike steps, what is
        // straight in pitch is not straight on the screen.
        let folded = which == Expr::Pitch && !pitch::is_even();
        let mut out = vec![place(all[0])];
        for w in all.windows(2) {
            // Nor is it where the timeline is even in seconds and the tempo
            // changes on the way.
            let (from, to) = (at + w[0].0, at + w[1].0);
            let wide = match self.view.is_even(from, to) {
                true => 0.0,
                false => self.view.width(from, to) / 4.0,
            };
            let tall = if folded {
                (w[1].1 - w[0].1).abs() * 4.0
            } else {
                0.0
            };
            // Nor what is not straight at all.
            let curved = line.windows(2).any(|s| {
                !s[0].join.is_straight() && s[0].at <= w[0].0 && w[1].0 <= s[1].at && w[0].0 < w[1].0
            });
            let round = match curved {
                true => (self.view.width(from, to) / 2.0).max((w[1].1 - w[0].1).abs()).min(48.0),
                false => 0.0,
            };
            let pieces = tall.max(wide).max(round).ceil().clamp(1.0, 200.0) as i64;
            for k in 1..=pieces {
                let u = k as f32 / pieces as f32;
                let t = w[0].0 + MusicalTime((w[1].0 - w[0].0).0 * k / pieces);
                let v = match curved && k < pieces {
                    true => value_at(line, t).unwrap_or(w[0].1),
                    false => w[0].1 + (w[1].1 - w[0].1) * u,
                };
                out.push(place((t, v)));
            }
        }
        out
    }
}

/// How deep a wave is at `at`: on the line between the places the hand was seen
/// at, and beyond them as at the nearest.
fn depth_at(deep: &[(MusicalTime, f32)], at: MusicalTime) -> f32 {
    let i = deep.partition_point(|d| d.0 <= at);
    match (i.checked_sub(1).map(|i| deep[i]), deep.get(i)) {
        (Some(a), Some(b)) => {
            let u = (at - a.0).0 as f32 / (b.0 - a.0).0.max(1) as f32;
            a.1 + (b.1 - a.1) * u
        }
        (Some(a), None) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => 0.0,
    }
}

/// What a note sounds without its line.
fn sounds(n: &Note) -> f32 {
    Put::from(n).sounds()
}

pub(super) fn hit_of(part: &Part, n: &Note) -> Hit {
    Hit {
        clip: part.clip,
        note: n.id,
        edge: None,
    }
}

/// What is between a line and the foot of its bar.
fn under(line: &[Pos2], foot: f32, ink: Color32) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    for p in line {
        let i = mesh.vertices.len() as u32;
        mesh.colored_vertex(*p, ink);
        mesh.colored_vertex(pos2(p.x, foot), ink);
        if i > 0 {
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i, i + 1);
        }
    }
    egui::Shape::mesh(mesh)
}
