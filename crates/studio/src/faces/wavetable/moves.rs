//! **What moves by itself**: four envelopes, four LFOs, and the curve that is
//! drawn over the keys. Each has a chip, which is the tab that opens it here and
//! what is dragged on to a knob for it to move that.

use applause_session::wavetable::lfo::{shapes, Wave};
use applause_session::wavetable::own::Own;
use applause_session::wavetable::params::{envelope, lfo, turns, ENVS, LFOS};
use applause_session::wavetable::{source, told};
use egui::{pos2, vec2, Align, Align2, Rect, Ui};

use super::super::controls::small;
use super::super::desk::{Desk, Unit};
use super::super::envelopes;
use super::super::places::*;
use super::super::wires::Wires;
use super::drawing::{self, Edit, Look, GRIDS};
use super::State;
use crate::intent::{self, Intent};
use crate::theme;

/// The tabs, by the source each is.
pub const MADE: [usize; ENVS + LFOS + 1] = {
    let mut all = [source::KEY_CURVE; ENVS + LFOS + 1];
    let mut n = 0;
    while n < ENVS {
        all[n] = source::ENV + n;
        n += 1;
    }
    while n < ENVS + LFOS {
        all[n] = source::LFO + n - ENVS;
        n += 1;
    }
    all
};

/// What is beside a drawing.
const BESIDE: f32 = 190.0;
/// A row of lists.
const LINE: f32 = 19.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    own: &Own,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let inner = panel(ui, rect, "");
    let tabs = Rect::from_min_max(
        rect.min + vec2(EDGE, 3.0),
        pos2(rect.max.x - EDGE, rect.min.y + TITLE),
    );
    state.mover = wires.tabs(desk, ui, tabs, &MADE, state.mover);
    match state.mover {
        n if n < ENVS => an_envelope(desk, ui, inner, n, now, wires),
        n if n < ENVS + LFOS => an_lfo(desk, ui, inner, n - ENVS, now, own, state, wires),
        _ => key_curve(desk, ui, inner, own, now, state, wires),
    }
}

/// The button with the list of what the open one can move, at the right of
/// `line`.
fn adder(desk: &mut Desk<'_, '_>, ui: &mut Ui, line: Rect, from: usize, wires: &Wires<'_>) {
    row(ui, line, Align::Max, |ui| wires.adder(desk, ui, from));
}

/// A few words, a line for each.
fn words(ui: &Ui, at: egui::Pos2, lines: &[&str]) {
    for (k, line) in lines.iter().enumerate() {
        let at = at + vec2(0.0, 12.5 * k as f32);
        small(ui.painter(), at, Align2::LEFT_TOP, line, theme::text_dim());
    }
}

// -- the envelopes --

fn an_envelope(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    now: Option<&[f32]>,
    wires: &Wires<'_>,
) {
    let [picture, beside] = split(over(rect), [rect.width() - 88.0, 0.0]);
    let first = envelope(n);
    let at = now.map(|r| [0, 1, 2].map(|k| r[told::ENV + 3 * n + k]));
    let others = (0..ENVS).filter(|k| *k != n).map(envelope);
    let name = format!("Envelope {}", n + 1);
    envelopes::show(desk, ui, picture, (first, &name), others, at);
    let line = Rect::from_min_size(beside.min, vec2(beside.width(), LINE));
    adder(desk, ui, line, source::ENV + n, wires);
    let about: &[&str] = match n {
        0 => &["This one is how", "loud a note is."],
        _ => &["For what it is", "connected to."],
    };
    words(ui, beside.min + vec2(2.0, LINE + 6.0), about);
    nine(desk, ui, rect, first, wires);
}

/// The nine knobs of an envelope.
fn nine(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, first: u32, wires: &Wires<'_>) {
    use applause_session::parts::env::knob as env;
    let all = [
        (
            first + env::DELAY,
            "delay",
            Unit::Length,
            "How long before it begins",
        ),
        (
            first + env::ATTACK,
            "attack",
            Unit::Seconds,
            "How long it takes to the top",
        ),
        (
            first + env::DECAY,
            "decay",
            Unit::Seconds,
            "And from there to the middle",
        ),
        (
            first + env::MIDDLE,
            "middle",
            Unit::Percent,
            "Where the fast fall turns into the slow one",
        ),
        (
            first + env::FALL,
            "fall",
            Unit::Seconds,
            "How long the slow one takes",
        ),
        (
            first + env::SUSTAIN,
            "sustain",
            Unit::Percent,
            "Where it stays while the key is down",
        ),
        (
            first + env::RELEASE,
            "release",
            Unit::Seconds,
            "How long it takes to nothing, let go",
        ),
        (
            first + env::RISES,
            "rises",
            Unit::Percent,
            "How the way up is bent",
        ),
        (
            first + env::FALLS,
            "falls",
            Unit::Percent,
            "And the ways down",
        ),
    ];
    knobs(desk, ui, rect, &all, wires);
}

// -- the LFOs --

#[allow(clippy::too_many_arguments)]
fn an_lfo(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    now: Option<&[f32]>,
    own: &Own,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let at = |what: u32| lfo(n) + what;
    let wave = Wave::at(desk.value(at(turns::WAVE)));
    let [left, right] = split(rect, [rect.width() - BESIDE - 2.0 * GAP, 0.0]);
    let right = right.with_min_x(right.min.x + GAP);
    let line = Rect::from_min_size(left.min, vec2(left.width(), LINE));
    let mut begin = None;
    row(ui, line, Align::Min, |ui| {
        list(desk, ui, at(turns::WAVE), "", 78.0);
        let id = desk.id_of(("shapes", n));
        let said = "Begin the drawing with a shape";
        let resp = desk.press(ui, id, "Shapes…", said, false);
        egui::Popup::menu(&resp).show(|ui| {
            for (name, drawn) in shapes() {
                if ui.button(name).clicked() {
                    begin = Some(drawn);
                    ui.close();
                }
            }
        });
        grid(desk, ui, "LFO", state);
    });
    let picture = Rect::from_min_max(pos2(left.min.x, line.max.y + 3.0), left.max);
    let drawn = drawing::like(wave, &own.lfos[n]);
    let both = desk.value(at(turns::GOES)) < 0.5;
    let spot = now.map(|r| {
        let (x, y) = (r[told::TURN + n], r[told::LFO + n]);
        pos2(x, if both { 0.5 + 0.5 * y } else { y })
    });
    let look = Look {
        name: &format!("LFO {}", n + 1),
        drawn: &drawn,
        open: wave == Wave::Drawn,
        grid: GRIDS[state.grid],
        steps: state.steps,
        both_ways: both,
        now: spot.filter(|_| !wave.is_chance()),
    };
    let edit = drawing::show(desk, ui, picture, &look);
    let edit = begin.map(Edit::Once).or(edit);
    let drawn = [(at(turns::WAVE), 0.0)];
    put(desk, ui, state, own, edit, &drawn, |own, d| own.lfos[n] = d);

    let line = |k: usize| {
        let min = right.min + vec2(0.0, k as f32 * (LINE + 4.0));
        Rect::from_min_size(min, vec2(right.width(), LINE))
    };
    adder(desk, ui, line(0), source::LFO + n, wires);
    let sync = desk.value(at(turns::SYNC)) as usize;
    row(ui, line(0), Align::Min, |ui| {
        let about =
            "Its own rate, in time with the song, or so many times the frequency of the note";
        list_that(desk, ui, at(turns::SYNC), "", 48.0, about, "");
        match sync {
            1 => list(desk, ui, at(turns::DIVISION), "", 52.0),
            2 => list_that(desk, ui, at(turns::RATIO), "", 40.0, "How many times", ""),
            _ => {}
        }
    });
    row(ui, line(1), Align::Min, |ui| {
        list(desk, ui, at(turns::RUNS), "", 80.0);
        list(desk, ui, at(turns::GOES), "", 80.0);
    });
    let hint: &[&str] = match wave == Wave::Drawn {
        true => &[
            "Double-click for a point or to take",
            "one away; drag a ring to bend.",
        ],
        false => &["Double-click in it, and it is a", "drawing to go on from."],
    };
    words(ui, line(2).min + vec2(2.0, 0.0), hint);
    let mut all = vec![];
    if sync == 0 || wires.moves(at(turns::RATE)) {
        all.push((
            0,
            (
                at(turns::RATE),
                "rate",
                Unit::Hz,
                "How often it goes round: from forty times a second it is a tone, and what it moves follows every bit of it",
            ),
        ));
    }
    all.extend([
        (
            1,
            (
                at(turns::PHASE),
                "phase",
                Unit::Percent,
                "Where in it a note begins",
            ),
        ),
        (
            2,
            (
                at(turns::SMOOTH),
                "smooth",
                Unit::Length,
                "How long it takes over a jump",
            ),
        ),
        (
            3,
            (
                at(turns::DELAY),
                "delay",
                Unit::Length,
                "How long before it begins",
            ),
        ),
        (
            4,
            (
                at(turns::FADE),
                "fade in",
                Unit::Length,
                "And how long it takes to be all there",
            ),
        ),
    ]);
    for (k, one) in &all {
        knob(desk, ui, cell(right, *k, 5), one, wires);
    }
}

// -- the key curve --

fn key_curve(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    own: &Own,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let [left, right] = split(rect, [rect.width() - BESIDE - 2.0 * GAP, 0.0]);
    let right = right.with_min_x(right.min.x + GAP);
    let line = Rect::from_min_size(left.min, vec2(left.width(), LINE));
    row(ui, line, Align::Min, |ui| {
        grid(desk, ui, "key curve", state)
    });
    let picture = Rect::from_min_max(pos2(left.min.x, line.max.y + 3.0), left.max);
    let key = now.map(|r| {
        let x = (r[told::TONE] / 127.0).clamp(0.0, 1.0);
        pos2(x, own.key.at(x))
    });
    let look = Look {
        name: "Key curve",
        drawn: &own.key,
        open: true,
        grid: GRIDS[state.grid],
        steps: state.steps,
        both_ways: false,
        now: key,
    };
    let edit = drawing::show(desk, ui, picture, &look);
    put(desk, ui, state, own, edit, &[], |own, d| own.key = d);
    let line = Rect::from_min_size(right.min, vec2(right.width(), LINE));
    adder(desk, ui, line, source::KEY_CURVE, wires);
    let about = [
        "How far up each key is, from the",
        "lowest at the left to the highest.",
        "Connect it to what should be other",
        "for low notes than for high ones.",
    ];
    words(ui, right.min + vec2(2.0, LINE + 6.0), &about);
}

// -- what is drawn --

/// By what a drawing is ruled, and whether it is drawn in steps.
fn grid(desk: &Desk<'_, '_>, ui: &mut Ui, whose: &str, state: &mut State) {
    let named = |k: usize| match GRIDS[k] {
        0 => "free".to_owned(),
        n => format!("in {n}"),
    };
    let mut to = state.grid;
    let said = named(to);
    let list = egui::ComboBox::from_id_salt(desk.id_of(("grid", whose.to_owned())))
        .selected_text(egui::RichText::new(&said).size(super::super::controls::VALUE))
        .width(48.0)
        .show_ui(ui, |ui| {
            for k in 0..GRIDS.len() {
                ui.selectable_value(&mut to, k, named(k));
            }
        });
    super::super::retro::named(&list.response, &format!("{whose} grid"), &said);
    state.grid = to;
    let id = desk.id_of(("steps", whose.to_owned()));
    let said = format!("Draw the {whose} in steps");
    if desk.press(ui, id, "Steps", &said, state.steps).clicked() {
        state.steps = !state.steps;
    }
}

/// Make what was drawn part of the sound, as one thing to undo.
fn put(
    desk: &mut Desk<'_, '_>,
    ui: &Ui,
    state: &mut State,
    own: &Own,
    edit: Option<Edit>,
    turned: &[(u32, f32)],
    set: impl FnOnce(&mut Own, applause_session::wavetable::lfo::Drawn),
) {
    let Some(edit) = edit else { return };
    let mut new = own.clone();
    match edit {
        Edit::Stroke(resp, id, drawn) => {
            set(&mut new, drawn);
            let command = state.kept.put(desk, new, turned);
            desk.out.extend(intent::drag(ui, &resp, id, |_| command));
        }
        Edit::Once(drawn) => {
            set(&mut new, drawn);
            let command = state.kept.put(desk, new, turned);
            desk.out.push(Intent::Command(vec![command]));
        }
    }
}
