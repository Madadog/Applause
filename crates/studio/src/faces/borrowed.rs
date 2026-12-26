//! **The faces of the effects that were in an instrument first**: the machines
//! of the semi-modular synthesiser, the guitar's amplifier, the room, the drum
//! machine's bus and PolySynth's chorus.
//!
//! The amplifier has the page it has in the string instrument, since its
//! parameters are the same ones. The others are what went in and what came
//! out, as two spectra, over the knobs each of them has: what a circuit does
//! that is worth a picture of its own is mostly heard and not seen.

use applause_model::plugin::{BuiltinId, MachineId};
use applause_session::effects::{DrumBus, GuitarAmp, Machine, Room, Section};
use egui::{vec2, Rect, Sense, Ui};

use super::controls::KNOB;
use super::desk::{Desk, Unit};
use super::plot::{self, Pitches};
use super::signal::{Heard, Live};
use super::{modular, spectra, strings, GAP};
use crate::theme;

pub const WIDTH: f32 = 640.0;
const HEIGHT: f32 = 150.0;

#[derive(Default)]
pub struct State {
    top: spectra::Top,
}

/// One knob: which, what is written on it, and what it is a number of.
type Knob = (u32, &'static str, Unit);

/// What went in and what comes out.
fn picture(ui: &mut Ui, live: &mut Live, state: &mut State, heard: &Heard) {
    spectra::listen(live, heard, 0.12);
    state.top.follow(live);
    let (whole, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    crate::a11y::button(&resp, "What goes in and what comes out");
    let under = ui.painter_at(whole);
    plot::sink(&under, whole);
    let rect = Rect::from_min_max(whole.min, whole.max - vec2(0.0, plot::GUTTER.y));
    let across = Pitches { rect };
    let p = ui.painter_at(rect);
    across.grid(&p);
    across.names(&under);
    spectra::draw(&p, live, &across, &state.top.levels(&across));
    plot::rim(&under, whole);
    ui.add_space(GAP);
}

fn knobs(desk: &mut Desk<'_, '_>, ui: &mut Ui, title: &str, knobs: &[Knob]) {
    desk.section(ui, title, |desk, ui| {
        for (id, name, unit) in knobs {
            desk.knob(ui, *id, name, *unit);
        }
    });
}

pub fn machine(
    id: MachineId,
) -> fn(&mut Desk<'_, '_>, &mut Ui, &mut Live, &mut super::State, &Heard) {
    // A face is a function and nothing else, so there is one for each.
    macro_rules! each {
        ($($m:ident)*) => { match id { $(MachineId::$m => |desk, ui, live, state, heard| {
            picture(ui, live, &mut state.borrowed, heard);
            controls(desk, ui, MachineId::$m);
        },)* } };
    }
    each!(JunoChorus Dimension StringEnsemble BbdFlanger BbdDelay TapeEcho SpringReverb
        PlateReverb Phaser Rotary RingMod Shifter Drive)
}

/// A machine's own knobs, each saying its number as the model means it, and
/// what it is modelled on.
fn controls(desk: &mut Desk<'_, '_>, ui: &mut Ui, id: MachineId) {
    let model = Machine::model(id);
    let words = egui::RichText::new(model.after)
        .size(11.0)
        .color(theme::text_dim());
    ui.add(egui::Label::new(words).wrap());
    ui.add_space(GAP);
    desk.section(ui, model.name, |desk, ui| {
        ui.set_min_width(ui.available_width());
        for (k, knob) in model.knobs.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(KNOB, Sense::hover());
            let name = knob.name.to_lowercase();
            let say = |v| modular::said(knob, v);
            desk.knob_saying(ui, rect, k as u32, &name, Unit::Plain, &say);
        }
    });
    ui.add_space(GAP);
    desk.section(ui, "Output", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.knob(ui, Machine::OUTPUT, "output", Unit::Db);
        desk.choice(ui, Machine::QUALITY, "quality", 72.0);
    });
}

pub fn amp(desk: &mut Desk<'_, '_>, ui: &mut Ui, _: &mut Live, _: &mut super::State, _: &Heard) {
    strings::rig(desk, ui);
    ui.add_space(GAP);
    let level = [
        (GuitarAmp::INPUT, "input", Unit::Db),
        (GuitarAmp::OUTPUT, "output", Unit::Db),
    ];
    knobs(desk, ui, "Level", &level);
}

pub fn room(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    picture(ui, live, &mut state.borrowed, heard);
    desk.section(ui, "Room", |desk, ui| {
        ui.set_min_width(ui.available_width());
        desk.choice(ui, Room::KIND, "which", 112.0);
        desk.knob(ui, Room::AMOUNT, "amount", Unit::Share);
        desk.knob(ui, Room::RING, "rings", Unit::Share)
            .on_hover_text("How long it rings, beside how long one like it does");
        desk.knob(ui, Room::FAR, "far off", Unit::Share)
            .on_hover_text("How far away whoever listens is: less of what comes straight");
    });
}

pub fn drums(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    picture(ui, live, &mut state.borrowed, heard);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        desk.section(ui, "Bus", |desk, ui| {
            desk.knob(ui, DrumBus::DRIVE, "drive", Unit::Share);
            desk.knob(ui, DrumBus::GLUE, "glue", Unit::Share)
                .on_hover_text("A compressor that holds the kit together");
        });
        desk.section(ui, "Room", |desk, ui| {
            desk.knob(ui, DrumBus::ROOM, "amount", Unit::Share);
            desk.knob(ui, DrumBus::LENGTH, "rings", Unit::Seconds);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                desk.switch(ui, DrumBus::GATED, "Gated")
                    .on_hover_text("The room is cut off, as it was on the records of the 1980s");
            });
        });
        knobs(desk, ui, "Output", &[(DrumBus::OUTPUT, "output", Unit::Db)]);
    });
}

pub fn section(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    live: &mut Live,
    state: &mut super::State,
    heard: &Heard,
) {
    picture(ui, live, &mut state.borrowed, heard);
    let both = [
        (Section::AMOUNT, "amount", Unit::Share),
        (Section::OUTPUT, "output", Unit::Db),
    ];
    knobs(desk, ui, "Chorus", &both);
}

/// The presets that come with one of them, by name.
pub fn presets(id: BuiltinId) -> Vec<(&'static str, Vec<(u32, f32)>)> {
    use applause_session::strings::params::param as p;
    match id {
        BuiltinId::GuitarAmp => {
            const OUT: u32 = GuitarAmp::OUTPUT;
            vec![
                (
                    "Clean",
                    vec![
                        (p::AMP, 7.0),
                        (p::DRIVE, 20.0),
                        (p::CABINET, 6.0),
                        (OUT, -6.0),
                    ],
                ),
                (
                    "Edge of Breakup",
                    vec![(p::AMP, 1.0), (p::DRIVE, 45.0), (p::CABINET, 1.0)],
                ),
                ("Crunch", vec![(p::DRIVE, 55.0)]),
                (
                    "Lead",
                    vec![
                        (p::AMP, 6.0),
                        (p::DRIVE, 65.0),
                        (p::BOOST, 35.0),
                        (p::MIDDLE, 65.0),
                    ],
                ),
                (
                    "Modern Rhythm",
                    vec![
                        (p::GATE, 45.0),
                        (p::BOOST, 45.0),
                        (p::TIGHT, 80.0),
                        (p::AMP, 5.0),
                        (p::DRIVE, 60.0),
                        (p::MIDDLE, 40.0),
                        (p::CABINET, 4.0),
                    ],
                ),
                (
                    "Fuzz",
                    vec![
                        (p::DIRT, 2.0),
                        (p::DIRT_MUCH, 70.0),
                        (p::AMP, 1.0),
                        (p::DRIVE, 30.0),
                    ],
                ),
                (
                    "Bass",
                    vec![
                        (p::AMP, 9.0),
                        (p::DRIVE, 40.0),
                        (p::CLEAN, 120.0),
                        (p::CABINET, 8.0),
                    ],
                ),
            ]
        }
        BuiltinId::DrumBus => vec![
            (
                "Tight",
                vec![
                    (DrumBus::DRIVE, 10.0),
                    (DrumBus::GLUE, 45.0),
                    (DrumBus::ROOM, 0.0),
                ],
            ),
            (
                "Big Room",
                vec![
                    (DrumBus::ROOM, 45.0),
                    (DrumBus::LENGTH, 1.1),
                    (DrumBus::GLUE, 40.0),
                ],
            ),
            (
                "Gated Eighties",
                vec![
                    (DrumBus::ROOM, 60.0),
                    (DrumBus::LENGTH, 1.6),
                    (DrumBus::GATED, 1.0),
                ],
            ),
            (
                "Crushed",
                vec![
                    (DrumBus::DRIVE, 60.0),
                    (DrumBus::GLUE, 90.0),
                    (DrumBus::OUTPUT, -4.0),
                ],
            ),
        ],
        _ => Vec::new(),
    }
}
