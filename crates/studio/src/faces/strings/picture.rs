//! **The strings**, as they lie: with a neck, from the nut at the left to the
//! bridge at the right and the lowest at the bottom, as in a tablature; without
//! one, a string over every key.
//!
//! What sounds is seen to swing, as far as it is loud, between where it is
//! stopped and the bridge, and slowly enough to be followed: plucked, the corner
//! opens into a belly as the highs die; bowed, one corner runs round, which is
//! what Helmholtz saw through his microscope in 1863 and what the sound is
//! worked out as. A string that only rings along swings as well.
//!
//! The line across them is where they are played, and is taken hold of at its
//! ring; so are the pickups, where there are any. A string that is pressed
//! sounds.

use applause_session::strings::params::{param as p, Hands, Neck, Values, NECK_STRINGS};
use applause_session::strings::ways::Tool;
use applause_session::strings::Told;
use applause_session::Audition;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui,
};

use super::{accent, WIDTH};
use crate::clicks::Twice as _;
use crate::faces::controls::small;
use crate::faces::desk::Desk;
use crate::faces::plot;
use crate::faces::signal::Live;
use crate::faces::well;
use crate::intent::Intent;
use crate::{a11y, theme};

const HEIGHT: f32 = 214.0;
/// Pieces a swinging string is drawn in.
const PIECES: usize = 36;
/// The most strings of any kind that are followed, of however many players.
const MOST: usize = 64;
/// How many are seen to swing on one string, the loudest.
const BLUR: usize = 4;

/// One string that sounds.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Sounding {
    /// Which, as [`Told::String`] has it.
    pub number: usize,
    pub open: f32,
    pub pitch: f32,
    /// From 0, where it is not to be seen any more, to 1.
    pub loud: f32,
    pub place: f32,
    pub bow: f32,
    pub along: bool,
    /// Whose it is.
    pub who: usize,
}

impl Sounding {
    fn which(&self) -> [usize; 2] {
        [self.who, self.number]
    }
}

/// What moves between one frame and the next.
#[derive(Default)]
pub struct Moving {
    pub on: Vec<Sounding>,
    /// The way of playing the last key switch chose.
    pub way: Option<usize>,
    /// How often each string has gone round, by whose it is and its number.
    round: Vec<([usize; 2], f32)>,
    /// How far the bow has been drawn.
    bow: f32,
    at: f64,
}

impl Moving {
    /// Take in the last thing that was said: whose way it is, and then every
    /// string that sounds.
    pub fn follow(&mut self, live: &Live, now: f64) {
        let dt = ((now - self.at) as f32).clamp(0.0, 0.1);
        self.at = now;
        self.on.clear();
        let rows = live.told.back(MOST + 1);
        let mut last = [None; MOST + 1];
        let mut n = 0;
        for row in rows {
            match Told::read(row) {
                Some(Told::Way(way)) => {
                    self.way = way;
                    n = 0;
                }
                told @ Some(_) if n < last.len() => {
                    last[n] = told;
                    n += 1;
                }
                _ => {}
            }
        }
        for told in &last[..n] {
            let Some(Told::String {
                number,
                open,
                pitch,
                loud,
                place,
                bow,
                along,
                who,
            }) = *told
            else {
                continue;
            };
            let db = 20.0 * loud.max(1e-6).log10();
            self.on.push(Sounding {
                number,
                open,
                pitch,
                loud: ((db + 62.0) / 62.0).clamp(0.0, 1.0),
                place,
                bow,
                along,
                who,
            });
        }
        self.on.retain(|s| s.loud > 0.0);
        let on = &self.on;
        self.round.retain(|r| on.iter().any(|s| s.which() == r.0));
        for s in on {
            // Low strings swing slowly and high ones fast, so far as an eye can
            // tell: all of it is some hundred times too slow.
            let by = dt * (1.7 * ((s.pitch - 50.0) / 30.0).exp2()).clamp(0.8, 5.0);
            match self.round.iter_mut().find(|r| r.0 == s.which()) {
                Some(r) => r.1 = (r.1 + by).fract(),
                None => self.round.push((s.which(), 0.0)),
            }
        }
        let fastest = on
            .iter()
            .map(|s| s.bow)
            .fold(0.0f32, |a, b| if b.abs() > a.abs() { b } else { a });
        self.bow += 60.0 * dt * fastest;
    }

    fn round(&self, s: &Sounding) -> f32 {
        let found = self.round.iter().find(|r| r.0 == s.which());
        found.map_or(0.0, |r| r.1)
    }
}

/// Where everything is.
struct Lay<'v> {
    v: &'v Values,
    /// Along the strings and across them.
    rect: Rect,
    /// The open strings, with a neck, and which of the twelve each is.
    open: Vec<f32>,
    slots: Vec<u32>,
    drones: usize,
    extras: usize,
    keys: Option<(f32, f32)>,
}

impl<'v> Lay<'v> {
    fn new(v: &'v Values, whole: Rect) -> Self {
        let strings = v.strings();
        let keys = (v.hands() != Hands::Neck).then(|| {
            let (a, b) = (v.get(p::LOWEST), v.get(p::HIGHEST));
            (a.min(b), b.max(a + 1.0))
        });
        let rect = match keys {
            Some(_) => {
                Rect::from_min_max(whole.min + vec2(14.0, 14.0), whole.max - vec2(26.0, 16.0))
            }
            None => Rect::from_min_max(whole.min + vec2(34.0, 20.0), whole.max - vec2(34.0, 30.0)),
        };
        Self {
            v,
            rect,
            open: strings.open[..strings.n].to_vec(),
            slots: (0..NECK_STRINGS as u32)
                .filter(|n| v.get(p::STRING + n) > 0.0)
                .collect(),
            drones: strings.drones,
            extras: v.get(p::EXTRA) as usize,
            keys,
        }
    }

    /// How many lie side by side.
    fn across(&self) -> usize {
        self.open.len().max(1)
    }

    /// Between two of them.
    fn gap(&self) -> f32 {
        match self.keys {
            Some((a, b)) => self.rect.width() / (b - a),
            None => (self.rect.height() / self.across() as f32).min(34.0),
        }
    }

    /// The whole of string `number`: where its bridge end is and the way to the
    /// other, and how fat it is. None for one that is not to be seen.
    fn string(&self, number: usize, open: f32) -> Option<(Pos2, egui::Vec2, f32)> {
        let r = self.rect;
        let fat = (2.3 - (open - 36.0) / 30.0).clamp(0.7, 2.4);
        if number >= 128 {
            let n = number - 128;
            return match self.keys {
                // Over the short ones there is room.
                Some(_) => None,
                None => {
                    let y = r.min.y + (n as f32 + 0.5) / self.extras.max(1) as f32 * r.height();
                    Some((pos2(r.max.x - 6.0, y), vec2(-0.72 * r.width(), 0.0), 0.5))
                }
            };
        }
        match self.keys {
            Some((a, b)) => {
                if open < a - 0.5 || open > b + 0.5 {
                    return None;
                }
                let x = r.min.x + (open - a) / (b - a) * r.width();
                // Half as long an octave up would leave nothing of the highest.
                let long = r.height() * ((a - open) / 26.0).exp2();
                Some((pos2(x, r.max.y), vec2(0.0, -long), 0.7 * fat))
            }
            None => {
                let n = self.across() as f32;
                if number >= self.open.len() {
                    return None;
                }
                let middle = r.center().y + (n / 2.0 - 0.5 - number as f32) * self.gap();
                Some((pos2(r.max.x, middle), vec2(-r.width(), 0.0), fat))
            }
        }
    }

    /// Which string is nearest to `at`, and the note there.
    fn note(&self, at: Pos2) -> Option<u8> {
        if let Some((a, b)) = self.keys {
            let k = a + (at.x - self.rect.min.x) / self.rect.width() * (b - a);
            return Some(k.round().clamp(a, b) as u8);
        }
        let n = self.open.len();
        let number = (self.drones..n).min_by(|a, b| {
            let far = |k: usize| {
                self.string(k, 0.0)
                    .map_or(f32::MAX, |s| (s.0.y - at.y).abs())
            };
            far(*a).total_cmp(&far(*b))
        })?;
        let part = ((self.rect.max.x - at.x) / self.rect.width()).clamp(0.02, 1.0);
        let up = -12.0 * part.log2();
        let frets = self.v.get(p::FRETS);
        // Behind a fret, or just on it, a finger stops the string at it; by the
        // nut it is open, and past the last fret that is where it is plucked.
        let up = match self.v.neck() {
            Neck::Frets if up < 0.25 => 0.0,
            Neck::Frets => (up - 0.12).ceil(),
            _ => up.round(),
        };
        let up = if up > frets {
            0.0
        } else {
            up.max(self.v.get(p::CAPO))
        };
        Some((self.open[number] + up).clamp(0.0, 127.0) as u8)
    }
}

/// The strings, and everything that can be done to them with a mouse.
pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values, moving: &Moving) {
    let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH - 16.0, HEIGHT), Sense::click_and_drag());
    a11y::button(&resp, "The strings");
    if !moving.on.is_empty() {
        crate::calm::here(ui, rect);
        crate::pace::next(ui.ctx(), 60.0);
    }
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    let lay = Lay::new(v, rect);
    let down = resp.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down());
    let at = resp
        .interact_pointer_pos()
        .filter(|_| down || resp.clicked());
    if let Some(pitch) = at.and_then(|at| lay.note(at)) {
        desk.out.push(Intent::Audition(Audition {
            track: desk.track,
            pitch,
            velocity: 0.8,
            channel: 0,
        }));
    }
    match lay.keys {
        None => {
            neck(&painter, &lay);
            pegs(desk, ui, &painter, &lay);
        }
        Some(_) => frame(&painter, &lay),
    }
    still(&painter, &lay, moving);
    for (n, s) in moving.on.iter().enumerate() {
        // Where many play the same string more than a few are one blur.
        let over = moving.on.iter().enumerate().filter(|(m, o)| {
            o.number == s.number && (o.loud > s.loud || (o.loud == s.loud && *m < n))
        });
        if over.count() < BLUR {
            swing(&painter, &lay, s, moving.round(s));
        }
    }
    if lay.keys.is_none() {
        pickups(desk, ui, &painter, &lay, rect);
    }
    played(desk, ui, &painter, &lay, rect, moving);
    plot::rim(&painter, rect);
}

/// What is under the strings of a neck: the nut, the frets, the bridge, and
/// which note each string is.
fn neck(painter: &Painter, lay: &Lay<'_>) {
    let r = lay.rect;
    let half = 0.5 * lay.gap() * lay.across() as f32;
    let side = r.center().y - half..=r.center().y + half;
    let x = |up: f32| r.max.x - r.width() * (-up / 12.0).exp2();
    let faint = plot::rule();
    let frets = lay.v.get(p::FRETS) as u32;
    if lay.v.neck() == Neck::Frets {
        for fret in 1..=frets {
            painter.vline(x(fret as f32), side.clone(), faint);
            if matches!(fret % 12, 0 | 3 | 5 | 7 | 9) {
                let at = pos2(
                    0.5 * (x(fret as f32) + x(fret as f32 - 1.0)),
                    *side.end() + 6.0,
                );
                let dot = theme::text_dim().gamma_multiply(0.7);
                painter.circle_filled(at, if fret % 12 == 0 { 2.4 } else { 1.7 }, dot);
            }
        }
    } else {
        // Where a fretboard without frets ends, and its octave.
        for up in [12.0, frets as f32] {
            painter.vline(x(up), side.clone(), faint);
        }
    }
    let strong = Stroke::new(2.5, theme::text_dim().gamma_multiply(0.8));
    painter.vline(r.min.x, side.clone(), strong);
    painter.vline(r.max.x, side.clone(), strong);
    let capo = lay.v.get(p::CAPO);
    if capo > 0.0 {
        painter.vline(
            x(capo - 0.4),
            side.clone(),
            Stroke::new(5.0, theme::text_dim()),
        );
    }
    for (n, open) in lay.open.iter().enumerate() {
        if let Some((at, _, _)) = lay.string(n, *open) {
            let name = applause_edit::ops::notes::pitch_name(*open as u8);
            let colour = match n < lay.drones {
                true => theme::text_dim().gamma_multiply(0.6),
                false => theme::text_dim(),
            };
            small(
                painter,
                pos2(r.min.x - 8.0, at.y),
                Align2::RIGHT_CENTER,
                &name,
                colour,
            );
        }
    }
}

/// The pegs: the name of each string, at the nut, is taken hold of and pulled
/// up or down, and that string goes sharp or flat by a few cents. What is off
/// says by how much.
fn pegs(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>) {
    let high = lay.gap().clamp(10.0, 22.0);
    for (n, open) in lay.open.iter().enumerate() {
        let (Some((at, _, _)), Some(slot)) = (lay.string(n, *open), lay.slots.get(n)) else {
            continue;
        };
        let param = p::STRING_CENTS + slot;
        let cents = lay.v.get(param);
        let rect = Rect::from_min_max(
            pos2(lay.rect.min.x - 32.0, at.y - high / 2.0),
            pos2(lay.rect.min.x - 3.0, at.y + high / 2.0),
        );
        let id = desk.id_of(("peg", *slot));
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let name = applause_edit::ops::notes::pitch_name(*open as u8);
        a11y::slider(
            &resp,
            format!("String {} cents", slot + 1),
            f64::from(cents),
        );
        if resp.dragged() {
            let slow = if ui.input(|i| i.modifiers.shift) {
                0.1
            } else {
                0.5
            };
            let to = (cents - slow * resp.drag_delta().y).clamp(-50.0, 50.0);
            desk.drag(ui, &resp, id, &[(param, to)]);
        }
        if resp.twice() {
            desk.set(&[(param, 0.0)]);
        }
        if cents.abs() >= 0.05 {
            let said = format!("{cents:+.0}");
            let at = pos2(lay.rect.min.x + 5.0, at.y - 7.0);
            small(painter, at, Align2::LEFT_CENTER, &said, accent());
        }
        if resp.hovered() || resp.dragged() {
            painter.rect_stroke(
                rect,
                CornerRadius::same(3),
                Stroke::new(1.0, accent().gamma_multiply(0.7)),
                egui::StrokeKind::Inside,
            );
        }
        resp.on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text(format!(
                "String {} ({name}): {cents:+.1} cents. Drag up or down to tune it by itself, \
                 slower with Shift; double-click to put it back",
                slot + 1
            ));
    }
}

/// What the strings of a piano or a harp are stretched over.
fn frame(painter: &Painter, lay: &Lay<'_>) {
    let r = lay.rect;
    let strong = Stroke::new(2.5, theme::text_dim().gamma_multiply(0.8));
    painter.hline(r.min.x - 4.0..=r.max.x + 4.0, r.max.y, strong);
    let (a, b) = lay.keys.unwrap_or_default();
    let ends = (a as u8..=b as u8).filter_map(|k| {
        let (at, way, _) = lay.string(usize::from(k), k.into())?;
        Some(at + way)
    });
    plot::line(painter, ends.collect(), strong);
    for k in (a as u8..=b as u8).filter(|k| k % 12 == 0) {
        if let Some((at, _, _)) = lay.string(usize::from(k), k.into()) {
            let name = applause_edit::ops::notes::pitch_name(k);
            small(
                painter,
                at + vec2(0.0, 3.0),
                Align2::CENTER_TOP,
                &name,
                theme::text_dim(),
            );
        }
    }
}

/// Every string that is at rest.
fn still(painter: &Painter, lay: &Lay<'_>, moving: &Moving) {
    let colour = theme::text_dim().lerp_to_gamma(theme::text(), 0.35);
    let line = |number: usize, open: f32, quiet: f32| {
        let swings = moving.on.iter().any(|s| s.number == number);
        if let Some((at, way, fat)) = lay.string(number, open).filter(|_| !swings) {
            let stroke = Stroke::new(fat, colour.gamma_multiply(quiet));
            painter.line_segment([at, at + way], stroke);
        }
    };
    if let Some((a, b)) = lay.keys {
        (a as usize..=b as usize).for_each(|k| line(k, k as f32, 0.55));
        return;
    }
    (0..lay.extras).for_each(|n| line(128 + n, 60.0, 0.4));
    for (n, open) in lay.open.iter().enumerate() {
        line(n, *open, if n < lay.drones { 0.5 } else { 0.9 });
    }
}

/// How far aside a string is at `x` of the way from the bridge to where it is
/// stopped, `t` of the way round: from -1 to 1. And how far it ever is there.
fn aside(s: &Sounding, place: f32, t: f32, x: f32) -> (f32, f32) {
    if s.bow != 0.0 {
        // The corner runs out on one side and home on the other.
        let (at, side) = match t < 0.5 {
            true => (2.0 * t, 1.0),
            false => (2.0 - 2.0 * t, -1.0),
        };
        let top = 4.0 * at * (1.0 - at);
        let y = match x < at {
            true => x / at.max(1e-3),
            false => (1.0 - x) / (1.0 - at).max(1e-3),
        };
        return (side * s.bow.signum() * top * y, 4.0 * x * (1.0 - x));
    }
    use std::f32::consts::{PI, TAU};
    let (mut y, mut most) = (0.0, 0.0);
    let mut first = 1e-3f32;
    for n in 1..=5 {
        let k = n as f32;
        // What a pluck at a point gives each mode, less of the higher ones the
        // longer it has rung.
        let has = (PI * k * place).sin() / (k * k) * s.loud.powf(0.8 * (k - 1.0));
        let there = has * (PI * k * x).sin();
        y += there * (TAU * k * t).cos();
        most += there.abs();
        first = first.max(has.abs());
    }
    (y / (1.25 * first), most / (1.25 * first))
}

/// One that sounds: how far it goes, faintly, and where it is now.
fn swing(painter: &Painter, lay: &Lay<'_>, s: &Sounding, t: f32) {
    let Some((bridge, whole, fat)) = lay.string(s.number, s.open) else {
        return;
    };
    let colour = accent();
    let part = ((s.open - s.pitch) / 12.0).exp2().clamp(0.02, 1.0);
    let way = whole * part;
    let side = vec2(-whole.y, whole.x).normalized();
    let room = match lay.keys {
        Some(_) => (1.6 * lay.gap()).clamp(4.0, 12.0),
        None if s.number >= 128 => 3.0,
        None => (0.62 * lay.gap()).min(15.0),
    };
    let far = room * s.loud * s.loud;
    let place = (s.place / part).clamp(0.03, 0.5);
    let mut belly = Mesh::default();
    let faint = colour.gamma_multiply(0.12 + 0.16 * s.loud);
    let mut line = Vec::with_capacity(PIECES + 1);
    for k in 0..=PIECES {
        let x = k as f32 / PIECES as f32;
        let (y, most) = aside(s, place, t, x);
        let on = bridge + way * x;
        line.push(on + side * (y * far));
        let i = belly.vertices.len() as u32;
        belly.colored_vertex(on + side * (most * far), faint);
        belly.colored_vertex(on - side * (most * far), faint);
        if k > 0 {
            belly.add_triangle(i - 2, i - 1, i);
            belly.add_triangle(i - 1, i, i + 1);
        }
    }
    painter.add(Shape::mesh(belly));
    let lit = theme::text_dim().lerp_to_gamma(colour, 0.4 + 0.6 * s.loud);
    painter.add(Shape::line(line, Stroke::new(fat.max(1.0), lit)));
    if part < 0.995 {
        // The rest of it, behind the finger, is still.
        let dim = theme::text_dim().gamma_multiply(0.7);
        painter.line_segment([bridge + way, bridge + whole], Stroke::new(fat, dim));
        if !s.along && s.number < 128 {
            painter.circle(bridge + way, 4.5, colour, Stroke::new(1.0, well()));
        }
    }
}

/// `x` on the screen for a place on the strings, and back.
fn across(lay: &Lay<'_>, part: f32) -> f32 {
    lay.rect.max.x - 0.01 * part * lay.rect.width()
}

fn part_at(lay: &Lay<'_>, x: f32) -> f32 {
    100.0 * (lay.rect.max.x - x) / lay.rect.width()
}

/// The pickups, if it has any, which hear a string where they are.
fn pickups(desk: &mut Desk<'_, '_>, ui: &Ui, painter: &Painter, lay: &Lay<'_>, whole: Rect) {
    if lay.v.get(p::PICKUP) < 0.5 {
        return;
    }
    let mix = 0.01 * lay.v.get(p::PICKUP_MIX);
    let half = 0.5 * lay.gap() * lay.across() as f32 + 4.0;
    let middle = lay.rect.center().y;
    for (param, name, heard) in [
        (p::PICKUP_1, "Pickup 1", 1.0 - mix),
        (p::PICKUP_2, "Pickup 2", mix),
    ] {
        let x = across(lay, lay.v.get(param));
        let shape = Rect::from_center_size(pos2(x, middle), vec2(11.0, 2.0 * half));
        let colour = theme::text_dim().lerp_to_gamma(accent(), heard);
        painter.rect(
            shape,
            CornerRadius::same(3),
            colour.gamma_multiply(0.10 + 0.22 * heard),
            Stroke::new(1.0, colour.gamma_multiply(0.45 + 0.55 * heard)),
            egui::StrokeKind::Inside,
        );
        let id = desk.id_of(("pickup", param));
        let ring = pos2(x, whole.min.y + 10.0);
        let (resp, to) = desk.handle(ui, painter, name, ring, id);
        if let Some(to) = to {
            let to = part_at(lay, to.x).clamp(1.0, 50.0);
            desk.drag(ui, &resp, id, &[(param, to)]);
        }
        resp.on_hover_text(format!("{name}: {:.1} % from the bridge", lay.v.get(param)));
    }
}

/// Where they are played, and with what.
fn played(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    lay: &Lay<'_>,
    whole: Rect,
    moving: &Moving,
) {
    let place = lay.v.get(p::PLACE);
    let colour = accent();
    let tool = lay.v.tool();
    let line = Stroke::new(1.5, colour.gamma_multiply(0.75));
    let at = match lay.keys {
        None => {
            let half = 0.5 * lay.gap() * lay.across() as f32;
            let (x, y) = (across(lay, place), lay.rect.center().y);
            if tool == Tool::Bow {
                bow(painter, pos2(x, y), half + 6.0, moving.bow, colour);
            } else {
                painter.add(Shape::dashed_line(
                    &[pos2(x, y - half), pos2(x, whole.max.y - 16.0)],
                    line,
                    4.0,
                    3.0,
                ));
            }
            pos2(x, whole.max.y - 11.0)
        }
        Some((a, b)) => {
            let part = 0.01 * place;
            let on: Vec<Pos2> = (a as u8..=b as u8)
                .filter_map(|k| {
                    let (at, way, _) = lay.string(usize::from(k), k.into())?;
                    Some(at + way * part)
                })
                .collect();
            let first = on.first().copied().unwrap_or(lay.rect.left_bottom());
            painter.add(Shape::dashed_line(&on, line, 4.0, 3.0));
            first - vec2(4.0, 0.0)
        }
    };
    let id = desk.id_of("place");
    let (resp, to) = desk.handle(ui, painter, "Where it is played", at, id);
    if let Some(to) = to {
        let part = match lay.keys {
            None => part_at(lay, to.x),
            Some(_) => 100.0 * (lay.rect.max.y - to.y) / lay.rect.height(),
        };
        desk.drag(ui, &resp, id, &[(p::PLACE, part.clamp(0.5, 50.0))]);
    }
    let with = desk.info(p::TOOL).choice_at(lay.v.get(p::TOOL));
    let with = with.map_or("", |w| w.1.as_str());
    if lay.keys.is_none() {
        let beside = match at.x > whole.center().x + 250.0 {
            true => (at - vec2(11.0, 0.0), Align2::RIGHT_CENTER),
            false => (at + vec2(11.0, 0.0), Align2::LEFT_CENTER),
        };
        small(painter, beside.0, beside.1, with, theme::text_dim());
    }
    resp.on_hover_text(format!("{with}, {place:.1} % of the way from the bridge"));
}

/// A bow from above, its hair with marks on it that go by as it is drawn.
fn bow(painter: &Painter, at: Pos2, half: f32, drawn: f32, colour: Color32) {
    let hair = Rect::from_center_size(at, vec2(7.0, 2.0 * half));
    painter.rect_filled(hair, 2.0, colour.gamma_multiply(0.30));
    const APART: f32 = 13.0;
    let off = (drawn * 9.0).rem_euclid(APART);
    let mut y = hair.min.y + off;
    while y < hair.max.y {
        painter.hline(
            hair.x_range(),
            y,
            Stroke::new(1.0, colour.gamma_multiply(0.65)),
        );
        y += APART;
    }
    let stick = Stroke::new(2.0, colour.gamma_multiply(0.9));
    painter.vline(hair.max.x + 2.5, hair.y_range(), stick);
}
