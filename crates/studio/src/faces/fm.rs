//! **The FM synthesiser's window**: the matrix, one operator at a time, and all
//! that is not an operator's.
//!
//! | | |
//! |---|---|
//! | left | who pushes whom: as a table ([`matrix`]), or as eight dots with arrows between them ([`map`]) |
//! | right | the operator that is picked: its wave, its envelope, its tuning ([`operator`]) |
//! | under them | the filter, the LFOs, the free envelope and how it is played, a page each; and what comes out ([`rest`]) |
//! | *Graph* | instead of all that, what goes into what inside each note, and effects on every note by itself ([`graph`]) |
//! | along the bottom | everything that can move something else ([`super::wires`]) |
//!
//! There are four hundred knobs, and a hundred of them are always here. An
//! operator is picked by its number wherever that is written.

mod graph;
mod map;
mod matrix;
mod operator;
mod rest;

use applause_session::fm::params::{self, knob, op, LFOS, MACROS, OPS};
use applause_session::fm::presets::{presets, FAMILIES};
use applause_session::fm::{board, dest, source, told};
use applause_session::parts::env::knob as env;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, UiBuilder,
};

use super::controls::NAME;
use super::desk::Desk;
use super::scope::Scope;
use super::signal::{Heard, Live};
use super::wires::Wires;
use super::{note_graph, spectra, Head};
use crate::intent::{Intent, Preset};
use crate::theme;

pub const WIDTH: f32 = 876.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

const GAP: f32 = 6.0;
/// What a knob takes up here.
const CELL: egui::Vec2 = vec2(46.0, 60.0);
/// The edge of a panel, and the row its name is in.
const EDGE: f32 = 8.0;
const TITLE: f32 = 20.0;

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    /// The operator that is picked, from 0.
    pub op: usize,
    /// Whether the matrix is drawn as dots and arrows.
    pub map: bool,
    /// Whether the graph is shown, and which of its boxes was clicked last.
    pub graph: bool,
    chosen: u8,
    /// Which of [`rest::PAGES`] is open.
    pub page: usize,
    /// Whether what comes out is drawn as a spectrum.
    pub spectrum: bool,
    /// The operator an arrow is being pulled out of, and whether it has left it.
    pulled: Option<(usize, bool)>,
    /// The slot of the wire the pointer is on the tag of.
    lit: Option<u32>,
    /// The sound it was last set to, changed since or not.
    sound: Option<&'static str>,
    top: spectra::Top,
    scope: Scope,
}

/// The row over it all: which sound this is, the one before and the one after.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.fm;
    let now = super::presets::current(desk.instance);
    state.sound = now.or(state.sound);
    ui.add_space(6.0);
    let id = desk.id_of("graph");
    let page = desk.press(ui, id, "Graph", "Graph page", state.graph);
    if page.clicked() {
        state.graph = !state.graph;
    }
    page.on_hover_text("What goes into what inside each note, and effects on every note by itself");
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(2.0);
        let dim = |text: &str| RichText::new(text).size(NAME).color(theme::text_dim());
        ui.label(dim("Sound"));
        let all = presets();
        let at = state.sound;
        let at = at.and_then(|s| all.iter().position(|p| p.name == s));
        let mut to = None;
        let last = desk.id_of("last");
        if desk.press(ui, last, "<", "Last sound", false).clicked() {
            to = Some(at.map_or(all.len() - 1, |k| (k + all.len() - 1) % all.len()));
        }
        let untouched = desk.instance.params.is_empty();
        let said = match (now, state.sound) {
            (Some(name), _) => name.to_string(),
            (None, _) if untouched => "as it starts".into(),
            (None, Some(name)) => format!("{name}, changed"),
            (None, None) => "your own".into(),
        };
        let list = egui::ComboBox::from_id_salt(desk.id_of("sound"))
            .selected_text(RichText::new(&said).size(NAME + 0.5))
            .width(190.0)
            .height(520.0)
            .show_ui(ui, |ui| {
                let names: Vec<_> = all.iter().map(|p| (p.family, p.name)).collect();
                to = super::families::pick(ui, 18, &FAMILIES, &names, now.and(at)).or(to);
            });
        super::retro::named(&list.response, "Which sound", &said);
        let next = desk.id_of("next");
        if desk.press(ui, next, ">", "Next sound", false).clicked() {
            to = Some(at.map_or(0, |k| (k + 1) % all.len()));
        }
        if let Some(preset) = to.map(|k| &all[k]) {
            state.sound = Some(preset.name);
            let load = Preset::Load(desk.instance.id, preset.name.into());
            desk.out.push(Intent::Preset(load));
        }
    });
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.fm;
    state.op = state.op.min(OPS - 1);
    desk.many = true;
    spectra::listen(live, heard, 0.12);
    live.settles = 8;
    state.top.follow(live);
    let now: Option<Vec<f32>> = live
        .told
        .last()
        .filter(|r| r.len() == told::COUNT && r[told::VOICES] > 0.0)
        .map(<[f32]>::to_vec);
    let now = now.as_deref();
    let mut wires = wired(desk, now, state.lit);
    note_graph::names(&mut wires, board(), &graph::plan(desk));

    let wide = WIDTH - 16.0;
    let row = |ui: &mut Ui, height: f32| {
        let (rect, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
        rect
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let first = row(ui, 306.0);
        if state.graph {
            let second = row(ui, 156.0);
            within(desk, ui, [first, second], live, now, state, heard, &wires);
            let chips = chips(state.op);
            state.lit = wires.strip(desk, ui, wide, &chips, 2);
            return;
        }
        let [left, right] = split(first, [330.0, 0.0]);
        whom(desk, ui, left, now, state, &wires);
        operator::show(desk, ui, right, now, state, &wires);
        let second = row(ui, 156.0);
        rest::show(desk, ui, second, live, now, state, heard, &wires);
        let chips = chips(state.op);
        state.lit = wires.strip(desk, ui, wide, &chips, 2);
    });
}

/// The graph: the picture, and under it the box that was clicked beside what comes
/// out.
#[allow(clippy::too_many_arguments)]
fn within(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    [first, second]: [Rect; 2],
    live: &Live,
    now: Option<&[f32]>,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let matrix = graph::Matrix(wires);
    let before = state.chosen;
    note_graph::canvas(desk, ui, first, &mut state.chosen, &matrix);
    let [left, right] = split(second, [second.width() - rest::OUTPUT - GAP, 0.0]);
    note_graph::chosen(desk, ui, left, &mut state.chosen, &matrix);
    // The operator that is picked is the same on both pages, for its envelope to be
    // among the chips.
    if let Some(n) = graph::operator(state.chosen).filter(|_| state.chosen != before) {
        state.op = n;
    }
    rest::out(desk, ui, right, live, now, state, heard, wires);
}

/// The slots, the knobs that are wires of their own, and where everything is.
fn wired(desk: &Desk<'_, '_>, now: Option<&[f32]>, lit: Option<u32>) -> Wires<'static> {
    let mut at = Vec::new();
    if let Some(r) = now {
        at = vec![None; board().sources.len()];
        for n in 0..LFOS {
            at[source::LFO + n] = Some(r[told::LFO + n]);
        }
        at[source::FILTER_ENV] = Some(r[told::OTHERS + 2]);
        at[source::FREE_ENV] = Some(r[told::OTHERS + 5]);
        for n in 0..OPS {
            at[source::OP_ENV + n] = Some(r[told::ENV + n]);
        }
        at[source::VELOCITY] = Some(r[told::VELOCITY]);
        at[source::KEY] = Some((r[told::TONE] - 60.0) / 60.0);
        at[source::WHEEL] = Some(r[told::WHEEL]);
        at[source::PRESSURE] = Some(r[told::PRESSURE]);
        for n in 0..MACROS {
            at[source::MACROS + n] = Some(desk.value(params::macro_at(n)));
        }
    }
    let mut wires = Wires::read(desk, board(), at, lit);
    let filter = desk.value(params::FILTER_ENV);
    wires.own(source::FILTER_ENV, dest::CUTOFF, filter);
    for n in 0..OPS {
        let place = dest::op(dest::PLACE, n);
        let by = |what: u32| desk.value(op(n, what));
        wires.own(source::OP_ENV + n, place, by(knob::PLACE_ENV));
        wires.own(source::LFO, place, by(knob::PLACE_LFO));
    }
    wires
}

/// What has a chip: of the operators' envelopes, that of the one that is picked.
fn chips(op: usize) -> [usize; 16] {
    [
        source::LFO,
        source::LFO + 1,
        source::LFO + 2,
        source::OP_ENV + op,
        source::FILTER_ENV,
        source::FREE_ENV,
        source::VELOCITY,
        source::KEY,
        source::WHEEL,
        source::PRESSURE,
        source::NOTE_BEND,
        source::CHANCE,
        source::MACROS,
        source::MACROS + 1,
        source::MACROS + 2,
        source::MACROS + 3,
    ]
}

/// Who pushes whom, one way or the other.
fn whom(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    now: Option<&[f32]>,
    state: &mut State,
    wires: &Wires<'_>,
) {
    let inner = panel(ui, rect, "Matrix");
    in_title(ui, rect, |ui| {
        for (map, name) in [(true, "Map"), (false, "Table")] {
            let id = desk.id_of(("view", name));
            let said = format!("{name} of who modulates whom");
            if desk.press(ui, id, name, &said, state.map == map).clicked() {
                state.map = map;
            }
        }
        ui.add_space(4.0);
        map::algorithms(desk, ui);
    });
    match state.map {
        true => map::show(desk, ui, inner, now, state, wires),
        false => matrix::show(desk, ui, inner, now, state, wires),
    }
}

/// The first knob of an operator's envelope.
fn envelope_of(n: usize) -> u32 {
    debug_assert_eq!(env::DELAY, 0);
    op(n, knob::ENVELOPE)
}

/// What pushes one way is in the window's colour, and what pushes the other in
/// this.
fn against() -> Color32 {
    crate::visualiser::tint(6)
}

fn sign(desk: &Desk<'_, '_>, amount: f32) -> Color32 {
    match amount < 0.0 {
        true => against(),
        false => desk.accent,
    }
}

/// A box with a name, and what is left of it under the name.
fn panel(ui: &Ui, rect: Rect, title: &str) -> Rect {
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(5),
        theme::row_alt(),
        Stroke::new(1.0, theme::grid()),
        StrokeKind::Inside,
    );
    p.text(
        pos2(rect.min.x + EDGE, rect.min.y + TITLE * 0.5),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(NAME + 0.5),
        theme::text(),
    );
    Rect::from_min_max(
        rect.min + vec2(EDGE, TITLE),
        rect.max - vec2(EDGE, EDGE - 2.0),
    )
}

/// The row a panel's name is in, filled from its right.
fn in_title(ui: &mut Ui, panel: Rect, add: impl FnOnce(&mut Ui)) {
    let row = Rect::from_min_max(
        panel.min + vec2(EDGE, 0.0),
        pos2(panel.max.x - EDGE + 3.0, panel.min.y + TITLE + 1.0),
    );
    let layout = Layout::right_to_left(Align::Center);
    let mut row = ui.new_child(UiBuilder::new().max_rect(row).layout(layout));
    row.spacing_mut().item_spacing.x = 4.0;
    add(&mut row);
}

/// `n` places side by side in `rect`, so wide; the last has what is left.
fn split<const N: usize>(rect: Rect, widths: [f32; N]) -> [Rect; N] {
    let mut x = rect.min.x;
    let mut at = 0;
    widths.map(|w| {
        at += 1;
        let to = if at == N { rect.max.x } else { x + w };
        let one = Rect::from_x_y_ranges(x..=to, rect.y_range());
        x = to + GAP;
        one
    })
}

/// The `k`th of `n` knobs across the bottom of `rect`, or across the top of it if
/// it is as high as one.
fn cell(rect: Rect, k: usize, n: usize) -> Rect {
    let wide = rect.width() / n as f32;
    let left = pos2(rect.min.x + k as f32 * wide, rect.max.y - CELL.y);
    Rect::from_min_size(left, vec2(wide, CELL.y))
}
