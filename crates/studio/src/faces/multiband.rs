//! **The multiband compressor's face**: the spectrum in its bands, and what one
//! of them does.
//!
//! In every band there is a line above which it is turned down and one below
//! which it is turned up, and between them where the sound in it is now: a grey
//! line at the level it came in at, and one in colour where it was put. The
//! crossovers between the bands are dragged sideways. Beside the picture is the
//! band that is picked, as what comes out for what goes in, and under it are
//! that band's knobs.

use applause_session::effects::multiband::law::{Law, FADES};
use applause_session::effects::multiband::split::BANDS;
use applause_session::effects::multiband::{
    crossovers, param, Field, Multiband as M, FLOOR, READINGS,
};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Shape, Stroke, Ui};

use super::controls::small;
use super::desk::{self, Desk, Unit};
use super::plot::{self, Levels, Pitches};
use super::signal::{Heard, Live};
use super::strip::tag;
use super::{spectra, Head, GAP};
use crate::clicks::Twice as _;
use crate::theme;

pub const WIDTH: f32 = 836.0;
const HEIGHT: f32 = 236.0;
/// The levels drawn, in dB.
const BOTTOM: f32 = -80.0;
const STEP: f32 = 20.0;
/// The strip over the bands with their names and switches.
const NAMES: f32 = 18.0;
/// The narrowest band that has its switches in it.
const ROOMY: f32 = 74.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

#[derive(Default)]
pub struct State {
    /// The band whose knobs are shown.
    pub band: usize,
    top: spectra::Top,
}

/// The bands as they are set.
struct Bands {
    n: usize,
    at: [f32; 3],
}

impl Bands {
    fn of(desk: &Desk<'_, '_>, rate: f32) -> Self {
        let four = desk.is_on(M::BANDS);
        let set = M::CROSS.map(|id| desk.value(id));
        Self {
            n: if four { 4 } else { 3 },
            at: crossovers(set, four, rate),
        }
    }

    /// Where band `k` is across the picture.
    fn across(&self, k: usize, across: &Pitches) -> (f32, f32) {
        let from = match k {
            0 => across.rect.min.x,
            _ => across.x(self.at[k - 1]),
        };
        let to = match k + 1 == self.n {
            true => across.rect.max.x,
            false => across.x(self.at[k]),
        };
        (from, to.min(across.rect.max.x))
    }
}

fn law(desk: &Desk<'_, '_>, band: usize) -> Law {
    let of = |field| desk.value(param(band, field));
    Law {
        down_from: of(Field::DownFrom),
        down_ratio: of(Field::DownRatio),
        up_from: of(Field::UpFrom),
        up_ratio: of(Field::UpRatio),
        knee: desk.value(M::KNEE),
        most: desk.value(M::MOST),
        floor: desk.value(M::QUIET),
    }
}

/// Whether anything of `band` is heard.
fn heard(desk: &Desk<'_, '_>, band: usize, bands: usize) -> bool {
    let on = |b, field| desk.is_on(param(b, field));
    let alone = (0..bands).any(|b| on(b, Field::Alone));
    !on(band, Field::Muted) && (!alone || on(band, Field::Alone))
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.multiband;
    let bands = Bands::of(desk, heard.rate());
    state.band = state.band.min(bands.n - 1);

    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    let p = ui.painter_at(whole);
    let square = HEIGHT - plot::GUTTER.y;
    let one = Rect::from_min_max(pos2(whole.max.x - square, whole.min.y), whole.max);
    let all = Rect::from_min_max(whole.min, pos2(one.min.x - GAP, whole.max.y));
    for rect in [all, one] {
        plot::sink(&p, rect);
    }
    picture(desk, ui, live, state, heard, &bands, all);
    let inside = Rect::from_min_size(one.min, vec2(square, square));
    transfer(desk, ui, live, state.band, inside);
    for rect in [all, one] {
        plot::rim(&p, rect);
    }
    live.settles = READINGS as usize / 2;

    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        band(desk, ui, state.band);
    });
    ui.add_space(GAP);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        together(desk, ui);
    });
}

/// All of the bands over the spectrum.
fn picture(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut State,
    sound: &Heard,
    bands: &Bands,
    whole: Rect,
) {
    let p = ui.painter_at(whole);
    let rect = Rect::from_min_max(whole.min + vec2(0.0, NAMES), whole.max - plot::GUTTER);
    let across = Pitches { rect };
    let up = Levels {
        rect,
        top: 0.0,
        bottom: BOTTOM,
    };
    across.grid(&p);
    across.names(&p);
    up.grid(&p, STEP);
    up.names(&p, STEP, false);

    spectra::listen(live, sound, 0.12);
    state.top.follow(live);
    spectra::draw(&p, live, &across, &state.top.levels(&across));

    for (k, now) in lately(live).into_iter().enumerate().take(bands.n) {
        let (from, to) = bands.across(k, &across);
        let region = Rect::from_x_y_ranges(from..=to, whole.min.y..=rect.max.y);
        let id = desk.id_of(("band", k));
        // Under the handles, which are over it.
        let resp = ui.interact(region, id, Sense::click());
        crate::a11y::toggle(&resp, format!("band {}", k + 1), state.band == k);
        if resp.clicked() {
            state.band = k;
        }
        let picked = state.band == k;
        let lit = match (picked, resp.hovered()) {
            (true, _) => 0.13,
            (false, true) => 0.07,
            _ => 0.0,
        };
        p.rect_filled(region, 0.0, desk.accent.gamma_multiply(lit));
        let on = heard(desk, k, bands.n);
        if !on {
            p.rect_filled(region, 0.0, super::well().gamma_multiply(0.7));
        }
        level(desk, &p, &up, (from, to), now, on);
        thresholds(desk, ui, &p, &up, k, (from, to), state);
        names(desk, ui, &p, k, (from, to), whole.min.y, picked);
    }
    for (k, &hz) in bands.at[..bands.n - 1].iter().enumerate() {
        crossover(desk, ui, &p, &across, k, hz, whole);
    }
}

/// How loud each band was at its loudest in the last fifth of a second, and how
/// far it was turned then: a drum is over before it can be seen.
fn lately(live: &Live) -> [(f32, f32); BANDS] {
    let mut out = [(FLOOR, 0.0); BANDS];
    for row in live.told.back(READINGS as usize / 5) {
        let (Some(levels), Some(turned)) = (row.get(..BANDS), row.get(BANDS..2 * BANDS)) else {
            continue;
        };
        for (out, now) in out.iter_mut().zip(levels.iter().zip(turned)) {
            if *now.0 >= out.0 {
                *out = (*now.0, *now.1);
            }
        }
    }
    out
}

/// Where the sound in a band is, and where it was put.
fn level(
    desk: &Desk<'_, '_>,
    p: &egui::Painter,
    up: &Levels,
    (from, to): (f32, f32),
    (level, turned): (f32, f32),
    on: bool,
) {
    if level <= BOTTOM {
        return;
    }
    let wide = from + 3.0..=to - 3.0;
    let (was, is) = (up.y(level), up.y(level + turned));
    let dim = if on { 1.0 } else { 0.4 };
    let gone = Rect::from_x_y_ranges(wide.clone(), was.min(is)..=was.max(is));
    p.rect_filled(gone, 0.0, desk.accent.gamma_multiply(0.30 * dim));
    let grey = theme::text().gamma_multiply(0.55 * dim);
    p.hline(wide.clone(), was, Stroke::new(1.5, grey));
    p.hline(wide, is, Stroke::new(2.5, desk.accent.gamma_multiply(dim)));
}

/// The two lines of a band, each with something to take hold of.
fn thresholds(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    p: &egui::Painter,
    up: &Levels,
    band: usize,
    (from, to): (f32, f32),
    state: &mut State,
) {
    let wide = to - from;
    let law = law(desk, band);
    let n = band + 1;
    let lines = [
        (
            Field::DownFrom,
            law.down_from,
            law.down_ratio,
            0.36,
            format!("band {n} down above"),
        ),
        (
            Field::UpFrom,
            law.up_from,
            law.up_ratio,
            0.64,
            format!("band {n} up below"),
        ),
    ];
    for (field, db, ratio, along, name) in lines {
        let y = up.y(db);
        // One that does nothing is only just there.
        let much = if ratio > 1.01 { 0.95 } else { 0.35 };
        let colour = desk.accent.gamma_multiply(much);
        let line = [pos2(from + 2.0, y), pos2(to - 2.0, y)];
        let stroke = Stroke::new(1.3, colour);
        if field == Field::DownFrom {
            p.line_segment(line, stroke);
        } else {
            p.extend(Shape::dashed_line(&line, stroke, 4.0, 3.0));
        }
        // Which way what is past it goes, and how far of it is left.
        let arrow = match field {
            Field::DownFrom => (Align2::CENTER_BOTTOM, -2.0, "down"),
            _ => (Align2::CENTER_TOP, 2.0, "up"),
        };
        let at = pos2(from + wide * along, y);
        if wide > ROOMY && ratio > 1.01 {
            let x = if along < 0.5 {
                from + wide * 0.72
            } else {
                from + wide * 0.28
            };
            let text = match ratio < 9.95 {
                true => format!("{} {ratio:.1}:1", arrow.2),
                false => format!("{} {ratio:.0}:1", arrow.2),
            };
            tag(p, pos2(x, y + arrow.1), arrow.0, &text, colour);
        }
        let id = desk.id(param(band, field)).with("line");
        let (resp, moved) = desk.handle(ui, p, &name, at, id);
        if resp.drag_started() || resp.clicked() {
            state.band = band;
        }
        if let Some(moved) = moved {
            let info = desk.info(param(band, field));
            let v = up.db(moved.y).clamp(info.min, info.max);
            desk.drag(ui, &resp, resp.id, &[(param(band, field), v)]);
        }
        if resp.twice() {
            desk.reset(ui, param(band, field));
        }
    }
}

/// A band's number and its three switches, over it.
fn names(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    p: &egui::Painter,
    band: usize,
    (from, to): (f32, f32),
    top: f32,
    picked: bool,
) {
    let strip = Rect::from_x_y_ranges(from..=to, top..=top + NAMES);
    let ink = if picked {
        theme::text()
    } else {
        theme::text_dim()
    };
    let at = pos2(from + 6.0, strip.center().y);
    small(p, at, Align2::LEFT_CENTER, &format!("{}", band + 1), ink);
    if to - from < ROOMY {
        return;
    }
    let mut x = to - 5.0;
    let each = [
        (Field::Bypassed, "B", "leave as it is"),
        (Field::Muted, "M", "mute"),
        (Field::Alone, "S", "hear alone"),
    ];
    for (field, letter, says) in each {
        let id = param(band, field);
        let on = desk.is_on(id);
        let rect = Rect::from_min_max(pos2(x - 14.0, top + 3.0), pos2(x, top + NAMES - 1.0));
        x -= 16.0;
        let resp = ui.interact(rect, desk.id(id).with("small"), Sense::click());
        crate::a11y::toggle(&resp, format!("band {} {says}", band + 1), on);
        let fill = match (on, resp.hovered()) {
            (true, _) => desk.accent,
            (_, true) => theme::row_focus(),
            _ => theme::slot(),
        };
        p.rect_filled(rect, CornerRadius::same(3), fill);
        let ink = if on {
            super::ink(desk.accent)
        } else {
            theme::text_dim()
        };
        small(p, rect.center(), Align2::CENTER_CENTER, letter, ink);
        if resp.clicked() {
            desk.set(&[(id, !on as u8 as f32)]);
        }
        resp.on_hover_text(says);
    }
}

/// The line between two bands.
fn crossover(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    p: &egui::Painter,
    across: &Pitches,
    k: usize,
    hz: f32,
    whole: Rect,
) {
    let x = across.x(hz);
    let id = M::CROSS[k];
    let foot = across.rect.max.y;
    let reach = Rect::from_x_y_ranges(x - 4.0..=x + 4.0, whole.min.y + NAMES..=foot - 14.0);
    let along = ui.interact(reach, desk.id(id).with("edge"), Sense::drag());
    let lit = along.hovered() || along.dragged();
    let colour: Color32 = if lit {
        theme::text()
    } else {
        theme::text_dim()
    };
    p.vline(
        x,
        whole.min.y..=foot,
        Stroke::new(if lit { 2.0 } else { 1.2 }, colour),
    );
    let at = pos2(x, foot - 8.0);
    let name = format!("crossover {} handle", k + 1);
    let (resp, moved) = desk.handle(ui, p, &name, at, desk.id(id).with("node"));
    let set = |desk: &mut Desk<'_, '_>, resp: &egui::Response, x: f32| {
        let info = desk.info(id);
        let hz = across.hz(x).clamp(info.min, info.max);
        desk.drag(ui, resp, resp.id, &[(id, hz)]);
    };
    if let Some(moved) = moved {
        set(desk, &resp, moved.x);
    }
    if along.dragged() {
        if let Some(at) = along.interact_pointer_pos() {
            set(desk, &along, at.x);
        }
    } else if along.drag_stopped() {
        crate::intent::end_drag(ui, along.id);
    }
    if resp.twice() {
        desk.reset(ui, id);
    }
    if lit || resp.hovered() || resp.dragged() {
        let at = pos2(x + 9.0, foot - 8.0);
        small(p, at, Align2::LEFT_CENTER, &desk::hz(hz), theme::text());
    }
    along.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
}

/// What comes out of the band that is picked for what goes in.
fn transfer(desk: &mut Desk<'_, '_>, ui: &mut Ui, live: &Live, band: usize, rect: Rect) {
    let under = ui.painter_at(rect.expand2(vec2(0.0, plot::GUTTER.y)));
    let p = ui.painter_at(rect);
    let law = law(desk, band);
    let up = Levels {
        rect,
        top: 0.0,
        bottom: BOTTOM,
    };
    let x = |db: f32| rect.min.x + (db - BOTTOM) / -BOTTOM * rect.width();
    up.grid(&p, STEP);
    for db in up.steps(STEP) {
        p.vline(x(db), rect.y_range(), plot::rule());
        let at = pos2(x(db), rect.max.y + 1.0);
        let name = format!("{db:.0}");
        small(&under, at, Align2::CENTER_TOP, &name, theme::text_dim());
    }
    let even = Stroke::new(1.0, theme::text_dim().gamma_multiply(0.35));
    p.line_segment([rect.left_bottom(), rect.right_top()], even);

    let much = match desk.is_on(param(band, Field::Bypassed)) {
        true => 0.0,
        false => desk.value(M::DEPTH) / 100.0,
    };
    let out = |level: f32| level + much * law.change(level);
    let points = (0..=160).map(|k| BOTTOM * (1.0 - k as f32 / 160.0));
    let curve: Vec<_> = points.map(|db| pos2(x(db), up.y(out(db)))).collect();
    plot::area(&p, &curve, rect.max.y, desk.accent.gamma_multiply(0.07));
    plot::line(&p, curve, Stroke::new(2.0, desk.accent));
    let name = format!("band {}", band + 1);
    let at = rect.min + vec2(7.0, 5.0);
    small(&p, at, Align2::LEFT_TOP, &name, theme::text());

    let (level, turned) = lately(live)[band];
    if level > BOTTOM {
        let at = pos2(x(level.min(0.0)), up.y(level.min(0.0) + turned));
        let faint = Stroke::new(1.0, theme::text().gamma_multiply(0.25));
        p.vline(at.x, at.y..=rect.max.y, faint);
        p.circle_filled(at, 4.0, theme::text());
    }

    // The far ends of the two slopes are how steep they are.
    let loud = pos2(
        rect.max.x - 7.0,
        up.y(out(0.0)).clamp(rect.min.y + 7.0, rect.max.y - 7.0),
    );
    let id = param(band, Field::DownRatio);
    let (resp, to) = desk.handle(ui, &p, "down ratio handle", loud, desk.id(id).with("node"));
    if let Some(to) = to {
        let v = ratio_for(-law.down_from, up.db(to.y) - law.down_from);
        desk.drag(ui, &resp, resp.id, &[(id, v.min(desk.info(id).max))]);
    }
    if resp.twice() {
        desk.reset(ui, id);
    }
    // As quiet as it is still turned up by the slope and not by the most.
    let steep = 1.0 - 1.0 / law.up_ratio;
    let under = match steep > 0.01 {
        true => (law.most / steep).min(24.0),
        false => 24.0,
    };
    let low = (law.up_from - under).max(BOTTOM + 4.0).max(law.floor);
    let quiet = pos2(
        x(low),
        up.y(out(low)).clamp(rect.min.y + 7.0, rect.max.y - 7.0),
    );
    let id = param(band, Field::UpRatio);
    let (resp, to) = desk.handle(ui, &p, "up ratio handle", quiet, desk.id(id).with("node"));
    if let Some(to) = to {
        let v = ratio_for(law.up_from - low, law.up_from - up.db(to.y));
        desk.drag(ui, &resp, resp.id, &[(id, v.min(desk.info(id).max))]);
    }
    if resp.twice() {
        desk.reset(ui, id);
    }
}

/// The ratio that leaves `left` dB of `all` past a line.
fn ratio_for(all: f32, left: f32) -> f32 {
    let all = all.max(1.0);
    (all / left.clamp(all / 100.0, all)).max(1.0)
}

/// The knobs of the band that is picked.
fn band(desk: &mut Desk<'_, '_>, ui: &mut Ui, k: usize) {
    let id = |field| param(k, field);
    let n = k + 1;
    desk.section(ui, &format!("Band {n}: what is loud"), |desk, ui| {
        desk.knob(ui, id(Field::DownFrom), "down above", Unit::Db);
        desk.knob(ui, id(Field::DownRatio), "ratio", Unit::Ratio);
    });
    desk.section(ui, "What is quiet", |desk, ui| {
        desk.knob(ui, id(Field::UpFrom), "up below", Unit::Db);
        desk.knob(ui, id(Field::UpRatio), "ratio", Unit::Ratio);
    });
    desk.section(ui, "Time", |desk, ui| {
        desk.knob(ui, id(Field::Attack), "attack", Unit::Ms);
        desk.knob(ui, id(Field::Release), "release", Unit::Ms);
    });
    desk.section(ui, &format!("Band {n} out"), |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, id(Field::Gain), "gain", Unit::Db);
        ui.vertical(|ui| {
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                desk.switch(ui, id(Field::Alone), "Alone");
                desk.switch(ui, id(Field::Muted), "Mute");
            });
            desk.switch(ui, id(Field::Bypassed), "Leave as it is")
                .on_hover_text("Hear this band as it came in, at its gain");
        });
    });
}

/// The knobs of all of them.
fn together(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    desk.section(ui, "All bands", |desk, ui| {
        desk.knob(ui, M::INPUT, "input", Unit::Db);
        desk.knob(ui, M::DEPTH, "depth", Unit::Share)
            .on_hover_text("How much of all the turning is done");
        desk.knob(ui, M::TIME, "time", Unit::Times)
            .on_hover_text("Every attack and release, longer or shorter");
        desk.knob(ui, M::KNEE, "knee", Unit::Span);
        desk.knob(ui, M::MOST, "up at most", Unit::Span);
        desk.knob(ui, M::QUIET, "lets be", Unit::Db)
            .on_hover_text(format!(
                "What is under this level is not turned up: it lets go over {FADES:.0} dB",
            ));
        desk.knob(ui, M::LINK, "link", Unit::Share)
            .on_hover_text("How much both sides are turned together");
        ui.vertical(|ui| {
            ui.add_space(14.0);
            desk.pills(ui, M::READS, &["Peaks", "Average"]);
            ui.add_space(3.0);
            desk.pills(ui, M::BANDS, &["Three bands", "Four"]);
        });
    });
    desk.section(ui, "Out", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, M::OUTPUT, "output", Unit::Db);
        desk.knob(ui, M::MIX, "mix", Unit::Share);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ratio_is_the_one_that_leaves_that_much() {
        for ratio in [1.0, 2.0, 4.0, 30.0] {
            assert!((ratio_for(24.0, 24.0 / ratio) - ratio).abs() < 1e-3);
        }
        assert_eq!(ratio_for(24.0, 50.0), 1.0);
        assert!((ratio_for(24.0, -5.0) - 100.0).abs() < 1e-3);
    }
}
