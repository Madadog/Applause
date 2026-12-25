//! **The chorus's and the flanger's faces**: how late every copy of the sound
//! is, over the last few seconds.
//!
//! Time runs to the right and *now* is the right-hand edge; up is later. Each
//! voice leaves a line behind it, the left side's in one shade and the right
//! side's in another, between where it is shortest and where it is longest,
//! which are the two things there are to drag. Beside it the flanger has the
//! comb that this makes of the sound, over the sound.

use applause_model::plugin::BuiltinId;
use applause_session::effects::chorus::{READINGS, VOICES};
use applause_session::effects::{Chorus as C, Flanger as F};
use egui::epaint::Mesh;
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Shape, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot::{self, Levels, Pitches};
use super::signal::{Heard, Live};
use super::{spectra, GAP};
use crate::clicks::Twice as _;
use crate::theme;
use crate::visualiser::plot::ribbon;

pub const WIDTH: f32 = 764.0;
const HEIGHT: f32 = 190.0;
/// How far back the lines go, in seconds.
const BACK: f32 = 4.0;
/// How high the picture is, in milliseconds: one of these, so that it does not
/// stretch under a hand.
const HEIGHTS: [f32; 6] = [2.5, 5.0, 10.0, 20.0, 30.0, 50.0];

#[derive(Default)]
pub struct State {
    top: spectra::Top,
    high: f32,
    held: bool,
}

/// Which parameter is which, in the one and the other.
struct Ids {
    rate: u32,
    depth: u32,
    mix: u32,
    time: u32,
    shape: u32,
    sync: u32,
    division: u32,
    apart: u32,
    feedback: u32,
    low: u32,
    high: u32,
    width: u32,
    comb: bool,
}

const CHORUS: Ids = Ids {
    rate: C::RATE,
    depth: C::DEPTH,
    mix: C::MIX,
    time: C::TIME,
    shape: C::SHAPE,
    sync: C::SYNC,
    division: C::DIVISION,
    apart: C::APART,
    feedback: C::FEEDBACK,
    low: C::LOW_CUT,
    high: C::HIGH_CUT,
    width: C::WIDTH,
    comb: false,
};

const FLANGER: Ids = Ids {
    rate: F::RATE,
    depth: F::DEPTH,
    mix: F::MIX,
    time: F::TIME,
    shape: F::SHAPE,
    sync: F::SYNC,
    division: F::DIVISION,
    apart: F::APART,
    feedback: F::FEEDBACK,
    low: F::LOW_CUT,
    high: F::HIGH_CUT,
    width: F::WIDTH,
    comb: true,
};

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.chorus;
    let ids = match super::builtin(&desk.instance.plugin) {
        Some(BuiltinId::Flanger) => FLANGER,
        _ => CHORUS,
    };
    live.settles = (BACK * READINGS) as usize;
    let (whole, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    crate::a11y::button(&resp, "The voices");
    let p = ui.painter_at(whole);
    let (lines, comb) = match ids.comb {
        true => {
            let half = (whole.width() - GAP) / 2.0;
            let (a, b) = whole.split_left_right_at_x(whole.min.x + half);
            (a, Some(b.with_min_x(b.min.x + GAP)))
        }
        false => (whole, None),
    };
    plot::sink(&p, lines);
    weave(desk, ui, live, state, &ids, lines);
    plot::rim(&p, lines);
    if let Some(rect) = comb {
        spectra::listen(live, heard, 0.16);
        live.settles = (BACK * READINGS) as usize;
        state.top.follow(live);
        plot::sink(&p, rect);
        teeth(desk, ui, live, state, &ids, rect);
        plot::rim(&p, rect);
    }
    ui.add_space(GAP);
    controls(desk, ui, &ids);
}

/// The left side's shade and the right side's.
fn sides(accent: Color32) -> [Color32; 2] {
    [accent, accent.lerp_to_gamma(theme::text(), 0.55)]
}

fn weave(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &Live,
    state: &mut State,
    ids: &Ids,
    whole: Rect,
) {
    let (time, depth) = (desk.value(ids.time), desk.value(ids.depth));
    let voices = match ids.comb {
        true => 1,
        false => desk.value(C::VOICES) as usize,
    };
    // The longest voice of several is some way over the first.
    let reach = time * if voices > 1 { 1.43 } else { 1.0 } + depth;
    if !state.held || state.high == 0.0 {
        let fits = HEIGHTS.into_iter().find(|h| *h >= reach * 1.08);
        state.high = fits.unwrap_or(HEIGHTS[HEIGHTS.len() - 1]);
    }
    let well = ui.painter_at(whole);
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let p = ui.painter_at(rect);
    let high = state.high;
    let y = |ms: f32| rect.max.y - ms / high * rect.height();
    let step = high / 5.0;
    for k in 1..5 {
        let ms = k as f32 * step;
        p.hline(rect.x_range(), y(ms), plot::rule());
        let at = pos2(whole.max.x - 5.0, y(ms));
        small(
            &well,
            at,
            Align2::RIGHT_CENTER,
            &format!("{ms}"),
            theme::text_dim(),
        );
    }
    let at = pos2(whole.max.x - 5.0, rect.min.y + 5.0);
    small(&well, at, Align2::RIGHT_TOP, "ms", theme::text_dim());
    let x = |ago: f32| rect.max.x - ago / BACK * rect.width();
    for k in 1..BACK as usize {
        let ago = k as f32;
        p.vline(x(ago), rect.y_range(), plot::rule());
        let at = pos2(x(ago), rect.max.y + 1.0);
        small(
            &well,
            at,
            Align2::CENTER_TOP,
            &format!("-{k} s"),
            theme::text_dim(),
        );
    }

    let band = Rect::from_x_y_ranges(rect.x_range(), y(time + depth)..=y(time));
    p.rect_filled(band, 0.0, desk.accent.gamma_multiply(0.08));
    let edge = Stroke::new(1.0, desk.accent.gamma_multiply(0.45));
    p.hline(rect.x_range(), y(time), edge);
    p.hline(rect.x_range(), y(time + depth), edge);

    // Two readings to a point at most: the lines are smooth.
    let count = (BACK * READINGS) as usize;
    let rows = live.told.back(count);
    let have = rows.len();
    let even = live.told.counted() % 2;
    let mut lines = vec![Vec::with_capacity(have / 2 + 2); 2 * voices.min(VOICES)];
    for (k, row) in rows.enumerate() {
        let ago = (have - 1 - k) as u64;
        // The same readings every time, so that the line slides.
        if ago != 0 && (ago + even).is_multiple_of(2) {
            continue;
        }
        for side in 0..2 {
            for v in 0..voices {
                let at = pos2(x(ago as f32 / READINGS), y(row[side * VOICES + v]));
                lines[side * voices + v].push(at);
            }
        }
    }
    let shades = sides(desk.accent);
    for (k, line) in lines.into_iter().enumerate().rev() {
        let shade = shades[k / voices];
        if let Some(&at) = line.last() {
            plot::line(&p, line, Stroke::new(1.5, shade));
            p.circle_filled(at - vec2(2.0, 0.0), 2.5, shade);
        }
    }

    state.held = false;
    let mut hold =
        |desk: &mut Desk<'_, '_>, name: &str, ms: f32, across: f32, param: u32, what: &str| {
            let id = desk.id(param).with("edge");
            let at = pos2(
                rect.min.x + across,
                y(ms).clamp(rect.min.y + 6.0, rect.max.y - 6.0),
            );
            let (resp, to) = desk.handle(ui, &p, name, at, id);
            state.held |= resp.dragged();
            if let Some(to) = to {
                let info = desk.info(param);
                let ms = (rect.max.y - to.y) / rect.height() * high;
                let v = if param == ids.depth { ms - time } else { ms };
                desk.drag(ui, &resp, id, &[(param, v.clamp(info.min, info.max))]);
            }
            if resp.twice() {
                desk.reset(ui, param);
            }
            resp.on_hover_text(what);
        };
    hold(
        desk,
        "depth handle",
        time + depth,
        40.0,
        ids.depth,
        "Drag up: how much later it gets",
    );
    hold(
        desk,
        "delay handle",
        time,
        20.0,
        ids.time,
        "Drag up: how late it is at least",
    );
}

/// The comb, as it is now, over the two spectra.
fn teeth(desk: &Desk<'_, '_>, ui: &Ui, live: &Live, state: &State, ids: &Ids, whole: Rect) {
    let well = ui.painter_at(whole);
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let p = ui.painter_at(rect);
    let across = Pitches { rect };
    let up = Levels::either(rect, 24.0);
    across.grid(&p);
    across.names(&well);
    up.grid(&p, 12.0);
    up.names(&well, 12.0, true);
    spectra::draw(&p, live, &across, &state.top.levels(&across));

    let (feedback, mix) = (desk.value(ids.feedback), desk.value(ids.mix));
    let still = desk.value(ids.time) + desk.value(ids.depth) * 0.5;
    let late = match live.told.last() {
        Some(row) => [row[0], row[VOICES]],
        None => [still; 2],
    };
    let shades = sides(desk.accent);
    for side in [1, 0] {
        let ms = late[side].max(0.05);
        let apart = 1_000.0 / ms;
        // Teeth closer than this are drawn as all of them at once.
        const CLOSE: f32 = 7.0;
        let octave = rect.width() / (20_000f32 / 20.0).log2();
        let last = (octave * apart / (CLOSE * std::f32::consts::LN_2)).clamp(20.0, 20_000.0);
        let ends = across.x(last).min(rect.max.x);
        let steps = ((ends - rect.min.x) * 1.5) as usize;
        let xs = (0..=steps).map(|k| rect.min.x + k as f32 / 1.5);
        let response = F::response(ms, feedback, mix, xs.clone().map(|x| across.hz(x)));
        let line: Vec<Pos2> = xs.zip(response).map(|(x, db)| pos2(x, up.y(db))).collect();
        let part = if side == 0 { 1.0 } else { 0.55 };
        plot::line(
            &p,
            line,
            Stroke::new(1.5, shades[side].gamma_multiply(part)),
        );
        if ends < rect.max.x {
            let half = apart * 0.5;
            let extremes: Vec<f32> =
                F::response(ms, feedback, mix, [apart, half].into_iter()).collect();
            let (a, b) = (up.y(extremes[0]), up.y(extremes[1]));
            let columns = [ends, rect.max.x].map(|x| (x, a.min(b), a.max(b)));
            let mut mesh = Mesh::default();
            ribbon(
                &mut mesh,
                columns.into_iter(),
                shades[side].gamma_multiply(0.16 * part),
            );
            p.add(Shape::mesh(mesh));
        }
    }
}

fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui, ids: &Ids) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, if ids.comb { "Comb" } else { "Voices" }, |desk, ui| {
            if !ids.comb {
                desk.knob(ui, C::VOICES, "voices", Unit::Plain)
                    .on_hover_text("How many on each side");
            }
            desk.knob(ui, ids.time, "delay", Unit::Ms);
            desk.knob(ui, ids.depth, "depth", Unit::Ms);
            desk.knob(ui, ids.feedback, "feedback", Unit::Percent)
                .on_hover_text("Round again; under nothing it comes back upside down");
        });
        desk.section(ui, "Movement", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, ids.shape, "shape", 74.0);
                desk.switch(ui, ids.sync, "Sync")
                    .on_hover_text("Keep time with the song");
            });
            match desk.is_on(ids.sync) {
                true => desk.choice(ui, ids.division, "rate", 58.0),
                false => {
                    desk.knob(ui, ids.rate, "rate", Unit::Hz);
                }
            }
            desk.knob(ui, ids.apart, "apart", Unit::Degrees)
                .on_hover_text("How far the right side is behind the left");
        });
        desk.section(ui, "Output", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, ids.low, "low cut", Unit::Hz)
                .on_hover_text("Keep the bottom out of the copies");
            desk.knob(ui, ids.high, "high cut", Unit::Hz);
            desk.knob(ui, ids.width, "width", Unit::Percent);
            desk.knob(ui, ids.mix, "mix", Unit::Percent);
        });
    });
}
