//! **The wavetable synthesiser's window**: five pages, and along the bottom of
//! every one of them whatever can move something else.
//!
//! | page | |
//! |---|---|
//! | *Sound* | the three oscillators ([`osc`], drawn by [`stack`]), and under them the filters, envelopes, LFOs and how it is played ([`under`]) |
//! | *Modulation* | what moves what, as a list ([`routes`]) |
//! | *Audio rate* | what pushes what at the speed of sound ([`audio`]) |
//! | *Effects* | the eight at the end, in their order ([`effects`]) |
//! | *Tables* | where a table is drawn, frame by frame ([`editor`]) |
//!
//! There are five hundred and seventy knobs, and about seventy of them are on
//! any one page.
//!
//! What is no knob, the tables and all other lines that are drawn, is the state
//! of the processor ([`kept`]): it is changed as a whole, and a stroke is one
//! thing to undo.

mod audio;
mod drawing;
mod editor;
mod effects;
mod kept;
mod osc;
mod places;
mod routes;
mod stack;
mod under;

use applause_session::wavetable::params::{self, knob, LFOS, MACROS, OSCS, PUSHED, PUSHERS};
use applause_session::wavetable::{board, dest, presets, source, told, FAMILIES};
use egui::{vec2, Align, Layout, RichText, Sense, Ui};

use super::controls::NAME;
use super::desk::Desk;
use super::scope::Scope;
use super::signal::{Heard, Live};
use super::wires::Wires;
use super::{spectra, Head};
use crate::intent::{Intent, Preset};
use crate::theme;

pub const WIDTH: f32 = 900.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

/// How high every page is.
const PAGE: f32 = 466.0;
/// And of that the oscillators.
const OSCILLATORS: f32 = 264.0;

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
    /// Which page of each oscillator is open, and which under them.
    tabs: [usize; OSCS],
    under: usize,
    /// The envelope and the LFO that are shown.
    env: usize,
    lfo: usize,
    /// By what a line is ruled, and whether it is drawn in steps.
    grid: usize,
    steps: bool,
    /// Whether what comes out is drawn as a wave.
    wave: bool,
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
        let (page, _) = ui.allocate_exact_size(vec2(wide, PAGE), Sense::hover());
        match state.page {
            Page::Sound => {
                let (high, low) = places::top(page, OSCILLATORS);
                let third = (wide - 2.0 * places::GAP) / 3.0;
                let each = places::split(high, [third, third, 0.0]);
                for (n, rect) in each.into_iter().enumerate() {
                    osc::show(desk, ui, rect, n, now, &own, state, &wires);
                }
                let low = low.with_min_y(low.min.y + 3.0);
                under::show(desk, ui, low, live, now, &own, state, heard, &wires);
            }
            Page::Modulation => routes::show(desk, ui, page, now, &wires),
            Page::AudioRate => audio::show(desk, ui, page, now, state, &wires),
            Page::Effects => effects::show(desk, ui, page, &wires),
            Page::Tables => editor::show(desk, ui, page, now, &own, state, &wires),
        }
        let chips: Vec<usize> = (1..=source::ONE).collect();
        state.lit = wires.strip_within(desk, ui, wide, &chips, 2..=2);
    });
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
