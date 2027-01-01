//! **Instruments outside the computer**: which MIDI port one is plugged into.

use applause_model::document::Command;
use applause_model::ids::TrackId;
use applause_model::plugin::{Patch, PluginCommand, PluginInstance, PluginSlot};

/// The port `instrument` sends its notes to, if it is one and has been given one.
pub fn port(instrument: &PluginInstance) -> Option<&str> {
    let outside = instrument.plugin.is_outside();
    applause_session::external::port_of(instrument.state.as_deref()).filter(|_| outside)
}

/// Plug the instrument of `track` into `port`. What it is set to stays.
pub fn plug(track: TrackId, instrument: &PluginInstance, port: &str) -> Command {
    let state = (!port.is_empty()).then(|| port.as_bytes().into());
    let patch = Patch { params: instrument.params.clone(), state, ..Patch::default() };
    PluginCommand::SetPatch { track, slot: PluginSlot::Instrument, patch }.into()
}
