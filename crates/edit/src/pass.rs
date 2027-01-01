//! **Live automation** — Touch, Latch and Write, as one pure state machine.
//!
//! Arming a lane and moving its control while the transport rolls records a
//! *pass*: a run of samples written over that stretch of the lane when the
//! gesture ends. [`Recorder`] owns the passes in flight and decides when each one
//! begins, samples and finishes. It holds no session, no clock and no engine,
//! so the four semantics that are genuinely subtle — touch ends on release,
//! latch runs to the transport stop, write starts itself at play, a loop wrap
//! splits the take — are unit tests rather than something to try by hand with a
//! fader.
//!
//! # What feeds it
//!
//! Not the mouse. [`crate::Driver`] watches the **command stream**: a
//! `SetGain` on a track with an armed gain lane *is* a touch, wherever it came
//! from, so a fader, a palette prompt and a future plugin editor all record
//! without any of them knowing this module exists. [`touched_by`] is that
//! mapping and it is the whole of the coupling.
//!
//! # And what "released" means
//!
//! A pass is released when a tick arrives with no touch since the last one. A
//! held control emits a value every frame — egui reports a drag as dragged
//! whether or not the pointer moved — so "nothing this frame" is exactly "let
//! go", one frame late. A MIDI knob has no release, so [`crate::learn`] holds
//! its gestures open for a while past the last message.
//!
//! # Positions are ticks
//!
//! A pass is sampled at the transport's playhead, and the playhead is musical
//! time, so position comparisons are exact.

use std::collections::HashMap;

use applause_model::automation::{AutoMode, AutomationLane, AutomationTarget, Scale};
use applause_model::curve::{Breakpoint, Interp};
use applause_model::document::{Command, Document};
use applause_model::fit::Sight;
use applause_model::ids::{LaneId, TrackId};
use applause_model::movers::MoverCommand;
use applause_model::plugin::{PluginCommand, PluginSlot};
use applause_model::routing::RoutingCommand;
use applause_model::track::TrackCommand;
use applause_time::MusicalTime;

use crate::ops::shapes;

/// How large a recorded pass is taken to be drawn while it is made into a curve
/// ([`applause_model::fit`]): large enough that what is let go of is finer than a
/// fader can be held, a third of a decibel near the top of one, and small enough
/// that the steps a pointer moves one in are not kept.
const SIGHT: Sight = Sight {
    beat: 48.0,
    height: 400.0,
};

/// A lane that is armed, with the two numbers the recorder cannot work out for
/// itself.
///
/// `resting` is what the target reads *now* — where a Write pass starts before
/// anything is touched. `scale` is the lane's own, if it has one, and only ever
/// used for how far one value is from another.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Armed {
    pub track: TrackId,
    pub lane: LaneId,
    pub target: AutomationTarget,
    pub mode: AutoMode,
    pub scale: Option<Scale>,
    pub resting: f64,
}

/// A finished pass, ready to become one
/// [`AutomationCommand::WritePass`](applause_model::automation::AutomationCommand::WritePass).
///
/// `end` can be later than the last point: a Touch pass let go of glides back
/// to what the lane held, and the stretch it is given to do so in is part of
/// what the pass writes over (see [`Recorder::glide`]).
#[derive(Clone, PartialEq, Debug)]
pub struct Finished {
    pub track: TrackId,
    pub lane: LaneId,
    pub start: MusicalTime,
    pub end: MusicalTime,
    pub points: Vec<Breakpoint>,
    /// What the control read before the pass began: what a lane that had
    /// nothing on it is taken to have read either side of it.
    pub rest: f64,
}

/// One pass in flight.
#[derive(Clone, Debug)]
struct Pass {
    target: AutomationTarget,
    mode: AutoMode,
    scale: Option<Scale>,
    /// `(position, value)`, one per tick while active.
    samples: Vec<(MusicalTime, f64)>,
    /// The value each tick records: the last one touched, or a Write pass's
    /// resting value until something touches it.
    value: f64,
    /// A touch arrived since the last tick. The release detector.
    fresh: bool,
    /// Where the last sample went, for the loop-wrap detector.
    last: Option<MusicalTime>,
    /// What the control read before anything moved it.
    rest: f64,
}

impl Pass {
    fn new(a: &Armed, value: f64) -> Self {
        Self {
            target: a.target,
            // A switch has no "held": it is pressed, and stays. So a touch on
            // one runs on to the stop, as Latch does, or a press of mute
            // would write a pass one frame long.
            mode: match (a.mode, a.target.is_stepped()) {
                (AutoMode::Touch, true) => AutoMode::Latch,
                (mode, _) => mode,
            },
            scale: a.scale,
            samples: Vec::new(),
            value,
            fresh: true,
            last: None,
            rest: a.resting,
        }
    }

    /// Whether the lane is still armed as this pass was begun.
    fn still(&self, a: &Armed) -> bool {
        let mode = match (a.mode, a.target.is_stepped()) {
            (AutoMode::Touch, true) => AutoMode::Latch,
            (mode, _) => mode,
        };
        mode == self.mode && a.target == self.target
    }

    /// Make a curve of the take and hand back a pass worth committing, or `None`
    /// for one that recorded nothing — a single frame, or a stationary playhead.
    ///
    /// `glide` is how far past its last sample the pass reaches: room for the
    /// lane to come back to what it held.
    fn finish(self, track: TrackId, lane: LaneId, glide: MusicalTime) -> Option<Finished> {
        // One test, not two. "Fewer than two samples" is a special case of
        // "the take covers no time", which is the condition that actually
        // matters: `WritePass` reconciles the lane over `[start, end]`, and an
        // empty span would delete what is there and put nothing back.
        let ((start, first), (end, last)) = (*self.samples.first()?, *self.samples.last()?);
        if end <= start {
            return None;
        }
        let switch = self.target.is_stepped();
        let points = match switch {
            // A switch is kept as its changes: a curve through two states would
            // make a ramp of a step.
            true => {
                let mut kept = shapes::steps(&self.samples);
                if kept.last().is_some_and(|k| k.at < end) {
                    kept.push(Breakpoint::new(end, last, Interp::Hold));
                }
                kept
            }
            false => {
                let drawn = AutomationLane {
                    scale: self.scale,
                    ..AutomationLane::new(lane, self.target, self.rest)
                };
                let line = steadied(&self.samples).map(|(at, v)| (at, drawn.travel(v)));
                let line: Vec<_> = line.collect();
                let mut points = shapes::freehand(&line, SIGHT, &drawn);
                // It begins and ends on what was played, where the lane goes on
                // from it.
                if let Some(p) = points.first_mut() {
                    p.value = first;
                }
                if let Some(p) = points.last_mut() {
                    p.value = last;
                }
                points
            }
        };
        Some(Finished {
            track,
            lane,
            start,
            end: match switch {
                true => end,
                false => end + MusicalTime(glide.0.max(0)),
            },
            points,
            rest: self.rest,
        })
    }
}

/// A ride without the flicker of a control that is between two of its steps:
/// each sample is the middle one of the few about it, which leaves a jump a jump.
fn steadied(ride: &[(MusicalTime, f64)]) -> impl Iterator<Item = (MusicalTime, f64)> + '_ {
    const ABOUT: usize = 3;
    ride.iter().enumerate().map(|(i, (at, _))| {
        // As many on the one side as on the other, so the ends stay.
        let reach = ABOUT.min(i).min(ride.len() - 1 - i);
        let mut few: Vec<f64> = ride[i - reach..=i + reach].iter().map(|s| s.1).collect();
        few.sort_by(f64::total_cmp);
        (*at, few[reach])
    })
}

/// The passes in flight, and the transitions that begin and end them.
#[derive(Default)]
pub struct Recorder {
    passes: HashMap<(TrackId, LaneId), Pass>,
    /// Whether the transport was rolling at the last [`tick`](Self::tick).
    /// A touch while stopped is not a pass — it is somebody setting a value.
    playing: bool,
    /// How long a pass that has ended takes to come back to what the lane
    /// held, in ticks at the tempo where it ended: the pass is given that
    /// much more lane to write over, and its last value runs in a line to
    /// what is there at the end of it. Nothing, and the lane steps back the
    /// moment the hand comes off, which on a fader is a jump in level.
    ///
    /// Set by whoever drives the recorder, which knows the tempo. A fader let
    /// go of glides, and so does a pass the transport stopped under; a pass
    /// ended by the loop coming round does not, since what lies past the
    /// loop's end was never played, and a switch has nothing to glide
    /// through.
    pub glide: MusicalTime,
}

impl Recorder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a pass is recording this lane — what makes a lane's chip go hot.
    pub fn is_recording(&self, track: TrackId, lane: LaneId) -> bool {
        self.passes.contains_key(&(track, lane))
    }

    /// What each pass in flight has taken down so far, as `(position,
    /// value)` in the order it was played: for drawing a ride while it is
    /// being made. Not thinned yet, and not the lane's until the pass ends.
    pub fn takes(&self) -> Vec<(LaneId, &[(MusicalTime, f64)])> {
        self.passes
            .iter()
            .map(|((_, lane), pass)| (*lane, pass.samples.as_slice()))
            .collect()
    }

    /// The lanes being written, so the session can stop driving them and let
    /// the hand that is moving the control win.
    pub fn writing(&self) -> Vec<LaneId> {
        self.passes.keys().map(|(_, lane)| *lane).collect()
    }

    /// A control moved. Starts a Touch or Latch pass on the first move of an
    /// armed lane, and updates the value of any pass already running.
    ///
    /// Write is absent from that list on purpose: a Write pass begins at
    /// play-start, so that the part of the take *before* you touched anything
    /// still overwrites what was there. Beginning it on the first touch instead
    /// would silently be Latch.
    pub fn touch(&mut self, armed: &[Armed], track: TrackId, target: AutomationTarget, value: f64) {
        if !self.playing {
            return;
        }
        let Some(a) = armed
            .iter()
            .find(|a| a.track == track && a.target == target)
        else {
            return;
        };
        match self.passes.get_mut(&(track, a.lane)) {
            Some(p) => {
                p.value = value;
                p.fresh = true;
            }
            None if matches!(a.mode, AutoMode::Touch | AutoMode::Latch) => {
                self.passes.insert((track, a.lane), Pass::new(a, value));
            }
            None => {}
        }
    }

    /// Advance one frame at the transport's position.
    ///
    /// Finishes whatever ended, starts whatever begins, then samples the rest.
    /// The order is the semantics, and each step says which rule it is.
    pub fn tick(&mut self, at: MusicalTime, playing: bool, armed: &[Armed]) -> Vec<Finished> {
        self.playing = playing;
        let mut done = Vec::new();

        // Stopped: every pass ends, whatever mode it is in. This is Latch's and
        // Write's ending, and it is also the answer to "what happens if the
        // window closes mid-take".
        if !playing {
            for (key, pass) in self.passes.drain() {
                done.extend(pass.finish(key.0, key.1, self.glide));
            }
            return done;
        }

        // The lane stopped being armed the way this pass was recorded — the
        // mode was cycled, the lane was deleted, the track went away.
        let ended: Vec<_> = self
            .passes
            .iter()
            .filter(|(key, p)| {
                !armed
                    .iter()
                    .any(|a| (a.track, a.lane) == **key && p.still(a))
            })
            .map(|(k, _)| *k)
            .collect();
        // Touch, released: no value arrived since the last tick.
        let released: Vec<_> = self
            .passes
            .iter()
            .filter(|(_, p)| p.mode == AutoMode::Touch && !p.fresh)
            .map(|(k, _)| *k)
            .collect();
        for key in ended {
            if let Some(pass) = self.passes.remove(&key) {
                done.extend(pass.finish(key.0, key.1, self.glide));
            }
        }
        for key in released {
            if let Some(pass) = self.passes.remove(&key) {
                done.extend(pass.finish(key.0, key.1, self.glide));
            }
        }

        // Write begins itself, at whatever the target rests at.
        for a in armed.iter().filter(|a| a.mode == AutoMode::Write) {
            self.passes
                .entry((a.track, a.lane))
                .or_insert_with(|| Pass::new(a, a.resting));
        }

        // A loop wrap — the playhead is behind where this pass last sampled —
        // ends the take and starts another at the new position. Without this a
        // pass around a loop would hand `WritePass` a span running backwards.
        let wrapped: Vec<_> = self
            .passes
            .iter()
            .filter(|(_, p)| p.last.is_some_and(|last| at < last))
            .map(|(k, _)| *k)
            .collect();
        for key in wrapped {
            let old = self.passes.remove(&key).expect("just listed");
            let mut next = old.clone();
            next.samples.clear();
            next.last = None;
            self.passes.insert(key, next);
            done.extend(old.finish(key.0, key.1, MusicalTime::ZERO));
        }

        for p in self.passes.values_mut() {
            p.samples.push((at, p.value));
            p.last = Some(at);
            p.fresh = false;
        }
        done
    }
}

/// Every armed lane in the document, with what its target currently reads.
///
/// O(tracks × lanes) and called once a frame, which is the same order as
/// drawing the mixer. The early exit is what makes the ordinary case — nothing
/// armed, which is every session that is not being automated right now — a scan
/// of the track list and nothing else.
pub fn armed(doc: &Document) -> Vec<Armed> {
    let mut out = Vec::new();
    for t in doc.strips() {
        for l in t.lanes.iter().filter(|l| l.mode.is_armed()) {
            // What the control reads now; a wheel has no control to read,
            // and rests where its lane says.
            let resting = t.rest(l);
            out.push(Armed {
                track: t.id,
                lane: l.id,
                target: l.target,
                mode: l.mode,
                // A pass on a cutoff is judged by 20 Hz–20 kHz. Against the
                // target's neutral 0..1 a thousandth of a hertz would count, and
                // every control change of the take would be a point.
                scale: l.scale,
                resting,
            });
        }
    }
    out
}

/// The automatable move a command makes, if it makes one.
///
/// The one place that knows a `SetGain` is a gain lane's touch. A command with
/// no automation target — adding a clip, renaming a track — is `None`, which is
/// almost all of them.
pub fn touched_by(doc: &Document, cmd: &Command) -> Option<(TrackId, AutomationTarget, f64)> {
    match cmd {
        Command::Track(TrackCommand::SetGain { id, db }) => {
            Some((*id, AutomationTarget::TrackGain, *db as f64))
        }
        Command::Mover(MoverCommand::SetValue { id, value }) => {
            Some((TrackId::MASTER, AutomationTarget::Mover { mover: *id }, *value))
        }
        Command::Track(TrackCommand::SetPan { id, pan }) => {
            Some((*id, AutomationTarget::TrackPan, *pan as f64))
        }
        Command::Track(TrackCommand::SetWidth { id, width }) => {
            Some((*id, AutomationTarget::TrackWidth, *width as f64))
        }
        Command::Track(TrackCommand::SetShelf { id, shelf, db }) => {
            Some((*id, AutomationTarget::TrackShelf { shelf: *shelf }, *db as f64))
        }
        Command::Track(TrackCommand::SetShelfFrequency { id, shelf, hz }) => Some((
            *id,
            AutomationTarget::ShelfFrequency { shelf: *shelf },
            *hz as f64,
        )),
        Command::Track(TrackCommand::SetMute { id, mute }) => {
            Some((*id, AutomationTarget::TrackMute, f64::from(u8::from(*mute))))
        }
        // The desk's own words for the same three things of the master's.
        Command::Routing(RoutingCommand::SetMasterGain { db }) => {
            Some((TrackId::MASTER, AutomationTarget::TrackGain, *db as f64))
        }
        Command::Routing(RoutingCommand::SetMasterPan { pan }) => {
            Some((TrackId::MASTER, AutomationTarget::TrackPan, *pan as f64))
        }
        Command::Routing(RoutingCommand::SetMasterMute { mute }) => Some((
            TrackId::MASTER,
            AutomationTarget::TrackMute,
            f64::from(u8::from(*mute)),
        )),
        Command::Routing(RoutingCommand::SetSendLevel { id, dest, level_db }) => Some((
            *id,
            AutomationTarget::SendLevel { dest: *dest },
            *level_db as f64,
        )),
        Command::Plugin(PluginCommand::SetParam {
            track,
            slot,
            param,
            value,
        }) => {
            // A lane names the *processor*, a command names the slot. The
            // document is the only thing that can turn one into the other, and
            // it is exactly why lanes name processors: reordering the chain
            // must not re-point a lane.
            let t = doc.track(*track)?;
            let processor = match slot {
                PluginSlot::Instrument => t.instrument.as_ref()?.id,
                PluginSlot::Fx(i) => t.fx.get(*i)?.id,
            };
            Some((
                *track,
                AutomationTarget::PluginParam {
                    processor,
                    param: *param,
                },
                *value,
            ))
        }
        Command::Plugin(PluginCommand::SetBypass {
            track,
            slot,
            bypass,
        }) => {
            let t = doc.track(*track)?;
            let processor = match slot {
                PluginSlot::Instrument => t.instrument.as_ref()?.id,
                PluginSlot::Fx(i) => t.fx.get(*i)?.id,
            };
            Some((
                *track,
                AutomationTarget::PluginBypass { processor },
                f64::from(u8::from(*bypass)),
            ))
        }
        _ => None,
    }
}

/// The command that puts an automatable target at `value` — the inverse of
/// [`touched_by`].
///
/// Beside it deliberately, because the two have to agree: a control surface that
/// moved a fader by some *other* command would move it without the recorder
/// recognising the move as a touch, and an armed lane would sit there recording
/// nothing while the fader visibly travelled. Written by MIDI learn
/// ([`crate::learn`]); anything else driving a target by name wants it too.
///
/// `None` for the three MIDI targets. A CC lane, the pitch wheel and aftertouch
/// are *streams into an instrument* rather than controls with a position — there
/// is no "the mod wheel is at 40" in a document to set, only a curve that emits
/// one — so there is no command to make. A binding onto one is refused where it
/// is made rather than silently doing nothing here.
pub fn move_to(
    doc: &Document,
    track: TrackId,
    target: AutomationTarget,
    value: f64,
) -> Option<Command> {
    Some(match target {
        AutomationTarget::Mover { mover } => {
            doc.mover(mover)?;
            MoverCommand::SetValue { id: mover, value }.into()
        }
        AutomationTarget::TrackGain => TrackCommand::SetGain {
            id: track,
            db: value as f32,
        }
        .into(),
        AutomationTarget::TrackPan => TrackCommand::SetPan {
            id: track,
            pan: value as f32,
        }
        .into(),
        AutomationTarget::TrackWidth => TrackCommand::SetWidth {
            id: track,
            width: value as f32,
        }
        .into(),
        AutomationTarget::TrackShelf { shelf } => TrackCommand::SetShelf {
            id: track,
            shelf,
            db: value as f32,
        }
        .into(),
        AutomationTarget::ShelfFrequency { shelf } => TrackCommand::SetShelfFrequency {
            id: track,
            shelf,
            hz: value as f32,
        }
        .into(),
        AutomationTarget::TrackMute => TrackCommand::SetMute {
            id: track,
            mute: value >= 0.5,
        }
        .into(),
        AutomationTarget::SendLevel { dest } => {
            doc.track(track)?.sends.iter().find(|s| s.dest == dest)?;
            RoutingCommand::SetSendLevel {
                id: track,
                dest,
                level_db: value as f32,
            }
            .into()
        }
        AutomationTarget::PluginParam { processor, param } => {
            // A lane names the processor and a command names the slot — the
            // crossing `touched_by` makes in the other direction, and the reason
            // both live here.
            let t = doc.track(track)?;
            let slot = match t.instrument.as_ref().filter(|p| p.id == processor) {
                Some(_) => PluginSlot::Instrument,
                None => PluginSlot::Fx(t.fx.iter().position(|p| p.id == processor)?),
            };
            PluginCommand::SetParam {
                track,
                slot,
                param,
                value,
            }
            .into()
        }
        AutomationTarget::PluginBypass { processor } => {
            let t = doc.track(track)?;
            let slot = match t.instrument.as_ref().filter(|p| p.id == processor) {
                Some(_) => PluginSlot::Instrument,
                None => PluginSlot::Fx(t.fx.iter().position(|p| p.id == processor)?),
            };
            PluginCommand::SetBypass {
                track,
                slot,
                bypass: value >= 0.5,
            }
            .into()
        }
        AutomationTarget::MidiCc { .. }
        | AutomationTarget::PitchBend
        | AutomationTarget::Aftertouch
        | AutomationTarget::OnChannel { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::PPQN;

    const GAIN: AutomationTarget = AutomationTarget::TrackGain;
    const T: TrackId = TrackId(1);
    const L: LaneId = LaneId(2);

    fn beat(n: i64) -> MusicalTime {
        MusicalTime(n * PPQN)
    }

    fn armed_lane(mode: AutoMode) -> Armed {
        Armed {
            track: T,
            lane: L,
            target: GAIN,
            mode,
            scale: None,
            resting: 0.0,
        }
    }

    /// Roll the transport so touches count. A recorder that has never ticked
    /// does not know the transport is moving, which is deliberate: a fader
    /// moved while stopped is somebody setting a value.
    fn rolling(mode: AutoMode) -> (Recorder, Vec<Armed>) {
        let mut r = Recorder::new();
        let a = vec![armed_lane(mode)];
        assert!(r.tick(beat(0), true, &a).is_empty());
        (r, a)
    }

    #[test]
    fn a_touch_pass_ends_one_frame_after_the_control_is_let_go() {
        // The whole of "released", and the reason it is a frame late: a held
        // control emits a value every frame, so the first frame without one is
        // the release. Asserted rather than described because the alternative
        // reading — "ends when the value stops *changing*" — would cut every
        // pass short the moment somebody held a fader still.
        let (mut r, a) = rolling(AutoMode::Touch);
        for i in 1..=4 {
            r.touch(&a, T, GAIN, -6.0);
            assert!(
                r.tick(beat(i), true, &a).is_empty(),
                "still held at beat {i}"
            );
        }
        assert!(r.is_recording(T, L));

        // Held still, not moved: still a touch, still recording.
        r.touch(&a, T, GAIN, -6.0);
        assert!(
            r.tick(beat(5), true, &a).is_empty(),
            "a fader held still is still held"
        );

        // Let go: the first frame with no value behind it is the release.
        let done = r.tick(beat(6), true, &a);
        assert_eq!(done.len(), 1, "the release went unnoticed");
        assert!(!r.is_recording(T, L));
        assert_eq!(
            (done[0].start, done[0].end),
            (beat(1), beat(5)),
            "the take spans what was held"
        );
    }

    #[test]
    fn latch_keeps_recording_after_the_control_is_let_go() {
        let (mut r, a) = rolling(AutoMode::Latch);
        r.touch(&a, T, GAIN, -6.0);
        r.tick(beat(1), true, &a);
        for i in 2..=5 {
            assert!(
                r.tick(beat(i), true, &a).is_empty(),
                "latch ignores the release"
            );
        }
        assert!(r.is_recording(T, L));

        let done = r.tick(beat(6), false, &a);
        assert_eq!(done.len(), 1, "the transport stop is latch's ending");
        assert!(
            done[0].points.iter().all(|p| p.value == -6.0),
            "and it held the last value"
        );
    }

    #[test]
    fn a_write_pass_starts_itself_at_the_value_the_target_rests_at() {
        // The difference between Write and Latch, and the reason `touch` will
        // not start one: a Write take must overwrite from where the transport
        // started, not from where the hand arrived.
        let mut a = vec![armed_lane(AutoMode::Write)];
        a[0].resting = -9.0;
        let mut r = Recorder::new();
        r.tick(beat(0), true, &a);
        assert!(r.is_recording(T, L), "playing is enough");
        r.tick(beat(1), true, &a);
        r.touch(&a, T, GAIN, -3.0);
        r.tick(beat(2), true, &a);

        let done = r.tick(beat(3), false, &a);
        assert_eq!(done.len(), 1);
        assert_eq!(
            done[0].points.first().unwrap().value,
            -9.0,
            "began at the resting value"
        );
        assert_eq!(
            done[0].points.last().unwrap().value,
            -3.0,
            "and ended where the hand left it"
        );
    }

    #[test]
    fn a_pass_that_wraps_round_a_loop_becomes_two() {
        // `WritePass` reconciles the lane over `[start, end]`. A take that
        // wrapped would hand it a span running backwards, which is not a span.
        let (mut r, a) = rolling(AutoMode::Latch);
        r.touch(&a, T, GAIN, -6.0);
        for i in 1..=3 {
            r.tick(beat(i), true, &a);
        }
        let done = r.tick(beat(0), true, &a);
        assert_eq!(done.len(), 1, "the take before the wrap is finished");
        assert_eq!((done[0].start, done[0].end), (beat(1), beat(3)));
        assert!(r.is_recording(T, L), "and another one started at the wrap");

        r.tick(beat(1), true, &a);
        let done = r.tick(beat(2), false, &a);
        assert_eq!(done.len(), 1);
        assert_eq!((done[0].start, done[0].end), (beat(0), beat(1)));
    }

    #[test]
    fn un_arming_a_lane_finishes_what_it_was_recording() {
        let (mut r, a) = rolling(AutoMode::Latch);
        r.touch(&a, T, GAIN, -6.0);
        r.tick(beat(1), true, &a);
        r.tick(beat(2), true, &a);

        let done = r.tick(beat(3), true, &[]);
        assert_eq!(done.len(), 1, "the lane stopped being armed mid-take");
        assert!(!r.is_recording(T, L));
        assert!(r.writing().is_empty());
    }

    #[test]
    fn a_take_with_nowhere_to_go_is_dropped_rather_than_written() {
        // One frame, or a paused transport: there is no span to reconcile, and
        // writing an empty clip over whatever was there would be a data loss
        // triggered by brushing a fader.
        let (mut r, a) = rolling(AutoMode::Touch);
        r.touch(&a, T, GAIN, -6.0);
        r.tick(beat(1), true, &a);
        assert!(
            r.tick(beat(2), true, &a).is_empty(),
            "one sample is not a pass"
        );

        let (mut r, a) = rolling(AutoMode::Latch);
        r.touch(&a, T, GAIN, -6.0);
        for _ in 0..8 {
            r.tick(beat(4), true, &a); // stationary playhead
        }
        assert!(
            r.tick(beat(4), false, &a).is_empty(),
            "eight samples at one tick is not a pass"
        );
    }

    #[test]
    fn nothing_is_recorded_while_the_transport_is_stopped() {
        let mut r = Recorder::new();
        let a = vec![armed_lane(AutoMode::Touch)];
        r.touch(&a, T, GAIN, -6.0);
        assert!(
            !r.is_recording(T, L),
            "a fader moved while stopped is just a fader"
        );
        assert!(r.tick(beat(1), false, &a).is_empty());
        assert!(
            !r.is_recording(T, L),
            "and Write does not self-start either"
        );
    }

    #[test]
    fn a_read_lane_records_nothing_however_hard_it_is_moved() {
        let (mut r, a) = rolling(AutoMode::Read);
        for i in 1..=8 {
            r.touch(&a, T, GAIN, -6.0);
            assert!(r.tick(beat(i), true, &a).is_empty());
        }
        assert!(!r.is_recording(T, L), "Read is the mode that plays back");
    }

    #[test]
    fn a_straight_move_thins_down_to_its_corners() {
        let (mut r, a) = rolling(AutoMode::Latch);
        for i in 1..=40 {
            // A perfect ramp, sampled every 1/8 note.
            r.touch(&a, T, GAIN, -60.0 + i as f64);
            r.tick(MusicalTime(i * PPQN / 2), true, &a);
        }
        let done = r.tick(MusicalTime(41 * PPQN / 2), false, &a);
        assert_eq!(done.len(), 1);
        assert!(
            done[0].points.len() <= 4,
            "a straight move kept {} points",
            done[0].points.len()
        );
    }

    #[test]
    fn only_the_commands_that_move_something_automatable_are_touches() {
        use applause_model::clip::ClipCommand;
        use applause_model::track::TrackKind;

        let mut doc = Document::default();
        doc.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "t".into(),
        });

        let gain = Command::from(TrackCommand::SetGain { id: T, db: -3.0 });
        assert_eq!(
            touched_by(&doc, &gain),
            Some((T, AutomationTarget::TrackGain, -3.0))
        );
        let pan = Command::from(TrackCommand::SetPan { id: T, pan: 0.5 });
        assert_eq!(
            touched_by(&doc, &pan),
            Some((T, AutomationTarget::TrackPan, 0.5))
        );

        let rename = Command::from(TrackCommand::Rename {
            id: T,
            name: "x".into(),
        });
        assert_eq!(touched_by(&doc, &rename), None);
        let clip = Command::from(ClipCommand::AddMidi {
            track: T,
            clip: applause_model::ids::ClipId(1),
            start: MusicalTime::ZERO,
            len: beat(4),
        });
        assert_eq!(touched_by(&doc, &clip), None);
    }

    #[test]
    fn a_plugin_parameter_is_touched_by_processor_and_not_by_slot() {
        // The reason a lane names a `ProcessorId`: reordering the chain must
        // not re-point automation. So the mapping from a command's slot to a
        // lane's processor happens here, against the document, every time.
        use applause_model::ids::ProcessorId;
        use applause_model::plugin::{BuiltinId, PluginRef};
        use applause_model::track::TrackKind;

        let mut doc = Document::default();
        doc.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Audio,
            name: "t".into(),
        });
        for (i, id) in [1u64, 2].into_iter().enumerate() {
            doc.apply(PluginCommand::Insert {
                track: T,
                slot: PluginSlot::Fx(i),
                id: ProcessorId(id),
                plugin: PluginRef::Builtin(BuiltinId::Delay),
            });
        }

        let set = Command::from(PluginCommand::SetParam {
            track: T,
            slot: PluginSlot::Fx(1),
            param: 4,
            value: 0.25,
        });
        assert_eq!(
            touched_by(&doc, &set),
            Some((
                T,
                AutomationTarget::PluginParam {
                    processor: ProcessorId(2),
                    param: 4
                },
                0.25
            )),
        );

        // A slot nothing fills is not a touch, rather than a touch of whatever
        // used to be there.
        let missing = Command::from(PluginCommand::SetParam {
            track: T,
            slot: PluginSlot::Fx(9),
            param: 0,
            value: 0.5,
        });
        assert_eq!(touched_by(&doc, &missing), None);
    }

    #[test]
    fn the_armed_list_reports_what_the_target_reads_now() {
        use applause_model::automation::AutomationCommand;
        use applause_model::track::TrackKind;

        let mut doc = Document::default();
        doc.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Audio,
            name: "t".into(),
        });
        doc.apply(TrackCommand::SetGain { id: T, db: -12.0 });
        assert!(armed(&doc).is_empty(), "a track with no lanes is not armed");

        doc.apply(AutomationCommand::AddLane {
            track: T,
            lane: L,
            target: GAIN,
            default: 0.0,
            scale: None,
        });
        assert!(
            armed(&doc).is_empty(),
            "and a lane in Read is not armed either"
        );

        doc.apply(AutomationCommand::SetLaneMode {
            track: T,
            lane: L,
            mode: AutoMode::Write,
        });
        let a = armed(&doc);
        assert_eq!(a.len(), 1);
        assert_eq!(
            a[0].resting, -12.0,
            "a Write pass starts where the fader is, not at the default"
        );
    }

    #[test]
    fn a_parameter_pass_is_thinned_against_the_parameters_own_range() {
        // How far one value is from another is told by the parameter's own span.
        // Against the target's neutral 0..1 a thousandth of a hertz would count,
        // and a cutoff sweep would be a breakpoint per control change, for the
        // length of the take.
        use applause_model::automation::{AutomationCommand, Scale};
        use applause_model::ids::ProcessorId;
        use applause_model::track::TrackKind;

        let target = AutomationTarget::PluginParam {
            processor: ProcessorId(1),
            param: 0,
        };
        let mut doc = Document::default();
        doc.apply(TrackCommand::Add {
            id: T,
            kind: TrackKind::Midi,
            name: "t".into(),
        });
        doc.apply(AutomationCommand::AddLane {
            track: T,
            lane: L,
            target,
            default: 1_000.0,
            scale: Some(Scale::new(20.0, 20_000.0).logarithmic()),
        });
        doc.apply(AutomationCommand::SetLaneMode {
            track: T,
            lane: L,
            mode: AutoMode::Write,
        });

        let a = armed(&doc);
        assert_eq!(a.len(), 1);
        assert_eq!(
            a[0].scale.map(|s| (s.min, s.max)),
            Some((20.0, 20_000.0)),
            "the lane's span, not the target's 0..1"
        );

        // And it really does thin: a hand wobbling by a hertz around 1 kHz is a
        // couple of points, not forty.
        let mut r = Recorder::new();
        let armed = vec![Armed {
            mode: AutoMode::Latch,
            ..a[0]
        }];
        assert!(r.tick(beat(0), true, &armed).is_empty());
        for i in 1..=40 {
            r.touch(&armed, T, target, 1_000.0 + (i % 2) as f64);
            r.tick(MusicalTime(i * PPQN / 2), true, &armed);
        }
        let done = r.tick(MusicalTime(41 * PPQN / 2), false, &armed);
        assert_eq!(done.len(), 1);
        assert!(
            done[0].points.len() <= 4,
            "a still hand kept {} points",
            done[0].points.len()
        );
    }

    #[test]
    fn a_ride_is_kept_as_a_few_bends_and_sounds_as_it_was_played() {
        // A swell and back over eight beats at sixty frames a second, a fader
        // that moves by thirds of a decibel and a hand that is not still.
        let played = |k: i64| {
            let u = k as f64 / 240.0;
            let shake = (k * k * 7919 % 101) as f64 / 101.0 - 0.5;
            let db = -18.0 + 15.0 * (std::f64::consts::PI * u).sin() + shake * 0.5;
            (db * 3.0).round() / 3.0
        };
        let at = |k: i64| MusicalTime(k * 8 * PPQN / 240);
        let (mut r, a) = rolling(AutoMode::Latch);
        for k in 1..240 {
            r.touch(&a, T, GAIN, played(k));
            r.tick(at(k), true, &a);
        }
        let done = r.tick(at(240), false, &a).remove(0);
        assert!((3..=5).contains(&done.points.len()), "{:?}", done.points);
        let mut curve = applause_model::curve::BreakpointCurve::new(0.0);
        for p in &done.points {
            curve.put(*p);
        }
        for k in 1..240 {
            let off = curve.value_at(at(k)) - played(k);
            assert!(off.abs() < 1.2, "{off} dB at {k}: {:?}", done.points);
        }
        assert_eq!(
            done.points[0].value,
            played(1),
            "it begins on what was played"
        );
    }
}
