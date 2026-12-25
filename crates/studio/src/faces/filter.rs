//! **The filter's face**: its response over the sound that goes through it.
//!
//! The node is where the knobs are; the bright curve is where the filter is
//! *now*, which is somewhere else while the sound or the sweep moves it. The
//! bar through the node is as far as the sweep takes it either way. The plain
//! low pass of old projects is the same picture with nothing that moves.

use applause_model::plugin::BuiltinId;
use applause_session::effects::filter::{Settings, MODES};
use applause_session::effects::{Filter as F, LowPass};
use egui::{pos2, vec2, Align2, Pos2, Rect, Sense, Stroke, Ui};

use super::controls::{small, wheel};
use super::desk::{hz, Desk, Unit};
use super::plot::{self, Levels, Pitches};
use super::signal::{Heard, Live};
use super::{spectra, GAP};
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 764.0;
const HEIGHT: f32 = 220.0;
/// How far the curve goes either side of nothing, in dB.
const SPAN: f32 = 30.0;

#[derive(Default)]
pub struct State {
    top: spectra::Top,
}

/// Which parameters of which filter.
struct Ids {
    hz: u32,
    q: u32,
    plain: bool,
}

fn ids(desk: &Desk<'_, '_>) -> Ids {
    match super::builtin(&desk.instance.plugin) {
        Some(BuiltinId::LowPass) => Ids {
            hz: LowPass::CUTOFF,
            q: LowPass::Q,
            plain: true,
        },
        _ => Ids {
            hz: F::CUTOFF,
            q: F::Q,
            plain: false,
        },
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.filter;
    let ids = ids(desk);
    let set = match ids.plain {
        true => Settings {
            mode: 0,
            hz: desk.value(ids.hz),
            q: desk.value(ids.q),
            db: 0.0,
            steep: false,
        },
        false => Settings::read(|id| desk.value(id)),
    };
    spectra::listen(live, heard, 0.16);
    state.top.follow(live);

    let (whole, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    crate::a11y::button(&resp, "The response");
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let p = ui.painter_at(rect);
    let across = Pitches { rect };
    let up = Levels::either(rect, SPAN);
    across.grid(&p);
    across.names(&well);
    up.grid(&p, 12.0);
    up.names(&well, 12.0, true);
    spectra::draw(&p, live, &across, &state.top.levels(&across));

    let rate = heard.rate();
    let curve = |tuned: f32| -> Vec<Pos2> {
        // As close together as it bends, at two points a time.
        let xs = (0..=(rect.width() / 2.0) as usize).map(|k| rect.min.x + k as f32 * 2.0);
        let at: Vec<f32> = xs.clone().map(|x| across.hz(x)).collect();
        let response = set.response(tuned, rate, at.into_iter());
        xs.zip(response).map(|(x, db)| pos2(x, up.y(db))).collect()
    };
    let moves = !ids.plain && (desk.value(F::FOLLOW) != 0.0 || desk.value(F::SWEEP) != 0.0);
    let now = live.told.last().filter(|_| moves && live.told.moving(200));
    let now = now.map(|r| [r[0], r[1]]);
    let set_at = curve(set.hz);
    match now {
        Some([l, r]) => {
            plot::line(
                &p,
                set_at,
                Stroke::new(1.0, desk.accent.gamma_multiply(0.4)),
            );
            if (l / r - 1.0).abs() > 0.01 {
                let other = Stroke::new(1.5, desk.accent.gamma_multiply(0.7));
                plot::line(&p, curve(r), other);
            }
            let line = curve(l);
            plot::area(&p, &line, up.y(0.0), desk.accent.gamma_multiply(0.07));
            plot::line(&p, line, Stroke::new(2.0, desk.accent));
        }
        None => {
            plot::area(&p, &set_at, up.y(0.0), desk.accent.gamma_multiply(0.10));
            plot::line(&p, set_at, Stroke::new(2.0, desk.accent));
        }
    }

    node(desk, ui, &p, &set, &ids, &across, &up, now);
    plot::rim(&well, whole);
    ui.add_space(GAP);
    controls(desk, ui, &set, &ids);
}

/// The wheel and the handle: along for the pitch, up for how sharp it is or,
/// where there is one, how much.
#[allow(clippy::too_many_arguments)]
fn node(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    p: &egui::Painter,
    set: &Settings,
    ids: &Ids,
    across: &Pitches,
    up: &Levels,
    now: Option<[f32; 2]>,
) {
    let sharp = |q: f32| 20.0 * q.log10();
    let db = match set.has_gain() {
        // A shelf is half way there at its corner.
        true if set.mode < 6 => set.db * 0.5,
        true => set.db,
        false => sharp(set.q),
    };
    let rect = across.rect;
    let at = pos2(
        across.x(set.hz).clamp(rect.min.x + 6.0, rect.max.x - 6.0),
        up.y(db).clamp(rect.min.y + 7.0, rect.max.y - 7.0),
    );
    if !ids.plain {
        let sweep = desk.value(F::SWEEP);
        if sweep > 0.0 {
            let by = 2f32.powf(sweep);
            let (low, high) = (across.x(set.hz / by), across.x(set.hz * by));
            let faint = Stroke::new(1.5, desk.accent.gamma_multiply(0.45));
            p.hline(low..=high, at.y, faint);
            for x in [low, high] {
                p.vline(x, at.y - 4.0..=at.y + 4.0, faint);
            }
        }
        for tuned in now.into_iter().flatten() {
            p.circle_filled(pos2(across.x(tuned), at.y), 3.0, theme::text());
        }
    }
    let id = desk.id(ids.hz).with("node");
    let (resp, to) = desk.handle(ui, p, "filter node", at, id);
    let (what, least, most) = match set.has_gain() {
        true => (F::GAIN, -24.0, 24.0),
        false => (ids.q, desk.info(ids.q).min, desk.info(ids.q).max),
    };
    if let Some(to) = to {
        let range = desk.info(ids.hz);
        let pitch = across.hz(to.x).clamp(range.min, range.max);
        let db = up.db(to.y);
        let v = match set.has_gain() {
            true if set.mode < 6 => db * 2.0,
            true => db,
            false => 10f32.powf(db / 20.0),
        };
        // Along only, until it is clearly moved up or down.
        let mut values = vec![(ids.hz, pitch)];
        if (to.y - at.y).abs() > 0.25 {
            values.push((what, v.clamp(least, most)));
        }
        desk.drag(ui, &resp, id, &values);
        let said = format!("{}   Q {:.2}", hz(pitch), set.q);
        let above = at.y > rect.min.y + 30.0;
        let (align, y) = match above {
            true => (Align2::CENTER_BOTTOM, at.y - 10.0),
            false => (Align2::CENTER_TOP, at.y + 10.0),
        };
        small(p, pos2(at.x, y), align, &said, theme::text());
    }
    if resp.twice() {
        desk.reset(ui, ids.hz);
        desk.reset(ui, what);
    }
    if resp.hovered() {
        let (turned, fine) = wheel(ui);
        if turned != 0.0 {
            let by = if fine { 1.01f32 } else { 1.07 };
            let info = desk.info(ids.q);
            let q = (set.q * by.powf(turned)).clamp(info.min, info.max);
            desk.nudge(ui, id.with("wheel"), &[(ids.q, q)]);
        }
    }
    let sides = match set.has_gain() {
        true => "Drag along for the pitch, up for the gain; the wheel is how sharp",
        false => "Drag along for the pitch, up for how sharp",
    };
    resp.on_hover_text(sides);
}

fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui, set: &Settings, ids: &Ids) {
    if ids.plain {
        ui.horizontal_top(|ui| {
            desk.section(ui, "Low pass", |desk, ui| {
                ui.set_min_width(ui.available_width());
                desk.knob(ui, ids.hz, "cutoff", Unit::Hz);
                desk.knob(ui, ids.q, "Q", Unit::Plain);
            });
        });
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Filter", |desk, ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.pills(ui, F::MODE, &MODES);
                desk.dim = !set.has_slope();
                desk.pills(ui, F::SLOPE, &["12 dB", "24 dB"]);
                desk.dim = false;
            });
            desk.knob(ui, ids.hz, "cutoff", Unit::Hz);
            desk.knob(ui, ids.q, "Q", Unit::Plain);
            desk.dim = !set.has_gain();
            desk.knob(ui, F::GAIN, "gain", Unit::Db);
            desk.dim = false;
        });
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Follow the sound", |desk, ui| {
            desk.knob(ui, F::FOLLOW, "by", Unit::Octaves)
                .on_hover_text("How far a loud sound opens it, or closes it");
            desk.dim = desk.value(F::FOLLOW) == 0.0;
            desk.knob(ui, F::ATTACK, "attack", Unit::Ms);
            desk.knob(ui, F::RELEASE, "release", Unit::Ms);
            desk.dim = false;
        });
        desk.section(ui, "Sweep", |desk, ui| {
            desk.knob(ui, F::SWEEP, "by", Unit::Octaves)
                .on_hover_text("How far it goes either way by itself");
            desk.dim = desk.value(F::SWEEP) == 0.0;
            ui.vertical(|ui| {
                desk.choice(ui, F::SHAPE, "shape", 74.0);
                desk.switch(ui, F::SYNC, "Sync")
                    .on_hover_text("Keep time with the song");
            });
            match desk.is_on(F::SYNC) {
                true => desk.choice(ui, F::DIVISION, "rate", 62.0),
                false => {
                    desk.knob(ui, F::RATE, "rate", Unit::Hz);
                }
            }
            desk.knob(ui, F::SPREAD, "apart", Unit::Degrees)
                .on_hover_text("How far the right side is behind the left");
            desk.dim = false;
        });
        desk.section(ui, "Output", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, F::DRIVE, "drive", Unit::Span);
            desk.knob(ui, F::MIX, "mix", Unit::Percent);
        });
    });
}
