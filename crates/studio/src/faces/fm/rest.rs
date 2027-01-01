//! **What is not an operator's**: the filter, the LFOs, the free envelope and
//! how it is all played, a page each; and beside them, whatever the page, what
//! comes out and the four macros.

use applause_session::fm::params::{self, lfo, LFOS, MACROS, PLAYS, QUALITIES};
use applause_session::fm::{dest, source, told};
use applause_session::parts::pace;
use applause_session::synth::filter::{response, Kind};
use egui::{pos2, vec2, Align2, Pos2, Rect, Sense, Stroke, Ui, UiBuilder};

use super::super::controls::{small, NAME};
use super::super::desk::{hz, Desk, Unit};
use super::super::places::list_that;
use super::super::plot::{self, Levels, Pitches};
use super::super::signal::{Heard, Live};
use super::super::synth::pictures;
use super::super::wires::Wires;
use super::super::{envelopes, spectra};
use super::operator::nine;
use super::{cell, in_title, panel, split, State, CELL, EDGE, GAP};
use crate::clicks::Twice as _;
use crate::{a11y, intent, theme};

pub const PAGES: [&str; 4] = ["Filter", "LFOs", "Free envelope", "Playing"];

/// None, and then those of [`Kind`].
const KINDS: [&str; 7] = {
    let [a, b, c, d, e, f] = Kind::NAMES;
    ["Off", a, b, c, d, e, f]
};

/// The kind it is when it comes on because something of it is turned: the steep one
/// that a sound usually has.
const FIRST: f32 = 2.0;

/// What comes out has this much of the row.
pub const OUTPUT: f32 = 258.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &mut Live,
    now: Option<&[f32]>,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let [pages, output] = split(rect, [rect.width() - OUTPUT - GAP, 0.0]);
    state.page = state.page.min(PAGES.len() - 1);
    let inner = panel(ui, pages, "");
    tabs(desk, ui, pages, state, wires);
    match state.page {
        0 => filter_page(desk, ui, pages, inner, live, now, state, heard, wires),
        1 => lfos(desk, ui, inner, now, wires),
        2 => free(desk, ui, inner, now, wires),
        _ => playing(desk, ui, pages, inner, wires),
    }
    out(desk, ui, output, live, now, state, heard, wires);
}

/// The names of the pages, where another panel has its own. The filter's is the
/// chip of what comes out of it.
fn tabs(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, state: &mut State, wires: &Wires<'_>) {
    let row = Rect::from_min_size(rect.min + vec2(EDGE - 3.0, 1.0), vec2(320.0, super::TITLE));
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut row = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
    row.spacing_mut().item_spacing.x = 4.0;
    for (k, name) in PAGES.into_iter().enumerate() {
        let id = desk.id_of(("page", k));
        let on = state.page == k;
        let said = format!("{name} page");
        let resp = desk.press(&mut row, id, name, &said, on);
        if resp.clicked() {
            state.page = k;
        }
        if k == 0 {
            let resp = resp.interact(Sense::click_and_drag());
            wires.carry(desk, &resp, source::FILTER);
            resp.on_hover_text(
                "Click to set it. Drag it on to a knob for what comes out of it to move that",
            );
        }
    }
}

/// The part of `rect` over a row of knobs.
fn over(rect: Rect) -> Rect {
    Rect::from_min_max(
        rect.min + vec2(0.0, 3.0),
        rect.max - vec2(0.0, CELL.y + 2.0),
    )
}

#[allow(clippy::too_many_arguments)]
fn filter_page(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    whole: Rect,
    inner: Rect,
    live: &mut Live,
    now: Option<&[f32]>,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    in_title(ui, whole, |ui| {
        desk.pills(ui, params::FILTER, &KINDS);
    });
    let [left, right] = split(inner, [214.0, 0.0]);
    filter(desk, ui, over(left), live, now, state, heard, wires);
    let knobs = [
        (params::CUTOFF, "cutoff", Unit::Hz, ""),
        (
            params::RESONANCE,
            "resonance",
            Unit::Plain,
            "How sharp it is where it begins",
        ),
        (
            params::DRIVE,
            "drive",
            Unit::Percent,
            "How hard it is pushed",
        ),
        (
            params::KEY_TRACK,
            "key",
            Unit::Percent,
            "How far it goes up with the key",
        ),
        (
            params::FILTER_ENV,
            "envelope",
            Unit::Octaves,
            "How far its envelope opens it",
        ),
    ];
    let before = desk.out.len();
    row(desk, ui, left, &knobs, wires);
    if desk.value(params::FILTER) < 0.5 {
        desk.along(before, &[(params::FILTER, FIRST)]);
    }
    let first = params::FILTER_ENVELOPE;
    let at = now.map(|r| [0, 1, 2].map(|k| r[told::OTHERS + k]));
    let none = std::iter::empty();
    let named = (first, "Filter envelope");
    envelopes::show(desk, ui, over(right), named, none, at);
    nine(desk, ui, right, first, wires);
}

/// Some knobs across the bottom of `rect`.
fn row(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    knobs: &[(u32, &str, Unit, &str)],
    wires: &Wires<'_>,
) {
    for (k, (param, name, unit, about)) in knobs.iter().enumerate() {
        let at = cell(rect, k, knobs.len());
        let resp = wires.knob(desk, ui, at, *param, name, *unit);
        if !about.is_empty() {
            resp.on_hover_text(*about);
        }
    }
}

/// What the filter lets through, over what is coming out; the ring on it is
/// dragged along for the cutoff and up for the resonance.
#[allow(clippy::too_many_arguments)]
fn filter(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    const SPAN: f32 = 30.0;
    let kind = Kind::at(desk.value(params::FILTER) - 1.0);
    let (tuned, q) = (desk.value(params::CUTOFF), desk.value(params::RESONANCE));
    let resp = ui.interact(rect, desk.id_of("response"), Sense::hover());
    a11y::button(&resp, "The filter");
    let well = ui.painter_at(rect);
    plot::sink(&well, rect);
    let across = Pitches { rect };
    let up = Levels {
        rect,
        top: SPAN,
        bottom: -SPAN * 1.6,
    };
    across.grid(&well);
    well.hline(rect.x_range(), up.y(0.0), plot::rule());
    spectra::draw(&well, live, &across, &state.top.levels(&across));
    if desk.value(params::FILTER) < 0.5 {
        wires.catch(desk, ui, &resp, None, dest::CUTOFF);
        let text = "Off until a knob here is turned";
        small(
            &well,
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            theme::text_dim(),
        );
        plot::rim(&well, rect);
        return;
    }
    let rate = heard.rate();
    let curve = |tuned: f32, q: f32| -> Vec<Pos2> {
        let xs = (0..=(rect.width() / 2.0) as usize).map(|k| rect.min.x + k as f32 * 2.0);
        xs.map(|x| pos2(x, up.y(response(kind, tuned, q, rate, across.hz(x)))))
            .collect()
    };
    let is = now.map(|r| (r[told::CUTOFF], r[told::Q]));
    let is = is.filter(|(c, r)| (c / tuned - 1.0).abs() > 0.01 || (r / q - 1.0).abs() > 0.01);
    let mut line = curve(tuned, q);
    if let Some((c, r)) = is {
        let faint = Stroke::new(1.0, desk.accent.gamma_multiply(0.45));
        plot::fine_line(&well, line, faint);
        line = curve(c, r);
    }
    plot::area(&well, &line, rect.max.y, desk.accent.gamma_multiply(0.09));
    plot::fine_line(&well, line, Stroke::new(2.0, desk.accent));
    plot::rim(&well, rect);

    // The ring is as high as the resonance is, whatever the curve does there.
    let at = pos2(
        across.x(tuned).clamp(rect.min.x + 6.0, rect.max.x - 6.0),
        up.y(20.0 * q.log10())
            .clamp(rect.min.y + 7.0, rect.max.y - 7.0),
    );
    let id = desk.id(params::CUTOFF).with("node");
    let (resp, to) = desk.handle(ui, &well, "filter node", at, id);
    if let Some(to) = to {
        let (pitch, steep) = (desk.info(params::CUTOFF), desk.info(params::RESONANCE));
        let tuned = across.hz(to.x).clamp(pitch.min, pitch.max);
        let mut values = vec![(params::CUTOFF, tuned)];
        // Along only, until it is clearly moved up or down.
        if (to.y - at.y).abs() > 0.25 {
            let q = 10f32.powf(up.db(to.y) / 20.0);
            values.push((params::RESONANCE, q.clamp(steep.min, steep.max)));
        }
        desk.drag(ui, &resp, id, &values);
        let (side, aside) = match at.x > rect.max.x - 70.0 {
            true => (Align2::RIGHT_CENTER, -11.0),
            false => (Align2::LEFT_CENTER, 11.0),
        };
        small(
            &well,
            at + vec2(aside, 0.0),
            side,
            &hz(tuned),
            theme::text(),
        );
    }
    if resp.twice() {
        let rest = [params::CUTOFF, params::RESONANCE];
        desk.set(&rest.map(|k| (k, desk.info(k).default)));
        intent::end_drag(ui, id);
    }
    wires.catch(desk, ui, &resp, Some((at, 9.0)), dest::CUTOFF);
    resp.on_hover_text("Drag it along for the cutoff, up for how sharp it is");
}

/// The three of them, side by side.
fn lfos(desk: &mut Desk<'_, '_>, ui: &mut Ui, inner: Rect, now: Option<&[f32]>, wires: &Wires<'_>) {
    let each = (inner.width() - 2.0 * 2.0 * GAP) / LFOS as f32;
    for n in 0..LFOS {
        let left = inner.min + vec2(n as f32 * (each + 2.0 * GAP), 0.0);
        let one = Rect::from_min_size(left, vec2(each, inner.height()));
        let first = params::lfo(n);
        let name = pos2(one.min.x, one.min.y + 10.0);
        let text = format!("LFO {}", n + 1);
        small(
            ui.painter(),
            name,
            Align2::LEFT_CENTER,
            &text,
            theme::text_dim(),
        );
        let title = Rect::from_min_size(one.min, vec2(one.width(), 21.0));
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let mut title = ui.new_child(UiBuilder::new().max_rect(title).layout(layout));
        title.spacing_mut().item_spacing.x = 4.0;
        let sync = desk.value(first + lfo::SYNC);
        // Notes that are not the same have nothing to be in step with.
        if sync != pace::NOTE {
            desk.pills(
                &mut title,
                first + lfo::TOGETHER,
                &["Each note", "Together"],
            );
        }
        let picture = Rect::from_min_max(
            one.min + vec2(0.0, 25.0),
            pos2(one.max.x - 2.0 * CELL.x, one.max.y - 1.0),
        );
        let at = now.map(|r| r[told::LFO + n]);
        pictures::lfo(desk, ui, picture, first + lfo::SHAPE, at);
        // What its rate is of, over the rate.
        let knobs = Rect::from_min_max(pos2(picture.max.x, one.min.y), one.max);
        let line = Rect::from_min_size(
            pos2(knobs.min.x + 8.0, picture.min.y),
            vec2(knobs.width() - 8.0, 20.0),
        );
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let mut line = ui.new_child(UiBuilder::new().max_rect(line).layout(layout));
        let about =
            "Its own rate, in time with the song, or so many times the frequency of the note";
        let wide = line.available_width();
        list_that(desk, &mut line, first + lfo::SYNC, "", wide, about, "");
        let times = "How many times the frequency of the note";
        let rate = match sync {
            pace::SONG => (first + lfo::DIVISION, "division", Unit::Plain, ""),
            pace::NOTE => (first + lfo::RATIO, "times", Unit::Plain, times),
            _ => (first + lfo::RATE, "rate", Unit::Hz, ""),
        };
        let fade = "How long it takes to come in, from the start of a note";
        let knobs = knobs.translate(vec2(0.0, -8.0));
        let (param, name, unit, about) = rate;
        let resp = wires.knob(desk, ui, cell(knobs, 0, 2), param, name, unit);
        if sync != 0.0 {
            // What moves the rate moves it whatever it is of.
            wires.catch(desk, ui, &resp, None, dest::LFO_RATE + n);
        }
        if !about.is_empty() {
            resp.on_hover_text(about);
        }
        let fade_in = first + lfo::FADE;
        wires
            .knob(
                desk,
                ui,
                cell(knobs, 1, 2),
                fade_in,
                "fade in",
                Unit::Length,
            )
            .on_hover_text(fade);
    }
}

/// An envelope that does nothing until its chip is on something.
fn free(desk: &mut Desk<'_, '_>, ui: &mut Ui, inner: Rect, now: Option<&[f32]>, wires: &Wires<'_>) {
    let first = params::FREE_ENVELOPE;
    let at = now.map(|r| [3, 4, 5].map(|k| r[told::OTHERS + k]));
    let none = std::iter::empty();
    let named = (first, "Free envelope");
    envelopes::show(desk, ui, over(inner), named, none, at);
    nine(desk, ui, inner, first, wires);
}

/// How it is played, and how much of it there is.
fn playing(desk: &mut Desk<'_, '_>, ui: &mut Ui, whole: Rect, inner: Rect, wires: &Wires<'_>) {
    in_title(ui, whole, |ui| {
        desk.pills(ui, params::QUALITY, &QUALITIES);
        let dim = theme::text_dim();
        ui.label(egui::RichText::new("quality").size(NAME).color(dim))
            .on_hover_text("How much faster than the song it works: the more, the less it whistles, and the more it costs");
        ui.add_space(6.0);
        desk.pills(ui, params::PLAY, &PLAYS);
    });
    let one = desk.value(params::COPIES) < 1.5;
    let upper = Rect::from_min_max(inner.min, pos2(inner.max.x, inner.max.y - CELL.y - 3.0));
    let top = [
        (
            params::COPIES,
            "unison",
            Unit::Plain,
            "How many of each note there are",
        ),
        (
            params::DETUNE,
            "detune",
            Unit::Cents,
            "How far apart they are tuned",
        ),
        (
            params::SPREAD,
            "spread",
            Unit::Percent,
            "And how far apart they are heard",
        ),
        (
            params::VIBRATO,
            "vibrato",
            Unit::Tune,
            "How far the first LFO moves the pitch",
        ),
        (
            params::DEPTH,
            "matrix",
            Unit::Percent,
            "What everything in the matrix is multiplied by",
        ),
    ];
    let bottom = [
        (
            params::MOST_VOICES,
            "voices",
            Unit::Plain,
            "How many notes there can be at once",
        ),
        (
            params::GLIDE,
            "glide",
            Unit::Length,
            "How long it takes from one note to the next",
        ),
        (
            params::BEND,
            "bend",
            Unit::Semis,
            "How far the pitch wheel goes",
        ),
        (params::TRANSPOSE, "transpose", Unit::Semis, ""),
        (
            params::KEY_CENTRE,
            "middle key",
            Unit::Key,
            "Where an operator's low and high keys begin",
        ),
    ];
    for (k, (param, name, unit, about)) in top.into_iter().enumerate() {
        let was = desk.dim;
        desk.dim |= one && (param == params::DETUNE || param == params::SPREAD);
        let resp = wires.knob(desk, ui, cell(upper, k, top.len()), param, name, unit);
        if !about.is_empty() {
            resp.on_hover_text(about);
        }
        desk.dim = was;
    }
    row(desk, ui, inner, &bottom, wires);
}

/// What came out, and what is for the hand that plays it.
#[allow(clippy::too_many_arguments)]
pub fn out(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let inner = panel(ui, rect, "Output");
    in_title(ui, rect, |ui| {
        for (spectrum, name) in [(true, "Spectrum"), (false, "Wave")] {
            let id = desk.id_of(("output", name));
            let said = format!("{name} of what comes out");
            let on = state.spectrum == spectrum;
            if desk.press(ui, id, name, &said, on).clicked() {
                state.spectrum = spectrum;
            }
        }
    });
    let picture = over(inner);
    let p = ui.painter_at(picture);
    match state.spectrum {
        true => {
            plot::sink(&p, picture);
            let across = Pitches { rect: picture };
            across.grid(&p);
            let levels = state.top.levels(&across);
            if let Some(line) = spectra::draw(&p, live, &across, &levels) {
                plot::line(&p, line, Stroke::new(1.2, desk.accent));
            }
            plot::rim(&p, picture);
        }
        false => {
            let hz = now.map(|r| 440.0 * 2f32.powf((r[told::TONE] - 69.0) / 12.0));
            state.scope.show(&p, picture, live, heard, hz);
        }
    }
    for n in 0..MACROS {
        let at = cell(inner, n, MACROS + 1);
        let name = format!("macro {}", n + 1);
        desk.knob_at(ui, at, params::macro_at(n), &name, Unit::Percent)
            .on_hover_text("Moves whatever its chip is on");
    }
    let at = cell(inner, MACROS, MACROS + 1);
    wires.knob(desk, ui, at, params::VOLUME, "volume", Unit::Db);
}
