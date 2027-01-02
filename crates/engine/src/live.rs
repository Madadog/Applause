//! **The two wires to a running engine** — one in, one out.
//!
//! While the engine is owned by a session it is just an object: transport is a
//! method call and the playhead is a getter. Put it in a device callback and
//! neither works, because the engine is now on a thread that must not block and
//! the session is on one that must not touch it. Everything between them has to
//! travel, and there are exactly two shapes of traffic:
//!
//! | | | |
//! |---|---|---|
//! | session → engine | [`Control`] | a ring — messages, ordered, never lost silently |
//! | engine → session | [`Shared`] | atomics — the *latest* value, sampled at will |
//!
//! The split is not stylistic. "Start playing" is an **event**: dropping it or
//! applying it twice is wrong. "The playhead is at 91 232" is a **value**: a
//! reader that missed the last ten is not behind, it is merely reading now.
//! Sending values over a ring makes a UI that stops repainting into a producer
//! stall; sending events through a shared cell loses them.
//!
//! # Why the control ring is tiny
//!
//! Everything structural is a program swap, so what is left for the ring is
//! the set of things that are *not* in the document and cannot wait for a
//! recompile: transport (including a count-in), panic, the note a pointer is
//! holding down, and the one kind of value the document cannot deliver. An
//! engine whose every operation is a message grows a command enum as wide as
//! its frontend; this one has seven variants. The metronome and the monitor
//! section are not among them: they change when a preference does, and ride
//! the program like everything else that is decided before a block runs.
//!
//! Notably absent: setting a gain. A fader move is an edit — it is undoable, it
//! is saved, and it belongs to the document. Giving it a second path to the
//! engine would raise a question with no good answer: what happens when the
//! live value and the compiled one disagree?
//!
//! [`Control::SetParam`] is not that, and the difference is worth stating
//! because it looks identical from a distance. A gain has a compiled value to
//! disagree with; a plugin parameter does not. It lives inside the instance the
//! engine owns and survives a swap *by design*, so there is no second path —
//! there is only this one.

use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize};
use std::time::Duration;

use crate::id::NodeId;
use crate::level::Level;

/// Nodes past this many are still mixed — they are simply not metered. A
/// display cap, not a mix limit: the meter table is allocated once, and the
/// audio thread cannot grow it.
pub const MAX_METERS: usize = 256;

/// How many of the device's input channels can be metered by themselves: see
/// [`Shared::watch_inputs`]. Channels past this are still recorded.
pub const MAX_INPUTS: usize = 64;

/// Control Change numbers, which is the whole of MIDI's.
pub const CONTROLLERS: usize = 128;

/// What the song does when it gets to a sample: see [`Control::Ahead`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ahead {
    /// Which one it is, from 1, to be told by once it is done.
    pub number: u64,
    pub at: u64,
    /// Where it goes on from, or nothing if it stops.
    pub to: Option<u64>,
    /// Whether it does so each time it gets there, and not only once.
    pub stays: bool,
}

/// What a session sends a running engine.
///
/// Deliberately small. See this module's docs for what does *not* belong here
/// and why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// Roll or stop. Stopping closes any take in progress and releases every
    /// sounding voice. Either one cancels a count-in.
    Play(bool),
    /// Count in, then roll: click [`CountIn::beats`] times with the transport
    /// held, and start it on the sample the count ends. Nothing is recorded
    /// until then. Ignored while already rolling.
    CountIn(CountIn),
    /// Locate to a sample position on the timeline.
    Locate(u64),
    /// The same, to a sample of the program of this `generation`, which may not
    /// have arrived yet: a program after it that has another tempo there moves
    /// the transport, and one before it does not.
    LocateIn { to: u64, generation: u64 },
    /// Go on from somewhere else, or stop, when the song gets to a place.
    /// Another takes the place of this one, and so does none. Anything that
    /// moves or stops the transport ends it.
    Ahead(Option<Ahead>),
    /// Release every sounding voice, right now. The escape hatch for a hung
    /// note — which is otherwise unreachable, because the note-off that would
    /// have ended it is an event on a timeline nothing is consuming.
    Panic,
    /// Begin a fresh loudness measurement.
    ResetLoudness,
    /// What a pointer is holding down outside the timeline, or nothing.
    ///
    /// **A level, not an edge**, and the only member here that is. Every other
    /// message says a thing happened; this one says what is true *now*, and the
    /// engine works out the note-on and the note-off that gets it there.
    ///
    /// The reason is the hung note. An edge-shaped audition — "note on", later
    /// "note off" — hangs forever if the off is dropped, lost to a program
    /// swap, or simply never sent because the window that would have sent it
    /// closed. A level cannot hang: the sender re-states it, so the last word
    /// always wins and the engine's idea of what is sounding converges on the
    /// client's without either of them keeping a ledger.
    ///
    /// One note, because one pointer. Playing chords is what a MIDI port is
    /// for, and a client with a keyboard-shaped surface has that path already —
    /// [`Engine::set_midi_input`](crate::Engine::set_midi_input) takes bytes
    /// from anywhere, not only from hardware.
    Audition(Option<Audition>),
    /// The rest of a chord: pitches that sound with the auditioned note, on
    /// its node and as hard, for as long as it does. A level like it, and for
    /// the same reason. It says nothing on its own: with no audition there is
    /// no chord.
    AuditionWith(With),
    /// The bend and the modulation of the auditioned note, and of the chord
    /// with it: what is heard of a line while it is being drawn on them. A
    /// level as they are, and like the chord nothing without the note.
    AuditionOwn(Own),
    /// Move one parameter on a running processor.
    ///
    /// **Not the exception `Play` and `Audition` are.** A fader is kept off this
    /// ring because the plan carries the gain and a second path would let the
    /// live value and the compiled one disagree. A plugin parameter has no
    /// compiled value to disagree with: it is *instance* state, held by the
    /// plugin the engine owns, and the carry in
    /// [`reconcile`](crate::reconcile) exists precisely to preserve it across a
    /// swap. So this is the only path to it, not a second one.
    ///
    /// Without it a parameter change would fail silently: every other kind of
    /// edit reaches the audio thread by being compiled, and a recompile hands
    /// the same instance back, sounding exactly as it did before.
    ///
    /// A level, like [`Audition`](Self::Audition): last value wins per
    /// `(proc, param)`, and the session coalesces before it sends — see
    /// `PluginPark::sync_params`.
    SetParam {
        proc: crate::ProcId,
        param: u32,
        value: f32,
    },
    /// The same, while a hand is turning the knob, which is the one change a
    /// processor may glide to. See [`Plugin::turn`](crate::Plugin::turn).
    Turn {
        proc: crate::ProcId,
        param: u32,
        value: f32,
    },
    /// How late what is recorded arrives, in samples: the sound at the inputs,
    /// and the keys. Takes are placed that much earlier. Not changed under a
    /// take that is running, whose samples have to follow each other: it waits
    /// for the end of it.
    Late { audio: u32, keys: u32 },
    /// Whether what is played from now on is recorded, by the tracks that are
    /// to ([`CaptureSpec`](crate::program::CaptureSpec)). On unless it is said
    /// otherwise.
    ///
    /// The program says which tracks record and what their takes are called, and
    /// that alone would do if there were no delay. But a program is in force the
    /// moment it arrives, and what is arriving at the inputs then was played a
    /// moment before: taking the takes out of it loses the end of one, and
    /// putting them in records what came before the beginning.
    Record(bool),
}

/// The clicks before the transport starts: `beats` of them, `period` samples
/// apart, the first of each `accent_every` accented.
///
/// Worked out by the session from the meter and tempo at the playhead, so the
/// count is in the time the take will be played in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CountIn {
    pub beats: u32,
    pub period: f64,
    pub accent_every: u32,
}

impl CountIn {
    /// How many samples the count lasts: where the transport starts.
    pub fn len(&self) -> u64 {
        (f64::from(self.beats) * self.period).round().max(0.0) as u64
    }

    /// A count of nothing: start straight away.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A note a client is holding down on one node's instrument.
///
/// Not on the timeline, not recorded, and not part of any document: this is a
/// preview, and the whole of what it can express is "this pitch, on this node,
/// while I hold it".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Audition {
    /// Whose instrument sounds it. Named outright rather than inferred from
    /// what is armed, because the point of a preview is to hear the track you
    /// are *editing*, which is rarely the track you are recording.
    pub node: NodeId,
    pub pitch: u8,
    /// Read once, when the note starts. A level that differs only in velocity
    /// is the same note still being held — see [`Audition::same_note`].
    pub velocity: f32,
    pub channel: u8,
}

/// What an auditioned note has of its own: see [`Control::AuditionOwn`]. As a
/// [`NoteEvent::Expression`](crate::NoteEvent::Expression) says it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    /// Semitones from its pitch.
    pub tuning: f32,
    /// `[0, 1]`.
    pub modulation: f32,
    /// How hard its key is pressed, `[0, 1]`.
    pub pressure: f32,
    /// What single notes of the chord are off their keys besides.
    pub tunes: Tunes,
}

impl Own {
    /// Semitones from its pitch that the note on a key sounds.
    pub fn tuning_of(&self, pitch: u8) -> f32 {
        self.tuning + self.tunes.of(pitch)
    }
}

/// What the notes of an auditioned chord are off their keys, each by itself:
/// see [`Own::tunes`]. In a fixed place, as [`With`] is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tunes {
    off: [(u8, f32); 1 + With::MOST],
    n: u8,
}

impl Tunes {
    /// These, in semitones, as many as fit. Those that are not off say nothing.
    pub fn new(off: impl IntoIterator<Item = (u8, f32)>) -> Self {
        let mut out = Self::default();
        let off = off.into_iter().filter(|(_, by)| *by != 0.0);
        for (to, one) in out.off.iter_mut().zip(off) {
            *to = one;
            out.n += 1;
        }
        out
    }

    pub fn of(&self, pitch: u8) -> f32 {
        let mut off = self.off[..usize::from(self.n)].iter();
        off.find(|(p, _)| *p == pitch).map_or(0.0, |(_, by)| *by)
    }
}

/// The other pitches of an auditioned chord: see [`Control::AuditionWith`].
/// A few, in a fixed place, because it crosses to the audio thread by value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct With {
    pitches: [u8; With::MOST],
    n: u8,
}

impl With {
    /// As many as a chord stamped by the roll can have, less its root.
    pub const MOST: usize = 9;

    /// These, as many as fit.
    pub fn of(pitches: &[u8]) -> Self {
        let mut out = Self::default();
        for p in pitches.iter().take(Self::MOST) {
            out.pitches[usize::from(out.n)] = *p;
            out.n += 1;
        }
        out
    }

    pub fn pitches(&self) -> &[u8] {
        &self.pitches[..usize::from(self.n)]
    }
}

impl Audition {
    /// Whether these are the same held note, which is what decides that
    /// nothing needs to be done.
    ///
    /// Velocity is deliberately not part of it. A surface that reports the
    /// pointer's velocity every frame would otherwise retrigger the note sixty
    /// times a second, which is a machine gun rather than a preview.
    pub fn same_note(&self, other: &Audition) -> bool {
        (self.node, self.pitch, self.channel) == (other.node, other.pitch, other.channel)
    }
}

/// A snapshot of how the engine is coping. Every field is a count of something
/// that should not be happening.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// Programs successfully swapped in.
    pub swaps: u64,
    /// The generation of the program the engine is **actually** running, which
    /// is how a session tells whether its last edit has been heard yet.
    pub generation: u64,
    /// Blocks where a swap was postponed for want of disposal room.
    pub deferred: u64,
    /// Cells the compiler expected the engine to be running that it wasn't.
    pub faults: u64,
    /// Captured frames dropped by a full ring — a hole in a recording.
    pub capture_dropped: u64,
    /// Captured MIDI events dropped by a full ring — a note missing from a
    /// recording. The note-shaped counterpart of `capture_dropped`.
    pub events_dropped: u64,
    /// Parameter moves a plugin reported that the ring could not carry.
    pub param_edits_dropped: u64,
    /// Parameter moves the *session* sent for a processor no program ever
    /// named. A plugin inserted and removed again in the same breath, or —
    /// worth noticing — a park handing out moves for something it never
    /// published.
    pub param_sets_lost: u64,
    /// Closed takes whose metadata never reached the session. A lost recording.
    pub takes_lost: u64,
    /// Callbacks that missed their deadline. See [`Shared::record_load`].
    pub xruns: u64,
    /// [`Control`] messages dropped by a full ring. Counted by the *sender*,
    /// which is the only side that can see it happen.
    pub control_dropped: u64,
    /// Live MIDI messages the engine has decoded. Not a fault: it is how a
    /// user tells "the port is open and the keyboard is silent" from "no port
    /// is open", which have different fixes.
    pub midi_in: u64,
    /// Blocks a device callback rendered as silence because the session was
    /// holding the engine — a bounce, or a device change. Expected to be
    /// nonzero after either; a growing number while neither is happening is a
    /// session that forgot to give the engine back.
    pub freewheels: u64,
}

/// What the audio thread publishes about itself.
///
/// Read as often as you like from anywhere: every field is an independent
/// relaxed atomic, so a reader gets a *recent* value rather than a consistent
/// snapshot of all of them at one instant. That is the right trade for a
/// display, and the wrong one for anything that needs two of these numbers to
/// agree — of which there is currently nothing.
///
/// No structural mirror of the model crosses back — track order, clip layouts,
/// waveform peaks — because the client already holds the document. What
/// crosses back is only what the audio thread is the author of.
pub struct Shared {
    playhead: AtomicU64,
    step: AtomicI64,
    playing: AtomicBool,
    /// Whether a take is being recorded: see [`Shared::is_recording`].
    recording: AtomicBool,

    swaps: AtomicU64,
    generation: AtomicU64,
    /// See [`Shared::went`].
    went: AtomicU64,
    deferred: AtomicU64,
    faults: AtomicU64,
    capture_dropped: AtomicU64,
    events_dropped: AtomicU64,
    param_edits_dropped: AtomicU64,
    param_sets_lost: AtomicU64,
    takes_lost: AtomicU64,
    midi_in: AtomicU64,
    xruns: AtomicU64,
    control_dropped: AtomicU64,
    freewheels: AtomicU64,

    /// Momentary, short-term and gated integrated loudness, as raw `f32` bits.
    lufs: [AtomicU32; 3],

    /// How many meter slots hold a live node. Written **last** and read
    /// **first**, so a program that shrank is seen as fewer slots rather than
    /// as garbage in the tail.
    metered: AtomicUsize,
    /// Which node each meter slot belongs to. Self-describing on purpose:
    /// meters published by *index*, with a separate view saying what the
    /// indices meant, would leave every program swap a window where the two
    /// disagreed and a track showed its neighbour's level.
    ids: Box<[AtomicU64]>,
    /// Post-fader levels, per slot, per channel — see [`Reading`].
    peaks: Box<[[AtomicU32; 2]]>,
    rms: Box<[[AtomicU32; 2]]>,
    /// Pre-fader input levels, and how many channels each node captures.
    input_peaks: Box<[[AtomicU32; 2]]>,
    input_rms: Box<[[AtomicU32; 2]]>,
    input_channels: Box<[AtomicU32]>,
    /// The master bus, after its fader.
    master_peaks: [AtomicU32; 2],
    master_rms: [AtomicU32; 2],

    /// A gain for each of the device's inputs, as `f32` bits — see
    /// [`Shared::trim_input`].
    input_trims: Box<[AtomicU32]>,
    /// Whether any of them is anything but 1, and whether they are in what
    /// is recorded as well as in what is heard.
    trims_on: AtomicBool,
    trims_recorded: AtomicBool,
    /// Whether anybody is looking at the device's inputs — see
    /// [`Shared::watch_inputs`].
    inputs_watched: AtomicBool,
    /// Every input channel of the device, armed for or not: peak since the
    /// last read, and RMS.
    device_peaks: Box<[AtomicU32]>,
    device_rms: Box<[AtomicU32]>,
    /// How many of them the device has.
    device_width: AtomicU32,

    /// Peak DSP load since the last read, as raw `f32` bits.
    load: AtomicU32,

    /// Where every Control Change on the live input currently *stands* — see
    /// [`Shared::controller`]. One slot per controller number, so two knobs
    /// moved at once are two independent readings rather than a race for one.
    controllers: Box<[AtomicU32]>,

    /// How often each key and each controller has been pressed: 128 keys and
    /// then 128 controllers. See [`Shared::presses`].
    presses: Box<[AtomicU32]>,
    /// How hard each key on the live input is being held down, as MIDI says
    /// it (1–127), and zero for one that is up. See [`Shared::key_held`].
    struck: Box<[AtomicU32]>,
    /// Those that are buttons and not to be played: a bit each.
    buttons: [AtomicU64; 4],
}

impl Default for Shared {
    fn default() -> Self {
        Self::new()
    }
}

/// How many times as long as its sound plays a callback may take. In a browser
/// two more are always waiting behind it (`applause_io`'s `web`), so there it is
/// not missed before those are through.
const DEADLINE: f32 = if cfg!(target_os = "emscripten") { 2.0 } else { 1.0 };

impl Shared {
    pub fn new() -> Self {
        let pairs = || {
            (0..MAX_METERS)
                .map(|_| [AtomicU32::new(0), AtomicU32::new(0)])
                .collect::<Box<[_]>>()
        };
        Self {
            playhead: AtomicU64::new(0),
            step: AtomicI64::new(0),
            playing: AtomicBool::new(false),
            recording: AtomicBool::new(false),
            swaps: AtomicU64::new(0),
            generation: AtomicU64::new(0),
            went: AtomicU64::new(0),
            deferred: AtomicU64::new(0),
            faults: AtomicU64::new(0),
            capture_dropped: AtomicU64::new(0),
            events_dropped: AtomicU64::new(0),
            param_edits_dropped: AtomicU64::new(0),
            param_sets_lost: AtomicU64::new(0),
            takes_lost: AtomicU64::new(0),
            midi_in: AtomicU64::new(0),
            xruns: AtomicU64::new(0),
            control_dropped: AtomicU64::new(0),
            freewheels: AtomicU64::new(0),
            lufs: [
                AtomicU32::new(f32::NEG_INFINITY.to_bits()),
                AtomicU32::new(f32::NEG_INFINITY.to_bits()),
                AtomicU32::new(f32::NEG_INFINITY.to_bits()),
            ],
            metered: AtomicUsize::new(0),
            ids: (0..MAX_METERS).map(|_| AtomicU64::new(0)).collect(),
            peaks: pairs(),
            rms: pairs(),
            input_peaks: pairs(),
            input_rms: pairs(),
            input_channels: (0..MAX_METERS).map(|_| AtomicU32::new(0)).collect(),
            master_peaks: [AtomicU32::new(0), AtomicU32::new(0)],
            master_rms: [AtomicU32::new(0), AtomicU32::new(0)],
            input_trims: (0..MAX_INPUTS).map(|_| AtomicU32::new(1.0f32.to_bits())).collect(),
            trims_on: AtomicBool::new(false),
            trims_recorded: AtomicBool::new(false),
            inputs_watched: AtomicBool::new(false),
            device_peaks: (0..MAX_INPUTS).map(|_| AtomicU32::new(0)).collect(),
            device_rms: (0..MAX_INPUTS).map(|_| AtomicU32::new(0)).collect(),
            device_width: AtomicU32::new(0),
            load: AtomicU32::new(0),
            controllers: (0..CONTROLLERS).map(|_| AtomicU32::new(0)).collect(),
            presses: (0..256).map(|_| AtomicU32::new(0)).collect(),
            struck: (0..128).map(|_| AtomicU32::new(0)).collect(),
            buttons: [const { AtomicU64::new(0) }; 4],
        }
    }

    // --- what a client reads ------------------------------------------------

    /// Where the transport is, in samples.
    pub fn playhead(&self) -> u64 {
        self.playhead.load(Relaxed)
    }

    /// Where the transport is in the music, in steps of the grid its
    /// [`SongMap`](crate::SongMap) was made with: by the tempo it is played at,
    /// which is not yet the document's in the moment after an edit.
    pub fn step(&self) -> i64 {
        self.step.load(Relaxed)
    }

    /// Whether the engine is rolling. The *session* decides this; what is here
    /// is the engine's acknowledgement, which is a block or two behind and is
    /// how a test knows a [`Control`] arrived.
    pub fn playing(&self) -> bool {
        self.playing.load(Relaxed)
    }

    /// Whether a take is open. It stays so for a moment after the song has
    /// stopped, until the last of what was played has arrived.
    pub fn is_recording(&self) -> bool {
        self.recording.load(Acquire)
    }

    pub fn health(&self) -> Health {
        Health {
            swaps: self.swaps.load(Relaxed),
            generation: self.generation.load(Relaxed),
            deferred: self.deferred.load(Relaxed),
            faults: self.faults.load(Relaxed),
            capture_dropped: self.capture_dropped.load(Relaxed),
            events_dropped: self.events_dropped.load(Relaxed),
            param_edits_dropped: self.param_edits_dropped.load(Relaxed),
            param_sets_lost: self.param_sets_lost.load(Relaxed),
            takes_lost: self.takes_lost.load(Relaxed),
            midi_in: self.midi_in.load(Relaxed),
            xruns: self.xruns.load(Relaxed),
            control_dropped: self.control_dropped.load(Relaxed),
            freewheels: self.freewheels.load(Relaxed),
        }
    }

    /// Momentary (400 ms), short-term (3 s) and gated integrated loudness of
    /// the master, in LUFS.
    pub fn loudness(&self) -> (f32, f32, f32) {
        let read = |i: usize| f32::from_bits(self.lufs[i].load(Relaxed));
        (read(0), read(1), read(2))
    }

    /// Every metered node's levels since the last call, after its fader and
    /// at its input — see [`Meter`].
    ///
    /// **Reading clears the peaks**, so a peak is "the loudest since you last
    /// looked" and a display polling at frame rate cannot miss a transient
    /// between frames. It also means two readers steal from each other; there
    /// should be one. The RMS is a level, not an accumulation, and reads the
    /// same however often it is asked.
    pub fn take_meters(&self) -> Vec<Meter> {
        let live = self.metered.load(Relaxed).min(MAX_METERS);
        (0..live)
            .map(|i| Meter {
                node: NodeId(self.ids[i].load(Relaxed)),
                out: take(&self.peaks[i], &self.rms[i], 2),
                input: take(
                    &self.input_peaks[i],
                    &self.input_rms[i],
                    self.input_channels[i].load(Relaxed) as u8,
                ),
            })
            .collect()
    }

    /// The master bus after its fader: peaks since the last read, and the RMS.
    pub fn take_master(&self) -> Reading {
        take(&self.master_peaks, &self.master_rms, 2)
    }

    /// **A trim for a socket**: a gain on input `channel` of the device, for
    /// a microphone that comes in quieter than the one beside it.
    ///
    /// It is in what is *heard* of the input through a strip. It is in what
    /// is *recorded* only when [asked](Self::record_trims): a take is what
    /// the converter gave unless somebody says otherwise, and no gain in here
    /// can undo a clip that happened before it. The inputs' own meters are
    /// what came in, either way.
    pub fn trim_input(&self, channel: usize, gain: f32) {
        if let Some(slot) = self.input_trims.get(channel) {
            slot.store(gain.clamp(0.0, 16.0).to_bits(), Relaxed);
        }
        let on = self.input_trims.iter().any(|t| f32::from_bits(t.load(Relaxed)) != 1.0);
        self.trims_on.store(on, Relaxed);
    }

    /// The trim of input `channel`: 1 where none was set.
    pub fn input_trim(&self, channel: usize) -> f32 {
        (self.input_trims.get(channel)).map_or(1.0, |t| f32::from_bits(t.load(Relaxed)))
    }

    /// Whether the trims are in what is recorded, and not only in what is
    /// heard.
    pub fn record_trims(&self, on: bool) {
        self.trims_recorded.store(on, Relaxed);
    }

    pub fn trims_recorded(&self) -> bool {
        self.trims_recorded.load(Relaxed)
    }

    /// Whether any input is trimmed: one load, for a block that has none.
    pub(crate) fn trims_on(&self) -> bool {
        self.trims_on.load(Relaxed)
    }

    /// Say whether anybody is looking at the device's inputs. While somebody
    /// is, the audio thread measures every channel that comes in, whether a
    /// track records from it or not; while nobody is, that costs one load a
    /// block.
    pub fn watch_inputs(&self, on: bool) {
        self.inputs_watched.store(on, Relaxed);
    }

    /// Whether the device's inputs are being measured.
    pub fn inputs_watched(&self) -> bool {
        self.inputs_watched.load(Relaxed)
    }

    /// Every input channel of the device as `(peak since the last read, RMS)`,
    /// in the device's order. Empty with no input, and silent while nobody
    /// [watches](Self::watch_inputs). Reading clears the peaks.
    pub fn take_inputs(&self) -> Vec<(f32, f32)> {
        let width = (self.device_width.load(Relaxed) as usize).min(MAX_INPUTS);
        (0..width)
            .map(|c| {
                (
                    f32::from_bits(self.device_peaks[c].swap(0, Relaxed)),
                    f32::from_bits(self.device_rms[c].load(Relaxed)),
                )
            })
            .collect()
    }

    /// The loudest peak among the device's inputs, left for
    /// [`take_inputs`](Self::take_inputs) to find.
    pub fn glance_inputs(&self) -> f32 {
        let width = (self.device_width.load(Relaxed) as usize).min(MAX_INPUTS);
        let read = |slot: &AtomicU32| f32::from_bits(slot.load(Relaxed));
        self.device_peaks[..width].iter().map(read).fold(0.0, f32::max)
    }

    /// The highest peak any meter would show, and the DSP load: what
    /// [`take_meters`](Self::take_meters), [`take_master`](Self::take_master)
    /// and [`take_load`](Self::take_load) would find, left for them to find. For
    /// a frontend that draws nothing while there is nothing to see.
    pub fn glance(&self) -> (f32, f32) {
        let live = self.metered.load(Relaxed).min(MAX_METERS);
        let read = |slot: &AtomicU32| f32::from_bits(slot.load(Relaxed));
        let all = (self.peaks[..live].iter())
            .chain(&self.input_peaks[..live])
            .chain(std::iter::once(&self.master_peaks));
        let loudest = all.flatten().map(read).fold(0.0, f32::max);
        (loudest, read(&self.load))
    }

    /// One node's post-fader peak since the last read — the louder channel —
    /// or `0.0` if it is not metered. A scan, because the table is keyed by
    /// node rather than indexed by one — fine for a handful, and
    /// [`take_meters`](Self::take_meters) is the call for a whole mixer.
    pub fn take_peak(&self, node: NodeId) -> f32 {
        match self.slot(node) {
            Some(i) => take_max(&self.peaks[i]),
            None => 0.0,
        }
    }

    /// One node's pre-fader input peak since the last read. Live whenever the
    /// node is armed, including with the transport stopped, so a level can be
    /// set and a dead microphone spotted before anything is recorded.
    pub fn take_input_peak(&self, node: NodeId) -> f32 {
        match self.slot(node) {
            Some(i) => take_max(&self.input_peaks[i]),
            None => 0.0,
        }
    }

    /// Peak DSP load since the previous call, and reset. `1.0` is the whole
    /// callback budget; at or above it, the callback missed its deadline.
    ///
    /// Peak-since-read rather than instantaneous for the same reason as the
    /// meters: the spike that matters is the one between two repaints.
    pub fn take_load(&self) -> f32 {
        f32::from_bits(self.load.swap(0, Relaxed))
    }

    /// A meter slot by *position* in the running program rather than by node —
    /// what [`Engine::take_peak`](crate::Engine::take_peak) offers a caller
    /// that is holding the engine and therefore already knows the order.
    pub(crate) fn take_slot_peak(&self, i: usize) -> f32 {
        self.peaks.get(i).map_or(0.0, take_max)
    }

    pub(crate) fn take_slot_input_peak(&self, i: usize) -> f32 {
        self.input_peaks.get(i).map_or(0.0, take_max)
    }

    /// Where one Control Change stands on the **live input**: how many times it
    /// has moved, and the value it moved to.
    ///
    /// A level and not a stream of edges, for the reason auditioning is one
    /// (see [`crate::Control::Audition`]): a controller has a position, a reader
    /// wants the position it is in *now*, and a ring that filled would leave a
    /// bound fader parked at a value the hand has long since left. Here the
    /// newest write always wins and nothing can be stuck.
    ///
    /// The move count is what makes a *repeat* legible — a knob swept away and
    /// back arrives as the value it started at, and a reader comparing values
    /// alone would call that "nothing happened". A reader remembers the pair it
    /// last saw and acts when it differs.
    ///
    /// Both halves live in one word so they cannot be read torn: a count from
    /// after the move with a value from before it would be a move to a stale
    /// position, which is precisely the reading nobody may make.
    ///
    /// Playback is deliberately *not* here. A CC lane driving the same
    /// controller that a binding listens to would be a loop — the lane moves the
    /// fader, the fader records to the lane — so what this publishes is only
    /// what arrived from outside.
    pub fn controller(&self, cc: u8) -> (u32, u8) {
        let Some(slot) = self.controllers.get(cc as usize) else {
            return (0, 0);
        };
        let word = slot.load(Relaxed);
        (word >> 8, (word & 0xff) as u8)
    }

    /// How often `trigger` has been pressed on the live input. A count and not a
    /// level, so that a foot switch down and up again between two looks is not
    /// missed.
    pub fn presses(&self, trigger: Trigger) -> u32 {
        self.presses[trigger.place()].load(Relaxed)
    }

    /// How hard a key on the live input is being held, `0..=1`, or `None` for
    /// one that is up: with [`presses`](Self::presses), what somebody writing
    /// notes a step at a time from a keyboard needs, which is how hard the
    /// last one was and whether the one before is still down.
    pub fn key_held(&self, pitch: u8) -> Option<f32> {
        match self.struck[usize::from(pitch & 127)].load(Relaxed) {
            0 => None,
            v => Some(v as f32 / 127.0),
        }
    }

    /// A key on the live input went down this hard, or with zero came up.
    pub(crate) fn strike(&self, pitch: u8, velocity: f32) {
        let v = match velocity > 0.0 {
            true => ((velocity * 127.0).round() as u32).clamp(1, 127),
            false => 0,
        };
        self.struck[usize::from(pitch & 127)].store(v, Relaxed);
    }

    /// Say which keys and controllers are buttons: they press something in the
    /// program, and are not played.
    pub fn set_buttons(&self, all: &[Trigger]) {
        let mut bits = [0u64; 4];
        for at in all.iter().map(|t| t.place()) {
            bits[at / 64] |= 1 << (at % 64);
        }
        for (slot, bits) in self.buttons.iter().zip(bits) {
            slot.store(bits, Relaxed);
        }
    }

    /// A key or a controller has been pressed. Whether it is a button.
    pub(crate) fn press(&self, trigger: Trigger) -> bool {
        self.presses[trigger.place()].fetch_add(1, Relaxed);
        self.is_button(trigger)
    }

    pub(crate) fn is_button(&self, trigger: Trigger) -> bool {
        let at = trigger.place();
        self.buttons[at / 64].load(Relaxed) & (1 << (at % 64)) != 0
    }

    fn slot(&self, node: NodeId) -> Option<usize> {
        let live = self.metered.load(Relaxed).min(MAX_METERS);
        (0..live).find(|&i| self.ids[i].load(Relaxed) == node.0)
    }

    // --- what the audio thread writes ---------------------------------------

    /// Record one callback's cost: `elapsed` spent producing `frames` frames at
    /// `sample_rate`. Counts an xrun when the deadline was missed and raises
    /// the peak load.
    ///
    /// **The deadline miss is counted where it happens.** By the time ALSA
    /// reports an underrun the cause is several layers away and unattributable;
    /// this says the callback itself ran long.
    ///
    /// RT-safe: two relaxed atomics and a compare-exchange that only spins
    /// while a *higher* load is being published, so it terminates immediately
    /// in the common case.
    pub fn record_load(&self, elapsed: Duration, frames: usize, sample_rate: f32) {
        // `is_finite` rather than a comparison, so a NaN rate is caught rather
        // than dividing the budget into one.
        if frames == 0 || !sample_rate.is_finite() || sample_rate <= 0.0 {
            return;
        }
        // The budget is how long the audio just produced will take to play.
        let budget = frames as f64 / sample_rate as f64;
        let load = (elapsed.as_secs_f64() / budget) as f32;
        if load >= DEADLINE {
            self.xruns.fetch_add(1, Relaxed);
        }
        raise(&self.load, load);
    }

    /// Count one [`Control`] the ring refused. Called by the **sender**: a full
    /// ring is invisible from the reading end, and a lost transport command is
    /// a correctness bug rather than a performance one, so it gets a counter
    /// instead of a log line.
    pub fn note_control_dropped(&self) {
        self.control_dropped.fetch_add(1, Relaxed);
    }

    /// Count one block a device callback could not render because the session
    /// was holding the engine.
    pub fn note_freewheel(&self) {
        self.freewheels.fetch_add(1, Relaxed);
    }

    /// The number of the last [`Ahead`] the song got to.
    pub fn went(&self) -> u64 {
        self.went.load(Acquire)
    }

    pub(crate) fn set_went(&self, number: u64) {
        self.went.store(number, Release);
    }

    /// Publish transport position. Called by the engine, per block.
    pub(crate) fn set_transport(&self, playhead: u64, step: i64, playing: bool) {
        self.playhead.store(playhead, Relaxed);
        self.step.store(step, Relaxed);
        self.playing.store(playing, Relaxed);
    }

    /// Say whether a take is open. After anything that closes one has sent it
    /// off, so that whoever sees `false` finds it waiting.
    pub(crate) fn set_recording(&self, open: bool) {
        self.recording.store(open, Release);
    }

    pub(crate) fn set_counters(&self, stats: &crate::Stats, generation: u64) {
        self.swaps.store(stats.swaps, Relaxed);
        self.generation.store(generation, Relaxed);
        self.deferred.store(stats.deferred, Relaxed);
        self.faults.store(stats.faults, Relaxed);
        self.capture_dropped.store(stats.capture_dropped, Relaxed);
        self.events_dropped.store(stats.events_dropped, Relaxed);
        self.param_edits_dropped
            .store(stats.param_edits_dropped, Relaxed);
        self.param_sets_lost.store(stats.param_sets_lost, Relaxed);
        self.takes_lost.store(stats.takes_lost, Relaxed);
        self.midi_in.store(stats.midi_in, Relaxed);
    }

    pub(crate) fn set_loudness(&self, momentary: f32, short: f32, integrated: f32) {
        self.lufs[0].store(momentary.to_bits(), Relaxed);
        self.lufs[1].store(short.to_bits(), Relaxed);
        self.lufs[2].store(integrated.to_bits(), Relaxed);
    }

    /// Publish one node's levels into meter slot `i`, raising the running
    /// peaks and replacing the RMS.
    pub(crate) fn set_meter(&self, i: usize, node: NodeId, out: &Level, input: &Level) {
        if i >= MAX_METERS {
            return;
        }
        // The id first: a reader that sees the new peak against the old id for
        // one block would attribute a level to the wrong track, whereas seeing
        // the new id against a zeroed peak is a meter that is one block late.
        self.ids[i].store(node.0, Relaxed);
        put(&self.peaks[i], &self.rms[i], out);
        put(&self.input_peaks[i], &self.input_rms[i], input);
        self.input_channels[i].store(u32::from(input.channels), Relaxed);
    }

    /// Publish one input channel of the device: raise its peak, replace its
    /// RMS.
    pub(crate) fn set_input(&self, channel: usize, peak: f32, rms: f32) {
        let (Some(p), Some(r)) = (self.device_peaks.get(channel), self.device_rms.get(channel))
        else {
            return;
        };
        if peak > f32::from_bits(p.load(Relaxed)) {
            p.store(peak.to_bits(), Relaxed);
        }
        r.store(rms.to_bits(), Relaxed);
    }

    /// How many input channels the device hands over.
    pub(crate) fn set_input_width(&self, width: usize) {
        self.device_width.store(width.min(MAX_INPUTS) as u32, Relaxed);
    }

    /// Publish the master bus's level.
    pub(crate) fn set_master(&self, level: &Level) {
        put(&self.master_peaks, &self.master_rms, level);
    }

    /// Publish where one Control Change now stands — see
    /// [`controller`](Self::controller). One relaxed load and one relaxed store,
    /// on the audio thread, per message that arrives from the outside world.
    ///
    /// The count wraps at 24 bits, which is deliberate rather than overlooked:
    /// a reader compares the pair for *difference*, never for order, so the only
    /// thing a wrap could do is land back on the exact word a reader last saw —
    /// sixteen million moves later, of the same controller, to the same value,
    /// in one frame's gap. It cannot be reached by a hand.
    pub(crate) fn set_controller(&self, cc: u8, value: u8) {
        let Some(slot) = self.controllers.get(cc as usize) else {
            return;
        };
        let moves = (slot.load(Relaxed) >> 8).wrapping_add(1) & 0x00ff_ffff;
        slot.store((moves << 8) | u32::from(value), Relaxed);
    }

    /// Declare how many slots hold live nodes. Written after the slots
    /// themselves.
    pub(crate) fn set_metered(&self, n: usize) {
        self.metered.store(n.min(MAX_METERS), Relaxed);
    }
}

/// Something on a MIDI device that can be pressed: a key or a pad, or a
/// controller that goes over half way, which is what a foot switch is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Trigger {
    Note(u8),
    Cc(u8),
}

impl Trigger {
    /// All there are.
    pub fn all() -> impl Iterator<Item = Trigger> {
        let notes = (0..128).map(Trigger::Note);
        notes.chain((0..128).map(Trigger::Cc))
    }

    fn place(self) -> usize {
        match self {
            Trigger::Note(n) => usize::from(n & 127),
            Trigger::Cc(n) => 128 + usize::from(n & 127),
        }
    }
}

/// One signal's level as a reader sees it: per channel, the peak since the
/// last read and the RMS now — see [`crate::level`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    /// How many of the two carry signal: 2 for a mix, 1 or 2 for an input,
    /// 0 for an input nothing is capturing.
    pub channels: u8,
}

impl Reading {
    /// The louder channel's peak.
    pub fn max_peak(&self) -> f32 {
        self.peak[0].max(self.peak[1])
    }
}

/// One metered node: its level after its fader, and at its input.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    pub node: NodeId,
    pub out: Reading,
    pub input: Reading,
}

/// Read and clear a pair of peaks, and read the RMS beside them.
fn take(peaks: &[AtomicU32; 2], rms: &[AtomicU32; 2], channels: u8) -> Reading {
    let channels = channels.min(2);
    let mut r = Reading {
        channels,
        ..Reading::default()
    };
    for ch in 0..2 {
        let peak = f32::from_bits(peaks[ch].swap(0, Relaxed));
        if ch < channels as usize {
            r.peak[ch] = peak;
            r.rms[ch] = f32::from_bits(rms[ch].load(Relaxed));
        }
    }
    r
}

/// Read and clear a pair of peaks, keeping the louder.
fn take_max(peaks: &[AtomicU32; 2]) -> f32 {
    let l = f32::from_bits(peaks[0].swap(0, Relaxed));
    let r = f32::from_bits(peaks[1].swap(0, Relaxed));
    l.max(r)
}

/// Raise a pair of peak slots and replace the RMS beside them.
fn put(peaks: &[AtomicU32; 2], rms: &[AtomicU32; 2], level: &Level) {
    for ch in 0..2 {
        raise(&peaks[ch], level.peak[ch]);
        rms[ch].store(level.rms(ch).to_bits(), Relaxed);
    }
}

/// Raise a peak-hold slot to `value` if it is higher. Lock-free and bounded:
/// the loop only turns while a competing writer publishes something higher
/// still, and there is only ever one writer.
fn raise(slot: &AtomicU32, value: f32) {
    let mut cur = slot.load(Relaxed);
    while value > f32::from_bits(cur) {
        match slot.compare_exchange_weak(cur, value.to_bits(), Relaxed, Relaxed) {
            Ok(_) => break,
            Err(seen) => cur = seen,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stereo level whose left channel peaked at `peak`.
    fn level(peak: f32) -> Level {
        Level {
            peak: [peak, 0.0],
            channels: 2,
            ..Level::default()
        }
    }

    #[test]
    fn a_reading_keeps_its_channels_apart_and_only_the_ones_there_are() {
        let shared = Shared::new();
        shared.set_metered(1);
        let out = Level {
            peak: [0.5, 0.25],
            ms: [0.04, 0.01],
            channels: 2,
        };
        let mono = Level {
            peak: [0.8, 0.0],
            ms: [0.16, 0.0],
            channels: 1,
        };
        shared.set_meter(0, NodeId(4), &out, &mono);
        let m = shared.take_meters()[0];
        assert_eq!(m.out.peak, [0.5, 0.25]);
        assert!((m.out.rms[0] - 0.2).abs() < 1e-6 && (m.out.rms[1] - 0.1).abs() < 1e-6);
        assert_eq!(m.input.channels, 1, "a mono input meters as one channel");
        assert_eq!(m.input.peak, [0.8, 0.0]);
        // The peaks clear; the RMS is a level and reads the same again.
        let again = shared.take_meters()[0];
        assert_eq!(again.out.peak, [0.0, 0.0]);
        assert_eq!(again.out.rms, m.out.rms);
    }

    #[test]
    fn a_peak_holds_until_it_is_read() {
        let shared = Shared::new();
        shared.set_metered(1);
        shared.set_meter(0, NodeId(7), &level(0.5), &level(0.1));
        shared.set_meter(0, NodeId(7), &level(0.2), &level(0.9));
        shared.set_meter(0, NodeId(7), &level(0.3), &level(0.4));
        // The loudest of the three blocks, not the last of them: a display
        // sampling once per frame must not be able to miss a transient.
        assert_eq!(shared.take_peak(NodeId(7)), 0.5);
        assert_eq!(shared.take_input_peak(NodeId(7)), 0.9);
        assert_eq!(shared.take_peak(NodeId(7)), 0.0, "reading clears");
    }

    #[test]
    fn meters_name_the_node_they_belong_to() {
        let shared = Shared::new();
        shared.set_meter(0, NodeId(3), &level(0.25), &level(0.0));
        shared.set_meter(1, NodeId(9), &level(0.75), &level(0.0));
        shared.set_metered(2);
        assert_eq!(shared.take_peak(NodeId(9)), 0.75);
        assert_eq!(
            shared.take_peak(NodeId(4)),
            0.0,
            "a node that isn't metered reads silent"
        );
    }

    #[test]
    fn a_shrinking_program_does_not_leave_a_ghost_meter() {
        let shared = Shared::new();
        shared.set_meter(0, NodeId(1), &level(0.5), &level(0.0));
        shared.set_meter(1, NodeId(2), &level(0.5), &level(0.0));
        shared.set_metered(2);
        // Track 2 is deleted: one node, one slot. The stale slot must not be
        // reported, or its meter hangs at its last level forever.
        shared.set_meter(0, NodeId(1), &level(0.5), &level(0.0));
        shared.set_metered(1);
        assert_eq!(shared.take_meters().len(), 1);
        assert_eq!(shared.take_peak(NodeId(2)), 0.0);
    }

    #[test]
    fn a_callback_that_runs_long_is_an_xrun() {
        let shared = Shared::new();
        // 512 frames at 48 kHz is 10.67 ms of audio.
        shared.record_load(Duration::from_micros(5_000), 512, 48_000.0);
        assert_eq!(shared.health().xruns, 0);
        assert!((shared.take_load() - 0.469).abs() < 0.01, "half the budget");

        shared.record_load(Duration::from_micros(12_000), 512, 48_000.0);
        assert_eq!(
            shared.health().xruns,
            1,
            "over the budget is the deadline miss itself"
        );
        assert!(shared.take_load() > 1.0);
        assert_eq!(shared.take_load(), 0.0, "reading clears");
    }

    #[test]
    fn load_reports_the_worst_block_not_the_last() {
        let shared = Shared::new();
        shared.record_load(Duration::from_micros(9_000), 512, 48_000.0);
        shared.record_load(Duration::from_micros(1_000), 512, 48_000.0);
        assert!(
            shared.take_load() > 0.8,
            "the spike is what a display must show"
        );
    }

    #[test]
    fn an_impossible_budget_is_ignored_rather_than_dividing_by_zero() {
        let shared = Shared::new();
        shared.record_load(Duration::from_micros(1_000), 0, 48_000.0);
        shared.record_load(Duration::from_micros(1_000), 64, 0.0);
        assert_eq!(shared.health().xruns, 0);
        assert_eq!(shared.take_load(), 0.0);
    }
}
