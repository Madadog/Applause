//! **The wavetable synthesiser's window**: five pages, and along the bottom of
//! every one of them whatever can move something else.
//!
//! | page | |
//! |---|---|
//! | *Sound* | the three oscillators ([`osc`], drawn by [`stack`]); what shapes them ([`shape`]) beside what moves by itself ([`moves`]); and how it is played ([`play`]) |
//! | *Modulation* | what moves what, as a list ([`routes`]) |
//! | *Audio rate* | what pushes what at the speed of sound ([`audio`]) |
//! | *Effects* | the eight at the end, in their order ([`effects`]) |
//! | *Tables* | where a table is drawn, frame by frame ([`editor`]) |
//!
//! There are five hundred and seventy knobs. Three things keep the first page
//! short. **What does nothing as things are set is not there**: an oscillator
//! that is off has no knobs, and one with a single copy has no detune. **What is
//! swept is a knob and what is counted a small number.** And **a thing is on the
//! page once**: an envelope's tab is also what is dragged for it to move
//! something.
//!
//! What is no knob, the tables and all other lines that are drawn, is the state
//! of the processor ([`kept`]): it is changed as a whole, and a stroke is one
//! thing to undo.

mod audio;
mod drawing;
mod editor;
mod effects;
mod kept;
mod moves;
mod osc;
mod play;
mod routes;
mod shape;
mod stack;

use applause_session::wavetable::own::Own;
use applause_session::wavetable::params::{self, knob, LFOS, MACROS, OSCS, PUSHED, PUSHERS};
use applause_session::wavetable::{board, dest, presets, source, told, FAMILIES};
use egui::{vec2, Align, Layout, Rect, RichText, Sense, Ui};

use super::controls::NAME;
use super::desk::Desk;
use super::scope::Scope;
use super::signal::{Heard, Live};
use super::wires::Wires;
use super::{places, spectra, wires, Head};
use crate::intent::{Intent, Preset};
use crate::theme;

pub const WIDTH: f32 = 900.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

/// How high every page is, and the three rows of the first.
const PAGE: f32 = OSCILLATORS + SHAPED + PLAYED + 2.0 * places::GAP;
const OSCILLATORS: f32 = 248.0;
const SHAPED: f32 = 188.0;
const PLAYED: f32 = 90.0;

/// What has a chip at the bottom of the first page: what is not set anywhere,
/// but played.
const HANDS: [usize; 8] = [
    source::VELOCITY,
    source::KEY,
    source::WHEEL,
    source::PRESSURE,
    source::NOTE_BEND,
    source::CHANCE,
    source::TURN,
    source::ONE,
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Sound,
    Modulation,
    AudioRate,
    Effects,
    Tables,
}

const PAGES: [(Page, &str); 5] = [
    (Page::Sound, "Sound"),
    (Page::Modulation, "Modulation"),
    (Page::AudioRate, "Audio rate"),
    (Page::Effects, "Effects"),
    (Page::Tables, "Tables"),
];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    page: Page,
    /// Whether the rest of each oscillator is shown.
    more: [bool; OSCS],
    /// Which tab is open of what shapes the sound, and of what moves by itself.
    shape: usize,
    mover: usize,
    /// By what a line is ruled, and whether it is drawn in steps.
    grid: usize,
    steps: bool,
    /// Whether what comes out is drawn as a spectrum.
    spectrum: bool,
    /// The cell of the audio-rate matrix that was touched last: on to what,
    /// and from what.
    picked: Option<(usize, usize)>,
    /// The slot of the wire the pointer is on the tag of.
    lit: Option<u32>,
    /// The sound it was last set to, changed since or not.
    sound: Option<&'static str>,
    kept: kept::Kept,
    pictures: stack::Pictures,
    editor: editor::State,
    top: spectra::Top,
    scope: Scope,
}

/// The row over it all: which sound this is, the one before and the one after,
/// and the pages.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.wavetable;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let id = desk.id_of(("page", name));
        let said = format!("{name} page");
        if desk
            .press(ui, id, name, &said, state.page == *page)
            .clicked()
        {
            state.page = *page;
        }
    }
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        sounds(desk, ui, state)
    });
}

fn sounds(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut State) {
    let now = super::presets::current(desk.instance);
    state.sound = now.or(state.sound);
    ui.add_space(2.0);
    ui.label(RichText::new("Sound").size(NAME).color(theme::text_dim()));
    let all = presets();
    let at = state
        .sound
        .and_then(|s| all.iter().position(|p| p.name == s));
    let mut to = None;
    let last = desk.id_of("last");
    if desk.press(ui, last, "<", "Last sound", false).clicked() {
        to = Some(at.map_or(all.len() - 1, |k| (k + all.len() - 1) % all.len()));
    }
    let untouched = desk.instance.params.is_empty() && desk.instance.state.is_none();
    let said = match (now, state.sound) {
        (Some(name), _) => name.to_string(),
        (None, _) if untouched => "as it starts".into(),
        (None, Some(name)) => format!("{name}, changed"),
        (None, None) => "your own".into(),
    };
    let list = egui::ComboBox::from_id_salt(desk.id_of("sound"))
        .selected_text(RichText::new(&said).size(NAME + 0.5))
        .width(190.0)
        .height(560.0)
        .show_ui(ui, |ui| {
            let names: Vec<_> = all.iter().map(|p| (p.family, p.name)).collect();
            to = super::families::pick(ui, 22, &FAMILIES, &names, now.and(at)).or(to);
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
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    let state = &mut state.wavetable;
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
    let own = state.kept.read(desk);
    let wires = wired(desk, now, state.lit);
    let wide = WIDTH - 16.0;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(places::GAP, places::GAP);
        // The window is as high whichever page is open: on the others every chip
        // is at the bottom, in a row of its own.
        let first = state.page == Page::Sound;
        let high = if first { PAGE } else { PAGE - wires::CHIPS };
        let (page, _) = ui.allocate_exact_size(vec2(wide, high), Sense::hover());
        match state.page {
            Page::Sound => sound(desk, ui, page, live, now, &own, state, heard, &wires),
            Page::Modulation => routes::show(desk, ui, page),
            Page::AudioRate => audio::show(desk, ui, page, now, state, &wires),
            Page::Effects => effects::show(desk, ui, page, &wires),
            Page::Tables => editor::show(desk, ui, page, now, &own, state),
        }
        state.lit = match first {
            true => wires.strip_beside(desk, ui, wide, (&HANDS, 54.0), 2..=2),
            false => {
                let all: Vec<usize> = (1..=source::ONE).collect();
                wires.strip_within(desk, ui, wide, &all, 2..=2)
            }
        };
    });
}

/// The first page: what makes the sound, what shapes it and what moves that,
/// and how it is played.
#[allow(clippy::too_many_arguments)]
fn sound(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    page: Rect,
    live: &Live,
    now: Option<&[f32]>,
    own: &Own,
    state: &mut State,
    heard: &Heard,
    wires: &Wires<'_>,
) {
    let mut y = page.min.y;
    let mut row = |high: f32| {
        let at = Rect::from_x_y_ranges(page.x_range(), y..=y + high);
        y += high + places::GAP;
        at
    };
    let third = (page.width() - 2.0 * places::GAP) / 3.0;
    let each = places::split(row(OSCILLATORS), [third, third, 0.0]);
    for (n, rect) in each.into_iter().enumerate() {
        osc::show(desk, ui, rect, n, now, own, state, wires);
    }
    let half = (page.width() - places::GAP) * 0.5;
    let [left, right] = places::split(row(SHAPED), [half, 0.0]);
    shape::show(desk, ui, left, live, now, state, wires);
    moves::show(desk, ui, right, now, own, state, wires);
    play::show(desk, ui, row(PLAYED), live, now, state, heard, wires);
}

/// The slots, and where everything that is in one is now.
fn wired(desk: &Desk<'_, '_>, now: Option<&[f32]>, lit: Option<u32>) -> Wires<'static> {
    let mut at = Vec::new();
    if let Some(r) = now {
        at = vec![None; board().sources.len()];
        for n in 0..params::ENVS {
            at[source::ENV + n] = Some(r[told::ENV + 3 * n + 2]);
        }
        for n in 0..LFOS {
            at[source::LFO + n] = Some(r[told::LFO + n]);
        }
        for n in 0..MACROS {
            at[source::MACROS + n] = Some(desk.value(params::macro_at(n)));
        }
        at[source::VELOCITY] = Some(r[told::VELOCITY]);
        at[source::KEY] = Some((r[told::TONE] - 60.0) / 60.0);
        at[source::WHEEL] = Some(r[told::WHEEL]);
        at[source::PRESSURE] = Some(r[told::PRESSURE]);
        at[source::ONE] = Some(1.0);
    }
    Wires::read(desk, board(), at, lit)
}

/// Where a cell of the audio-rate matrix is among what can be moved.
fn cell_of(to: usize, from: usize) -> usize {
    debug_assert!(to < PUSHED && from < PUSHERS);
    dest::CELLS + PUSHERS * to + from
}

/// Whether oscillator `n` takes part: it is on, and heard or pushing.
fn takes_part(desk: &Desk<'_, '_>, n: usize) -> bool {
    desk.is_on(params::osc(n, knob::ON))
}
