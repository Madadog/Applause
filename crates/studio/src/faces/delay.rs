//! **The delay's face**: the echoes as they will come back.
//!
//! Time runs to the right from now. What was just played lies on it like tape
//! and moves away, and the echoes stand where it will be heard again: up for
//! the left, down for the right, as high as they are loud. The first is
//! dragged along to change the time, and the second up and down for how much
//! of each goes round again.
//!
//! On the way to a reverb each echo is drawn as wide as it is smeared, and
//! behind them is the tail they dissolve into.

use applause_session::effects::delay::{taps, Morph, Pattern, Settings, Tap, Wash, DIVISIONS};
use applause_session::effects::Delay as D;
use egui::epaint::Mesh;
use egui::{pos2, vec2, Align2, CornerRadius, Rect, Sense, Shape, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot;
use super::signal::{Heard, Live};
use super::GAP;
use crate::theme;
use crate::visualiser::plot::ribbon;

pub const WIDTH: f32 = 620.0;
const HEIGHT: f32 = 190.0;
const MORPHS: &str = "From echoes to a reverb: first they blur and leave a tail behind, then \
                      the tail takes over. The time is how big the room is, and the feedback \
                      how long it rings";
/// The quietest that is drawn, in dB.
const LEAST: f32 = -42.0;
/// Readings a second the delay gives of itself, at most.
const READINGS: f32 = 94.0;

/// How many seconds the picture is wide: one of a few, so that it does not
/// stretch under a hand.
const SPANS: [f32; 9] = [0.25, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 12.0];

#[derive(Default)]
pub struct State {
    span: f32,
    /// Something in the picture is being dragged.
    held: bool,
}

/// How high a level stands, from 0 to 1.
fn height(level: f32) -> f32 {
    (1.0 - 20.0 * level.abs().max(1e-6).log10() / LEAST).clamp(0.0, 1.0)
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.delay;
    let told = live.told.last().filter(|r| r.len() >= 5);
    let synced = desk.is_on(D::SYNC);
    let division = |id: u32| DIVISIONS[(desk.value(id) as usize).min(DIVISIONS.len() - 1)];
    // The tempo it is playing at, if it has said how long an echo is.
    let tempo = match told {
        Some(r) if synced && r[0] > 0.0 && r[0] < 5.9 => {
            division(D::DIVISION).1 * 60.0 / f64::from(r[0])
        }
        _ => desk.doc().tempo.bpm_at(0.0),
    };
    let times = D::times(|id| desk.value(id), tempo);
    let frozen = desk.is_on(D::FREEZE);
    let set = Settings {
        pattern: Pattern::at(desk.value(D::PATTERN)),
        feedback: if frozen { 1.0 } else { desk.value(D::FEEDBACK) },
        width: desk.value(D::WIDTH),
        morph: desk.value(D::MORPH),
    };
    let least = 10f32.powf(LEAST / 20.0);
    let echoes = taps(&set, times, least, 64);
    // As wide as without the morph, so that turning it does not change the
    // ruler under the hand.
    let plain = Settings { morph: 0.0, ..set };
    let lasts = taps(&plain, times, least, 9);
    if !state.held || state.span == 0.0 {
        let last = lasts.iter().map(|t| t.at).fold(0.0, f32::max);
        let want = (last * 1.08).max(times[0].max(times[1]) * 2.3);
        let fits = SPANS.into_iter().find(|s| *s >= want);
        state.span = fits.unwrap_or(SPANS[SPANS.len() - 1]);
    }
    let span = state.span;
    live.settles = (span * READINGS) as usize;

    let (whole, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    crate::a11y::button(&resp, "The echoes");
    let well = ui.painter_at(whole);
    plot::sink(&well, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - vec2(0.0, plot::GUTTER.y));
    let p = ui.painter_at(rect);
    // Room at the left for now, with the sound itself at it.
    let now = rect.min.x + 14.0;
    let x = |t: f32| now + t / span * (rect.max.x - now - 8.0);
    let middle = rect.center().y;
    let half = rect.height() / 2.0 - 10.0;

    let beat = if synced { 60.0 / tempo as f32 } else { 0.0 };
    ruler(&p, &well, rect, &x, span, beat);
    tape(&p, live, heard, rect, &x, span);
    p.hline(rect.x_range(), middle, Stroke::new(1.0, theme::grid_bar()));
    p.vline(
        now,
        rect.y_range(),
        Stroke::new(1.0, theme::text_dim().gamma_multiply(0.6)),
    );

    // Turned down while something plays, what is left of them is filled in.
    let ducked = told.map_or(1.0, |r| 10f32.powf(r[2] / 20.0));
    let accent = desk.accent;
    if set.morph > 0.0 {
        let wash = Wash::new(&set, times, least * 0.1, 64);
        let columns = (0..=160).map(|k| {
            let t = span * k as f32 / 160.0;
            // It swells up rather than being there at once.
            let tall = height(wash.at(t) * ducked) * half * (t / 0.05).min(1.0);
            (x(t), middle - tall, middle + tall)
        });
        let mut mesh = Mesh::default();
        ribbon(&mut mesh, columns, accent.gamma_multiply(0.22));
        p.add(Shape::mesh(mesh));
    }
    // How far each is smeared to either side, more each time round.
    let blur = Morph::at(set.morph).blur;
    let smeared = |at: f32| {
        let round = (at / times[0].max(times[1])).max(1.0);
        let far = (0.1f32).min(times[0].min(times[1]) * 0.6);
        (blur * far * round.sqrt() / span * (rect.max.x - now)).min(60.0)
    };
    for tap in echoes.iter().filter(|t| t.at <= span) {
        let at = x(tap.at);
        for (side, up) in tap.sides.into_iter().zip([-1.0, 1.0]) {
            let to = |level: f32| middle + up * height(level) * half;
            let bar =
                |level: f32| Rect::from_two_pos(pos2(at - 3.0, middle), pos2(at + 3.0, to(level)));
            let wide = smeared(tap.at);
            if wide > 0.5 && height(side) > 0.0 {
                let hill = (-8..=8i32).map(|k| {
                    let k = k as f32 / 8.0;
                    let y = middle + (to(side * ducked) - middle) * (1.0 - k * k);
                    (at + k * (wide + 3.0), y.min(middle), y.max(middle))
                });
                let mut mesh = Mesh::default();
                ribbon(&mut mesh, hill, accent.gamma_multiply(0.3));
                p.add(Shape::mesh(mesh));
            }
            if height(side) > 0.0 {
                p.rect_filled(bar(side), CornerRadius::same(2), accent.gamma_multiply(0.3));
                // What is smeared has no edge to light up.
                let lit = (0.45 + 0.55 * height(side)) * (1.0 - blur);
                p.rect_filled(
                    bar(side * ducked),
                    CornerRadius::same(2),
                    accent.gamma_multiply(lit),
                );
            }
        }
    }
    small(
        &well,
        pos2(rect.min.x + 4.0, rect.min.y + 2.0),
        Align2::LEFT_TOP,
        "L",
        theme::text_dim(),
    );
    small(
        &well,
        pos2(rect.min.x + 4.0, rect.max.y - 2.0),
        Align2::LEFT_BOTTOM,
        "R",
        theme::text_dim(),
    );
    if frozen {
        let at = pos2(rect.max.x - 6.0, rect.min.y + 4.0);
        small(&well, at, Align2::RIGHT_TOP, "held", accent);
    }
    state.held = handles(
        desk,
        ui,
        &p,
        &echoes,
        &set,
        times,
        tempo,
        |at, side| {
            let up = if side == 0 { -1.0 } else { 1.0 };
            let level = at.sides[side];
            pos2(x(at.at), middle + up * height(level) * half)
        },
        |to| {
            ((to.x - now) / (rect.max.x - now - 8.0) * span, {
                let part = (to.y - middle).abs() / half;
                10f32.powf((1.0 - part) * LEAST / 20.0)
            })
        },
    );
    plot::rim(&well, whole);

    ui.add_space(GAP);
    controls(desk, ui);
}

/// The two ends that are taken hold of. Whether one is.
#[allow(clippy::too_many_arguments)]
fn handles(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    p: &egui::Painter,
    echoes: &[Tap],
    set: &Settings,
    times: [f32; 2],
    tempo: f64,
    place: impl Fn(&Tap, usize) -> egui::Pos2,
    read: impl Fn(egui::Pos2) -> (f32, f32),
) -> bool {
    let mut held = false;
    let mut time = |desk: &mut Desk<'_, '_>,
                    name,
                    side: usize,
                    free: u32,
                    division: u32,
                    tap: &Tap,
                    before: f32| {
        let id = desk.id(free).with("echo");
        let (resp, to) = desk.handle(ui, p, name, place(tap, side), id);
        held |= resp.dragged();
        if let Some(to) = to {
            let seconds = (read(to).0 - before).max(0.005);
            let value = match desk.is_on(D::SYNC) {
                true => {
                    let off = |beats: f64| (beats * 60.0 / tempo / f64::from(seconds)).ln().abs();
                    let near = (0..DIVISIONS.len())
                        .min_by(|a, b| off(DIVISIONS[*a].1).total_cmp(&off(DIVISIONS[*b].1)));
                    (division, near.unwrap_or(0) as f32)
                }
                false => (free, seconds.clamp(0.01, 2.0)),
            };
            desk.drag(ui, &resp, id, &[value]);
        }
        resp.on_hover_text("Drag along for the time of an echo");
    };
    let tap = |at: f32| echoes.iter().find(|t| (t.at - at).abs() < 1e-4);
    let after = match set.pattern {
        // The right one waits for the left.
        Pattern::PingPong => times[0],
        _ => 0.0,
    };
    let first = tap(times[0]);
    if let Some(first) = first {
        time(desk, "echo time", 0, D::TIME, D::DIVISION, first, 0.0);
    }
    if let Some(tap) = tap(after + times[1]).filter(|_| desk.is_on(D::APART)) {
        time(
            desk,
            "right echo time",
            1,
            D::TIME_R,
            D::DIVISION_R,
            tap,
            after,
        );
    }
    // The first that has been round once.
    let side = (set.pattern != Pattern::Stereo) as usize;
    let again = tap(times[0] + times[side]).filter(|_| set.feedback < 1.0);
    if let (Some(first), Some(tap)) = (first, again) {
        let id = desk.id(D::FEEDBACK).with("echo");
        let (resp, to) = desk.handle(ui, p, "feedback handle", place(tap, side), id);
        held |= resp.dragged();
        if let Some(to) = to {
            let stays = Morph::at(set.morph).stays;
            let part = read(to).1 / (first.sides[0].abs() * stays).max(1e-3);
            desk.drag(ui, &resp, id, &[(D::FEEDBACK, part.clamp(0.0, 0.95))]);
        }
        resp.on_hover_text("Drag up or down for how much goes round again");
    }
    held
}

/// Beats, if it keeps time with the song, and otherwise seconds.
fn ruler(
    p: &egui::Painter,
    well: &egui::Painter,
    rect: Rect,
    x: &impl Fn(f32) -> f32,
    span: f32,
    beat: f32,
) {
    let y = rect.max.y + 1.0;
    let dim = theme::text_dim();
    let step = match beat > 0.0 {
        true => beat,
        false => {
            let steps = [0.05, 0.1, 0.25, 0.5, 1.0, 2.0];
            steps.into_iter().find(|s| span / s <= 8.0).unwrap_or(2.0)
        }
    };
    let many = (span / step) as usize;
    // Every so many have a name, so that names do not run together.
    let skip = many.div_ceil(12).max(1);
    for k in 1..=many {
        let at = k as f32 * step;
        p.vline(x(at), rect.y_range(), plot::rule());
        if k % skip != 0 {
            continue;
        }
        let name = match beat > 0.0 {
            true if k == 1 => "1 beat".into(),
            true => format!("{k}"),
            false if at < 1.0 => format!("{:.0} ms", at * 1000.0),
            false => format!("{at} s"),
        };
        small(well, pos2(x(at), y), Align2::CENTER_TOP, &name, dim);
    }
    if beat > 0.0 {
        for k in 0..many * 2 {
            let half = Stroke::new(1.0, theme::grid().gamma_multiply(0.35));
            p.vline(x((k as f32 + 0.5) * beat), rect.y_range(), half);
        }
    }
    small(well, pos2(x(0.0), y), Align2::CENTER_TOP, "now", dim);
}

/// What was played, each moment as far to the right as it is long ago.
fn tape(
    p: &egui::Painter,
    live: &Live,
    heard: &Heard,
    rect: Rect,
    x: &impl Fn(f32) -> f32,
    span: f32,
) {
    let Some(trail) = live.before.and_then(|at| heard.get(at)) else {
        return;
    };
    let now = trail.end();
    // Cut at fixed samples, so that it slides and does not boil.
    let step = ((span * heard.rate() / 240.0) as u64).max(64);
    let (middle, half) = (rect.center().y, rect.height() / 2.0 - 10.0);
    let first = now / step;
    let columns = (0..242u64).map_while(|k| {
        let from = first.checked_sub(k)? * step;
        let (low, high) = trail.extent(from, (from + step).min(now));
        let tall = height(low.abs().max(high.abs())) * half;
        let ago = now.saturating_sub(from + step / 2) as f32 / heard.rate();
        Some((x(ago), middle - tall, middle + tall))
    });
    let mut mesh = Mesh::default();
    ribbon(&mut mesh, columns, theme::text_dim().gamma_multiply(0.22));
    p.add(Shape::mesh(mesh));
}

fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let (synced, apart) = (desk.is_on(D::SYNC), desk.is_on(D::APART));
    let time =
        |desk: &mut Desk<'_, '_>, ui: &mut Ui, name: &str, free: u32, division: u32| match synced {
            true => desk.choice(ui, division, name, 62.0),
            false => {
                desk.knob(ui, free, name, Unit::Seconds);
            }
        };
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Time", |desk, ui| {
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, D::SYNC, "Sync")
                    .on_hover_text("Keep time with the song");
                desk.switch(ui, D::APART, "L / R")
                    .on_hover_text("Give the right side a time of its own");
            });
            time(
                desk,
                ui,
                if apart { "left" } else { "time" },
                D::TIME,
                D::DIVISION,
            );
            desk.dim = !apart;
            time(desk, ui, "right", D::TIME_R, D::DIVISION_R);
            desk.dim = false;
        });
        desk.section(ui, "Echoes", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.choice(ui, D::PATTERN, "pattern", 92.0);
            desk.knob(ui, D::FEEDBACK, "feedback", Unit::Percent);
            desk.knob(ui, D::WIDTH, "width", Unit::Percent);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, D::FREEZE, "Freeze")
                    .on_hover_text("Hold what is going round: nothing in, nothing lost");
            });
        });
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Each time round", |desk, ui| {
            desk.knob(ui, D::LOW_CUT, "low cut", Unit::Hz);
            desk.knob(ui, D::HIGH_CUT, "high cut", Unit::Hz);
            desk.knob(ui, D::DRIVE, "drive", Unit::Percent);
            desk.knob(ui, D::SWAY, "sway", Unit::Percent);
            desk.dim = desk.value(D::SWAY) == 0.0;
            desk.knob(ui, D::SWAY_RATE, "rate", Unit::Hz);
            desk.dim = false;
        });
        desk.section(ui, "Output", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, D::MORPH, "morph", Unit::Percent)
                .on_hover_text(MORPHS);
            desk.knob(ui, D::DUCK, "duck", Unit::Span)
                .on_hover_text("How far the echoes are turned down while something plays");
            desk.knob(ui, D::MIX, "mix", Unit::Percent);
        });
    });
}
