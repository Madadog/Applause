//! **The realtime audio engine** — a compiled graph that can be replaced while
//! it is playing.
//!
//! The design in one sentence: *everything that requires thinking happens on
//! another thread and arrives as a finished object.* The audio callback reads
//! an immutable [`Program`], mutates the [`Cells`] that go with it, and writes
//! samples. It never sorts, compiles, allocates, locks, or drops.
//!
//! ```text
//!   session thread                          audio thread
//!   ──────────────                          ────────────
//!   build Program + Cells   ──ring──▶   reconcile: carry / install / retire
//!   (sorts, allocates,                  render: order → chains → fader → sum
//!    prepares plugins)                          │
//!                              ◀──ring───────── orphans, whole
//!                          disposal thread drops them
//! ```
//!
//! # Why compiled
//!
//! An engine whose state *is* the graph has to edit that graph inside the
//! callback: flatten a clip's notes, re-sort the render order, grow a bus. Each
//! is a `malloc` that may take a lock, behind a deadline measured in
//! microseconds. Playback is easy to keep clean; it is **change** that isn't.
//!
//! So this engine makes change into the same kind of event as playback: a
//! pointer swap plus a bounded number of moves. `tests/no_alloc.rs` holds it to
//! zero allocations, a whole-graph swap included.
//!
//! # The parts
//!
//! | | |
//! |---|---|
//! | [`Program`] | what the graph *is* — nodes, chains, routing, order, events, clips. Immutable, built by [`ProgramBuilder`]. |
//! | [`Cells`] | where it has *got to* — voices, gain ramps, meters, buffers, open takes. Mutable, owned by the audio thread. |
//! | [`reconcile`] | the swap: a merge join over id-sorted arrays. **The hard part.** |
//! | [`Disposal`] | the way out for orphans, so no destructor runs on the callback. |
//! | [`Source`] | sampled audio, channel-counted, shared by `Arc` and never copied. |
//! | [`Score`] / [`Ride`] / [`Layout`] | what is on a node's timeline, worked out once and shared by every program that has it. |
//! | [`Engine`] | the block executor that ties them together. |
//! | [`Control`] / [`Shared`] | the two wires to a *running* engine: messages in, values out. |
//! | [`preview`] | one sound played outside the document, for a browser to audition files with. |
//! | [`probe`] | the signal itself, at any point a client names. |
//! | [`lights`] | which notes an instrument is playing, for a keyboard to show. |
//!
//! # What the compiler answers
//!
//! Every graph-wide question is answered once, off-thread, when the graph
//! changes — never per block:
//!
//! | question | answered by |
//! |---|---|
//! | topological render order | [`ProgramBuilder::build`] |
//! | which nodes solo leaves audible | [`NodePlan::audible`] |
//! | the VCA chain walk | folded into [`NodePlan::gain_db`] |
//! | the PDC delay plan and buffer sizing | [`NodePlan::delay`] |
//! | note lists, flattened to samples | [`NodePlan::events`] |
//! | suppressing a lane being written | the lane isn't emitted |
//! | which clip is on top here | [`NodePlan::spans`] |
//! | installing a finished warp render | it is the next program's [`Source`] |
//!
//! The last two are the same trick applied to the sampled half: a question
//! about the arrangement gets an arrangement-shaped answer, computed where
//! arrangements are edited.
//!
//! # What it does
//!
//! Chains, stereo buses, fader/pan/mute, routing, aux sends (pre and post
//! fader), solo with isolate, VCA chains, sidechain taps, plugin-delay
//! compensation, pre-compiled note events, automation of gain/pan/plugin
//! parameters, channel-counted [audio clips](ClipSpec) with fades, varispeed
//! and reverse, [recording](CaptureSpec) of audio and MIDI with punch and loop
//! passes, the loop, note audition, the AFL/PFL listen bus, R128 loudness, a
//! metronome and count-in, a [monitor section](Monitor) (mono, dim, cut), an
//! offline render that is [bit-identical to the realtime
//! one](Engine::render_offline), and a [control ring](Control) plus a
//! [telemetry block](Shared) for when the engine is on the far side of a device
//! callback.
//!
//! Sources are **channel-counted**: a [`Source`] is stereo-native and mono is
//! the one-channel case, so nothing downstream has to be taught about stereo
//! later.
//!
//! # Example
//!
//! ```
//! use applause_engine::*;
//!
//! let cfg = Config::default();
//! let (mut engine, mut handle, _worker) = Engine::new(cfg);
//!
//! // Off-thread: describe a graph and build the cells it needs. Nothing is
//! // running yet, so nothing is carried — every cell is fresh.
//! let program = ProgramBuilder::new(1).node(NodeSpec::new(NodeId(1))).build().unwrap();
//! let cells = Cells::for_program(&program, &cfg, |_| false, |_| None);
//! handle.publish(ProgramUpdate { program, cells }).ok().unwrap();
//!
//! // On the audio thread: it lands on the next block.
//! let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
//! engine.render(&mut l, &mut r);
//! assert_eq!(engine.stats().swaps, 1);
//! ```

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

mod arrivals;
mod crew;
mod down;
mod engine;
mod fork;
mod heard;
mod id;
pub mod level;
pub mod lights;
mod live;
pub mod memory;
pub mod looper;
mod noted;
mod outside;
mod overhear;
pub mod preview;
pub mod probe;
mod program;
pub mod reconcile;
mod retimed;
mod retire;
mod song;
mod source;
mod state;
mod timeline;
mod tiny;
mod tuner;

/// The last pair of outputs that anything can go to, counted from 0: 15 and 16.
pub const LAST_PAIR: u8 = 7;

pub use arrivals::EARLY;
pub use engine::{
    decode_live, lift_of, Along, Captured, CapturedEvent, Engine, EngineHandle, FinishedMidi, FinishedTake, GrowingTake,
    Helpers, MOST_CORES,
    Offline, ParamEdit, ProgramUpdate, Stats, Tap,
};
pub use fork::{ForkCell, ForkPlan, PartOf, Step};
pub use id::{IdAlloc, NodeId, ProcId, TakeId};
pub use level::Level;
pub use noted::read_noted;
pub use lights::{Lights, KEYS, MAX_LIT};
pub use live::{
    Ahead, Audition, With, Own, Tunes, Control, CountIn, Health, Meter, Reading, Shared, Trigger, CONTROLLERS, MAX_INPUTS,
    MAX_METERS,
};
pub use probe::{Heard, ProbeBlock, ProbePoint, ProbeReader, Probed, MAX_PROBES};
pub use program::{
    value_at, AutoPoint, AutoTarget, AutoTargetSpec, BuildError, CaptureSpec, ClickSpan, ClipPlan,
    Print, PrintFrom,
    ClipSpec, Event, Lane, LaneSpec, MasterPlan, Monitor, NodePlan, NodeSpec, ProcPlan, ProcSpec,
    Program, ProgramBuilder, Route, RouteSpec, Send, SendSpec, SoloMode, Span, DIM_DB,
};
pub use reconcile::Swap;
pub use retire::{Disposal, DisposalWorker, Retired};
pub use song::{SongMap, SongStretch};
pub use source::{Lent, Source, Varispeed};
pub use state::{
    Cells, Config, DelayLine, NodeCell, OpenTake, ProcCell, Scratch, Smoother, GAIN_SMOOTH,
};
pub use tuner::Tuned;
pub use timeline::{Layout, Ride, Score};

/// Frames to a pair of [`EngineHandle::sketch`].
pub use applause_rt::SKETCH;

/// Re-exported so a consumer building programs doesn't need to name the
/// contract crate separately.
pub use applause_plugin::{Out, Outs, NoteEvent, Plugin, PluginKind, SongLoop, SongPosition, MAX_BLOCK};

/// Re-exported because it is part of [`MasterPlan`]'s surface — constructing a
/// program shouldn't oblige a consumer to take a dependency on the DSP crate.
pub use applause_dsp::parts::care::Care;
pub use applause_dsp::PanLaw;

/// Re-exported for the same reason: a warp is how a caller states varispeed
/// ([`ClipSpec::varispeed`]) and what [`Source::warped`] renders.
pub use applause_stretch::{StretchAlgo, Warp};
