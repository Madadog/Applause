//! **What is done to a frame, or to all of them, at once**, and waves by a
//! formula.

use applause_session::wavetable::own::formula::{Formula, EXAMPLES, LONGEST};
use applause_session::wavetable::own::waves::{self, PLAIN};
use applause_session::wavetable::own::{Own, Table, Wave, LONG};
use egui::{pos2, vec2, Align, Align2, Rect, RichText, Ui};

use super::super::super::controls::{small, NAME, VALUE};
use super::super::super::desk::Desk;
use super::super::super::places::{row, split, tabs, GAP};
use super::super::State as Whole;
use super::{once, Open};
use crate::{a11y, theme};

/// Something done to a wave.
type Tool = (&'static str, &'static str, fn(&mut Vec<f32>));

const TOOLS: [Tool; 8] = [
    ("Loudest", "As loud as it can be", |w| {
        waves::as_loud_as_can_be(w)
    }),
    (
        "Centre",
        "Nought on average: what is not heard and takes up room",
        |w| waves::centre(w),
    ),
    (
        "Line up",
        "Begun where its first harmonic does, so that frames do not put one another out",
        |w| waves::align(w),
    ),
    ("Smooth", "Rounder", |w| waves::smooth(w, 0.01)),
    (
        "Phases off",
        "Every harmonic begins as a sine does: it sounds the same and looks otherwise",
        phases_off,
    ),
    ("Backwards", "From its end to its beginning", |w| {
        w.reverse()
    }),
    ("Upside down", "What is up is down", |w| {
        w.iter_mut().for_each(|x| *x = -*x)
    }),
    (
        "Octave up",
        "Only its even harmonics, which is itself twice as fast",
        octave,
    ),
];

fn phases_off(wave: &mut Vec<f32>) {
    let mut all = waves::harmonics(wave);
    for p in &mut all {
        *p = waves::from_polar(waves::polar(*p).0, 0.0);
    }
    *wave = waves::from_harmonics(&all);
    waves::fit(wave);
}

fn octave(wave: &mut Vec<f32>) {
    let two = |k: usize| 0.5 * (wave[k] + wave[(k + LONG / 2) % LONG]);
    *wave = (0..LONG).map(two).collect();
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    open: &Open,
    state: &mut Whole,
) {
    let line = |k: usize| {
        Rect::from_min_size(
            rect.min + vec2(0.0, 22.0 * k as f32),
            vec2(rect.width(), 20.0),
        )
    };
    let mut which = usize::from(state.editor.all);
    row(ui, line(0), Align::Min, |ui| {
        tabs(
            desk,
            ui,
            "Change",
            &["This frame", "All of them"],
            &mut which,
        );
        state.editor.all = which == 1;
        shapes(desk, ui, own, open, state);
        fewer(desk, ui, own, open, state);
    });
    for (k, (name, about, what)) in TOOLS.into_iter().enumerate() {
        let across = split(line(1 + k / 3), [(rect.width() - 2.0 * GAP) / 3.0; 3]);
        row(ui, across[k % 3], Align::Min, |ui| {
            let id = desk.id_of(("change", name));
            let resp = desk.press(ui, id, name, &format!("Change it: {name}"), false);
            if resp.clicked() {
                each(desk, own, open, state, what);
            }
            resp.on_hover_text(about);
        });
    }
}

/// Do something to the frame, or to all that were made.
fn each(
    desk: &mut Desk<'_, '_>,
    own: &Own,
    open: &Open,
    state: &mut Whole,
    what: impl Fn(&mut Vec<f32>),
) {
    let (at, all) = (open.at, state.editor.all);
    once(desk, own, open, state, |t| match all {
        true => t.each(0, t.long, |w, _| what(w)),
        false => {
            let mut wave = open.wave.clone();
            what(&mut wave);
            t.set(at, Wave::of(&wave));
        }
    });
}

/// A plain wave in its place, or a table to begin again with.
fn shapes(desk: &mut Desk<'_, '_>, ui: &mut Ui, own: &Own, open: &Open, state: &mut Whole) {
    let id = desk.id_of("shapes");
    let resp = desk.press(ui, id, "Put…", "Put a plain wave here", false);
    let mut to = None;
    let mut anew = false;
    let mut round = false;
    egui::Popup::menu(&resp).show(|ui| {
        for (k, name) in PLAIN.iter().enumerate() {
            if ui.button(*name).clicked() {
                to = Some(k);
                ui.close();
            }
        }
        ui.separator();
        if ui.button("The table backwards").clicked() {
            round = true;
            ui.close();
        }
        if ui.button("Begin again with one sine").clicked() {
            anew = true;
            ui.close();
        }
    });
    if let Some(k) = to {
        let wave = waves::plain(k);
        each(desk, own, open, state, |w| w.clone_from(&wave));
    }
    if round {
        once(desk, own, open, state, Table::turn_round);
    }
    if anew {
        once(desk, own, open, state, |t| *t = Table::default());
    }
}

/// As on a chip that can do no better.
fn fewer(desk: &mut Desk<'_, '_>, ui: &mut Ui, own: &Own, open: &Open, state: &mut Whole) {
    let id = desk.id_of("fewer");
    let resp = desk.press(ui, id, "Coarser…", "Make it coarser", false);
    let mut to = None;
    egui::Popup::menu(&resp).show(|ui| {
        for bits in [8u32, 6, 5, 4, 3, 2] {
            if ui.button(format!("{} heights", 1 << bits)).clicked() {
                to = Some((bits, 0));
                ui.close();
            }
        }
        ui.separator();
        for steps in [128usize, 64, 32, 16, 8] {
            if ui.button(format!("{steps} steps")).clicked() {
                to = Some((0, steps));
                ui.close();
            }
        }
    });
    if let Some((bits, steps)) = to {
        each(desk, own, open, state, |w| match steps {
            0 => waves::fewer_bits(w, bits),
            n => waves::fewer_steps(w, n),
        });
    }
}

/// The box for a formula, and what is wrong with it.
pub fn formula(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    open: &Open,
    state: &mut Whole,
) {
    let line =
        |y: f32, high: f32| Rect::from_min_size(rect.min + vec2(0.0, y), vec2(rect.width(), high));
    row(ui, line(0.0, 18.0), Align::Min, |ui| {
        let text = RichText::new("By a formula").size(NAME);
        ui.label(text.color(theme::text_dim()));
    });
    row(ui, line(0.0, 18.0), Align::Max, |ui| {
        let id = desk.id_of("examples");
        let resp = desk.press(ui, id, "Examples", "Examples of formulas", false);
        egui::Popup::menu(&resp).show(|ui| {
            for (name, text) in EXAMPLES {
                if ui.button(name).clicked() {
                    state.editor.formula = text.into();
                    state.editor.trouble = None;
                    ui.close();
                }
            }
        });
    });
    let editor = &mut state.editor;
    let field = egui::TextEdit::multiline(&mut editor.formula)
        .char_limit(LONGEST)
        .hint_text("sin(x + t * sin(3 * x))")
        .font(egui::FontId::monospace(VALUE))
        .desired_rows(3)
        .desired_width(rect.width() - 10.0);
    let place = line(21.0, 52.0);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(place));
    let resp = inner.add_sized(place.size(), field);
    a11y::text(&resp, "Formula".into(), &editor.formula);
    if resp.changed() {
        editor.trouble = None;
    }
    let mut to = None;
    row(ui, line(77.0, 20.0), Align::Min, |ui| {
        for (text, said, all) in [
            ("Make this frame", "Make this frame by the formula", false),
            ("Make all of them", "Make every frame by the formula", true),
        ] {
            let id = desk.id_of(("make", all));
            if desk.press(ui, id, text, said, false).clicked() {
                to = Some(all);
            }
        }
    });
    let (words, ink) = match &editor.trouble {
        Some(trouble) => (trouble.as_str(), theme::meter_clip()),
        None => (
            "x: once round · t: 0 to 1 through the table\nsin tri saw square abs tanh floor noise …",
            theme::text_dim(),
        ),
    };
    for (k, words) in words.lines().enumerate() {
        let at = pos2(rect.min.x + 2.0, rect.min.y + 108.0 + 14.0 * k as f32);
        small(ui.painter(), at, Align2::LEFT_CENTER, words, ink);
    }
    let Some(all) = to else { return };
    match Formula::new(&editor.formula) {
        Err(trouble) => {
            editor.trouble = Some(format!("Letter {}: {}", trouble.at + 1, trouble.what));
        }
        Ok(formula) => {
            let at = open.at;
            let name = editor.formula.clone();
            once(desk, own, open, state, |t| {
                made(t, &formula, &name, at, all)
            });
        }
    }
}

/// A frame of a formula, or a whole table: as long as it was, or, if that is
/// one frame, as long as most are.
fn made(t: &mut Table, formula: &Formula, name: &str, at: usize, all: bool) {
    if !all {
        let part = at as f32 / (t.long - 1).max(1) as f32;
        t.set(at, Wave::of(&formula.wave(LONG, part)));
        return;
    }
    let long = if t.long == 1 { 32 } else { t.long };
    let last = (long - 1) as f32;
    let each = (0..long).map(|k| Wave::of(&formula.wave(LONG, k as f32 / last)));
    *t = Table::new(name, each.collect());
}
