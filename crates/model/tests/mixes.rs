//! Mixes that are kept beside the one that is heard: what comes back with one, and that
//! nothing is lost by it.

use applause_model::automation::{Scale, AutomationCommand, AutomationTarget};
use applause_model::document::Document;
use applause_model::ids::{IdAlloc, LaneId, ProcessorId, TrackId};
use applause_model::plugin::{BuiltinId, PluginCommand, PluginRef, PluginSlot};
use applause_model::routing::RoutingCommand as R;
use applause_model::track::{TrackCommand, TrackKind};

const T: TrackId = TrackId(1);

fn insert(d: &mut Document, track: TrackId, at: usize, id: u64, plugin: BuiltinId) {
    let (slot, plugin) = (PluginSlot::Fx(at), PluginRef::Builtin(plugin));
    d.apply(PluginCommand::Insert { track, slot, id: ProcessorId(id), plugin });
}

fn turn(d: &mut Document, track: TrackId, at: usize, value: f64) {
    d.apply(PluginCommand::SetParam { track, slot: PluginSlot::Fx(at), param: 0, value });
}

/// A track with a delay on it, set to 0.25, and an EQ on the master.
fn song() -> Document {
    let mut d = Document::default();
    d.apply(TrackCommand::Add { id: T, kind: TrackKind::Audio, name: "Vox".into() });
    insert(&mut d, T, 0, 5, BuiltinId::Delay);
    insert(&mut d, TrackId::MASTER, 0, 6, BuiltinId::Eq);
    turn(&mut d, T, 0, 0.25);
    d
}

/// The effects of the track, whether each is on, and the first knob of each.
fn chain(d: &Document) -> Vec<(u64, bool, Option<f64>)> {
    let fx = &d.track(T).unwrap().fx;
    fx.iter().map(|p| (p.id.0, !p.bypass, p.params.first().map(|p| p.1))).collect()
}

#[test]
fn the_first_time_the_other_is_a_copy() {
    let mut d = song();
    let was = d.clone();
    d.apply(R::SwapMix);
    assert!(d.other_mix.as_ref().unwrap().hears_b);
    d.apply(R::SwapMix);
    assert!(!d.other_mix.as_ref().unwrap().hears_b);
    d.apply(R::DropOtherMix);
    assert_eq!(d, was);
    assert!(d.apply(R::DropOtherMix).is_empty());
}

#[test]
fn each_of_two_mixes_has_its_own_faders_effects_and_master() {
    let mut d = song();
    d.apply(R::SwapMix);
    d.apply(TrackCommand::SetGain { id: T, db: -6.0 });
    d.apply(R::SetMasterGain { db: -3.0 });
    turn(&mut d, T, 0, 0.75);
    turn(&mut d, TrackId::MASTER, 0, 0.5);
    // One that is only in B, with a lane, and A's is gone from it.
    insert(&mut d, T, 1, 7, BuiltinId::Reverb);
    let target = AutomationTarget::PluginParam { processor: ProcessorId(7), param: 0 };
    d.apply(AutomationCommand::AddLane { track: T, lane: LaneId(9), target, default: 0.5, scale: Some(Scale { min: 0.0, max: 1.0, logarithmic: false }) });
    d.apply(PluginCommand::Remove { track: T, slot: PluginSlot::Fx(0) });
    let b = d.clone();

    d.apply(R::SwapMix);
    assert_eq!(chain(&d), [(5, true, Some(0.25)), (7, false, None)].map(|(a, b, c)| (a, b, c)));
    assert_eq!((d.track(T).unwrap().gain_db, d.master.strip.gain_db), (0.0, 0.0));
    assert_eq!(d.master.strip.fx[0].params.first().map(|p| p.1), song().master.strip.fx[0].params.first().map(|p| p.1));
    assert_eq!(d.track(T).unwrap().lanes, b.track(T).unwrap().lanes, "its lane waits for it");

    d.apply(R::SwapMix);
    let on: Vec<_> = chain(&d).into_iter().filter(|p| p.1).collect();
    assert_eq!(on, chain(&b), "B is as it was left");
    assert_eq!((d.track(T).unwrap().gain_db, d.master.strip.gain_db), (-6.0, -3.0));
    assert_eq!(d.master.strip.fx[0].params.first().map(|p| p.1), Some(0.5));
}

#[test]
fn a_scene_has_the_effects_with_it_and_an_old_one_says_nothing_of_them() {
    let mut d = song();
    d.apply(R::SaveScene { name: "first".into() });
    turn(&mut d, T, 0, 0.9);
    d.scenes.push(d.scenes[0].clone());
    d.scenes[1].master = None;
    d.scenes[1].tracks[0].fx = None;
    d.apply(TrackCommand::SetGain { id: T, db: -9.0 });
    d.apply(R::RecallScene { index: 1 });
    assert_eq!((chain(&d)[0].2, d.track(T).unwrap().gain_db), (Some(0.9), 0.0));
    d.apply(R::RecallScene { index: 0 });
    assert_eq!(chain(&d)[0].2, Some(0.25));
}

#[test]
fn what_it_says_is_what_it_did() {
    let mut d = song();
    d.apply(R::SwapMix);
    insert(&mut d, T, 0, 7, BuiltinId::Reverb);
    d.apply(TrackCommand::SetPan { id: T, pan: 0.5 });
    let mut folded = d.clone();
    for e in d.apply(R::SwapMix) {
        folded.fold(&e);
    }
    assert_eq!(folded, d);
    // And it is in the file as it is here.
    let back: Document = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
    assert_eq!(back, d);
}

#[test]
fn a_number_that_only_a_kept_mix_has_is_not_given_out_again() {
    let mut d = song();
    insert(&mut d, T, 1, 40, BuiltinId::Reverb);
    d.apply(R::SaveScene { name: "wet".into() });
    d.apply(PluginCommand::Remove { track: T, slot: PluginSlot::Fx(1) });
    let mut ids = IdAlloc::default();
    ids.observe(&d);
    assert!(ids.processor().0 > 40);
}
