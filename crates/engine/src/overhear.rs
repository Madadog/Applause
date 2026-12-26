//! What an effect hears of another track's notes.
//!
//! An effect has no notes of its own. One that [asks](Plugin::hears_notes) is
//! handed those of the track its side-chain comes from: a pitch corrector that
//! follows a melody, a vocoder that plays a chord. They come when the sound
//! they go with does, and that may be late: whatever is before it in the chain
//! may keep the sound back, and the notes are kept back as long.
//!
//! The track that plays is rendered before the one that listens wherever the
//! routing lets it. Where it does not, as when the one feeds the other, both
//! the notes and the side-chain's sound are a block behind.
//!
//! All the room there will ever be is made when the processor is; one that does
//! not ask has none, and costs nothing.
//!
//! [`Plugin::hears_notes`]: applause_plugin::Plugin::hears_notes

use applause_plugin::NoteEvent;

use crate::id::NodeId;

/// Events that can wait at once.
const ROOM: usize = 1024;

/// The notes on their way to one processor.
pub struct Overheard {
    /// Frames it has been through.
    now: u64,
    /// In the order they are due.
    waiting: Vec<(u64, NoteEvent)>,
    due: Vec<NoteEvent>,
    /// Who plays.
    from: Option<NodeId>,
}

impl Overheard {
    pub fn new() -> Self {
        Self {
            now: 0,
            waiting: Vec::with_capacity(ROOM),
            due: Vec::with_capacity(ROOM),
            from: None,
        }
    }

    /// What is played in the block that is being made, to be handed on `late`
    /// samples after.
    pub fn hear(&mut self, events: &[NoteEvent], late: u32) {
        for ev in events {
            // What begins leaves half the room to what ends.
            let room = match ev {
                NoteEvent::Off { .. } => ROOM,
                _ => ROOM / 2,
            };
            if self.waiting.len() >= room {
                continue;
            }
            let due = self.now + u64::from(ev.frame()) + u64::from(late);
            let after = self.waiting.iter().rposition(|w| w.0 <= due);
            self.waiting.insert(after.map_or(0, |k| k + 1), (due, *ev));
        }
    }

    /// Whether it is another who plays than the last time, so that nobody is
    /// going to end what the last one began.
    pub fn is_new(&mut self, from: Option<NodeId>) -> bool {
        std::mem::replace(&mut self.from, from) != from
    }

    /// What is due in the next `frames`.
    pub fn next(&mut self, frames: usize) -> &[NoteEvent] {
        let until = self.now + frames as u64;
        let many = self.waiting.iter().take_while(|w| w.0 < until).count();
        self.due.clear();
        for (at, ev) in self.waiting.drain(..many) {
            self.due
                .push(ev.on_frame(at.saturating_sub(self.now) as u32));
        }
        self.now = until;
        &self.due
    }

    /// Nothing is on its way, and what comes next comes from somebody new.
    pub fn forget(&mut self) {
        self.waiting.clear();
        self.from = None;
    }
}
