//! **The face of the wavetable synthesiser.**

use egui::Ui;

use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use super::Head;

pub const WIDTH: f32 = 640.0;

/// What it has of its own in the row over the picture.
pub const HEAD: Option<Head> = None;

#[derive(Default)]
pub struct State {}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    _live: &mut Live,
    _state: &mut super::State,
    _heard: &Heard,
) {
    desk.section(ui, "Output", |desk, ui| {
        desk.knob(ui, 0, "output", Unit::Db);
    });
}
