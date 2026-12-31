//! Processors carried between slots: dragged from one strip's box to another
//! strip's, or to another place in the same chain. A strip is a track or the
//! master channel, and it makes no difference which.
//!
//! A **move** keeps the processor's identity. Its automation lanes and MIDI
//! bindings go with it to the new track, because they name the processor and
//! not the slot, and a lane left behind would drive nothing. A **copy** is a
//! new processor with the same plugin, parameters, state, bypass and
//! side-chain, as `plugin.duplicate` makes. Its lanes stay with the original.
//!
//! The patch is the document's, so a caller whose plugins keep state the
//! document has not seen (a plugin's own window) folds it in first —
//! `Session::capture_state`.

use applause_model::automation::{AutomationCommand, AutomationLane, AutomationTarget};
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, ProcessorId, TrackId};
use applause_model::learn::LearnCommand;
use applause_model::plugin::{Patch, PluginCommand, PluginInstance, PluginSlot};
use applause_model::track::TrackKind;

/// Where a processor is going: the instrument slot, or a gap in the effects
/// chain — `Before(i)` lands it at index `i` of the chain as it is *now*, so
/// `Before(len)` is the end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dest {
    Instrument,
    Before(usize),
}

/// Whether a processor in `from` can be put at `to` on `onto` at all: an
/// instrument only in a MIDI track's instrument slot, an effect only in a
/// chain. The drop target's highlight and [`carry`] both ask this.
pub fn fits(from: PluginSlot, onto: TrackKind, to: Dest) -> bool {
    match (from, to) {
        (PluginSlot::Instrument, Dest::Instrument) => onto == TrackKind::Midi,
        (PluginSlot::Fx(_), Dest::Before(_)) => true,
        _ => false,
    }
}

/// Whether the drop would change nothing: back where it came from.
pub fn stays(from_track: TrackId, from: PluginSlot, to_track: TrackId, to: Dest) -> bool {
    from_track == to_track
        && match (from, to) {
            (PluginSlot::Instrument, Dest::Instrument) => true,
            (PluginSlot::Fx(i), Dest::Before(b)) => b == i || b == i + 1,
            _ => false,
        }
}

/// The commands that move (or, with `copy`, copy) the processor in `from` on
/// `from_track` to `to` on `to_track`. One batch, so one undo step. `Err` says
/// why not.
pub fn carry(
    doc: &Document,
    ids: &mut IdAlloc,
    from_track: TrackId,
    from: PluginSlot,
    to_track: TrackId,
    to: Dest,
    copy: bool,
) -> Result<Vec<Command>, String> {
    let source = doc.track(from_track).ok_or("that track is gone")?;
    let dest = doc.track(to_track).ok_or("that track is gone")?;
    let p = match from {
        PluginSlot::Instrument => source.instrument.as_ref(),
        PluginSlot::Fx(i) => source.fx.get(i),
    }
    .ok_or("that slot is empty")?
    .clone();
    if !fits(from, dest.kind, to) {
        return Err(match from {
            PluginSlot::Instrument => format!("{} cannot hold an instrument", dest.name),
            PluginSlot::Fx(_) => "an effect goes in the effects chain".into(),
        });
    }
    if !copy && stays(from_track, from, to_track, to) {
        return Ok(Vec::new());
    }

    // Within one chain a move is a reorder: the same instance, no reload.
    if let (false, true, PluginSlot::Fx(i), Dest::Before(b)) =
        (copy, from_track == to_track, from, to)
    {
        let to = if b > i { b - 1 } else { b };
        return Ok(vec![PluginCommand::MoveFx {
            track: from_track,
            from: i,
            to: to.min(source.fx.len().saturating_sub(1)),
        }
        .into()]);
    }

    let slot = match to {
        Dest::Instrument => PluginSlot::Instrument,
        Dest::Before(b) => {
            // Taking an earlier effect out of the same chain first shifts the
            // gap one place down. (Only a copy reaches here on one track.)
            let b = match (from, copy) {
                (PluginSlot::Fx(i), false) if from_track == to_track && i < b => b - 1,
                _ => b,
            };
            PluginSlot::Fx(b.min(dest.fx.len()))
        }
    };
    let id = if copy { ids.processor() } else { p.id };

    let mut cmds: Vec<Command> = Vec::new();
    // Before the insert: on a move the id must be free again, and the lanes
    // and bindings are re-made on the new track below.
    if !copy {
        cmds.push(
            PluginCommand::Remove {
                track: from_track,
                slot: from,
            }
            .into(),
        );
    }
    cmds.extend(install(to_track, slot, id, &p));
    if !copy {
        cmds.extend(lanes_after(doc, from_track, to_track, p.id));
    }
    Ok(cmds)
}

/// Put a copy of `p` in `slot` with identity `id`: the plugin, its patch, its
/// bypass, its oversampling and its side-chain — unless the side-chain is the track it is going
/// to, which a slot cannot listen to.
pub(crate) fn install(
    track: TrackId,
    slot: PluginSlot,
    id: ProcessorId,
    p: &PluginInstance,
) -> Vec<Command> {
    let mut cmds: Vec<Command> = vec![
        PluginCommand::Insert {
            track,
            slot,
            id,
            plugin: p.plugin.clone(),
        }
        .into(),
        PluginCommand::SetPatch {
            track,
            slot,
            patch: Patch {
                params: p.params.clone(),
                state: p.state.clone(),
                sounds: p.sounds.clone(),
            },
        }
        .into(),
    ];
    if p.bypass {
        cmds.push(
            PluginCommand::SetBypass {
                track,
                slot,
                bypass: true,
            }
            .into(),
        );
    }
    if p.oversampling != Default::default() {
        cmds.push(
            PluginCommand::SetOversampling {
                track,
                slot,
                times: p.oversampling.times,
                only_exporting: p.oversampling.only_exporting,
            }
            .into(),
        );
    }
    if let Some(source) = p.sidechain.filter(|s| *s != track) {
        cmds.push(
            PluginCommand::SetSidechain {
                track,
                slot,
                source,
            }
            .into(),
        );
    }
    cmds
}

/// Re-make on `to` every lane and CC binding `from` has for `processor`. The
/// removal on `from` has already dropped them, so their ids are free again.
fn lanes_after(doc: &Document, from: TrackId, to: TrackId, processor: ProcessorId) -> Vec<Command> {
    let names = |t: &AutomationTarget| match t {
        AutomationTarget::PluginParam { processor: p, .. }
        | AutomationTarget::PluginBypass { processor: p } => *p == processor,
        _ => false,
    };
    let mut cmds: Vec<Command> = Vec::new();
    let Some(t) = doc.track(from) else {
        return cmds;
    };
    for lane in t.lanes.iter().filter(|l| names(&l.target)) {
        cmds.extend(lay(lane, to));
    }
    for b in doc
        .cc_bindings
        .iter()
        .filter(|b| b.track == from && names(&b.target))
    {
        cmds.push(
            LearnCommand::SetCcBinding {
                cc: b.cc,
                track: to,
                target: b.target,
                min: b.min,
                max: b.max,
            }
            .into(),
        );
    }
    cmds
}

/// Make `lane`, whole and with the ids it has, on `to`.
pub(crate) fn lay(lane: &AutomationLane, to: TrackId) -> Vec<Command> {
    let mut cmds: Vec<Command> = Vec::new();
    cmds.push(
        AutomationCommand::AddLane {
            track: to,
            lane: lane.id,
            target: lane.target,
            default: lane.default,
            scale: lane.scale,
        }
        .into(),
    );
    cmds.push(
        AutomationCommand::SetLaneMode {
            track: to,
            lane: lane.id,
            mode: lane.mode,
        }
        .into(),
    );
    if lane.bypass {
        cmds.push(
            AutomationCommand::SetLaneBypass {
                track: to,
                lane: lane.id,
                bypass: true,
            }
            .into(),
        );
    }
    if let (Some(first), Some(last)) = (lane.curve.points().first(), lane.curve.points().last()) {
        cmds.push(
            AutomationCommand::Replace {
                track: to,
                lane: lane.id,
                from: first.at,
                to: last.at,
                points: lane.curve.points().to_vec(),
            }
            .into(),
        );
    }
    cmds
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::automation::{AutoMode, Scale};
    use applause_model::ids::LaneId;
    use applause_model::plugin::{BuiltinId, PluginRef};
    use applause_model::track::TrackCommand;
    use applause_model::Interp;
    use applause_time::MusicalTime;

    fn doc() -> Document {
        let mut d = Document::default();
        for (id, kind) in [
            (1, TrackKind::Midi),
            (2, TrackKind::Midi),
            (3, TrackKind::Audio),
        ] {
            d.apply(TrackCommand::Add {
                id: TrackId(id),
                kind,
                name: format!("t{id}"),
            });
        }
        let put = |d: &mut Document, track, slot, id, b| {
            d.apply(PluginCommand::Insert {
                track: TrackId(track),
                slot,
                id: ProcessorId(id),
                plugin: PluginRef::Builtin(b),
            })
        };
        put(&mut d, 1, PluginSlot::Instrument, 1, BuiltinId::PolySynth);
        put(&mut d, 1, PluginSlot::Fx(0), 2, BuiltinId::Delay);
        put(&mut d, 1, PluginSlot::Fx(1), 3, BuiltinId::Reverb);
        put(&mut d, 2, PluginSlot::Fx(0), 4, BuiltinId::Gain);
        d.apply(PluginCommand::SetParam {
            track: TrackId(1),
            slot: PluginSlot::Fx(1),
            param: 0,
            value: 0.25,
        });
        d.apply(AutomationCommand::AddLane {
            track: TrackId(1),
            lane: LaneId(10),
            target: AutomationTarget::PluginParam {
                processor: ProcessorId(3),
                param: 0,
            },
            default: 0.5,
            scale: Some(Scale::new(0.0, 1.0)),
        });
        d.apply(AutomationCommand::SetPoint {
            track: TrackId(1),
            lane: LaneId(10),
            at: MusicalTime(480),
            value: 0.75,
            interp: Interp::Smooth,
            tension: 0.25,
        });
        d.apply(AutomationCommand::SetLaneMode {
            track: TrackId(1),
            lane: LaneId(10),
            mode: AutoMode::Latch,
        });
        d.apply(LearnCommand::SetCcBinding {
            cc: 7,
            track: TrackId(1),
            target: AutomationTarget::PluginParam {
                processor: ProcessorId(3),
                param: 0,
            },
            min: 0.0,
            max: 1.0,
        });
        d
    }

    fn run(d: &mut Document, cmds: Vec<Command>) {
        for c in cmds {
            let evs = d.apply(c.clone());
            assert!(
                !evs.iter().any(applause_model::Event::is_rejection),
                "{c:?} was refused: {evs:?}"
            );
        }
    }

    fn ids_of(d: &Document, t: u64) -> Vec<u64> {
        d.track(TrackId(t))
            .unwrap()
            .fx
            .iter()
            .map(|f| f.id.0)
            .collect()
    }

    #[test]
    fn a_move_to_another_track_takes_the_patch_the_lanes_and_the_bindings() {
        let mut d = doc();
        let before = d.track(TrackId(1)).unwrap().lanes.clone();
        let mut ids = IdAlloc::default();
        ids.observe(&d);
        let cmds = carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Fx(1),
            TrackId(2),
            Dest::Before(0),
            false,
        )
        .unwrap();
        run(&mut d, cmds);

        assert_eq!(ids_of(&d, 1), vec![2]);
        assert_eq!(
            ids_of(&d, 2),
            vec![3, 4],
            "the same processor, first in the chain"
        );
        let moved = &d.track(TrackId(2)).unwrap().fx[0];
        assert_eq!(moved.params, vec![(0, 0.25)]);
        assert!(d.track(TrackId(1)).unwrap().lanes.is_empty());
        assert_eq!(
            d.track(TrackId(2)).unwrap().lanes,
            before,
            "the lane came along whole"
        );
        assert!(d.cc_bindings.iter().all(|b| b.track == TrackId(2)));
        assert_eq!(d.cc_bindings.len(), 1);
    }

    #[test]
    fn a_copy_is_a_new_processor_and_leaves_the_lanes_with_the_original() {
        let mut d = doc();
        let mut ids = IdAlloc::default();
        ids.observe(&d);
        let cmds = carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Fx(1),
            TrackId(3),
            Dest::Before(0),
            true,
        )
        .unwrap();
        run(&mut d, cmds);
        assert_eq!(ids_of(&d, 1), vec![2, 3], "the original stays");
        let copy = &d.track(TrackId(3)).unwrap().fx[0];
        assert!(copy.id.0 > 4, "a copy gets an id of its own");
        assert_eq!(copy.params, vec![(0, 0.25)]);
        assert_eq!(d.track(TrackId(1)).unwrap().lanes.len(), 1);
        assert!(d.track(TrackId(3)).unwrap().lanes.is_empty());
    }

    #[test]
    fn within_one_chain_a_move_is_a_reorder_and_the_gap_counts_from_now() {
        let mut d = doc();
        let mut ids = IdAlloc::default();
        // Delay (0) to the end, past the reverb.
        let cmds = carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Fx(0),
            TrackId(1),
            Dest::Before(2),
            false,
        )
        .unwrap();
        assert!(matches!(
            cmds[..],
            [Command::Plugin(PluginCommand::MoveFx {
                from: 0,
                to: 1,
                ..
            })]
        ));
        run(&mut d, cmds);
        assert_eq!(ids_of(&d, 1), vec![3, 2]);
        // Either side of itself is where it already is.
        for b in [0, 1] {
            let cmds = carry(
                &d,
                &mut ids,
                TrackId(1),
                PluginSlot::Fx(0),
                TrackId(1),
                Dest::Before(b),
                false,
            )
            .unwrap();
            assert!(cmds.is_empty(), "Before({b}) moved it");
        }
        // A copy within the chain lands in the gap.
        ids.observe(&d);
        let cmds = carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Fx(0),
            TrackId(1),
            Dest::Before(2),
            true,
        )
        .unwrap();
        run(&mut d, cmds);
        let t = d.track(TrackId(1)).unwrap();
        assert_eq!(t.fx.len(), 3);
        assert_eq!(t.fx[2].plugin, t.fx[0].plugin);
    }

    #[test]
    fn an_instrument_goes_only_to_a_midi_tracks_instrument_slot() {
        let mut d = doc();
        let mut ids = IdAlloc::default();
        ids.observe(&d);
        assert!(carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Instrument,
            TrackId(3),
            Dest::Instrument,
            false
        )
        .is_err());
        assert!(carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Instrument,
            TrackId(2),
            Dest::Before(0),
            false
        )
        .is_err());
        assert!(carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Fx(0),
            TrackId(2),
            Dest::Instrument,
            false
        )
        .is_err());
        let cmds = carry(
            &d,
            &mut ids,
            TrackId(1),
            PluginSlot::Instrument,
            TrackId(2),
            Dest::Instrument,
            false,
        )
        .unwrap();
        run(&mut d, cmds);
        assert!(d.track(TrackId(1)).unwrap().instrument.is_none());
        assert_eq!(
            d.track(TrackId(2)).unwrap().instrument.as_ref().unwrap().id,
            ProcessorId(1)
        );
    }
}
