//! **The transient shaper's face**: one hit, and the sound going by.
//!
//! On the left is a hit as it might come in and what is made of it, by the same
//! sums as are done to the sound: the beginning is dragged up or down, and so is
//! the tail. In two, there is one for what is high and one for what is low. On
//! the right are the last few seconds, before and after, and over them how far
//! it was turned.

use applause_session::effects::transient::law::{self, Set};
use applause_session::effects::transient::{Transient as T, FLOOR, MOST, READINGS};
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Stroke, Ui};

use super::controls::small;
use super::desk::{Desk, Unit};
use super::plot::{self, Levels};
use super::signal::{Heard, Live};
use super::strip::Strip;
use super::{Head, GAP};
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 764.0;
const HEIGHT: f32 = 226.0;
/// How wide the hit is drawn.
const HIT: f32 = 252.0;
/// The levels round it, in dB.
const TOP: f32 = 24.0;
const BOTTOM: f32 = -48.0;
/// How long it is, in seconds, and how many levels a second it is worked out
/// from.
const LONG: f32 = 0.6;
const RATE: f32 = 4_000.0;
/// How far back the sound goes, in seconds.
const BACK: f32 = 3.0;
/// The gains drawn over it, either way, in dB.
const SPAN: f32 = 18.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

#[derive(Default)]
pub struct State {}

/// One of the two hits: whose knobs it is, its name if it needs one, and its
/// colour.
#[derive(Clone, Copy)]
struct Hit {
    attack: u32,
    sustain: u32,
    name: &'static str,
    colour: Color32,
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    _: &mut super::State,
    _: &Heard,
) {
    let apart = desk.is_on(T::WORKS_ON);
    let low = Hit {
        attack: T::ATTACK,
        sustain: T::SUSTAIN,
        name: if apart { "low" } else { "" },
        colour: desk.accent,
    };
    let high = Hit {
        attack: T::HIGH_ATTACK,
        sustain: T::HIGH_SUSTAIN,
        name: "high",
        colour: theme::text(),
    };
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(whole);
    let one = Rect::from_min_size(whole.min, vec2(HIT.min(whole.width() / 2.0), HEIGHT));
    let all = Rect::from_min_max(pos2(one.max.x + GAP, whole.min.y), whole.max);
    for rect in [one, all] {
        plot::sink(&p, rect);
    }
    let foot = plot::GUTTER.y;
    let inside = Rect::from_min_max(one.min, one.max - vec2(0.0, foot));
    match apart {
        false => hit(desk, ui, low, inside),
        true => {
            let (above, under) = inside.split_top_bottom_at_fraction(0.5);
            hit(desk, ui, high, above);
            hit(desk, ui, low, under);
            p.hline(
                one.x_range(),
                under.min.y,
                Stroke::new(1.0, theme::grid_bar()),
            );
        }
    }
    times(&p, inside);
    history(
        desk,
        ui,
        live,
        &[low, high][..if apart { 2 } else { 1 }],
        all,
    );
    for rect in [one, all] {
        plot::rim(&p, rect);
    }

    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        shape(desk, ui, apart);
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        rest(desk, ui, apart);
    });
}

/// How far along the picture of a hit `t` seconds are: the beginning is over in
/// a fiftieth of it, and is what matters.
fn along(t: f32) -> f32 {
    (t / LONG).max(0.0).sqrt()
}

fn times(p: &egui::Painter, rect: Rect) {
    for (t, name) in [
        (0.01, "10 ms"),
        (0.05, "50"),
        (0.1, "100"),
        (0.2, "200"),
        (0.4, "400"),
    ] {
        let x = rect.min.x + along(t) * rect.width();
        p.vline(x, rect.y_range(), plot::rule());
        let at = pos2(x, rect.max.y + 1.0);
        small(p, at, Align2::CENTER_TOP, name, theme::text_dim());
    }
}

/// A hit as loud as it gets in three milliseconds, and 60 dB down in half a
/// second: its level in dB at each of the points it is worked out from.
fn level(k: usize) -> f32 {
    let t = k as f32 / RATE;
    let rise = 20.0 * (t / 0.003).clamp(1e-3, 1.0).log10();
    rise - 120.0 * (t - 0.003).max(0.0)
}

fn hit(desk: &mut Desk<'_, '_>, ui: &mut Ui, hit: Hit, rect: Rect) {
    let p = ui.painter_at(rect);
    let up = Levels {
        rect,
        top: TOP,
        bottom: BOTTOM,
    };
    let step = if rect.height() > 150.0 { 12.0 } else { 24.0 };
    up.grid(&p, step);
    for db in up.steps(step) {
        let at = pos2(rect.max.x - 4.0, up.y(db));
        small(
            &p,
            at,
            Align2::RIGHT_CENTER,
            &format!("{db:.0}"),
            theme::text_dim(),
        );
    }
    if !hit.name.is_empty() {
        let at = rect.min + vec2(7.0, 5.0);
        small(&p, at, Align2::LEFT_TOP, hit.name, hit.colour);
    }

    let set = Set {
        attack_ms: desk.value(T::ATTACK_MS),
        sustain_ms: desk.value(T::SUSTAIN_MS),
        sensitivity: desk.value(T::SENSITIVITY) / 100.0,
        quiet_db: desk.value(T::QUIET),
    };
    let levels: Vec<f32> = (0..(LONG * RATE) as usize).map(level).collect();
    let peaks: Vec<f32> = levels.iter().map(|db| 10f32.powf(db / 20.0)).collect();
    let (attack, sustain) = (desk.value(hit.attack), desk.value(hit.sustain));
    let gains = law::picture(&set, attack, sustain, &peaks, RATE);

    let x = |k: usize| rect.min.x + along(k as f32 / RATE) * rect.width();
    let points = |after: bool| -> Vec<Pos2> {
        let each = levels.iter().zip(&gains).enumerate();
        // As many as there are pixels, and no more, once they are close.
        let far = each.filter(|(k, _)| *k < 80 || k % 12 == 0);
        far.map(|(k, (db, gain))| pos2(x(k), up.y(db + if after { *gain } else { 0.0 })))
            .collect()
    };
    let grey = theme::text_dim();
    let was = points(false);
    plot::area(&p, &was, rect.max.y, grey.gamma_multiply(0.22));
    plot::line(&p, was, Stroke::new(1.0, grey.gamma_multiply(0.8)));
    let is = points(true);
    plot::area(&p, &is, rect.max.y, hit.colour.gamma_multiply(0.12));
    plot::line(&p, is, Stroke::new(2.0, hit.colour));

    // Each handle is where its knob does the most, and is dragged by as much as
    // is done there.
    let alone = |a: f32, s: f32| law::picture(&set, a, s, &peaks, RATE);
    let begins = most(&alone(1.0, 0.0), (0.003 * RATE) as usize);
    let dies = most(&alone(0.0, 1.0), (0.25 * RATE) as usize);
    for ((k, part), id, v, name) in [
        (begins, hit.attack, attack, "attack"),
        (dies, hit.sustain, sustain, "sustain"),
    ] {
        let at = pos2(x(k).max(rect.min.x + 8.0), up.y(levels[k] + gains[k]));
        let at = at.clamp(rect.min + vec2(8.0, 8.0), rect.max - vec2(8.0, 8.0));
        let named = match hit.name {
            "" => format!("{name} handle"),
            which => format!("{which} {name} handle"),
        };
        let (resp, to) = desk.handle(ui, &p, &named, at, desk.id(id).with("node"));
        if let Some(to) = to {
            let by = (at.y - to.y) / rect.height() * (TOP - BOTTOM) / part.max(0.2);
            desk.drag(ui, &resp, resp.id, &[(id, (v + by).clamp(-MOST, MOST))]);
        }
        if resp.twice() {
            desk.reset(ui, id);
        }
        if resp.hovered() || resp.dragged() {
            let says = format!("{name} {v:+.1}");
            let side = if at.x > rect.center().x {
                Align2::RIGHT_BOTTOM
            } else {
                Align2::LEFT_BOTTOM
            };
            small(&p, at + vec2(0.0, -9.0), side, &says, theme::text());
        }
    }
}

/// Where from `from` on a decibel asked for does the most, and how much of it
/// that is. A tail is taken hold of in the middle of what can be seen of it.
fn most(gains: &[f32], from: usize) -> (usize, f32) {
    let to = (0.32 * RATE) as usize;
    let mut at = (from, gains[from]);
    for (k, gain) in gains.iter().enumerate().take(to).skip(from) {
        if *gain > at.1 + 0.02 {
            at = (k, *gain);
        }
    }
    at
}

/// What of a reading is drawn: the loudest in and out, and how far each of the
/// two was turned.
const IN: usize = 0;
const OUT: usize = 1;
const TURNED: usize = 2;

fn history(desk: &Desk<'_, '_>, ui: &Ui, live: &mut Live, hits: &[Hit], whole: Rect) {
    let p = ui.painter_at(whole);
    let rect = Rect::from_min_max(whole.min, whole.max - plot::GUTTER);
    let up = Levels::either(rect, SPAN);
    up.grid(&p, 6.0);
    up.names(&p, 6.0, true);
    let strip = Strip {
        rect,
        seconds: BACK,
        readings: READINGS,
    };
    strip.times(&p);
    live.settles = strip.settles();
    let moments = strip.moments(&live.told, [FLOOR, FLOOR, 0.0, 0.0], |m, row| {
        if let &[fed, out, low, high] = row {
            m[IN] = m[IN].max(fed);
            m[OUT] = m[OUT].max(out);
            for (m, x) in m[TURNED..].iter_mut().zip([low, high]) {
                *m = if x.abs() > m.abs() { x } else { *m };
            }
        }
    });

    // As a wave about the middle, as large as there is room for by whole
    // halvings, so that it does not breathe.
    let loudest = moments
        .rows()
        .iter()
        .fold(-30.0f32, |m, r| m.max(r[IN]).max(r[OUT]));
    let full = 6.02 * (loudest / 6.02).ceil();
    let half = rect.height() / 2.0 - 4.0;
    let middle = rect.center().y;
    let tall = |db: f32| half * 10f32.powf((db - full) / 20.0).min(1.0);
    let wave = |of: usize, colour: Color32| {
        moments.fill(&p, colour, |m| {
            let tall = if m[of] > FLOOR { tall(m[of]) } else { 0.0 };
            (middle - tall, middle + tall)
        });
    };
    wave(IN, theme::text_dim().gamma_multiply(0.45));
    wave(OUT, desk.accent.gamma_multiply(0.40));
    p.hline(rect.x_range(), middle, plot::rule());

    let mut x = rect.min.x + 6.0;
    for (k, hit) in hits.iter().enumerate() {
        let line = moments.line(|m| up.y(m[TURNED + k].clamp(-SPAN, SPAN)));
        if !line.is_empty() {
            plot::line(&p, line, Stroke::new(1.6, hit.colour));
        }
        if !hit.name.is_empty() {
            let at = pos2(x, rect.min.y + 4.0);
            x = small(&p, at, Align2::LEFT_TOP, hit.name, hit.colour).max.x + 8.0;
        }
    }
    let at = pos2(rect.max.x - 6.0, rect.min.y + 4.0);
    let after = small(&p, at, Align2::RIGHT_TOP, "after", desk.accent);
    let at = pos2(after.min.x - 8.0, at.y);
    small(&p, at, Align2::RIGHT_TOP, "before", theme::text_dim());
}

/// How much, and how it is told apart.
fn shape(desk: &mut Desk<'_, '_>, ui: &mut Ui, apart: bool) {
    let title = if apart { "What is low" } else { "Shape" };
    desk.section(ui, title, |desk, ui| {
        desk.knob(ui, T::ATTACK, "attack", Unit::Db);
        desk.knob(ui, T::SUSTAIN, "sustain", Unit::Db);
    });
    desk.section(ui, "Works on", |desk, ui| {
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.pills(ui, T::WORKS_ON, &["All of it", "Low and high"]);
        });
        let was = std::mem::replace(&mut desk.dim, !apart);
        desk.knob(ui, T::SPLIT, "split", Unit::Hz);
        desk.dim = was;
    });
    desk.section(ui, "What is high", |desk, ui| {
        let was = std::mem::replace(&mut desk.dim, !apart);
        desk.knob(ui, T::HIGH_ATTACK, "attack", Unit::Db);
        desk.knob(ui, T::HIGH_SUSTAIN, "sustain", Unit::Db);
        desk.dim = was;
    });
    desk.section(ui, "What counts", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, T::ATTACK_MS, "attack", Unit::Ms)
            .on_hover_text("How long a beginning is");
        desk.knob(ui, T::SUSTAIN_MS, "sustain", Unit::Ms)
            .on_hover_text("How slow a tail may be and still count as one");
        desk.knob(ui, T::SENSITIVITY, "sensitivity", Unit::Share)
            .on_hover_text("How small a change is shaped as much as a large one");
    });
}

/// What it goes by, and what is done with the result.
fn rest(desk: &mut Desk<'_, '_>, ui: &mut Ui, apart: bool) {
    desk.section(ui, "What it hears", |desk, ui| {
        let was = std::mem::replace(&mut desk.dim, apart);
        desk.knob(ui, T::LISTENS_FROM, "low cut", Unit::Hz)
            .on_hover_text("For what it goes by, not for what is heard");
        desk.knob(ui, T::LISTENS_TO, "high cut", Unit::Hz)
            .on_hover_text("For what it goes by, not for what is heard");
        desk.dim = was;
        desk.knob(ui, T::QUIET, "lets be", Unit::Db)
            .on_hover_text("What is under this level is not shaped");
        desk.knob(ui, T::LINK, "link", Unit::Share)
            .on_hover_text("How much both sides are turned together");
    });
    desk.section(ui, "Out", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, T::OUTPUT, "output", Unit::Db);
        desk.knob(ui, T::MIX, "mix", Unit::Share);
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.switch(ui, T::CLIP, "Clip")
                .on_hover_text("Round off what comes out over this");
            desk.switch(ui, T::CLEAN, "Oversample").on_hover_text(
                "Clip without false tones, but four samples late, \
                 and loud parts can go slightly over the level",
            );
        });
        desk.knob(ui, T::CLIP_AT, "clip at", Unit::Db);
    });
}
