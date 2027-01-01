//! **The synth's window**: the whole of it on one page, read from left to right
//! and from the top down. What makes the sound, what shapes it, how it is played.
//!
//! | row | |
//! |---|---|
//! | 1 | two oscillators, each with its wave as it is now and copies of its own; and how loud everything is that makes a sound |
//! | 2 | the filter over the sound that comes out; and what moves by itself, three envelopes and two LFOs, a tab each |
//! | 3 | what goes past the filter, and an effect on every note in three places ([`patch`]) |
//! | 4 | how the voices are played; and what comes out |
//! | 5 | what a hand moves, and everything that moves something else ([`cords`]) |
//!
//! Three things keep it short. **What does nothing as things are set is not
//! there**: a wave with no width has no knob for it, one copy has no detune, and
//! the arpeggio's are there while it plays. **What is swept is a knob, what is
//! loud a fader, and what is counted a small number**, so that the knobs are the
//! ones a hand goes to. And **a thing is on the page once**: an envelope's tab is
//! also what is dragged for it to move something.
//!
//! The **Graph** button at the top has the whole of row 3 in place of the
//! oscillators and the filter: every box and every wire inside a note.
//!
//! The pictures are the controls ([`pictures`]): the waves, the filter and the
//! envelopes are dragged. Everything in them has a knob under it as well.

pub mod cords;
pub mod patch;
pub(super) mod pictures;

use applause_session::synth::filter::Kind;
use applause_session::synth::matrix::{Dest, Source};
use applause_session::synth::param::{self as p, PLAYS};
use applause_session::synth::{presets, told, N_VOICES};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder,
};

use self::cords::Cords;
use super::controls::NAME;
use super::desk::{Desk, Unit};
use super::note_graph;
use super::signal::{Heard, Live};
use super::spectra;
use crate::intent::{Intent, Preset};
use crate::theme;

/// How wide it all is.
pub const WIDTH: f32 = 876.0;
const GAP: f32 = 6.0;
/// What a knob takes up here.
const CELL: egui::Vec2 = vec2(46.0, 60.0);
/// The edge of a panel, and the row its name is in.
const EDGE: f32 = 8.0;
const TITLE: f32 = 20.0;

/// One oscillator's knobs.
struct Osc {
    wave: u32,
    morph: u32,
    width: u32,
    octave: u32,
    semi: u32,
    fine: u32,
    unison: u32,
    detune: u32,
    spread: u32,
}

const OSCS: [Osc; 2] = [
    Osc {
        wave: p::WAVE,
        morph: p::MORPH,
        width: p::PWM,
        octave: p::OCTAVE,
        semi: p::SEMI,
        fine: p::FINE,
        unison: p::UNISON,
        detune: p::DETUNE,
        spread: p::SPREAD,
    },
    Osc {
        wave: p::WAVE_2,
        morph: p::MORPH_2,
        width: p::PWM_2,
        octave: p::OCTAVE_2,
        semi: p::SEMI_2,
        fine: p::FINE_2,
        unison: p::UNISON_2,
        detune: p::DETUNE_2,
        spread: p::SPREAD_2,
    },
];

/// The three envelopes': attack, decay, sustain, release and curve.
const ENVS: [[u32; 5]; 3] = [
    [p::ATTACK, p::DECAY, p::SUSTAIN, p::RELEASE, p::CURVE],
    [
        p::FENV_ATTACK,
        p::FENV_DECAY,
        p::FENV_SUSTAIN,
        p::FENV_RELEASE,
        p::FENV_CURVE,
    ],
    [
        p::MENV_ATTACK,
        p::MENV_DECAY,
        p::MENV_SUSTAIN,
        p::MENV_RELEASE,
        p::MENV_CURVE,
    ],
];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    /// Which tab is open, of [`cords::MADE`]: the amp's envelope, the filter's,
    /// the third, or one of the LFOs.
    pub tab: usize,
    /// Whether the graph is shown, and which of its boxes was clicked last.
    pub graph: bool,
    pub chosen: u8,
    /// The slot of the cord the pointer is on the tag of.
    lit: Option<u32>,
    /// The sound it was last set to, changed since or not.
    sound: Option<&'static str>,
    top: spectra::Top,
    l: Vec<f32>,
    r: Vec<f32>,
}

/// The row over it all: which sound this is, the one before and the one after.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.synth;
    let on = super::presets::current(desk.instance);
    state.sound = on.or(state.sound);
    ui.add_space(6.0);
    let id = desk.id_of("graph");
    let page = desk.press(ui, id, "Graph", "Graph page", state.graph);
    if page.clicked() {
        state.graph = !state.graph;
    }
    page.on_hover_text("What goes into what inside every note, and effects on each by itself");
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(2.0);
        let dim = |text: &str| RichText::new(text).size(NAME).color(theme::text_dim());
        ui.label(dim("Sound"));
        let all = presets::all();
        let at = state
            .sound
            .and_then(|s| all.iter().position(|p| p.name == s));
        let mut to = None;
        let last = desk.id_of("last");
        if desk.press(ui, last, "<", "Last sound", false).clicked() {
            to = Some(at.map_or(all.len() - 1, |k| (k + all.len() - 1) % all.len()));
        }
        let untouched = super::presets::untouched(desk.instance);
        let text = match (on, state.sound) {
            (Some(name), _) => name.to_string(),
            (None, Some(_) | None) if untouched => "as it starts".into(),
            (None, Some(name)) => format!("{name}, changed"),
            (None, None) => "your own".into(),
        };
        let list = egui::ComboBox::from_id_salt(desk.id_of("sound"))
            .selected_text(RichText::new(&text).size(NAME + 0.5))
            .width(180.0)
            .height(460.0)
            .show_ui(ui, |ui| {
                let mut above = None;
                for (k, p) in all.iter().enumerate() {
                    if above != Some(p.family) {
                        above = Some(p.family);
                        ui.label(dim(p.family.name()));
                    }
                    if ui.selectable_label(at == Some(k), p.name).clicked() {
                        to = Some(k);
                    }
                }
            });
        super::retro::named(&list.response, "Which sound", &text);
        let next = desk.id_of("next");
        if desk.press(ui, next, ">", "Next sound", false).clicked() {
            to = Some(at.map_or(0, |k| (k + 1) % all.len()));
        }
        if let Some(p) = to.map(|k| &all[k]) {
            state.sound = Some(p.name);
            desk.out.push(Intent::Preset(Preset::Load(
                desk.instance.id,
                p.name.into(),
            )));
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
    let state = &mut state.synth;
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
    let cords = Cords::read(desk, now, state.lit);

    let wide = WIDTH - 16.0;
    let row = |ui: &mut Ui, height: f32| {
        let (rect, _) = ui.allocate_exact_size(vec2(wide, height), Sense::hover());
        rect
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        if state.graph {
            let high = 170.0 + GAP + patch::STRIP;
            let whole = row(ui, high);
            let poly = patch::Poly(&cords);
            note_graph::canvas(desk, ui, whole, &mut state.chosen, &poly);
            let [chosen, moves] = split(row(ui, 188.0), [396.0, 0.0]);
            note_graph::chosen(desk, ui, chosen, &mut state.chosen, &poly);
            movers(desk, ui, moves, state, now, &cords);
        } else {
            let [one, two, loud] = split(row(ui, 170.0), [298.0, 298.0, 0.0]);
            oscillator(desk, ui, one, 0, now, &cords);
            oscillator(desk, ui, two, 1, now, &cords);
            mix(desk, ui, loud, &cords);
            let [sieve, moves] = split(row(ui, 188.0), [396.0, 0.0]);
            filter(desk, ui, sieve, live, state, heard, &cords);
            movers(desk, ui, moves, state, now, &cords);
            let slim = row(ui, patch::STRIP);
            patch::strip(desk, ui, slim, &cords);
        }
        let [voices, out] = split(row(ui, TITLE + CELL.y + 8.0), [500.0, 0.0]);
        played(desk, ui, voices, now);
        comes_out(desk, ui, out, live, state, heard, &cords);
        state.lit = cords::strip(desk, ui, wide, &cords);
    });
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

/// Where the `k`th knob along the bottom of what is in a panel goes.
fn cell(inner: Rect, k: usize) -> Rect {
    let left = pos2(inner.min.x + k as f32 * CELL.x, inner.max.y - CELL.y);
    Rect::from_min_size(left, CELL)
}

/// The picture over them.
fn over(inner: Rect) -> Rect {
    Rect::from_min_max(
        inner.min + vec2(0.0, 3.0),
        inner.max - vec2(0.0, CELL.y + 4.0),
    )
}

/// A line between the knobs before `x` and those after it.
fn divide(ui: &Ui, inner: Rect, x: f32) {
    let y = inner.max.y - CELL.y + 6.0..=inner.max.y - 6.0;
    let line = Stroke::new(1.0, theme::grid());
    ui.painter().vline(inner.min.x + x, y, line);
}

/// `n` panels side by side in `rect`, so wide; the last has what is left.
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

/// One oscillator: its pitch, its wave, what the second does to the first, and
/// how many there are of it.
fn oscillator(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    n: usize,
    now: Option<&[f32]>,
    cords: &Cords,
) {
    let osc = &OSCS[n];
    let inner = panel(ui, rect, "");
    let name = Rect::from_min_size(rect.min + vec2(EDGE - 2.0, 2.0), vec2(82.0, 17.0));
    let (from, title) = [
        (Source::Osc1, "Oscillator 1"),
        (Source::Osc2, "Oscillator 2"),
    ][n];
    cords::source(desk, ui, name, from, title, cords);
    pictures::wave(desk, ui, over(inner), n, now, cords);

    // The pitch, at the right of the name: three numbers.
    let mut right = rect.max.x - EDGE;
    let mut whole = Rect::NOTHING;
    for (param, name, wide, unit) in [
        (osc.fine, "fine", 62.0, Unit::Cents),
        (osc.semi, "semi", 52.0, Unit::Semis),
        (osc.octave, "oct", 42.0, Unit::Semis),
    ] {
        let at = pos2(right - wide, rect.min.y + 3.0);
        let field = Rect::from_min_size(at, vec2(wide, 16.0));
        desk.field_at(ui, field, param, name, &|i, v| unit.say(i, v), unit);
        whole = whole.union(field);
        right -= wide + 6.0;
    }
    cords::under(desk, ui, whole, [Dest::Pitch, Dest::Pitch2][n], cords);

    let at = |k| cell(inner, k);
    if n == 0 {
        cords::knob(
            desk,
            ui,
            at(0),
            p::CROSS,
            "fm",
            Unit::Percent,
            Dest::Cross,
            cords,
        )
        .on_hover_text("How far oscillator 2 pushes this one about: bells, tines and growls");
    } else {
        let mut row = at(0);
        row.min.y += 14.0;
        let mut row = ui.new_child(UiBuilder::new().max_rect(row));
        desk.switch(&mut row, p::SYNC, "Sync")
            .on_hover_text("It begins again whenever oscillator 1 does: move its pitch to hear it");
    }
    // Only a wave between the square and the pulse has a width.
    let place = p::place(desk.value(osc.wave), desk.value(osc.morph));
    if place > 3.0 || cords.on([Dest::Wave, Dest::Wave2][n]).next().is_some() {
        let to = [Dest::Width, Dest::Width2][n];
        cords::knob(
            desk,
            ui,
            at(1),
            osc.width,
            "width",
            Unit::Percent,
            to,
            cords,
        );
    }

    divide(ui, inner, 2.0 * CELL.x);
    let as_first = |v: f32| n == 1 && v < 0.5;
    desk.knob_saying(
        ui,
        at(2),
        osc.unison,
        "unison",
        Unit::Plain,
        &|v| match as_first(v) {
            true => "as 1".into(),
            false => format!("{v:.0}"),
        },
    )
    .on_hover_text(match n {
        0 => "How many of it there are",
        _ => "How many of it there are: at the bottom, as many as of oscillator 1",
    });
    // Whose copies they are: until it has some, the second has the first's.
    let follows = as_first(desk.value(osc.unison));
    let from = if follows { &OSCS[0] } else { osc };
    let copies = desk.value(from.unison).round() as usize;
    if copies < 2 {
        return;
    }
    if !follows {
        cords::knob(
            desk,
            ui,
            at(3),
            osc.detune,
            "detune",
            Unit::Cents,
            [Dest::Detune, Dest::Detune2][n],
            cords,
        );
        desk.knob_at(ui, at(4), osc.spread, "spread", Unit::Percent)
            .on_hover_text("How far to the left and the right they stand");
    }
    let mut picture = cell(inner, 5);
    picture.max.x = inner.max.x;
    picture.min += vec2(2.0, 4.0);
    let (detune, spread) = (desk.value(from.detune), desk.value(from.spread));
    let tint = match follows {
        true => theme::text_dim(),
        false => desk.accent,
    };
    pictures::copies(ui, picture, copies, detune, spread, tint);
}

/// How loud everything is that makes a sound.
fn mix(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, cords: &Cords) {
    /// The two lines under the faders, for what the sub and the noise are.
    const LINES: f32 = 36.0;
    let inner = panel(ui, rect, "Mix");
    let all = [
        (p::OSC_LEVEL, "osc 1", Dest::Level),
        (p::OSC_LEVEL_2, "osc 2", Dest::Level2),
        (p::RING, "ring", Dest::Ring),
        (p::SUB_LEVEL, "sub", Dest::Sub),
        (p::NOISE, "noise", Dest::Noise),
    ];
    let wide = inner.width() / all.len() as f32;
    let column = |k: usize| {
        let left = inner.min + vec2(k as f32 * wide, 0.0);
        Rect::from_min_size(left, vec2(wide, inner.height()))
    };
    for (k, (param, name, to)) in all.into_iter().enumerate() {
        let mut at = column(k);
        at.max.y -= LINES;
        // The two that are set here have their chips here.
        let from = match param {
            p::SUB_LEVEL => Some(Source::Sub),
            p::NOISE => Some(Source::Noise),
            _ => None,
        };
        let named = if from.is_some() { "" } else { name };
        let resp = cords::fader(desk, ui, at, param, named, to, cords);
        if let Some(from) = from {
            let top = Rect::from_center_size(at.center_top() + vec2(0.0, 5.0), vec2(38.0, 15.0));
            cords::source(desk, ui, top, from, name, cords);
        }
        if param == p::RING {
            resp.on_hover_text("The two oscillators multiplied: metal and robots");
        }
    }
    let line = |k: usize, n: usize| {
        let at = column(k);
        let top = at.max.y - LINES + 3.0 + n as f32 * 17.0;
        Rect::from_min_size(pos2(at.min.x + 1.0, top), vec2(wide - 3.0, 15.0))
    };
    // What a sound is like is there while there is any of it.
    let there =
        |desk: &Desk<'_, '_>, level, to| desk.reads(level).0 > 0.0 || cords.on(to).next().is_some();
    let sub = there(desk, p::SUB_LEVEL, Dest::Sub) || cords.used(Source::Sub);
    let noise = there(desk, p::NOISE, Dest::Noise) || cords.used(Source::Noise);
    if sub {
        desk.picked_at(ui, line(3, 0), p::SUB_WAVE, "", &str::to_lowercase);
        let octaves = |i: &applause_session::ParamInfo, v| format!("{} oct", Unit::Semis.say(i, v));
        desk.field_at(ui, line(3, 1), p::SUB_OCTAVE, "", &octaves, Unit::Semis);
    }
    if noise {
        let colour = |_: &applause_session::ParamInfo, v: f32| match (v * 100.0).round() {
            0.0 => "white".into(),
            v if v < 0.0 => format!("dark {:.0}", -v),
            v => format!("light {v:.0}"),
        };
        desk.field_at(ui, line(4, 0), p::NOISE_COLOUR, "", &colour, Unit::Percent)
            .on_hover_text("From a rumble to a hiss");
    }
}

/// The filter: what it is, and what opens it.
fn filter(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &mut Live,
    state: &mut State,
    heard: &Heard,
    cords: &Cords,
) {
    let inner = panel(ui, rect, "Filter");
    in_title(ui, rect, |ui| desk.pills(ui, p::FILTER, &Kind::NAMES));
    pictures::filter(desk, ui, over(inner), live, state, heard);
    let at = |k| cell(inner, k);
    for (k, (param, name, unit, to)) in [
        (p::CUTOFF, "cutoff", Unit::Hz, Dest::Cutoff),
        (p::RESONANCE, "peak", Unit::Plain, Dest::Resonance),
        (p::DRIVE, "drive", Unit::Percent, Dest::Drive),
    ]
    .into_iter()
    .enumerate()
    {
        cords::knob(desk, ui, at(k), param, name, unit, to, cords);
    }
    let off = |i: &applause_session::ParamInfo, v: f32| match v <= i.min {
        true => "off".into(),
        false => Unit::Hz.say(i, v),
    };
    cords::knob_saying(
        desk,
        ui,
        at(3),
        p::LOW_CUT,
        "low cut",
        Unit::Hz,
        &off,
        Dest::LowCut,
        cords,
    )
    .on_hover_text("What is under this is taken out, to leave room for the bass");
    divide(ui, inner, 4.0 * CELL.x);
    desk.knob_at(ui, at(4), p::ENV_AMOUNT, "env", Unit::Octaves)
        .on_hover_text("How far the filter envelope opens it");
    desk.knob_at(ui, at(5), p::VEL_FILTER, "velocity", Unit::Octaves)
        .on_hover_text("How much further a hard note opens it");
    desk.knob_at(ui, at(6), p::KEY_TRACK, "keys", Unit::Percent)
        .on_hover_text("How far it follows the keyboard");
    cords::knob(
        desk,
        ui,
        at(7),
        p::FILTER_FM,
        "fm",
        Unit::Percent,
        Dest::FilterFm,
        cords,
    )
    .on_hover_text("How far oscillator 2 moves it, as fast as it goes itself: growls and vowels");
}

/// One LFO's knobs.
struct Lfo {
    rate: u32,
    shape: u32,
    sync: u32,
    division: u32,
    ratio: u32,
    tone: u32,
    fade: u32,
    together: u32,
}

const LFOS: [Lfo; 2] = [
    Lfo {
        rate: p::LFO_RATE,
        shape: p::LFO_SHAPE,
        sync: p::LFO_SYNC,
        division: p::LFO_DIVISION,
        ratio: p::LFO_RATIO,
        tone: p::LFO_HZ,
        fade: p::LFO_FADE,
        together: p::LFO_TOGETHER,
    },
    Lfo {
        rate: p::LFO_2_RATE,
        shape: p::LFO_2_SHAPE,
        sync: p::LFO_2_SYNC,
        division: p::LFO_2_DIVISION,
        ratio: p::LFO_2_RATIO,
        tone: p::LFO_2_HZ,
        fade: p::LFO_2_FADE,
        together: p::LFO_2_TOGETHER,
    },
];

/// What moves by itself: a tab for each, and what the one that is open is set
/// with.
fn movers(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    state: &mut State,
    now: Option<&[f32]>,
    cords: &Cords,
) {
    let inner = panel(ui, rect, "");
    let row = Rect::from_min_max(
        rect.min + vec2(EDGE, 3.0),
        pos2(rect.max.x - EDGE, rect.min.y + TITLE + 1.0),
    );
    state.tab = cords::tabs(desk, ui, row, 60.0, state.tab.min(4), cords);
    let at = |k| cell(inner, k);
    let picture = over(inner);
    if let Some(n) = state.tab.checked_sub(ENVS.len()) {
        let lfo = &LFOS[n];
        let of = desk.value(lfo.sync);
        in_title(ui, rect, |ui| {
            desk.pills(ui, lfo.sync, &p::LFO_SYNCS);
        });
        pictures::lfo(desk, ui, picture, lfo.shape, now.map(|r| r[told::LFO + n]));
        if of == p::NOTE {
            desk.knob_at(ui, at(0), lfo.ratio, "times", Unit::Plain)
                .on_hover_text("How many times it goes round while the note does once");
        } else if of == p::SONG {
            desk.knob_at(ui, at(0), lfo.division, "a turn", Unit::Plain);
        } else if of == p::TONE {
            desk.knob_at(ui, at(0), lfo.tone, "tone", Unit::Hz)
                .on_hover_text("As fast as a sound: what it moves follows every bit of it");
        } else {
            desk.knob_at(ui, at(0), lfo.rate, "rate", Unit::Hz);
        }
        desk.knob_at(ui, at(1), lfo.fade, "fade in", Unit::Length)
            .on_hover_text("How long after a note begins it is all there");
        if n == 0 {
            desk.knob_at(ui, at(2), p::LFO_PITCH, "vibrato", Unit::Tune)
                .on_hover_text("How far it moves the pitch, in semitones");
            desk.knob_at(ui, at(3), p::LFO_CUTOFF, "filter", Unit::Octaves)
                .on_hover_text("How far it moves the cutoff");
        }
    } else {
        pictures::envelopes(desk, ui, picture, state.tab, now);
        let [a, d, s, r, c] = ENVS[state.tab];
        desk.knob_at(ui, at(0), a, "attack", Unit::Seconds);
        desk.knob_at(ui, at(1), d, "decay", Unit::Seconds);
        desk.knob_at(ui, at(2), s, "sustain", Unit::Percent);
        desk.knob_at(ui, at(3), r, "release", Unit::Seconds);
        desk.knob_at(ui, at(4), c, "curve", Unit::Percent)
            .on_hover_text("Up, and it does most of its way at once; down, and it waits first");
        if state.tab == 0 {
            desk.knob_at(ui, at(5), p::VELOCITY, "velocity", Unit::Percent)
                .on_hover_text("How much softer a soft note is");
        }
    }
    let mut corner = inner;
    corner.min.y = inner.max.y - CELL.y + 14.0;
    let layout = Layout::right_to_left(Align::Min);
    let mut corner = ui.new_child(UiBuilder::new().max_rect(corner).layout(layout));
    cords::adder(desk, &mut corner, cords::MADE[state.tab].0, cords);
    // One that goes by the note is every note's own.
    if let Some(lfo) = state.tab.checked_sub(ENVS.len()).map(|n| &LFOS[n]) {
        if desk.value(lfo.sync) != p::NOTE {
            desk.switch(&mut corner, lfo.together, "Shared")
                .on_hover_text("Every note on the same one, in place of one each");
        }
    }
}

/// How the voices are played, and by whom.
fn played(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, now: Option<&[f32]>) {
    let inner = panel(ui, rect, "Voices");
    let play = desk.value(p::PLAY).round() as u32;
    let (one, arp) = (play == 1 || play == 2, play == 3);
    in_title(ui, rect, |ui| {
        desk.pills(ui, p::PLAY, &PLAYS);
        ui.add_space(4.0);
        let voices = now.map_or(0, |r| r[told::VOICES] as usize);
        lights(ui, voices, desk);
    });
    // Two numbers, one over the other, `wide` across.
    let line = |x: f32, n: usize, wide: f32| {
        let top = inner.max.y - CELL.y + 10.0 + n as f32 * 21.0;
        Rect::from_min_size(pos2(inner.min.x + x, top), vec2(wide, 17.0))
    };
    let plain = |i: &applause_session::ParamInfo, v| Unit::Plain.say(i, v);
    if !one {
        let at = line(0.0, 0, 66.0);
        desk.field_at(ui, at, p::VOICES, "voices", &plain, Unit::Plain);
    }
    let bend = |_: &applause_session::ParamInfo, v| format!("±{v:.0}");
    let at = line(0.0, 1, 66.0);
    desk.field_at(ui, at, p::BEND, "bend", &bend, Unit::Semis)
        .on_hover_text("How far the bend wheel goes, in semitones");
    let mut knobs = inner;
    knobs.min.x += 74.0;
    let at = |k| cell(knobs, k);
    desk.knob_at(ui, at(0), p::GLIDE, "glide", Unit::Length);
    desk.knob_at(ui, at(1), p::DRIFT, "drift", Unit::Percent)
        .on_hover_text("No two notes quite alike, as old ones were");
    if !one {
        desk.knob_at(ui, at(2), p::WIDTH, "width", Unit::Percent)
            .on_hover_text("One note to the left, the next to the right");
    }
    if arp {
        let x = 74.0 + 3.0 * CELL.x + 6.0;
        divide(ui, inner, x);
        let same = |name: &str| name.to_lowercase();
        let wide = 112.0;
        desk.picked_at(ui, line(x + 8.0, 0, wide), p::ARP_ORDER, "order", &same);
        let at = line(x + 8.0, 1, wide);
        desk.field_at(ui, at, p::ARP_OCTAVES, "octaves", &plain, Unit::Plain);
        knobs.min.x = inner.min.x + x + 8.0 + wide + 8.0;
        let at = |k| cell(knobs, k);
        desk.knob_at(ui, at(0), p::ARP_RATE, "a step", Unit::Plain);
        desk.knob_at(ui, at(1), p::ARP_LENGTH, "length", Unit::Percent)
            .on_hover_text("How much of a step a note is held");
    }
}

/// What comes out, and how loud.
fn comes_out(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &Live,
    state: &mut State,
    heard: &Heard,
    cords: &Cords,
) {
    let inner = panel(ui, rect, "Out");
    let knobs = Rect::from_min_max(pos2(inner.max.x - 2.0 * CELL.x, inner.min.y), inner.max);
    let mut picture = inner;
    (picture.min.x, picture.min.y) = (rect.min.x + 36.0, rect.min.y + 8.0);
    picture.max.x = knobs.min.x - 6.0;
    pictures::scope(ui.painter(), picture, live, state, heard);
    desk.knob_at(ui, cell(knobs, 0), p::CHORUS, "chorus", Unit::Percent);
    cords::knob(
        desk,
        ui,
        cell(knobs, 1),
        p::LEVEL,
        "level",
        Unit::Percent,
        Dest::Volume,
        cords,
    );
}

/// A light for every voice there may be, lit while it sounds.
fn lights(ui: &mut Ui, sounding: usize, desk: &Desk<'_, '_>) {
    let most = match matches!(desk.value(p::PLAY) as u32, 1 | 2) {
        true => 1,
        false => (desk.value(p::VOICES) as usize).min(N_VOICES),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(8.0 * 5.0, 14.0), Sense::hover());
    for k in 0..most {
        let (x, y) = ((k % 8) as f32, (k / 8) as f32);
        let at = rect.min + vec2(2.5 + 5.0 * x, if most > 8 { 4.5 + 5.0 * y } else { 7.0 });
        let colour = match k < sounding {
            true => desk.accent,
            false => theme::grid_bar(),
        };
        ui.painter().circle_filled(at, 1.7, colour);
    }
}
