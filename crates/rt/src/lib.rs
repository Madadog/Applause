//! **Getting work off the realtime audio thread.**
//!
//! An audio callback may not allocate, lock, or touch a file — but the work it
//! *generates* (a recording to assemble, a WAV to write, a session to save)
//! must go somewhere. This crate holds the off-thread workers that somewhere
//! turns out to be, each built on the same shape:
//!
//! > pre-allocated wait-free ring in → background thread owns the growth →
//! > result handed back through another ring, or written to disk.
//!
//! Nothing here calls into a DAW model, so any realtime audio program can use
//! it.
//!
//! * [`CaptureBus`] — stream captured samples off the callback and get
//!   assembled takes back. Generic over the id you key takes by.
//! * [`DiskWorker`] — a FIFO of WAV writes, file deletions and text saves. The
//!   FIFO ordering is load-bearing: a garbage-collecting delete can never
//!   overtake the write it would be deleting.
//! * [`alloc`] — a counting global allocator for tests, so "the callback must
//!   not allocate" becomes something CI checks rather than something you
//!   remember.
//!
//! # RT-safety, concretely
//!
//! The engine-side methods ([`CaptureBus::push_block`],
//! [`CaptureBus::end_take`], [`CaptureBus::pop_finished`], and every
//! [`DiskWorker`] enqueue) do bounded writes into rings sized up front: no
//! allocation, no lock, no syscall, no unbounded loop. When a ring is full they
//! **drop and report** rather than block — a recording glitches, the audio does
//! not xrun. Every one of those paths returns a count or a bool precisely so
//! the caller can account for what was dropped instead of discovering it later.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

pub mod alloc;
pub mod capture;
pub mod disk;

pub use capture::{
    notes_beside, read_aside, read_notes, CaptureBus, CaptureSink, FinishedTake, TakeSource, NOTE,
    SKETCH,
};
pub use disk::DiskWorker;
