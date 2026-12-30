//! **The tube**, from the side: the mouth at the left, the end the sound comes
//! out of at the right, and about as long as it is for what it plays.
//!
//! What sounds is seen to stand in it. A wave goes to the end and comes back,
//! and where the two meet it swings and where they cancel it is still; how many
//! such places there are is which partial of the tube the note is. What makes
//! the tube shorter, holes, keys, valves or a slide, stands as it does for the
//! note that is loudest.
//!
//! The ring at the mouth is how hard it is blown and how open the mouth is; the
//! one at the end is how high the end lets out what is in the tube; and a hand
//! or a plunger over the bell is taken hold of where there is one. The tube
//! sounds where it is pressed: further from the mouth is lower, and further up
//! is the next partial.

use applause_session::winds::params::{param as p, Values};
use applause_session::winds::tube::Bore;
use applause_session::winds::Told;
use applause_session::Audition;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, CornerRadius, Painter, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
};

use super::{accent, WIDTH};
use crate::faces::controls::small;
use crate::faces::desk::Desk;
use crate::faces::plot;
use crate::faces::signal::Live;
use crate::faces::well;
use crate::intent::Intent;
use crate::{a11y, theme};

const HEIGHT: f32 = 214.0;
/// Pieces the tube and what stands in it are drawn in.
const PIECES: usize = 48;
/// The most who are followed.
const MOST: usize = 16;
/// How many are seen in one tube, the loudest.
const BLUR: usize = 4;
/// The highest partial that is offered to the mouse.
const HIGHEST: u32 = 12;
/// How fast a slide is seen to move: this much of the way in a second, over
/// and over.
const SLIDES: f32 = 30.0;

/// Somebody who plays.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Blowing {
    pub who: usize,
    /// Semitones, as it sounds.
    pub pitch: f32,
    /// From 0, where it is not to be seen any more, to 1.
    pub loud: f32,
    pub breath: f32,
    pub hard: f32,
    /// Which partial it is of a tube of what pitch.
    pub partial: u32,
    pub tube: f32,
    /// How far open the hand over the bell is.
    pub hand: f32,
}

/// What moves between one frame and the next.
#[derive(Default)]
pub struct Moving {
    pub on: Vec<Blowing>,
    /// The way of playing the last key switch chose.
    pub way: Option<usize>,
    /// How far round what somebody plays has gone, by who it is.
    round: Vec<(usize, f32)>,
    /// How far the breath has got.
    air: f32,
    /// By how many semitones the tube is shorter than it can be.
    shorter: Option<f32>,
    at: f64,
}

impl Moving {
    /// Take in the last thing that was said: whose way it is, and then
    /// everybody who plays.
    pub fn follow(&mut self, live: &Live, v: &Values, now: f64) {
        let dt = ((now - self.at) as f32).clamp(0.0, 0.1);
        self.at = now;
        self.on.clear();
        for row in live.told.back(MOST + 1) {
            match Told::read(row) {
                Some(Told::Way(way)) => {
                    self.way = way;
                    self.on.clear();
                }
                Some(Told::Note {
                    who,
                    pitch,
                    loud,
                    breath,
                    hard,
                    partial,
                    tube,
                    hand,
                }) => {
                    let db = 20.0 * loud.max(1e-6).log10();
                    self.on.push(Blowing {
                        who,
                        pitch,
                        loud: ((db + 62.0) / 62.0).clamp(0.0, 1.0),
                        breath,
                        hard,
                        partial: partial.max(1),
                        tube,
                        hand,
                    });
                }
                None => {}
            }
        }
        self.on.retain(|s| s.loud > 0.0);
        let on = &self.on;
        self.round.retain(|r| on.iter().any(|s| s.who == r.0));
        for s in on {
            // Low notes swing slowly and high ones fast, so far as an eye can
            // tell: all of it is some hundred times too slow.
            let by = dt * (1.7 * ((s.pitch - 50.0) / 30.0).exp2()).clamp(0.8, 5.0);
            match self.round.iter_mut().find(|r| r.0 == s.who) {
                Some(r) => r.1 = (r.1 + by).fract(),
                None => self.round.push((s.who, 0.0)),
            }
        }
        let breath = on.iter().fold(0.0f32, |a, s| a.max(s.breath));
        self.air = (self.air + 1.6 * dt * breath).fract();
        let to = self.loudest().map_or(v.get(p::SPAN), |s| short(v, s));
        let was = self.shorter.unwrap_or(to);
        self.shorter = Some(was + (to - was) * (1.0 - (-SLIDES * dt).exp()));
    }

    fn loudest(&self) -> Option<&Blowing> {
        self.on.iter().max_by(|a, b| a.loud.total_cmp(&b.loud))
    }

    /// Whether a slide is still on its way.
    pub fn slides(&self, v: &Values) -> bool {
        let to = self.loudest().map_or(v.get(p::SPAN), |s| short(v, s));
        self.shorter.is_some_and(|s| (s - to).abs() > 0.02)
    }

    fn round(&self, s: &Blowing) -> f32 {
        let found = self.round.iter().find(|r| r.0 == s.who);
        found.map_or(0.0, |r| r.1)
    }
}

/// By how many semitones the tube is shortened for a note. The tube is as it is
/// fingered, whatever keys the instrument is played from.
fn short(v: &Values, s: &Blowing) -> f32 {
    (s.tube - v.get(p::TUBE)).clamp(0.0, v.get(p::SPAN))
}

/// What makes the tube longer and shorter, as the parameter counts them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Moves {
    Holes,
    Keys,
    Valves,
    Slide,
    Nothing,
}

/// Which valves are down for a note so many semitones under the open tube: the
/// second is worth one, the first two, the third three and the fourth five.
pub fn valves(lower: u32) -> [bool; 4] {
    match lower {
        0 => [false, false, false, false],
        1 => [false, true, false, false],
        2 => [true, false, false, false],
        3 => [true, true, false, false],
        4 => [false, true, true, false],
        5 => [true, false, true, false],
        6 => [true, true, true, false],
        7 => [true, false, false, true],
        8 => [true, true, false, true],
        9 => [false, true, true, true],
        10 => [true, false, true, true],
        _ => [true, true, true, true],
    }
}

/// Where everything is.
struct Lay<'v> {
    v: &'v Values,
    /// The middle of the mouth's end of the tube, and how long the tube is at
    /// its longest.
    mouth: Pos2,
    long: f32,
    /// How much of that there is now.
    is: f32,
    bore: Bore,
    moves: Moves,
}

impl<'v> Lay<'v> {
    fn new(v: &'v Values, whole: Rect, shorter: f32) -> Self {
        let room = Rect::from_min_max(whole.min + vec2(78.0, 16.0), whole.max - vec2(74.0, 26.0));
        // A tuba is ten times as long as a piccolo, and both are to be seen.
        let part = 1.0 - 0.6 * ((v.get(p::TUBE) - 16.0) / 74.0).clamp(0.0, 1.0);
        let long = room.width() * part;
        let moves = match v.get(p::MOVES) as u32 {
            0 => Moves::Holes,
            1 => Moves::Keys,
            2 => Moves::Valves,
            3 => Moves::Slide,
            _ => Moves::Nothing,
        };
        let bore = v.bore();
        let long = if bore == Bore::Vessel {
            0.62 * long
        } else {
            long
        };
        let is = match moves {
            _ if bore == Bore::Vessel => 1.0,
            Moves::Slide | Moves::Nothing => (-shorter / 12.0).exp2(),
            _ => 1.0,
        };
        Self {
            v,
            mouth: pos2(room.center().x - 0.5 * long, room.center().y),
            long,
            is,
            bore,
            moves,
        }
    }

    /// Half as wide as it is, `x` of the way from the mouth to its end.
    fn wide(&self, x: f32) -> f32 {
        let slender = self.v.get(p::BLOWN) as u32 == 1;
        match self.bore {
            Bore::Closed => 24.0 + 13.0 * ((x - 0.88) / 0.12).clamp(0.0, 1.0).powi(2),
            Bore::Open => 22.0,
            Bore::Cone if slender => 6.0 + 25.0 * x + 9.0 * ((x - 0.9) / 0.1).max(0.0).powi(2),
            Bore::Cone => 8.0 + 42.0 * x + 14.0 * ((x - 0.88) / 0.12).max(0.0).powi(2),
            Bore::Flared => 14.0 + 4.0 * x + 54.0 * (-8.5 * (1.0 - x)).exp(),
            Bore::Vessel => 66.0 * (1.0 - (2.0 * x - 1.0).powi(2)).max(0.0).sqrt(),
        }
    }

    /// `x` of the way from the mouth to where the tube ends now, on the axis.
    fn on(&self, x: f32) -> Pos2 {
        self.mouth + vec2(self.long * self.is * x, 0.0)
    }

    fn end(&self) -> Pos2 {
        self.on(1.0)
    }

    /// How far from the mouth the tube is let out that is so many semitones
    /// shorter, as [`on`](Self::on) has it.
    fn let_out(&self, shorter: f32) -> f32 {
        match self.moves {
            Moves::Holes | Moves::Keys if self.bore != Bore::Vessel => (-shorter / 12.0).exp2(),
            _ => 1.0,
        }
    }

    /// The note that is under the mouse, as it sounds: which partial of the
    /// tube how much shorter.
    fn note(&self, at: Pos2, whole: Rect) -> Option<(f32, u32, f32)> {
        let v = self.v;
        let span = v.get(p::SPAN);
        let (lowest, highest) = (v.get(p::LOWEST), v.get(p::HIGHEST));
        let part = ((at.x - self.mouth.x) / self.long).clamp(0.01, 1.0);
        let up = match self.bore {
            Bore::Vessel => (1.0 - part) * span,
            _ => -12.0 * part.log2(),
        };
        let up = up.round().clamp(0.0, span);
        let tube = v.get(p::TUBE) + up;
        let step = if self.bore == Bore::Closed { 2 } else { 1 };
        let one = self.bore == Bore::Vessel || self.moves == Moves::Nothing && span > 0.0;
        let most = if one { 1 } else { HIGHEST };
        let of = |k: u32| tube + 12.0 * (k as f32).log2();
        let there = |k: &u32| (lowest - 0.5..=highest + 0.5).contains(&of(*k));
        let all: Vec<u32> = (1..=most).step_by(step).filter(there).collect();
        let high = ((whole.max.y - at.y) / whole.height()).clamp(0.0, 0.999);
        let partial = *all.get((high * all.len() as f32) as usize)?;
        Some((of(partial), partial, up))
    }
}

/// The tube, and everything that can be done to it with a mouse.
pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, moving: &Moving) {
    let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH - 16.0, HEIGHT), Sense::click_and_drag());
    a11y::button(&resp, "The tube");
    if !moving.on.is_empty() || moving.slides(v) {
        crate::calm::here(ui, rect);
        crate::pace::next(ui.ctx(), 60.0);
    }
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    let shorter = moving.shorter.unwrap_or(v.get(p::SPAN));
    let lay = Lay::new(v, rect, shorter);
    let down = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    let at = resp
        .interact_pointer_pos()
        .filter(|_| down || resp.clicked());
    let over = at.or(resp.hover_pos());
    let under = over.and_then(|at| lay.note(at, rect));
    if let Some((pitch, ..)) = at.and(under) {
        desk.out.push(Intent::Audition(Audition {
            track: desk.track,
            pitch: (pitch - v.get(p::TRANSPOSE)).round().clamp(0.0, 127.0) as u8,
            velocity: 0.8,
            channel: 0,
        }));
    }
    let loudest = moving.loudest();
    breath(&painter, &lay, moving);
    lips(
        &painter,
        &lay,
        loudest.map_or(0.0, |s| s.loud * swing(moving.round(s))),
    );
    let mute = Mute::of(v);
    if let Some(m) = &mute {
        m.inside(&painter, &lay);
    }
    body(&painter, &lay);
    let mut on: Vec<&Blowing> = moving.on.iter().collect();
    on.sort_by(|a, b| b.loud.total_cmp(&a.loud));
    for s in on.iter().take(BLUR).rev() {
        stands(&painter, &lay, s, moving.round(s));
    }
    works(&painter, &lay, loudest.map(|_| shorter));
    let loud = loudest.map_or(0.0, |s| s.loud);
    let phase = loudest.map_or(0.0, |s| moving.round(s));
    let hand = loudest.map_or(0.01 * v.get(p::HAND), |s| s.hand);
    lets_out(
        &painter,
        &lay,
        loud,
        phase,
        mute.as_ref().map_or(0.0, |m| m.out),
    );
    if let Some(m) = mute {
        m.outside(desk, ui, &painter, &lay, hand);
    }
    mouth(desk, ui, &painter, &lay);
    end(desk, ui, &painter, &lay, rect);
    said(&painter, rect, v, loudest, under.filter(|_| resp.hovered()));
    plot::rim(&painter, rect);
}

/// Where in its swing something is, a turn being one: from -1 to 1.
fn swing(t: f32) -> f32 {
    (std::f32::consts::TAU * t).cos()
}

/// The walls.
fn body(painter: &Painter, lay: &Lay<'_>) {
    let colour = theme::text_dim();
    let (mut upper, mut lower) = (Vec::new(), Vec::new());
    let mut inside = Mesh::default();
    let fill = colour.gamma_multiply(0.10);
    for k in 0..=PIECES {
        // Closer together where a bell opens.
        let x = 1.0 - (1.0 - k as f32 / PIECES as f32).powf(1.4);
        let (at, r) = (lay.on(x), vec2(0.0, lay.wide(x)));
        upper.push(at - r);
        lower.push(at + r);
        let i = inside.vertices.len() as u32;
        inside.colored_vertex(at - r, fill);
        inside.colored_vertex(at + r, fill);
        if k > 0 {
            inside.add_triangle(i - 2, i - 1, i);
            inside.add_triangle(i - 1, i, i + 1);
        }
    }
    painter.add(Shape::mesh(inside));
    let wall = Stroke::new(1.8, colour.gamma_multiply(0.9));
    for line in [upper, lower] {
        painter.add(Shape::line(line, wall));
    }
    if lay.moves == Moves::Slide && lay.bore != Bore::Vessel {
        // What is moved goes over what stays.
        let (from, to) = (lay.on(0.22), lay.on(0.62));
        for side in [-1.0, 1.0] {
            let at = side * (lay.wide(0.4) + 2.5);
            let ends = [from + vec2(0.0, at), to + vec2(0.0, at)];
            painter.line_segment(ends, Stroke::new(2.6, colour));
        }
        let stay = lay.on(0.62) + vec2(0.0, lay.wide(0.62) + 2.5);
        painter.line_segment([stay, stay + vec2(0.0, 13.0)], Stroke::new(2.2, colour));
    }
}

/// How far the air swings `x` of the way along: from -1 to 1, 1 being as far as
/// it does anywhere.
pub fn amplitude(bore: Bore, partial: f32, x: f32) -> f32 {
    use std::f32::consts::PI;
    match bore {
        // Most of it where the reed is, and none where the tube lets go.
        Bore::Closed => (0.5 * PI * partial * x).cos(),
        Bore::Flared => (PI * (partial - 0.5) * x).cos(),
        Bore::Open => (PI * partial * x).sin(),
        Bore::Cone => {
            let at = PI * partial * x;
            if at < 1e-3 {
                1.0
            } else {
                at.sin() / at
            }
        }
        Bore::Vessel => 1.0,
    }
}

/// One that sounds: how far it swings, faintly, and where it is now.
fn stands(painter: &Painter, lay: &Lay<'_>, s: &Blowing, t: f32) {
    let colour = accent();
    if lay.bore == Bore::Vessel {
        // The whole of it at once, like something that breathes.
        let part = s.loud * (0.55 + 0.35 * swing(t));
        let to = |x: f32| lay.on(0.5 + (x - 0.5) * part);
        let mut round: Vec<Pos2> = Vec::with_capacity(2 * PIECES);
        for (up, k) in (0..PIECES)
            .map(|k| (-1.0, k))
            .chain((0..PIECES).rev().map(|k| (1.0, k)))
        {
            let x = k as f32 / (PIECES - 1) as f32;
            round.push(to(x) + vec2(0.0, up * lay.wide(x) * part));
        }
        let line = Stroke::new(1.2, colour.gamma_multiply(0.4 + 0.6 * s.loud));
        let fill = colour.gamma_multiply(0.10 + 0.25 * s.loud);
        painter.add(Shape::convex_polygon(round, fill, line));
        return;
    }
    let out = lay.let_out(short(lay.v, s));
    let partial = s.partial as f32;
    // The harder it is blown the more there is in it besides the note.
    let more = 0.55 * s.hard.clamp(0.0, 1.0);
    let step = if lay.bore == Bore::Closed { 3.0 } else { 2.0 };
    let (one, two) = (swing(t), swing(step * t));
    let mut belly = Mesh::default();
    let faint = colour.gamma_multiply(0.12 + 0.18 * s.loud);
    let mut line = Vec::with_capacity(PIECES + 1);
    let fine = PIECES.max(6 * s.partial as usize).min(2 * PIECES);
    for k in 0..=fine {
        let x = k as f32 / fine as f32;
        let a = amplitude(lay.bore, partial, x);
        let b = more * amplitude(lay.bore, step * partial, x);
        let r = 0.86 * lay.wide(x * out) * s.loud / (1.0 + more);
        let at = lay.on(x * out);
        line.push(at - vec2(0.0, r * (a * one + b * two)));
        let most = vec2(0.0, r * (a.abs() + b.abs()));
        let i = belly.vertices.len() as u32;
        belly.colored_vertex(at + most, faint);
        belly.colored_vertex(at - most, faint);
        if k > 0 {
            belly.add_triangle(i - 2, i - 1, i);
            belly.add_triangle(i - 1, i, i + 1);
        }
    }
    painter.add(Shape::mesh(belly));
    let lit = theme::text_dim().lerp_to_gamma(colour, 0.4 + 0.6 * s.loud);
    painter.add(Shape::line(line, Stroke::new(1.8, lit)));
}

/// What makes it shorter and longer, as it stands for a tube that is `shorter`
/// by so much, if anybody plays.
fn works(painter: &Painter, lay: &Lay<'_>, shorter: Option<f32>) {
    let (colour, dim) = (accent(), theme::text_dim());
    let span = lay.v.get(p::SPAN).round();
    match lay.moves {
        Moves::Holes | Moves::Keys => {
            for k in 1..=span as u32 {
                let vessel = lay.bore == Bore::Vessel;
                let x = match vessel {
                    true => 0.86 - 0.66 * (k - 1) as f32 / (span - 1.0).max(1.0),
                    false => (-(k as f32) / 12.0).exp2(),
                };
                let on = lay.on(x) - vec2(0.0, lay.wide(x));
                // Everything is shut as far as the first that is open.
                let shut = shorter.is_some_and(|s| k as f32 > s + 0.5);
                let line = Stroke::new(1.2, dim);
                if lay.moves == Moves::Holes {
                    let fill = if shut { colour } else { well() };
                    painter.circle(on, 3.0, fill, line);
                    continue;
                }
                let wide = (0.055 * lay.long * x).clamp(4.0, 11.0);
                let up = if shut { 2.5 } else { 7.0 };
                let pad = Rect::from_center_size(on - vec2(0.0, up), vec2(wide, 3.0));
                let fill = if shut {
                    colour
                } else {
                    dim.gamma_multiply(0.7)
                };
                painter.line_segment([on, pad.center_bottom()], Stroke::new(1.0, dim));
                painter.rect_filled(pad, CornerRadius::same(1), fill);
            }
        }
        Moves::Valves => {
            let down = shorter.map_or([false; 4], |s| valves((span - s).round().max(0.0) as u32));
            let count = if span > 6.5 { 4 } else { 3 };
            for (k, down) in down.into_iter().take(count).enumerate() {
                let at = lay.on(0.40) + vec2(21.0 * k as f32, 0.0);
                let r = lay.wide(0.45);
                let case = Rect::from_center_size(at + vec2(0.0, 4.0), vec2(13.0, 2.0 * r + 24.0));
                let fill = match down {
                    true => colour.gamma_multiply(0.45),
                    false => well().lerp_to_gamma(dim, 0.22),
                };
                let line = Stroke::new(1.4, dim);
                painter.rect(case, CornerRadius::same(3), fill, line, StrokeKind::Middle);
                let top = case.center_top() - vec2(0.0, if down { 3.0 } else { 12.0 });
                painter.line_segment([case.center_top(), top], Stroke::new(2.0, dim));
                let cap = if down { colour } else { dim };
                painter.line_segment(
                    [top - vec2(5.0, 0.0), top + vec2(5.0, 0.0)],
                    Stroke::new(3.0, cap),
                );
            }
        }
        Moves::Slide | Moves::Nothing => {}
    }
}

/// What it is blown with: `open` is where the reed or the lips are in their
/// swing.
fn lips(painter: &Painter, lay: &Lay<'_>, open: f32) {
    let v = lay.v;
    let wide = lay.wide(0.0);
    let at = lay.on(0.0);
    let dim = theme::text_dim();
    let stroke = Stroke::new(1.8, dim.gamma_multiply(0.9));
    let gap = 1.5 + 0.055 * v.get(p::OPENING) + 1.6 * open;
    let shape = |points: Vec<Pos2>| {
        let fill = well().lerp_to_gamma(dim, 0.25);
        painter.add(Shape::convex_polygon(points, fill, stroke));
    };
    match v.get(p::BLOWN) as u32 {
        // A beak, with the reed under it.
        0 => {
            let tip = at - vec2(38.0, 0.0);
            shape(vec![at + vec2(0.0, -wide), at + vec2(0.0, 0.3 * wide), tip]);
            let reed = [at + vec2(0.0, 0.8 * wide), tip + vec2(2.0, gap)];
            painter.line_segment(reed, Stroke::new(2.6, accent()));
        }
        1 => {
            // Two blades, bent towards each other.
            for side in [-1.0f32, 1.0] {
                let on = |k: i32| {
                    let x = k as f32 / 8.0;
                    let bent =
                        0.5 * gap * (1.0 - x) + (3.0 + 2.0 * x) * (std::f32::consts::PI * x).sin();
                    at - vec2(34.0 * (1.0 - x), -side * (bent + 2.0 * x))
                };
                let blade = (0..=8).map(on).collect();
                painter.add(Shape::line(blade, Stroke::new(2.2, accent())));
            }
        }
        2 => {
            // A cup, and what is held to it.
            let cup = |side: f32| {
                [
                    at + vec2(0.0, side * 0.45 * wide),
                    at + vec2(-9.0, side * 7.0),
                    at + vec2(-20.0, side * 14.0),
                ]
            };
            for side in [-1.0, 1.0] {
                painter.add(Shape::line(cup(side).to_vec(), stroke));
                let lip = at + vec2(-25.0, side * (6.0 + 0.5 * gap));
                painter.circle(
                    lip,
                    6.0,
                    accent().gamma_multiply(0.55),
                    Stroke::new(1.2, accent()),
                );
            }
        }
        _ => {
            // A slit between two lips, and an edge the breath is split by.
            let aim = 0.02 * (v.get(p::EDGE) - 30.0);
            let edge = at - vec2(2.0, 0.0);
            shape(vec![
                edge,
                at + vec2(16.0, -0.55 * wide),
                at + vec2(16.0, 0.0),
            ]);
            let from = at - vec2(34.0, 0.0);
            let to = edge - vec2(0.0, 5.0 * aim + 5.0 * open);
            painter.line_segment(
                [from, to],
                Stroke::new(gap.max(1.2), accent().gamma_multiply(0.6)),
            );
            for side in [-1.0, 1.0] {
                let lip = from + vec2(-3.0, side * (5.0 + 0.5 * gap));
                painter.circle(
                    lip,
                    5.0,
                    accent().gamma_multiply(0.55),
                    Stroke::new(1.2, accent()),
                );
            }
        }
    }
}

/// The breath, on its way in.
fn breath(painter: &Painter, lay: &Lay<'_>, moving: &Moving) {
    let much = moving.on.iter().fold(0.0f32, |a, s| a.max(s.breath));
    if much <= 0.01 {
        return;
    }
    let from = lay.on(0.0) - vec2(74.0, 0.0);
    for k in 0..5 {
        let row = k as f32 - 2.0;
        let t = (moving.air * 2.0 + 0.37 * k as f32).fract();
        let x = 34.0 * t;
        // It draws together where it goes in.
        let y = row * 6.0 * (1.0 - 0.7 * t);
        let alpha = 0.6 * much * (std::f32::consts::PI * t).sin();
        let at = from + vec2(x, y);
        painter.line_segment(
            [at, at + vec2(9.0, -0.3 * row)],
            Stroke::new(1.3, theme::text().gamma_multiply(alpha)),
        );
    }
}

/// What gets out, as loud as it is. `over` is how far out something stands that
/// is in the way.
fn lets_out(painter: &Painter, lay: &Lay<'_>, loud: f32, phase: f32, over: f32) {
    if loud <= 0.0 {
        return;
    }
    let wide = lay.wide(1.0).max(12.0);
    let at = lay.end() + vec2(over - 0.5 * wide, 0.0);
    for k in 0..3 {
        let far = (k as f32 + phase) / 3.0;
        let radius = 0.95 * wide + 8.0 + 34.0 * far;
        let alpha = loud * loud * (1.0 - far) * 0.8;
        let arc = (-10..=10).map(|n| {
            let a = 0.062 * n as f32;
            at + radius * vec2(a.cos(), a.sin())
        });
        let stroke = Stroke::new(1.6, accent().gamma_multiply(alpha));
        painter.add(Shape::line(arc.collect(), stroke));
    }
}

/// What is in the bell or over it.
struct Mute {
    /// Its outline in the bell: how far out from the end, and how wide as a
    /// part of the bell.
    is: &'static [(f32, f32)],
    /// How far out it stands.
    out: f32,
    /// Whether it is a hand that opens and shuts.
    hand: bool,
}

impl Mute {
    fn of(v: &Values) -> Option<Mute> {
        let mute = |is, out, hand| Some(Mute { is, out, hand });
        match v.get(p::MUTE) as u32 {
            0 => None,
            1 => mute(&[(-34.0, 0.20), (12.0, 0.62), (16.0, 0.62)], 16.0, false),
            2 => mute(
                &[
                    (-34.0, 0.20),
                    (3.0, 0.45),
                    (6.0, 0.94),
                    (20.0, 0.90),
                    (22.0, 0.5),
                ],
                22.0,
                false,
            ),
            3 => mute(
                &[(-30.0, 0.24), (2.0, 0.5), (14.0, 0.68), (22.0, 0.3)],
                22.0,
                false,
            ),
            4 => mute(
                &[
                    (-30.0, 0.24),
                    (2.0, 0.5),
                    (14.0, 0.68),
                    (20.0, 0.16),
                    (30.0, 0.24),
                ],
                30.0,
                true,
            ),
            5 => mute(&[(4.0, 0.96), (26.0, 0.90)], 26.0, false),
            6 => mute(&[], 0.0, true),
            7 => mute(&[(8.0, 1.05), (24.0, 0.62)], 24.0, false),
            8 => mute(
                &[(-32.0, 0.12), (-20.0, 0.32), (4.0, 0.42), (18.0, 0.22)],
                18.0,
                false,
            ),
            9 => mute(&[(-42.0, 0.16), (0.0, 0.86), (6.0, 0.86)], 6.0, false),
            _ => mute(
                &[
                    (-34.0, 0.20),
                    (6.0, 0.5),
                    (10.0, 0.28),
                    (18.0, 0.28),
                    (30.0, 0.52),
                ],
                30.0,
                false,
            ),
        }
    }

    fn inside(&self, painter: &Painter, lay: &Lay<'_>) {
        if self.is.is_empty() {
            return;
        }
        let (end, wide) = (lay.end(), lay.wide(1.0));
        let dim = theme::text_dim();
        let mut shape = Mesh::default();
        let fill = well().lerp_to_gamma(dim, 0.34);
        let mut round = Vec::new();
        for (n, (x, r)) in self.is.iter().enumerate() {
            let (at, r) = (end + vec2(*x, 0.0), vec2(0.0, r * wide));
            shape.colored_vertex(at - r, fill);
            shape.colored_vertex(at + r, fill);
            round.push(at - r);
            if n > 0 {
                let i = 2 * n as u32;
                shape.add_triangle(i - 2, i - 1, i);
                shape.add_triangle(i - 1, i, i + 1);
            }
        }
        let back = self.is.iter().rev();
        round.extend(back.map(|(x, r)| end + vec2(*x, r * wide)));
        painter.add(Shape::mesh(shape));
        painter.add(Shape::closed_line(round, Stroke::new(1.4, dim)));
    }

    /// The hand or the plunger, which is taken hold of. `open` is where it is
    /// now, and the ring is where it usually is.
    fn outside(
        &self,
        desk: &mut Desk<'_, '_>,
        ui: &Ui,
        painter: &Painter,
        lay: &Lay<'_>,
        open: f32,
    ) {
        if !self.hand {
            return;
        }
        const FAR: f32 = 34.0;
        let (end, wide) = (lay.end() + vec2(self.out + 3.0, 0.0), lay.wide(1.0));
        // It is swung away at the bottom, and stays near at the top.
        let half = if self.out > 0.0 { 0.45 } else { 0.86 } * wide;
        let plate = |open: f32| {
            let top = end + vec2(0.3 * FAR * open, -half);
            [top, end + vec2(FAR * open, half)]
        };
        let line = Stroke::new(5.0, accent().gamma_multiply(0.8));
        painter.line_segment(plate(open.clamp(0.0, 1.0)), line);
        let usual = 0.01 * desk.value(p::HAND);
        let id = desk.id_of("hand");
        let at = plate(usual)[1] + vec2(0.0, 9.0);
        let (resp, to) = desk.handle(ui, painter, "The hand over the bell", at, id);
        if let Some(to) = to {
            let open = 100.0 * (to.x - end.x) / FAR;
            desk.drag(ui, &resp, id, &[(p::HAND, open.clamp(0.0, 100.0))]);
        }
        resp.on_hover_text(format!(
            "The hand over the bell: {:.0} % open",
            100.0 * usual
        ));
    }
}

/// How hard it is blown, up and down, and how open the mouth is, to and fro.
fn mouth(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>) {
    const TALL: f32 = 0.95;
    const LONG: f32 = 0.30;
    let (open, hard) = (lay.v.get(p::OPENING), lay.v.get(p::BLOWS));
    let home = lay.on(0.0) + vec2(-26.0, 0.0);
    let at = home + vec2(LONG * (open - 50.0), -TALL * hard);
    let id = desk.id_of("mouth");
    let faint = Stroke::new(1.0, accent().gamma_multiply(0.45));
    painter.line_segment([at, pos2(at.x, home.y)], faint);
    let (resp, to) = desk.handle(ui, painter, "The mouth", at, id);
    if let Some(to) = to {
        let open = (50.0 + (to.x - home.x) / LONG).clamp(0.0, 100.0);
        let hard = ((home.y - to.y) / TALL).clamp(-50.0, 50.0);
        desk.drag(ui, &resp, id, &[(p::OPENING, open), (p::BLOWS, hard)]);
    }
    resp.on_hover_text(format!(
        "Up is blown harder ({hard:+.0} %), to the right the mouth is more open ({open:.0} %)"
    ));
}

/// From how high up the end lets out what is in the tube: under that most of it
/// goes back, which is what holds the note.
fn end(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>, whole: Rect) {
    let info = desk.info(p::CUTOFF);
    let hz = lay.v.get(p::CUTOFF);
    let (top, bottom) = (whole.min.y + 24.0, whole.max.y - 30.0);
    let travel = info.travel(hz);
    let at = pos2(whole.max.x - 16.0, bottom + (top - bottom) * travel);
    let faint = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.4));
    painter.vline(at.x, top..=bottom, faint);
    let id = desk.id_of("end");
    let (resp, to) = desk.handle(ui, painter, "What the end lets out", at, id);
    if let Some(to) = to {
        let hz = info.at((bottom - to.y) / (bottom - top));
        desk.drag(ui, &resp, id, &[(p::CUTOFF, hz)]);
    }
    let says = crate::faces::desk::hz(hz);
    let over = pos2(whole.max.x - 8.0, whole.min.y + 6.0);
    let text = format!("lets out over {says}");
    small(painter, over, Align2::RIGHT_TOP, &text, theme::text_dim());
    resp.on_hover_text(format!(
        "Over {says} the sound leaves the tube, and under it most goes back: \
         higher is brighter in the tube and thinner outside it"
    ));
}

/// In the corner: what sounds, or what would if it were pressed here.
fn said(
    painter: &Painter,
    rect: Rect,
    v: &Values,
    on: Option<&Blowing>,
    under: Option<(f32, u32, f32)>,
) {
    let (pitch, partial, shorter, colour) = match (on, under) {
        (Some(s), _) => (s.pitch, s.partial, short(v, s), theme::text()),
        (None, Some((pitch, partial, up))) => (pitch, partial, up, theme::text_dim()),
        _ => return,
    };
    let name = applause_edit::ops::notes::pitch_name(pitch.round().clamp(0.0, 127.0) as u8);
    let mut text = format!("{name}, {}", nth(partial));
    let lower = (v.get(p::SPAN) - shorter).round().max(0.0) as u32;
    match v.get(p::MOVES) as u32 {
        2 if v.get(p::SPAN) > 0.0 => {
            let down = valves(lower);
            let down = (1..=4).filter(|k| down[k - 1]).map(|k| k.to_string());
            let down: Vec<String> = down.collect();
            text += &match down.is_empty() {
                true => ", no valves".into(),
                false => format!(", valves {}", down.join(" ")),
            };
        }
        3 if v.get(p::SPAN) < 12.5 => text += &format!(", position {}", lower + 1),
        _ => {}
    }
    let at = rect.left_top() + vec2(8.0, 6.0);
    small(painter, at, Align2::LEFT_TOP, &text, colour);
}

/// Which partial, in words.
fn nth(k: u32) -> String {
    match k {
        1 => "the lowest the tube has".into(),
        2 => "2nd partial".into(),
        3 => "3rd partial".into(),
        k => format!("{k}th partial"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_air_is_still_at_an_open_end_and_swings_most_at_a_shut_one() {
        for partial in [1.0, 3.0, 5.0] {
            assert_eq!(amplitude(Bore::Closed, partial, 0.0), 1.0);
            assert!(amplitude(Bore::Closed, partial, 1.0).abs() < 1e-5);
        }
        for partial in [1.0, 2.0, 7.0] {
            for x in [0.0, 1.0] {
                assert!(amplitude(Bore::Open, partial, x).abs() < 1e-5);
            }
            assert!(amplitude(Bore::Flared, partial, 1.0).abs() < 1e-5);
            assert!(amplitude(Bore::Cone, partial, 1.0).abs() < 1e-5);
            assert!(amplitude(Bore::Cone, partial, 0.0) > 0.99);
        }
    }

    #[test]
    fn the_same_valves_are_down_for_a_note_whatever_key_it_is_played_from() {
        let mut v = Values::default();
        v.set(p::TUBE, 40.0);
        v.set(p::SPAN, 6.0);
        let s = Blowing {
            pitch: 62.0,
            partial: 3,
            tube: 43.0,
            ..Default::default()
        };
        for over in [0.0, 2.0, -12.0] {
            v.set(p::TRANSPOSE, over);
            assert_eq!(short(&v, &s), 3.0);
        }
        assert_eq!(valves(3), [true, true, false, false]);
    }

    #[test]
    fn valves_come_to_as_many_semitones_as_they_are_for() {
        for lower in 0..=11 {
            let each = [2, 1, 3, 5];
            let down = valves(lower).into_iter().zip(each);
            let sum: u32 = down.filter(|d| d.0).map(|d| d.1).sum();
            assert_eq!(sum, lower);
        }
    }
}
