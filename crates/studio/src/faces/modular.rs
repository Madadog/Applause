//! **The semi-modular's panel**: its modules' knobs, a page of them at a time,
//! and under them the jack field ([`bay`]), where every module's sockets are
//! and the cables between them hang.
//!
//! | page | |
//! |---|---|
//! | Oscillators | the two VCOs: model, tuning, wave to the mixer, sync, FM, and the model's own knobs |
//! | Filter | the mixer, the folder and the VCA, then the filter and its model's own knobs |
//! | Modulation | the two envelopes, the function generator, the two LFOs, the slew and the attenuverters |
//! | Voices | how many voices and how they glide, quality and analog, and the three effects |
//!
//! A model is picked by its name; what it is after is said when the pointer
//! is over it. Picking one puts its own knobs where that model rests.
//!
//! What stands over the pages, which sound it is and the pages' names, is in
//! the row every face has at its top ([`head`]).

pub mod bay;

use applause_session::analog::{filters, fx, osc, Knob as Own, Model, MAX_KNOBS};
use applause_session::modular::params::{self as p, knob_value, pick_model};
use applause_session::modular::presets::{self, FAMILIES};
use egui::{vec2, Align, Align2, FontId, Layout, RichText, Sense, Ui, Vec2};

use super::controls::{NAME, VALUE};
use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use crate::intent::{Intent, Preset};
use crate::theme;

/// How wide it all is.
pub const WIDTH: f32 = 876.0;
const GAP: f32 = 6.0;
/// What a knob takes up here: there are many.
const CELL: Vec2 = vec2(46.0, 62.0);
/// How high the pages are, so that the jack field under them stays put.
const PAGE: f32 = 232.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Oscillators,
    Filter,
    Modulation,
    Voices,
}

const PAGES: [(Page, &str); 4] = [
    (Page::Oscillators, "Oscillators"),
    (Page::Filter, "Filter"),
    (Page::Modulation, "Modulation"),
    (Page::Voices, "Voices"),
];

/// What the panel remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    /// Which effect's knobs are shown.
    pub effect: usize,
    pub bay: bay::State,
    sound: Option<&'static str>,
}

/// The sound and the pages, over the panel.
pub fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.modular;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let on = state.page == *page;
        let id = desk.id_of(("page", name));
        if desk
            .press(ui, id, name, &format!("{name} page"), on)
            .clicked()
        {
            state.page = *page;
        }
    }
    let now = super::presets::current(desk.instance);
    state.sound = now.or(state.sound);
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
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
                let on = now.and(at);
                to = super::families::pick(ui, 22, &FAMILIES, &names, on).or(to);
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

/// The page that is turned to, and the jack field.
pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.modular;
    desk.many = true;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.set_width(WIDTH - 16.0);
        ui.vertical(|ui| {
            ui.set_min_height(PAGE);
            match state.page {
                Page::Oscillators => {
                    vco(desk, ui, 0);
                    vco(desk, ui, 1);
                }
                Page::Filter => shaping(desk, ui),
                Page::Modulation => moving(desk, ui),
                Page::Voices => voices(desk, ui, &mut state.effect),
            }
        });
        bay::show(desk, ui, live, &mut state.bay);
    });
}

/// One knob: which, what is written on it, and what it is a number of.
type Knob = (u32, &'static str, Unit);

fn knobs(desk: &mut Desk<'_, '_>, ui: &mut Ui, list: &[Knob]) {
    for &(id, name, unit) in list {
        let (rect, _) = ui.allocate_exact_size(CELL, Sense::hover());
        desk.knob_at(ui, rect, id, name, unit);
    }
}

/// A model's own knobs, each saying its number as the model means it.
fn own(desk: &mut Desk<'_, '_>, ui: &mut Ui, model: &Model, from: u32) {
    for (k, knob) in model.knobs.iter().enumerate() {
        let (rect, _) = ui.allocate_exact_size(CELL, Sense::hover());
        let name = knob.name.to_lowercase();
        let id = from + k as u32;
        desk.knob_saying(ui, rect, id, &name, Unit::Plain, &|v| say(knob, v));
    }
}

/// How a model's knob reads at `place` on its travel.
pub fn say(knob: &Own, place: f32) -> String {
    said(knob, knob_value(knob, place))
}

/// How it reads at `v`, in its own units.
pub fn said(knob: &Own, v: f32) -> String {
    if let Some(step) = knob
        .steps
        .get(v.round() as usize)
        .filter(|_| !knob.steps.is_empty())
    {
        return (*step).into();
    }
    let short = |v: f32| match v.abs() {
        a if a >= 100.0 => format!("{v:.0}"),
        a if a >= 10.0 => format!("{v:.1}"),
        _ => format!("{v:.2}"),
    };
    match knob.unit {
        "Hz" if v >= 1000.0 => format!("{} kHz", short(v / 1000.0)),
        "%" if knob.max <= 1.0 => format!("{:.0} %", v * 100.0),
        "%" => format!("{v:.0} %"),
        "" => short(v),
        unit => format!("{} {unit}", short(v)),
    }
}

/// What a player should know of a model that its own words do not say.
const NOTES: [(&str, &str); 1] = [(
    "Diode ladder",
    "Darker than the others at the same cutoff: the knob is where it sings.",
)];

/// What a model is after, and anything else to know of it.
fn told(m: &Model) -> String {
    match NOTES.iter().find(|(name, _)| *name == m.name) {
        Some((_, note)) => format!("{}\n\n{note}", m.after),
        None => m.after.to_string(),
    }
}

/// A list of models, by name, with what each is after when the pointer is on
/// it. Picking one puts its own knobs where it rests.
fn models(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    param: u32,
    knobs_from: u32,
    room: usize,
    list: &'static [Model],
    width: f32,
) -> &'static Model {
    let info = desk.info(param);
    let now = (desk.value(param).round().max(0.0) as usize).min(list.len() - 1);
    let mut to = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let (rect, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
        ui.painter().text(
            rect.left_center() - vec2(0.0, 2.0),
            Align2::LEFT_CENTER,
            "model",
            FontId::proportional(NAME),
            theme::text_dim(),
        );
        let name = list[now].name;
        let combo = egui::ComboBox::from_id_salt(desk.id_of(("model", param)))
            .selected_text(RichText::new(name).size(VALUE))
            .width(width)
            .height(340.0)
            .show_ui(ui, |ui| {
                for (k, m) in list.iter().enumerate() {
                    let row = ui.selectable_label(k == now, m.name);
                    if row.on_hover_text(told(m)).clicked() {
                        to = Some(k);
                    }
                }
            });
        super::retro::named(&combo.response, &info.name, name);
        combo.response.on_hover_text(told(&list[now]));
    });
    if let Some(k) = to.filter(|k| *k != now) {
        desk.set(&pick_model(param, knobs_from, room, k, list));
    }
    &list[now]
}

/// One oscillator: its model, how it is tuned and what it sends, then its FM
/// and sync, then the model's own.
fn vco(desk: &mut Desk<'_, '_>, ui: &mut Ui, n: usize) {
    let at = |what| p::vco(n, what);
    let title = ["VCO 1", "VCO 2"][n];
    desk.section(ui, title, |desk, ui| {
        let mut model = &osc::MODELS[0];
        ui.vertical(|ui| {
            let room = p::N_OSC_KNOBS;
            model = models(
                desk,
                ui,
                at(p::MODEL),
                at(p::OSC_KNOBS),
                room,
                osc::MODELS,
                104.0,
            );
            ui.add_space(2.0);
            desk.choice(ui, at(p::WAVE), "to the mixer", 104.0);
        });
        ui.vertical(|ui| {
            desk.choice(ui, at(p::SYNC), "sync", 64.0);
        });
        knobs(
            desk,
            ui,
            &[
                (at(p::OCTAVE), "octave", Unit::Plain),
                (at(p::SEMI), "semi", Unit::Semis),
                (at(p::FINE), "fine", Unit::Cents),
                (at(p::WIDTH), "width", Unit::Percent),
                (at(p::PWM), "pwm", Unit::Percent),
                (at(p::LIN_FM), "lin fm", Unit::Percent),
                (at(p::EXP_FM), "exp fm", Unit::Percent),
            ],
        );
        own(desk, ui, model, at(p::OSC_KNOBS));
    });
}

/// The mixer, the folder and the VCA, and the filter under them.
fn shaping(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Mixer", |desk, ui| {
            let names = ["vco 1", "vco 2", "sub", "noise", "ring", "back"];
            for (k, name) in names.into_iter().enumerate() {
                knobs(desk, ui, &[(p::MIX + k as u32, name, Unit::Percent)]);
            }
            knobs(desk, ui, &[(p::MIX_DRIVE, "drive", Unit::Percent)]);
            ui.vertical(|ui| {
                desk.choice(ui, p::NOISE_KIND, "noise", 76.0);
                desk.choice(ui, p::RING_KIND, "ring", 76.0);
            });
        });
        desk.section(ui, "Folder", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::FOLD, "fold", Unit::Percent),
                    (p::FOLD_SYMMETRY, "symmetry", Unit::Percent),
                ],
            );
            desk.choice(ui, p::FOLD_KIND, "kind", 64.0);
        });
        desk.section(ui, "VCA", |desk, ui| {
            desk.choice(ui, p::VCA_MODE, "response", 84.0);
            knobs(
                desk,
                ui,
                &[
                    (p::VCA_VELOCITY, "velocity", Unit::Percent),
                    (p::VCA_BASE, "open", Unit::Percent),
                ],
            );
        });
    });
    desk.section(ui, "Filter", |desk, ui| {
        let room = MAX_KNOBS;
        let model = models(
            desk,
            ui,
            p::FILTER_MODEL,
            p::FILTER_KNOBS,
            room,
            filters::MODELS,
            120.0,
        );
        knobs(
            desk,
            ui,
            &[
                (p::CUTOFF, "cutoff", Unit::Hz),
                (p::RESONANCE, "resonance", Unit::Percent),
                (p::FILTER_DRIVE, "drive", Unit::Percent),
                (p::FILTER_ENV, "env 1", Unit::Percent),
                (p::FILTER_LFO, "lfo 1", Unit::Percent),
                (p::FILTER_KEY, "keys", Unit::Percent),
            ],
        );
        own(desk, ui, model, p::FILTER_KNOBS);
    });
}

/// What moves things: envelopes, function, LFOs, slew and the utilities.
fn moving(desk: &mut Desk<'_, '_>, ui: &mut Ui) {
    let adsr = |base: u32| -> [Knob; 4] {
        [
            (base, "attack", Unit::Seconds),
            (base + 1, "decay", Unit::Seconds),
            (base + 2, "sustain", Unit::Percent),
            (base + 3, "release", Unit::Seconds),
        ]
    };
    ui.horizontal_top(|ui| {
        desk.section(ui, "Env 1", |desk, ui| knobs(desk, ui, &adsr(p::ENV1)));
        desk.section(ui, "Env 2", |desk, ui| knobs(desk, ui, &adsr(p::ENV2)));
        desk.section(ui, "Function", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::FUNC_RISE, "rise", Unit::Seconds),
                    (p::FUNC_FALL, "fall", Unit::Seconds),
                    (p::FUNC_SHAPE, "shape", Unit::Percent),
                ],
            );
            ui.vertical(|ui| {
                ui.add_space(16.0);
                desk.switch(ui, p::FUNC_LOOP, "loop");
            });
        });
    });
    ui.horizontal_top(|ui| {
        for (n, base) in [p::LFO1, p::LFO2].into_iter().enumerate() {
            desk.section(ui, ["LFO 1", "LFO 2"][n], |desk, ui| {
                knobs(desk, ui, &[(base, "rate", Unit::Hz)]);
                ui.vertical(|ui| {
                    desk.choice(ui, base + 1, "shape", 76.0);
                    desk.choice(ui, base + 2, "start", 76.0);
                });
            });
        }
        desk.section(ui, "Slew", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::SLEW_RISE, "rise", Unit::Seconds),
                    (p::SLEW_FALL, "fall", Unit::Seconds),
                ],
            );
        });
        desk.section(ui, "Utility", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::ATT_A, "a", Unit::Percent),
                    (p::ATT_B, "b", Unit::Percent),
                ],
            );
        });
    });
}

/// How it is played, and the effects after it.
fn voices(desk: &mut Desk<'_, '_>, ui: &mut Ui, effect: &mut usize) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Voices", |desk, ui| {
            ui.vertical(|ui| {
                desk.choice(ui, p::QUALITY, "quality", 64.0);
                desk.choice(ui, p::PRIORITY, "priority", 64.0);
            });
            knobs(
                desk,
                ui,
                &[
                    (p::VOICES, "voices", Unit::Plain),
                    (p::ANALOG, "analog", Unit::Percent),
                    (p::SPREAD, "spread", Unit::Percent),
                    (p::LEVEL, "level", Unit::Percent),
                ],
            );
        });
        desk.section(ui, "Playing", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::GLIDE, "glide", Unit::Seconds),
                    (p::BEND, "bend", Unit::Semis),
                    (p::VIBRATO, "vibrato", Unit::Percent),
                ],
            );
            ui.vertical(|ui| {
                desk.choice(ui, p::GLIDE_KIND, "glide", 64.0);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    desk.switch(ui, p::LEGATO, "legato");
                    desk.switch(ui, p::KEY_RESET, "reset");
                });
            });
        });
    });
    desk.section(ui, "Effects", |desk, ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for slot in 0..p::FX_SLOTS {
                let used = desk.value(p::fx(slot, p::FX_MODEL)) >= 0.5;
                let name = format!("FX {}", slot + 1);
                let said = format!("Effect {}", slot + 1);
                let id = desk.id_of(("effect", slot));
                let resp = desk.press(ui, id, &name, &said, *effect == slot);
                if used && *effect != slot {
                    // A dot for one that is in use.
                    let at = resp.rect.right_top() + vec2(-4.0, 4.0);
                    ui.painter().circle_filled(at, 2.0, desk.accent);
                }
                if resp.clicked() {
                    *effect = slot;
                }
            }
        });
        let slot = (*effect).min(p::FX_SLOTS - 1);
        let room = MAX_KNOBS;
        let at = |what| p::fx(slot, what);
        let model = models(
            desk,
            ui,
            at(p::FX_MODEL),
            at(p::FX_KNOBS),
            room,
            fx::MODELS,
            120.0,
        );
        knobs(desk, ui, &[(at(p::FX_AMOUNT), "amount", Unit::Percent)]);
        own(desk, ui, model, at(p::FX_KNOBS));
    });
}
