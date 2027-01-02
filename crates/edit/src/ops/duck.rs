//! **A track that makes room for another**: turned down each time the other
//! sounds, as a bass is under a kick. It is a compressor at the end of its
//! effects that listens to the other track, as anyone could have set it up.

use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginInstance, PluginRef, PluginSlot};
use applause_model::track::{Track, TrackKind};
use applause_session::effects::Compressor as C;

/// What a whole drum kit is listened to below, in hertz: nearly all there is down
/// there is the kick.
const KICK: f64 = 60.0;

/// Whether only the kick of a track is listened to: it plays a whole kit.
pub fn by_its_kick(source: &Track) -> bool {
    let kit = source.drums.is_some() || source.instrument.as_ref().is_some_and(PluginInstance::is_kit);
    let keys = || source.clips.iter().flat_map(|c| &c.notes).map(|n| n.pitch);
    let first = keys().next();
    kit && source.kind == TrackKind::Midi && keys().any(|k| Some(k) != first)
}

/// Which of the effects of `track` makes room for `source`, if one does.
pub fn made(track: &Track, source: TrackId) -> Option<usize> {
    let does = |p: &PluginInstance| {
        p.plugin == PluginRef::Builtin(BuiltinId::Compressor) && p.sidechain == Some(source)
    };
    track.fx.iter().position(does)
}

/// The commands that have `track` make room for `source`. None if it does already,
/// or is the same one.
pub fn under(doc: &Document, ids: &mut IdAlloc, track: TrackId, source: TrackId) -> Vec<Command> {
    let (Some(t), Some(s)) = (doc.track(track), doc.track(source)) else {
        return Vec::new();
    };
    if track == source || made(t, source).is_some() {
        return Vec::new();
    }
    let slot = PluginSlot::Fx(t.fx.len());
    let plugin = PluginRef::Builtin(BuiltinId::Compressor);
    let mut sets = vec![
        (C::THRESHOLD, -28.0),
        (C::RATIO, 4.0),
        (C::ATTACK, 1.0),
        (C::RELEASE, 160.0),
        (C::KNEE, 6.0),
    ];
    sets.extend(by_its_kick(s).then_some((C::KEY_HIGH, KICK)));
    let mut out = vec![
        PluginCommand::Insert { track, slot, id: ids.processor(), plugin }.into(),
        PluginCommand::SetSidechain { track, slot, source }.into(),
    ];
    let set = |(param, value)| PluginCommand::SetParam { track, slot, param, value }.into();
    out.extend(sets.into_iter().map(set));
    out
}
