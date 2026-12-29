//! **A wavetable of one's own in the wavetable synth**: put into one of its
//! oscillators, or taken out to be saved.
//!
//! The table is part of the synth's state, as if it had been drawn there; no
//! file is named in the document. Reading and writing files is
//! [`applause_session::wavetables`]'.

use std::sync::Arc;

use applause_model::document::{Command, Document};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{
    BuiltinId, Patch, PluginCommand, PluginInstance, PluginRef, PluginSlot,
};
use applause_session::wavetable::own::{Own, Table};
use applause_session::wavetable::params::{knob, osc, Module, OSCS};
use applause_session::wavetable::{shown, tables};

/// The wavetable synth `processor` is, and where it is.
fn find(
    doc: &Document,
    processor: ProcessorId,
) -> Result<(TrackId, PluginSlot, &PluginInstance), String> {
    let mut all = doc
        .strips()
        .filter_map(|t| Some((t.id, t.instrument.as_ref()?)));
    let (track, it) = all
        .find(|(_, i)| i.id == processor)
        .ok_or("it is no longer there")?;
    if it.plugin != PluginRef::Builtin(BuiltinId::Wavetable) {
        return Err("it does not play wavetables".into());
    }
    Ok((track, PluginSlot::Instrument, it))
}

/// The command that has oscillator `which` of `processor`, 0 to 2, play
/// `table`: a wavetable from now on if it was something that has none, and on.
pub fn give(
    doc: &Document,
    processor: ProcessorId,
    which: usize,
    table: Table,
) -> Result<Command, String> {
    let (track, slot, it) = find(doc, processor)?;
    let which = which.min(OSCS - 1);
    let mut own = Own::of(it.state.as_deref());
    own.tables[which] = Some(Arc::new(table));
    let module = it.params.iter().find(|(id, _)| *id == osc(which, knob::MODULE));
    let module = Module::at(module.map_or(0.0, |(_, v)| *v as f32));
    // One that has a table already goes on doing with this what it did with that.
    let module = if module.has_table() { module } else { Module::Table };
    let sets = [
        (knob::ON, 1.0),
        (knob::MODULE, module as usize as f64),
        (knob::TABLE, tables::OWN as f64),
    ];
    let sets = sets.map(|(what, v)| (osc(which, what), v));
    let mut params = it.params.clone();
    params.retain(|(id, _)| sets.iter().all(|s| s.0 != *id));
    params.extend(sets);
    let state = Some(own.to_bytes().into());
    let patch = Patch {
        params,
        state,
        ..Patch::default()
    };
    Ok(PluginCommand::SetPatch { track, slot, patch }.into())
}

/// The table oscillator `which` of `processor` has, its own or one of those
/// the synth comes with.
pub fn taken(doc: &Document, processor: ProcessorId, which: usize) -> Result<Table, String> {
    let (_, _, it) = find(doc, processor)?;
    let which = which.min(OSCS - 1);
    let mut values = it.params.iter();
    let knob = values.find(|(id, _)| *id == osc(which, knob::TABLE));
    let n = knob.map_or(tables::FIRST, |(_, v)| tables::at(*v as f32));
    let own = Own::of(it.state.as_deref());
    Ok(match shown::Table::of(&own, which, n as f32) {
        shown::Table::Own(table) => (*table).clone(),
        shown::Table::Built(_) => Table::from_built_in(n),
    })
}
