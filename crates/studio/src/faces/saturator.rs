//! **The saturator's face**: the curve, and what it adds.
//!
//! On the left the curve itself, what comes out for what goes in, with as much
//! of it lit as the sound is using now: inside the straight part it is as it
//! was, and round the bend it is not. On the right the two spectra, where the
//! overtones stand clear of the line of what went in.

use applause_session::effects::saturator::{give_back, Curve};
use applause_session::effects::Saturator as S;
use egui::{pos2, vec2, Align2, Rect, Sense, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot::{self, Pitches};
use super::signal::{Heard, Live};
use super::{spectra, GAP};
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 700.0;
const HEIGHT: f32 = 214.0;
/// How long the sound is looked back over for how far up the curve it goes, in
/// seconds.
const LATELY: f32 = 0.06;

#[derive(Default)]
pub struct State {
    top: spectra::Top,
}

/// What comes out for what goes in, as it is set now.
struct Bend {
    curve: Curve,
    drive: f32,
    mix: f32,
    /// What the bent part is turned down by, and then everything.
    auto: f32,
    gain: f32,
}

impl Bend {
    fn of(&self, x: f32) -> f32 {
        ((1.0 - self.mix) * x + self.mix * self.auto * self.curve.bend(x * self.drive)) * self.gain
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.saturator;
    spectra::listen(live, heard, 0.12);
    state.top.follow(live);

    let (whole, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    crate::a11y::button(&resp, "The curve and what it adds");
    let p = ui.painter_at(whole);
    let square = Rect::from_min_size(whole.min, vec2(HEIGHT, HEIGHT));
    let wide = Rect::from_min_max(pos2(square.max.x + GAP, whole.min.y), whole.max);
    for rect in [square, wide] {
        plot::sink(&p, rect);
    }
    curve(desk, ui, live, heard, square);
    added(desk, ui, live, state, wide);
    for rect in [square, wide] {
        plot::rim(&p, rect);
    }

    ui.add_space(GAP);
    controls(desk, ui);
}

fn curve(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &Live, heard: &Heard, rect: Rect) {
    let p = ui.painter_at(rect);
    let drive = desk.value(S::DRIVE);
    let curve = Curve::at(desk.value(S::CURVE));
    let auto = match desk.is_on(S::AUTO) {
        true => give_back(curve, drive),
        false => 1.0,
    };
    let bend = Bend {
        curve,
        drive,
        mix: desk.value(S::MIX),
        auto,
        gain: 10f32.powf(desk.value(S::OUTPUT) / 20.0),
    };
    let (middle, half) = (rect.center(), rect.width() / 2.0);
    let at = |x: f32, y: f32| pos2(middle.x + x * half, middle.y - y * half);
    for k in [-0.5, 0.5] {
        p.vline(at(k, 0.0).x, rect.y_range(), plot::rule());
        p.hline(rect.x_range(), at(0.0, k).y, plot::rule());
    }
    let axis = Stroke::new(1.0, theme::grid());
    p.vline(middle.x, rect.y_range(), axis);
    p.hline(rect.x_range(), middle.y, axis);
    let even = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.35));
    p.line_segment([rect.left_bottom(), rect.right_top()], even);

    const POINTS: usize = 96;
    let points = |from: f32, to: f32| -> Vec<_> {
        (0..=POINTS)
            .map(|k| from + (to - from) * k as f32 / POINTS as f32)
            .map(|x| at(x, bend.of(x)))
            .collect()
    };
    plot::line(
        &p,
        points(-1.0, 1.0),
        Stroke::new(1.5, desk.accent.gamma_multiply(0.55)),
    );
    // As much of it as the sound is on.
    if let Some(trail) = live.before.and_then(|b| heard.get(b)) {
        let now = trail.end();
        let from = now.saturating_sub((LATELY * heard.rate()) as u64);
        let (low, high) = trail.extent(from, now);
        let (low, high) = (low.clamp(-1.0, 0.0), high.clamp(0.0, 1.0));
        if high - low > 1e-3 {
            let used = Rect::from_x_y_ranges(at(low, 0.0).x..=at(high, 0.0).x, rect.y_range());
            p.rect_filled(used, 0.0, theme::text().gamma_multiply(0.05));
            plot::line(&p, points(low, high), Stroke::new(2.5, desk.accent));
            for x in [low, high] {
                p.circle_filled(at(x, bend.of(x)), 3.0, theme::text());
            }
        }
    }
    let name = theme::text_dim();
    small(
        &p,
        rect.left_top() + vec2(6.0, 4.0),
        Align2::LEFT_TOP,
        "out",
        name,
    );
    small(
        &p,
        rect.right_bottom() - vec2(6.0, 4.0),
        Align2::RIGHT_BOTTOM,
        "in",
        name,
    );

    // Where the curve gives way is dragged along: closer in is more drive.
    let x = (1.0 / drive).clamp(0.05, 0.94);
    let id = desk.id(S::DRIVE).with("knee");
    let knee = at(x, bend.of(x).clamp(-0.94, 0.94));
    let (resp, to) = desk.handle(ui, &p, "drive handle", knee, id);
    if let Some(to) = to {
        let x = ((to.x - middle.x) / half).clamp(0.05, 1.0);
        desk.drag(ui, &resp, id, &[(S::DRIVE, (1.0 / x).clamp(1.0, 20.0))]);
    }
    if resp.twice() {
        desk.reset(ui, S::DRIVE);
    }
    resp.on_hover_text("Drag towards the middle: more drive");
}

fn added(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &Live, state: &State, whole: Rect) {
    let under = ui.painter_at(whole);
    let rect = Rect::from_min_max(whole.min, whole.max - vec2(0.0, plot::GUTTER.y));
    let p = ui.painter_at(rect);
    let across = Pitches { rect };
    across.grid(&p);
    across.names(&under);
    spectra::draw(&p, live, &across, &state.top.levels(&across));

    // Everything under this is left alone.
    let hz = desk.value(S::ABOVE);
    let x = across.x(hz).max(rect.min.x + 7.0);
    if hz > 20.5 {
        let alone = Rect::from_min_max(rect.min, pos2(x, rect.max.y));
        p.rect_filled(alone, 0.0, super::well().gamma_multiply(0.6));
        small(
            &p,
            pos2(x - 8.0, rect.min.y + 5.0),
            Align2::RIGHT_TOP,
            "as it was",
            theme::text_dim(),
        );
    }
    p.vline(
        x,
        rect.y_range(),
        Stroke::new(1.0, desk.accent.gamma_multiply(0.6)),
    );
    let id = desk.id(S::ABOVE).with("line");
    let (resp, to) = desk.handle(ui, &p, "only above handle", pos2(x, rect.center().y), id);
    if let Some(to) = to {
        let v = across.hz(to.x).clamp(20.0, 1_000.0);
        desk.drag(ui, &resp, id, &[(S::ABOVE, v)]);
    }
    if resp.twice() {
        desk.reset(ui, S::ABOVE);
    }
    resp.on_hover_text("Drag along: what is under this is left as it was");
}

fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Curve", |desk, ui| {
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.pills(ui, S::CURVE, &Curve::NAMES);
                desk.switch(ui, S::CLEAN, "Oversample").on_hover_text(
                    "Bend it at four times the rate: cleaner at the top, and more work",
                );
            });
            desk.knob(ui, S::DRIVE, "drive", Unit::Times);
            desk.knob(ui, S::ABOVE, "only above", Unit::Hz)
                .on_hover_text("What is under this is left as it was");
        });
        desk.section(ui, "Output", |desk, ui| {
            ui.set_min_width(ui.available_width());
            desk.knob(ui, S::TONE, "tone", Unit::Percent)
                .on_hover_text("Left darker, right brighter");
            desk.knob(ui, S::OUTPUT, "output", Unit::Db);
            desk.knob(ui, S::MIX, "mix", Unit::Percent);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, S::AUTO, "Auto gain")
                    .on_hover_text("Take off as much loudness as the drive adds");
            });
        });
    });
}
