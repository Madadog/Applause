//! **Which of a few voices plays which note.** One keeps its own for as long as
//! it is held, so that none is cut short by another's coming.

use super::buzz::TONES;

#[derive(Clone, Copy, Debug, Default)]
pub struct Slots {
    /// The note each was given, and whether it is still held.
    given: [(u8, bool); TONES],
}

impl Slots {
    /// Give each of the notes that are held a voice: one that has gone quiet, as
    /// `quiet` says, before one that is about to.
    pub fn deal(&mut self, held: &[u8], quiet: impl Fn(usize) -> bool) {
        for (note, on) in &mut self.given {
            *on &= held.contains(note);
        }
        for note in held {
            if self.given.contains(&(*note, true)) {
                continue;
            }
            let free = |k: &usize| !self.given[*k].1;
            let calm = (0..TONES).filter(free).find(|k| quiet(*k));
            if let Some(k) = calm.or_else(|| (0..TONES).find(free)) {
                self.given[k] = (*note, true);
            }
        }
    }

    /// The note voice `k` holds.
    pub fn note(&self, k: usize) -> Option<u8> {
        let (note, on) = self.given[k];
        on.then_some(note)
    }
}
