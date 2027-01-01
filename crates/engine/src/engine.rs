//! The engine itself: the thing the audio callback calls.
//!
//! Its whole job per block is to read an immutable [`Program`], mutate a
//! [`Cells`] state, and write samples. It does not decide anything — no
//! sorting, no compiling, no allocating, no graph analysis. All of that
//! happened in [`ProgramBuilder`](crate::ProgramBuilder), on another thread,
//! before the program was published.
//!
//! # Delivery: a ring, not an `arc-swap`
//!
//! For a *shared immutable* value `arc-swap` would be exactly right. But a
//! program update is not only a value — it also **transfers ownership** of the
//! cells it needs, and a hosted plugin instance is `!Clone` and `!Sync`. `Arc`
//! publishes; it cannot hand something over. An SPSC ring can, so the ring
//! carries `Arc<Program>` *and* its cells as one message, and the two can never
//! be seen apart.
//!
//! What `arc-swap` would have given — a publisher that never blocks the audio
//! thread and a reader that always gets the newest — survives, because
//! [`EngineHandle::publish`] hands a rejected update straight back for the
//! session to coalesce.
//!
//! # One swap per block
//!
//! At most one update is applied per callback, so the worst-case cost of a
//! block stays bounded no matter how fast someone drags a fader. At 64 frames
//! that is still ~750 program changes a second.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use applause_dsp::shelves::corner;
use applause_dsp::{db_to_lin, pan_gains, LoudnessMeter, PanLaw};
use applause_midi::mpe::lean;
use applause_plugin::{Keys, NoteEvent, NoteExpr, Outs, PluginKind};
use applause_rt::{CaptureBus, CaptureSink, TakeSource};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::arrivals::{Arrivals, EARLY};
use crate::fork::Step;
use crate::heard::{Heard, Piece};
use crate::id::{NodeId, ProcId, TakeId};
use crate::outside::Outside;
use crate::lights::{Lamps, LightPort, Lights};
use crate::live::{Audition, Control, CountIn, Shared, Trigger};
use crate::looper::{self, Hush, LoopHandle, Looper, Now};
use crate::preview::{self, PreviewHandle};
use crate::probe::{ProbePoint, ProbePort, ProbeReader, Probed, Probes, Stage};
use crate::program::{fill, fill_pair, read, spread, still, still_pair, value_at, AutoTarget, ClickSpan, Program, Route, SoloMode, DIM_DB};
use crate::reconcile::{reconcile, seek_cursors, Swap};
use crate::retimed::{jumps, play_clips, Before};
use crate::retire::{Disposal, DisposalWorker};
use crate::song::{Block, Song};
use crate::source::Source;
use crate::state::{Cells, Config, OpenTake, ProcCell, Scratch, Smoother, GAIN_SMOOTH};

/// Depth of the session→engine program ring. Deep enough that a burst of edits
/// doesn't reject, shallow enough that a stalled engine doesn't hoard a
/// hundred graphs' worth of plugin instances.
const UPDATE_SLOTS: usize = 16;

/// Depth of the engine→session closed-take ring. A take closes on a punch-out,
/// a stop or a loop wrap — seconds apart at the very fastest — so this is deep
/// enough to be unreachable in practice, and [`Stats::takes_lost`] says so when
/// it isn't.
const TAKE_SLOTS: usize = 256;

/// Depth of the session→engine control ring. A transport command is a human
/// pressing a key; what has to fit is a preset put on a running plugin, or
/// undone, which is one message per parameter all at once, and the drum machine
/// and the equalizer have more than sixty.
/// [`Health::control_dropped`](crate::Health) says if it is ever not enough.
const CONTROL_SLOTS: usize = 1024;

/// How many parameter moves may be waiting for their program at once.
///
/// A move waits only for the gap between a publish and the block that swaps it
/// in — one block — so what has to fit is the moves one gesture can produce in
/// that time, which is one. The rest is headroom for a client inserting a whole
/// preset's worth of plugins in a frame. See [`Engine::queue_param`].
const PENDING_PARAMS: usize = 64;

/// Depth of the engine→session captured-event ring.
///
/// Sized against the *drain rate*, not the take: the session empties this every
/// frame, so what has to fit is a frame's worth of playing — call it 20 ms, at
/// which even a glissando under a sustain pedal is a few dozen events. Two
/// orders of magnitude of headroom over that, because the cost of a slot is
/// twelve bytes and the cost of overflow is a note missing from a recording.
const EVENT_SLOTS: usize = 4096;

/// Depth of the engine→session parameter-edit ring.
///
/// Room for a whole preset: a hand on a knob in a plugin's own window is tens of
/// values a second, but one that loads a preset there reports every parameter it
/// has in one block, and what is dropped is then what the document goes on
/// thinking it is at. Past that the overflow goes, and is counted.
const EDIT_SLOTS: usize = 8192;

/// A program and the cells it needs, travelling together.
///
/// Built entirely off the audio thread. See [`Cells`] for what the holes mean.
pub struct ProgramUpdate {
    pub program: Arc<Program>,
    pub cells: Cells,
}

/// A recording pass the engine has closed, as the engine knows it: identity and
/// shape, no samples. Meets its audio again in [`EngineHandle::pop_take`].
#[derive(Clone, Copy, Debug)]
struct ClosedTake {
    node: NodeId,
    take: OpenTake,
}

/// A recording while it is being made — see [`EngineHandle::growing`].
#[derive(Clone, Copy, Debug)]
pub struct GrowingTake<'a> {
    /// The node that is recording it.
    pub node: NodeId,
    pub id: TakeId,
    /// Timeline position of its first frame.
    pub start: u64,
    pub midi: bool,
    /// What has been played into it so far, at absolute timeline frames.
    /// Nothing for audio, which is looked at with [`EngineHandle::sketch`].
    pub events: &'a [(u64, NoteEvent)],
}

/// A completed recording: what was captured, where it belongs, and how it went.
#[derive(Clone, Debug)]
pub struct FinishedTake {
    /// The node that recorded it.
    pub node: NodeId,
    pub id: TakeId,
    /// Timeline position of the take's first frame — where the session should
    /// place the clip.
    pub start: u64,
    /// Frames the capture ring accepted. Equal to `source.frames()` unless the
    /// worker was still assembling, which cannot happen by the time the audio
    /// is handed over.
    pub frames: u64,
    /// Frames dropped by ring overflow. Nonzero means a hole in the recording.
    pub dropped: u64,
    /// The audio, already split into channels.
    pub source: Arc<Source>,
}

/// One event of a MIDI recording pass, as it happened.
///
/// The audio thread's whole contribution to a MIDI take: stamp what arrived
/// with where the transport was and push it. Pairing note-ons with note-offs,
/// closing what is still held when the pass ends, and turning any of it into a
/// clip are the session's job, off-thread — they are variable work over a
/// growable list, which is precisely the shape that must not happen under a
/// deadline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CapturedEvent {
    /// The pass it belongs to. The take id, not the node, because a node can
    /// close one pass and open the next inside a single loop wrap.
    pub take: TakeId,
    /// Timeline frame the event landed on — absolute, so the session can place
    /// it without knowing which block it arrived in.
    pub at: u64,
    pub ev: NoteEvent,
}

/// A completed MIDI recording: where it belongs, and everything that was played
/// into it.
///
/// The audio counterpart is [`FinishedTake`]; both are joined from two
/// independent streams in the handle, and for the same reason.
/// A parameter the **plugin** moved, on its way back to the session.
///
/// The mirror image of a `Control::SetParam` going the other way, and it exists
/// for the same reason [`CapturedEvent`] does: what happens on the audio thread
/// has to be *streamed* off it, because the session may not touch a live plugin
/// while a device callback owns the engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamEdit {
    pub proc: crate::ProcId,
    pub param: u32,
    pub value: f32,
}

#[derive(Clone, Debug)]
pub struct FinishedMidi {
    /// The node that recorded it.
    pub node: NodeId,
    pub id: TakeId,
    /// Timeline position of the pass's first frame.
    pub start: u64,
    /// Frames the pass covered — its length, whether or not anything was played
    /// during them. A pass nobody touched is still a pass, and a frontend that
    /// wants to discard silence can see that the list is empty.
    pub frames: u64,
    /// Every event captured, in the order it arrived, at absolute timeline
    /// frames.
    pub events: Vec<(u64, NoteEvent)>,
    /// Events the ring refused. Nonzero means a note is missing.
    pub dropped: u64,
}

/// The session's end of the engine: publish programs, collect recordings.
pub struct EngineHandle {
    tx: Producer<ProgramUpdate>,
    control: Producer<Control>,
    shared: Arc<Shared>,
    /// Takes that have begun and have not been handed over, for
    /// [`growing`](Self::growing) and for nothing else: one that is not heard
    /// of is recorded all the same.
    opened: Consumer<(NodeId, OpenTake)>,
    open: Vec<(NodeId, OpenTake)>,
    closed: Consumer<ClosedTake>,
    audio: TakeSource<TakeId>,
    /// Captured MIDI, still arriving. Drained on every `pop_*` so a take's
    /// events are already here by the time its metadata is.
    notes: Consumer<CapturedEvent>,
    /// Parameters the plugins moved by themselves — see [`ParamEdit`].
    param_edits: Consumer<ParamEdit>,
    /// Events collected per take, waiting for the pass to close.
    ///
    /// Keyed by take and not by node: a loop wrap closes one pass and opens the
    /// next on the same node in the same block, and the events either side of
    /// the wrap belong to different clips.
    pending_notes: HashMap<TakeId, Vec<(u64, NoteEvent)>>,
    /// Closed MIDI passes, oldest first. A queue and not a map because nothing
    /// has to be matched to them — they are complete when they arrive.
    pending_midi: Vec<ClosedTake>,
    /// Halves of a take waiting for their other half.
    ///
    /// A take arrives as two independent streams — the engine knows *where* it
    /// was recorded, the capture worker knows *what* was recorded — and neither
    /// can be made to wait for the other without putting a rendezvous somewhere
    /// it doesn't belong. Joining them here, off-thread, costs a hash lookup
    /// and lets both producers stay wait-free.
    pending_meta: HashMap<TakeId, ClosedTake>,
    /// Whether a take was open when the closed ones were last collected.
    recording: bool,
    pending_audio: HashMap<TakeId, Arc<Vec<f32>>>,
    /// See [`keep_takes_in`](Self::keep_takes_in).
    aside: Option<PathBuf>,
    /// The session's end of the preview player — see [`crate::preview`].
    preview: Option<PreviewHandle>,
    /// The session's end of the looper — see [`crate::looper`].
    loops: Option<LoopHandle>,
    probes: ProbePort,
    lights: LightPort,
    cfg: Config,
}

impl EngineHandle {
    /// Listen to `points`, up to [`MAX_PROBES`](crate::MAX_PROBES) of them,
    /// in place of whatever was being listened to — see [`crate::probe`].
    /// `None` if the engine has several changes still to take up: ask again.
    ///
    /// A reader from before this one still holds what was heard up to the
    /// change. Once the new one is [`ready`](ProbeReader::ready) the old one
    /// will get no more.
    pub fn probe(&mut self, points: &[ProbePoint]) -> Option<ProbeReader> {
        self.probes.listen(points, &self.cfg)
    }

    /// Listen to nothing, which costs nothing. `false` if it has to be asked
    /// again, for [`probe`](Self::probe)'s reason.
    pub fn stop_probing(&mut self) -> bool {
        self.probes.stop()
    }

    /// Watch what these instruments are handed to play, up to
    /// [`MAX_LIT`](crate::MAX_LIT) of them, in place of whatever was being
    /// watched — see [`crate::lights`]. `None` if the engine has several
    /// changes still to take up: ask again.
    pub fn watch_notes(&mut self, procs: &[ProcId]) -> Option<Arc<Lights>> {
        self.lights.watch(procs)
    }

    /// Watch nothing, which costs nothing. `false` if it has to be asked
    /// again.
    pub fn stop_watching(&mut self) -> bool {
        self.lights.stop()
    }

    /// Hand a program to the engine.
    ///
    /// On a full ring the update comes **back** rather than being dropped —
    /// the session then merges it with whatever it builds next, so the newest
    /// program still wins and the plugin instances inside it are never lost.
    /// Returning the value makes a silently discarded edit unrepresentable
    /// rather than merely countable.
    pub fn publish(&mut self, update: ProgramUpdate) -> Result<(), ProgramUpdate> {
        self.tx
            .push(update)
            .map_err(|rtrb::PushError::Full(back)| back)
    }

    /// Whether [`publish`](Self::publish) would be taken. Asked before
    /// building a program only to have it handed back.
    pub fn has_room(&self) -> bool {
        !self.tx.is_full()
    }

    /// Send a transport command to the engine, wherever it is.
    ///
    /// It lands at the top of the next block — which for an engine the caller
    /// drives itself means the next [`Engine::render`], and for one in a device
    /// callback means within a period. A full ring counts a drop rather than
    /// blocking; see [`Shared::note_control_dropped`].
    pub fn control(&mut self, cmd: Control) {
        if self.control.push(cmd).is_err() {
            self.shared.note_control_dropped();
        }
    }

    /// The session's end of the preview player, for whoever will be talking to
    /// it. There is one, so it can be taken once.
    pub fn take_preview(&mut self) -> Option<PreviewHandle> {
        self.preview.take()
    }

    /// The session's end of the looper. There is one, so it can be taken once.
    pub fn take_looper(&mut self) -> Option<LoopHandle> {
        self.loops.take()
    }

    /// What the audio thread is publishing about itself: playhead, meters,
    /// loudness, xruns.
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Collect everything the audio thread has finished saying.
    ///
    /// **Metadata first, then the material.** A pass's samples and events are
    /// all pushed before the `ClosedTake` that ends it, so a meta read *after*
    /// draining them could be a meta whose tail arrived in between. Reading the
    /// meta first and the material second inverts that: whatever closed by the
    /// time we looked is complete by the time we look again.
    fn collect(&mut self) {
        self.probes.collect();
        self.lights.collect();
        // Before the metadata, for the same reason: a take that is closed by
        // now is among them.
        self.recording = self.shared.is_recording();
        // The closed ones first: that they began was said before, so it is
        // certain to be among what is read after.
        while let Ok(meta) = self.closed.pop() {
            if meta.take.midi {
                self.pending_midi.push(meta);
            } else {
                self.pending_meta.insert(meta.take.id, meta);
            }
        }
        while let Ok((node, take)) = self.opened.pop() {
            // A node records one at a time, and one that was before this and
            // did not end is one whose end could not be told.
            let ended = &self.pending_meta;
            self.open
                .retain(|(n, t)| *n != node || ended.contains_key(&t.id));
            self.open.push((node, take));
        }
        while let Some(done) = self.audio.pop_finished() {
            self.pending_audio.insert(done.id, done.samples);
        }
        while let Ok(e) = self.notes.pop() {
            self.pending_notes
                .entry(e.take)
                .or_default()
                .push((e.at, e.ev));
        }
    }

    /// The next finished recording, once both its halves have arrived.
    ///
    /// Poll from the session's thread. Deinterleaving happens here, which is
    /// the right place for it: it is a copy proportional to the take's length,
    /// and the audio thread has already forgotten the take exists.
    pub fn pop_take(&mut self) -> Option<FinishedTake> {
        self.collect();
        // In the order they were recorded, which is that of their numbers: the
        // last pass of a loop is the one that is heard.
        let all = self.pending_meta.keys();
        let id = *all.filter(|id| self.pending_audio.contains_key(id)).min()?;
        let meta = self.pending_meta.remove(&id).expect("just found");
        let samples = self.pending_audio.remove(&id).expect("just found");
        self.open.retain(|(_, take)| take.id != id);
        Some(FinishedTake {
            node: meta.node,
            id,
            start: meta.take.start,
            frames: meta.take.frames,
            dropped: meta.take.dropped,
            source: Source::from_interleaved(&samples, meta.take.channels as usize),
        })
    }

    /// Whether there is a recording that has not been delivered yet, as of the
    /// last [`pop_take`](Self::pop_take): one that is still open, as it is for a
    /// moment after the song has stopped, or one the capture thread has yet to
    /// put together. A caller about to look away knows to wait a moment.
    pub fn takes_pending(&self) -> bool {
        self.recording || !self.pending_meta.is_empty()
    }

    /// The recordings being made, as of the last time finished ones were asked
    /// for. Each is here until it is handed over as one of those, so that there
    /// is never a moment without either.
    pub fn growing(&self) -> impl Iterator<Item = GrowingTake<'_>> {
        // One that could not be closed is still among them.
        let open = self.open.iter().filter(|_| self.takes_pending());
        open.map(|(node, take)| GrowingTake {
            node: *node,
            id: take.id,
            start: take.start,
            midi: take.midi,
            events: self.pending_notes.get(&take.id).map_or(&[], Vec::as_slice),
        })
    }

    /// Write a copy of every take into `dir` while it is recorded, under its
    /// number, for [`applause_rt::read_aside`] to read after a crash, or for
    /// [`read_noted`](crate::read_noted) if it is of notes
    /// ([`applause_rt::notes_beside`]); or into nothing any more. To say the
    /// same again costs nothing.
    pub fn keep_takes_in(&mut self, dir: Option<&Path>) {
        if self.aside.as_deref() == dir {
            return;
        }
        self.aside = dir.map(Path::to_path_buf);
        self.audio.keep_aside(self.aside.clone().map(|dir| {
            let place = move |id: TakeId| dir.join(id.0.to_string());
            Arc::new(place) as Arc<dyn Fn(TakeId) -> PathBuf + Send + Sync>
        }));
    }

    /// What has been heard of an audio take so far: the lowest and highest
    /// sample of every [`SKETCH`] frames, added to `pairs`, and how many frames
    /// that is. See [`TakeSource::sketch`].
    pub fn sketch(&self, id: TakeId, pairs: &mut Vec<(f32, f32)>) -> Option<u64> {
        self.audio.sketch(id, pairs)
    }

    /// The sound there is so far of an audio take that is still being made:
    /// asked for by the first call, and given by one a few milliseconds later.
    /// See [`TakeSource::so_far`].
    pub fn so_far(&self, id: TakeId) -> Option<Arc<Source>> {
        let (_, take) = self.open.iter().find(|(_, take)| take.id == id)?;
        let samples = self.audio.so_far(id)?;
        Some(Source::from_interleaved(&samples, take.channels as usize))
    }

    /// The next finished MIDI recording.
    ///
    /// Unlike [`pop_take`](Self::pop_take) there is nothing to wait for: the
    /// events are already here (see `collect`), and a pass
    /// during which nobody played is a real answer rather than a half-arrived
    /// one — it is how a frontend learns that arming was pointed at the wrong
    /// track.
    pub fn pop_midi_take(&mut self) -> Option<FinishedMidi> {
        self.collect();
        let meta = if self.pending_midi.is_empty() {
            return None;
        } else {
            self.pending_midi.remove(0)
        };
        self.open.retain(|(_, take)| take.id != meta.take.id);
        let mut events = self.pending_notes.remove(&meta.take.id).unwrap_or_default();
        // A key is written down up to half a callback after the block it came
        // with, and the pass may have ended with that.
        let end = meta.take.start + meta.take.frames;
        events.iter_mut().for_each(|(at, _)| *at = (*at).min(end));
        Some(FinishedMidi {
            node: meta.node,
            id: meta.take.id,
            start: meta.take.start,
            frames: meta.take.frames,
            events,
            dropped: meta.take.dropped,
        })
    }

    /// Everything the plugins have moved by themselves since this was last
    /// asked — see [`ParamEdit`].
    ///
    /// Drained rather than folded: two moves of one parameter in one frame are
    /// a drag, and the caller wants the last of them, not both. Doing that here
    /// would mean guessing how the caller intends to use them, and the session
    /// already has to look each one up against the document.
    pub fn pop_param_edits(&mut self) -> Vec<ParamEdit> {
        let mut out = Vec::new();
        while let Ok(edit) = self.param_edits.pop() {
            out.push(edit);
        }
        out
    }
}

/// Engine counters, for telemetry and for tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    /// Programs successfully swapped in.
    pub swaps: u64,
    /// Blocks where an update was waiting but the disposal ring was full, so
    /// the swap was postponed. Should be zero; a nonzero value means the
    /// disposal thread is not keeping up.
    pub deferred: u64,
    /// Cumulative [`Swap::faults`] — cells the compiler expected the engine to
    /// be running that it wasn't. Should be zero; nonzero is a compiler bug.
    pub faults: u64,
    /// What the most recent swap did.
    pub last_swap: Swap,
    /// Frames the capture ring refused, across all takes. A recording glitch,
    /// deliberately traded against an xrun.
    pub capture_dropped: u64,
    /// Closed takes whose metadata never reached the session because the ring
    /// was full — a lost recording. Should be zero.
    pub takes_lost: u64,
    /// Captured MIDI events the ring refused, across all passes. The note
    /// equivalent of `capture_dropped`: a hole in a recording, traded against an
    /// xrun, and zero unless the session has stopped polling.
    pub events_dropped: u64,
    /// Parameter moves a plugin reported that the ring could not carry — see
    /// [`ParamEdit`]. Only reachable by a plugin sending faster than the
    /// session polls, and the *last* value of a gesture is the one that
    /// matters, so this is a number to look at rather than a fault.
    pub param_edits_dropped: u64,
    /// Parameter moves the session sent for a processor no program has named,
    /// dropped rather than waited for forever — see `Engine::queue_param`.
    /// A plugin inserted and removed again in one gesture reaches this
    /// honestly; a number that climbs means a park is reporting moves for
    /// something it never handed over.
    pub param_sets_lost: u64,
    /// Live MIDI messages decoded since the engine was built.
    ///
    /// Not a fault, unlike everything above it: this is the only way a user can
    /// tell "the port is open but the keyboard is not sending" from "the port
    /// is not open", and those have different fixes.
    pub midi_in: u64,
}

/// The realtime engine.
pub struct Engine {
    cfg: Config,
    program: Arc<Program>,
    cells: Cells,
    scratch: Scratch,
    updates: Consumer<ProgramUpdate>,
    control: Consumer<Control>,
    /// The read-back channel. Written at the end of every realtime block and by
    /// nothing else on this thread; see [`Shared`].
    shared: Arc<Shared>,
    disposal: Disposal,

    /// Master fader ramp. Not a cell: the master always exists and therefore
    /// always carries, so there is nothing for reconcile to decide about it.
    master_gain: Smoother,
    /// The master bus's level after its fader — see [`crate::level`].
    master_level: crate::level::Level,
    /// The monitor section's level — unity, dimmed or cut — ramped so a press
    /// does not click. Not a cell, for the master fader's reason.
    monitor_gain: Smoother,
    /// How much of what is heard is the reference and not the mix.
    reference: Smoother,
    /// The metronome's one voice, which rings on across block boundaries.
    click: ClickVoice,
    /// A count-in under way: the transport is held until it ends.
    counting: Option<Counting>,
    /// The count to begin when the loops are in step with the song, if one was
    /// asked for — see [`join_loops`](Self::join_loops).
    held: Option<CountIn>,
    /// Nodes an offline render is capturing, and where it takes them from —
    /// see [`Offline::capture`]. Empty in realtime, where it is never read.
    captures: Vec<Captured>,
    capture_tap: Tap,
    /// The points a client is listening to — see [`crate::probe`].
    probes: Probes,
    /// The keyboards a client is drawing — see [`crate::lights`].
    lights: Lamps,

    /// Where captured samples go. A [`CaptureSink`] and not a `CaptureBus`:
    /// the return half stays with the session, so there is no `Arc<Vec<f32>>`
    /// anywhere the audio thread can reach and therefore no way for a `free` to
    /// end up in the callback.
    capture: CaptureSink<TakeId>,
    opened: Producer<(NodeId, OpenTake)>,
    closed: Producer<ClosedTake>,
    /// Where captured MIDI goes. The same shape as `capture` and for the same
    /// reason — the audio thread streams, the session assembles — but with no
    /// worker in between, because there is nothing to assemble until the pass
    /// ends and no buffer to grow while it runs.
    notes: Producer<CapturedEvent>,
    /// Where a plugin's *own* parameter moves go. See [`ParamEdit`].
    param_edits: Producer<ParamEdit>,

    /// Program loudness, R128. Fed the post-master signal.
    loudness: LoudnessMeter,

    /// What the processors that ask are told of the song — [`crate::song`].
    song: Song,
    /// When what is coming in was played — [`crate::heard`].
    heard: Heard,
    /// When each key was struck — [`crate::arrivals`].
    arrivals: Arrivals,

    playhead: u64,
    /// The newest program there was when the transport was last sent somewhere:
    /// what it was sent to is a sample of that one, which may be on its way.
    placed_in: u64,
    /// The song as it was before its tempo changed, or a clip under the transport,
    /// while it is still heard.
    before: Option<Before>,
    playing: bool,
    /// Rendering a bounce rather than driving a device. Monitoring functions —
    /// the listen bus, the loudness meter, input capture — are off, because
    /// none of them describe the mix.
    offline: bool,
    stats: Stats,

    /// What a client says should be sounding under its pointer, and what this
    /// engine has actually started.
    ///
    /// Two fields because the difference between them *is* the work: a block
    /// whose `audition` and `sounding` disagree owes a note-off, a note-on, or
    /// both, and a block whose fields agree owes nothing. Keeping the second
    /// one is also what lets a client send a level rather than edges — see
    /// [`Control::Audition`].
    audition: Option<Audition>,
    sounding: Option<Audition>,
    /// The rest of the chord asked for with it, and of the one sounding.
    audition_with: crate::live::With,
    sounding_with: crate::live::With,
    /// The same of what they have of their own.
    audition_own: crate::live::Own,
    sounding_own: crate::live::Own,

    /// The live MIDI port, if a session has opened one.
    ///
    /// The engine owns the *consumer*, drained per block, for the reason the
    /// audio input ring is drained by the device callback: anything else means
    /// the events arrive a UI frame late, and a keyboard whose notes sound
    /// 16 ms after the key is a keyboard nobody can play. Installed by
    /// [`Engine::set_midi_input`] while the session holds the engine, so the
    /// old consumer is dropped on the session's thread and never in a callback.
    midi_in: Option<Consumer<applause_midi::RawMidi>>,
    /// What goes out to instruments outside the machine: see [`crate::outside`].
    outside: Outside,
    /// The keys held down that are buttons, and the controllers held down that
    /// the instruments were told of.
    pressed: [u128; 2],

    /// Parameter moves waiting for the program that names their processor.
    ///
    /// Allocated once, at [`PENDING_PARAMS`] capacity, and never grown — see
    /// [`Engine::queue_param`] for why it exists at all and what happens when
    /// it fills.
    pending_params: Vec<(ProcId, u32, f32)>,

    /// The one sound played outside the document — see [`crate::preview`].
    preview: preview::Player,
    /// The loops being played and recorded — see [`crate::looper`].
    looper: Looper,
    /// The running mean square of each input channel of the device, while
    /// somebody watches them.
    input_ms: [f32; crate::live::MAX_INPUTS],
    inputs_measured: bool,
    /// Whether this block's input is to be trimmed where it is heard: some
    /// socket has a trim, and it has not gone into the input itself.
    trimming: bool,
    /// The last while of what came in — see [`crate::memory`].
    memory: Option<Arc<crate::memory::Memory>>,
    remembered: crate::memory::Last,
}

impl Engine {
    /// Build an engine, its session-side handle, and the disposal worker.
    ///
    /// The worker must be kept alive for as long as the engine is: dropping it
    /// joins the thread, and with nowhere to retire to, a swap would have to
    /// happen on the audio thread.
    pub fn new(cfg: Config) -> (Engine, EngineHandle, DisposalWorker) {
        Self::with_shared(cfg, Arc::new(Shared::new()))
    }

    /// Build an engine that publishes into an **existing** [`Shared`].
    ///
    /// [`Config`] is fixed for the life of an engine — every buffer is sized
    /// from it once — so changing the sample rate or the input width means a
    /// new engine. This is how that happens without invalidating the readout:
    /// the meters, the playhead and the xrun count are the same cell before and
    /// after, so a display holding one does not go blank because the user
    /// switched interfaces.
    pub fn with_shared(cfg: Config, shared: Arc<Shared>) -> (Engine, EngineHandle, DisposalWorker) {
        let (tx, rx) = RingBuffer::<ProgramUpdate>::new(UPDATE_SLOTS);
        let (ctl_tx, ctl_rx) = RingBuffer::<Control>::new(CONTROL_SLOTS);
        let (opened_tx, opened_rx) = RingBuffer::new(TAKE_SLOTS);
        let (closed_tx, closed_rx) = RingBuffer::<ClosedTake>::new(TAKE_SLOTS);
        let (notes_tx, notes_rx) = RingBuffer::<CapturedEvent>::new(EVENT_SLOTS);
        let (edits_tx, edits_rx) = RingBuffer::<ParamEdit>::new(EDIT_SLOTS);
        let (disposal, worker) = DisposalWorker::spawn();
        let (capture, audio) = CaptureBus::spawn().split();
        let (probes, probe_port) = Probes::new();
        let (lights, light_port) = Lamps::new();
        let mut loudness = LoudnessMeter::new();
        loudness.prepare(cfg.sample_rate);
        let (preview, preview_handle) = preview::pair(cfg.max_block);
        let (looper, loops) = looper::pair(cfg.sample_rate, cfg.max_block);
        let engine = Engine {
            program: Program::empty(),
            cells: Cells::empty(),
            scratch: Scratch::new(&cfg),
            updates: rx,
            control: ctl_rx,
            shared: Arc::clone(&shared),
            disposal,
            master_gain: Smoother::new(1.0, GAIN_SMOOTH),
            master_level: crate::level::Level {
                channels: 2,
                ..Default::default()
            },
            monitor_gain: Smoother::new(1.0, GAIN_SMOOTH),
            reference: Smoother::new(0.0, GAIN_SMOOTH),
            click: ClickVoice::default(),
            counting: None,
            held: None,
            captures: Vec::new(),
            capture_tap: Tap::PostFader,
            probes,
            lights,
            capture,
            opened: opened_tx,
            closed: closed_tx,
            notes: notes_tx,
            param_edits: edits_tx,
            loudness,
            song: Song::new(),
            heard: Heard::new(),
            arrivals: Arrivals::new(cfg.sample_rate),
            playhead: 0,
            placed_in: 0,
            before: None,
            playing: false,
            offline: false,
            stats: Stats::default(),
            pending_params: Vec::with_capacity(PENDING_PARAMS),
            audition: None,
            audition_with: Default::default(),
            audition_own: Default::default(),
            sounding_own: Default::default(),
            sounding_with: Default::default(),
            sounding: None,
            midi_in: None,
            outside: Outside::default(),
            pressed: [0; 2],
            preview,
            looper,
            input_ms: [0.0; crate::live::MAX_INPUTS],
            inputs_measured: false,
            trimming: false,
            memory: None,
            remembered: Default::default(),
            cfg,
        };
        let handle = EngineHandle {
            tx,
            control: ctl_tx,
            shared,
            opened: opened_rx,
            open: Vec::new(),
            closed: closed_rx,
            audio,
            notes: notes_rx,
            param_edits: edits_rx,
            pending_meta: HashMap::new(),
            recording: false,
            pending_audio: HashMap::new(),
            aside: None,
            pending_notes: HashMap::new(),
            pending_midi: Vec::new(),
            preview: Some(preview_handle),
            loops: Some(loops),
            probes: probe_port,
            lights: light_port,
            cfg,
        };
        (engine, handle, worker)
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub fn program(&self) -> &Arc<Program> {
        &self.program
    }

    pub fn stats(&self) -> Stats {
        self.stats
    }

    pub fn playhead(&self) -> u64 {
        self.playhead
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// The engine's end of the read-back channel — the same [`Shared`] the
    /// handle holds, for a caller that drives the engine itself and would
    /// rather not carry both.
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Apply every queued [`Control`] without rendering.
    ///
    /// For a caller that is driving the engine itself: the ring is otherwise
    /// drained only by a render, so a transport command issued while nothing is
    /// rendering would sit in it — and a **stop** that never arrives leaves a
    /// recording open, which is a take that can never be filed.
    pub fn drain_control(&mut self) {
        self.pump_control();
        // Nor is there any more input on its way to a take that was waiting for
        // the last of it.
        if !self.playing {
            self.end_takes(|_| true);
        }
        self.tell_recording();
        // And whatever the drain queued: a caller doing this instead of
        // rendering has no swap coming to trigger the retry, so a parameter
        // move for a program already in place would never be applied.
        self.retry_pending_params();
    }

    /// Apply every queued [`Control`].
    ///
    /// At the top of the **callback**, not of each block inside it. A device
    /// period is one unit of time as far as anything outside can tell, and the
    /// session is pushing commands from another thread while it runs — so
    /// draining per block would let a locate take effect between two chunks of
    /// one buffer, producing a period whose first half is from one place on the
    /// timeline and second half from another. Nothing downstream could describe
    /// that, starting with the playhead the block reports.
    ///
    /// Bounded by the ring's depth, and each arm is bounded work, so this is
    /// as callback-safe as the rest of a block.
    fn pump_control(&mut self) {
        self.probes.pump();
        self.lights.pump();
        while let Ok(cmd) = self.control.pop() {
            // The song starts as it is now and not as it was an edit or two ago:
            // it would be behind by a block for each, and a track armed a moment
            // before would miss the beginning of what it records.
            if matches!(cmd, Control::Play(true) | Control::CountIn(_)) {
                self.catch_up();
            }
            match cmd {
                // With loops going round, the song comes in on the beat.
                Control::Play(true) if self.waits_for_loops() => self.held = None,
                Control::Play(playing) => self.set_playing(playing),
                Control::CountIn(count) if self.waits_for_loops() => self.held = Some(count),
                Control::CountIn(count) => self.count_in(count),
                Control::Locate(to) => {
                    self.arrivals.forget();
                    self.seek(to)
                }
                Control::LocateIn { to, generation } => {
                    self.arrivals.forget();
                    self.placed_in = generation;
                    self.seek(to);
                }
                Control::Panic => self.release_notes(),
                Control::ResetLoudness => self.loudness.reset(),
                // Stored, not acted on: the edges it implies are worked out
                // once per block, so several levels arriving between two blocks
                // cost one note-on for the last of them rather than a burst for
                // all of them.
                Control::Audition(note) => self.audition = note,
                Control::AuditionWith(with) => self.audition_with = with,
                Control::AuditionOwn(own) => self.audition_own = own,
                Control::SetParam { proc, param, value } => self.queue_param(proc, param, value),
                Control::Turn { proc, param, value } => {
                    if !self.turn_param(proc, param, value) {
                        // Its processor is not here yet, so there is nothing
                        // to glide from: it starts with the value.
                        self.queue_param(proc, param, value);
                    }
                }
                Control::Late { audio, keys } => self.heard.want(audio, keys),
                Control::Record(on) => {
                    if self.heard.record(on) {
                        self.close_all_takes();
                    }
                }
            }
        }
        if self.looper.asked() {
            // A loop may be launched in the same breath as the program that has
            // it, so that has to be in place first.
            self.catch_up();
            self.looper.pump(&Now {
                program: &self.program,
                playhead: self.playhead,
                playing: self.playing,
            });
        }
    }

    /// Apply every program waiting, in a callback. For the moment something
    /// starts and for no other: there are sixteen at the most and nearly always
    /// none, but a drag in a song that is playing is taken one to a block.
    fn catch_up(&mut self) {
        for _ in 0..self.updates.slots() {
            self.pump_update();
        }
    }

    /// Where the transport is, for the looper.
    fn now(&self) -> (Arc<Program>, u64, bool) {
        (Arc::clone(&self.program), self.playhead, self.playing)
    }

    /// Whether a play has to wait until it would be in step with the loops.
    fn waits_for_loops(&mut self) -> bool {
        !self.playing
            && self.looper.hold(&Now {
                program: &self.program,
                playhead: self.playhead,
                playing: false,
            })
            // On the line this very moment, there is nothing to wait for.
            && (self.held_for() != Some(0) || {
                self.looper.let_go();
                false
            })
    }

    /// Set one parameter on a running processor. `false` when the running
    /// program has no such processor **yet**.
    fn apply_param(&mut self, proc: ProcId, param: u32, value: f32) -> bool {
        let Some(i) = self.program.proc_index(proc) else {
            return false;
        };
        if let Some(pc) = self.cells.procs.get_mut(i).and_then(Option::as_mut) {
            pc.plugin.set_param(param, value);
        }
        // A hole is a reconcile fault and is already counted. The program *does*
        // know this processor, so the value is not pending — it is lost with the
        // cell, and retrying it forever would not bring the cell back.
        true
    }

    /// [`apply_param`](Self::apply_param), from a hand on the knob.
    fn turn_param(&mut self, proc: ProcId, param: u32, value: f32) -> bool {
        let Some(i) = self.program.proc_index(proc) else {
            return false;
        };
        if let Some(pc) = self.cells.procs.get_mut(i).and_then(Option::as_mut) {
            pc.plugin.turn(param, value);
        }
        true
    }

    /// Apply a parameter move, or hold it until the program that names its
    /// processor arrives.
    ///
    /// The wait is not a rare race. Control is drained once per **callback**
    /// and programs land one per **block**, so a client that inserts a plugin
    /// and moves its knob in one frame publishes two programs and sends one
    /// message, and the message is first every time. Without the buffer that
    /// value is silently gone — which is exactly the class of bug this whole
    /// change exists to fix, reintroduced one layer down.
    fn queue_param(&mut self, proc: ProcId, param: u32, value: f32) {
        if self.apply_param(proc, param, value) {
            return;
        }
        if self.pending_params.len() == PENDING_PARAMS {
            // Oldest out. A value whose program never arrives is a plugin that
            // was inserted and removed again, and it must not hold a slot for
            // the rest of the session. A bounded memmove of 16-byte `Copy`
            // tuples, not an allocation.
            self.pending_params.remove(0);
            self.stats.param_sets_lost += 1;
        }
        self.pending_params.push((proc, param, value));
    }

    /// Retry everything that was waiting for a program. Called after each swap,
    /// so the common case lands in the same block it arrived in.
    fn retry_pending_params(&mut self) {
        if self.pending_params.is_empty() {
            return;
        }
        // `take` leaves an empty `Vec` — capacity 0, no allocation — and the
        // buffer goes back at the end with its own capacity intact. Borrowing
        // it while `apply_param` takes `&mut self` is the only reason.
        let mut pending = std::mem::take(&mut self.pending_params);
        let mut i = 0;
        while i < pending.len() {
            let (proc, param, value) = pending[i];
            if self.apply_param(proc, param, value) {
                pending.swap_remove(i);
            } else {
                i += 1;
            }
        }
        self.pending_params = pending;
    }

    /// Start or stop the transport. Stopping closes any take in progress —
    /// pressing stop is how a recording ends.
    pub fn set_playing(&mut self, playing: bool) {
        // Either way a count in progress is over: a stop cancels it, and a
        // plain play asks to start now.
        self.counting = None;
        self.looper.let_go();
        if self.playing && !playing {
            self.close_all_takes();
            // Otherwise a note sounding when you press stop sounds forever: its
            // off is an event on the timeline the transport has stopped
            // consuming.
            self.release_timeline(false);
        }
        let changed = self.playing != playing;
        if changed {
            self.song.restarted();
            self.tell_again();
        }
        self.playing = playing;
        if changed && !self.looper.idle() {
            let (program, playhead, playing) = self.now();
            let now = Now {
                program: &program,
                playhead,
                playing,
            };
            match playing {
                true => self.looper.started(&now),
                false => self.looper.stopped(&now),
            }
        } else if !playing && !self.looper.idle() {
            // Stopped already, so it is the loops that are meant.
            let (program, playhead, _) = self.now();
            self.looper.halt(&Now {
                program: &program,
                playhead,
                playing,
            });
        }
    }

    /// Hold the transport for a count, then roll — see [`Control::CountIn`].
    /// A count of nothing is a plain play; one asked for while rolling is
    /// ignored, because the take it is for has already started.
    fn count_in(&mut self, count: CountIn) {
        if self.playing {
            return;
        }
        if count.is_empty() {
            self.set_playing(true);
            return;
        }
        self.counting = Some(Counting { count, elapsed: 0 });
    }

    /// Whether a count-in is holding the transport.
    pub fn counting_in(&self) -> bool {
        self.counting.is_some()
    }

    /// Locate the transport. Re-derives every node's event cursor, which is
    /// the same work a program swap does — see `seek_cursors`.
    ///
    /// Also ends every take in progress. A locate is a discontinuity in the
    /// thing being recorded, so letting a take span one would splice unrelated
    /// audio into a single buffer whose timeline position is then a lie. **This
    /// is also how a loop wrap finalizes a take**: a loop is a seek back to the
    /// start, so the pass that just finished becomes its own take and the next
    /// pass opens the next take id — which is the arrangement comping needs,
    /// and the reason [`CaptureSpec::takes`](crate::CaptureSpec::takes) is a
    /// list rather than a single id.
    pub fn seek(&mut self, to: u64) {
        self.jump(to, false);
    }

    /// Go to `to`. The `keys` somebody is holding down sound on through it if
    /// it is said: a loop coming round is no reason to cut off who plays to it.
    fn jump(&mut self, to: u64, keys: bool) {
        self.close_all_takes();
        // A locate skips over the note-offs of everything currently sounding,
        // so without this the voices from before the jump ring on through
        // whatever is after it.
        self.release_timeline(keys);
        self.forget_before();
        self.song.jumped(self.playhead, self.playing);
        let from = std::mem::replace(&mut self.playhead, to);
        seek_cursors(&self.program, &mut self.cells, to);
        self.tell_again();
        if !self.offline && !self.looper.idle() {
            let (program, _, playing) = self.now();
            let at = |playhead| Now {
                program: &program,
                playhead,
                playing,
            };
            self.looper.moved(&at(from), &at(to));
        }
    }

    /// Have every instrument told, when it next plays, where the controllers of
    /// its track are by then and which sounds its channels have.
    fn tell_again(&mut self) {
        for cell in self.cells.nodes.iter_mut().flatten() {
            cell.told = true;
        }
    }

    /// Release what the timeline has sounding, and leave the loops what they
    /// have: they are not going anywhere. Nor are the `keys` held down, if they
    /// are to be left.
    fn release_timeline(&mut self, keys: bool) {
        let held = |cell: &crate::state::NodeCell| keys && cell.down.any();
        if self.looper.idle() && !self.cells.nodes.iter().flatten().any(held) {
            return self.release_notes();
        }
        self.lights.hush_all();
        for (i, plan) in self.program.nodes().iter().enumerate() {
            let cell = self.cells.nodes.get_mut(i).and_then(Option::as_mut);
            if self.looper.sounding(i) || cell.as_deref().is_some_and(held) {
                if let Some(cell) = cell {
                    cell.owed.add(&std::mem::take(&mut cell.sounding));
                }
                continue;
            }
            for &k in &plan.chain {
                if let Some(Some(pc)) = self.cells.procs.get_mut(k as usize) {
                    pc.silence();
                }
            }
            if let Some(cell) = cell {
                cell.sounding = Default::default();
                cell.tuner.forget();
            }
        }
    }

    /// Release every sounding voice.
    ///
    /// An auditioned note is a voice like any other and is silenced here with
    /// the rest of them — **and it does not come back**, because nothing in
    /// this method touches the two audition fields. That is deliberate and it
    /// is the whole of the policy: a preview that resumed by itself after a
    /// panic would make the panic button a lie, and one that re-articulated on
    /// every loop wrap would stutter.
    ///
    /// The note-off the client eventually sends then lands on a voice that has
    /// already stopped, which costs nothing. Nothing has to be told, and the
    /// two sides do not have to agree — which is the point of sending a level
    /// rather than a pair of edges.
    fn release_notes(&mut self) {
        self.lights.hush_all();
        self.looper.silenced();
        for cell in self.cells.procs.iter_mut().flatten() {
            cell.silence();
        }
        for cell in self.cells.nodes.iter_mut().flatten() {
            cell.sounding = Default::default();
            cell.tuner.forget();
        }
    }

    /// Work out the note-on and note-off this block owes an audition, and
    /// commit to having sent them.
    ///
    /// These two fields are written **here and by
    /// [`Control::Audition`](crate::Control::Audition) alone**. Nothing else in
    /// the engine has an opinion about what a pointer is holding, which is what
    /// keeps the state from needing to be reconciled with anything.
    ///
    /// Once per block, before any node runs, for the reason
    /// [`drain_midi`](Self::drain_midi) is: the events have to exist before the
    /// node that must hear them is rendered, and a node addressed by an *old*
    /// level may come earlier in the run order than the one addressed by the
    /// new one.
    ///
    /// Never offline. A bounce renders the project rather than whatever was
    /// touched while it ran — the same rule live MIDI follows — and leaving the
    /// two fields untouched is what makes that a *deferral* rather than a loss:
    /// the note is still owed when realtime resumes.
    fn audition_edges(&mut self) {
        self.scratch.audition.clear();
        if self.offline {
            return;
        }
        let (was, now) = (self.sounding, self.audition);
        // With no note there is no chord; the pitches asked for wait.
        let (was_with, now_with) = match now {
            Some(_) => (self.sounding_with, self.audition_with),
            None => (self.sounding_with, Default::default()),
        };
        let same = match (was, now) {
            (Some(a), Some(b)) => a.same_note(&b),
            (None, None) => true,
            _ => false,
        };
        // A note struck starts with nothing of its own.
        let (was_own, now_own) = match now {
            Some(_) if same => (self.sounding_own, self.audition_own),
            Some(_) => (Default::default(), self.audition_own),
            None => Default::default(),
        };
        if same && was_with == now_with && was_own == now_own {
            return;
        }
        // Off before on, and of the chord only what is leaving it: a chord
        // that gains a note while it is held does not strike the others again.
        if let Some(a) = was {
            if !same {
                let (pitch, channel) = (a.pitch, a.channel);
                (self.scratch.audition).push((a.node, NoteEvent::Off { frame: 0, pitch, channel }));
            }
            for &pitch in was_with.pitches() {
                if !same || !now_with.pitches().contains(&pitch) {
                    (self.scratch.audition).push((a.node, NoteEvent::Off { frame: 0, pitch, channel: a.channel }));
                }
            }
        }
        if let Some(b) = now {
            let on = |pitch| NoteEvent::On {
                frame: 0,
                pitch,
                velocity: b.velocity,
                channel: b.channel,
            };
            if !same {
                self.scratch.audition.push((b.node, on(b.pitch)));
            }
            for &pitch in now_with.pitches() {
                if pitch != b.pitch && (!same || !was_with.pitches().contains(&pitch)) {
                    self.scratch.audition.push((b.node, on(pitch)));
                }
            }
            let others = now_with.pitches().iter().filter(|p| **p != b.pitch);
            for &pitch in std::iter::once(&b.pitch).chain(others) {
                let struck = !same || pitch != b.pitch && !was_with.pitches().contains(&pitch);
                let own = [
                    (NoteExpr::Tuning, was_own.tuning_of(pitch), now_own.tuning_of(pitch)),
                    (NoteExpr::Modulation, was_own.modulation, now_own.modulation),
                    (NoteExpr::Pressure, was_own.pressure, now_own.pressure),
                ];
                for (which, was, now) in own {
                    let was = if struck { 0.0 } else { was };
                    if was != now {
                        let ev = NoteEvent::Expression {
                            frame: 0,
                            pitch,
                            which,
                            value: now,
                        };
                        self.scratch.audition.push((b.node, ev));
                    }
                }
            }
        }
        self.sounding = now;
        self.sounding_with = now_with;
        self.sounding_own = now_own;
    }

    /// Put the engine in the state it would be in if nothing had ever played:
    /// every ramp at its destination, every processor freshly prepared, every
    /// delay line and sidechain tap empty.
    ///
    /// **What makes a bounce a function of the project alone.** Without it a
    /// render inherits whatever the operator happened to do first — a fader
    /// mid-glide, a synth voice still ringing, a delay line full of the last
    /// thing played — and two bounces of one project differ. That is the bug
    /// class a reference-render regression test exists to catch, so it had
    /// better not be one the test *causes*.
    ///
    /// Not called by [`render_offline`](Self::render_offline), deliberately: an
    /// offline render is the same executor as a realtime one and starting it
    /// differently would make that claim false. Deciding that a *bounce* starts
    /// clean is a policy, and it belongs to the caller that knows it is bouncing.
    ///
    /// Off the audio thread only — `prepare` may allocate.
    pub fn settle(&mut self) {
        self.snap();
        self.lights.hush_all();
        for cell in self.cells.procs.iter_mut().flatten() {
            cell.silence();
            cell.plugin
                .prepare(self.cfg.sample_rate, self.cfg.max_block);
        }
        for cell in self.cells.nodes.iter_mut().flatten() {
            cell.tuner.forget();
        }
        self.loudness.reset();
    }

    /// The half of [`settle`](Self::settle) that is the engine's own: every
    /// ramp at its destination, every delay line and sidechain tap empty. The
    /// processors are left as they are, for a render that is not worth
    /// restarting somebody's plugins for.
    pub fn snap(&mut self) {
        let program = Arc::clone(&self.program);
        let master = program.master();
        let at = self.playhead.saturating_sub(u64::from(program.master_arrival()));
        let lane = |target: AutoTarget| program.master_lanes().iter().find(|l| l.target == target);
        let gain = match lane(AutoTarget::Gain) {
            Some(l) => read(&l.points, at, &|db| fader(db as f32)),
            None => fader(master.gain_db),
        };
        let open = match lane(AutoTarget::Mute) {
            Some(l) => read(&l.points, at, &unmuted),
            None => unmuted(f64::from(u8::from(master.mute))),
        };
        self.master_gain.snap(gain * open);

        for (i, plan) in program.nodes().iter().enumerate() {
            let Some(cell) = self.cells.nodes.get_mut(i).and_then(Option::as_mut) else {
                continue;
            };
            // The value the fader is *heading* for at this position, automation
            // included — snapping to the static gain instead would ramp into the
            // automated one over the first block, which is the same artefact
            // with a smaller amplitude. Read as the block will read it.
            let lane = |target: AutoTarget| {
                plan.automation
                    .iter()
                    .find(|lane| lane.target == target && !lane.points.is_empty())
            };
            let there = self.playhead.saturating_sub(u64::from(plan.arrival + plan.spent));
            let vca = plan.vca_db;
            let gain = match lane(AutoTarget::Gain) {
                Some(l) => read(&l.points, there, &|db| {
                    fader(db as f32 + vca)
                }),
                None => fader(plan.gain_db + vca),
            };
            let open = match lane(AutoTarget::Mute) {
                Some(l) => read(&l.points, there, &unmuted),
                None => 1.0,
            };
            cell.gain.snap(if plan.audible { gain * open } else { 0.0 });
            cell.open.snap(if plan.open { 1.0 } else { 0.0 });
            for (k, target) in SHELVES.into_iter().enumerate() {
                cell.shelf_gains[k].snap(match lane(target) {
                    Some(l) => read(&l.points, there, &shelf_gain),
                    None => plan.shelves[k],
                });
            }
            for (k, target) in CORNERS.into_iter().enumerate() {
                let at = |hz: f64| corner(hz as f32, self.cfg.sample_rate);
                cell.shelf_corners[k].snap(match lane(target) {
                    Some(l) => read(&l.points, there, &at),
                    None => at(plan.shelves_hz[k] as f64),
                });
            }
            cell.shelves.clear();
            cell.width.snap(match lane(AutoTarget::Width) {
                Some(l) => read(&l.points, there, &|w| w as f32),
                None => plan.width,
            });
            cell.align.clear();
            cell.lines.clear();
            cell.tap.fill(0.0);
            cell.said.fill(0.0);
        }
        for fork in self.cells.forks.iter_mut().flatten() {
            fork.clear();
        }
    }

    /// Read and clear a node's peak meter, by index into the running program.
    ///
    /// A convenience over [`Shared::take_peak`] for a caller that holds the
    /// engine; the value itself lives in [`Shared`] either way, so a meter
    /// reads the same whether the engine is owned or in a device callback.
    pub fn take_peak(&mut self, node: usize) -> f32 {
        self.shared.take_slot_peak(node)
    }

    /// Read and clear a node's **input** peak — live whenever the node is
    /// armed, including with the transport stopped, so levels can be set and a
    /// dead microphone spotted before anything is recorded.
    pub fn take_input_peak(&mut self, node: usize) -> f32 {
        self.shared.take_slot_input_peak(node)
    }

    /// Momentary (400 ms), short-term (3 s) and gated integrated loudness of
    /// the master, in LUFS.
    ///
    /// Measured post-master and **only while monitoring the mix**: not during
    /// an offline bounce, whose burst of audio would otherwise linger in the
    /// live reading for 400 ms afterwards, and not while an AFL/PFL listen bus
    /// has replaced the monitor output — the number means *program* loudness,
    /// and what the operator has soloed is not the program.
    pub fn loudness(&self) -> (f32, f32, f32) {
        (
            self.loudness.lufs(),
            self.loudness.lufs_short(),
            self.loudness.lufs_integrated(),
        )
    }

    /// Begin a fresh loudness measurement.
    pub fn reset_loudness(&mut self) {
        self.loudness.reset();
    }

    /// Hand the engine this block's device input, interleaved as the host gave
    /// it. Call once per block, before rendering.
    ///
    /// RT-safe: a bounded copy into a buffer sized at construction. Frames past
    /// [`Config::max_block`] and channels past [`Config::max_in_channels`] are
    /// dropped rather than grown into — a device that changes shape mid-stream
    /// is a reconfiguration, which is the compiler's business.
    pub fn write_input(&mut self, interleaved: &[f32], channels: usize) {
        let keep = channels.min(self.cfg.max_in_channels);
        if keep == 0 {
            self.scratch.in_frames = 0;
            self.scratch.in_channels = 0;
            return;
        }
        let frames = (interleaved.len() / channels).min(self.cfg.max_block);
        if keep == channels {
            let n = frames * channels;
            self.scratch.input[..n].copy_from_slice(&interleaved[..n]);
        } else {
            // Narrowing: the device's stride is still `channels`, so this can't
            // be a straight copy — take the first `keep` of each frame.
            for f in 0..frames {
                for c in 0..keep {
                    self.scratch.input[f * keep + c] = interleaved[f * channels + c];
                }
            }
        }
        self.scratch.in_frames = frames;
        self.scratch.in_from = 0;
        self.scratch.in_channels = keep;
        // Measured as it came in: a meter says what the converter was given.
        self.measure_inputs(frames, keep);
        // Trimmed here only if the trims are to be in the take; otherwise
        // where the input is heard, and the take is as it came.
        self.trimming = self.shared.trims_on();
        if self.trimming && self.shared.trims_recorded() {
            for c in 0..keep.min(crate::live::MAX_INPUTS) {
                let gain = self.shared.input_trim(c);
                if gain != 1.0 {
                    for f in 0..frames {
                        self.scratch.input[f * keep + c] *= gain;
                    }
                }
            }
            self.trimming = false;
        }
    }

    /// Every channel that came in, measured by itself for whoever is looking:
    /// a socket can be seen to be alive before any track records from it.
    /// Nothing while nobody [watches](Shared::watch_inputs).
    fn measure_inputs(&mut self, frames: usize, channels: usize) {
        if !self.shared.inputs_watched() {
            if self.inputs_measured {
                // So that the next look does not begin from an old level.
                self.input_ms = [0.0; crate::live::MAX_INPUTS];
                self.inputs_measured = false;
            }
            return;
        }
        self.inputs_measured = true;
        let wide = channels.min(crate::live::MAX_INPUTS);
        self.shared.set_input_width(wide);
        if frames == 0 || wide == 0 {
            return;
        }
        // A frame at a time, every channel of it side by side: the sums do
        // not wait on one another, and sixty-four inputs are read once in
        // the order they lie in. The average then moves towards the block's
        // mean by as much as it would have sample by sample.
        let mut peak = [0.0f32; crate::live::MAX_INPUTS];
        let mut sum = [0.0f32; crate::live::MAX_INPUTS];
        for frame in self.scratch.input[..frames * channels].chunks_exact(channels) {
            for ((peak, sum), x) in peak[..wide].iter_mut().zip(&mut sum[..wide]).zip(frame) {
                *peak = peak.max(x.abs());
                *sum += x * x;
            }
        }
        let coef = crate::level::rms_coef(self.cfg.sample_rate);
        let keep = (1.0 - coef).powi(frames as i32);
        for c in 0..wide {
            let mean = sum[c] / frames as f32;
            let ms = mean + (self.input_ms[c] - mean) * keep;
            // A stuck not-a-number would never leave the average.
            self.input_ms[c] = if ms.is_finite() { ms } else { 0.0 };
            self.shared.set_input(c, peak[c], self.input_ms[c].max(0.0).sqrt());
        }
    }

    /// Give the engine somewhere to keep the last while of what comes in, or
    /// take it away. Hands back the one it had: called by the session while it
    /// holds the engine, so that neither is dropped in a callback.
    pub fn set_memory(
        &mut self,
        memory: Option<Arc<crate::memory::Memory>>,
    ) -> Option<Arc<crate::memory::Memory>> {
        self.remembered = Default::default();
        std::mem::replace(&mut self.memory, memory)
    }

    /// The memory it was given.
    pub fn memory(&self) -> Option<&Arc<crate::memory::Memory>> {
        self.memory.as_ref()
    }

    /// Take a live MIDI port's consumer, or give it up.
    ///
    /// Called by the session while it holds the engine, which is what makes the
    /// old consumer's `drop` happen on the session's thread rather than in a
    /// callback. That is the same discipline the whole capture path follows —
    /// nothing that frees memory may reach the audio thread.
    ///
    /// Every sounding voice is released here. A port change replaces the source
    /// of every note-off that was going to arrive, so anything held down at the
    /// moment of the swap would hang forever otherwise.
    pub fn set_midi_input(&mut self, rx: Option<Consumer<applause_midi::RawMidi>>) {
        self.midi_in = rx;
        self.release_notes();
    }

    /// Give the live MIDI port's consumer back, so it can be installed in
    /// another engine with everything still connected at the far end. Every
    /// sounding voice is released, for [`set_midi_input`](Self::set_midi_input)'s
    /// reason.
    pub fn take_midi_input(&mut self) -> Option<Consumer<applause_midi::RawMidi>> {
        let rx = self.midi_in.take();
        self.release_notes();
        rx
    }

    /// Whether a live MIDI port is installed.
    pub fn has_midi_input(&self) -> bool {
        self.midi_in.is_some()
    }

    /// Decode one block's worth of live MIDI into [`Scratch::live`].
    ///
    /// Bounded by the scratch's reserved capacity: a burst — or the backlog
    /// after a stall — waits for the next block rather than growing a `Vec`
    /// behind a deadline. `RawMidi` is `Copy`, so the pop ends the ring's borrow
    /// before the push.
    ///
    /// Every event lands on frame 0, the first it can be heard on. Where one
    /// that is recorded is written down is another matter, and
    /// [`crate::arrivals`]'.
    fn drain_midi(&mut self) {
        self.scratch.live.clear();
        self.scratch.places.clear();
        let Some(rx) = self.midi_in.as_mut() else {
            return;
        };
        let cap = self.scratch.live.capacity();
        while self.scratch.live.len() < cap {
            let Ok(raw) = rx.pop() else { break };
            if let Some(ev) = decode(&raw) {
                // Every controller that moves is published, bound or not —
                // being bound is a fact about the document, which the audio
                // thread does not hold and must not have to consult. It is also
                // what makes *learning* possible at all: the controller a user
                // is about to bind is by definition one nothing is listening
                // for yet.
                if let NoteEvent::Cc {
                    controller, value, ..
                } = ev
                {
                    self.shared.set_controller(controller, value);
                }
                if is_button(&self.shared, &mut self.pressed, &ev) {
                    continue;
                }
                let place = self.arrivals.place(raw.frame);
                self.arrivals.heard(&ev, place);
                if let Some(lift) = lift_of(&raw).filter(|_| self.scratch.live.len() + 1 < cap) {
                    self.scratch.live.push(lift);
                    self.scratch.places.push(place);
                }
                self.scratch.live.push(ev);
                self.scratch.places.push(place);
                self.stats.midi_in += 1;
                if let Some(memory) = &self.memory {
                    memory.key(&raw, place);
                }
            }
        }
    }

    /// Where what is played on instruments outside the machine goes, and with `clock`
    /// the beat of the song for those that keep time by it. Called by the session
    /// while it holds the engine, as [`set_midi_input`](Self::set_midi_input) is.
    pub fn set_midi_output(&mut self, tx: Option<Producer<applause_midi::Sent>>, clock: bool) {
        self.outside = Outside::new(tx, clock);
    }

    /// The device asked for the next `frames` at `now`, on the clock MIDI
    /// messages are stamped with ([`applause_midi::clock`]). What is recorded
    /// from a keyboard is as exact as this is; without it, it is rounded to the
    /// buffer.
    pub fn called(&mut self, now: u32, frames: usize) {
        self.arrivals.called(now, frames);
    }

    /// Render one buffer. `l` and `r` are overwritten.
    ///
    /// Buffers longer than [`Config::max_block`] are rendered in chunks, so a
    /// host that hands over an unusually large period gets audio rather than
    /// silence.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        self.pump_control();
        let total = l.len().min(r.len());
        let mut at = 0;
        while at < total {
            let n = self.next_chunk((total - at).min(self.cfg.max_block));
            self.render_block(&mut l[at..at + n], &mut r[at..at + n]);
            at += n;
        }
        self.scratch.in_frames = 0;
    }

    /// Render into an interleaved device buffer (what a cpal callback hands
    /// over). Channels beyond the first two have what goes straight to them
    /// ([`Route::Outputs`]), and are silent otherwise.
    pub fn render_interleaved(&mut self, out: &mut [f32], channels: usize) {
        self.pump_control();
        if channels == 0 {
            return;
        }
        let frames = out.len() / channels;
        let mut done = 0;
        while done < frames {
            let n = self.next_chunk((frames - done).min(self.cfg.max_block));
            // Render into the scratch master, then interleave out of it.
            self.render_block_into_master(n);
            for j in 0..n {
                let base = (done + j) * channels;
                out[base] = self.scratch.master_l[j];
                if channels > 1 {
                    out[base + 1] = self.scratch.master_r[j];
                }
                for (c, x) in out[base..base + channels].iter_mut().enumerate().skip(2) {
                    let pair = self.scratch.pairs.get(c / 2 - 1);
                    *x = pair.map_or(0.0, |sides| sides[c % 2][j]);
                }
            }
            done += n;
        }
        self.scratch.in_frames = 0;
    }

    /// Render `frames` samples starting at `from`, as fast as the machine can:
    /// [`offline`](Self::offline) for a render short enough to take in one
    /// piece.
    ///
    /// Appends to `l`/`r`, which is where the allocation for a bounce belongs:
    /// off the audio thread, in a caller that owns the result.
    pub fn render_offline(&mut self, from: u64, frames: u64, l: &mut Vec<f32>, r: &mut Vec<f32>) {
        self.offline(from).render(frames, l, r);
    }

    /// Begin rendering from `from` as fast as the machine can.
    ///
    /// **Deliberately the same executor**, driven by a pull loop instead of a
    /// device callback — not a second code path that has to be kept in
    /// agreement with the first. `tests/offline.rs` checks they agree, bit for
    /// bit.
    ///
    /// The chunk size is [`Config::max_block`], matching what a realtime
    /// render does at that period, because a thing or two here is decided
    /// per block rather than per sample (the sidechain tap's one-block
    /// staleness) and so is visible to block size. 1.0 made the same choice,
    /// which is what lets the render corpus compare against its bounces.
    /// Automation is not among them: a fader, pan, mute or send lane is read a
    /// sample at a time, and a block ends wherever a parameter's lane has to
    /// move it (see [`Program::control`]).
    ///
    /// Monitoring is off for the duration — the listen bus, the loudness
    /// meter, the click, the monitor section, input capture — because none of
    /// them is the mix. Dropping the [`Offline`] puts the transport back.
    pub fn offline(&mut self, from: u64) -> Offline<'_> {
        let was_playing = self.playing;
        // A count-in is live; one under way resumes when realtime does.
        let counting = self.counting.take();
        self.seek(from);
        self.song.restarted();
        self.playing = true;
        self.offline = true;
        // What a client is listening to is the mix it hears, not this.
        let live = self.probes.swap(None);
        self.flush_delays();
        Offline {
            engine: self,
            was_playing,
            counting,
            before: Vec::new(),
            live,
            after: None,
        }
    }

    /// Let whatever is ringing die away unheard, with the transport stopped:
    /// for an engine about to go back to a device after an offline render,
    /// whose last notes would otherwise be the first thing heard. Stops once
    /// the output has been silent a moment, and after `most` samples whatever
    /// happens — a delay fed back on itself never ends.
    pub fn run_out(&mut self, most: u64) {
        let (playing, offline) = (self.playing, self.offline);
        self.release_notes();
        (self.playing, self.offline) = (false, true);
        let quiet_for = (self.cfg.sample_rate * 0.25) as u64;
        let (mut done, mut quiet) = (0, 0);
        while done < most && quiet < quiet_for {
            let n = self.cfg.max_block;
            self.take_update();
            self.render_block_into_master(n);
            let (l, r) = (&self.scratch.master_l[..n], &self.scratch.master_r[..n]);
            quiet = match l.iter().chain(r).all(|s| s.abs() < 1e-4) {
                true => quiet + n as u64,
                false => 0,
            };
            done += n as u64;
        }
        (self.playing, self.offline) = (playing, offline);
    }

    /// Apply every program waiting in the ring, without rendering a block.
    ///
    /// The audio thread takes at most **one** per block on purpose, so the
    /// worst-case cost of a callback stays bounded however fast someone drags a
    /// fader. A caller about to start an offline render is not the audio thread
    /// and has no such deadline — and starting a bounce on a program two edits
    /// behind would render a project the user has already changed. So this is
    /// how a bounce gets the current one.
    ///
    /// Off the audio thread only: it is unbounded by design, which is exactly
    /// what makes it wrong there.
    pub fn drain_updates(&mut self) {
        self.forget_before();
        while !self.updates.is_empty() {
            let before = self.stats.swaps;
            self.pump_update();
            if self.stats.swaps == before {
                break; // deferred for want of disposal room; the next one will do it
            }
        }
    }

    /// Zero every compensating delay line — on a locate, a loop wrap, or the
    /// start of a bounce, so audio from before the discontinuity doesn't bleed
    /// across it.
    pub fn flush_delays(&mut self) {
        for cell in self.cells.nodes.iter_mut().flatten() {
            cell.align.clear();
            cell.lines.clear();
        }
    }

    // -- the loop ------------------------------------------------------------

    /// The loop, if one is actually running.
    ///
    /// The guards are stated once, here, rather than at each of the four places
    /// that ask — which is what lets [`render_offline`](Self::render_offline)
    /// call [`cap_to_loop`](Self::cap_to_loop) unconditionally and get its
    /// chunk back unchanged, with no save-and-restore of the region around a
    /// bounce.
    ///
    /// **A bounce ignores the loop.** Exporting the loop region is a normal
    /// thing to ask for (`file.export-wav` does exactly that when a region is
    /// set), and a render that looped inside its own range would never reach
    /// the end of what it was asked for.
    ///
    /// A count-in needs no guard here: it holds the transport rather than
    /// rolling it from earlier, so there is no pre-roll for a wrap to fall
    /// into.
    fn active_loop(&self) -> Option<(u64, u64)> {
        if !self.playing || self.offline {
            return None;
        }
        self.program.loop_region()
    }

    /// Shorten a chunk so it lands exactly on the loop end.
    ///
    /// This is what makes the wrap sample-accurate rather than
    /// block-quantised: without it a loop whose length is not a multiple of the
    /// period would drift, and a two-bar loop would be a different two bars
    /// every pass.
    fn cap_to_loop(&self, want: usize) -> usize {
        debug_assert!(want > 0, "a chunk of nothing is not a chunk");
        match self.active_loop() {
            // `playhead < end` only: above the end there is nothing to land on,
            // and `end - playhead` would be zero or negative. That is also what
            // stops this returning 0 and stalling the render loop.
            Some((_, end)) if self.playhead < end => want.min((end - self.playhead) as usize),
            _ => want,
        }
    }

    /// Shorten a chunk so it ends where a lane next has to move a plugin's
    /// parameter — see [`Program::control`]. Nothing moves while stopped.
    fn cap_to_control(&self, want: usize) -> usize {
        let want = self.cap_to_begin(want);
        match self.playing {
            true => self.program.ends_at(self.playhead, want),
            false => want,
        }
    }

    /// How long the next chunk is, of the `want` there is room for.
    ///
    /// A program that is waiting is taken up first. The chunk is measured
    /// against the song it will be rendered from: measured against the one
    /// before, it could run over a loop end that a change of tempo had brought
    /// nearer, and [`wrap_if_at_loop_end`](Self::wrap_if_at_loop_end) would
    /// never see the playhead on it again.
    fn next_chunk(&mut self, want: usize) -> usize {
        self.take_update();
        self.cap_chunk(want)
    }

    /// Take up the program that is waiting, if one is.
    fn take_update(&mut self) {
        self.pump_update();
        // Immediately after the swap, so a parameter move that outran its
        // program lands in the same block it arrived in rather than the next.
        self.retry_pending_params();
    }

    /// Shorten a chunk so it ends where the transport changes: on the loop
    /// end, or on the sample a count-in hands over to the transport.
    fn cap_chunk(&self, want: usize) -> usize {
        let n = self.cap_to_loop(want);
        let n = self.cap_to_control(n);
        let n = match self.held_for() {
            Some(left) => n.min(left.max(1) as usize),
            None => n,
        };
        match self.counting {
            Some(c) => n.min((c.count.len().saturating_sub(c.elapsed) as usize).max(1)),
            None => n,
        }
    }

    /// End a block where the beginning of the song comes out of something late
    /// ([`Program::begins`]).
    fn cap_to_begin(&self, n: usize) -> usize {
        let begins = self.program.begins();
        let next = begins.partition_point(|late| u64::from(*late) <= self.playhead);
        match begins.get(next) {
            Some(late) if self.playing => n.min((u64::from(*late) - self.playhead) as usize),
            _ => n,
        }
    }

    /// Frames until the song joins the loops, if it is waiting to.
    fn held_for(&self) -> Option<i64> {
        self.looper.held_for(&Now {
            program: &self.program,
            playhead: self.playhead,
            playing: self.playing,
        })
    }

    /// The song joins the loops, if the block just landed where it does.
    fn join_loops(&mut self) {
        if self.held_for().is_none_or(|left| left > 0) {
            return;
        }
        self.looper.let_go();
        match self.held.take() {
            Some(count) => self.count_in(count),
            None => self.set_playing(true),
        }
    }

    /// Move a count-in on by a chunk, and roll on the sample it ends —
    /// [`cap_chunk`](Self::cap_chunk) sized the chunk to land there.
    fn advance_count_in(&mut self, n: usize) {
        let Some(c) = self.counting.as_mut() else {
            return;
        };
        c.elapsed += n as u64;
        if c.elapsed >= c.count.len() {
            self.set_playing(true);
        }
    }

    /// Jump back to the loop start, if the block just landed on the end.
    ///
    /// `==`, not `>=`: [`cap_to_loop`](Self::cap_to_loop) sized the chunk to
    /// land exactly here, so a playhead *past* the end is a transport someone
    /// located above the loop, and that plays straight on rather than being
    /// dragged backwards into a region it was never in. And since a wrap can
    /// only ever happen from inside, a take split by one is always a genuine
    /// pass.
    fn wrap_if_at_loop_end(&mut self) {
        let Some((start, end)) = self.active_loop() else {
            return;
        };
        if self.playhead != end {
            return;
        }
        // A jump *is* the wrap: it closes every take — stepping to the next
        // take id, which is exactly the arrangement comping wants and the
        // reason `CaptureSpec::takes` is a list — releases every voice, moves
        // the playhead and re-derives every cursor. `seek`'s doc says so.
        self.jump(start, true);
        // A jump does not do this and arguably a locate should too, but
        // changing that would change what a locate sounds like. A wrap must: a
        // branch held back for plugin-delay compensation would otherwise play
        // the end of the last pass over the start of the next.
        self.flush_delays();
    }

    fn render_block(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        self.render_block_into_master(n);
        l.copy_from_slice(&self.scratch.master_l[..n]);
        r.copy_from_slice(&self.scratch.master_r[..n]);
    }

    /// What the master's lanes ask of it, a value a sample, into the rows a
    /// node's are read into, which no node needs any more in this block: the
    /// fader's target with the mute in it, and the two sides of the balance.
    /// `false`, and nothing written, if it has no lanes.
    ///
    /// They are read as a node's are (`GAIN_LAG` ahead for what goes through the
    /// fader's glide), and as far back as the mix is late: a fade is then on the
    /// notes it was drawn over whatever the plugins cost in delay.
    fn ride_master(&mut self, program: &Program, n: usize, gain: f32, sides: (f32, f32)) -> bool {
        if program.master_lanes().is_empty() {
            return false;
        }
        let playing = self.playing;
        let late = u64::from(program.master_arrival());
        let at = self.playhead.saturating_sub(late);
        let ahead = if playing { at + GAIN_LAG } else { at };
        let playing = playing && self.playhead >= late;
        let s = &mut self.scratch;
        let (aim, mute) = (&mut s.auto_gain[..n], &mut s.auto_mute[..n]);
        let (left, right) = (&mut s.auto_pl[..n], &mut s.auto_pr[..n]);
        let find = |target| program.master_lanes().iter().find(|l| l.target == target);
        let muted = find(AutoTarget::Mute);
        match find(AutoTarget::Gain) {
            Some(l) => fill(&l.points, ahead, playing, aim, |db| fader(db as f32)),
            // A mute that has a lane is the lane's to say.
            None if muted.is_some() => spread(aim, fader(program.master().gain_db)),
            None => spread(aim, gain),
        }
        match muted {
            Some(l) => {
                fill(&l.points, ahead, playing, mute, unmuted);
                aim.iter_mut().zip(mute).for_each(|(g, open)| *g *= *open);
            }
            None if program.master().mute => spread(aim, 0.0),
            None => {}
        }
        match find(AutoTarget::Pan) {
            Some(l) => fill_pair(&l.points, at, playing, left, right, |pan| {
                pan_gains(pan as f32, PanLaw::ZeroDb)
            }),
            None => {
                spread(left, sides.0);
                spread(right, sides.1);
            }
        }
        true
    }

    /// The block, leaving the result in `scratch.master_*`. How long it is was
    /// worked out after [`take_update`](Self::take_update), which is part of
    /// every block.
    fn render_block_into_master(&mut self, n: usize) {
        let _none = crate::tiny::Tiny::none();
        // Once per block, before any node runs: a hardware port is one queue,
        // and draining it inside the node loop would give the first armed track
        // every note and the second one none.
        self.drain_midi();
        if let (Some(memory), false) = (&self.memory, self.offline) {
            let s = &self.scratch;
            memory.remember(
                n,
                &s.input[s.in_from * s.in_channels..],
                s.in_channels,
                s.in_frames - s.in_from,
                self.playing,
                self.playhead,
                false,
                &mut self.remembered,
            );
        }
        self.audition_edges();
        // A bounce is not listening to a preview, and does not move it on.
        match self.offline {
            true => self.preview.mute(),
            false => self.preview.block(
                n,
                preview::Roll {
                    playhead: self.playhead,
                    playing: self.playing,
                    sample_rate: self.cfg.sample_rate,
                },
            ),
        }
        self.song.begin();
        if !self.offline {
            let open = |cell: &&mut crate::state::NodeCell| cell.take.is_some();
            if self.heard.is_unsettled()
                && self.cells.nodes.iter_mut().flatten().find(open).is_none()
            {
                self.heard.settle();
            }
            self.heard.begin(self.playing, self.playhead, n);
        }
        if !self.offline && !self.looper.idle() {
            self.looper.begin(&Now {
                program: &self.program,
                playhead: self.playhead,
                playing: self.playing,
            });
        }

        self.scratch.master_l[..n].fill(0.0);
        self.scratch.master_r[..n].fill(0.0);
        self.scratch.listen_l[..n].fill(0.0);
        self.scratch.listen_r[..n].fill(0.0);
        self.scratch.reference_l[..n].fill(0.0);
        self.scratch.reference_r[..n].fill(0.0);
        for side in self.scratch.pairs.iter_mut().flatten() {
            side[..n].fill(0.0);
        }
        for cell in self.cells.nodes.iter_mut().flatten() {
            cell.l[..n].fill(0.0);
            cell.r[..n].fill(0.0);
        }

        // One atomic increment, so the plan can be read while `self` is
        // mutated. Cheaper than threading a lifetime through every helper.
        let program = Arc::clone(&self.program);
        self.probes.begin(&program);
        self.lights.begin(program.master_arrival());
        for k in 0..program.order().len() {
            self.render_node(&program, program.order()[k] as usize, n);
        }

        self.probes.master(
            Stage::Master,
            &self.scratch.master_l[..n],
            &self.scratch.master_r[..n],
        );

        // AFL/PFL: the listen bus *replaces* the monitor output. Live only — a
        // bounce renders the mix whatever the operator happens to be listening
        // to, the same rule the loudness meter follows.
        let listening = program.listening() && !self.offline;
        if listening {
            self.scratch.master_l[..n].copy_from_slice(&self.scratch.listen_l[..n]);
            self.scratch.master_r[..n].copy_from_slice(&self.scratch.listen_r[..n]);
        }

        let master_target = if program.master().mute {
            0.0
        } else {
            fader(program.master().gain_db)
        };
        // Balance, not the desk's pan law — see [`MasterPlan::pan`]. Constant
        // across the block: only the fader is smoothed, because only the fader
        // is dragged during playback.
        let (bl, br) = pan_gains(program.master().pan, PanLaw::ZeroDb);
        let rides = self.ride_master(&program, n, master_target, (bl, br));
        let measuring = !self.offline && !listening;
        let rms_coef = crate::level::rms_coef(self.cfg.sample_rate);
        for j in 0..n {
            let (target, bl, br) = match rides {
                true => {
                    let s = &self.scratch;
                    (s.auto_gain[j], s.auto_pl[j], s.auto_pr[j])
                }
                false => (master_target, bl, br),
            };
            let g = self.master_gain.next(target);
            let (l, r) = (
                self.scratch.master_l[j] * g * bl,
                self.scratch.master_r[j] * g * br,
            );
            self.scratch.master_l[j] = l;
            self.scratch.master_r[j] = r;
            if measuring {
                self.loudness.push(l, r);
            }
            // Whatever the master bus carries, listen bus included: the peak
            // meter says what is about to reach the speakers, which is the
            // question a clip light answers. Not during a bounce.
            if !self.offline {
                self.master_level.push_pair(l, r, rms_coef);
            }
        }

        self.probes.master(
            Stage::MasterOut,
            &self.scratch.master_l[..n],
            &self.scratch.master_r[..n],
        );
        if !self.offline && program.prints() {
            self.print(&program, n);
        }
        self.probes
            .finish(self.playhead, self.playing, n, self.offline);

        // What the operator hears, after the meter that measures the
        // programme: the click, then the monitor section over all of it.
        if !self.offline {
            self.refer(&program, n);
            self.render_click(&program, n);
            self.preview.mix(
                &mut self.scratch.master_l[..n],
                &mut self.scratch.master_r[..n],
            );
            self.monitor(&program, n);
        }

        self.send_out(&program, n);
        if self.playing {
            self.playhead += n as u64;
            self.song.rolled(n);
            if let Some(before) = &mut self.before {
                before.rolled(n);
            }
        }
        if (self.before.as_ref()).is_some_and(|b| b.is_over() || !self.playing) {
            self.forget_before();
        }
        if !self.offline && !self.looper.idle() {
            self.looper.end(
                &Now {
                    program: &program,
                    playhead: self.playhead - if self.playing { n as u64 } else { 0 },
                    playing: self.playing,
                },
                n,
            );
        }
        if !self.offline {
            self.join_loops();
            self.arrivals.went_on(n);
        }
        self.advance_count_in(n);
        // Before `publish_state`, so a reader never sees the playhead sitting
        // *on* the loop end — a position the transport was never really at, and
        // one a follow-the-playhead view would draw for a frame as a stutter at
        // the far edge of the loop.
        self.wrap_if_at_loop_end();
        // Input is per block and never replayed: a block the host gave no input
        // for records silence rather than the previous block again. This may
        // have been only the part of it up to where a loop came round.
        self.scratch.in_from += n;
        if self.scratch.in_from >= self.scratch.in_frames {
            (self.scratch.in_frames, self.scratch.in_from) = (0, 0);
        }

        if !self.offline {
            self.publish_state(&program);
        }
    }

    /// What the instruments outside the machine were played in this block, and the
    /// clock, on their way. They are heard with the rest of the mix, and so as late as
    /// that is.
    fn send_out(&mut self, program: &Program, n: usize) {
        let late = i64::from(program.master_arrival());
        let outside = &mut self.outside;
        if !outside.begin(self.offline) {
            // Nobody has it, or it is not a performance.
            for pc in self.cells.procs.iter_mut().flatten().filter(|pc| pc.sends) {
                pc.plugin.take_sent(&mut |_, _, _| {});
            }
            return;
        }
        let arrivals = &self.arrivals;
        let due = |at: i64| arrivals.due(at + late);
        if outside.clock {
            let block = Block {
                program,
                playhead: self.playhead,
                playing: self.playing,
                offline: false,
                frames: n,
            };
            let rate = f64::from(self.cfg.sample_rate);
            outside.tick(self.song.told_exactly(&block), n, rate, due);
        }
        for pc in self.cells.procs.iter_mut().flatten().filter(|pc| pc.sends) {
            let from = applause_midi::From::Instrument(pc.id.0);
            if std::mem::take(&mut pc.fresh) {
                outside.say(from, due(0), [0; 3], 0);
            }
            pc.plugin.take_sent(&mut |frame, data, len| {
                outside.say(from, due(i64::from(frame)), data, len);
            });
        }
    }

    /// The metronome, added to the output: a count-in's clicks while one is
    /// running, else the program's grid while the transport rolls.
    ///
    /// The voice carries over from block to block, so a click that starts
    /// near the end of one finishes in the next.
    fn render_click(&mut self, program: &Program, n: usize) {
        let mut starts = Clicks::default();
        if let Some(c) = self.counting {
            let grid = ClickSpan::new(0, c.count.period, c.count.accent_every);
            let to = c.elapsed + n as u64;
            span_clicks(&grid, c.count.len(), c.elapsed, to, &mut starts);
        } else if self.playing {
            let to = self.playhead + n as u64;
            grid_clicks(program.click(), self.playhead, to, &mut starts);
        } else if !self.looper.idle() {
            let now = Now {
                program,
                playhead: self.playhead,
                playing: false,
            };
            self.looper
                .clicks(&now, n, !program.click().is_empty(), |at, accent| {
                    starts.push(at, accent)
                });
        }
        if starts.len == 0 && !self.click.sounding() {
            return;
        }
        let rate = self.cfg.sample_rate;
        // The pairs that somebody has headphones on.
        let phones = program.nodes().iter().fold(0u16, |all, node| match node.route {
            Route::Outputs { pair, phones: true } => all | 1 << pair,
            _ => all,
        });
        let mut next = 0;
        for j in 0..n {
            while next < starts.len && starts.at[next].0 as usize == j {
                self.click.start(starts.at[next].1, program.click_level(), rate);
                next += 1;
            }
            let s = self.click.next();
            if phones == 0 || !program.monitor().click_in_phones {
                self.scratch.master_l[j] += s;
                self.scratch.master_r[j] += s;
            }
            for (pair, sides) in self.scratch.pairs.iter_mut().enumerate() {
                if phones >> (pair + 1) & 1 == 1 {
                    sides.iter_mut().for_each(|side| side[j] += s);
                }
            }
        }
    }

    /// The reference in place of the mix, where that is asked for. One goes over into the
    /// other quickly, and both go on all the time, so that it is the same bar of each.
    fn refer(&mut self, program: &Program, n: usize) {
        let target = f32::from(u8::from(program.monitor().reference));
        if (self.reference.value() - target).abs() < 1e-5 {
            self.reference.snap(target);
        }
        if target == 0.0 && self.reference.value() == 0.0 {
            return;
        }
        let s = &mut self.scratch;
        for j in 0..n {
            let g = self.reference.next(target);
            s.master_l[j] += (s.reference_l[j] - s.master_l[j]) * g;
            s.master_r[j] += (s.reference_r[j] - s.master_r[j]) * g;
        }
    }

    /// The monitor section — mono, dim, cut — over what reaches the speakers.
    fn monitor(&mut self, program: &Program, n: usize) {
        let m = program.monitor();
        let target = match (m.cut, m.dim) {
            (true, _) => 0.0,
            (false, true) => db_to_lin(DIM_DB),
            (false, false) => 1.0,
        };
        // A one-pole ramp approaches its target and never quite lands, so it
        // is settled by hand — or one press of dim would leave the section
        // running every block for the rest of the session.
        if (self.monitor_gain.value() - target).abs() < 1e-5 {
            self.monitor_gain.snap(target);
        }
        if !m.mono && target == 1.0 && self.monitor_gain.value() == 1.0 {
            return;
        }
        for j in 0..n {
            let g = self.monitor_gain.next(target);
            let (mut l, mut r) = (self.scratch.master_l[j], self.scratch.master_r[j]);
            if m.mono {
                let mid = (l + r) * 0.5;
                (l, r) = (mid, mid);
            }
            self.scratch.master_l[j] = l * g;
            self.scratch.master_r[j] = r * g;
        }
    }

    /// Push this block's transport, meters, loudness and counters into
    /// [`Shared`], where anyone may read them.
    ///
    /// Not during an offline render: a bounce has no observer, and its burst of
    /// audio would leave a live loudness reading wrong for 400 ms afterwards —
    /// the same rule the meter itself follows.
    ///
    /// A fixed number of relaxed stores per node, allocating nothing. This is
    /// the whole of "telemetry out": everything a display wants is a value the
    /// block already computed, published where a reader can sample it, rather
    /// than a message it has to be sent.
    fn publish_state(&mut self, program: &Program) {
        let map = &self.program.song().map;
        let mut step = map.step_at(self.playhead);
        // The nearest step to the last few samples of a loop is its end, where
        // the transport never is.
        if let Some((start, end)) = self.active_loop().filter(|l| self.playhead < l.1) {
            step = step.min((map.step_at(end) - 1).max(map.step_at(start)));
        }
        self.shared
            .set_transport(self.playhead, step, self.playing);
        self.tell_recording();
        self.shared.set_counters(&self.stats, program.generation());
        let (m, s, i) = self.loudness();
        self.shared.set_loudness(m, s, i);
        self.shared.set_master(&self.master_level);
        self.master_level.peak = [0.0; 2];

        let live = program.nodes().len().min(crate::live::MAX_METERS);
        for i in 0..live {
            let id = program.nodes()[i].id;
            match self.cells.nodes.get_mut(i).and_then(Option::as_mut) {
                // Drained into the meter, not copied: the peak-hold now lives
                // in the shared slot, which is the only place a reader can
                // reach, so leaving a second copy accumulating in the cell
                // would make the cell's value a lifetime maximum.
                //
                // The input's channel count is cleared too, and set again by
                // the next block that captures: a node disarmed between two
                // blocks stops reporting an input instead of freezing one.
                Some(cell) => {
                    self.shared.set_meter(i, id, &cell.level, &cell.input_level);
                    cell.level.peak = [0.0; 2];
                    cell.input_level.peak = [0.0; 2];
                    cell.input_level.channels = 0;
                }
                // A hole is a reconcile fault, already counted. Publish silence
                // rather than nothing, or the meter for a node that vanished
                // hangs at the last level it reached.
                None => {
                    let silent = crate::level::Level::default();
                    self.shared.set_meter(i, id, &silent, &silent);
                }
            }
        }
        self.shared.set_metered(live);
    }

    fn render_node(&mut self, program: &Program, i: usize, n: usize) {
        let plan = &program.nodes()[i];
        let playhead = self.playhead;
        let playing = self.playing;
        let offline = self.offline;
        let pan_law = match plan.through {
            true => PanLaw::ZeroDb,
            false => program.master().pan_law,
        };
        let listening = program.listening() && !offline;
        let afl = program.master().solo_mode == SoloMode::Afl;
        let max_in = self.cfg.max_in_channels;
        let rate = self.cfg.sample_rate;
        let rms_coef = crate::level::rms_coef(rate);

        let Cells {
            nodes,
            procs,
            forks,
        } = &mut self.cells;
        let Scratch {
            src_l,
            src_r,
            outs,
            send_l,
            send_r,
            detector,
            events,
            shaped,
            live,
            places,
            audition,
            master_l,
            master_r,
            listen_l,
            listen_r,
            reference_l,
            reference_r,
            pairs,
            input,
            in_frames,
            in_from,
            in_channels,
            capture,
            auto_gain,
            auto_mute,
            auto_pl,
            auto_pr,
            auto_width,
            auto_low,
            auto_high,
            auto_low_at,
            auto_high_at,
            auto_send,
        } = &mut self.scratch;
        // Disjoint fields of `self`, borrowed alongside the scratch: the sink
        // takes captured samples away, the ring hands closed takes to the
        // session, and `stats` counts what neither could accept.
        let sink = &mut self.capture;
        let opened = &mut self.opened;
        let closed = &mut self.closed;
        let notes = &mut self.notes;
        let param_edits = &mut self.param_edits;
        let stats = &mut self.stats;
        let song = &mut self.song;
        let captures = &mut self.captures;
        let capture_tap = self.capture_tap;
        let probes = &mut self.probes;
        let lights = &mut self.lights;
        let (heard, arrivals) = (&self.heard, &self.arrivals);
        let before = self.before.as_ref();
        let (trimming, shared) = (self.trimming, &self.shared);
        let on = probes.on(i);
        // What is left of the input, which is this block's.
        let (in_frames, in_channels) = (*in_frames - *in_from, *in_channels);
        let input = &input[*in_from * in_channels..];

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
        let deck = match offline {
            true => None,
            false => self.looper.on(i),
        };
        let cell = nodes[i].as_mut().expect("checked above");
        if plan.capture.is_some() && !offline {
            extend_capped(events, live);
            cell.down.hear(events);
        } else {
            // Disarmed with keys down: their ends still come here.
            if !offline {
                cell.down.ends(live, events);
            }
            if let Some(k) = deck {
                let now = Now {
                    program,
                    playhead,
                    playing,
                };
                self.looper.pass(k, &now, live, events);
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
        for (_, ev) in audition.iter().filter(|(node, _)| *node == plan.id) {
            if events.len() == events.capacity() {
                break;
            }
            events.push(*ev);
        }
        // The loops, before the timeline: where one is heard, the track's own
        // clips are not.
        let mut hush = Hush::default();
        if let Some(k) = deck {
            let cell = nodes[i].as_mut().expect("checked above");
            let hears = plan.capture.as_ref().is_some_and(|c| !c.midi && c.monitor);
            hush = self.looper.run(
                k,
                &Now {
                    program,
                    playhead,
                    playing,
                },
                &looper::Input {
                    samples: input,
                    frames: in_frames.min(n),
                    channels: in_channels,
                    live,
                },
                hears,
                &mut cell.l[..n],
                &mut cell.r[..n],
            );
        }
        if playing {
            let hushed = self.preview.silences(plan.id);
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
        self.preview.merge(plan.id, events);
        let cell = nodes[i].as_mut().expect("checked above");
        if cell.owed.any() {
            end_notes(events, std::mem::take(&mut cell.owed), 0);
        }
        if deck.is_some() {
            // What the timeline has sounding ends where the loop begins.
            if hush.to > hush.from {
                end_notes(events, std::mem::take(&mut cell.sounding), hush.from as u32);
            }
            merge_in_order(events, self.looper.notes());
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
                let recording = playing && heard.on() && !cap.takes.is_empty();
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
            let under = match deck {
                Some(_) => &self.looper.clips()[..n],
                None => &[][..],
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
            if cell.take.is_some() {
                end_take(sink, closed, stats, cell);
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
        if let (Some(cap), false) = (&plan.capture, offline) {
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
                    let (gl, gr) = match trimming {
                        true => (shared.input_trim(cl as usize), shared.input_trim(cr as usize)),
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
            probes.take(&on, Stage::Arriving, &cell.l[..n], &cell.r[..n]);
            if plan.trim != 1.0 {
                louder(&mut cell.l[..n], plan.trim, 1.0);
                louder(&mut cell.r[..n], plan.trim, 1.0);
            }
            probes.take(&on, Stage::Input, &cell.l[..n], &cell.r[..n]);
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
                    probes.take(&on, Stage::Part(k, part), &cell.l[..n], &cell.r[..n]);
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
                    probes.take(&on, Stage::After(k), &cell.l[..n], &cell.r[..n]);
                    continue;
                }
            };
            let pi = plan.chain[k] as usize;
            let pplan = program.procs()[pi];
            if k < shapers {
                // Between one of those and the next, the sound is as it was.
                if let Some(cell) = nodes[i].as_ref() {
                    probes.take(&on, Stage::After(k as u32), &cell.l[..n], &cell.r[..n]);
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
                    probes.take(&on, Stage::After(k as u32), &cell.l[..n], &cell.r[..n]);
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
            // Borrowed anew: what goes elsewhere went to other nodes.
            let Some(cell) = nodes[i].as_mut() else {
                return;
            };
            probes.take(&on, Stage::After(k as u32), &cell.l[..n], &cell.r[..n]);

            // What the plugin moved *by itself* while it ran, on its way to the
            // session — see [`ParamEdit`]. Immediately after the call that can
            // produce one, and for every plugin rather than only the ones with
            // an editor open, because the engine has no idea which those are.
            let proc = pplan.id;
            pc.plugin.take_param_edits(&mut |param, value| {
                if param_edits.push(ParamEdit { proc, param, value }).is_err() {
                    stats.param_edits_dropped += 1;
                }
            });
        }

        let Some(cell) = nodes[i].as_mut() else {
            return;
        };

        // The chain ends here for whoever takes it away to come back as a
        // recording: the shelves are the strip's, and will be there still.
        if offline && capture_tap == Tap::PreFader {
            capture_into(captures, plan.id, &cell.l[..n], &cell.r[..n]);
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
            send_l[..n].copy_from_slice(&cell.l[..n]);
            send_r[..n].copy_from_slice(&cell.r[..n]);
            if mute_lane {
                // An automated mute shuts what the button shuts.
                for j in 0..n {
                    send_l[j] *= auto_mute[j];
                    send_r[j] *= auto_mute[j];
                }
            }
            cell.lines.pre.feed(plan.lines.pre, [&send_l[..n], &send_r[..n]]);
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

        // PFL taps here: post-FX, pre-fader, so what you hear is the channel's
        // raw level regardless of where its fader sits. Summed straight into
        // the listen bus — a bus is a sum, and a sum doesn't need its addends
        // kept.
        if listening && !afl && plan.listen {
            let cell = nodes[i].as_ref().expect("checked above");
            add(&mut listen_l[..n], &cell.l[..n]);
            add(&mut listen_r[..n], &cell.r[..n]);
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
            add(&mut listen_l[..n], &cell.l[..n]);
            add(&mut listen_r[..n], &cell.r[..n]);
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

        send_l[..n].copy_from_slice(&cell.l[..n]);
        send_r[..n].copy_from_slice(&cell.r[..n]);
        if offline && capture_tap == Tap::PostFader {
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

    /// **What nodes print** — see [`CaptureSpec::print`](crate::program::CaptureSpec::print).
    ///
    /// After every node and the master have been rendered, because what is
    /// printed may be made after the node that records it: a track that feeds
    /// a bus can print that bus. Each buffer still holds what its node handed
    /// on in this block, after the fader and the wait.
    ///
    /// The take goes where the song was when the sound was made:
    /// [`Print::late`](crate::program::Print) samples ago.
    fn print(&mut self, program: &Program, n: usize) {
        let rms_coef = crate::level::rms_coef(self.cfg.sample_rate);
        // As loud as it has to be for the take, played from a track panned to
        // the middle with its fader at rest, to be what was printed: the
        // middle of the pan law taken off again.
        let lift = 1.0 / pan_gains(0.0, program.master().pan_law).0.max(1e-6);
        for i in 0..program.nodes().len() {
            let plan = &program.nodes()[i];
            let (Some(cap), Some(print)) = (&plan.capture, plan.print) else {
                continue;
            };
            // The pair, side by side as the capture ring takes them.
            let pair = &mut self.scratch.capture[..2 * n];
            match print.node {
                None => {
                    let (l, r) = (&self.scratch.master_l[..n], &self.scratch.master_r[..n]);
                    for j in 0..n {
                        pair[2 * j] = l[j] * lift;
                        pair[2 * j + 1] = r[j] * lift;
                    }
                }
                Some(from) => match self.cells.nodes.get(from as usize) {
                    Some(Some(cell)) => {
                        for j in 0..n {
                            pair[2 * j] = cell.l[j] * lift;
                            pair[2 * j + 1] = cell.r[j] * lift;
                        }
                    }
                    _ => pair.fill(0.0),
                },
            }
            let Some(cell) = self.cells.nodes[i].as_mut() else {
                continue;
            };
            cell.input_level.channels = 2;
            for j in 0..n {
                cell.input_level.push(0, pair[2 * j], rms_coef);
                cell.input_level.push(1, pair[2 * j + 1], rms_coef);
            }
            let pieces = self.heard.ago(print.late, n);
            for piece in pieces.iter().flat_map(|p| p.punched(cap.from, cap.until)) {
                steer_take(
                    cell,
                    cap,
                    &piece,
                    (2, print.late > 0),
                    &mut self.capture,
                    &mut self.opened,
                    &mut self.closed,
                    &mut self.stats,
                );
                let Some(open) = cell.take.as_mut() else {
                    continue;
                };
                let at = 2 * piece.from..2 * (piece.from + piece.len);
                let accepted = self.capture.push_frames(open.id, &pair[at], 2) / 2;
                open.frames += accepted as u64;
                let missed = (piece.len - accepted) as u64;
                open.dropped += missed;
                self.stats.capture_dropped += missed;
            }
        }
    }

    /// End every take in progress — on stop, on a locate, on a loop wrap. One of
    /// something that arrives late ends when the last of it has.
    fn close_all_takes(&mut self) {
        self.heard.cut();
        self.end_takes(|take| !take.late);
    }

    fn tell_recording(&mut self) {
        let mut cells = self.cells.nodes.iter().flatten();
        self.shared
            .set_recording(cells.any(|cell| cell.take.is_some()));
    }

    /// End the takes in progress that `which` picks, as they are.
    fn end_takes(&mut self, which: impl Fn(&OpenTake) -> bool) {
        for cell in self.cells.nodes.iter_mut().flatten() {
            if cell.take.as_ref().is_some_and(&which) {
                end_take(&mut self.capture, &mut self.closed, &mut self.stats, cell);
            }
        }
    }

    /// Apply at most one queued program update.
    fn pump_update(&mut self) {
        if self.updates.is_empty() {
            return;
        }
        // The song as it was before the last one is still heard. It is gone in
        // a block or two.
        if self.before.is_some() {
            return;
        }
        // Check for somewhere to put the old graph *before* taking the update
        // off the ring. A swap that can't retire its orphans would have to
        // drop them here, and dropping a plugin on the audio thread is the one
        // thing this design exists to prevent. Leaving the update queued costs
        // a block.
        if !self.disposal.has_room() {
            self.stats.deferred += 1;
            return;
        }
        let Ok(mut update) = self.updates.pop() else {
            return;
        };
        // A node the incoming program doesn't contain is about to have its cell
        // retired. Close its take first: otherwise the recording goes to the
        // disposal thread along with the cell, and the capture worker holds a
        // partial buffer for a take that will never be ended.
        //
        // The scan is bounded by the node count, like the merge that follows,
        // and `take.is_some()` is false for every node in a session that isn't
        // recording.
        for cell in self.cells.nodes.iter_mut().flatten() {
            if cell.take.is_some()
                && update
                    .program
                    .nodes()
                    .binary_search_by_key(&cell.id, |n| n.id)
                    .is_err()
            {
                end_take(&mut self.capture, &mut self.closed, &mut self.stats, cell);
            }
        }
        // A node that goes on but comes with a new cell (its delay line had to
        // grow) goes on in the middle of what it was doing: the take it is
        // writing and which is next, and the notes it owes an end to.
        for new in update.cells.nodes.iter_mut().flatten() {
            let Some(i) = self.program.node_index(new.id) else {
                continue;
            };
            if let Some(old) = self.cells.nodes.get_mut(i).and_then(Option::as_mut) {
                new.take = old.take.take();
                new.last_take = old.last_take;
                new.played_to = old.played_to;
                new.sounding = old.sounding;
                new.owed = old.owed;
                new.shaped_by = old.shaped_by;
                std::mem::swap(&mut new.tuner, &mut old.tuner);
                std::mem::swap(&mut new.down, &mut old.down);
            }
        }
        let was = self.playhead;
        self.playhead = self.keeping_time(&update.program);
        let retimed = self.playhead != was;
        let over = self.playing && (retimed || jumps(&self.program, &update.program, was));
        let before = (over || !self.looper.idle()).then(|| Arc::clone(&self.program));
        let swap = reconcile(
            &mut self.program,
            &mut self.cells,
            update.program,
            update.cells,
            self.playhead,
            &mut self.disposal,
        );
        if swap.procs_added > 0 {
            // One that has just come has been told of nothing.
            for cell in self.cells.nodes.iter_mut().flatten() {
                cell.programs = Default::default();
            }
            self.tell_again();
        }
        self.stats.swaps += 1;
        self.stats.faults += swap.faults as u64;
        self.stats.last_swap = swap;
        self.probes.rewire();
        // A note the old song had sounding and the new one does not (its clip
        // deleted, muted, cut short or moved, the tempo changed under it) has
        // no end left ahead of the cursor, and would sound for ever.
        let nodes = self.program.nodes().iter();
        for (plan, cell) in nodes.zip(self.cells.nodes.iter_mut()) {
            if let Some(cell) = cell {
                let gone = cell.sounding.without(&plan.held_before(self.playhead));
                cell.owed.add(&gone);
                cell.sounding = cell.sounding.without(&gone);
            }
        }
        if let Some(before) = before {
            let at = |program, playhead| Now {
                program,
                playhead,
                playing: self.playing && !self.offline,
            };
            self.looper
                .swapped(&at(&before, was), &at(&self.program, self.playhead));
            if over {
                self.before = Some(Before::new(before, was));
                return;
            }
            // The disposal thread may have let go of its own already.
            self.let_go(before);
        }
    }

    /// Where the transport is to be in `next`: at the same place in the music,
    /// which a change of tempo puts on another sample.
    ///
    /// Under a take the song goes on by the clock instead, tempo or no tempo:
    /// what is being recorded has no gaps, and where it is filed is counted from
    /// where it began.
    fn keeping_time(&self, next: &Program) -> u64 {
        let (was, is) = (&self.program.song().map, &next.song().map);
        let told = next.generation() <= self.placed_in;
        let recording = || (self.cells.nodes.iter().flatten()).any(|c| c.take.is_some());
        if told || is.agrees_at(was, self.playhead) || !is.same_rate(was) || recording() {
            return self.playhead;
        }
        let to = is.sample_from(was, self.playhead);
        // The loop end is rounded to a sample in its own way, and where steps
        // of the grid are a sample apart there is none between two of them. So
        // it can come out a sample on the other side of the end, and a song
        // that was in its loop would leave it.
        match (self.program.loop_region(), next.loop_region()) {
            (Some((_, old)), Some((_, end))) if to.abs_diff(end) <= 1 => {
                match self.playhead < old {
                    true => to.min(end - 1),
                    false => to.max(end),
                }
            }
            _ => to,
        }
    }

    /// Stop hearing the song as it was.
    fn forget_before(&mut self) {
        if !self.disposal.has_room() {
            return;
        }
        if let Some(before) = self.before.take() {
            self.let_go(before.program);
        }
    }

    /// Have a program dropped somewhere else than here.
    fn let_go(&mut self, program: Arc<Program>) {
        self.disposal.retire(crate::retire::Retired {
            program: Some(program),
            cells: Cells::empty(),
        });
    }
}

/// Open, carry or close this node's recording pass.
///
/// The same decision for both kinds of take, which is why it is one function:
/// what a pass records differs, *when* it runs does not. `piece` is how the song
/// stood when what is coming in was played, which is what decides; it is cut
/// where the song punches in and out, so a pass is exactly as long as it was
/// asked to be.
///
/// A free function rather than a method because every caller already holds a
/// `&mut NodeCell` out of the cell array, and re-acquiring it through `self`
/// would need the array borrow released first.
#[allow(clippy::too_many_arguments)]
fn steer_take(
    cell: &mut crate::state::NodeCell,
    cap: &crate::program::CaptureSpec,
    piece: &Piece,
    (channels, late): (u32, bool),
    sink: &mut CaptureSink<TakeId>,
    opened: &mut Producer<(NodeId, OpenTake)>,
    closed: &mut Producer<ClosedTake>,
    stats: &mut Stats,
) {
    if piece.fresh && cell.take.is_some() {
        end_take(sink, closed, stats, cell);
    }
    // Which take does the plan expect this node to be writing?
    //
    // Asked of the ids and never of a place in the list, which the *plan* owns
    // and replaces. The running one still in it means the plan knows this take
    // (carry on), so the constant recompiles of an ordinary editing session
    // don't split a recording. Gone from it means the plan has moved on, so
    // close the pass and start the new list from its beginning.
    if cell.take.is_some_and(|open| !cap.takes.contains(&open.id)) {
        end_take(sink, closed, stats, cell);
    }
    let expected = match cell.take {
        Some(open) => Some(open.id),
        None => {
            let ended = |t: &TakeId| Some(*t) == cell.last_take;
            let next = cap.takes.iter().position(ended).map_or(0, |k| k + 1);
            cap.takes.get(next).copied()
        }
    };
    let playhead = piece.playhead;
    let inside = playhead >= cap.from && playhead < cap.until;
    let want = piece.playing && inside && expected.is_some();
    if !want {
        if cell.take.is_some() {
            end_take(sink, closed, stats, cell);
        }
    } else if cell.take.is_none() {
        let take = OpenTake {
            id: expected.expect("want implies an expected take"),
            start: playhead,
            frames: 0,
            dropped: 0,
            channels,
            midi: cap.midi,
            late,
        };
        cell.take = Some(take);
        // Only for it to be seen. With no room to say so it is recorded unseen.
        let _ = opened.push((cell.id, take));
    }
}

/// Close a node's take: tell the worker to assemble it, tell the session where
/// it belongs, and step to the next take id.
fn end_take(
    sink: &mut CaptureSink<TakeId>,
    closed: &mut Producer<ClosedTake>,
    stats: &mut Stats,
    cell: &mut crate::state::NodeCell,
) {
    let Some(take) = cell.take.take() else { return };
    // Step on even if the pass can't be delivered: reusing the id would file
    // the next one under a name the session may already have been told about.
    cell.last_take = Some(take.id);
    if take.midi {
        crate::noted::ended(sink, &take);
    }
    // A MIDI pass has no samples in flight and therefore no worker to tell.
    // Asking the sink to close a take it never saw would be harmless, but it
    // would also be the one place where a lost control slot could throw away a
    // recording that was never at risk.
    if !take.midi && !sink.end_take(take.id) {
        // The worker will never assemble this take, so reporting its metadata
        // would leave the session holding half a recording forever, waiting for
        // audio that isn't coming. Count it lost instead.
        stats.takes_lost += 1;
        return;
    }
    if closed
        .push(ClosedTake {
            node: cell.id,
            take,
        })
        .is_err()
    {
        stats.takes_lost += 1;
    }
}

/// Where an offline render takes a node's own signal from — see
/// [`Offline::capture`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    /// After the processor chain and before the fader: a track's source and
    /// inserts, which is what a freeze bakes.
    PreFader,
    /// The node's output as it is routed: after its fader, its pan and its
    /// plugin-delay alignment, which is what a stem is.
    PostFader,
}

/// One node's signal, captured during an offline render.
#[derive(Clone, Debug, PartialEq)]
pub struct Captured {
    pub node: NodeId,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

/// An offline render under way: begun by [`Engine::offline`], advanced a
/// chunk at a time by [`render`](Self::render), and ended when dropped, which
/// puts the transport back as it was.
///
/// Chunked so a render too long to hold can be written as it goes. The
/// engine's state carries from one chunk to the next exactly as it does across
/// device callbacks, so two chunks are the same render as one.
pub struct Offline<'a> {
    engine: &'a mut Engine,
    was_playing: bool,
    counting: Option<Counting>,
    /// Each capture's length before the block being rendered — see `render`.
    before: Vec<usize>,
    /// What a client was listening to, put by until this is over.
    live: Option<Box<crate::probe::Bank>>,
    /// Called after every block. See [`after_each_block`](Self::after_each_block).
    after: Option<&'a mut dyn FnMut()>,
}

impl<'a> Offline<'a> {
    /// Do this after every block before going on to the next: for whoever has to
    /// wait for what a plugin works out on a thread of its own, which a render
    /// faster than the clock would outrun.
    pub fn after_each_block(&mut self, does: &'a mut dyn FnMut()) {
        self.after = Some(does);
    }

    /// From the next chunk on, also capture each of `nodes` at `tap`.
    ///
    /// Every capture comes back as long as the render: a node the program
    /// does not hold is captured as silence, rather than as a shorter buffer
    /// that would put everything after it early.
    pub fn capture(&mut self, tap: Tap, nodes: &[NodeId]) {
        self.engine.capture_tap = tap;
        self.engine.captures = nodes
            .iter()
            .map(|&node| Captured {
                node,
                l: Vec::new(),
                r: Vec::new(),
            })
            .collect();
        self.before = vec![0; nodes.len()];
    }

    /// Whether somebody has started playing a keyboard meanwhile: their notes
    /// are waiting, and are not heard until this is over.
    pub fn interrupted(&self) -> bool {
        self.engine
            .midi_in
            .as_ref()
            .is_some_and(|rx| !rx.is_empty())
    }

    /// What has been captured since the captures were last emptied. A caller
    /// writing as it goes takes the samples out and leaves the buffers empty.
    pub fn captures(&mut self) -> &mut [Captured] {
        &mut self.engine.captures
    }

    /// From the next chunk on, keep the signal at each of `points` as well:
    /// what a client would hear of a render in real time, without the holes.
    /// Not lined up with each other — see [`Probed::lag`].
    pub fn probe(&mut self, points: &[ProbePoint]) {
        let bank = crate::probe::keeping(points, &self.engine.cfg);
        self.engine.probes.swap(Some(bank));
    }

    /// What the probes have kept since they were last emptied, by a caller
    /// that takes the samples out as it goes.
    pub fn probed(&mut self) -> &mut [Probed] {
        self.engine.probes.kept()
    }

    /// Render the next `frames` samples, appending the mix to `l`/`r` and each
    /// capture to its own buffers.
    ///
    /// Chunks that are whole multiples of [`Config::max_block`] add up to
    /// exactly the render one piece would be. A chunk that splits a block can
    /// be a different render — a sidechain is a block behind its key, and a
    /// plugin may care how its audio was cut — so a caller writing as it goes
    /// should size its chunks in blocks. Automation is not one of the reasons:
    /// it is read by position, whatever the blocks are.
    pub fn render(&mut self, frames: u64, l: &mut Vec<f32>, r: &mut Vec<f32>) {
        let e = &mut *self.engine;
        let mut done = 0u64;
        while done < frames {
            e.take_update();
            // Always `want`: `active_loop` is `None` while offline. One guard
            // in one place beats an `if !offline` at every call site.
            let n = e.cap_to_loop(((frames - done) as usize).min(e.cfg.max_block));
            let n = e.cap_to_control(n);
            for (b, c) in self.before.iter_mut().zip(&e.captures) {
                *b = c.l.len();
            }
            e.render_block_into_master(n);
            l.extend_from_slice(&e.scratch.master_l[..n]);
            r.extend_from_slice(&e.scratch.master_r[..n]);
            for (b, c) in self.before.iter().zip(&mut e.captures) {
                c.l.resize(b + n, 0.0);
                c.r.resize(b + n, 0.0);
            }
            if let Some(after) = &mut self.after {
                after();
            }
            done += n as u64;
        }
    }
}

impl Drop for Offline<'_> {
    fn drop(&mut self) {
        let e = &mut *self.engine;
        e.offline = false;
        e.playing = self.was_playing;
        e.counting = self.counting.take();
        e.captures = Vec::new();
        e.probes.swap(self.live.take());
    }
}

/// How far behind a moving target the fader's ramp runs, in samples: the time
/// constant of a one-pole whose coefficient is [`GAIN_SMOOTH`].
const GAIN_LAG: u64 = 99;

/// The lanes on a node's two shelves, in the order it has them.
const SHELVES: [AutoTarget; 2] = [AutoTarget::LowShelf, AutoTarget::HighShelf];

const CORNERS: [AutoTarget; 2] = [AutoTarget::LowShelfHz, AutoTarget::HighShelfHz];

/// Take a control to `to`, a value a sample into `row`, or along with its lane
/// where that has written the row. Says whether it is standing there with no
/// lane to move it.
fn glide(at: &mut Smoother, to: f32, lane: bool, row: &mut [f32]) -> bool {
    if lane {
        at.snap(row[row.len() - 1]);
        false
    } else if at.at_rest(to).is_some() {
        at.snap(to);
        spread(row, to);
        true
    } else {
        row.iter_mut().for_each(|x| *x = at.next(to));
        false
    }
}

/// A shelf's lane as what its end of the spectrum is multiplied by.
fn shelf_gain(db: f64) -> f32 {
    db_to_lin(db as f32)
}

/// What an automated mute lets through: nothing from a half up.
fn unmuted(v: f64) -> f32 {
    if v >= 0.5 {
        0.0
    } else {
        1.0
    }
}

/// What a lane on a fader, a pan or a width is for one block.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lane {
    /// There is none: the control's own value stands.
    None,
    /// It holds one value for the whole block: a gain or a width (twice), or a pan's
    /// two sides.
    Still(f32, f32),
    /// It moves, and its row has been written.
    Row,
}

/// Where a send's lane shuts the send: the bottom of its range. A send has no
/// −∞ of its own, and a throw has to be able to close.
const SEND_FLOOR_DB: f64 = -60.0;

/// A fader this far down, or further, is off: nothing at all, and not a
/// hundred decibels of very little. Six below [`FADER_OFF_DB`], so that a
/// fader at the bottom of its travel under a group pushed all the way up is
/// still off. Nothing a project made before the bottom of a fader meant
/// silence can ask for less than −60.
const FADER_SILENT_DB: f32 = FADER_OFF_DB + 6.0;

/// Where the bottom of a fader's travel is: see [`fader`].
pub const FADER_OFF_DB: f32 = -100.0;

/// A fader's decibels as what the signal is multiplied by.
#[inline]
pub fn fader(db: f32) -> f32 {
    if db <= FADER_SILENT_DB {
        0.0
    } else {
        db_to_lin(db)
    }
}

/// Send `k`'s level across the block, a gain a sample, into `out`, if a lane
/// drives it. `false` (and `out` untouched) if none does.
fn send_level(
    plan: &crate::program::NodePlan,
    k: usize,
    playhead: u64,
    playing: bool,
    out: &mut [f32],
) -> bool {
    let lane = plan
        .automation
        .iter()
        .find(|l| l.target == AutoTarget::Send(k as u32) && !l.points.is_empty());
    let Some(lane) = lane else {
        return false;
    };
    let late = u64::from(plan.arrival + plan.spent + plan.sends[k].wait);
    let (at, rolls) = (playhead.saturating_sub(late), playing && playhead >= late);
    fill(&lane.points, at, rolls, out, |db| {
        if db <= SEND_FLOOR_DB {
            0.0
        } else {
            db_to_lin(db as f32)
        }
    });
    true
}

/// Add `from` to what there is.
fn add(to: &mut [f32], from: &[f32]) {
    to.iter_mut().zip(from).for_each(|(to, x)| *to += x);
}

/// Add `from` to what there is, `gain` times as loud.
fn add_by(to: &mut [f32], from: &[f32], gain: f32) {
    to.iter_mut().zip(from).for_each(|(to, x)| *to += x * gain);
}

/// Make it `gain` times as loud, and that `side` times.
fn louder(x: &mut [f32], gain: f32, side: f32) {
    x.iter_mut().for_each(|x| *x = *x * gain * side);
}

/// What is different between the sides, `width` of it at each sample: none of
/// it is mono, and all of it as it was.
fn widen((l, r): (&mut [f32], &mut [f32]), mut width: impl FnMut(usize) -> f32) {
    for (j, (l, r)) in l.iter_mut().zip(r).enumerate() {
        let (mid, side) = ((*l + *r) * 0.5, (*l - *r) * 0.5 * width(j));
        (*l, *r) = (mid + side, mid - side);
    }
}

/// Both channels as one.
fn middle(to: &mut [f32], l: &[f32], r: &[f32]) {
    let both = l.iter().zip(r);
    to.iter_mut()
        .zip(both)
        .for_each(|(to, (l, r))| *to = (l + r) * 0.5);
}

/// Append one block of a node's signal to its capture, if it has one.
fn capture_into(captures: &mut [Captured], node: NodeId, l: &[f32], r: &[f32]) {
    if let Some(c) = captures.iter_mut().find(|c| c.node == node) {
        c.l.extend_from_slice(l);
        c.r.extend_from_slice(r);
    }
}

/// A count-in under way.
#[derive(Clone, Copy, Debug)]
struct Counting {
    count: CountIn,
    /// Samples of it already played.
    elapsed: u64,
}

/// Clicks that start inside one chunk — far more than any tempo puts into
/// `max_block` samples. Any past it are dropped, never allocated for.
const MAX_CLICKS: usize = 8;

#[derive(Default)]
struct Clicks {
    at: [(u32, bool); MAX_CLICKS],
    len: usize,
}

impl Clicks {
    fn push(&mut self, offset: u32, accent: bool) {
        if self.len < MAX_CLICKS {
            self.at[self.len] = (offset, accent);
            self.len += 1;
        }
    }
}

/// Every click the grid puts in `[from, to)`, as offsets from `from`.
fn grid_clicks(spans: &[ClickSpan], from: u64, to: u64, out: &mut Clicks) {
    let first = spans.partition_point(|s| s.start <= from).saturating_sub(1);
    for (i, span) in spans.iter().enumerate().skip(first) {
        if span.start >= to {
            break;
        }
        let until = spans.get(i + 1).map_or(u64::MAX, |s| s.start);
        span_clicks(span, until, from, to, out);
    }
}

/// Every click of one span in `[from, to)`, as offsets from `from`, where the
/// span itself ends at `until`.
fn span_clicks(span: &ClickSpan, until: u64, from: u64, to: u64, out: &mut Clicks) {
    let (lo, hi) = (from.max(span.start), to.min(until));
    if lo >= hi {
        return;
    }
    let first = span.start as f64 + span.phase;
    let at = |k: u64| (first + k as f64 * span.period).round() as u64;
    // The first beat at or after `lo`: estimated, then corrected for rounding.
    let mut k = ((lo as f64 - first) / span.period).ceil().max(0.0) as u64;
    while k > 0 && at(k - 1) >= lo {
        k -= 1;
    }
    while at(k) < lo {
        k += 1;
    }
    while at(k) < hi {
        out.push(
            (at(k) - from) as u32,
            (k + u64::from(span.beat)).is_multiple_of(u64::from(span.accent_every)),
        );
        k += 1;
    }
}

/// The metronome's one voice: a short decaying sine, an octave up on the bar
/// so the downbeat can be told apart without counting.
#[derive(Clone, Copy, Debug, Default)]
struct ClickVoice {
    phase: f32,
    step: f32,
    env: f32,
    decay: f32,
    left: u32,
}

impl ClickVoice {
    fn start(&mut self, accent: bool, loud: f32, rate: f32) {
        let (freq, level) = match accent {
            true => (1760.0, 0.4),
            false => (880.0, 0.25),
        };
        self.phase = 0.0;
        self.step = std::f32::consts::TAU * freq / rate;
        self.env = level * loud;
        // A 10 ms decay, cut off after 50 ms, by which point it is 43 dB down.
        self.decay = (-1.0 / (0.010 * rate)).exp();
        self.left = (0.050 * rate) as u32;
    }

    fn sounding(&self) -> bool {
        self.left > 0
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.left == 0 {
            return 0.0;
        }
        let s = self.phase.sin() * self.env;
        self.phase = (self.phase + self.step) % std::f32::consts::TAU;
        self.env *= self.decay;
        self.left -= 1;
        s
    }
}

/// One channel-voice message, decoded.
///
/// Two things here are easy to get wrong:
///
/// * **A note-on with velocity 0 is a note-off.** Controllers send it constantly
///   — it is how running status keeps a stream of one status byte — and a host
///   that takes it literally leaves every note held down forever.
/// * **Pitch bend is little-endian 14-bit**, LSB first, centred at 8192.
///
/// Everything the switch does not name is dropped rather than guessed at. A note
/// keeps the channel it was played on.
/// A message from a keyboard as the event an instrument is handed, or `None`
/// for one that means nothing here. What the engine makes of live input, for
/// whoever reads the same messages out of a [`crate::memory::Memory`].
pub fn decode_live(m: &applause_midi::RawMidi) -> Option<NoteEvent> {
    decode(m)
}

/// How fast the key came up that `m` lets go, for before the end of its note. A
/// keyboard that cannot tell says 64, or nothing.
pub fn lift_of(m: &applause_midi::RawMidi) -> Option<NoteEvent> {
    let (d1, d2) = (m.data[1] & 0x7f, m.data[2] & 0x7f);
    let says = m.len >= 3 && m.data[0] & 0xF0 == 0x80 && !matches!(d2, 0 | 64);
    says.then(|| NoteEvent::Lift {
        frame: 0,
        pitch: d1,
        velocity: d2 as f32 / 127.0,
        channel: m.data[0] & 0x0F,
    })
}

fn decode(m: &applause_midi::RawMidi) -> Option<NoteEvent> {
    if m.len == 0 {
        return None;
    }
    // What a finger does to its own note. See [`applause_midi::mpe`].
    if let Some((pitch, value)) = lean::is_bent(m) {
        let which = NoteExpr::Tuning;
        return Some(NoteEvent::Expression { frame: 0, pitch, which, value });
    }
    if let Some((pitch, by)) = lean::is_slid(m) {
        let (which, value) = (NoteExpr::Modulation, by as f32 / 127.0);
        return Some(NoteEvent::Expression { frame: 0, pitch, which, value });
    }
    let (d1, d2) = (m.data[1] & 0x7f, m.data[2] & 0x7f);
    let channel = m.data[0] & 0x0F;
    match m.data[0] & 0xF0 {
        0x90 if d2 > 0 => Some(NoteEvent::On {
            frame: 0,
            pitch: d1,
            velocity: d2 as f32 / 127.0,
            channel,
        }),
        0x80 | 0x90 => Some(NoteEvent::Off {
            frame: 0,
            pitch: d1,
            channel,
        }),
        // Leaning on one key, on a keyboard that knows which.
        0xA0 => Some(NoteEvent::Expression {
            frame: 0,
            pitch: d1,
            which: NoteExpr::Pressure,
            value: d2 as f32 / 127.0,
        }),
        0xB0 => Some(NoteEvent::Cc {
            frame: 0,
            controller: d1,
            value: d2,
            channel,
        }),
        0xE0 => Some(NoteEvent::PitchBend {
            frame: 0,
            value: (((d2 as i16) << 7) | d1 as i16) - 8192,
            channel,
        }),
        0xC0 => Some(NoteEvent::ProgramChange {
            frame: 0,
            program: d1,
            channel,
        }),
        0xD0 => Some(NoteEvent::ChannelPressure {
            frame: 0,
            value: d1,
            channel,
        }),
        _ => None,
    }
}

/// Count `ev` if it is a press, and say whether it was of a button, which is
/// not for an instrument. Nor is letting go of one. `held` is the keys held
/// down that are buttons, and the controllers held down that were played.
fn is_button(shared: &Shared, held: &mut [u128; 2], ev: &NoteEvent) -> bool {
    match *ev {
        NoteEvent::On { pitch, velocity, .. } => {
            let button = shared.press(Trigger::Note(pitch));
            shared.strike(pitch, velocity.max(1.0 / 127.0));
            let bit = 1 << (pitch & 127);
            held[0] = held[0] & !bit | if button { bit } else { 0 };
            button
        }
        // One that became a button while it was held was played, and its note
        // has to end.
        NoteEvent::Off { pitch, .. } => {
            shared.strike(pitch, 0.0);
            let bit = 1 << (pitch & 127);
            let was = held[0] & bit != 0;
            held[0] &= !bit;
            was
        }
        // Likewise a pedal: held down when it became a button, it has to come
        // up, or every note after it is held for good.
        NoteEvent::Cc {
            controller, value, ..
        } => {
            let bit = 1 << (controller & 127);
            let down = value >= 64;
            let button = match down {
                true => shared.press(Trigger::Cc(controller)),
                false => shared.is_button(Trigger::Cc(controller)) && held[1] & bit == 0,
            };
            match (down, button) {
                (true, false) => held[1] |= bit,
                (true, true) => {}
                (false, _) => held[1] &= !bit,
            }
            button
        }
        _ => false,
    }
}

/// Append what fits and drop the rest, so a shared scratch is never grown on
/// the audio thread.
///
/// The cap here cannot currently bind — the drain already stops at the same
/// capacity, and live events are merged into an event list that has just been
/// cleared. It stays because it is the *second* line of defence and the first
/// one is an ordering: the day something fills `events` before this runs, an
/// unbounded `extend_from_slice` would allocate in the callback and nothing
/// would say so. No test can catch its removal today, and that is recorded
/// rather than papered over.
#[inline]
fn extend_capped(scratch: &mut Vec<NoteEvent>, src: &[NoteEvent]) {
    let room = scratch.capacity() - scratch.len();
    scratch.extend_from_slice(&src[..src.len().min(room)]);
}

/// Put `more`, which is in order, into `events`, which is too, as far as there
/// is room. On one frame what ends goes before what begins.
fn merge_in_order(events: &mut Vec<NoteEvent>, more: &[NoteEvent]) {
    let ends = |ev: &NoteEvent| matches!(ev, NoteEvent::Off { .. } | NoteEvent::Lift { .. });
    let key = |ev: &NoteEvent| (ev.frame(), !ends(ev));
    let mut from = 0;
    for ev in more {
        if events.len() == events.capacity() {
            return;
        }
        from += events[from..].partition_point(|e| key(e) <= key(ev));
        events.insert(from, *ev);
    }
}

/// End every key in `which` on `frame`.
fn end_notes(events: &mut Vec<NoteEvent>, which: Keys, frame: u32) {
    for end in which.ends(frame) {
        merge_in_order(events, &[end]);
    }
}
