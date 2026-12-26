//! **The limiter's face**: the last few seconds, and how loud it all is.
//!
//! What went in is drawn as it came, before any gain, with the line it is taken
//! down at: turning the gain up is pulling that line down. What came out is in
//! front of it, under the ceiling. From the top hangs how far it was turned
//! down, on the same scale. On the right are the numbers a master is judged by,
//! and a button that begins them again.

use applause_session::effects::limiter::{Limiter as L, FLOOR, READINGS};
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Shape, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot::{self, Levels};
use super::signal::{Heard, Live};
use super::strip::{tag, Strip};
use super::{Head, GAP};
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 836.0;
const HEIGHT: f32 = 226.0;
/// The numbers beside the picture.
const NUMBERS: f32 = 158.0;
/// The levels drawn, in dB: a peak is let be over the top of the scale.
const TOP: f32 = 3.0;
const BOTTOM: f32 = -33.0;
const STEP: f32 = 6.0;
/// How far back the picture goes, in seconds.
const BACK: f32 = 6.0;
/// The meter at the end of it.
const METER: f32 = 8.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

#[derive(Default)]
pub struct State {
    /// How often the numbers were asked to begin again.
    again: u32,
}

/// What of a reading is drawn: the loudest in and out, the furthest down, and
/// what the soft clip took.
const IN: usize = 0;
const OUT: usize = 1;
const DOWN: usize = 2;
const CLIPPED: usize = 3;

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(whole);
    let numbers = Rect::from_min_max(pos2(whole.max.x - NUMBERS, whole.min.y), whole.max);
    let picture = Rect::from_min_max(whole.min, pos2(numbers.min.x - GAP, whole.max.y));
    for rect in [picture, numbers] {
        plot::sink(&p, rect);
    }
    history(desk, ui, live, picture);
    plot::rim(&p, picture);
    loudness(desk, ui, live, &mut state.limiter, numbers);
    plot::rim(&p, numbers);

    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        knobs(desk, ui);
    });
}

/// The last few seconds, with the two lines to drag.
fn history(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live, whole: Rect) {
    let p = ui.painter_at(whole);
    let rect = Rect::from_min_max(
        whole.min,
        whole.max - vec2(plot::GUTTER.x + METER + 6.0, plot::GUTTER.y),
    );
    let up = Levels {
        rect,
        top: TOP,
        bottom: BOTTOM,
    };
    up.grid(&p, STEP);
    up.names(&p, STEP, false);
    let strip = Strip {
        rect,
        seconds: BACK,
        readings: READINGS,
    };
    strip.times(&p);
    live.settles = strip.settles();

    let none = [FLOOR, FLOOR, 0.0, 0.0];
    let moments = strip.moments(&live.told, none, |m, row| {
        if let &[fed, out, l, r, clip, ..] = row {
            m[IN] = m[IN].max(fed);
            m[OUT] = m[OUT].max(out);
            m[DOWN] = m[DOWN].min(l).min(r);
            m[CLIPPED] = m[CLIPPED].min(clip);
        }
    });
    let grey = theme::text_dim();
    let floor = rect.max.y;
    let level = |db: f32| up.y(db.min(TOP)).min(floor);
    moments.fill(&p, grey.gamma_multiply(0.24), |m| (level(m[IN]), floor));
    moments.fill(&p, grey.gamma_multiply(0.42), |m| (level(m[OUT]), floor));
    // What was taken, from the top: as far down as it was turned.
    let top = rect.min.y;
    let hangs = |db: f32| top + up.y(db) - up.y(0.0);
    moments.fill(&p, desk.accent.gamma_multiply(0.30), |m| {
        (top, hangs(m[DOWN]))
    });
    if desk.is_on(L::CLIP) {
        // And under that, what the soft clip took before it.
        let clips = theme::meter_clip().gamma_multiply(0.55);
        moments.fill(&p, clips, |m| (hangs(m[DOWN]), hangs(m[DOWN] + m[CLIPPED])));
    }
    let line = moments.line(|m| hangs(m[DOWN]));
    if !line.is_empty() {
        plot::line(&p, line, Stroke::new(1.5, desk.accent));
    }

    lines(desk, ui, &p, &up);

    // How far down it is now, and the most it has been in what is drawn.
    let meter = Rect::from_min_max(
        pos2(whole.max.x - METER - 5.0, rect.min.y + 5.0),
        pos2(whole.max.x - 5.0, rect.max.y),
    );
    let now = live.told.last().map_or(0.0, |r| r[2].min(r[3]));
    let most = moments.rows().iter().fold(0.0f32, |m, r| m.min(r[DOWN]));
    let part = |db: f32| (db / (BOTTOM - TOP)).min(1.0);
    p.rect_filled(meter, 2.0, theme::slot());
    plot::fill_down(&p, meter, part(now), desk.accent);
    if most < -0.05 {
        let y = meter.min.y + part(most) * meter.height();
        p.hline(meter.x_range(), y, Stroke::new(1.5, theme::text()));
        let at = pos2(whole.max.x - 4.0, rect.max.y + 1.0);
        small(
            &p,
            at,
            Align2::RIGHT_TOP,
            &format!("{most:.1}"),
            theme::text(),
        );
    }
}

/// The level it is taken down at, on the left and across what went in; and the
/// ceiling, on the right and across what came out.
fn lines(desk: &mut Desk<'_, '_>, ui: &Ui, p: &egui::Painter, up: &Levels) {
    let rect = up.rect;
    let (gain, ceiling) = (desk.value(L::GAIN), desk.value(L::CEILING));
    let line = |y: f32, colour| {
        p.extend(Shape::dashed_line(
            &[pos2(rect.min.x, y), pos2(rect.max.x, y)],
            Stroke::new(1.0, colour),
            4.0,
            4.0,
        ));
    };
    let from = up.y((ceiling - gain).max(BOTTOM));
    let to = up.y(ceiling);
    line(from, desk.accent.gamma_multiply(0.85));
    p.hline(
        rect.x_range(),
        to,
        Stroke::new(1.0, theme::text().gamma_multiply(0.7)),
    );

    // The names stand clear of one another where the lines are close.
    let name = |x: f32, y: f32, align: Align2, text: &str, colour| {
        let at = pos2(x, y + if y > rect.max.y - 16.0 { -13.0 } else { 2.0 });
        tag(p, at, align, text, colour);
    };
    let x = rect.min.x + 12.0;
    let taken = format!("taken from {:.1}", ceiling - gain);
    name(x + 11.0, from, Align2::LEFT_TOP, &taken, desk.accent);
    let (resp, moved) = desk.handle(
        ui,
        p,
        "gain line",
        pos2(x, from),
        desk.id(L::GAIN).with("line"),
    );
    if let Some(moved) = moved {
        let info = desk.info(L::GAIN);
        let gain = (ceiling - up.db(moved.y)).clamp(info.min, info.max);
        desk.drag(ui, &resp, resp.id, &[(L::GAIN, gain)]);
    }
    if resp.twice() {
        desk.reset(ui, L::GAIN);
    }
    resp.on_hover_text("What is over this is taken: down is more gain");

    let x = rect.max.x - 12.0;
    let top = format!("ceiling {ceiling:.1}");
    name(x - 11.0, to, Align2::RIGHT_TOP, &top, theme::text());
    let id = desk.id(L::CEILING).with("line");
    let (resp, moved) = desk.handle(ui, p, "ceiling line", pos2(x, to), id);
    if let Some(moved) = moved {
        let info = desk.info(L::CEILING);
        let v = up.db(moved.y).clamp(info.min, info.max);
        desk.drag(ui, &resp, resp.id, &[(L::CEILING, v)]);
    }
    if resp.twice() {
        desk.reset(ui, L::CEILING);
    }
    resp.on_hover_text("Nothing comes out over this, between the samples either");
}

/// How loud it is.
fn loudness(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &mut Live, state: &mut State, rect: Rect) {
    let p = ui.painter_at(rect);
    let last = live.told.last().map(|r| [r[5], r[6], r[7]]);
    let said = |v: Option<f32>, least: f32, unit: &str| match v {
        Some(v) if v > least => (format!("{v:.1}"), unit.to_owned()),
        _ => ("–".to_owned(), unit.to_owned()),
    };
    let ceiling = desk.value(L::CEILING);
    let rows = [
        (
            "the last 3 s",
            said(last.map(|l| l[0]), -69.0, "LUFS"),
            false,
        ),
        (
            "since it began",
            said(last.map(|l| l[1]), -69.0, "LUFS"),
            false,
        ),
        (
            "highest",
            said(last.map(|l| l[2]), FLOOR, "dBTP"),
            // A listening switch is over the ceiling as it likes.
            last.is_some_and(|l| l[2] > ceiling + 0.5),
        ),
    ];
    let left = rect.min.x + 10.0;
    let right = rect.max.x - 10.0;
    let mut y = rect.min.y + 8.0;
    for (name, (number, unit), hot) in rows {
        small(&p, pos2(left, y), Align2::LEFT_TOP, name, theme::text_dim());
        let ink = if hot {
            theme::meter_clip()
        } else {
            theme::text()
        };
        let foot = pos2(right - 32.0, y + 39.0);
        p.text(
            foot,
            Align2::RIGHT_BOTTOM,
            number,
            FontId::proportional(24.0),
            ink,
        );
        let at = pos2(right, y + 35.0);
        small(&p, at, Align2::RIGHT_BOTTOM, &unit, theme::text_dim());
        y += 55.0;
        p.hline(left..=right, y - 6.0, plot::rule());
    }
    let button = Rect::from_min_max(pos2(left, rect.max.y - 34.0), rect.max - vec2(10.0, 8.0));
    let id = desk.id_of("begin again");
    let mut foot = ui.new_child(egui::UiBuilder::new().max_rect(button));
    let resp = desk.lamp(&mut foot, id, "Begin again", false);
    crate::a11y::button(&resp, "measure loudness from now");
    if resp.clicked() {
        state.again = state.again.wrapping_add(1);
    }
    resp.on_hover_text("Measure from now: the loudness since it began, and the highest");
    live.ask = state.again;
}

fn knobs(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    desk.section(ui, "Level", |desk, ui| {
        desk.knob(ui, L::GAIN, "gain", Unit::Db);
        desk.knob(ui, L::CEILING, "ceiling", Unit::Db);
    });
    desk.section(ui, "How", |desk, ui| {
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.pills(ui, L::CHARACTER, &L::CHARACTERS);
            let does = match desk.value(L::CHARACTER).round() as usize {
                0 => "gently, all of it together",
                1 => "a short dip for a drum",
                _ => "hardly longer than the peak",
            };
            ui.add_space(4.0);
            ui.label(egui::RichText::new(does).size(10.0).color(theme::text_dim()));
        });
        desk.knob(ui, L::AHEAD, "look-ahead", Unit::Ms);
        desk.knob(ui, L::RELEASE, "release", Unit::Ms);
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.switch(ui, L::AUTO, "Auto").on_hover_text(
                "Let go quickly after a single peak and slowly after many: the release says how slowly",
            );
        });
        desk.knob(ui, L::LINK, "link", Unit::Share)
            .on_hover_text("How much both sides are turned down together");
    });
    desk.section(ui, "Soft clip", |desk, ui| {
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.switch(ui, L::CLIP, "On").on_hover_text(
                "Round the highest peaks off first, so that there is less to turn down",
            );
        });
        desk.knob(ui, L::CLIP_OVER, "over", Unit::Span)
            .on_hover_text("How far over the ceiling a peak may be before it is clipped");
    });
    desk.section(ui, "Hear", |desk, ui| {
        ui.set_min_width(ui.available_width());
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.switch(ui, L::LISTEN, "What is taken")
                .on_hover_text("Hear only what the limiter takes away");
            desk.switch(ui, L::MATCH, "At the level it was").on_hover_text(
                "Turn the result down by the gain, to compare it with what came in and not be fooled by louder",
            );
        });
    });
}
