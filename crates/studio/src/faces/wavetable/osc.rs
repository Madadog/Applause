//! **One oscillator**: what it is, what that looks like, and its knobs. The row
//! that is always there is what every oscillator has; the one under it is what
//! this one is made of, or its copies, or how a note begins.

use applause_session::wavetable::params::{knob, osc, Module};
use applause_session::wavetable::{own::Own, tables};
use egui::{pos2, Align, Rect, Ui};

use super::super::desk::{Desk, Unit};
use super::super::wires::Wires;
use super::places::{items, knobs, list, list_that, over, panel, row, tabs, title, Item, Knob};
use super::{editor, stack, Page, State};

pub const PAGES: [&str; 3] = ["Wave", "Unison", "Start"];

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
    let inner = panel(ui, rect, "");
    title(ui, rect, Align::Min, |ui| {
        desk.switch(ui, at(knob::ON), &format!("{}", n + 1));
        list(desk, ui, at(knob::MODULE), "", 84.0);
    });
    title(ui, rect, Align::Max, |ui| {
        tabs(
            desk,
            ui,
            &format!("Oscillator {}", n + 1),
            &PAGES,
            &mut state.tabs[n],
        );
    });
    let was = desk.dim;
    desk.dim = !desk.is_on(at(knob::ON));
    let m = Module::at(desk.value(at(knob::MODULE)));
    let low = inner;
    let high = over(low);
    knobs_of(desk, ui, low, n, m, state.tabs[n], wires);
    let always: [Knob<'_>; 6] = [
        (at(knob::LEVEL), "level", Unit::Percent, ""),
        (
            at(knob::PAN),
            "pan",
            Unit::Percent,
            "Where it is heard, from left to right",
        ),
        (
            at(knob::COARSE),
            "semis",
            Unit::Semis,
            "Its pitch in semitones",
        ),
        (
            at(knob::FINE),
            "fine",
            Unit::Cents,
            "And in hundredths of one",
        ),
        (
            at(knob::TO),
            "to filter 2",
            Unit::Percent,
            "All of it to the first filter, or all of it to the second",
        ),
        (
            at(knob::PAST),
            "past both",
            Unit::Percent,
            "How much of it goes past the filters",
        ),
    ];
    knobs(desk, ui, high, &always, wires);
    let high = over(high);
    let line = Rect::from_min_max(pos2(high.min.x, high.max.y - 20.0), high.max);
    kind(desk, ui, line, n, m, state);
    let picture = Rect::from_min_max(high.min, pos2(high.max.x, line.min.y - 3.0));
    stack::show(desk, ui, picture, n, now, own, &mut state.pictures, wires);
    editor::dropped(desk, ui, picture, n);
    desk.dim = was;
}

/// The row under the picture: which table, or what is switched in the module.
fn kind(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, n: usize, m: Module, state: &mut State) {
    let at = |what: u32| osc(n, what);
    row(ui, rect, Align::Min, |ui| match m {
        Module::Table => {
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
            list_that(desk, ui, param, "", 158.0, about);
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

/// The row along the bottom.
fn knobs_of(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    m: Module,
    page: usize,
    wires: &Wires<'_>,
) {
    let all = match page {
        1 => copies(),
        2 => start(),
        _ => made_of(m),
    };
    let here = |k: Knob<'static>| (osc(n, k.0), k.1, k.2, k.3);
    let all: Vec<_> = all
        .into_iter()
        .map(|(wide, item)| {
            let item = match item {
                Item::Knob(k) => Item::Knob(here(k)),
                Item::List(what, name) => Item::List(osc(n, what), name),
                Item::Switch(what, name) => Item::Switch(osc(n, what), name),
                Item::Of(what, k) => Item::Of(osc(n, what), here(k)),
            };
            (wide, item)
        })
        .collect();
    items(desk, ui, rect, &all, wires);
}

type Row = Vec<(f32, Item<'static>)>;

fn one(what: u32, name: &'static str, unit: Unit, about: &'static str) -> (f32, Item<'static>) {
    (1.0, Item::Knob((what, name, unit, about)))
}
fn share(what: u32, name: &'static str, about: &'static str) -> (f32, Item<'static>) {
    one(what, name, Unit::Percent, about)
}

fn copies() -> Row {
    use knob::*;
    vec![
        one(
            COPIES,
            "voices",
            Unit::Plain,
            "How many copies of it sound together",
        ),
        one(
            DETUNE,
            "detune",
            Unit::Cents,
            "How far the outermost are from the note",
        ),
        (1.4, Item::List(APART, "spaced")),
        share(WIDTH, "width", "How far apart they are heard"),
        share(
            BLEND,
            "blend",
            "How loud the others are beside the middle one",
        ),
        share(
            FAN,
            "fan",
            "How far apart they are in the table, or on the first knob of the module",
        ),
    ]
}

fn start() -> Row {
    use knob::*;
    vec![
        share(PHASE, "phase", "Where in the wave a note begins"),
        share(
            CHANCE,
            "chance",
            "And how far from there it may be, somewhere else each time",
        ),
        (2.4, Item::Switch(FOLLOWS, "Follows the key")),
    ]
}

/// What is in each module.
fn made_of(m: Module) -> Row {
    use knob::*;
    match m {
        Module::Table => vec![
            share(POSITION, "position", "How far through the table"),
            (
                1.5,
                Item::Of(
                    WARP_A,
                    (AMOUNT_A, "", Unit::Percent, "How much of the first warp"),
                ),
            ),
            (
                1.5,
                Item::Of(
                    WARP_B,
                    (AMOUNT_B, "", Unit::Percent, "How much of the second"),
                ),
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
    }
}
