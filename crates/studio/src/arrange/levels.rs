//! **The volume line of a recording**: how loud it is from one moment to the next, drawn on
//! the clip itself and heard before any effect.
//!
//! Shown on every audio clip by a switch of the window's (`view.toggle-levels`), and always
//! where there is one. Only with the switch on does it answer to the hand: a press on the
//! line makes a point of it, a point is dragged wherever it is to be between the two beside
//! it, and a double-click takes it away. It goes with the sound and not with the song, so
//! nothing of it is drawn to the grid.
//!
//! The two sides of a cut have one line between them, and are changed together for as long as
//! it is the same.

use applause_edit::ops::levels;
use applause_edit::ops::tighten;
use applause_model::levels::Levels;

use egui::{Pos2, Vec2};

use super::*;

/// How far from the line, and from a point of it, the hand may be.
const REACH: f32 = 4.0;
const POINT_REACH: f32 = 7.0;
const DOT: f32 = 2.5;
/// The lowest clip that shows it.
const MIN_H: f32 = 24.0;
/// What is at the top of a clip, in decibels; and how far down is none at all.
const TOP: f32 = 12.0;
const BOTTOM: f32 = -60.0;
/// The part of the clip that is for louder than it is.
const OVER: f32 = 0.3;

/// What the arrangement knows of them.
#[derive(Default)]
pub struct Lines {
    /// Whether they are all shown, and can be drawn.
    pub on: bool,
    /// The clips as they are while a point is dragged.
    pub(super) now: Vec<AudioClip>,
}

impl Lines {
    pub fn shown(on: bool) -> Self {
        Self { on, now: Vec::new() }
    }
}

/// A point of a clip's line that is in hand.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct InHand {
    /// Which moment of the recording it is at, in seconds.
    pub at: f64,
    /// Whether it is there already, or to be made of the line.
    pub there: bool,
    /// From the pointer to it, in points.
    pub off: Vec2,
}

/// A drag of one.
#[derive(Clone, Debug)]
pub(super) struct Drawing {
    now: Vec<(TrackId, ClipId, Levels)>,
    db: f32,
}

/// How far down a clip's height a level is, from 0 to 1.
fn down(db: f32) -> f32 {
    match db >= 0.0 {
        true => OVER * (1.0 - db / TOP).clamp(0.0, 1.0),
        false => OVER + (1.0 - OVER) * (1.0 - (1.0 - (db / BOTTOM).clamp(0.0, 1.0)).powi(2)),
    }
}

/// The level that is so far down.
fn level(down: f32) -> f32 {
    let down = down.clamp(0.0, 1.0);
    match down <= OVER {
        true => TOP * (1.0 - down / OVER),
        false => BOTTOM * (1.0 - (1.0 - (down - OVER) / (1.0 - OVER)).max(0.0).sqrt()),
    }
}

/// The rows of a clip's body that the line has, from its top and bottom.
fn room(top: f32, bottom: f32) -> (f32, f32) {
    (top + 3.0, bottom - 3.0)
}

fn y_of(db: f32, (top, bottom): (f32, f32)) -> f32 {
    top + down(db) * (bottom - top)
}

impl Arrange<'_> {
    fn x_of_second(&self, at: f64) -> f32 {
        self.view.x_of(MusicalTime::from_beats(self.doc.tempo.beat_at_seconds(at)))
    }

    /// The points of a clip's line on the canvas, in the order they are heard: which moment
    /// of the recording each is, how far along, and how loud.
    fn line_of(&self, clip: &AudioClip) -> Vec<(f64, f32, f32)> {
        let all = levels::heard(self.doc, self.rate, clip);
        all.into_iter().map(|(at, heard, db)| (at, self.x_of_second(heard), db)).collect()
    }

    /// What of `clip`'s line is at a place on the canvas, the clip being `body` high there.
    pub(super) fn level_at(&self, clip: &AudioClip, x: f32, y: f32, body: (f32, f32)) -> Option<InHand> {
        if !self.levels.on || body.1 - body.0 < MIN_H {
            return None;
        }
        let (line, room) = (self.line_of(clip), room(body.0, body.1));
        let (left, right) = (self.view.x_of(clip.start), self.view.x_of(clip.start + clip.len));
        let off = |p: &(f64, f32, f32)| vec2(p.1 - x, y_of(p.2, room) - y);
        let inside = line.iter().filter(|p| p.1 >= left - 1.0 && p.1 <= right + 1.0);
        let near = inside.min_by(|a, b| off(a).length().total_cmp(&off(b).length()));
        if let Some(p) = near.filter(|p| off(p).length() <= POINT_REACH) {
            return Some(InHand { at: p.0, there: true, off: off(p) });
        }
        let heard = self.doc.tempo.seconds_at(self.view.tick_at(x));
        let at = tighten::moment_at(self.doc, self.rate, clip, heard);
        let away = y_of(clip.levels.db_at(at), room) - y;
        (away.abs() <= REACH).then_some(InHand { at, there: false, off: vec2(0.0, away) })
    }

    /// Every clip that has the line that `clip` has, being cut from one recording with it.
    fn of_one_line(&self, track: TrackId, clip: ClipId) -> Vec<(TrackId, AudioClip)> {
        let Some(c) = self.audio(track, clip) else {
            return Vec::new();
        };
        let mut run = tighten::with_its_run(self.doc, self.rate, track, clip);
        run.retain(|(_, o)| o.levels == c.levels);
        run
    }

    /// The drag under way, from where the pointer is this frame.
    pub(super) fn drawing_level(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        rows: &Rows,
    ) -> Option<Drawing> {
        let grab: Grab = ui.data(|d| d.get_temp(grab_key(ui)))?;
        let Grab::Level { track, clip, hand } = grab else {
            return None;
        };
        let p = resp.interact_pointer_pos()? - canvas.min + hand.off;
        let c = self.audio(track, clip)?;
        let band = rows.bands().iter().find(|b| {
            b.row.is_track() && self.strip(b.row).id == track
        })?;
        let body = body_span(band.top, band.h);
        let room = room(body.0, body.1);
        let db = level((p.y - room.0) / (room.1 - room.0).max(1.0));
        // Level with itself to the eye is level.
        let db = if db.abs() < 0.25 { 0.0 } else { (db * 10.0).round() / 10.0 };
        // Between the points beside it, and in the clip.
        let others = c.levels.without(if hand.there { hand.at } else { f64::MIN });
        let heard = |at| tighten::heard_at(self.doc, self.rate, c, at);
        let was = heard(hand.at);
        let tempo = &self.doc.tempo;
        let ends = (tempo.seconds_at(c.start), tempo.seconds_at(c.start + c.len));
        let beside = || others.points().iter().map(|p| heard(p.at));
        let before = beside().filter(|t| *t < was).fold(ends.0 - 0.01, f64::max);
        let after = beside().filter(|t| *t > was).fold(ends.1 + 0.01, f64::min);
        let to = tighten::between(tempo.seconds_at(self.view.tick_at(p.x)), (before, after));
        let now = others.with(tighten::moment_at(self.doc, self.rate, c, to), db);
        let all = self.of_one_line(track, clip);
        Some(Drawing { now: all.iter().map(|(t, o)| (*t, o.id, now.clone())).collect(), db })
    }

    /// Have the clips drawn as they are to be.
    pub(super) fn show_drawing(&mut self, going: Option<&Drawing>) {
        let of = |(track, clip, levels): &(TrackId, ClipId, Levels)| {
            let c = self.audio(*track, *clip)?;
            Some(AudioClip { levels: levels.clone(), ..c.clone() })
        };
        self.levels.now = going.map_or(Vec::new(), |g| g.now.iter().filter_map(of).collect());
    }

    /// The line of a clip, as it is being drawn if it is.
    pub(super) fn levels_now(&self, clip: &AudioClip) -> Levels {
        let now = self.levels.now.iter().find(|c| c.id == clip.id);
        now.unwrap_or(clip).levels.clone()
    }

    /// One frame of it: the words by the pointer, and when it is let go, the edit.
    pub(super) fn draw_level(
        &self,
        ui: &Ui,
        resp: &Response,
        canvas: Rect,
        going: &Drawing,
    ) -> Vec<Intent> {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if !resp.drag_stopped() {
            if let Some(p) = resp.interact_pointer_pos() {
                let words = match going.db <= BOTTOM + 0.5 {
                    true => "silent".to_string(),
                    false => format!("{:+.1} dB", going.db).replace('-', "−"),
                };
                crate::beside::show(ui, canvas, p, &words);
            }
            return Vec::new();
        }
        self.lined(&going.now)
    }

    /// The edit that gives clips these lines.
    fn lined(&self, now: &[(TrackId, ClipId, Levels)]) -> Vec<Intent> {
        let set = |(track, clip, to): &(TrackId, ClipId, Levels)| {
            levels::set(*track, self.audio(*track, *clip)?, to.clone())
        };
        let cmds: Vec<_> = now.iter().filter_map(set).collect();
        match cmds.is_empty() {
            true => Vec::new(),
            false => vec![Intent::Command(cmds)],
        }
    }

    /// A double-click: the point that is there goes, or there is one where there was none.
    pub(super) fn point_or_none(&self, track: TrackId, clip: ClipId, hand: InHand) -> Vec<Intent> {
        let Some(c) = self.audio(track, clip) else {
            return Vec::new();
        };
        let to = match hand.there {
            true => c.levels.without(hand.at),
            false => c.levels.with(hand.at, c.levels.db_at(hand.at)),
        };
        let all = self.of_one_line(track, clip);
        self.lined(&all.iter().map(|(t, o)| (*t, o.id, to.clone())).collect::<Vec<_>>())
    }

    /// The line on a clip, and its points where they can be taken hold of.
    pub(super) fn paint_levels(&self, p: &egui::Painter, canvas: Rect, r: Rect, c: &AudioClip) {
        if r.height() < MIN_H || !self.levels.on && c.levels.is_empty() {
            return;
        }
        let room = room(r.min.y, r.max.y);
        let line = self.line_of(c);
        let at = |x: f32, db: f32| pos2(canvas.min.x + x, y_of(db, room));
        // Straight from point to point to the ear, and so a curve where it goes far.
        let mut path: Vec<Pos2> = Vec::new();
        let first = line.first().map_or(0.0, |p| p.2);
        path.push(pos2(r.min.x, y_of(first, room)));
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let steps = ((b.2 - a.2).abs() / 6.0).ceil().clamp(1.0, 12.0) as usize;
            path.extend((0..steps).map(|k| {
                let u = k as f32 / steps as f32;
                at(a.1 + (b.1 - a.1) * u, a.2 + (b.2 - a.2) * u)
            }));
        }
        path.extend(line.last().map(|p| at(p.1, p.2)));
        let last = line.last().map_or(0.0, |p| p.2);
        path.push(pos2(path.last().map_or(r.max.x, |p| p.x.max(r.max.x)), y_of(last, room)));
        let ink = theme::clip_mix();
        let strength = match (self.levels.on, c.levels.is_empty()) {
            (true, false) => 0.95,
            (true, true) => 0.5,
            (false, _) => 0.55,
        };
        let p = p.with_clip_rect(r.intersect(p.clip_rect()));
        if path[0].x > path[1].x {
            path.remove(0);
        }
        // Dark under it, to be seen on a waveform as light as it is.
        let under = Color32::from_black_alpha((150.0 * strength) as u8);
        p.add(egui::Shape::line(path.clone(), Stroke::new(3.0, under)));
        p.add(egui::Shape::line(path, Stroke::new(1.2, ink.gamma_multiply(strength))));
        if self.levels.on {
            for (_, x, db) in line {
                p.circle(at(x, db), DOT, ink, Stroke::new(1.0, under));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_read_where_it_is_drawn() {
        for db in [12.0, 6.0, 0.0, -0.5, -6.0, -24.0, -59.0] {
            assert!((level(down(db)) - db).abs() < 0.01, "{db}: {}", level(down(db)));
        }
        assert_eq!((down(99.0), down(-99.0)), (0.0, 1.0));
    }
}
