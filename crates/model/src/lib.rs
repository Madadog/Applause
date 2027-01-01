//! **The document** — the project as data, and the commands that change it.
//!
//! This is the single source of truth a client holds and a package persists. It
//! lives entirely off the audio thread: plain owned values, no realtime
//! constraints, no live plugin objects, no device handles. The engine
//! (`applause-engine`) is the *runtime* of this model, and knows nothing about
//! it: `applause-session` compiles one into the other.
//!
//! # Three state classes, three policies
//!
//! The one structural idea worth reading first. Everything a session holds falls
//! into exactly one of:
//!
//! | Class | Undoable | Saved | Type |
//! |---|---|---|---|
//! | **Document** | yes | in the package | [`Document`] |
//! | **Session preferences** | no | per user | [`SessionPrefs`] |
//! | **Transient** | no | never | [`Transient`] |
//!
//! Each class has a type, and its policy follows from which type a thing is in
//! rather than from a rule someone has to remember: the playhead cannot be
//! undone, because there is no field for it in the document.
//!
//! # Commands, events, and the two directions
//!
//! [`Document::apply`] validates a [`Command`] and reports [`Event`]s;
//! [`Document::fold`] replays one. [`diff`](fn@diff) produces the events that
//! turn one document into another — fold's inverse across the whole document,
//! and what makes undo, project loading and importing the same code path. See
//! [`document`] for the duality and [`diff`](mod@diff) for the property that
//! pins it.
//!
//! [`History`] is the third corner: it snapshots the document to undo, then
//! uses [`diff`](fn@diff) to report that undo *as* an ordinary event stream, so
//! nothing downstream has to know an undo is what happened.
//!
//! # Positions are ticks
//!
//! Every position and duration is a [`MusicalTime`](applause_time::MusicalTime)
//! — integer ticks at 1920 PPQN. `f64` remains the type of continuous *values*
//! (dB, pan, tempo, plugin parameters, automation values). The conversion from
//! 1.0's `f64` beats happens once, in the importer.
//!
//! # On disk
//!
//! A project is a `<name>.applause` package — a folder or the same tree zipped
//! into one file — holding `project.json` and the audio it references. See
//! [`package`] for the layout and the relocation rules, [`file`](mod@file) for
//! the envelope, and [`import`] for reading anything 1.0 wrote.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

// The `Commands` derive emits `::applause_model::…` paths so that generated
// code reads the same wherever it lands. This makes those paths resolve inside
// the defining crate too.
extern crate self as applause_model;

pub mod automation;
pub mod clip;
pub mod command;
pub mod curve;
pub mod diff;
pub mod document;
pub mod drums;
pub mod file;
pub mod fit;
pub mod glance;
pub mod harmony;
pub mod movers;
pub mod tuning;
pub mod history;
pub mod ids;
pub mod import;
pub mod lay;
pub mod layers;
pub mod learn;
pub mod links;
pub mod list;
pub mod looper;
pub mod marker;
pub mod master;
pub mod note;
pub mod package;
pub mod plugin;
pub mod prefs;
pub mod recipe;
pub mod routing;
mod sane;
pub mod split;
pub mod takes;
pub mod tempo;
pub mod timing;
pub mod levels;
pub mod track;
pub mod transport;
pub mod versions;
pub mod words;
pub mod mixes;

pub use command::{check_ids, Category, CommandMeta, CommandSet, Commands, ParamSpec, ParamType};
pub use curve::{Breakpoint, BreakpointCurve, Interp};
pub use diff::diff;
pub use document::{registry, Command, Document, Event};
pub use file::{Origin, PackageError};
pub use history::History;
pub use ids::{
    ClipId, CompId, IdAlloc, KitId, LaneId, LinkId, LoopId, MarkerId, NoteId, PhraseId, ProcessorId, TrackId,
};
pub use list::List;
pub use package::{Opened, SaveReport};
pub use prefs::{Passes, PrefsCommand, PrefsEvent, SessionPrefs};
pub use track::{Track, TrackKind};
pub use transport::{Transient, TransientCommand, TransientEvent};
