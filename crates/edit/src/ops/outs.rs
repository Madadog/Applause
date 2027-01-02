//! **The sounds of a kit on tracks of their own.** An instrument that plays several
//! things (the drums of a kit, the pads of a sampler) offers each as an output, and a
//! bus can have one of them to itself ([`applause_model::routing::OutOf`]). The notes and
//! the instrument stay where they are; only the sound goes elsewhere.

use applause_model::clip::Clip;
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
use applause_model::routing::OutOf;
use applause_model::track::{Track, TrackCommand, TrackKind};
use applause_music::drums::Piece;
use applause_session::drums::{Slot, INFO};
use applause_session::sampler::map::{Map, Zone};
use applause_session::{Offers, Out, OUTS};

/// What an instrument has to offer: every drum of a kit, a SoundFont's too, and of a
/// sampler every key that has a recording to itself. A plugin from elsewhere has the
/// outputs it has past its first, which are in `offers`. Others have nothing.
pub fn offered(plugin: &PluginInstance, offers: Option<&Offers>) -> Vec<Out> {
    match plugin.plugin {
        PluginRef::Builtin(BuiltinId::DrumMachine) => (INFO.iter().enumerate())
            .map(|(id, slot)| Out { id: id as u16, name: slot.name.into() })
            .collect(),
        PluginRef::Builtin(BuiltinId::Sampler) => {
            let map = plugin.state.as_deref().and_then(Map::from_bytes).unwrap_or_default();
            (0..128u8).filter_map(|key| Some(Out { id: key.into(), name: pad(&map, key)? })).collect()
        }
        PluginRef::SoundFont { .. } if plugin.is_kit() => (0..128u8)
            .filter_map(|key| Some(Out { id: key.into(), name: Piece::from_gm(key)?.name().into() }))
            .collect(),
        _ => offers.and_then(|o| o.get(&plugin.id)).cloned().unwrap_or_default(),
    }
}

/// Whether what it has to offer is known only to the plugin: which notes go to which output
/// is set in its own window, and what goes to none of them is in its first.
pub fn is_elsewhere(plugin: &PluginInstance) -> bool {
    !matches!(plugin.plugin, PluginRef::Builtin(_) | PluginRef::SoundFont { .. })
}

/// What is on a key of a sampler that is for that key alone.
fn pad(map: &Map, key: u8) -> Option<String> {
    let here = |z: &&Zone| z.low <= key && key <= z.high;
    let zone = map.zones.iter().filter(here).find(|z| z.low == z.high)?;
    let called = |z: &Zone| map.sounds.get(usize::from(z.sound)).map_or("", |s| s.name.trim());
    let name = called(zone);
    let key_name = super::notes::pitch_name(key);
    // The slices of one loop are all called what it is.
    let alone = map.zones.iter().filter(|z| z.low == z.high && called(z) == name).count() == 1;
    Some(match (name.is_empty(), alone) {
        (true, _) => key_name,
        (_, true) => name.into(),
        _ => format!("{name} {key_name}"),
    })
}

/// Which of them a track plays, in the order they are offered in. All of them, where that
/// cannot be known.
pub fn played(t: &Track, offers: Option<&Offers>) -> Vec<Out> {
    let Some(plugin) = &t.instrument else {
        return Vec::new();
    };
    if is_elsewhere(plugin) {
        return offered(plugin, offers);
    }
    let drums = plugin.plugin == PluginRef::Builtin(BuiltinId::DrumMachine);
    let out = |pitch: u8| match drums {
        true => Piece::from_gm(pitch).map(|p| Slot::of(p) as u16),
        false => Some(u16::from(pitch)),
    };
    let clips = t.clips.iter().filter(|c: &&Clip| !c.muted);
    let notes = clips.flat_map(|c| c.notes.iter()).filter(|n| !n.expression.muted && !t.hushed.contains(&n.pitch));
    let used: std::collections::BTreeSet<u16> = notes.filter_map(|n| out(n.pitch)).collect();
    let mut all = offered(plugin, offers);
    all.retain(|o| used.contains(&o.id));
    all
}

/// The track that has an output of `t`'s instrument, if one does.
pub fn on(doc: &Document, t: TrackId, out: u16) -> Option<&Track> {
    doc.tracks.iter().find(|o| o.hears == Some(OutOf { track: t, out }))
}

/// Give each of `outs` a track of its own, in order, right below the one they are from and
/// those that have some already. Each is as loud, and in the same place, and goes to the
/// same places, as its instrument's track. Those that have one are left alone, and so are
/// those there is no more room for. With the tracks that were made.
pub fn apart(doc: &Document, t: &Track, outs: &[Out], ids: &mut IdAlloc) -> (Vec<Command>, Vec<TrackId>) {
    let heard: Vec<usize> = (doc.tracks.iter().enumerate())
        .filter(|(_, o)| o.hears.is_some_and(|of| of.track == t.id))
        .map(|(at, _)| at)
        .collect();
    let own = doc.tracks.iter().position(|o| o.id == t.id);
    let Some(own) = own else {
        return Default::default();
    };
    // Below those that follow on from it without a gap.
    let mut at = own + 1;
    while heard.contains(&at) {
        at += 1;
    }
    let new = outs.iter().filter(|o| on(doc, t.id, o.id).is_none());
    let (mut cmds, mut made) = (Vec::new(), Vec::new());
    for out in new.take(OUTS.saturating_sub(heard.len())) {
        let id = ids.track();
        let mut track = Track::new(id, TrackKind::Bus, out.name.clone());
        track.hears = Some(OutOf { track: t.id, out: out.id });
        (track.gain_db, track.pan, track.width) = (t.gain_db, t.pan, t.width);
        (track.shelves, track.route, track.vca) = (t.shelves, t.route, t.vca);
        (track.sends, track.colour) = (t.sends.clone(), t.colour);
        let track = Box::new(track);
        cmds.push(TrackCommand::Insert { track, index: at + made.len() }.into());
        made.push(id);
    }
    (cmds, made)
}
