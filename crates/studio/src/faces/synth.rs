//! **The synth's window**: the whole of it on one page, read from left to right
//! and from the top down. What makes the sound, what shapes it, what moves it.
//!
//! | row | |
//! |---|---|
//! | 1 | two oscillators, each with its wave as it is now; what the second does to the first, how many copies, the sub and the noise |
//! | 2 | the filter over the sound that comes out, and the three envelopes |
//! | 3 | the two LFOs, how it is played, and how loud |
//! | 4 | everything that can move something else ([`cords`]) |
//!
//! The pictures are the controls ([`pictures`]): the waves, the filter and the
//! envelopes are dragged. Everything in them has a knob under it as well.

pub mod cords;
pub(super) mod pictures;

use applause_session::synth::filter::Kind;
use applause_session::synth::matrix::Dest;
use applause_session::synth::param::{self as p, PLAYS, SUB_WAVES};
use applause_session::synth::{presets, told, N_VOICES};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder,
};

use self::cords::Cords;
use super::controls::NAME;
use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use super::spectra;
use crate::intent::{Intent, Preset};
use crate::theme;

/// How wide it all is.
pub const WIDTH: f32 = 876.0;
const GAP: f32 = 6.0;
/// What a knob takes up here: there are sixty of them.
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
    level: u32,
}

const OSCS: [Osc; 2] = [
    Osc {
        wave: p::WAVE,
        morph: p::MORPH,
        width: p::PWM,
        octave: p::OCTAVE,
        semi: p::SEMI,
        fine: p::FINE,
        level: p::OSC_LEVEL,
    },
    Osc {
        wave: p::WAVE_2,
        morph: p::MORPH_2,
        width: p::PWM_2,
        octave: p::OCTAVE_2,
        semi: p::SEMI_2,
        fine: p::FINE_2,
        level: p::OSC_LEVEL_2,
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
    /// Which envelope is on top: the amp's, the filter's, the free one.
    pub env: usize,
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
        let untouched = desk.instance.params.is_empty();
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
        let first = row(ui, 162.0);
        makes(desk, ui, first, now, &cords);
        let second = row(ui, 180.0);
        shapes(desk, ui, second, live, state, heard, now, &cords);
        let third = row(ui, TITLE + CELL.y + 12.0);
        moves(desk, ui, third, now, &cords);
        let fourth = row(ui, 66.0);
        state.lit = cords::strip(desk, ui, fourth, &cords);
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

/// What is left to the right of `k` knobs, beside them.
fn beside(inner: Rect, k: usize) -> Rect {
    let mut rest = inner;
    rest.min.x += k as f32 * CELL.x + 6.0;
    rest.min.y = inner.max.y - CELL.y + 2.0;
    rest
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

/// The first row: where the sound comes from.
fn makes(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, now: Option<&[f32]>, cords: &Cords) {
    let osc = 5.0 * CELL.x + 2.0 * EDGE;
    let [one, two, rest] = split(rect, [osc, osc, 0.0]);
    for (n, at) in [one, two].into_iter().enumerate() {
        let inner = panel(ui, at, ["Oscillator 1", "Oscillator 2"][n]);
        let picture = Rect::from_min_max(inner.min, inner.max - vec2(0.0, CELL.y + 4.0));
        pictures::wave(desk, ui, picture, n, now, cords);
        let Osc {
            width,
            octave,
            semi,
            fine,
            level,
            ..
        } = OSCS[n];
        desk.knob_at(ui, cell(inner, 0), octave, "octave", Unit::Semis);
        let pitch = [Dest::Pitch, Dest::Pitch2][n];
        cords::knob(
            desk,
            ui,
            cell(inner, 1),
            semi,
            "semi",
            Unit::Semis,
            pitch,
            cords,
        );
        desk.knob_at(ui, cell(inner, 2), fine, "fine", Unit::Cents);
        let wide = [Dest::Width, Dest::Width2][n];
        // Only a wave between the square and the pulse has one.
        let place = p::place(desk.value(OSCS[n].wave), desk.value(OSCS[n].morph));
        let moved = cords.on([Dest::Wave, Dest::Wave2][n]).next().is_some();
        desk.dim = place <= 3.0 && !moved;
        cords::knob(
            desk,
            ui,
            cell(inner, 3),
            width,
            "width",
            Unit::Percent,
            wide,
            cords,
        );
        desk.dim = false;
        let loud = [Dest::Level, Dest::Level2][n];
        cords::knob(
            desk,
            ui,
            cell(inner, 4),
            level,
            "level",
            Unit::Percent,
            loud,
            cords,
        );
    }

    let half = (rest.height() - GAP) * 0.5;
    let top = Rect::from_min_size(rest.min, vec2(rest.width(), half));
    let under = top.translate(vec2(0.0, half + GAP));

    let [between, unison] = split(top, [154.0, 0.0]);
    let inner = small_panel(ui, between, "Osc 2 on osc 1");
    let column = Rect::from_min_size(cell(inner, 0).min + vec2(0.0, 15.0), vec2(CELL.x, 20.0));
    let mut ui_ = ui.new_child(UiBuilder::new().max_rect(column));
    desk.switch(&mut ui_, p::SYNC, "Sync")
        .on_hover_text("Osc 2 begins again whenever osc 1 does: move its pitch to hear it");
    cords::knob(
        desk,
        ui,
        cell(inner, 1),
        p::CROSS,
        "cross",
        Unit::Percent,
        Dest::Cross,
        cords,
    )
    .on_hover_text("How far osc 2 pushes osc 1 about: bells, tines and growls");
    cords::knob(
        desk,
        ui,
        cell(inner, 2),
        p::RING,
        "ring",
        Unit::Percent,
        Dest::Ring,
        cords,
    )
    .on_hover_text("The two multiplied: metal and robots");

    let inner = small_panel(ui, unison, "Unison");
    desk.knob_at(ui, cell(inner, 0), p::UNISON, "copies", Unit::Plain);
    let copies = desk.value(p::UNISON).round() as usize;
    desk.dim = copies < 2;
    cords::knob(
        desk,
        ui,
        cell(inner, 1),
        p::DETUNE,
        "detune",
        Unit::Cents,
        Dest::Detune,
        cords,
    );
    desk.knob_at(ui, cell(inner, 2), p::SPREAD, "spread", Unit::Percent);
    desk.dim = false;
    let at = beside(inner, 3);
    let (detune, spread) = (desk.value(p::DETUNE), desk.value(p::SPREAD));
    pictures::copies(ui, at, copies, detune, spread, desk.accent);

    let [sub, noise] = split(under, [236.0, 0.0]);
    let inner = small_panel(ui, sub, "Sub");
    cords::knob(
        desk,
        ui,
        cell(inner, 0),
        p::SUB_LEVEL,
        "level",
        Unit::Percent,
        Dest::Sub,
        cords,
    );
    desk.knob_at(ui, cell(inner, 1), p::SUB_OCTAVE, "octave", Unit::Semis);
    let mut at = beside(inner, 2);
    at.min.y += 13.0;
    let mut row = ui.new_child(UiBuilder::new().max_rect(at));
    debug_assert_eq!(SUB_WAVES.len(), 3);
    desk.pills(&mut row, p::SUB_WAVE, &["Sine", "Tri", "Square"]);
    let inner = small_panel(ui, noise, "Noise");
    cords::knob(
        desk,
        ui,
        cell(inner, 0),
        p::NOISE,
        "level",
        Unit::Percent,
        Dest::Noise,
        cords,
    );
    desk.knob_at(ui, cell(inner, 1), p::NOISE_COLOUR, "colour", Unit::Percent)
        .on_hover_text("From a rumble to a hiss");
}

/// A panel with only a row of knobs in it, its name in the corner over them.
fn small_panel(ui: &Ui, rect: Rect, title: &str) -> Rect {
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(5),
        theme::row_alt(),
        Stroke::new(1.0, theme::grid()),
        StrokeKind::Inside,
    );
    p.text(
        rect.min + vec2(EDGE, 4.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(NAME + 0.5),
        theme::text(),
    );
    Rect::from_min_max(rect.min + vec2(EDGE, 4.0), rect.max - vec2(EDGE, 2.0))
}

/// The second row: what is made of it.
#[allow(clippy::too_many_arguments)]
fn shapes(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    rect: Rect,
    live: &mut Live,
    state: &mut State,
    heard: &Heard,
    now: Option<&[f32]>,
    cords: &Cords,
) {
    let [filter, envs] = split(rect, [498.0, 0.0]);
    let inner = panel(ui, filter, "Filter");
    in_title(ui, filter, |ui| desk.pills(ui, p::FILTER, &Kind::NAMES));
    let picture = Rect::from_min_max(
        inner.min + vec2(0.0, 3.0),
        inner.max - vec2(0.0, CELL.y + 4.0),
    );
    pictures::filter(desk, ui, picture, live, state, heard);
    let at = |k| cell(inner, k);
    cords::knob(
        desk,
        ui,
        at(0),
        p::CUTOFF,
        "cutoff",
        Unit::Hz,
        Dest::Cutoff,
        cords,
    );
    cords::knob(
        desk,
        ui,
        at(1),
        p::RESONANCE,
        "peak",
        Unit::Plain,
        Dest::Resonance,
        cords,
    );
    cords::knob(
        desk,
        ui,
        at(2),
        p::DRIVE,
        "drive",
        Unit::Percent,
        Dest::Drive,
        cords,
    );
    desk.knob_at(ui, at(3), p::ENV_AMOUNT, "env", Unit::Octaves)
        .on_hover_text("How far the filter envelope opens it");
    desk.knob_at(ui, at(4), p::VEL_FILTER, "velocity", Unit::Octaves)
        .on_hover_text("How much further a hard note opens it");
    desk.knob_at(ui, at(5), p::KEY_TRACK, "keys", Unit::Percent)
        .on_hover_text("How far it follows the keyboard");
    pictures::scope(ui.painter(), beside(inner, 6), live, state, heard);

    let inner = panel(ui, envs, "Envelopes");
    const NAMES: [&str; 3] = ["Amp", "Filter", "Free"];
    in_title(ui, envs, |ui| {
        for n in [2, 1, 0] {
            let id = desk.id_of(("envelope", n));
            let name = format!("{} envelope", NAMES[n]);
            let resp = desk.press(ui, id, NAMES[n], &name, state.env == n);
            if resp.clicked() {
                state.env = n;
            }
            if n == 2 {
                resp.on_hover_text("Moves whatever you connect it to, in the row at the bottom");
            }
        }
    });
    let picked = state.env.min(2);
    let picture = Rect::from_min_max(
        inner.min + vec2(0.0, 3.0),
        inner.max - vec2(0.0, CELL.y + 4.0),
    );
    pictures::envelopes(desk, ui, picture, picked, now);
    let [a, d, s, r, c] = ENVS[picked];
    let at = |k| cell(inner, k);
    desk.knob_at(ui, at(0), a, "attack", Unit::Seconds);
    desk.knob_at(ui, at(1), d, "decay", Unit::Seconds);
    desk.knob_at(ui, at(2), s, "sustain", Unit::Percent);
    desk.knob_at(ui, at(3), r, "release", Unit::Seconds);
    desk.knob_at(ui, at(4), c, "curve", Unit::Percent)
        .on_hover_text("Up, and it does most of its way at once; down, and it waits first");
    if picked == 0 {
        desk.knob_at(ui, at(6), p::VELOCITY, "velocity", Unit::Percent)
            .on_hover_text("How much softer a soft note is");
    }
}

/// The third row: what goes round by itself, and how it is played.
fn moves(desk: &mut Desk<'_, '_>, ui: &mut Ui, rect: Rect, now: Option<&[f32]>, cords: &Cords) {
    const PICTURE: f32 = 80.0;
    let wide = |knobs: f32| PICTURE + 6.0 + knobs * CELL.x + 2.0 * EDGE;
    let [one, two, play] = split(rect, [wide(4.0), wide(2.0), 0.0]);
    struct Lfo {
        rate: u32,
        shape: u32,
        sync: u32,
        division: u32,
        fade: u32,
        together: u32,
    }
    let each = [
        Lfo {
            rate: p::LFO_RATE,
            shape: p::LFO_SHAPE,
            sync: p::LFO_SYNC,
            division: p::LFO_DIVISION,
            fade: p::LFO_FADE,
            together: p::LFO_TOGETHER,
        },
        Lfo {
            rate: p::LFO_2_RATE,
            shape: p::LFO_2_SHAPE,
            sync: p::LFO_2_SYNC,
            division: p::LFO_2_DIVISION,
            fade: p::LFO_2_FADE,
            together: p::LFO_2_TOGETHER,
        },
    ];
    for (n, (lfo, at)) in each.into_iter().zip([one, two]).enumerate() {
        let inner = panel(ui, at, ["LFO 1", "LFO 2"][n]);
        in_title(ui, at, |ui| {
            desk.switch(ui, lfo.together, "One for all")
                .on_hover_text("Every note on the same one, in place of one each");
            desk.switch(ui, lfo.sync, "Sync")
                .on_hover_text("In time with the song");
        });
        let left = Rect::from_min_size(
            pos2(inner.min.x, inner.max.y - CELL.y + 3.0),
            vec2(PICTURE, CELL.y - 3.0),
        );
        pictures::lfo(desk, ui, left, lfo.shape, now.map(|r| r[told::LFO + n]));
        let mut knobs = inner;
        knobs.min.x += PICTURE + 6.0;
        let at = |k| cell(knobs, k);
        match desk.is_on(lfo.sync) {
            true => desk.knob_at(ui, at(0), lfo.division, "a turn", Unit::Plain),
            false => desk.knob_at(ui, at(0), lfo.rate, "rate", Unit::Hz),
        };
        desk.knob_at(ui, at(1), lfo.fade, "fade in", Unit::Length)
            .on_hover_text("How long after a note begins it is all there");
        if n == 0 {
            desk.knob_at(ui, at(2), p::LFO_PITCH, "to pitch", Unit::Plain)
                .on_hover_text("Vibrato, in semitones");
            desk.knob_at(ui, at(3), p::LFO_CUTOFF, "to filter", Unit::Octaves);
        }
    }

    let inner = panel(ui, play, "Playing");
    in_title(ui, play, |ui| {
        desk.pills(ui, p::PLAY, &PLAYS);
        ui.add_space(4.0);
        let voices = now.map_or(0, |r| r[told::VOICES] as usize);
        lights(ui, voices, desk);
    });
    let at = |k| cell(inner, k);
    desk.knob_at(ui, at(0), p::GLIDE, "glide", Unit::Length);
    desk.knob_at(ui, at(1), p::BEND, "bend", Unit::Semis)
        .on_hover_text("How far the bend wheel goes, in semitones");
    desk.knob_at(ui, at(2), p::DRIFT, "drift", Unit::Percent)
        .on_hover_text("No two notes quite alike, as old ones were");
    desk.dim = desk.value(p::PLAY) != 0.0;
    desk.knob_at(ui, at(3), p::VOICES, "voices", Unit::Plain);
    desk.dim = false;
    desk.knob_at(ui, at(4), p::CHORUS, "chorus", Unit::Percent);
    cords::knob(
        desk,
        ui,
        at(5),
        p::LEVEL,
        "level",
        Unit::Percent,
        Dest::Volume,
        cords,
    );
}

/// A light for every voice there may be, lit while it sounds.
fn lights(ui: &mut Ui, sounding: usize, desk: &Desk<'_, '_>) {
    let most = match desk.value(p::PLAY) != 0.0 {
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
