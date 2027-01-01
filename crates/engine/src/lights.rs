//! **Lights** — which notes an instrument is playing, for a keyboard to show.
//!
//! A client names the instruments it is drawing keys for, up to [`MAX_LIT`],
//! and the audio thread writes down what it hands each of them: one word a
//! key, with whether it is held, how hard it was struck, and **how many times**
//! it has been. The count is what makes a short note visible. A reader that
//! looks once a frame would find a key up that went down and up again in
//! between; one that compares the count with the last it saw knows.
//!
//! What is written is what reaches the instrument, at the last moment before it
//! does, so every way there is of playing one lights it: the timeline, a live
//! keyboard, an audition, a preview through the track.
//!
//! # Why words and not a ring
//!
//! Because a light is a value, like a meter. A reader that stopped looking is
//! not behind, and there is no such thing as a lost note-off: whatever it
//! reads next is how things are.
//!
//! # What it costs
//!
//! With nobody looking, an `Option` check an instrument a block. With
//! somebody, a search of at most [`MAX_LIT`] ids for an instrument that was
//! handed anything this block, and a relaxed load and store a note. The table
//! arrives whole over one ring and leaves over another, as a program does, so
//! the audio thread neither makes nor drops one.
//!
//! # Latency
//!
//! An instrument is handed its notes early when something else in the mix runs
//! late: the output is held back to wait for it. [`Lights::late`] is by how
//! much, so a reader can show a note when it is heard.

use std::sync::atomic::{
    AtomicBool, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::Arc;

use applause_plugin::NoteEvent;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::id::ProcId;

/// How many instruments can be watched at once.
pub const MAX_LIT: usize = 16;

/// MIDI's keys.
pub const KEYS: usize = 128;

/// How many changes of mind can be waiting for the audio thread.
const SLOTS: usize = 8;

const VELOCITY: u32 = 0x7f;
const HELD: u32 = 0x80;
const STRIKE: u32 = 0x100;

/// What one key is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Key {
    pub held: bool,
    /// How hard it was last struck, 1 to 127.
    pub velocity: u8,
    /// How many times it has been struck. It wraps: compare it for
    /// difference.
    pub strikes: u32,
}

/// The keys of every instrument being watched. Written by the audio thread and
/// read by anybody.
pub struct Lights {
    procs: Vec<ProcId>,
    /// [`KEYS`] each, in the order of `procs`.
    keys: Vec<AtomicU32>,
    /// One each, moved on whenever any of its keys changes, so that a reader
    /// with nothing to do finds out from one word.
    stirred: Vec<AtomicU32>,
    late: AtomicU32,
    /// Whether the audio thread has it.
    taken: AtomicBool,
}

impl Lights {
    fn new(procs: &[ProcId]) -> Self {
        let procs = procs[..procs.len().min(MAX_LIT)].to_vec();
        let dark = |n: usize| (0..n).map(|_| AtomicU32::new(0)).collect();
        Self {
            keys: dark(procs.len() * KEYS),
            stirred: dark(procs.len()),
            procs,
            late: AtomicU32::new(0),
            taken: AtomicBool::new(false),
        }
    }

    /// Whether the audio thread has taken it up, with what was lit in the one
    /// before. Until then that one is the one to read.
    pub fn taken(&self) -> bool {
        self.taken.load(Acquire)
    }

    /// Which instruments these are of.
    pub fn procs(&self) -> &[ProcId] {
        &self.procs
    }

    fn slot(&self, proc: ProcId) -> Option<usize> {
        self.procs.iter().position(|p| *p == proc)
    }

    /// What `proc`'s key is doing. A dark one for an instrument that is not
    /// among these.
    pub fn key(&self, proc: ProcId, pitch: u8) -> Key {
        let word = self
            .slot(proc)
            .and_then(|s| self.keys.get(s * KEYS + pitch as usize))
            .map_or(0, |k| k.load(Relaxed));
        Key {
            held: word & HELD != 0,
            velocity: (word & VELOCITY) as u8,
            strikes: word / STRIKE,
        }
    }

    /// A number that is different once anything about `proc`'s keys is.
    pub fn stirred(&self, proc: ProcId) -> u32 {
        self.slot(proc).map_or(0, |s| self.stirred[s].load(Relaxed))
    }

    /// How many samples after an instrument is handed a note it is heard.
    pub fn late(&self) -> u32 {
        self.late.load(Relaxed)
    }
}

/// The engine's end.
pub(crate) struct Lamps {
    on: Option<Arc<Lights>>,
    /// How many keys of each are held, so that putting them all out is nothing
    /// when none is.
    held: [AtomicU32; MAX_LIT],
    inbox: Consumer<Option<Arc<Lights>>>,
    back: Producer<Arc<Lights>>,
}

impl Lamps {
    pub(crate) fn new() -> (Self, LightPort) {
        let (tx, inbox) = RingBuffer::new(SLOTS);
        let (back, returned) = RingBuffer::new(SLOTS);
        let engine = Self {
            on: None,
            held: std::array::from_fn(|_| AtomicU32::new(0)),
            inbox,
            back,
        };
        (engine, LightPort { tx, returned })
    }

    /// Take the newest table sent and send back the one it replaces, with what
    /// was lit in both still lit. If there is no room to send one back, the
    /// change waits rather than dropping it here.
    pub(crate) fn pump(&mut self) {
        while !self.inbox.is_empty() && !self.back.is_full() {
            let Ok(next) = self.inbox.pop() else { return };
            let old = std::mem::replace(&mut self.on, next);
            let was = std::mem::replace(&mut self.held, std::array::from_fn(|_| AtomicU32::new(0)));
            if let (Some(old), Some(new)) = (&old, &self.on) {
                new.late.store(old.late.load(Relaxed), Relaxed);
                for (to, proc) in new.procs.iter().enumerate() {
                    let Some(from) = old.slot(*proc) else {
                        continue;
                    };
                    self.held[to].store(was[from].load(Relaxed), Relaxed);
                    let (from, to) = (from * KEYS, to * KEYS);
                    for k in 0..KEYS {
                        new.keys[to + k].store(old.keys[from + k].load(Relaxed), Relaxed);
                    }
                }
            }
            if let Some(new) = &self.on {
                new.taken.store(true, Release);
            }
            if let Some(old) = old {
                let _ = self.back.push(old);
            }
        }
    }

    /// Once a block: how late the mix is running.
    #[inline]
    pub(crate) fn begin(&self, late: u32) {
        if let Some(on) = self.on.as_deref() {
            on.late.store(late, Relaxed);
        }
    }

    /// What whoever works on an instrument sees of them.
    pub(crate) fn glow(&self) -> Glow<'_> {
        Glow { on: self.on.as_deref(), held: &self.held }
    }

    /// Nothing is held anywhere any more.
    pub(crate) fn hush_all(&mut self) {
        let Some(on) = self.on.as_deref() else { return };
        for (s, held) in self.held.iter().enumerate() {
            if held.load(Relaxed) > 0 {
                put_out(on, s);
                held.store(0, Relaxed);
                stir(on, s);
            }
        }
    }
}

/// The keys, for those who work on the instruments. Several may have it, each for
/// instruments of its own.
#[derive(Clone, Copy)]
pub(crate) struct Glow<'a> {
    on: Option<&'a Lights>,
    held: &'a [AtomicU32; MAX_LIT],
}

impl Glow<'_> {
    /// `proc` is about to be handed these.
    #[inline]
    pub(crate) fn take(self, proc: ProcId, events: &[NoteEvent]) {
        if self.on.is_some() && !events.is_empty() {
            self.write(proc, events);
        }
    }

    fn write(self, proc: ProcId, events: &[NoteEvent]) {
        let Some(on) = self.on else { return };
        let Some(s) = on.slot(proc) else { return };
        let mut held = self.held[s].load(Relaxed);
        let mut stirred = false;
        for ev in events {
            match *ev {
                NoteEvent::On {
                    pitch, velocity, ..
                } => {
                    let Some(key) = on.keys.get(s * KEYS + pitch as usize) else {
                        continue;
                    };
                    let word = key.load(Relaxed);
                    let v = ((velocity * 127.0) as u32).clamp(1, VELOCITY);
                    // The count takes the top of the word and wraps off it.
                    let strikes = (word & !(VELOCITY | HELD)).wrapping_add(STRIKE);
                    key.store(strikes | HELD | v, Relaxed);
                    held += u32::from(word & HELD == 0);
                    stirred = true;
                }
                NoteEvent::Off { pitch, .. } => {
                    let Some(key) = on.keys.get(s * KEYS + pitch as usize) else {
                        continue;
                    };
                    let word = key.load(Relaxed);
                    if word & HELD != 0 {
                        key.store(word & !HELD, Relaxed);
                        held -= 1;
                        stirred = true;
                    }
                }
                // All Sound Off and All Notes Off, from a keyboard's panic
                // button.
                NoteEvent::Cc {
                    controller: 120 | 123,
                    ..
                } => {
                    if held > 0 {
                        stirred = true;
                        put_out(on, s);
                        held = 0;
                    }
                }
                _ => {}
            }
        }
        if stirred {
            self.held[s].store(held, Relaxed);
            stir(on, s);
        }
    }

    /// Nothing is held on `proc` any more: it was bypassed, and will not be
    /// told.
    #[inline]
    pub(crate) fn hush(self, proc: ProcId) {
        let Some(on) = self.on else { return };
        let Some(s) = on.slot(proc) else { return };
        if self.held[s].load(Relaxed) > 0 {
            put_out(on, s);
            self.held[s].store(0, Relaxed);
            stir(on, s);
        }
    }
}

fn put_out(on: &Lights, s: usize) {
    for key in &on.keys[s * KEYS..(s + 1) * KEYS] {
        let word = key.load(Relaxed);
        if word & HELD != 0 {
            key.store(word & !HELD, Relaxed);
        }
    }
}

fn stir(on: &Lights, s: usize) {
    let n = on.stirred[s].load(Relaxed);
    on.stirred[s].store(n.wrapping_add(1), Relaxed);
}

/// The session's end: where a new table goes in, and old ones come out to be
/// dropped.
pub(crate) struct LightPort {
    tx: Producer<Option<Arc<Lights>>>,
    returned: Consumer<Arc<Lights>>,
}

impl LightPort {
    /// Watch `procs` from the next block on. `None` if the engine has not taken
    /// the last few changes yet: ask again later.
    pub(crate) fn watch(&mut self, procs: &[ProcId]) -> Option<Arc<Lights>> {
        self.collect();
        let lights = Arc::new(Lights::new(procs));
        self.tx.push(Some(Arc::clone(&lights))).ok()?;
        Some(lights)
    }

    /// Watch nothing. `false` if it has to be asked again, as above.
    pub(crate) fn stop(&mut self) -> bool {
        self.collect();
        self.tx.push(None).is_ok()
    }

    /// Drop the tables the engine has finished with, on this thread.
    pub(crate) fn collect(&mut self) {
        while self.returned.pop().is_ok() {}
    }
}
