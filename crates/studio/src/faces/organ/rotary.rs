//! **The rotary speaker, from above**: the horn over the drum, turning as they
//! do, in a cabinet with a microphone either side of the front, which is towards
//! you. A microphone is taken hold of and put somewhere else, and the other goes
//! where it would be in a mirror.

use applause_session::keys::knobs::Values;
use applause_session::keys::organ::params::param as p;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2,
};

use super::{accent, Now};
use crate::clicks::Twice as _;
use crate::faces::controls::small;
use crate::faces::desk::{Desk, Unit};
use crate::faces::{plot, well};
use crate::theme;

/// Half the cabinet, how big the drum is and how far out the horn's mouth.
const HALF: f32 = 47.0;
const DRUM: f32 = 38.0;
const HORN: f32 = 34.0;
/// How far from the axle a microphone is at its nearest and its farthest.
const NEAR: f32 = 62.0;
const FAR: f32 = 98.0;

/// Which way `turn` turns from the front is: the front is down, and round is
/// towards the right first.
fn way(turn: f32) -> Vec2 {
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    vec2(sin, cos)
}

pub fn show(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, v: &Values, now: &Now) {
    crate::calm::here(ui, rect);
    if now.sounds {
        crate::pace::next(ui.ctx(), 60.0);
    }
    let on = v.on(p::ROTARY);
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    let axle = pos2(rect.center().x, rect.min.y + 82.0);
    let metal =
        |part: f32| well().lerp_to_gamma(theme::text_dim(), if on { part } else { 0.4 * part });
    let cabinet = Rect::from_center_size(axle, Vec2::splat(2.0 * HALF));
    let wood = Color32::from_rgb(0x8a, 0x5a, 0x34);
    painter.rect(
        cabinet,
        CornerRadius::same(5),
        well().lerp_to_gamma(wood, if on { 0.3 } else { 0.12 }),
        Stroke::new(2.0, well().lerp_to_gamma(wood, if on { 0.8 } else { 0.3 })),
        StrokeKind::Inside,
    );
    if on {
        beam(&painter, axle, now);
    }
    drum(&painter, axle, now, &metal);
    horn(&painter, axle, now, &metal, on);
    microphones(desk, ui, &painter, axle, v, on);
    let said = match on {
        true => {
            let a_minute = now.speed.map(|s| 60.0 * s);
            format!("horn {:.0}, drum {:.0} a minute", a_minute[0], a_minute[1])
        }
        false => "straight out, with no rotary".into(),
    };
    let at = rect.min + vec2(9.0, 6.0);
    small(
        &painter,
        at,
        Align2::LEFT_TOP,
        "From above",
        theme::text_dim(),
    );
    let at = pos2(rect.center().x, rect.max.y - 34.0);
    if now.speed[0] > 0.0 || !on {
        small(
            &painter,
            at,
            Align2::CENTER_BOTTOM,
            &said,
            theme::text_dim(),
        );
    }
    plot::rim(&painter, rect);

    let row = Rect::from_min_max(
        rect.max - vec2(rect.width() - 9.0, 28.0),
        rect.max - vec2(8.0, 4.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(row), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.horizontal(|ui| {
            desk.switch(ui, p::ROTARY, "Rotary");
            desk.dim = !on;
            desk.pills(ui, p::SPEED, &["Stop", "Slow", "Fast"]);
            desk.dim = false;
        });
    });
}

/// What comes out of the horn, as far as it is loud.
fn beam(painter: &Painter, axle: Pos2, now: &Now) {
    if now.loud <= 0.0 {
        return;
    }
    let from = axle + HORN * way(now.at[0]);
    for (wide, part) in [(0.13, 0.16), (0.07, 0.2)] {
        let far = (26.0 + 52.0 * now.loud) * (1.0 - 1.2 * wide);
        let mut fan = vec![from];
        for k in -4..=4 {
            fan.push(from + far * way(now.at[0] + wide * k as f32 / 4.0));
        }
        let light = accent().gamma_multiply(part * now.loud);
        painter.add(Shape::convex_polygon(fan, light, Stroke::NONE));
    }
}

/// The drum, with the scoop that throws the lows out of its side.
fn drum(painter: &Painter, axle: Pos2, now: &Now, metal: &dyn Fn(f32) -> Color32) {
    painter.circle(axle, DRUM, metal(0.22), Stroke::new(1.5, metal(0.55)));
    let at = now.at[1];
    let mut scoop = Vec::new();
    for k in 0..=10 {
        scoop.push(axle + (DRUM - 1.0) * way(at + 0.16 * (k as f32 / 5.0 - 1.0)));
    }
    scoop.push(axle + 10.0 * way(at + 0.12));
    scoop.push(axle + 10.0 * way(at - 0.12));
    painter.add(Shape::convex_polygon(scoop, metal(0.42), Stroke::NONE));
}

/// The horn: two of them, of which one is only there to balance the other. As
/// fast as it can go it is seen where it was as well.
fn horn(painter: &Painter, axle: Pos2, now: &Now, metal: &dyn Fn(f32) -> Color32, on: bool) {
    let back = now.speed[0] * 0.016;
    let blurs = if back > 0.03 && now.sounds { 3 } else { 0 };
    for k in (0..=blurs).rev() {
        let at = now.at[0] - back * 0.33 * k as f32;
        let much = if k == 0 { 1.0 } else { 0.28 / k as f32 };
        let bell = |turn: f32, colour: Color32| {
            let (out, side) = (way(turn), way(turn + 0.25));
            let along = [(4.0, 3.0), (20.0, 4.5), (29.0, 8.0), (HORN, 13.0)];
            let left = along.iter().map(|(r, w)| axle + *r * out + *w * side);
            let right = along.iter().rev().map(|(r, w)| axle + *r * out - *w * side);
            // Two halves, because the whole of it is not convex.
            let points: Vec<Pos2> = left.chain(right).collect();
            for n in 0..3 {
                let quad = vec![points[n], points[n + 1], points[6 - n], points[7 - n]];
                let colour = colour.gamma_multiply(much);
                painter.add(Shape::convex_polygon(quad, colour, Stroke::NONE));
            }
        };
        bell(at + 0.5, metal(0.5));
        let lit = match on {
            true => metal(0.8).lerp_to_gamma(accent(), 0.25 + 0.6 * now.loud),
            false => metal(0.8),
        };
        bell(at, lit);
    }
    painter.circle(axle, 5.5, metal(0.9), Stroke::new(1.0, well()));
}

/// Where the two of them are, and what moves them.
fn microphones(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    painter: &Painter,
    axle: Pos2,
    v: &Values,
    on: bool,
) {
    let (angle, metres) = (v.get(p::ANGLE), v.get(p::DISTANCE));
    let info = desk.info(p::DISTANCE);
    let far = NEAR + (FAR - NEAR) * info.travel(metres);
    let line = Stroke::new(
        1.0,
        theme::text_dim().gamma_multiply(if on { 0.35 } else { 0.15 }),
    );
    let turn = angle / 360.0;
    let round = (0..=24).map(|k| axle + far * way(turn * (k as f32 / 12.0 - 1.0)));
    painter.add(Shape::line(round.collect(), line));
    for (side, name) in [(-1.0, "The left microphone"), (1.0, "The right microphone")] {
        let at = axle + far * way(side * turn);
        painter.line_segment([axle + HALF * way(side * turn), at], line);
        let letter = if side < 0.0 { "L" } else { "R" };
        let beside = at + 12.0 * way(side * turn);
        small(
            painter,
            beside,
            Align2::CENTER_CENTER,
            letter,
            theme::text_dim(),
        );
        if !on {
            painter.circle_stroke(at, 4.0, line);
            continue;
        }
        let id = desk.id_of(name);
        let (resp, to) = desk.handle(ui, painter, name, at, id);
        if let Some(to) = to {
            let off = to - axle;
            let turn = (side * off.x).max(0.0).atan2(off.y).to_degrees();
            let travel = ((off.length() - NEAR) / (FAR - NEAR)).clamp(0.0, 1.0);
            let moved = [
                (p::ANGLE, turn.clamp(0.0, 180.0)),
                (p::DISTANCE, info.at(travel)),
            ];
            desk.drag(ui, &resp, id, &moved);
        }
        if resp.twice() {
            let rest = [p::ANGLE, p::DISTANCE].map(|id| (id, desk.info(id).default));
            desk.set(&rest);
            crate::intent::end_drag(ui, id);
        }
        desk.menu(&resp, p::ANGLE, Unit::Degrees);
        resp.on_hover_text(format!(
            "Each microphone is {angle:.0}° to its side of the front and {metres:.2} m away: \
             further apart is wider, and nearer is stronger"
        ));
    }
}
