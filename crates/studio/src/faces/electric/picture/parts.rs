//! **What is round what swings**: what holds it, what strikes it, what stops it,
//! and the pickup in front of it or over it.

use applause_session::keys::electric::make::{along, bent, APART};
use applause_session::keys::electric::params::param as p;
use applause_session::keys::electric::pickup::Kind;
use egui::epaint::Mesh;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind,
};

use super::{Inks, Lay, Moving, FURTHEST, MM, PIECES};
use crate::faces::controls::small;
use crate::faces::electric::accent;
use crate::faces::{plot, well};
use crate::theme;
use crate::visualiser::plot::ribbon;

/// The tone bar, which swings with the tine, and what holds the two together.
pub fn bar(painter: &Painter, lay: &Lay<'_>, moving: &Moving) {
    let inks = &lay.inks;
    let height = lay.axis - 36.0;
    let far = (moving.swing * MM).min(FURTHEST) * 0.12 * lay.v.part(p::BAR);
    let long = |part: f32| lay.root - 12.0 + part * (lay.tip - lay.root + 4.0);
    let mut mesh = Mesh::default();
    let sides = (0..=PIECES).map(|k| {
        let part = k as f32 / PIECES as f32;
        let y = height + far * moving.now().0 * bent(0, f64::from(part)) as f32;
        // Twisted, so that it is seen from its side here and from above there.
        let thick = 3.0 + 5.5 * ((part - 0.1) / 0.14).clamp(0.0, 1.0);
        (long(part), y - 0.5 * thick, y + 0.5 * thick)
    });
    ribbon(&mut mesh, sides, inks.dull);
    painter.add(Shape::mesh(mesh));
    for part in [0.2, 0.62] {
        let x = long(part);
        for k in 0..5 {
            let y = height - 8.0 - 2.6 * k as f32;
            painter.hline(x - 4.5..=x + 4.5, y, Stroke::new(1.2, inks.faint));
        }
        painter.vline(x, height - 22.0..=height, Stroke::new(1.5, inks.dull));
    }
    let block = Rect::from_min_max(
        pos2(lay.root - 26.0, height - 9.0),
        pos2(lay.root, lay.axis + 9.0),
    );
    painter.rect(
        block,
        CornerRadius::same(2),
        inks.dull,
        Stroke::new(1.0, inks.metal),
        StrokeKind::Inside,
    );
    painter.hline(
        block.min.x + 4.0..=block.max.x - 4.0,
        lay.axis - 17.0,
        Stroke::new(1.0, inks.faint),
    );
}

/// The end of the magnet in front of a tine: how far to the side of it, and how
/// far off.
pub fn magnet(lay: &Lay<'_>) -> Pos2 {
    pos2(
        lay.tip + MM * lay.v.get(p::DISTANCE),
        lay.axis + MM * lay.field.aside,
    )
}

/// The pickup in front of a tine: a magnet that comes to a point, a coil round
/// it, and how far out it reaches.
pub fn coil(painter: &Painter, lay: &Lay<'_>) {
    let inks = &lay.inks;
    let at = magnet(lay);
    for (k, part) in [(1.0, 0.5), (2.0, 0.34), (3.0, 0.22), (4.0, 0.12)] {
        let radius = MM * lay.field.wide * 0.5 * k;
        let points = (0..=16).map(|n| {
            let turn = (n as f32 / 16.0 - 0.5) * 2.2;
            at + radius * vec2(-turn.cos(), turn.sin())
        });
        let line = Stroke::new(1.0, accent().gamma_multiply(part));
        plot::line(painter, points.collect(), line);
    }
    let rod = |x: f32, tall: f32| [at + vec2(x, -tall), at + vec2(x, tall)];
    let ([a, b], [c, d]) = (rod(0.0, 3.0), rod(15.0, 9.0));
    painter.add(Shape::convex_polygon(
        vec![a, c, d, b],
        inks.metal,
        Stroke::NONE,
    ));
    let body = Rect::from_min_max(at + vec2(15.0, -9.0), at + vec2(76.0, 9.0));
    painter.rect_filled(body, CornerRadius::same(1), inks.metal);
    let wound = Rect::from_min_max(at + vec2(24.0, -27.0), at + vec2(62.0, 27.0));
    wire(painter, wound, inks);
}

/// Wire, wound.
fn wire(painter: &Painter, rect: Rect, inks: &Inks) {
    let copper = well().lerp_to_gamma(Color32::from_rgb(0xc8, 0x7a, 0x3a), 0.55);
    painter.rect_filled(rect, CornerRadius::same(2), copper);
    let mut y = rect.min.y + 3.0;
    while y < rect.max.y - 1.0 {
        let line = Stroke::new(1.0, well().gamma_multiply(0.35));
        painter.hline(rect.min.x + 1.0..=rect.max.x - 1.0, y, line);
        y += 3.0;
    }
    for x in [rect.min.x, rect.max.x] {
        let side = Rect::from_center_size(pos2(x, rect.center().y), vec2(3.0, rect.height() + 5.0));
        painter.rect_filled(side, CornerRadius::same(1), inks.dull);
    }
}

/// The plate a reed swings in a slot of, and what holds the reed.
pub fn slot(painter: &Painter, lay: &Lay<'_>) {
    let inks = &lay.inks;
    let (over, under) = jaws(lay);
    let fades = [(0.0, 0.4), (4.0, 0.22), (9.0, 0.1)];
    for (y, away) in [(over, 1.0), (under, -1.0)] {
        for (by, part) in fades {
            let x = lay.tip - 46.0..=lay.tip + 8.0;
            let line = Stroke::new(1.5, accent().gamma_multiply(part));
            painter.hline(x, y + away * by, line);
        }
    }
    let plate = |from: f32, to: f32| {
        let rect = Rect::from_min_max(pos2(lay.tip - 50.0, from), pos2(lay.tip + 12.0, to));
        painter.rect(
            rect,
            CornerRadius::same(2),
            inks.dull,
            Stroke::new(1.0, inks.metal),
            StrokeKind::Inside,
        );
    };
    plate(over - 15.0, over);
    plate(under, under + 15.0);
    // The two are one plate, behind.
    let spine = Rect::from_min_max(
        pos2(lay.tip + 12.0, over - 15.0),
        pos2(lay.tip + 22.0, under + 15.0),
    );
    painter.rect_filled(spine, CornerRadius::same(2), inks.faint);
    let rail = Rect::from_min_max(
        pos2(lay.root - 34.0, lay.axis + 2.0),
        pos2(lay.root - 2.0, lay.axis + 26.0),
    );
    painter.rect_filled(rail, CornerRadius::same(2), inks.dull);
    let held = Rect::from_min_max(
        pos2(lay.root - 32.0, lay.axis - 3.0),
        pos2(lay.root + 1.0, lay.axis + 2.0),
    );
    painter.rect_filled(held, CornerRadius::same(1), inks.metal);
    let head = Rect::from_center_size(pos2(lay.root - 17.0, lay.axis - 7.0), vec2(14.0, 8.0));
    painter.rect_filled(head, CornerRadius::same(2), inks.metal);
}

/// How high the two edges of the slot are.
pub fn jaws(lay: &Lay<'_>) -> (f32, f32) {
    let middle = lay.axis + MM * lay.field.aside;
    let wide = MM * lay.field.wide;
    (middle - wide, middle + wide)
}

/// What a string goes over: the yarn it is damped with, the anvil it is pressed
/// on, and the bridge.
pub fn frame(painter: &Painter, lay: &Lay<'_>) {
    let inks = &lay.inks;
    let line = Stroke::new(2.0, inks.metal);
    let left = lay.root - 66.0;
    painter.line_segment([pos2(left, lay.axis), pos2(lay.root, lay.axis)], line);
    painter.line_segment(
        [
            pos2(lay.tip, lay.axis),
            pos2(lay.tip + 26.0, lay.axis + 5.0),
        ],
        line,
    );
    let mut yarn = pos2(left + 6.0, lay.axis);
    for k in 0..7 {
        let out = if k % 2 == 0 { -4.0 } else { 4.0 };
        painter.circle_filled(yarn + vec2(0.0, out * 0.3), 5.0, inks.felt);
        yarn.x += 6.0;
    }
    let anvil = |x: f32, half: f32, tall: f32, colour: Color32| {
        let (a, b) = (
            pos2(x - half, lay.axis + tall),
            pos2(x + half, lay.axis + tall),
        );
        let top = pos2(x, lay.axis + 1.0);
        painter.add(Shape::convex_polygon(vec![top, b, a], colour, Stroke::NONE));
    };
    anvil(lay.tip, 9.0, 22.0, inks.dull);
    let block = Rect::from_min_size(pos2(lay.root - 8.0, lay.axis + 2.0), vec2(16.0, 14.0));
    painter.rect_filled(block, CornerRadius::same(2), inks.dull);
}

/// Where a string's pickup is, and the other where there is one.
pub fn over_the_string(lay: &Lay<'_>) -> (Pos2, Option<Pos2>) {
    let first = along(lay.v.part(p::POSITION));
    let high = lay.axis - MM * lay.v.get(p::DISTANCE) * 0.9 - 3.0;
    let at = |part: f64| pos2(lay.x(part as f32), high);
    let two = lay.v.pick(p::PICKUPS) > 0;
    (at(first), two.then(|| at(first + APART)))
}

pub fn pickups(painter: &Painter, lay: &Lay<'_>) {
    let (first, second) = over_the_string(lay);
    let inks = &lay.inks;
    for at in [Some(first), second].into_iter().flatten() {
        for (k, part) in [(1.0, 0.4), (1.7, 0.22), (2.5, 0.1)] {
            let points = (0..=12).map(|n| {
                let turn = (n as f32 / 12.0 - 0.5) * 2.4;
                at + 11.0 * k * vec2(turn.sin(), turn.cos())
            });
            let line = Stroke::new(1.0, accent().gamma_multiply(part));
            plot::line(painter, points.collect(), line);
        }
        let blade = Rect::from_min_max(at + vec2(-3.0, -26.0), at + vec2(3.0, 0.0));
        painter.rect_filled(blade, CornerRadius::same(1), inks.metal);
        let wound = Rect::from_min_max(at + vec2(-17.0, -24.0), at + vec2(17.0, -6.0));
        wire(painter, wound, inks);
    }
    if lay.v.pick(p::PICKUPS) == 2 {
        if let Some(at) = second {
            let above = at + vec2(0.0, -29.0);
            small(
                painter,
                above,
                Align2::CENTER_BOTTOM,
                "against",
                theme::text_dim(),
            );
        }
    }
}

pub fn damper(painter: &Painter, lay: &Lay<'_>, moving: &Moving) {
    let down = if moving.free { 9.0 } else { 0.0 };
    let x = match lay.kind {
        Kind::Tine => lay.x(0.66),
        Kind::Reed => lay.x(0.62),
        // A string has its yarn.
        Kind::String => return,
    };
    let top = lay.axis + 2.0 + down;
    let pad = Rect::from_min_size(pos2(x - 13.0, top), vec2(26.0, 9.0));
    painter.rect_filled(pad, CornerRadius::same(2), lay.inks.felt);
    let arm = [pos2(x, top + 9.0), pos2(x - 46.0, top + 34.0)];
    painter.line_segment(arm, Stroke::new(3.0, lay.inks.faint));
}

/// How far under the hammer rests, in points.
const UNDER: f32 = 38.0;

/// Where its tip is.
pub fn tip(lay: &Lay<'_>, off: f32) -> Pos2 {
    pos2(lay.strikes(), lay.axis + 2.0 + UNDER * off)
}

pub fn hammer(painter: &Painter, lay: &Lay<'_>, moving: &Moving) {
    let inks = &lay.inks;
    let hard = lay.v.part(p::HARDNESS);
    let soft = inks.felt.lerp_to_gamma(inks.metal, hard);
    if lay.kind == Kind::String {
        // It is under the key, comes from above, and stays while the key is
        // down.
        let off = if moving.free {
            0.0
        } else {
            30.0 * moving.off()
        };
        let end = pos2(lay.root, lay.axis - 1.0 - off);
        let tip = Rect::from_min_max(end + vec2(-6.0, -13.0), end + vec2(6.0, 0.0));
        painter.rect_filled(tip, CornerRadius::same(3), soft);
        let stem = Rect::from_min_max(end + vec2(-4.0, -28.0), end + vec2(4.0, -13.0));
        painter.rect_filled(stem, CornerRadius::same(1), inks.dull);
        let key = Rect::from_min_max(end + vec2(-72.0, -38.0), end + vec2(7.0, -28.0));
        painter.rect_filled(key, CornerRadius::same(2), inks.wood);
        return;
    }
    let end = tip(lay, moving.off());
    let half = 10.0;
    let head = Rect::from_min_max(end + vec2(-half, 9.0), end + vec2(half, 27.0));
    let hinge = pos2(lay.root - 40.0, lay.axis + 74.0);
    painter.line_segment([head.center(), hinge], Stroke::new(5.0, inks.wood));
    painter.rect_filled(head, CornerRadius::same(2), inks.wood);
    // Softer is rounder.
    let round = (7.0 - 5.0 * hard) as u8;
    let felt = Rect::from_min_max(end + vec2(-half, 0.0), end + vec2(half, 10.0));
    painter.rect_filled(
        felt,
        CornerRadius {
            nw: round,
            ne: round,
            sw: 0,
            se: 0,
        },
        soft,
    );
}
