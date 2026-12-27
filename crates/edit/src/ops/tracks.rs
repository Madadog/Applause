//! **Track ops** — duplicating a track, and moving tracks up and down the list.

use std::collections::HashMap;

use applause_model::automation::AutomationTarget;
use applause_model::document::Command;
use applause_model::ids::{CompId, IdAlloc, ProcessorId, TrackId};
use applause_model::looper::Material;
use applause_model::track::{Track, TrackCommand};

/// A copy of `t` that can sit beside it: the same sound, routing and
/// contents, with a fresh id for everything in it that has one — the track,
/// its plugins, its clips and their notes, its lanes and their clips, and its
/// comp groups — and automation re-pointed at the copy's own plugins.
///
/// Not armed: a duplicate that silently recorded alongside its original would
/// be a surprise on the next pass.
pub fn duplicate(t: &Track, ids: &mut IdAlloc) -> Track {
    let mut copy = t.clone();
    copy.id = ids.track();
    copy.name = format!("{} copy", t.name);
    copy.arm = false;

    let mut processors: HashMap<ProcessorId, ProcessorId> = HashMap::new();
    for p in copy.instrument.iter_mut().chain(copy.fx.iter_mut()) {
        let fresh = ids.processor();
        processors.insert(p.id, fresh);
        p.id = fresh;
    }

    renumber(&mut copy, ids);
    for l in &mut copy.loops {
        l.id = ids.looped();
        for layer in &mut l.layers {
            if let Material::Notes(notes) = &mut layer.material {
                notes.iter_mut().for_each(|n| n.id = ids.note());
            }
        }
    }
    let parked = copy.versions.iter_mut().flat_map(|v| &mut v.lanes);
    for lane in copy.lanes.iter_mut().chain(parked) {
        if let AutomationTarget::PluginParam { processor, .. }
        | AutomationTarget::PluginBypass { processor } = &mut lane.target
        {
            if let Some(fresh) = processors.get(processor) {
                *processor = *fresh;
            }
        }
    }
    copy
}

/// Give everything on the timeline of `t`, and of its other versions, a number
/// of its own: the clips and their notes, the comp groups, the lanes and the
/// versions.
pub fn renumber(t: &mut Track, ids: &mut IdAlloc) {
    let mut comps: HashMap<CompId, CompId> = HashMap::new();
    let mut comp = |c: &mut Option<CompId>, ids: &mut IdAlloc| {
        if let Some(old) = *c {
            *c = Some(*comps.entry(old).or_insert_with(|| ids.comp()));
        }
    };
    let parked = t.versions.iter_mut().flat_map(|v| v.clips.iter_mut().chain(&mut v.midi_takes));
    for c in t.clips.iter_mut().chain(&mut t.midi_takes).chain(parked) {
        c.id = ids.clip();
        comp(&mut c.comp, ids);
        c.notes.iter_mut().for_each(|n| n.id = ids.note());
    }
    let parked = t.versions.iter_mut();
    let parked = parked.flat_map(|v| v.audio_clips.iter_mut().chain(&mut v.takes));
    for c in t.audio_clips.iter_mut().chain(&mut t.takes).chain(parked) {
        c.id = ids.clip();
        comp(&mut c.comp, ids);
    }
    let parked = t.versions.iter_mut().flat_map(|v| &mut v.lanes);
    for lane in t.lanes.iter_mut().chain(parked) {
        lane.id = ids.lane();
        lane.clips.iter_mut().for_each(|c| c.id = ids.clip());
    }
    for v in &mut t.versions {
        let fresh = ids.version();
        if t.version == Some(v.id) {
            t.version = Some(fresh);
        }
        v.id = fresh;
    }
}

/// The commands that turn the track order `now` into `want`, which must hold
/// the same tracks. One `Reorder` per track that has to move, in an order that
/// gets there.
pub fn reorder(now: &[TrackId], want: &[TrackId]) -> Vec<Command> {
    let mut order = now.to_vec();
    let mut out = Vec::new();
    for (to, id) in want.iter().enumerate() {
        if order.get(to) == Some(id) {
            continue;
        }
        let Some(from) = order.iter().position(|t| t == id) else {
            continue;
        };
        let t = order.remove(from);
        order.insert(to, t);
        out.push(TrackCommand::Reorder { id: *id, to }.into());
    }
    out
}

/// `order` with every track in `chosen` taken out and put in, together and in
/// the order they had, before the track that is at `gap` now (or at the end).
pub fn put_at(order: &[TrackId], chosen: &[TrackId], gap: usize) -> Vec<TrackId> {
    let gap = gap.min(order.len());
    let picked = |t: &&TrackId| chosen.contains(t);
    let rest = |part: &[TrackId]| {
        part.iter()
            .filter(|t| !picked(t))
            .copied()
            .collect::<Vec<_>>()
    };
    let mut out = rest(&order[..gap]);
    out.extend(order.iter().filter(picked));
    out.extend(rest(&order[gap..]));
    out
}

/// `order` with every track in `chosen` moved one place up (`up`) or down,
/// past a neighbour that is not chosen. A chosen track already at the end it
/// is moving towards stays, and so does a chosen track behind it, so a block
/// moves as a block or not at all.
pub fn shift(order: &[TrackId], chosen: &[TrackId], up: bool) -> Vec<TrackId> {
    let mut out = order.to_vec();
    let picked = |t: &TrackId| chosen.contains(t);
    let n = out.len();
    match up {
        true => {
            for i in 1..n {
                if picked(&out[i]) && !picked(&out[i - 1]) {
                    out.swap(i, i - 1);
                }
            }
        }
        false => {
            for i in (0..n.saturating_sub(1)).rev() {
                if picked(&out[i]) && !picked(&out[i + 1]) {
                    out.swap(i, i + 1);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::AutomationLane;
    use applause_model::clip::Clip;
    use applause_model::document::Document;
    use applause_model::note::Note;
    use applause_model::plugin::{BuiltinId, PluginInstance, PluginRef};
    use applause_model::track::TrackKind;
    use applause_time::MusicalTime;

    fn t(n: u64) -> TrackId {
        TrackId(n)
    }

    #[test]
    fn a_duplicate_has_its_own_ids_and_its_automation_follows_its_own_plugins() {
        let mut ids = IdAlloc::new();
        let mut track = Track::new(ids.track(), TrackKind::Midi, "keys".into());
        let synth = ids.processor();
        track.instrument = Some(PluginInstance::new(
            synth,
            PluginRef::Builtin(BuiltinId::PolySynth),
        ));
        track.arm = true;
        let mut clip = Clip::new(ids.clip(), MusicalTime::ZERO, MusicalTime::BEAT * 4);
        clip.notes.push(Note {
            expression: Default::default(),
            id: ids.note(),
            pitch: 60,
            start: MusicalTime::ZERO,
            len: MusicalTime::BEAT,
            velocity: 0.8,
        });
        track.clips.push(clip);
        let target = AutomationTarget::PluginParam {
            processor: synth,
            param: 0,
        };
        track
            .lanes
            .push(AutomationLane::new(ids.lane(), target, 0.5));

        let copy = duplicate(&track, &mut ids);
        assert_ne!(copy.id, track.id);
        assert_eq!(copy.name, "keys copy");
        assert!(!copy.arm, "a copy is never armed");
        let fresh = copy.instrument.as_ref().unwrap().id;
        assert_ne!(fresh, synth);
        assert_ne!(copy.clips[0].id, track.clips[0].id);
        assert_ne!(copy.clips[0].notes[0].id, track.clips[0].notes[0].id);
        assert_eq!(copy.clips[0].notes[0].pitch, 60, "the music is the same");
        assert_ne!(copy.lanes[0].id, track.lanes[0].id);
        assert_eq!(
            copy.lanes[0].target,
            AutomationTarget::PluginParam {
                processor: fresh,
                param: 0
            },
            "the copy's lane drives the copy's synth"
        );

        // And the model takes it beside the original.
        let mut doc = Document::default();
        doc.tracks.push(track);
        let events = doc.apply(TrackCommand::Insert {
            track: Box::new(copy.clone()),
            index: 1,
        });
        assert!(!events.is_empty(), "{events:?}");
        assert_eq!(doc.tracks[1], copy);
        // Twice is refused: every id in it is taken now.
        let again = doc.apply(TrackCommand::Insert {
            track: Box::new(copy),
            index: 2,
        });
        assert!(
            matches!(
                again.as_slice(),
                [applause_model::document::Event::Rejected { .. }]
            ),
            "{again:?}"
        );
    }

    #[test]
    fn a_block_moves_as_a_block_and_stops_at_the_end() {
        let order = [t(1), t(2), t(3), t(4)];
        assert_eq!(shift(&order, &[t(2), t(3)], true), [t(2), t(3), t(1), t(4)]);
        assert_eq!(
            shift(&order, &[t(1), t(3)], true),
            [t(1), t(3), t(2), t(4)],
            "the top one cannot go higher, the other still moves"
        );
        assert_eq!(
            shift(&order, &[t(3), t(4)], false),
            order,
            "already at the bottom"
        );
    }

    #[test]
    fn reorder_reaches_the_order_it_was_asked_for() {
        let now = [t(1), t(2), t(3), t(4)];
        let want = [t(3), t(1), t(4), t(2)];
        let mut doc = Document::default();
        for id in now {
            doc.apply(TrackCommand::Add {
                id,
                kind: TrackKind::Bus,
                name: format!("{id}"),
            });
        }
        for cmd in reorder(&now, &want) {
            doc.apply(cmd);
        }
        let got: Vec<TrackId> = doc.tracks.iter().map(|t| t.id).collect();
        assert_eq!(got, want);
    }
}
