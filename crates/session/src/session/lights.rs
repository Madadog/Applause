//! **Which keys are down** — what the instruments a client is drawing keyboards
//! for are being played, by whatever is playing them.
//!
//! The engine's half is [`applause_engine::lights`]. This half is asked like
//! [`Session::probe`]: a client says every frame which instruments it is
//! showing, and only a change does anything. What it reads is a state and not
//! a list of events, so it can be read as seldom as it likes.

use std::sync::Arc;

use applause_engine::lights::{Key, Lights, MAX_LIT};
use applause_engine::ProcId;
use applause_model::ids::ProcessorId;

use super::Session;

#[derive(Default)]
pub(super) struct Lighting {
    of: Vec<ProcessorId>,
    /// The engine has not been told yet: it was behind when it was asked.
    untold: bool,
    /// What it is writing on.
    now: Option<Arc<Lights>>,
    /// What it will be once it has taken it up. Until then the other is read,
    /// so that nothing goes dark for a block.
    next: Option<Arc<Lights>>,
}

impl Lighting {
    fn read(&self) -> Option<&Lights> {
        match &self.next {
            Some(next) if next.taken() => Some(next),
            _ => self.now.as_deref(),
        }
    }
}

impl Session {
    /// Watch what these instruments play, and no others. Up to [`MAX_LIT`]; the
    /// rest are not [watched](Self::watches_notes).
    ///
    /// Say it as often as you like: only a change does anything. An empty list
    /// stops, and the audio thread is back to doing nothing for it.
    pub fn watch_notes(&mut self, of: &[ProcessorId]) {
        let of = &of[..of.len().min(MAX_LIT)];
        if self.lighting.of != of {
            self.lighting.of = of.to_vec();
            self.lighting.untold = true;
        }
        if self.lighting.next.as_ref().is_some_and(|n| n.taken()) {
            self.lighting.now = self.lighting.next.take();
        }
        if !self.lighting.untold {
            return;
        }
        let told = match self.lighting.of.is_empty() {
            true => {
                self.lighting.now = None;
                self.lighting.next = None;
                self.handle.stop_watching()
            }
            false => {
                let procs = self.lighting.of.iter().map(|p| ProcId(p.get()));
                let procs: Vec<_> = procs.collect();
                let next = self.handle.watch_notes(&procs);
                let told = next.is_some();
                self.lighting.next = next.or(self.lighting.next.take());
                told
            }
        };
        self.lighting.untold = !told;
        // With no device nothing else would take it up before the next render.
        self.deliver();
    }

    /// Whether `processor` is one of those being watched.
    pub fn watches_notes(&self, processor: ProcessorId) -> bool {
        self.lighting.of.contains(&processor)
    }

    /// A number that is different once any key of `processor` has changed: the
    /// cheap thing to ask before asking about 128 of them.
    pub fn notes_stirred(&self, processor: ProcessorId) -> u32 {
        let lights = self.lighting.read();
        lights.map_or(0, |l| l.stirred(ProcId(processor.get())))
    }

    /// What one key of `processor` is doing.
    pub fn note_key(&self, processor: ProcessorId, pitch: u8) -> Key {
        let lights = self.lighting.read();
        lights.map_or_else(Key::default, |l| l.key(ProcId(processor.get()), pitch))
    }

    /// How long after an instrument is handed a note the note comes out of the
    /// mix, in seconds: the wait for the latest plugin there is. A key lit by
    /// it is lit with its sound.
    pub fn notes_late(&self) -> f64 {
        let late = self.lighting.read().map_or(0, |l| l.late());
        f64::from(late) / f64::from(self.cfg.sample_rate)
    }

    /// A new engine is running and has been told nothing.
    pub(super) fn rewatch(&mut self) {
        self.lighting.now = None;
        self.lighting.next = None;
        self.lighting.untold = !self.lighting.of.is_empty();
    }
}
