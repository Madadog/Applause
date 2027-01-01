//! **The window of an instrument outside the computer**: which MIDI port it is on,
//! which sound it is to play, and how it is played.

use applause_edit::ops::external::{plug, port};
use applause_model::plugin::PluginSlot;
use applause_session::external::param as p;
use applause_session::outside::same_port;
use applause_session::Session;
use egui::{vec2, RichText, Ui};

use super::controls::{NAME, VALUE};
use super::desk::{Desk, Unit};
use super::signal::{Heard, Live};
use super::GAP;
use crate::{theme, Intent};

pub const WIDTH: f32 = 560.0;

/// The ports there are, looked up while the window is open.
#[derive(Default)]
pub struct State {
    pub(super) drawn: bool,
    there: Vec<String>,
}

impl State {
    pub(super) fn look(&mut self, session: &Session) {
        self.drawn = false;
        self.there = session.midi_outs().to_vec();
    }
}

pub fn show(
    desk: &mut Desk<'_, '_>,
    ui: &mut Ui,
    _: &mut Live,
    state: &mut super::State,
    _: &Heard,
) {
    let state = &mut state.external;
    state.drawn = true;
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        where_to(desk, ui, state);
        ui.horizontal_top(|ui| {
            desk.section(ui, "Sound", |desk, ui| {
                desk.choice(ui, p::PROGRAM, "program", 74.0);
                desk.choice(ui, p::BANK, "bank", 74.0);
                desk.choice(ui, p::BANK_FINE, "bank, fine", 74.0);
            });
            desk.section(ui, "Playing", |desk, ui| {
                desk.choice(ui, p::CHANNEL, "channel", 86.0);
                desk.knob(ui, p::BEND, "bend range", Unit::Semis)
                    .on_hover_text("How far the instrument bends, as it is set itself");
                desk.knob(ui, p::OFFSET, "offset", Unit::Ms).on_hover_text(
                    "Sooner or later than the rest of the song, for one that is slow to answer",
                );
            });
        });
        let says = "It is heard on its own. To have it in the song, plug what comes out of it \
                    into the soundcard, and record it on an audio track. An export has only \
                    what has been recorded.";
        let text = RichText::new(says).size(NAME).color(theme::text_dim());
        ui.add(egui::Label::new(text).wrap());
    });
}

fn where_to(desk: &mut Desk<'_, '_>, ui: &mut Ui, state: &State) {
    let now = port(desk.instance).unwrap_or_default().to_string();
    let there = state.there.iter().find(|n| same_port(n, &now));
    let mut to = None;
    ui.horizontal(|ui| {
        let shown = match now.is_empty() {
            true => "Choose a MIDI port",
            false => now.as_str(),
        };
        let combo = egui::ComboBox::from_id_salt(("port", desk.instance.id.get()))
            .selected_text(RichText::new(shown).size(VALUE + 1.0))
            .width(300.0)
            .show_ui(ui, |ui| {
                if state.there.is_empty() {
                    ui.label(RichText::new("No MIDI ports are plugged in").color(theme::text_dim()));
                }
                for name in &state.there {
                    if ui.selectable_label(same_port(name, &now), name).clicked() {
                        to = Some(name.clone());
                    }
                }
                if !now.is_empty() && ui.selectable_label(false, "None").clicked() {
                    to = Some(String::new());
                }
            })
            .response;
        combo.widget_info(|| {
            let mut w = egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, "MIDI port");
            w.current_text_value = Some(shown.into());
            w
        });
        let (text, colour) = match (now.is_empty(), there) {
            (true, _) => ("Nothing is sent yet", theme::text_dim()),
            (false, Some(_)) => ("Plugged in", theme::text_dim()),
            (false, None) => ("Not plugged in; it is used when it is", theme::arm_on()),
        };
        ui.label(RichText::new(text).size(NAME).color(colour));
    });
    if let Some(port) = to.filter(|_| desk.slot == PluginSlot::Instrument) {
        let plugged = plug(desk.track, desk.instance, &port);
        desk.out.push(Intent::Command(vec![plugged]));
    }
}
