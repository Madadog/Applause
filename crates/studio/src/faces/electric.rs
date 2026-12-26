//! **The electric piano's window**: what is struck, seen from the side, with the
//! pickup in front of it that makes the sound what it is, to be taken hold of.
//!
//! | page | |
//! |---|---|
//! | Piano | what swings, what strikes it, how it is heard and how it dies |
//! | Through | what it goes through: the preamp, the tremolo, an effect and an amplifier |
//!
//! The picture ([`picture`]) is over both: at the left the piano itself, and at
//! the right what the page is about ([`plots`]).

pub mod picture;
pub mod plots;

use std::sync::LazyLock;

use applause_model::plugin::BuiltinId;
use applause_session::keys::electric::params::{param as p, TABLE};
use applause_session::keys::electric::pickup::Kind;
use applause_session::keys::electric::presets;
use applause_session::keys::knobs::Values;
use egui::{pos2, vec2, Rect, Sense, Ui};

use super::desk::{Desk, Unit};
use super::shelf::Shelf;
use super::signal::{Heard, Live};
use super::Head;

/// How wide it all is.
pub const WIDTH: f32 = 836.0;
const GAP: f32 = 6.0;
/// How high the pictures are, and how much of their width is the piano's.
const HEIGHT: f32 = 222.0;
const PIANO: f32 = 548.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = Some(head);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Piano,
    Through,
}

pub const PAGES: [(Page, &str); 2] = [(Page::Piano, "Piano"), (Page::Through, "Through")];

/// What the window remembers while the project is open.
#[derive(Default)]
pub struct State {
    pub page: Page,
    pub moving: picture::Moving,
}

static SHELF: LazyLock<Shelf> = LazyLock::new(|| {
    let own = &[p::VOLUME, p::TUNE, p::STRETCH, p::BEND];
    let params = Values::new(&TABLE).infos();
    Shelf::of(presets(), &["Tines", "Reeds", "Strings"], &params, own)
});

/// The row over the picture: from the right, the pages, and from the left which
/// piano it is, the one before and the one after.
fn head(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &mut super::State) {
    let state = &mut state.electric;
    ui.spacing_mut().item_spacing.x = 4.0;
    ui.add_space(6.0);
    for (page, name) in PAGES.iter().rev() {
        let id = desk.id_of(("page", name));
        let on = state.page == *page;
        let said = format!("{name} page");
        if desk.press(ui, id, name, &said, on).clicked() {
            state.page = *page;
        }
    }
    let v = values(desk);
    SHELF.row(desk, ui, |id| v.get(id));
}

/// All of it as it stands.
fn values(desk: &Desk<'_, '_>) -> Values {
    let mut v = Values::new(&TABLE);
    for info in desk.ins.params {
        v.set(info.id, desk.value(info.id));
    }
    v
}

fn kind(v: &Values) -> Kind {
    Kind::at(v.get(p::KIND))
}

fn accent() -> egui::Color32 {
    super::accent(BuiltinId::ElectricPiano)
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.electric;
    // Some readings after the last that said anything new.
    live.settles = 12;
    let v = values(desk);
    state.moving.follow(live, ui.input(|i| i.time));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        let wide = WIDTH - 16.0;
        ui.set_width(wide);
        let (all, _) = ui.allocate_exact_size(vec2(wide, HEIGHT), Sense::hover());
        let piano = Rect::from_min_size(all.min, vec2(PIANO, HEIGHT));
        let beside = Rect::from_min_max(pos2(piano.max.x + GAP, all.min.y), all.max);
        picture::show(desk, ui, piano, &v, &state.moving);
        match state.page {
            Page::Piano => {
                plots::pickup(ui, beside, &v, &state.moving);
                what_is_struck(desk, ui, &v);
            }
            Page::Through => {
                plots::through(desk, ui, beside, &v, &state.moving);
                through(desk, ui, &v);
            }
        }
    });
}

/// One knob: which, what is written on it, and what it is a number of.
type Knob = (u32, &'static str, Unit);

fn knobs(desk: &mut Desk<'_, '_>, ui: &mut Ui, knobs: &[Knob]) {
    for (id, name, unit) in knobs {
        desk.knob(ui, *id, name, *unit);
    }
}

/// The same, where they do nothing unless `on`.
fn knobs_if(desk: &mut Desk<'_, '_>, ui: &mut Ui, on: bool, all: &[Knob]) {
    desk.dim = !on;
    knobs(desk, ui, all);
    desk.dim = false;
}

fn what_is_struck(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    let kind = kind(v);
    ui.horizontal_top(|ui| {
        desk.section(ui, "What is struck", |desk, ui| {
            ui.vertical(|ui| {
                ui.add_space(24.0);
                desk.pills(ui, p::KIND, &["Tines", "Reeds", "Strings"]);
            });
            knobs(desk, ui, &[(p::AGE, "age", Unit::Share)]);
        });
        desk.section(ui, "Hammer", |desk, ui| {
            knobs(desk, ui, &[(p::HARDNESS, "hardness", Unit::Share)]);
            let struck = kind != Kind::String;
            knobs_if(desk, ui, struck, &[(p::STRIKE, "strikes at", Unit::Share)]);
            knobs(
                desk,
                ui,
                &[
                    (p::CURVE, "velocity", Unit::Side),
                    (p::DYNAMICS, "dynamics", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Pickup", |desk, ui| {
            let (rect, _) = ui.allocate_exact_size(super::controls::KNOB, Sense::hover());
            let say = |v: f32| format!("{v:.2} mm");
            desk.knob_saying(ui, rect, p::DISTANCE, "distance", Unit::Plain, &say);
            knobs(desk, ui, &[(p::POSITION, "position", Unit::Share)]);
            desk.dim = kind != Kind::String;
            desk.choice(ui, p::PICKUPS, "pickups", 100.0);
            desk.dim = false;
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Ring", |desk, ui| {
            knobs(desk, ui, &[(p::DECAY, "decay", Unit::Times)]);
            let bells = kind != Kind::String;
            knobs_if(desk, ui, bells, &[(p::BELL, "bell", Unit::Share)]);
            let bar = kind == Kind::Tine;
            knobs_if(desk, ui, bar, &[(p::BAR, "tone bar", Unit::Share)]);
            knobs(desk, ui, &[(p::RELEASE, "release", Unit::Seconds)]);
        });
        desk.section(ui, "Noises", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::KNOCK, "keys", Unit::Share),
                    (p::DAMPER, "dampers", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Out", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::TUNE, "tune", Unit::Cents),
                    (p::STRETCH, "stretch", Unit::Share),
                    (p::BEND, "bend", Unit::Semis),
                    (p::VOLUME, "volume", Unit::Db),
                ],
            );
        });
    });
}

fn through(desk: &mut Desk<'_, '_>, ui: &mut Ui, v: &Values) {
    ui.horizontal_top(|ui| {
        desk.section(ui, "Preamp", |desk, ui| {
            knobs(
                desk,
                ui,
                &[
                    (p::BASS, "bass", Unit::Db),
                    (p::TREBLE, "treble", Unit::Db),
                    (p::DRIVE, "drive", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Tremolo", |desk, ui| {
            desk.choice(ui, p::TREMOLO, "goes", 92.0);
            knobs_if(
                desk,
                ui,
                v.on(p::TREMOLO),
                &[
                    (p::RATE, "rate", Unit::Hz),
                    (p::DEPTH, "depth", Unit::Share),
                    (p::SQUARE, "square", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Effect", |desk, ui| {
            desk.choice(ui, p::EFFECT, "is", 92.0);
            // One of them goes at the speed it goes at, and one has no depth.
            let kind = v.pick(p::EFFECT);
            let rate = !matches!(kind, 0 | 3);
            knobs_if(desk, ui, rate, &[(p::SPEED, "rate", Unit::Hz)]);
            let deep = !matches!(kind, 0 | 2);
            knobs_if(desk, ui, deep, &[(p::AMOUNT, "depth", Unit::Share)]);
            knobs_if(desk, ui, kind != 0, &[(p::MIX, "mix", Unit::Share)]);
        });
    });
    ui.horizontal_top(|ui| {
        desk.section(ui, "Amplifier", |desk, ui| {
            desk.choice(ui, p::AMP, "is", 132.0);
            let on = v.on(p::AMP);
            knobs_if(desk, ui, on, &[(p::GAIN, "gain", Unit::Share)]);
        });
        desk.section(ui, "Loudspeaker", |desk, ui| {
            desk.choice(ui, p::CABINET, "is", 140.0);
            knobs_if(
                desk,
                ui,
                v.on(p::CABINET),
                &[
                    (p::EDGE, "to the edge", Unit::Share),
                    (p::FAR, "away", Unit::Share),
                ],
            );
        });
        desk.section(ui, "Out", |desk, ui| {
            knobs(desk, ui, &[(p::VOLUME, "volume", Unit::Db)]);
        });
    });
}
