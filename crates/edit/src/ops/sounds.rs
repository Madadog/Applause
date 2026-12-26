//! **A recording for a built-in processor to play**: the response of the
//! convolution reverb, for now.
//!
//! Which file it is is part of the instance ([`PluginInstance::sounds`]), so it
//! is undone, saved with the project and reported missing like a clip's. This is
//! the command; reading the file, and saying why it cannot be, is the session's
//! ([`Session::readable_audio`](applause_session::Session::readable_audio)).

use applause_model::clip::AudioSource;
use applause_model::document::{Command, Document};
use applause_model::ids::ProcessorId;
use applause_model::plugin::{
    BuiltinId, Patch, PluginCommand, PluginInstance, PluginRef, PluginSlot,
};
use applause_session::effects::convolution;

/// Whether `instance` can be given a file.
pub fn takes(instance: &PluginInstance) -> bool {
    instance.plugin == PluginRef::Builtin(BuiltinId::Convolution)
}

/// The command that has `processor` play `sound`, and nothing else about it
/// changed. `Err` says why not.
pub fn give(doc: &Document, processor: ProcessorId, sound: AudioSource) -> Result<Command, String> {
    let mut all = doc.tracks.iter().flat_map(|t| {
        let instrument = t.instrument.iter().map(|i| (PluginSlot::Instrument, i));
        let effects = (0..).map(PluginSlot::Fx).zip(&t.fx);
        instrument.chain(effects).map(|(slot, i)| (t.id, slot, i))
    });
    let (track, slot, instance) = all
        .find(|(_, _, i)| i.id == processor)
        .ok_or("it is no longer there")?;
    if !takes(instance) {
        return Err("it does not play files".into());
    }
    let mut params = instance.params.clone();
    let own = f64::from(convolution::spaces::OWN);
    params.retain(|(id, _)| *id != convolution::param::SPACE);
    params.push((convolution::param::SPACE, own));
    Ok(PluginCommand::SetPatch {
        track,
        slot,
        patch: Patch {
            params,
            state: instance.state.clone(),
            sounds: vec![sound],
        },
    }
    .into())
}
