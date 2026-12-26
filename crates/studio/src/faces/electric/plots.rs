//! **What the page beside the piano is about**: what the pickup makes of what
//! swings in front of it, or what the preamp and the tremolo make of that.

use applause_session::keys::electric::chain::{lean, Trembles};
use applause_session::keys::electric::params::param as p;
use applause_session::keys::electric::pickup::{flux, Field, Kind};
use applause_session::keys::knobs::Values;
use egui::{pos2, vec2, Align2, Painter, Pos2, Rect, Stroke, Ui};

use super::picture::Moving;
use super::{accent, kind};
use crate::clicks::Twice as _;
use crate::faces::controls::small;
use crate::faces::desk::{Desk, Unit};
use crate::faces::plot::{self, Levels, Pitches};
use crate::theme;

const GAP: f32 = 6.0;
/// How far a tine swings that is struck about as hard as people do, in mm: what
/// is drawn when nothing swings.
const USUAL: f32 = 0.4;

/// One over the other.
fn halves(rect: Rect, upper: f32) -> (Rect, Rect) {
    let y = rect.min.y + upper * rect.height();
    (
        rect.with_max_y(y - 0.5 * GAP),
        rect.with_min_y(y + 0.5 * GAP),
    )
}

fn titled(painter: &Painter, rect: Rect, title: &str) {
    let at = rect.min + vec2(8.0, 6.0);
    small(painter, at, Align2::LEFT_TOP, title, theme::text_dim());
}

/// The curve what swings is read off, where on it that is, and one turn of what
/// comes out.
pub fn pickup(ui: &Ui, rect: Rect, v: &Values, moving: &Moving) {
    crate::calm::here(ui, rect);
    let (above, below) = halves(rect, 0.56);
    let kind = kind(v);
    let field = Field::new(kind, v.part(p::POSITION), v.get(p::DISTANCE));
    let sounds = moving.swing > 1e-3;
    let far = if sounds { moving.swing } else { USUAL };
    let much = if sounds { 1.0 } else { 0.45 };

    let painter = ui.painter().with_clip_rect(above);
    plot::sink(&painter, above);
    // So much either side of the middle of the pickup, in mm.
    let span = (2.4 * field.wide).max(field.aside + 1.15 * far).max(1.2);
    let inner = above.shrink2(vec2(8.0, 0.0));
    let x = |mm: f32| inner.center().x + mm / span * 0.5 * inner.width();
    let top = above.min.y + 26.0;
    let floor = above.max.y - 16.0;
    // From where it swings to where the pickup counts from.
    let at = |mm: f32| flux(kind, mm - field.aside, &field);
    const POINTS: usize = 140;
    let place = |k: usize| span * (2.0 * k as f32 / POINTS as f32 - 1.0);
    let all = (0..=POINTS).map(|k| at(place(k)));
    let (least, most) = all.fold((f32::MAX, 0.0f32), |(a, b), y| (a.min(y), b.max(y)));
    let y = |f: f32| floor - (f - least) / (most - least).max(1e-6) * (floor - top);
    for (mm, line) in [(0.0, 1.0), (-1.0, 0.5), (1.0, 0.5), (2.0, 0.5), (-2.0, 0.5)] {
        if f32::abs(mm) < span {
            let line = Stroke::new(1.0, theme::grid().gamma_multiply(line));
            painter.vline(x(mm), above.y_range(), line);
        }
    }
    let curve: Vec<Pos2> = (0..=POINTS)
        .map(|k| pos2(x(place(k)), y(at(place(k)))))
        .collect();
    let dim = Stroke::new(1.5, theme::text_dim().gamma_multiply(0.8));
    plot::fine_line(&painter, curve, dim);
    let part = |k: usize| field.aside + far * (2.0 * k as f32 / 60.0 - 1.0);
    let swung: Vec<Pos2> = (0..=60).map(|k| pos2(x(part(k)), y(at(part(k))))).collect();
    let lit = accent().gamma_multiply(much);
    plot::area(&painter, &swung, floor, lit.gamma_multiply(0.25));
    plot::line(&painter, swung, Stroke::new(2.5, lit));
    painter.circle_filled(pos2(x(field.aside), y(at(field.aside))), 3.5, theme::text());
    titled(&painter, above, "What the pickup hears of it");
    let under = pos2(x(0.0), above.max.y - 2.0);
    let middle = match kind {
        Kind::Tine => "in front",
        Kind::Reed => "the middle of the slot",
        Kind::String => "under it",
    };
    small(
        &painter,
        under,
        Align2::CENTER_BOTTOM,
        middle,
        theme::text_dim(),
    );
    plot::rim(&painter, above);

    let painter = ui.painter().with_clip_rect(below);
    plot::sink(&painter, below);
    let wave = turned(kind, &field, far);
    let high = wave.iter().fold(1e-6f32, |a, b| a.max(b.abs()));
    let middle = below.center().y + 6.0;
    painter.hline(below.x_range(), middle, plot::rule());
    let tall = 0.5 * below.height() - 14.0;
    let long = below.width() - 16.0;
    let count = wave.len() as f32 - 1.0;
    let points = wave.iter().enumerate().map(|(k, w)| {
        let x = below.min.x + 8.0 + k as f32 / count * long;
        pos2(x, middle - w / high * tall)
    });
    plot::fine_line(&painter, points.collect(), Stroke::new(1.8, lit));
    titled(&painter, below, "Two turns of what comes out");
    plot::rim(&painter, below);
}

/// Two turns of what a pickup makes of a swing of `far` mm: how fast what goes
/// through a coil changes, or what is on a plate without what leaks away.
fn turned(kind: Kind, field: &Field, far: f32) -> Vec<f32> {
    const TURN: usize = 120;
    let at = |k: usize| {
        let turn = k as f32 / TURN as f32 * std::f32::consts::TAU;
        flux(kind, far * turn.sin(), field)
    };
    let all = 0..=2 * TURN;
    if kind == Kind::Reed {
        let mean = (0..TURN).map(at).sum::<f32>() / TURN as f32;
        return all.map(|k| at(k) - mean).collect();
    }
    all.map(|k| at(k + 1) - at(k)).collect()
}

/// How the preamp leans, and what the tremolo does.
pub fn through(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, v: &Values, moving: &Moving) {
    let (above, below) = halves(rect, 0.6);
    crate::calm::here(ui, rect);
    tone(desk, ui, above, v);
    trembles(ui, below, v, moving);
}

fn tone(desk: &mut Desk<'_, '_>, ui: &Ui, rect: Rect, v: &Values) {
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    let across = Pitches { rect };
    let levels = Levels::either(rect.shrink2(vec2(0.0, 6.0)), 18.0);
    for hz in [100.0, 1_000.0, 10_000.0] {
        painter.vline(across.x(hz), rect.y_range(), plot::rule());
    }
    levels.grid(&painter, 12.0);
    let points = (0..=100).map(|k| {
        let x = rect.min.x + k as f32 / 100.0 * rect.width();
        pos2(x, levels.y(lean(v, across.hz(x))))
    });
    let points: Vec<Pos2> = points.collect();
    let middle = levels.y(0.0);
    plot::area(&painter, &points, middle, accent().gamma_multiply(0.2));
    plot::fine_line(&painter, points, Stroke::new(2.0, accent()));
    titled(&painter, rect, "The preamp's tone");
    for (hz, name) in [(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")] {
        let at = pos2(across.x(hz), rect.max.y - 2.0);
        small(&painter, at, Align2::CENTER_BOTTOM, name, theme::text_dim());
    }
    plot::rim(&painter, rect);
    for (param, hz, name) in [
        (p::BASS, 48.0, "The preamp's bass"),
        (p::TREBLE, 7_000.0, "The preamp's treble"),
    ] {
        let db = v.get(param);
        let at = pos2(across.x(hz), levels.y(db));
        let id = desk.id_of(name);
        let (resp, to) = desk.handle(ui, &painter, name, at, id);
        if let Some(to) = to {
            let info = desk.info(param);
            let db = levels.db(to.y).clamp(info.min, info.max);
            desk.drag(ui, &resp, id, &[(param, db)]);
        }
        if resp.twice() {
            desk.reset(ui, param);
        }
        desk.menu(&resp, param, Unit::Db);
        resp.on_hover_text(format!("{name}: {db:+.1} dB"));
    }
}

/// Two turns of the tremolo, the left and the right, and how loud either is now.
fn trembles(ui: &Ui, rect: Rect, v: &Values, moving: &Moving) {
    let painter = ui.painter().with_clip_rect(rect);
    plot::sink(&painter, rect);
    let on = v.on(p::TREMOLO);
    let deep = if on { v.part(p::DEPTH) } else { 0.0 };
    let shape = Trembles::new(v);
    let (top, floor) = (rect.min.y + 24.0, rect.max.y - 6.0);
    let y = |loud: f32| floor - loud / 1.45 * (floor - top);
    let right = rect.max.x - 34.0;
    let colours = [accent(), theme::text_dim()];
    for side in [1, 0] {
        if side == 1 && v.pick(p::TREMOLO) != 1 {
            continue;
        }
        let points = (0..=120).map(|k| {
            let round = k as f32 / 60.0;
            let x = rect.min.x + 8.0 + k as f32 / 120.0 * (right - rect.min.x - 14.0);
            pos2(x, y(shape.at(round, deep)[side]))
        });
        let line = Stroke::new(
            1.8,
            colours[side].gamma_multiply(if on { 1.0 } else { 0.4 }),
        );
        plot::fine_line(&painter, points.collect(), line);
    }
    for (k, (loud, name)) in moving.sides.into_iter().zip(["L", "R"]).enumerate() {
        let x = right + 4.0 + 14.0 * k as f32;
        let whole = Rect::from_min_max(pos2(x, top), pos2(x + 10.0, floor));
        painter.rect_filled(whole, 1.0, theme::grid().gamma_multiply(0.6));
        let lit = colours[k].gamma_multiply(if on { 0.9 } else { 0.4 });
        painter.rect_filled(whole.with_min_y(y(loud).max(top)), 1.0, lit);
        let at = pos2(x + 5.0, top - 2.0);
        small(&painter, at, Align2::CENTER_BOTTOM, name, theme::text_dim());
    }
    let title = match on {
        true => "Two turns of the tremolo",
        false => "The tremolo, which is off",
    };
    titled(&painter, rect, title);
    plot::rim(&painter, rect);
}
