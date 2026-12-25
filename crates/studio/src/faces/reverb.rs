//! **The reverb's face**: a sound dying away.
//!
//! Time runs to the right from the moment something is played, and down the
//! side is how far it has faded. First nothing, for as long as it waits; then
//! the walls, one by one; then the tail, a line for the bottom, the middle and
//! the top of the sound. Each line is dragged: along is longer. The dot is how
//! loud the reverb is now against the loudest it has lately been, so when the
//! music stops it slides down the line.

use applause_session::effects::reverb::{Mode, Settings};
use applause_session::effects::Reverb as R;
use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot::{self, Levels};
use super::signal::{Heard, Live};
use super::GAP;
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 620.0;
const HEIGHT: f32 = 190.0;
const BOTTOM: f32 = -60.0;

/// How many seconds the picture is wide: one of a few, so that it does not
/// stretch under a hand.
const SPANS: [f32; 11] = [0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 5.0, 8.0, 12.0, 20.0, 50.0];

#[derive(Default)]
pub struct State {
    span: f32,
    held: bool,
}

/// How far down each line its handle is, in dB, so that three that lie on one
/// another can still be told apart.
const HOLDS: [f32; 3] = [-18.0, -30.0, -42.0];

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.reverb;
    let set = Settings::read(|id| desk.value(id));
    let classic = set.mode == Mode::Classic;
    let frozen = desk.is_on(R::FREEZE);
    let pre = desk.value(R::PRE_DELAY) * 0.001;
    let decays = set.decays();
    if !state.held || state.span == 0.0 {
        let want = pre + decays[0].max(decays[1]) * 0.85;
        let fits = SPANS.into_iter().find(|s| *s >= want);
        state.span = fits.unwrap_or(SPANS[SPANS.len() - 1]);
    }
    let span = state.span;

    let (whole, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    crate::a11y::button(&resp, "The decay");
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let p = ui.painter_at(rect);
    let up = Levels {
        rect,
        top: 6.0,
        bottom: BOTTOM,
    };
    let left = rect.min.x + 14.0;
    let wide = rect.max.x - left;
    let x = |t: f32| left + t / span * wide;
    let time = |at: f32| (at - left) / wide * span;
    up.grid(&p, 12.0);
    up.names(&well, 12.0, false);
    seconds(&p, &well, rect, span, &x);

    let accent = desk.accent;
    let begins = x(pre);
    p.vline(
        left,
        rect.y_range(),
        Stroke::new(1.0, theme::text_dim().gamma_multiply(0.6)),
    );

    // The tail, longest first so that each is seen over the one before.
    let shades = [0.10, 0.16, 0.16];
    for (decay, shade) in decays.into_iter().zip(shades) {
        let ends = match frozen {
            true => pos2(rect.max.x, up.y(0.0)),
            false => {
                // Cut off at the edge, not squeezed into it.
                let t = decay.min(span - pre);
                pos2(x(pre + t), up.y(BOTTOM * t / decay))
            }
        };
        let line = vec![pos2(begins, up.y(0.0)), ends];
        plot::area(&p, &line, rect.max.y, accent.gamma_multiply(shade));
    }
    let looks: [(Color32, f32); 3] = [
        (accent.gamma_multiply(0.55), 1.5),
        (accent, 2.0),
        (accent.lerp_to_gamma(theme::text(), 0.5), 1.5),
    ];
    for (decay, (colour, width)) in decays.into_iter().zip(looks) {
        let to = match frozen {
            true => pos2(rect.max.x, up.y(0.0)),
            false => pos2(x(pre + decay), rect.max.y),
        };
        p.line_segment([pos2(begins, up.y(0.0)), to], Stroke::new(width, colour));
    }

    // The walls, if it has any.
    if !classic {
        let early = desk.value(R::EARLY);
        let balance = 20.0 * (2.0 * early).clamp(1e-3, 1.0).log10();
        let grey = theme::text().gamma_multiply(0.55);
        for (at, level) in set.early() {
            let db = balance + 20.0 * level.max(1e-3).log10();
            let at = x(pre + at);
            p.vline(at, up.y(db - 6.0)..=rect.max.y, Stroke::new(1.5, grey));
        }
    }

    if !classic && !frozen {
        for (k, name) in ["bottom", "middle", "top"].into_iter().enumerate() {
            let at = x(pre + decays[k] * HOLDS[k] / BOTTOM);
            let (align, by) = match k {
                2 => (Align2::RIGHT_TOP, vec2(-8.0, 4.0)),
                _ => (Align2::LEFT_BOTTOM, vec2(8.0, -4.0)),
            };
            small(
                &p,
                pos2(at, up.y(HOLDS[k])) + by,
                align,
                name,
                theme::text_dim(),
            );
        }
    }

    now(live, &p, &up, &decays, frozen, accent, |t| x(pre + t));

    // What is taken hold of.
    state.held = false;
    let mut hold = |desk: &mut Desk<'_, '_>,
                    name: &str,
                    at: egui::Pos2,
                    param: u32,
                    what: &str,
                    to_value: &dyn Fn(f32) -> f32| {
        let id = desk.id(param).with("line");
        let at = pos2(at.x.min(rect.max.x - 7.0), at.y);
        let (resp, to) = desk.handle(ui, &p, name, at, id);
        state.held |= resp.dragged();
        if let Some(to) = to {
            let info = desk.info(param);
            let v = to_value(time(to.x)).clamp(info.min, info.max);
            desk.drag(ui, &resp, id, &[(param, v)]);
        }
        if resp.twice() {
            desk.reset(ui, param);
        }
        resp.on_hover_text(what);
    };
    hold(
        desk,
        "pre-delay handle",
        pos2(begins, up.y(0.0)),
        R::PRE_DELAY,
        "Drag along: how long it waits",
        &|t| t * 1000.0,
    );
    if !frozen {
        let on = |band: usize| {
            let part = HOLDS[band] / BOTTOM;
            (pos2(x(pre + decays[band] * part), up.y(HOLDS[band])), part)
        };
        let (at, part) = on(1);
        let whole = move |t: f32| (t - pre).max(0.0) / part;
        match classic {
            true => hold(
                desk,
                "decay handle",
                at,
                R::ROOM,
                "Drag along: how long it lasts",
                &|t| Settings::room_for(whole(t)),
            ),
            false => {
                hold(
                    desk,
                    "decay handle",
                    at,
                    R::DECAY,
                    "Drag along: how long it lasts",
                    &whole,
                );
                let (at, part) = on(0);
                hold(
                    desk,
                    "bass handle",
                    at,
                    R::BASS,
                    "Drag along: how long the bottom lasts",
                    &|t| (t - pre).max(0.0) / part / set.decay,
                );
                let (at, part) = on(2);
                hold(
                    desk,
                    "top handle",
                    at,
                    R::DAMP,
                    "Drag along: how long the top lasts",
                    &|t| (1.0 - (t - pre).max(0.0) / part / set.decay) / 0.92,
                );
            }
        }
    }
    if frozen {
        let at = pos2(rect.max.x - 6.0, rect.min.y + 4.0);
        small(&well, at, Align2::RIGHT_TOP, "held", theme::text());
    }
    plot::rim(&well, whole);

    ui.add_space(GAP);
    controls(desk, ui, classic);
}

/// Where the reverb is now on its way down.
fn now(
    live: &mut Live,
    p: &egui::Painter,
    up: &Levels,
    decays: &[f32; 3],
    frozen: bool,
    accent: Color32,
    x: impl Fn(f32) -> f32,
) {
    /// How long something stays the loudest there has been, in readings.
    const LATELY: usize = 900;
    live.settles = 90;
    let most = live.told.back(LATELY).fold(0.0f32, |m, r| m.max(r[1]));
    let Some(level) = live.told.last().map(|r| r[1]).filter(|_| most > 1e-4) else {
        return;
    };
    let down = 20.0 * (level / most).max(1e-6).log10();
    if down <= BOTTOM || frozen {
        return;
    }
    let at = pos2(x(decays[1] * down / BOTTOM), up.y(down));
    p.circle_filled(at, 9.0, accent.gamma_multiply(0.25));
    p.circle_filled(at, 4.0, theme::text());
}

/// Seconds along the bottom.
fn seconds(
    p: &egui::Painter,
    well: &egui::Painter,
    rect: Rect,
    span: f32,
    x: &impl Fn(f32) -> f32,
) {
    let steps = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0];
    let step = steps.into_iter().find(|s| span / s <= 8.0).unwrap_or(10.0);
    let y = rect.max.y + 1.0;
    small(
        well,
        pos2(x(0.0), y),
        Align2::CENTER_TOP,
        "0",
        theme::text_dim(),
    );
    for k in 1..=(span / step) as usize {
        let at = k as f32 * step;
        p.vline(x(at), rect.y_range(), plot::rule());
        let name = match at < 1.0 {
            true => format!("{:.0} ms", at * 1000.0),
            false => format!("{at} s"),
        };
        small(
            well,
            pos2(x(at), y),
            Align2::CENTER_TOP,
            &name,
            theme::text_dim(),
        );
    }
}

fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui, classic: bool) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Space", |desk, ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.pills(ui, R::MODE, &Mode::NAMES);
                desk.switch(ui, R::FREEZE, "Freeze")
                    .on_hover_text("Hold what is sounding: nothing in, nothing lost");
            });
            let room = if classic { "room" } else { "size" };
            desk.knob(ui, R::ROOM, room, Unit::Percent);
            desk.knob(ui, R::PRE_DELAY, "pre-delay", Unit::Ms);
            desk.dim = classic;
            desk.knob(ui, R::EARLY, "walls", Unit::Percent)
                .on_hover_text("The first echoes against the tail: half way is all of both");
            desk.dim = false;
        });
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Decay", |desk, ui| {
            desk.dim = classic;
            desk.knob(ui, R::DECAY, "time", Unit::Seconds);
            desk.knob(ui, R::BASS, "bass", Unit::Times)
                .on_hover_text("How long the bottom lasts, against the rest");
            desk.dim = false;
            desk.knob(ui, R::DAMP, "damping", Unit::Percent)
                .on_hover_text("How much sooner the top is gone");
            desk.dim = classic;
            desk.knob(ui, R::SWAY, "sway", Unit::Percent)
                .on_hover_text("How far the tail wanders, so that no pitch rings on");
            desk.dim = false;
        });
        desk.section(ui, "Output", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, R::LOW_CUT, "low cut", Unit::Hz);
            desk.knob(ui, R::HIGH_CUT, "high cut", Unit::Hz);
            desk.knob(ui, R::WIDTH, "width", Unit::Percent);
            desk.knob(ui, R::MIX, "mix", Unit::Percent);
        });
    });
}
