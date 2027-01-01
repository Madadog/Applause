//! **The tone of the song brought nearer that of its reference**: the equalizer that does
//! it, on the master.

use applause_model::document::{Command, Document};
use applause_model::ids::{ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_session::effects::eq;
use applause_session::tone::{self, Tone};

/// The master's equalizer that was made here before, if there is one, and how it stands.
pub fn made(doc: &Document) -> Option<(usize, eq::Settings)> {
    let fx = &doc.master.strip.fx;
    fx.iter().enumerate().filter(|(_, f)| is_eq(f) && !f.bypass).find_map(|(k, f)| {
        let set = tone::stands(|id| {
            f.params.iter().find(|(p, _)| *p == id).map(|(_, v)| *v as f32)
        });
        tone::is_fitted(&set.bands).then_some((k, set))
    })
}

fn is_eq(f: &PluginInstance) -> bool {
    f.plugin == PluginRef::Builtin(BuiltinId::Eq)
}

/// What brings the song `part` of the way, `ours` being what it is like now and `theirs`
/// the reference; and how far off it is without that, in dB on average. `id` is for an
/// equalizer that is not there yet.
pub fn matched(
    doc: &Document,
    rate: f32,
    (ours, theirs): (&Tone, &Tone),
    part: f32,
    id: ProcessorId,
) -> (Vec<Command>, f32) {
    let track = TrackId::MASTER;
    let was = made(doc);
    // What the one that is there does is in what was heard, and is taken out of it again:
    // asked for twice, it is the same.
    let does = was.as_ref().map_or([0.0; tone::THIRDS], |(_, set)| tone::of(&set.bands, rate));
    let bare: Tone = std::array::from_fn(|k| ours[k] - does[k]);
    let off = tone::between(&bare, theirs);
    let mean = off.iter().map(|x| x.abs()).sum::<f32>() / off.len() as f32;
    let bands = tone::fit(&off.map(|x| x * part), rate);
    if was.as_ref().is_some_and(|(_, set)| alike(&set.bands, &bands)) {
        return (Vec::new(), mean);
    }
    let slot = PluginSlot::Fx(was.as_ref().map_or(0, |(k, _)| *k));
    let mut cmds: Vec<Command> = Vec::new();
    if was.is_none() {
        let plugin = PluginRef::Builtin(BuiltinId::Eq);
        cmds.push(PluginCommand::Insert { track, slot, id, plugin }.into());
    }
    cmds.extend(tone::params(&bands).into_iter().map(|(param, value)| {
        PluginCommand::SetParam { track, slot, param, value: value.into() }.into()
    }));
    (cmds, mean)
}

/// Within what the ear of a program makes of the same song twice.
fn alike(a: &[eq::Band; eq::BANDS], b: &[eq::Band; eq::BANDS]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a.gain - b.gain).abs() < 0.25)
}
