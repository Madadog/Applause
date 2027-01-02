//! Processors carried between slots: dragged from one strip's box to another
//! strip's, or to another place in the same chain. A strip is a track or the
//! master channel, and it makes no difference which.
//!
//! A **move** keeps the processor's identity. Its automation lanes and MIDI
//! bindings go with it to the new track, because they name the processor and
//! not the slot, and a lane left behind would drive nothing. A **copy** is a
//! new processor with the same plugin, parameters, state, bypass and
//! side-chain, as `plugin.duplicate` makes. Its lanes stay with the original.
//! A split takes what is in its parts along, and so does a copy of one.
//!
//! The patch is the document's, so a caller whose plugins keep state the
//! document has not seen (a plugin's own window) folds it in first —
//! `Session::capture_state`.

use applause_model::automation::{AutomationCommand, AutomationLane, AutomationTarget};
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, ProcessorId, TrackId};
use applause_model::learn::LearnCommand;
use applause_model::plugin::{Patch, PluginCommand, PluginInstance, PluginSlot};
use applause_model::split::{fits_a_part, Within};
use applause_model::track::{Track, TrackKind};

/// Where a processor is going: the instrument slot, or a gap in the effects
/// chain — `Before(i)` lands it where effect `i` is in the chain as it is *now*,
/// in the same part of a split if that is in one, so `Before(len)` is the end of
/// the strip. `In` is a part of a split, with so many of those there before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dest {
    Instrument,
    Before(usize),
    In(Within, usize),
}

impl Dest {
    /// Right after the effect at `at` and whatever is inside it.
    pub fn after(track: &Track, at: usize) -> Dest {
        match track.fx.get(at).and_then(|p| p.within) {
            Some(w) => Dest::In(w, nth(track, at) + 1),
            None => Dest::Before(track.whole_of(at).end),
        }
    }

    /// Which chain that is, and how many of its effects come before.
    fn row(self, track: &Track) -> Option<(Option<Within>, usize)> {
        Some(match self {
            Dest::Instrument => return None,
            Dest::In(w, n) => (Some(w), n),
            Dest::Before(b) => match track.fx.get(b) {
                Some(p) => (p.within, nth(track, b)),
                None => (None, track.row_of(None).count()),
            },
        })
    }
}

/// How many effects of its own chain come before the one at `at`.
fn nth(track: &Track, at: usize) -> usize {
    let within = track.fx.get(at).and_then(|p| p.within);
    track.row_of(within).take_while(|i| *i < at).count()
}

/// Whether a processor in `from` can be put at `to` on `onto` at all: an
/// instrument only in a MIDI track's instrument slot, an effect only in a
/// chain. The drop target's highlight and [`carry`] both ask this.
pub fn fits(from: PluginSlot, onto: TrackKind, to: Dest) -> bool {
    match (from, to) {
        (PluginSlot::Instrument, Dest::Instrument) => onto == TrackKind::Midi,
        (PluginSlot::Fx(_), Dest::Before(_) | Dest::In(..)) => true,
        _ => false,
    }
}

/// Whether moving it there would change nothing: back where it came from, or
/// into itself.
pub fn stays(doc: &Document, from_track: TrackId, from: PluginSlot, to_track: TrackId, to: Dest) -> bool {
    let Some(track) = doc.track(from_track).filter(|_| from_track == to_track) else {
        return false;
    };
    match (from, to.row(track)) {
        (PluginSlot::Instrument, None) => true,
        (PluginSlot::Fx(i), Some((within, n))) => {
            let inside = within.is_some_and(|w| track.fx[track.whole_of(i)].iter().any(|p| p.id == w.split));
            let own = nth(track, i);
            let home = track.fx.get(i).is_some_and(|p| p.within == within);
            inside || (home && (n == own || n == own + 1))
        }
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
    if !copy && stays(doc, from_track, from, to_track, to) {
        return Ok(Vec::new());
    }

    if let (PluginSlot::Fx(i), Some((within, n))) = (from, to.row(dest)) {
        if within.is_some() && !fits_a_part(&p.plugin) {
            return Err("an effect for notes works before the sound is made, not on a part of it".into());
        }
        let whole = source.whole_of(i);
        let plain = |t: &Track| t.fx.iter().all(|p| p.within.is_none());
        let alone = whole.len() == 1 && matches!(to, Dest::Before(_));
        if !copy && from_track == to_track && !plain(source) {
            let own = nth(source, i);
            let to = n - usize::from(p.within == within && n > own);
            let track = from_track;
            return Ok(vec![PluginCommand::PlaceFx { track, from: i, within, to }.into()]);
        }
        if (copy || from_track != to_track) && !alone {
            let mut cmds: Vec<Command> = Vec::new();
            let there = &source.fx[whole];
            if !copy {
                cmds.push(PluginCommand::Remove { track: from_track, slot: from }.into());
            }
            cmds.extend(install_whole(to_track, dest.fx.len(), there, |id| match copy {
                true => ids.processor(),
                false => id,
            }));
            cmds.push(
                PluginCommand::PlaceFx { track: to_track, from: dest.fx.len(), within, to: n }.into(),
            );
            if !copy {
                let lanes = there.iter().flat_map(|p| lanes_after(doc, from_track, to_track, p.id));
                cmds.extend(lanes);
            }
            return Ok(cmds);
        }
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
        Dest::In(..) => return Err("an effect goes in the effects chain".into()),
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

/// Put the effects `there` at the end of the strip, where there are `len`: one
/// and everything inside it, each with the id `id` gives for its own.
fn install_whole(
    track: TrackId,
    len: usize,
    there: &[PluginInstance],
    mut id: impl FnMut(ProcessorId) -> ProcessorId,
) -> Vec<Command> {
    let now: Vec<ProcessorId> = there.iter().map(|p| id(p.id)).collect();
    let mut cmds: Vec<Command> = Vec::new();
    for (k, (p, id)) in there.iter().zip(&now).enumerate() {
        cmds.extend(install(track, PluginSlot::Fx(len + k), *id, p));
    }
    // In the order they are kept in, each goes to the end of its part and so
    // stays where it is in the list.
    for (k, p) in there.iter().enumerate().skip(1) {
        let Some(w) = p.within else { continue };
        let up = there.iter().position(|q| q.id == w.split);
        let within = up.map(|n| Within { split: now[n], ..w });
        let to = there[..k].iter().filter(|q| q.within == p.within).count();
        cmds.push(PluginCommand::PlaceFx { track, from: len + k, within, to }.into());
    }
    cmds
}

/// Put the effects `chain` in slot `at` and the ones after it, each part of a split
/// with what was in it. In `within`, they go after the `nth` effect there. What was
/// in the slot itself goes, if something was. Left out are the effects for notes
/// where there are no notes.
pub fn put_chain(
    doc: &Document,
    ids: &mut IdAlloc,
    track: TrackId,
    at: usize,
    row: Option<(Option<Within>, usize)>,
    chain: &[PluginInstance],
) -> Vec<Command> {
    let Some(t) = doc.track(track) else { return Vec::new() };
    let old = t.fx.get(at);
    let (within, mut to) = match (row, old) {
        (Some(row), _) => row,
        (None, Some(p)) => (p.within, nth(t, at)),
        (None, None) => (None, t.row_of(None).count()),
    };
    let notes = t.kind == TrackKind::Midi && within.is_none();
    let fits: Vec<&PluginInstance> = chain.iter().filter(|p| notes || !p.plugin.shapes_notes()).collect();
    if fits.is_empty() {
        return Vec::new();
    }
    let mut cmds: Vec<Command> = Vec::new();
    let mut from = t.fx.len();
    if old.is_some() {
        from -= t.whole_of(at).len();
        cmds.push(PluginCommand::Remove { track, slot: PluginSlot::Fx(at) }.into());
    }
    // One on the strip and all that is in it at a time.
    let mut i = 0;
    while i < fits.len() {
        let end = (i + 1..fits.len()).find(|k| fits[*k].within.is_none()).unwrap_or(fits.len());
        let mut whole: Vec<PluginInstance> = fits[i..end].iter().map(|p| (*p).clone()).collect();
        whole[0].within = None;
        cmds.extend(install_whole(track, from, &whole, |_| ids.processor()));
        cmds.push(PluginCommand::PlaceFx { track, from, within, to }.into());
        (from, to, i) = (from + whole.len(), to + 1, end);
    }
    cmds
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

    #[test]
    fn a_chain_goes_where_it_is_asked_for_and_keeps_its_parts() {
        let all = [BuiltinId::Eq, BuiltinId::Shaper(applause_model::plugin::ShaperId::Arpeggiator), BuiltinId::Split, BuiltinId::Delay, BuiltinId::Gain];
        let mut chain: Vec<PluginInstance> = (1..)
            .zip(all)
            .map(|(n, b)| PluginInstance::new(ProcessorId(n), PluginRef::Builtin(b)))
            .collect();
        chain[3].within = Some(Within { split: ProcessorId(3), part: 1 });
        let what = |d: &Document| -> Vec<PluginRef> {
            d.track(TrackId(2)).unwrap().fx.iter().map(|p| p.plugin.clone()).collect()
        };
        let [eq, arp, split, delay, gain] = all.map(PluginRef::Builtin);

        // In place of the split and all in it.
        let (mut d, mut ids) = split_doc();
        let last = what(&d)[4].clone();
        let cmds = put_chain(&d, &mut ids, TrackId(2), 0, None, &chain);
        run(&mut d, cmds);
        let want = [eq.clone(), arp, split.clone(), delay.clone(), gain.clone(), last];
        assert_eq!(what(&d), want);
        let fx = &d.track(TrackId(2)).unwrap().fx;
        assert_eq!(fx[3].within, Some(Within { split: fx[2].id, part: 1 }));

        // On a part, where no notes are: after the one that is there.
        let (mut d, mut ids) = split_doc();
        let low = Some(Within { split: ProcessorId(20), part: 0 });
        let cmds = put_chain(&d, &mut ids, TrackId(2), 5, Some((low, 1)), &chain);
        run(&mut d, cmds);
        let want = [split.clone(), delay.clone(), eq, split, delay, gain];
        assert_eq!(what(&d)[..6], want);
        let fx = &d.track(TrackId(2)).unwrap().fx;
        assert_eq!([2, 3, 5].map(|i| fx[i].within), [low; 3]);
        assert_eq!(fx[4].within, Some(Within { split: fx[3].id, part: 1 }));

        // At the end of a strip with an instrument, notes and all.
        let n = d.track(TrackId(1)).unwrap().fx.len();
        let cmds = put_chain(&d, &mut ids, TrackId(1), n, None, &chain);
        run(&mut d, cmds);
        assert_eq!(d.track(TrackId(1)).unwrap().fx.len(), n + 5);
    }

    /// Track 2: 20 split [ low: 21 | high: 22 split [ mid: 23 ] ], 4
    fn split_doc() -> (Document, IdAlloc) {
        let mut d = doc();
        for (at, id, b) in [
            (0, 20, BuiltinId::Split),
            (2, 21, BuiltinId::Delay),
            (3, 22, BuiltinId::Split),
            (4, 23, BuiltinId::Gain),
        ] {
            let (track, id) = (TrackId(2), ProcessorId(id));
            let plugin = PluginRef::Builtin(b);
            d.apply(PluginCommand::Insert { track, slot: PluginSlot::Fx(at), id, plugin });
        }
        for (id, split, part) in [(21, 20, 0), (22, 20, 1), (23, 22, 0)] {
            let from = ids_of(&d, 2).iter().position(|p| *p == id).unwrap();
            let within = Some(Within { split: ProcessorId(split), part });
            d.apply(PluginCommand::PlaceFx { track: TrackId(2), from, within, to: 0 });
        }
        assert_eq!(ids_of(&d, 2), [20, 21, 22, 23, 4]);
        let mut ids = IdAlloc::default();
        ids.observe(&d);
        (d, ids)
    }

    fn in_part(split: u64, part: u8, n: usize) -> Dest {
        Dest::In(Within { split: ProcessorId(split), part }, n)
    }

    /// Which places in the list each is inside of.
    fn ups(d: &Document, t: u64) -> Vec<Option<(usize, u8)>> {
        let fx = &d.track(TrackId(t)).unwrap().fx;
        let at = |id| fx.iter().position(|p| p.id == id).unwrap();
        fx.iter().map(|p| p.within.map(|w| (at(w.split), w.part))).collect()
    }

    const UPS: [Option<(usize, u8)>; 4] = [None, Some((0, 0)), Some((0, 1)), Some((2, 0))];

    #[test]
    fn effects_go_in_and_out_of_a_split() {
        let (mut d, mut ids) = split_doc();
        let mut go = |d: &mut Document, from: usize, to, copy| {
            let from = PluginSlot::Fx(from);
            let cmds = carry(d, &mut ids, TrackId(2), from, TrackId(2), to, copy).unwrap();
            let n = cmds.len();
            run(d, cmds);
            n
        };
        assert_eq!(go(&mut d, 4, in_part(20, 0, 1), false), 1);
        assert_eq!(ids_of(&d, 2), [20, 21, 4, 22, 23]);
        // Either side of itself, and a split in itself, is no move.
        for to in [in_part(20, 0, 1), in_part(20, 0, 2), Dest::Before(2)] {
            assert_eq!(go(&mut d, 2, to, false), 0);
        }
        assert_eq!(go(&mut d, 0, in_part(22, 1, 0), false), 0);
        assert_eq!(go(&mut d, 2, Dest::Before(0), false), 1);
        assert_eq!(ids_of(&d, 2), [4, 20, 21, 22, 23]);
        assert_eq!(go(&mut d, 0, Dest::Before(9), false), 1);
        assert_eq!(ids_of(&d, 2), [20, 21, 22, 23, 4]);
        // The part a copy lands in is the one it was let go over.
        go(&mut d, 4, in_part(20, 1, 1), true);
        assert_eq!(ups(&d, 2)[4], Some((0, 1)));
        assert_eq!(d.track(TrackId(2)).unwrap().fx.len(), 6);
    }

    #[test]
    fn a_split_takes_what_is_in_it_to_another_track() {
        let (mut d, mut ids) = split_doc();
        d.apply(AutomationCommand::AddLane {
            track: TrackId(2),
            lane: LaneId(30),
            target: AutomationTarget::PluginParam { processor: ProcessorId(23), param: 0 },
            default: 0.5,
            scale: Some(Scale::new(0.0, 1.0)),
        });
        let from = PluginSlot::Fx(0);
        let to = Dest::Before(1);
        let cmds = carry(&d, &mut ids, TrackId(2), from, TrackId(1), to, true).unwrap();
        let mut copied = d.clone();
        run(&mut copied, cmds);
        assert_eq!(copied.track(TrackId(2)), d.track(TrackId(2)));
        let there = ids_of(&copied, 1);
        assert_eq!((there[0], there[5], there.len()), (2, 3, 6));
        assert!(there[1..5].iter().all(|id| *id > 23));
        assert_eq!(ups(&copied, 1)[2..5], [Some((1, 0)), Some((1, 1)), Some((3, 0))]);

        let cmds = carry(&d, &mut ids, TrackId(2), from, TrackId(1), to, false).unwrap();
        run(&mut d, cmds);
        assert_eq!((ids_of(&d, 1), ids_of(&d, 2)), (vec![2, 20, 21, 22, 23, 3], vec![4]));
        let lanes = &d.track(TrackId(1)).unwrap().lanes;
        assert!(lanes.iter().any(|l| l.id == LaneId(30)));
    }

    #[test]
    fn a_split_in_a_split_is_copied_beside_itself() {
        let (mut d, mut ids) = split_doc();
        let t = d.track(TrackId(2)).unwrap();
        let (one, all) = (Dest::after(t, 2), Dest::after(t, 0));
        assert_eq!((one, all), (in_part(20, 1, 1), Dest::Before(4)));
        let slot = PluginSlot::Fx;
        let cmds = carry(&d, &mut ids, TrackId(2), slot(2), TrackId(2), one, true).unwrap();
        run(&mut d, cmds);
        assert_eq!(ups(&d, 2)[..4], UPS);
        assert_eq!(ups(&d, 2)[4..], [Some((0, 1)), Some((4, 0)), None]);
        // One for notes is not a part's.
        let id = ids.processor();
        let plugin = PluginRef::Builtin(BuiltinId::Shaper(applause_model::plugin::ShaperId::Chord));
        d.apply(PluginCommand::Insert { track: TrackId(2), slot: slot(0), id, plugin });
        let to = in_part(20, 0, 0);
        assert!(carry(&d, &mut ids, TrackId(2), slot(0), TrackId(2), to, false).is_err());
    }
}
