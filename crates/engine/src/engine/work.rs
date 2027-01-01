//! What is done for one node in a block.
//!
//! In two parts. [`work`] makes its sound, and can be done for several nodes side by side;
//! [`Engine::hand_on`] adds it to where it goes, and is done for one after another. In which
//! order, and what goes beside what, is up to
//! [`Program::waves`](crate::program::Program::waves).

use super::*;
use crate::crew::Reach;
use crate::lights::Glow;
use crate::fork::ForkCell;
use crate::state::{Bench, NodeCell};

/// What everybody who works on a block can see of it.
pub(super) struct Scene<'a> {
    pub(super) program: &'a Program,
    pub(super) playhead: u64,
    pub(super) playing: bool,
    pub(super) offline: bool,
    pub(super) n: usize,
    pub(super) rate: f32,
    pub(super) max_in: usize,
    pub(super) before: Option<&'a Before>,
    pub(super) lights: Glow<'a>,
    pub(super) nodes: Reach<'a, Option<NodeCell>>,
    pub(super) procs: Reach<'a, Option<ProcCell>>,
    pub(super) forks: Reach<'a, Option<ForkCell>>,
}

/// What there is one of for all the nodes, for those that need it: what comes in and where
/// it is recorded, the loops, what is listened to. They are worked on one after another, by
/// the audio thread.
pub(super) struct Alone<'a> {
    /// The deck of the loops on this node, if it has one.
    pub(super) deck: Option<usize>,
    /// Who listens to it: see [`Probes::on`].
    pub(super) on: std::ops::Range<usize>,
    pub(super) live: &'a [NoteEvent],
    pub(super) places: &'a [i64],
    pub(super) audition: &'a [(NodeId, NoteEvent)],
    /// What is left of the input, which is this block's.
    pub(super) input: &'a [f32],
    pub(super) in_frames: usize,
    pub(super) in_channels: usize,
    pub(super) capture: &'a mut [f32],
    pub(super) listen: [&'a mut [f32]; 2],
    // The sink takes captured samples away, the rings hand takes to the session, and
    // `stats` counts what neither could accept.
    pub(super) sink: &'a mut CaptureSink<TakeId>,
    pub(super) opened: &'a mut Producer<(NodeId, OpenTake)>,
    pub(super) closed: &'a mut Producer<ClosedTake>,
    pub(super) notes: &'a mut Producer<CapturedEvent>,
    pub(super) stats: &'a mut Stats,
    pub(super) captures: &'a mut Vec<Captured>,
    pub(super) capture_tap: Tap,
    pub(super) probes: &'a mut Probes,
    pub(super) heard: &'a Heard,
    pub(super) arrivals: &'a Arrivals,
    pub(super) trimming: bool,
    pub(super) shared: &'a Shared,
    pub(super) preview: &'a preview::Player,
    pub(super) looper: &'a mut Looper,
}

/// Whoever listens to this node at `stage` has what is in it now.
#[inline]
fn tap(alone: &mut Option<&mut Alone<'_>>, stage: Stage, cell: &NodeCell, n: usize) {
    if let Some(a) = alone {
        a.probes.take(&a.on, stage, &cell.l[..n], &cell.r[..n]);
    }
}

/// It is one of those listened to in place of the mix.
fn listen(alone: &mut Option<&mut Alone<'_>>, cell: &NodeCell, n: usize) {
    if let Some(a) = alone {
        let [l, r] = &mut a.listen;
        add(&mut l[..n], &cell.l[..n]);
        add(&mut r[..n], &cell.r[..n]);
    }
}

/// [`work`], and how long it took, if that is `asked` for.
pub(super) fn timed(
    scene: &Scene<'_>,
    bench: &mut Bench,
    alone: Option<&mut Alone<'_>>,
    i: usize,
    asked: bool,
) {
    if !asked {
        return work(scene, bench, alone, i);
    }
    let since = std::time::Instant::now();
    work(scene, bench, alone, i);
    let took = since.elapsed().as_nanos().min(u128::from(u32::MAX / 2)) as u32;
    let mut nodes = scene.nodes;
    if let Some(cell) = nodes[i].as_mut() {
        // What it mostly takes: one block may have been held up.
        cell.cost = cell.cost - cell.cost / 8 + took / 8;
    }
}

/// Work node `i` out up to where it is handed on: what is played and heard on it,
/// through its chain, its fader and its wait, and left in its cell.
///
/// Of other nodes it reads only what it is keyed by, and changes only those an
/// instrument of its own puts sounds out to, and what listens to its notes. All of them
/// are in other waves, before or after this one.
///
/// Without `alone` it is a node for which [`Engine::is_alone`] says no.
pub(super) fn work(scene: &Scene<'_>, bench: &mut Bench, alone: Option<&mut Alone<'_>>, i: usize) {
    let Scene {
        program,
        playhead,
        playing,
        offline,
        n,
        rate,
        max_in,
        before,
        lights,
        mut nodes,
        mut procs,
        mut forks,
    } = *scene;
    let plan = &program.nodes()[i];
    let pan_law = match plan.through {
        true => PanLaw::ZeroDb,
        false => program.master().pan_law,
    };
    let listening = program.listening() && !offline;
    let afl = program.master().solo_mode == SoloMode::Afl;
    let rms_coef = crate::level::rms_coef(rate);
    let Bench {
        src_l,
        src_r,
        outs,
        detector,
        events,
        shaped,
        auto_gain,
        auto_mute,
        auto_pl,
        auto_pr,
        auto_width,
        auto_low,
        auto_high,
        auto_low_at,
        auto_high_at,
        song,
        ..
    } = bench;

    // A hole here is a reconcile fault, already counted. Skip the node
    // rather than inventing a cell — inventing one would mean allocating.
    //
    // The cell is re-acquired at each stage below rather than held: the
    // chain needs to reach *other* nodes (a sidechain source, a send
    // destination), and only one `&mut` into the array can exist at a time.
    // Cheap — a bounds check and a discriminant.
    if nodes[i].is_none() {
        return;
    }

    // Events whose position falls inside this block, rebased to
    // block-relative frames. The cursor only ever moves forward; a locate
    // re-derives it (`seek_cursors`).
    events.clear();
    // Live MIDI reaches whatever is **armed**, and reaches it whether or not
    // the transport is rolling — playing an instrument with the tape stopped
    // is most of what a MIDI keyboard is for. Arming is the routing, which
    // is the same answer the audio side gives: `R` on the track header is
    // what says "this one is listening to the outside world".
    //
    // First in the list, deliberately. Every live event is stamped frame 0
    // and the timeline's are ascending from 0, so putting them in front is
    // what keeps the merged list sorted — a plugin handed events out of
    // order is entitled to do anything at all with them.
    //
    // Never offline: a bounce must render the project, not whatever was
    // touched while it ran. The capture path below states the same rule.
    let mut alone = alone;
    let deck = alone.as_ref().and_then(|a| a.deck);
    let cell = nodes[i].as_mut().expect("checked above");
    if let (Some(a), false) = (alone.as_deref_mut(), offline) {
        if plan.capture.is_some() {
            extend_capped(events, a.live);
            cell.down.hear(events);
        } else {
            // Disarmed with keys down: their ends still come here.
            cell.down.ends(a.live, events);
            if let Some(k) = deck {
                let now = Now {
                    program,
                    playhead,
                    playing,
                };
                a.looper.pass(k, &now, a.live, events);
            }
        }
    }
    // A preview, addressed to this node by name. Two differences from the
    // line above, and both are the point of the feature:
    //
    // * **Arming has nothing to do with it.** The note goes where the
    //   client said, which is the track being *edited* — rarely the one
    //   being recorded, and a preview you can only hear by arming a track
    //   is a preview that changes what the next take contains.
    // * **It is not captured.** The capture path below reads `live` and
    //   never this, so what a pointer clicks stays out of the tape —
    //   drawing a note during a recording must not put a second one in the
    //   take under it.
    //
    // Frame 0 like the live events, so the merged list is still sorted.
    //
    // No `offline` check: in an offline block this scratch is empty,
    // because the rule is stated once where the edges are made
    // ([`Engine::audition_edges`]) rather than twice.
    let audition = alone.as_ref().map_or(&[][..], |a| a.audition);
    for (_, ev) in audition.iter().filter(|(node, _)| *node == plan.id) {
        if events.len() == events.capacity() {
            break;
        }
        events.push(*ev);
    }
    // The loops, before the timeline: where one is heard, the track's own
    // clips are not.
    let mut hush = Hush::default();
    if let (Some(k), Some(a)) = (deck, alone.as_deref_mut()) {
        let cell = nodes[i].as_mut().expect("checked above");
        let hears = plan.capture.as_ref().is_some_and(|c| !c.midi && c.monitor);
        hush = a.looper.run(
            k,
            &Now {
                program,
                playhead,
                playing,
            },
            &looper::Input {
                samples: a.input,
                frames: a.in_frames.min(n),
                channels: a.in_channels,
                live: a.live,
            },
            hears,
            &mut cell.l[..n],
            &mut cell.r[..n],
        );
    }
    if playing {
        let hushed = alone.as_ref().is_some_and(|a| a.preview.silences(plan.id));
        let cell = nodes[i].as_mut().expect("checked above");
        let block_end = playhead + n as u64;
        if std::mem::take(&mut cell.told) {
            // Nothing of what was moved before here has been said since the
            // song came to it.
            let known = cell.programs;
            plan.turned.before(&plan.events, playhead, |ev| {
                let again = |c: u8| known.get(usize::from(c)).copied();
                let same = matches!(ev, NoteEvent::ProgramChange { program, channel, .. }
                    if again(channel) == Some(Some(program)));
                if !same && events.len() < events.capacity() {
                    cell.said_program(&ev);
                    events.push(ev);
                }
            });
        }
        while cell.cursor < plan.events.len() {
            let e = plan.events[cell.cursor];
            if e.at >= block_end {
                break;
            }
            if events.len() == events.capacity() {
                // Bounded: the scratch is pre-allocated, so pushing past
                // capacity would allocate. The rest is played at the start of
                // the next block, and `max_events` is set well above musical
                // density.
                break;
            }
            let frame = e.at.saturating_sub(playhead) as u32;
            let hushed = hushed || hush.covers(frame as usize);
            match e.ev {
                NoteEvent::On { .. }
                | NoteEvent::Mark { .. }
                | NoteEvent::Length { .. }
                | NoteEvent::Slur { .. }
                    if hushed => {}
                // The end of one that was kept back, or ended already.
                NoteEvent::Off { pitch, channel, .. }
                    if hush.covers(frame as usize) && !cell.sounding.has(channel, pitch) => {}
                NoteEvent::Lift { pitch, channel, .. }
                    if hush.covers(frame as usize) && !cell.sounding.has(channel, pitch) => {}
                ev => {
                    cell.sounding.hear(&ev);
                    cell.said_program(&ev);
                    events.push(ev.on_frame(frame));
                }
            }
            cell.cursor += 1;
        }
    }
    if let Some(a) = &alone {
        a.preview.merge(plan.id, events);
    }
    let cell = nodes[i].as_mut().expect("checked above");
    if cell.owed.any() {
        end_notes(events, std::mem::take(&mut cell.owed), 0);
    }
    if deck.is_some() {
        // What the timeline has sounding ends where the loop begins.
        if hush.to > hush.from {
            end_notes(events, std::mem::take(&mut cell.sounding), hush.from as u32);
        }
        if let Some(a) = &alone {
            merge_in_order(events, a.looper.notes());
        }
    }
    // Automation. Each lookup is a binary search over an immutable list,
    // so nothing here has any state to carry or re-seek.
    //
    // A fader, a mute, a pan and a send are read a value a sample, on a
    // grid fixed to the timeline (see `fill`), so they neither step with
    // the block nor depend on how long it is. A parameter is the plugin's
    // to apply and a plugin is handed a block whole, so it is set here,
    // *before* the chain runs; `cap_chunk` ends the block where one has to
    // move again.
    //
    // A lane that holds still for the block — most of them, most of the
    // time — is one value and not a row of them, and is mixed as a fader
    // standing there would be.
    let mut gain_lane = Lane::None;
    let mut mute_lane = false;
    let mut pan_lane = Lane::None;
    let mut width_lane = Lane::None;
    // Whether each shelf has a lane, whose row is then written.
    let mut shelf_lanes = [false; 2];
    let mut corner_lanes = [false; 2];
    let corner_at = |hz: f64| corner(hz as f32, rate);
    // Whether a lane switches any of this node's processors in or out.
    let mut switched = false;
    // The fader chases its target (see `Smoother`), which leaves it
    // `GAIN_LAG` samples behind one that is moving; so the lane is read
    // that far ahead, and a ride lands where it was drawn.
    //
    // What is here now was asked for as long ago as the chain is late, and a lane is
    // about that and not about where the song is by now.
    let late = u64::from(plan.arrival + plan.spent);
    let there = playhead.saturating_sub(late);
    let ahead = if playing { there + GAIN_LAG } else { there };
    // Until the first of the song is here they stand where it begins.
    let rolls = playing && playhead >= late;
    for lane in &plan.automation {
        if lane.points.is_empty() {
            continue;
        }
        match lane.target {
            AutoTarget::Gain => {
                let vca = plan.vca_db;
                let gain = |db: f64| fader(db as f32 + vca);
                gain_lane = match still(&lane.points, ahead, rolls, n, gain) {
                    Some(gain) => Lane::Still(gain, gain),
                    None => {
                        fill(&lane.points, ahead, rolls, &mut auto_gain[..n], gain);
                        Lane::Row
                    }
                };
            }
            AutoTarget::Mute => {
                mute_lane = true;
                fill(&lane.points, ahead, rolls, &mut auto_mute[..n], unmuted);
            }
            AutoTarget::Pan => {
                let sides = |pan: f64| pan_gains(pan as f32, pan_law);
                pan_lane = match still_pair(&lane.points, there, rolls, n, sides) {
                    Some((l, r)) => Lane::Still(l, r),
                    None => {
                        let (l, r) = (&mut auto_pl[..n], &mut auto_pr[..n]);
                        fill_pair(&lane.points, there, rolls, l, r, sides);
                        Lane::Row
                    }
                };
            }
            AutoTarget::LowShelf => {
                shelf_lanes[0] = true;
                fill(&lane.points, there, rolls, &mut auto_low[..n], shelf_gain);
            }
            AutoTarget::LowShelfHz => {
                corner_lanes[0] = true;
                fill(&lane.points, there, rolls, &mut auto_low_at[..n], corner_at);
            }
            AutoTarget::HighShelfHz => {
                corner_lanes[1] = true;
                fill(&lane.points, there, rolls, &mut auto_high_at[..n], corner_at);
            }
            AutoTarget::HighShelf => {
                shelf_lanes[1] = true;
                fill(&lane.points, there, rolls, &mut auto_high[..n], shelf_gain);
            }
            AutoTarget::Width => {
                let width = |w: f64| w as f32;
                width_lane = match still(&lane.points, there, rolls, n, width) {
                    Some(w) => Lane::Still(w, w),
                    None => {
                        fill(&lane.points, there, rolls, &mut auto_width[..n], width);
                        Lane::Row
                    }
                };
            }
            // Read where it is used: there is one buffer for all of a
            // node's sends.
            AutoTarget::Send(_) => {}
            // Read where the chain is run.
            AutoTarget::Bypass(_) => switched = true,
            AutoTarget::Param { proc, param } => {
                let at = match playing {
                    true => program.read_at(playhead),
                    false => playhead,
                };
                let at = at.saturating_sub(program.procs()[proc as usize].moves_late());
                let v = value_at(&lane.points, at).unwrap_or(0.0);
                if let Some(pc) = procs[proc as usize].as_mut() {
                    pc.plugin.set_param(param, v as f32);
                }
            }
        }
    }

    // --- Audio clips.
    //
    // A node monitored as a tape machine is: where it is recording, what
    // was on the track is not heard under what is being played over it,
    // and where the song rolls and it is not, the input is not heard over
    // the track. `taped` is the part of this block it records in, to the
    // sample; `tape` whether it goes by that at all. With `over`, what was
    // on the track is heard all the same.
    let (tape, taped) = match (&plan.capture, offline) {
        (Some(cap), false) if cap.tape && cap.monitor && !cap.midi => {
            let recording = playing && alone.as_ref().is_some_and(|a| a.heard.on()) && !cap.takes.is_empty();
            let within = |at: u64| (at.saturating_sub(playhead).min(n as u64)) as usize;
            match recording {
                true => (true, within(cap.from)..within(cap.until)),
                false => (true, 0..0),
            }
        }
        _ => (false, 0..0),
    };
    if playing && (!plan.spans.is_empty() || before.is_some()) {
        let cell = nodes[i].as_mut().expect("checked above");
        let hidden = match &plan.capture {
            Some(cap) if cap.over => 0..0,
            _ => taped.clone(),
        };
        let under = match (deck, &alone) {
            (Some(_), Some(a)) => &a.looper.clips()[..n],
            _ => &[][..],
        };
        let level = |j: usize| match hidden.contains(&j) {
            true => None,
            false => Some(under.get(j).copied().unwrap_or(1.0)),
        };
        let (l, r) = (&mut cell.l[..n], &mut cell.r[..n]);
        match before {
            None => play_clips(plan, playhead, (l, r), level),
            Some(before) => {
                before.play(plan, (&mut *l, &mut *r), level);
                let rest = |j| Some(level(j)? * (1.0 - before.share(j)));
                play_clips(plan, playhead, (l, r), rest);
            }
        }
    }

    // A take outlives its arming. Disarming a node stops it recording; it
    // does not un-record what it already captured, so the pass still has to
    // be closed and filed rather than left open on a node nobody is looking
    // at any more.
    if plan.capture.is_none() || offline {
        let cell = nodes[i].as_mut().expect("checked above");
        if let (true, Some(a)) = (cell.take.is_some(), alone.as_deref_mut()) {
            end_take(a.sink, a.closed, a.stats, cell);
        }
    }

    // --- What an armed node records. Never offline: a bounce has no device
    // to read, and a take recorded during one would duplicate what is
    // already on the timeline.
    //
    // Two kinds, and the plan says which. A MIDI pass records what was
    // *played*; an audio pass records what was *heard*, and along the way
    // meters and monitors the input it is reading. Neither is a special case
    // of the other, and a MIDI node does none of the audio-input work below
    // — there is no audio input attached to it to do the work to.
    if let (Some(cap), false, Some(a)) = (&plan.capture, offline, alone.as_deref_mut()) {
        let (heard, arrivals, live, places) = (a.heard, a.arrivals, a.live, a.places);
        let (sink, opened, closed) = (&mut *a.sink, &mut *a.opened, &mut *a.closed);
        let (notes, stats, capture) = (&mut *a.notes, &mut *a.stats, &mut *a.capture);
        let (input, in_frames, in_channels) = (a.input, a.in_frames, a.in_channels);
        if cap.midi {
            let cell = nodes[i].as_mut().expect("checked above");
            let pieces = heard.keys.iter();
            for piece in pieces.flat_map(|p| p.punched(cap.from, cap.until)) {
                let shape = (0, heard.is_late(true));
                let had = cell.take.map(|t| t.id);
                steer_take(cell, cap, &piece, shape, sink, opened, closed, stats);
                let follows = cell.played_to.replace(arrivals.moment(piece.from + piece.len))
                    == Some(arrivals.moment(piece.from));
                let Some(open) = cell.take.as_mut() else {
                    cell.played_to = None;
                    continue;
                };
                let fresh = had != Some(open.id);
                if fresh {
                    crate::noted::begun(sink, cell.id, open, rate);
                }
                let mut write = |at, ev, open: &mut OpenTake| {
                    if notes.push(CapturedEvent { take: open.id, at, ev }).is_err() {
                        open.dropped += 1;
                        stats.events_dropped += 1;
                    }
                    crate::noted::played(sink, open, at, ev);
                };
                if fresh {
                    let at = open.start;
                    let within = program.song().map.samples_a_beat(at as i64) * EARLY;
                    for e in arrivals.early(piece.from, within, follows) {
                        let (pitch, velocity, channel) = (e.pitch, e.velocity, e.channel);
                        write(at, NoteEvent::On { frame: 0, pitch, velocity, channel }, open);
                        if let Some(held) = e.held {
                            write(at + held, NoteEvent::Off { frame: 0, pitch, channel }, open);
                        }
                    }
                }
                // The whole block, whether or not anything was played in it:
                // a pass's length is how long it ran, and a clip that ended
                // at its last note would shorten every time a performance
                // finished on a rest.
                open.frames += piece.len as u64;
                let here = piece.from..piece.from + piece.len;
                for (&ev, &place) in live.iter().zip(places.iter()) {
                    let frame = ev.frame() as usize;
                    if !here.contains(&frame) {
                        continue;
                    }
                    let at = piece.playhead + (frame - piece.from) as u64;
                    let at = at.saturating_add_signed(place).max(open.start);
                    write(at, ev, open);
                }
                crate::noted::went_on(sink, open, piece.len as u64, rate);
            }
        } else if plan.print.is_some() || cap.print.is_some() {
            // Printed once every node has been rendered — see
            // [`Engine::print`].
        } else {
            let ins = &cap.inputs[..cap.inputs.len().min(max_in)];
            let ch = in_channels;
            let frames = in_frames.min(n);
            let read = |f: usize, c: u32| -> f32 {
                if (c as usize) < ch {
                    input[f * ch + c as usize]
                } else {
                    0.0 // a plan naming a channel the device doesn't have
                }
            };

            let cell = nodes[i].as_mut().expect("checked above");
            // A channel each for a mono or a stereo input; a wider capture
            // meters its first two, which is all a strip has room for.
            let metered = ins.len().min(2);
            cell.input_level.channels = metered as u8;
            for f in 0..frames {
                for (k, &c) in ins[..metered].iter().enumerate() {
                    cell.input_level.push(k, read(f, c), rms_coef);
                }
            }

            let pieces = heard.audio.iter();
            for piece in pieces.flat_map(|p| p.punched(cap.from, cap.until)) {
                let wide = ins.len() as u32;
                let shape = (wide, heard.is_late(false));
                steer_take(cell, cap, &piece, shape, sink, opened, closed, stats);
                let Some(open) = cell.take.as_mut() else {
                    continue;
                };
                let w = ins.len().max(1);
                let mut k = 0;
                for f in piece.from..piece.from + piece.len {
                    for &c in ins {
                        // Frames the host gave no input for are still written,
                        // as silence: a take shorter than the time it covers
                        // would drift out of sync with the timeline it is about
                        // to be placed on.
                        capture[k] = if f < frames { read(f, c) } else { 0.0 };
                        k += 1;
                    }
                }
                // `push_frames`, not `push_block`: a full ring must truncate on
                // a frame boundary, or every channel after the tear is shifted
                // against every other for the rest of the take.
                let accepted = sink.push_frames(open.id, &capture[..k], w) / w;
                open.frames += accepted as u64;
                let missed = (piece.len - accepted) as u64;
                open.dropped += missed;
                stats.capture_dropped += missed;
            }

            // Input monitoring, into the node's own bus so the performer hears
            // themselves through the chain and the fader. A mono input is
            // centred; a stereo one keeps its sides — which is the whole point
            // of channel-counted sources.
            //
            // As a tape machine: only while the song stands still or this
            // node records. Rolling without recording, the track is heard.
            if cap.monitor && !ins.is_empty() {
                let (cl, cr) = (ins[0], ins.get(1).copied().unwrap_or(ins[0]));
                let span = match (tape, playing) {
                    (true, true) => taped.start.min(frames)..taped.end.min(frames),
                    _ => 0..frames,
                };
                // Each socket's trim, where it is not already in the
                // input itself.
                let (gl, gr) = match a.trimming {
                    true => (a.shared.input_trim(cl as usize), a.shared.input_trim(cr as usize)),
                    false => (1.0, 1.0),
                };
                for f in span {
                    cell.l[f] += read(f, cl) * gl;
                    cell.r[f] += read(f, cr) * gr;
                }
            }
        }
    }

    // Trim and polarity: gain staging on everything that arrived — routed-in
    // signal, clips, monitored input — before a single processor sees it.
    //
    // Note this is the node's *input*, so an instrument is downstream of it:
    // the instrument is first in the chain, and trim belongs to what feeds the chain,
    // which is what a trim knob means on a desk. (1.0 scaled the instrument
    // too; the render corpus asserts the difference as a deviation.)
    if let Some(cell) = nodes[i].as_mut() {
        tap(&mut alone, Stage::Arriving, cell, n);
        if plan.trim != 1.0 {
            louder(&mut cell.l[..n], plan.trim, 1.0);
            louder(&mut cell.r[..n], plan.trim, 1.0);
        }
        tap(&mut alone, Stage::Input, cell, n);
    }

    // A lane that has the bypass is the bypass: read where the block
    // begins, and `cap_chunk` ends the block where it changes.
    let is_out = |pi: usize| {
        let bypass = program.procs()[pi].bypass;
        if !switched {
            return bypass;
        }
        (plan.automation.iter())
            .find(|l| l.target == AutoTarget::Bypass(pi as u32) && !l.points.is_empty())
            .map_or(bypass, |l| {
                let at = match playing {
                    true => program.read_at(playhead),
                    false => playhead,
                };
                let at = at.saturating_sub(program.procs()[pi].moves_late());
                value_at(&l.points, at).unwrap_or(0.0) >= 0.5
            })
    };

    // The effects for notes, which are first in the chain and have nothing
    // to do with the sound: each is handed what the one before it made.
    let (mut shapers, mut shaped_by) = (0, 0u64);
    for pc in plan.chain.iter().map_while(|&pi| procs[pi as usize].as_ref()) {
        if !pc.shapes {
            break;
        }
        shapers += 1;
        shaped_by = (shaped_by ^ pc.id.0)
            .wrapping_mul(0x100_0000_01b3)
            .wrapping_add(1);
    }
    // A note begun through others than are there now has nobody to end it.
    if let Some(cell) = nodes[i].as_mut() {
        if std::mem::replace(&mut cell.shaped_by, shaped_by) != shaped_by {
            cell.tuner.forget();
            for &pi in &plan.chain {
                let played = |pc: &&mut ProcCell| {
                    pc.shapes || pc.plugin.kind() == PluginKind::Instrument
                };
                if let Some(pc) = procs[pi as usize].as_mut().filter(played) {
                    pc.silence();
                    lights.hush(pc.id);
                }
            }
        }
    }
    for &pi in &plan.chain[..shapers] {
        let pi = pi as usize;
        let Some(pc) = procs[pi].as_mut() else {
            break;
        };
        if pc.follows {
            let block = Block {
                program,
                playhead,
                playing,
                offline,
                frames: n,
            };
            pc.plugin.set_song(song.told_exactly(&block));
        }
        shaped.clear();
        pc.plugin.shape(events, shaped, n as u32, is_out(pi));
        std::mem::swap(events, shaped);
    }
    // What the instrument is told of them, where the keys are not in the
    // ordinary tuning. Those who watch the keys still see the ones played.
    let tuned = plan.tuned.as_deref();
    let tuner = nodes[i].as_mut().map(|cell| &mut cell.tuner);
    let played: &[NoteEvent] = match tuner {
        Some(tuner) => match tuner.idle(tuned) {
            true => events,
            false => {
                tuner.tune(tuned, events, shaped);
                shaped
            }
        },
        None => events,
    };
    // Whoever plays along elsewhere has them too.
    for &p in &plan.listeners {
        if let Some(ears) = procs[p as usize].as_mut().and_then(|pc| pc.overheard.as_mut()) {
            ears.hear(played, program.procs()[p as usize].late);
        }
    }

    // Up to which step nothing is run: a split that is switched out has
    // nothing for those in it to work on.
    let mut out_until = 0;
    for (at, step) in plan.steps.iter().enumerate() {
        let out = at < out_until;
        if at == plan.hold.0 as usize {
            let Some(cell) = nodes[i].as_mut() else { return };
            let (l, r) = (&mut cell.l[..n], &mut cell.r[..n]);
            cell.lines.hold.process(plan.hold.1 as usize, l, r);
        }
        let k = match *step {
            Step::Run { k } => k as usize,
            Step::Apart { k, fork, end } => {
                let pi = plan.chain[k as usize] as usize;
                let (Some(cell), Some(pc), Some(fork), false) = (
                    nodes[i].as_mut(),
                    procs[pi].as_mut(),
                    forks[fork as usize].as_mut(),
                    out || is_out(pi),
                ) else {
                    if !out {
                        out_until = end as usize + 1;
                    }
                    continue;
                };
                let mut parts = fork.block(n);
                pc.plugin.take_apart(&cell.l[..n], &cell.r[..n], &mut parts);
                continue;
            }
            Step::Take { k, fork, part } => {
                let Some(cell) = nodes[i].as_mut() else { return };
                if let (Some(fork), false) = (forks[fork as usize].as_mut(), out) {
                    let [l, r] = &mut fork.parts[usize::from(part)];
                    std::mem::swap(&mut cell.l, l);
                    std::mem::swap(&mut cell.r, r);
                }
                tap(&mut alone, Stage::Part(k, part), cell, n);
                continue;
            }
            Step::Leave { fork, part } => {
                let cell = nodes[i].as_mut();
                if let (Some(cell), Some(fork), false) = (cell, forks[fork as usize].as_mut(), out)
                {
                    let [l, r] = &mut fork.parts[usize::from(part)];
                    std::mem::swap(&mut cell.l, l);
                    std::mem::swap(&mut cell.r, r);
                }
                continue;
            }
            Step::Together { k, fork } => {
                let pi = plan.chain[k as usize] as usize;
                let Some(cell) = nodes[i].as_mut() else { return };
                let wait = &program.forks()[fork as usize].wait;
                if let (Some(pc), Some(fork), false) =
                    (procs[pi].as_mut(), forks[fork as usize].as_mut(), out)
                {
                    fork.align(wait, n);
                    let parts = fork.block(n);
                    pc.plugin.put_together(&parts, &mut cell.l[..n], &mut cell.r[..n]);
                }
                tap(&mut alone, Stage::After(k), cell, n);
                continue;
            }
        };
        let pi = plan.chain[k] as usize;
        let pplan = program.procs()[pi];
        if k < shapers {
            // Between one of those and the next, the sound is as it was.
            if let Some(cell) = nodes[i].as_ref() {
                tap(&mut alone, Stage::After(k as u32), cell, n);
            }
            continue;
        }
        if out || is_out(pi) {
            lights.hush(pplan.id);
            if let Some(pc) = procs[pi].as_mut().filter(|pc| pc.sends) {
                pc.plugin.all_notes_off();
            }
            if let Some(ears) = procs[pi].as_mut().and_then(|pc| pc.overheard.as_mut()) {
                ears.forget();
            }
            if let Some(cell) = nodes[i].as_ref() {
                tap(&mut alone, Stage::After(k as u32), cell, n);
            }
            continue;
        }
        // A sidechain source is another node's persistent tap, so it must
        // be read before `procs` is borrowed — and it is a different array
        // from the one holding this processor, so both borrows coexist.
        if let Some(src) = pplan.sidechain {
            let listens = procs[pi].as_ref().is_some_and(|pc| pc.overheard.is_some());
            if let Some(source) = nodes[src as usize].as_ref() {
                let wait = pplan.key_wait as usize;
                match (wait, listens) {
                    (0, true) => detector[..n].copy_from_slice(&source.said[..n]),
                    (0, false) => detector[..n].copy_from_slice(&source.tap[..n]),
                    (_, true) => source.lines.said.heard(wait, [&mut detector[..n]]),
                    (_, false) => {
                        let sides = [&mut src_l[..n], &mut src_r[..n]];
                        source.lines.out.heard(wait, sides);
                        middle(&mut detector[..n], &src_l[..n], &src_r[..n]);
                    }
                }
            } else {
                detector[..n].fill(0.0);
            }
        }
        let Some(cell) = nodes[i].as_mut() else {
            return;
        };
        let Some(pc) = procs[pi].as_mut() else {
            continue; // fault, already counted
        };
        if pplan.sidechain.is_some() {
            pc.plugin.set_sidechain(&detector[..n]);
        }
        if pc.follows {
            let block = Block {
                program,
                playhead,
                playing,
                offline,
                frames: n,
            };
            // An instrument is handed notes, and they are never late.
            let late = match pc.plugin.kind() {
                PluginKind::Instrument => 0,
                _ => pplan.late,
            };
            pc.plugin.set_song(song.told(&block, late));
        }
        if pc.plugin.kind() == PluginKind::Instrument {
            // Instruments *overwrite* their buffers, so they render into
            // scratch and are summed in — otherwise an instrument would
            // wipe whatever is routed into its node.
            src_l[..n].fill(0.0);
            src_r[..n].fill(0.0);
            // A bounce is not a performance to watch.
            if !offline {
                lights.take(pplan.id, events);
            }
            // What is muted outside the machine is not played.
            let shut = pc.sends && !(plan.open && !(mute_lane && auto_mute[0] == 0.0));
            let played = if shut { &[] } else { played };
            if shut {
                pc.plugin.all_notes_off();
            }
            let (l, r) = (&mut src_l[..n], &mut src_r[..n]);
            let gives = plan.gives == Some(pi as u32);
            if gives {
                let those = &mut outs[..plan.outs.len()];
                those.iter_mut().flatten().for_each(|x| x[..n].fill(0.0));
                pc.plugin.process_outs(l, r, played, &mut Outs::new(&plan.outs, those));
            } else {
                pc.plugin.process(l, r, played);
            }
            add(&mut cell.l[..n], &src_l[..n]);
            add(&mut cell.r[..n], &src_r[..n]);
            if gives {
                // Muting the instrument mutes all of it, its fader is its own.
                let to = if plan.open { 1.0 } else { 0.0 };
                let share = &mut detector[..n];
                match cell.open.at_rest(to) {
                    Some(share_now) => share.fill(share_now),
                    None => share.fill_with(|| cell.open.next(to)),
                }
                if mute_lane {
                    share.iter_mut().zip(&auto_mute[..n]).for_each(|(s, m)| *s *= m);
                }
                for &(k, dest) in &plan.feeds {
                    let Some(dest) = nodes[dest as usize].as_mut() else {
                        continue;
                    };
                    let [l, r] = &outs[k as usize];
                    for j in 0..n {
                        dest.l[j] += l[j] * share[j];
                        dest.r[j] += r[j] * share[j];
                    }
                }
            }
        } else {
            let notes: &[NoteEvent] = match &mut pc.overheard {
                None => &[],
                Some(ears) => {
                    let from = pplan.sidechain.map(|src| program.nodes()[src as usize].id);
                    if ears.is_new(from) {
                        pc.plugin.all_notes_off();
                    }
                    ears.next(n)
                }
            };
            pc.plugin.process(&mut cell.l[..n], &mut cell.r[..n], notes);
        }
        pc.ran = true;
        // Borrowed anew: what goes elsewhere went to other nodes.
        let Some(cell) = nodes[i].as_mut() else {
            return;
        };
        tap(&mut alone, Stage::After(k as u32), cell, n);
    }

    let Some(cell) = nodes[i].as_mut() else {
        return;
    };

    // The chain ends here for whoever takes it away to come back as a
    // recording: the shelves are the strip's, and will be there still.
    if let (Some(a), true) = (alone.as_deref_mut(), offline) {
        if a.capture_tap == Tap::PreFader {
            capture_into(a.captures, plan.id, &cell.l[..n], &cell.r[..n]);
        }
    }

    // The shelves: the last of the chain, before anything is sent from it.
    // Whether either does anything is up to the gains alone.
    let mut flat = true;
    for (k, row) in [&mut *auto_low, &mut *auto_high].into_iter().enumerate() {
        let (gain, to) = (&mut cell.shelf_gains[k], plan.shelves[k]);
        // Never passed over while there is a lane: what one block leaves in
        // the filter is there for the next, however the song is cut into
        // them.
        flat &= glide(gain, to, shelf_lanes[k], &mut row[..n]) && to == 1.0;
    }
    for (k, row) in [&mut *auto_low_at, &mut *auto_high_at].into_iter().enumerate() {
        let at = &mut cell.shelf_corners[k];
        let to = corner(plan.shelves_hz[k], rate);
        if flat && !corner_lanes[k] {
            // Nothing to hear it move by.
            at.snap(to);
        } else {
            glide(at, to, corner_lanes[k], &mut row[..n]);
        }
    }
    match flat {
        true => cell.shelves.clear(),
        false => {
            let (l, r) = (&mut cell.l[..n], &mut cell.r[..n]);
            let low = (&auto_low[..n], &auto_low_at[..n]);
            let high = (&auto_high[..n], &auto_high_at[..n]);
            cell.shelves.process(l, r, low, high);
        }
    }

    // What a vocoder on another track is told: the voice as it is, so that
    // it can be muted and not be heard besides.
    if !plan.listeners.is_empty() {
        middle(&mut cell.said[..n], &cell.l[..n], &cell.r[..n]);
    }
    cell.lines.said.feed(plan.lines.said, [&cell.said[..n]]);

    // Pre-fader sends tap here: post-FX, before the fader, so the send
    // level is independent of the channel fader. Gated on `audible`, which
    // is why that flag exists separately from a zero gain — a muted track
    // must not keep feeding the cue mix.
    let pre = plan.audible && plan.sends.iter().any(|s| s.pre);
    if !pre {
        cell.lines.pre.clear();
    }
    if pre {
        let (l, r) = (&mut cell.pre_l[..n], &mut cell.pre_r[..n]);
        l.copy_from_slice(&cell.l[..n]);
        r.copy_from_slice(&cell.r[..n]);
        if mute_lane {
            // An automated mute shuts what the button shuts.
            for j in 0..n {
                l[j] *= auto_mute[j];
                r[j] *= auto_mute[j];
            }
        }
        cell.lines.pre.feed(plan.lines.pre, [&*l, &*r]);
    }

    // PFL taps here: post-FX, pre-fader, so what you hear is the channel's
    // raw level regardless of where its fader sits. Summed straight into
    // the listen bus — a bus is a sum, and a sum doesn't need its addends
    // kept.
    if listening && !afl && plan.listen {
        listen(&mut alone, cell, n);
    }

    // Fader, pan, meter. The gain ramps per sample toward the plan's
    // target — which already has mute, solo and the VCA chain folded into
    // it by the compiler — so a program swap that changes any of those is
    // a glide rather than a step.
    let Some(cell) = nodes[i].as_mut() else {
        return;
    };
    // How wide, before the pan says where. A lane is followed as it is
    // drawn, as a pan's is; the control glides, since a hand moves it.
    let sides = (&mut cell.l[..n], &mut cell.r[..n]);
    match width_lane {
        Lane::Row => {
            widen(sides, |j| auto_width[j]);
            cell.width.snap(auto_width[n - 1]);
        }
        Lane::Still(w, _) => {
            if w != 1.0 {
                widen(sides, |_| w);
            }
            cell.width.snap(w);
        }
        Lane::None => match cell.width.at_rest(plan.width) {
            Some(1.0) => {}
            Some(w) => widen(sides, |_| w),
            None => widen(sides, |_| cell.width.next(plan.width)),
        },
    }
    let (pl, pr) = pan_gains(plan.pan, pan_law);
    let target = if plan.audible {
        fader(plan.gain_db + plan.vca_db)
    } else {
        0.0
    };
    // What stands still for the block: the fader's own target, or a lane
    // holding one value; and the same for the pan.
    let target = match (gain_lane, plan.audible) {
        (Lane::Still(gain, _), true) => gain,
        _ => target,
    };
    let (pl, pr) = match pan_lane {
        Lane::Still(l, r) => (l, r),
        _ => (pl, pr),
    };
    if !(gain_lane == Lane::Row || mute_lane || pan_lane == Lane::Row) {
        let (l, r) = (&mut cell.l[..n], &mut cell.r[..n]);
        if let Some(g) = cell.gain.at_rest(target) {
            // Which it nearly always is.
            louder(l, g, pl);
            louder(r, g, pr);
        } else {
            for j in 0..n {
                let g = cell.gain.next(target);
                l[j] = l[j] * g * pl;
                r[j] = r[j] * g * pr;
            }
        }
    } else {
        // The same ramp, chasing a target that is the lane's own value at
        // each sample: so a ride is followed to the sample, and a program
        // swap in the middle of one still glides.
        //
        // Whatever is not moving is written into its row once, so the
        // loop over the samples asks nothing: it is run unoptimised too,
        // where a question a sample is most of what a lane costs.
        let (aim, left, right) = (&mut auto_gain[..n], &mut auto_pl[..n], &mut auto_pr[..n]);
        if !plan.audible {
            spread(aim, 0.0);
        } else {
            if gain_lane != Lane::Row {
                spread(aim, target);
            }
            if mute_lane {
                let mut j = 0;
                while j < n {
                    aim[j] *= auto_mute[j];
                    j += 1;
                }
            }
        }
        if pan_lane != Lane::Row {
            spread(left, pl);
            spread(right, pr);
        }
        for j in 0..n {
            let g = cell.gain.next(aim[j]);
            cell.l[j] = cell.l[j] * g * left[j];
            cell.r[j] = cell.r[j] * g * right[j];
        }
    }
    cell.level.push_block(&cell.l[..n], &cell.r[..n], rms_coef);

    // AFL taps here: after the fader, **before** the compensating delay.
    // Tapped after it, a soloed track routed through a higher-latency
    // sibling would arrive at the monitor shifted by that sibling's
    // compensation, which has nothing to do with the track you asked to
    // hear. Before the alignment the channel keeps its own timing, which is
    // what "listen to this channel" means.
    if listening && afl && plan.listen {
        listen(&mut alone, cell, n);
    }

    // Snapshot post-fader mono for anything keyed off this node. Kept
    // across the next block's bus clear, so render order doesn't decide
    // whether a sidechain works.
    middle(&mut cell.tap[..n], &cell.l[..n], &cell.r[..n]);

    cell.lines.out.feed(plan.lines.out, [&cell.l[..n], &cell.r[..n]]);

    // PDC: delay this branch so it arrives with its higher-latency
    // siblings. After the tap and the pre-fader sends.
    cell.align
        .process(plan.delay as usize, &mut cell.l[..n], &mut cell.r[..n]);
}

impl Engine {
    /// Put what node `i` has come to where it goes: its sends, and its route. One node
    /// after another and always in the same order, since a sum is rounded as it is made.
    pub(super) fn hand_on(&mut self, program: &Program, i: usize, n: usize) {
        let plan = &program.nodes()[i];
        let (playhead, playing) = (self.playhead, self.playing);
        let Cells { nodes, procs, .. } = &mut self.cells;
        let Scratch {
            send_l,
            send_r,
            master_l,
            master_r,
            reference_l,
            reference_r,
            pairs,
            ..
        } = &mut self.scratch;
        let Bench {
            src_l,
            src_r,
            auto_send,
            ..
        } = &mut self.helpers.benches[0];
        let (probes, captures) = (&mut self.probes, &mut self.captures);
        let on = probes.on(i);

        // What its plugins moved *by themselves* while they ran, on its way to the
        // session: see [`ParamEdit`]. For every plugin rather than only the ones with
        // an editor open, because the engine has no idea which those are.
        for &pi in &plan.chain {
            let Some(pc) = procs[pi as usize].as_mut().filter(|pc| pc.ran) else {
                continue;
            };
            pc.ran = false;
            let proc = pc.id;
            let (edits, stats) = (&mut self.param_edits, &mut self.stats);
            pc.plugin.take_param_edits(&mut |param, value| {
                if edits.push(ParamEdit { proc, param, value }).is_err() {
                    stats.param_edits_dropped += 1;
                }
            });
        }

        if plan.audible && plan.sends.iter().any(|s| s.pre) {
            if let Some(cell) = nodes[i].as_ref() {
                send_l[..n].copy_from_slice(&cell.pre_l[..n]);
                send_r[..n].copy_from_slice(&cell.pre_r[..n]);
            }
            for (k, s) in plan.sends.iter().enumerate().filter(|(_, s)| s.pre) {
                let at = Stage::Send(k as u32);
                let level = send_level(plan, k, playhead, playing, &mut auto_send[..n]);
                let gain = if level { auto_send[0] } else { s.gain };
                if let (Some(cell), true) = (nodes[i].as_ref(), plan.lines.pre) {
                    let sides = [&mut send_l[..n], &mut send_r[..n]];
                    cell.lines.pre.heard(s.wait as usize, sides);
                }
                probes.take_at(&on, at, &send_l[..n], &send_r[..n], gain);
                if let Some(dest) = nodes[s.dest as usize].as_mut() {
                    if level {
                        for j in 0..n {
                            dest.l[j] += send_l[j] * auto_send[j];
                            dest.r[j] += send_r[j] * auto_send[j];
                        }
                    } else {
                        add_by(&mut dest.l[..n], &send_l[..n], s.gain);
                        add_by(&mut dest.r[..n], &send_r[..n], s.gain);
                    }
                }
            }
        }

        let Some(cell) = nodes[i].as_ref() else {
            return;
        };
        send_l[..n].copy_from_slice(&cell.l[..n]);
        send_r[..n].copy_from_slice(&cell.r[..n]);
        if self.offline && self.capture_tap == Tap::PostFader {
            capture_into(captures, plan.id, &send_l[..n], &send_r[..n]);
        }
        probes.take(&on, Stage::Output, &send_l[..n], &send_r[..n]);

        // `cell`'s borrow ends here, which is what lets the destinations be
        // borrowed below.
        if plan.audible {
            for (k, s) in plan.sends.iter().enumerate().filter(|(_, s)| !s.pre) {
                let at = Stage::Send(k as u32);
                let level = send_level(plan, k, playhead, playing, &mut auto_send[..n]);
                let gain = if level { auto_send[0] } else { s.gain };
                // Where it goes is as late as where the node goes, or it waits by itself.
                let (from_l, from_r) = match (nodes[i].as_ref(), plan.lines.out) {
                    (Some(cell), true) => {
                        let sides = [&mut src_l[..n], &mut src_r[..n]];
                        cell.lines.out.heard(s.wait as usize, sides);
                        (&*src_l, &*src_r)
                    }
                    _ => (&*send_l, &*send_r),
                };
                probes.take_at(&on, at, &from_l[..n], &from_r[..n], gain);
                if let Some(dest) = nodes[s.dest as usize].as_mut() {
                    if level {
                        for j in 0..n {
                            dest.l[j] += from_l[j] * auto_send[j];
                            dest.r[j] += from_r[j] * auto_send[j];
                        }
                    } else {
                        add_by(&mut dest.l[..n], &from_l[..n], s.gain);
                        add_by(&mut dest.r[..n], &from_r[..n], s.gain);
                    }
                }
            }
        }
        match plan.route {
            Route::None => {}
            Route::Reference => {
                add(&mut reference_l[..n], &send_l[..n]);
                add(&mut reference_r[..n], &send_r[..n]);
            }
            Route::Outputs { pair, .. } => {
                let [l, r] = &mut pairs[usize::from(pair) - 1];
                add(&mut l[..n], &send_l[..n]);
                add(&mut r[..n], &send_r[..n]);
            }
            Route::Master => {
                add(&mut master_l[..n], &send_l[..n]);
                add(&mut master_r[..n], &send_r[..n]);
            }
            Route::Node(d) => {
                if let Some(dest) = nodes[d as usize].as_mut() {
                    add(&mut dest.l[..n], &send_l[..n]);
                    add(&mut dest.r[..n], &send_r[..n]);
                }
            }
        }
    }
}
