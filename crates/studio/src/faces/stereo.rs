//! **The stereo tool's and the gain's faces**: the sound as a shape.
//!
//! On the left every moment of it is a dot, as far up as both sides have in
//! common and as far across as they differ: a thin upright figure is mono, a
//! round one is wide, and one that lies down cancels when the two are added.
//! The two rays are the width, and are dragged. Under it is the same thing in
//! one number. On the right is how loud each side, the middle and the
//! difference are, before and after.

use applause_model::plugin::BuiltinId;
use applause_session::effects::{Gain, StereoUtil as S};
use applause_session::spectrum::Stereo;
use egui::epaint::Mesh;
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot;
use super::signal::{Heard, Live};
use super::GAP;
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 700.0;
const HEIGHT: f32 = 230.0;
/// The bar under the shape.
const BAR: f32 = 26.0;
/// How long a stretch of sound the shape is of, in seconds.
const SHOWN: f32 = 0.05;
/// And the levels, which are read and not watched.
const READ: f32 = 0.3;
/// The quietest level drawn, in dB.
const BOTTOM: f32 = -60.0;
/// The loudest.
const TOP: f32 = 6.0;

#[derive(Default)]
pub struct State {
    l: Vec<f32>,
    r: Vec<f32>,
    /// How loud the shape is drawn, following the sound slowly, so that its
    /// form is seen and not its level.
    zoom: f32,
    /// What was read last, and until when.
    at: u64,
    levels: [[f32; 4]; 2],
    correlation: f32,
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.stereo;
    let gain = super::builtin(&desk.instance.plugin) == Some(BuiltinId::Gain);
    read(live, state, heard);

    let (whole, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    crate::a11y::button(&resp, "The shape of the sound");
    let p = ui.painter_at(whole);
    let square = Rect::from_min_size(whole.min, vec2(HEIGHT, HEIGHT));
    let side = Rect::from_min_max(pos2(square.max.x + GAP, whole.min.y), whole.max);
    for rect in [square, side] {
        plot::sink(&p, rect);
    }
    shape(desk, ui, live, state, heard, square, gain);
    levels(&ui.painter_at(side), state, side, desk.accent);
    for rect in [square, side] {
        plot::rim(&p, rect);
    }
    ui.add_space(GAP);
    match gain {
        true => gain_controls(desk, ui),
        false => controls(desk, ui),
    }
}

/// Read the levels, if there is anything new to read them from.
fn read(live: &Live, state: &mut State, heard: &Heard) {
    let n = (READ * heard.rate()) as usize;
    let Some(now) = live.after.and_then(|p| heard.get(p)).map(|t| t.end()) else {
        return;
    };
    if now == state.at {
        return;
    }
    state.at = now;
    for (k, point) in [live.before, live.after].into_iter().enumerate() {
        let Some(trail) = point.and_then(|p| heard.get(p)) else {
            continue;
        };
        trail.window(trail.end(), n, &mut state.l, &mut state.r);
        let both = Stereo::of(&state.l, &state.r);
        let mean = |f: &dyn Fn(f32, f32) -> f32| {
            let pairs = state.l.iter().zip(&state.r);
            let sum: f32 = pairs.map(|(l, r)| f(*l, *r).powi(2)).sum();
            10.0 * (sum / n.max(1) as f32).max(1e-12).log10()
        };
        state.levels[k] = [
            mean(&|l, _| l),
            mean(&|_, r| r),
            mean(&|l, r| 0.5 * (l + r)),
            mean(&|l, r| 0.5 * (l - r)),
        ];
        if k == 1 {
            state.correlation = both.correlation;
            let want = (1.0 / both.peak.max(0.02)).clamp(0.7, 40.0);
            state.zoom = match state.zoom == 0.0 {
                true => want,
                // Down at once, so that nothing leaves the picture, and up
                // slowly.
                false if want < state.zoom => want,
                false => state.zoom + (want - state.zoom) * 0.03,
            };
        }
    }
}

fn shape(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &Live,
    state: &mut State,
    heard: &Heard,
    whole: Rect,
    gain: bool,
) {
    let p = ui.painter_at(whole);
    let rect = whole.with_max_y(whole.max.y - BAR).shrink(4.0);
    let (middle, reach) = (rect.center(), rect.height() / 2.0);
    let dim = theme::text_dim();
    // The two sides are the diagonals, as everywhere.
    let faint = plot::rule();
    let corner = reach * std::f32::consts::FRAC_1_SQRT_2;
    for (x, y) in [(1.0, 1.0), (1.0, -1.0)] {
        let by = vec2(x * corner, y * corner);
        p.line_segment([middle - by, middle + by], faint);
    }
    p.vline(middle.x, rect.y_range(), faint);
    p.hline(middle.x - reach..=middle.x + reach, middle.y, faint);
    let name = |at: Pos2, align: Align2, text: &str| {
        small(&p, at, align, text, dim);
    };
    let out = corner + 4.0;
    name(middle + vec2(-out, -out), Align2::RIGHT_BOTTOM, "L");
    name(middle + vec2(out, -out), Align2::LEFT_BOTTOM, "R");

    if let Some(trail) = live.after.and_then(|at| heard.get(at)) {
        let n = (SHOWN * heard.rate()) as usize;
        trail.window(trail.end(), n, &mut state.l, &mut state.r);
        dots(&p, state, middle, reach, n);
    }

    if !gain {
        let width = match desk.is_on(S::MONO) {
            true => 0.0,
            false => desk.value(S::WIDTH),
        };
        let angle = width.atan();
        let ray = |side: f32| middle + vec2(side * angle.sin(), -angle.cos()) * (reach - 9.0);
        let accent = desk.accent;
        let fan = vec![middle, ray(-1.0), middle - vec2(0.0, reach - 9.0), ray(1.0)];
        p.add(Shape::convex_polygon(
            fan,
            accent.gamma_multiply(0.07),
            Stroke::NONE,
        ));
        for side in [-1.0, 1.0] {
            let line = Stroke::new(1.5, accent.gamma_multiply(0.7));
            p.line_segment([middle, ray(side)], line);
        }
        let id = desk.id(S::WIDTH).with("ray");
        let (resp, to) = desk.handle(ui, &p, "width handle", ray(1.0), id);
        if let Some(to) = to {
            let by = to - middle;
            // Straight up is nothing, and over the level is as wide as it goes.
            let width = match by.y < -1.0 {
                true => (by.x / -by.y).clamp(0.0, 2.0),
                false => 2.0,
            };
            desk.drag(ui, &resp, id, &[(S::WIDTH, width)]);
        }
        if resp.twice() {
            desk.reset(ui, S::WIDTH);
        }
        resp.on_hover_text("Drag out: wider");
    }

    // How alike the two sides are.
    let bar = Rect::from_min_max(
        pos2(whole.min.x + 24.0, whole.max.y - BAR + 8.0),
        pos2(whole.max.x - 24.0, whole.max.y - BAR + 13.0),
    );
    p.rect_filled(bar, 2.0, theme::grid());
    let x = |v: f32| bar.center().x + v * bar.width() / 2.0;
    let colour = match state.correlation < -0.05 {
        true => theme::meter_hot(),
        false => theme::text(),
    };
    p.vline(x(0.0), bar.expand(2.0).y_range(), Stroke::new(1.0, dim));
    if state.levels[1][0].max(state.levels[1][1]) > BOTTOM - 20.0 {
        let at = x(state.correlation);
        let lit = Rect::from_x_y_ranges(at.min(x(0.0))..=at.max(x(0.0)), bar.y_range());
        p.rect_filled(lit, 2.0, colour.gamma_multiply(0.5));
        p.circle_filled(pos2(at, bar.center().y), 4.0, colour);
    }
    for (v, text) in [(-1.0, "-1"), (1.0, "+1")] {
        let at = pos2(x(v) + v * 5.0, bar.center().y);
        let align = if v < 0.0 {
            Align2::RIGHT_CENTER
        } else {
            Align2::LEFT_CENTER
        };
        small(&p, at, align, text, dim);
    }
}

/// Every other sample a dot, in one mesh, the newest the brightest.
fn dots(p: &egui::Painter, state: &State, middle: Pos2, reach: f32, n: usize) {
    let mut mesh = Mesh::default();
    let ink = theme::text();
    let shades: [Color32; 8] = std::array::from_fn(|k| ink.gamma_multiply(0.06 + 0.055 * k as f32));
    let half = 0.5 * state.zoom * reach;
    for (k, (l, r)) in state.l.iter().zip(&state.r).enumerate().step_by(2) {
        if l.abs().max(r.abs()) < 1e-4 {
            continue;
        }
        let mut by = vec2(r - l, -(l + r)) * half;
        // Whatever is louder than the picture stays on its rim.
        let long = by.length();
        if long > reach {
            by *= reach / long;
        }
        let at = Rect::from_center_size(middle + by, vec2(1.6, 1.6));
        mesh.add_colored_rect(at, shades[k * 8 / n.max(1)]);
    }
    p.add(Shape::mesh(mesh));
}

/// Four bars: what came in a line, what goes out filled.
fn levels(p: &egui::Painter, state: &State, rect: Rect, accent: Color32) {
    const NAMES: [&str; 4] = ["Left", "Right", "Middle", "Sides"];
    let dim = theme::text_dim();
    let inner = Rect::from_min_max(
        rect.min + vec2(48.0, 14.0),
        rect.max - vec2(50.0, plot::GUTTER.y + 4.0),
    );
    let x = |db: f32| {
        let along = (db.clamp(BOTTOM, TOP) - BOTTOM) / (TOP - BOTTOM);
        inner.min.x + along * inner.width()
    };
    for k in 0..=5 {
        let db = BOTTOM + 12.0 * k as f32;
        let line = match db == 0.0 {
            true => Stroke::new(1.0, dim.gamma_multiply(0.5)),
            false => plot::rule(),
        };
        p.vline(x(db), inner.y_range(), line);
        let at = pos2(x(db), rect.max.y - plot::GUTTER.y);
        small(p, at, Align2::CENTER_TOP, &format!("{db:.0}"), dim);
    }
    let tall = inner.height() / 4.0;
    for (k, name) in NAMES.into_iter().enumerate() {
        // The two pairs are told apart by a little more room.
        let y = inner.min.y + tall * (k as f32 + 0.5) + if k < 2 { -3.0 } else { 3.0 };
        let (before, after) = (state.levels[0][k], state.levels[1][k]);
        small(
            p,
            pos2(inner.min.x - 8.0, y),
            Align2::RIGHT_CENTER,
            name,
            dim,
        );
        let bar = Rect::from_x_y_ranges(inner.x_range(), y - 7.0..=y + 7.0);
        p.rect_filled(bar, 2.0, theme::grid().gamma_multiply(0.5));
        // Nothing has been read before there has been a sound.
        if after == 0.0 && before == 0.0 {
            continue;
        }
        if after > BOTTOM {
            let lit = bar.with_max_x(x(after));
            let colour = match after > 0.0 {
                true => theme::meter_hot(),
                false => theme::text().gamma_multiply(0.45),
            };
            p.rect_filled(lit, 2.0, colour);
            let said = format!("{after:.1}");
            let at = pos2(inner.max.x + 44.0, y);
            small(p, at, Align2::RIGHT_CENTER, &said, theme::text());
        }
        if before > BOTTOM {
            p.vline(x(before), y - 10.0..=y + 10.0, Stroke::new(2.0, accent));
        }
    }
}

fn gain_controls(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Gain", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, Gain::DB, "gain", Unit::Db);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, Gain::FLIP, "Flip")
                    .on_hover_text("Turn the wave upside down");
            });
        });
    });
}

fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Coming in", |desk, ui| {
            ui.vertical(|ui| {
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    desk.switch(ui, S::FLIP_L, "Flip L")
                        .on_hover_text("Turn the left side upside down");
                    desk.switch(ui, S::FLIP_R, "Flip R")
                        .on_hover_text("Turn the right side upside down");
                });
                desk.switch(ui, S::SWAP, "Swap")
                    .on_hover_text("Change the sides over");
            });
        });
        desk.section(ui, "Image", |desk, ui| {
            desk.dim = desk.is_on(S::MONO);
            desk.knob(ui, S::WIDTH, "width", Unit::Percent);
            desk.dim = false;
            desk.knob(ui, S::BASS, "bass mono", Unit::Hz)
                .on_hover_text("What is under this is brought to the middle");
            desk.knob(ui, S::MID, "middle", Unit::Db);
            desk.knob(ui, S::SIDE, "sides", Unit::Db);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, S::MONO, "Mono");
            });
        });
        desk.section(ui, "Going out", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, S::BALANCE, "balance", Unit::Percent);
            desk.knob(ui, S::OUTPUT, "output", Unit::Db);
            desk.choice(ui, S::LISTEN, "listen", 64.0);
        });
    });
}
