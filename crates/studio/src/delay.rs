//! **How late a recording arrives**: the row that says so, among the settings
//! of the sound card and again in the looper's own, since both go by it.
//!
//! What is done with the figure is the session's
//! ([`Session::set_recording_delay`](applause_session::Session::set_recording_delay)).

use egui::{DragValue, Ui};

/// The longest that can be asked for, in milliseconds.
const MOST: f32 = 1_000.0;

/// How things stand, for the row to be drawn from.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Delay {
    /// What somebody has set, in milliseconds; `None` to go by the device.
    pub own: Option<f32>,
    /// What it is taken to be now, in milliseconds.
    pub now: f32,
    /// Notes go back to where the keys were pressed.
    pub as_pressed: bool,
    /// Whether there is an output and an input to measure it with.
    pub measurable: bool,
    /// Whether it is being measured.
    pub measuring: bool,
}

/// What the row can ask for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    /// This many milliseconds; `None` to go by the device.
    Late(Option<f32>),
    AsPressed(bool),
    Measure,
}

impl Delay {
    /// The figure, whether it is worked out, and the button that finds it.
    pub fn figure(&self, ui: &mut Ui) -> Option<Ask> {
        let mut out = None;
        ui.horizontal(|ui| {
            let mut late = self.own.unwrap_or(self.now);
            let field = DragValue::new(&mut late)
                .range(0.0..=MOST)
                .speed(0.1)
                .max_decimals(1)
                .suffix(" ms");
            let tip = "How long it is from a sound leaving the computer to what was played to it \
                       coming back in. Recordings and loops are put that much earlier, so that \
                       they line up with what you heard.";
            if ui.add(field).on_hover_text(tip).changed() {
                out = Some(Ask::Late(Some(late)));
            }
            let mut auto = self.own.is_none();
            let tip = "Work it out from the sound card's buffers. The card may be slower than \
                       they say: Measure finds out.";
            if ui.checkbox(&mut auto, "Auto").on_hover_text(tip).changed() {
                out = Some(Ask::Late((!auto).then_some(self.now)));
            }
            let (label, tip) = match (self.measuring, self.measurable) {
                (true, _) => (
                    "Listening…",
                    "Playing a burst of noise and listening for it",
                ),
                (_, true) => (
                    "Measure",
                    "Plays a short burst of noise and listens for it. Join an output to an \
                     input with a cable first, or hold the microphone to a speaker.",
                ),
                (_, false) => ("Measure", "Needs a sound card that is open, with an input"),
            };
            let able = self.measurable && !self.measuring;
            let button = ui.add_enabled(able, egui::Button::new(label));
            if button
                .on_hover_text(tip)
                .on_disabled_hover_text(tip)
                .clicked()
            {
                out = Some(Ask::Measure);
            }
        });
        out
    }

    /// Whether notes are moved as well as sound.
    pub fn notes(&self, ui: &mut Ui) -> Option<Ask> {
        let mut on = self.as_pressed;
        let tip =
            "Off, notes from a keyboard stay where you heard them. On, they go back to where \
                   you pressed the keys: for a keyboard that you hear directly, rather than \
                   through the program.";
        let changed = ui
            .checkbox(&mut on, "Move notes as well")
            .on_hover_text(tip)
            .changed();
        changed.then_some(Ask::AsPressed(on))
    }
}
