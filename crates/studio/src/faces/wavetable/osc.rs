//! **One oscillator**: its pitch beside its name, what it looks like, what it is
//! made of, how loud it is and how many there are of it. What is seldom wanted,
//! how a note begins and how the copies stand to one another, takes the place of
//! the two rows of knobs while *More* is on.
//!
//! Its name is a chip like that of an envelope: drag it on to something for it to
//! move that. One that is off is its picture, and a click on that turns it on;
//! but if it moves something it is there to be set, heard or not.

use applause_session::wavetable::params::{filter, knob, osc, side, Module, FILTERS};
use applause_session::wavetable::{own::Own, source, tables};
use egui::{pos2, vec2, Align, Align2, Rect, Ui};

use super::super::controls::small;
use super::super::desk::{Desk, Unit};
use super::super::places::*;
use super::super::wires::{Wires, CHIP};
use super::{editor, stack, Page, State};
use crate::theme;

/// How many places for a knob there are in a row.
const ACROSS: usize = 6;
/// How wide its name is.
const NAME: f32 = 48.0;

#[allow(clippy::too_many_arguments)]
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    now: Option<&[f32]>,
    own: &Own,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let at = |what: u32| osc(n, what);
    let low = panel(ui, rect, "");
    let on = desk.is_on(at(knob::ON));
    let there = on || wires.uses(source::OSC + n);
    let chip = Rect::from_min_size(rect.min + vec2(EDGE - 2.0, 3.0), vec2(NAME, CHIP));
    wires.switch(desk, ui, chip, source::OSC + n);
    title(ui, rect, Align::Min, |ui| {
        ui.add_space(NAME + 4.0);
        list(desk, ui, at(knob::MODULE), "", 84.0);
    });
    let m = Module::at(desk.value(at(knob::MODULE)));
    let middle = over(low);
    let high = over(middle);
    let line = Rect::from_min_max(pos2(high.min.x, high.max.y - 20.0), high.max);
    let picture = Rect::from_min_max(high.min, pos2(high.max.x, line.min.y - 3.0));
    let was = desk.dim;
    desk.dim = !there;
    stack::show(desk, ui, picture, n, now, own, &mut state.pictures, wires);
    editor::dropped(desk, ui, picture, n);
    desk.dim = was;
    if !there {
        let middle = Rect::from_min_max(line.min, low.max).center();
        let said = "Off: click it to turn it on";
        let ink = theme::text_dim();
        small(ui.painter(), middle, Align2::CENTER_CENTER, said, ink);
        return;
    }
    pitch(desk, ui, rect, n, wires);
    kind(desk, ui, line, n, m, state);
    row(ui, line, Align::Max, |ui| {
        let id = desk.id_of(("more", n));
        let said = format!("More of oscillator {}", n + 1);
        let more = &mut state.more[n];
        let resp = desk.press(ui, id, "More", &said, *more);
        if resp.clicked() {
            *more = !*more;
        }
        resp.on_hover_text("How a note begins, and how its copies stand to one another");
    });
    if state.more[n] {
        begins(desk, ui, middle, n, wires);
        copies(desk, ui, low, n, wires);
    } else {
        let all = made_of(desk, n, m);
        items(desk, ui, middle, &all, wires);
        heard(desk, ui, low, n, wires);
    }
}

/// Its pitch, at the right of its name: two numbers.
fn pitch(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: usize, wires: &Wires<'_>) {
    let mut right = rect.max.x - EDGE;
    for (what, name, wide, unit) in [
        (knob::FINE, "fine", 64.0, Unit::Cents),
        (knob::COARSE, "semi", 54.0, Unit::Semis),
    ] {
        let at = pos2(right - wide, rect.min.y + 4.0);
        let field = Rect::from_min_size(at, vec2(wide, 16.0));
        wires.field(desk, ui, field, osc(n, what), name, unit);
        right -= wide + 6.0;
    }
}

/// Whether a filter is on.
fn filtered(desk: &Desk<'_, '_>, n: usize) -> bool {
    desk.value(filter(n, side::KIND)) >= 0.5
}

/// How loud it is and where, how many there are of it, and which way it goes
/// if there are two.
fn heard(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: usize, wires: &Wires<'_>) {
    let at = |what: u32| osc(n, what);
    let wide = rect.width() / ACROSS as f32;
    let on = desk.is_on(at(knob::ON));
    let mut all: Vec<(usize, Knob<'_>)> = vec![(
        2,
        (
            at(knob::COPIES),
            "unison",
            Unit::Plain,
            "How many copies of it sound together",
        ),
    )];
    if on {
        let about = "Where it is heard, from left to right";
        all.push((0, (at(knob::LEVEL), "level", Unit::Percent, "")));
        all.push((1, (at(knob::PAN), "pan", Unit::Percent, about)));
    } else {
        // In their place, since there is nothing of it to be heard.
        let place = cell(rect, 0, ACROSS).union(cell(rect, 1, ACROSS));
        let ink = theme::text_dim();
        let above = place.center() - vec2(0.0, 13.0);
        small(
            ui.painter(),
            above,
            Align2::CENTER_CENTER,
            "only moves others",
            ink,
        );
        let line = Rect::from_center_size(place.center() + vec2(0.0, 6.0), vec2(56.0, 20.0));
        row(ui, line, Align::Min, |ui| {
            let id = desk.id_of(("hear", n));
            let said = format!("Hear oscillator {}", n + 1);
            if desk.press(ui, id, "Hear it", &said, false).clicked() {
                desk.set(&[(at(knob::ON), 1.0)]);
            }
        });
    }
    divide(ui, rect, rect.min.x + 2.0 * wide);
    if desk.value(at(knob::COPIES)) >= 1.5 {
        all.push((
            3,
            (
                at(knob::DETUNE),
                "detune",
                Unit::Cents,
                "How far the outermost copies are from the note",
            ),
        ));
    }
    if on && desk.value(at(knob::COPIES)) >= 1.5 {
        all.push((
            4,
            (
                at(knob::WIDTH),
                "width",
                Unit::Percent,
                "How far apart the copies are heard",
            ),
        ));
    }
    if on && filtered(desk, 1) {
        divide(ui, rect, rect.min.x + 5.0 * wide);
        all.push((
            5,
            (
                at(knob::TO),
                "to filter 2",
                Unit::Percent,
                "All of it to the first filter, or all of it to the second",
            ),
        ));
    }
    for (k, one) in &all {
        knob(desk, ui, cell(rect, *k, ACROSS), one, wires);
    }
}

/// How a note begins, and what of it no filter has.
fn begins(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: usize, wires: &Wires<'_>) {
    let at = |what: u32| osc(n, what);
    let share = Unit::Percent;
    let past = match (0..FILTERS).any(|k| filtered(desk, k)) {
        true => Item::Knob((
            at(knob::PAST),
            "unfiltered",
            share,
            "How much of it goes past the filters",
        )),
        false => Item::Gap,
    };
    let all = [
        (
            1.0,
            Item::Knob((
                at(knob::PHASE),
                "phase",
                share,
                "Where in the wave a note begins",
            )),
        ),
        (
            1.0,
            Item::Knob((
                at(knob::CHANCE),
                "random",
                share,
                "How far from there it may be, somewhere else each time",
            )),
        ),
        (2.6, Item::Switch(at(knob::FOLLOWS), "Follows the key")),
        (1.4, past),
    ];
    items(desk, ui, rect, &all, wires);
}

/// How the copies stand to one another.
fn copies(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: usize, wires: &Wires<'_>) {
    let at = |what: u32| osc(n, what);
    if desk.value(at(knob::COPIES)) < 1.5 {
        let said = "With unison turned up: how its copies are spaced";
        let row = cell(rect, 0, 1).center();
        let ink = theme::text_dim();
        small(ui.painter(), row, Align2::CENTER_CENTER, said, ink);
        return;
    }
    let share = Unit::Percent;
    let all = [
        (1.8, Item::List(at(knob::APART), "copies spaced")),
        (
            1.0,
            Item::Knob((
                at(knob::BLEND),
                "blend",
                share,
                "How loud the others are beside the middle one",
            )),
        ),
        (
            1.0,
            Item::Knob((
                at(knob::FAN),
                "fan",
                share,
                "How far apart they are in the table, or on the first knob of the module",
            )),
        ),
        (2.2, Item::Gap),
    ];
    items(desk, ui, rect, &all, wires);
}

/// The row under the picture: which table, or what is switched in the module.
fn kind(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: usize, m: Module, state: &mut State) {
    let at = |what: u32| osc(n, what);
    row(ui, rect, Align::Min, |ui| match m {
        Module::Table | Module::Cloud => {
            let param = at(knob::TABLE);
            let which = desk.value(param);
            let last = desk.info(param).max;
            let step = |desk: &mut Desk<'_, '_>, ui: &mut Ui, text: &str, by: f32| {
                let id = desk.id_of(("table", n, text));
                let said = match by < 0.0 {
                    true => format!("Oscillator {}: the table before", n + 1),
                    false => format!("Oscillator {}: the next table", n + 1),
                };
                if desk.press(ui, id, text, &said, false).clicked() && !desk.dim {
                    let to = which + by;
                    // Round, and not by way of one's own.
                    let first = tables::FIRST as f32;
                    let to = if to < first {
                        last
                    } else if to > last {
                        first
                    } else {
                        to
                    };
                    desk.set(&[(param, to)]);
                }
            };
            step(desk, ui, "<", -1.0);
            let about = tables::LIST[tables::at(which)].about;
            list_that(desk, ui, param, "", 118.0, about, "");
            step(desk, ui, ">", 1.0);
            let id = desk.id_of(("edit", n));
            let said = format!("Edit the table of oscillator {}", n + 1);
            if desk.press(ui, id, "Edit", &said, false).clicked() {
                state.page = Page::Tables;
                state.editor.osc = n;
            }
        }
        Module::Analog => {
            // The places of the plain waves on the knob.
            for (name, shape) in [
                ("Sine", 0.0),
                ("Triangle", 1.0 / 3.0),
                ("Saw", 0.667),
                ("Pulse", 1.0),
            ] {
                let id = desk.id_of(("shape", n, name));
                let on = (desk.value(at(knob::SHAPE)) - shape).abs() < 0.005;
                let said = format!("Oscillator {}: {name}", n + 1);
                if desk.press(ui, id, name, &said, on).clicked() && !desk.dim {
                    desk.set(&[(at(knob::SHAPE), shape)]);
                }
            }
        }
        Module::Stack => list(desk, ui, at(knob::WIRING), "wired", 100.0),
        Module::Bent => {
            list(desk, ui, at(knob::FIRST), "wave", 86.0);
            list(desk, ui, at(knob::SECOND), "every other", 86.0);
        }
        Module::Noise => list(desk, ui, at(knob::KIND), "kind", 100.0),
        Module::Harmonics | Module::Pluck => {}
    });
}

type Row = Vec<(f32, Item<'static>)>;

fn one(what: u32, name: &'static str, unit: Unit, about: &'static str) -> (f32, Item<'static>) {
    (1.0, Item::Knob((what, name, unit, about)))
}
fn share(what: u32, name: &'static str, about: &'static str) -> (f32, Item<'static>) {
    one(what, name, Unit::Percent, about)
}

/// What is in each module.
fn made_of(desk: &Desk<'_, '_>, n: usize, m: Module) -> Row {
    use knob::*;
    // A second warp once there is a first.
    let bent = |what: u32| desk.value(osc(n, what)) >= 0.5;
    let twice = bent(WARP_A) || bent(WARP_B);
    let mut all = match m {
        Module::Table => vec![
            share(POSITION, "position", "How far through the table"),
            (
                1.5,
                Item::Of(
                    WARP_A,
                    (AMOUNT_A, "", Unit::Percent, "How much of the first warp"),
                    "No warp",
                ),
            ),
            (
                1.5,
                match twice {
                    true => Item::Of(
                        WARP_B,
                        (AMOUNT_B, "", Unit::Percent, "How much of the second"),
                        "No other",
                    ),
                    false => Item::Gap,
                },
            ),
            (1.3, Item::List(STEPS, "frames")),
        ],
        Module::Analog => vec![
            share(
                SHAPE,
                "shape",
                "From a sine by way of a triangle and a saw to a pulse",
            ),
            share(PULSE, "pulse width", "How much of the turn a pulse is up"),
            share(
                SYNC,
                "sync",
                "Begun again by a note under it: how much faster it goes than that",
            ),
        ],
        Module::Stack => vec![
            share(DEPTH_1, "depth", "How far the first pushes what is heard"),
            one(
                COARSE_1,
                "ratio",
                Unit::Plain,
                "How many times faster it goes",
            ),
            one(FINE_1, "+", Unit::Tune, "And a part"),
            share(DEPTH_2, "depth 2", "How far the second pushes"),
            one(
                COARSE_2,
                "ratio 2",
                Unit::Plain,
                "How many times faster that one goes",
            ),
            one(FINE_2, "+", Unit::Tune, "And a part"),
            share(FEEDBACK, "itself", "How far the second pushes itself"),
        ],
        Module::Bent => vec![
            share(
                BEND,
                "bend",
                "How far a sine is hurried through its turn: from dark to bright",
            ),
            share(
                RESONANCE,
                "peak",
                "How high up the harmonics are that stand out",
            ),
        ],
        Module::Harmonics => vec![
            one(COUNT, "partials", Unit::Plain, "How many there are"),
            share(TILT, "tilt", "How much softer the high ones are"),
            share(
                ODD,
                "odd, even",
                "Only the odd ones to the left, only the even ones to the right",
            ),
            share(
                STRETCH,
                "stretch",
                "Closer together than harmonics are, or further apart",
            ),
            share(PEAK, "formant", "Where some stand out"),
            share(HEIGHT, "height", "And by how much"),
        ],
        Module::Noise => vec![
            share(COLOUR, "colour", "Dark to bright"),
            share(SMOOTH, "focus", "How much of a note there is in it"),
            share(DENSITY, "density", "How often there is something new"),
        ],
        Module::Cloud => vec![
            share(PLACE, "position", "Where in the table its grains are from"),
            share(STRAY, "spread", "How far from there each of them may be"),
            share(
                LONG,
                "length",
                "How long a grain is: from a hundredth of a second, which is rough, to a whole one",
            ),
            share(
                SCATTER,
                "scatter",
                "How far out of tune they are; or how many of them are another of the notes beside this",
            ),
            (1.8, Item::List(NOTES, "grains")),
        ],
        Module::Pluck => vec![
            share(DAMPING, "bright", "How long the high part of it lasts"),
            share(DECAY, "ring", "How long all of it does"),
            share(PLUCK, "struck", "How bright it is struck"),
            share(PICK, "where", "And where along the string"),
            share(
                STIFF,
                "stiff",
                "From a string to a bar: how far out of tune its harmonics are",
            ),
            share(
                BLOW,
                "blow",
                "Blown instead of struck: it goes on for as long as it is held",
            ),
        ],
    };
    for (_, item) in &mut all {
        match item {
            Item::Knob(k) => k.0 = osc(n, k.0),
            Item::List(what, _) | Item::Switch(what, _) => *what = osc(n, *what),
            Item::Of(what, k, _) => {
                *what = osc(n, *what);
                k.0 = osc(n, k.0);
            }
            Item::Gap => {}
        }
    }
    all
}
