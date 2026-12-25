//! **What an open editor has to be told, and what it must not be.**
//!
//! An LV2 editor and a VST3 controller are separate objects from the processor
//! on the audio thread, each with its own copy of every value. Two things keep
//! a copy true, and both formats need both:
//!
//! - [`Levels`] carries the latest value of every port or parameter off the
//!   audio thread. A table and not a queue, because only the latest matters: a
//!   meter's forty values since the last frame are one value late, and a table
//!   cannot fill up and lose the last one, which would leave a needle standing
//!   where the sound stopped.
//! - [`Shown`] is what the editor is showing, and whether a hand is on it. A
//!   knob turned in an editor comes back from the processor a moment later
//!   (through the document and the engine), by which time the hand has moved on.
//!   Told of it, the knob would jump backwards under the pointer.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Nothing has been said for this slot yet. A NaN no plugin computes.
const UNSAID: u64 = u64::MAX;

/// The latest value of every id, written by one thread and read by another.
///
/// Wait-free on the writing side and allocated once: a store, and a bit set
/// when the value is not the one already there.
pub(crate) struct Levels {
    /// Sorted, so an id finds its slot without hashing.
    ids: Box<[u32]>,
    values: Box<[AtomicU64]>,
    /// One bit per slot: written since the last [`take`](Self::take).
    fresh: Box<[AtomicU64]>,
}

impl Levels {
    pub fn new(ids: impl IntoIterator<Item = u32>) -> Self {
        let mut ids: Vec<u32> = ids.into_iter().collect();
        ids.sort_unstable();
        ids.dedup();
        Self {
            values: ids.iter().map(|_| AtomicU64::new(UNSAID)).collect(),
            fresh: (0..ids.len().div_ceil(64))
                .map(|_| AtomicU64::new(0))
                .collect(),
            ids: ids.into(),
        }
    }

    /// Where `id` is kept, for [`set`](Self::set).
    pub fn slot(&self, id: u32) -> Option<usize> {
        self.ids.binary_search(&id).ok()
    }

    /// Audio thread. Only a value that differs from the last is news.
    pub fn set(&self, slot: usize, value: f64) {
        let bits = value.to_bits();
        if self.values[slot].load(Ordering::Relaxed) == bits {
            return;
        }
        self.values[slot].store(bits, Ordering::Relaxed);
        self.fresh[slot / 64].fetch_or(1 << (slot % 64), Ordering::Release);
    }

    /// Reading thread: everything set since the last call, at its latest value.
    pub fn take(&self, mut each: impl FnMut(u32, f64)) {
        for (word, fresh) in self.fresh.iter().enumerate() {
            // Looked at before it is written to: nearly every word of a large
            // plugin is empty nearly every frame.
            if fresh.load(Ordering::Relaxed) == 0 {
                continue;
            }
            let mut bits = fresh.swap(0, Ordering::Acquire);
            while bits != 0 {
                let slot = word * 64 + bits.trailing_zeros() as usize;
                bits &= bits - 1;
                let value = self.values[slot].load(Ordering::Relaxed);
                if value != UNSAID {
                    each(self.ids[slot], f64::from_bits(value));
                }
            }
        }
    }

    /// Reading thread, while nothing is writing: the next value of every slot
    /// is news, whatever it is. For an editor that has just opened and knows
    /// nothing.
    pub fn forget(&self) {
        for v in self.values.iter() {
            v.store(UNSAID, Ordering::Relaxed);
        }
        for f in self.fresh.iter() {
            f.store(0, Ordering::Relaxed);
        }
    }
}

/// How long after the last move made *in* the editor the processor's own idea
/// of that value is held back. Longer than the round trip through the document
/// and one audio block; short enough that an automation lane takes its knob
/// back as soon as the hand lets go.
const HOLD: Duration = Duration::from_millis(300);

/// What an editor is showing for each parameter it has been told about.
#[derive(Default)]
pub(crate) struct Shown {
    at: HashMap<u32, Showing>,
    /// Ids with something held back, so [`settle`](Self::settle) is free when
    /// nobody is turning anything.
    waiting: Vec<u32>,
}

struct Showing {
    value: f32,
    /// When the editor last moved this itself.
    moved: Option<Instant>,
    /// The latest the processor said while it was being held back.
    held: Option<f64>,
}

impl Shown {
    /// The editor says it moved `id` itself. Returns whether it did: some say
    /// so over and over of a value that is where it was.
    pub fn moved(&mut self, id: u32, value: f64, now: Instant) -> bool {
        let news = self.differs(id, value);
        self.at.insert(
            id,
            Showing {
                value: value as f32,
                moved: Some(now),
                held: None,
            },
        );
        news
    }

    fn differs(&self, id: u32, value: f64) -> bool {
        self.at.get(&id).is_none_or(|s| !same(s.value, value))
    }

    /// The host is moving `id`, on a person's say-so: an undo, a slider
    /// somewhere else. Returns whether the editor needs telling, which it does
    /// not when the move was its own coming back round.
    pub fn told(&mut self, id: u32, value: f64, now: Instant) -> bool {
        let news = self.differs(id, value);
        if news {
            // As after the editor's own move: the processor will go on saying
            // the old value until the new one reaches it.
            self.moved(id, value, now);
        }
        news
    }

    /// The processor says `id` is at `value`. Returns whether to tell the
    /// editor now; `false` is either nothing new or not yet.
    pub fn heard(&mut self, id: u32, value: f64, now: Instant) -> bool {
        let Some(s) = self.at.get_mut(&id) else {
            self.at.insert(
                id,
                Showing {
                    value: value as f32,
                    moved: None,
                    held: None,
                },
            );
            return true;
        };
        if s.moved.is_some_and(|t| now.duration_since(t) < HOLD) {
            s.held = Some(value);
            if !self.waiting.contains(&id) {
                self.waiting.push(id);
            }
            return false;
        }
        s.moved = None;
        let news = !same(s.value, value);
        s.value = value as f32;
        news
    }

    /// What was held back and no longer has to be.
    pub fn settle(&mut self, now: Instant, mut tell: impl FnMut(u32, f64)) {
        let mut i = 0;
        while let Some(&id) = self.waiting.get(i) {
            let held = match self.at.get_mut(&id) {
                // Still under the hand.
                Some(s) if s.moved.is_some_and(|t| now.duration_since(t) < HOLD) => {
                    i += 1;
                    continue;
                }
                Some(s) => s.held.take(),
                None => None,
            };
            self.waiting.swap_remove(i);
            if let Some(value) = held {
                if self.heard(id, value, now) {
                    tell(id, value);
                }
            }
        }
    }
}

/// Compared as `f32`, the narrowest thing a value passes through on its way
/// round: a VST3 knob's `f64` comes back from the engine having been one.
fn same(shown: f32, value: f64) -> bool {
    let value = value as f32;
    shown == value || (shown.is_nan() && value.is_nan())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(levels: &Levels) -> Vec<(u32, f64)> {
        let mut out = Vec::new();
        levels.take(|id, v| out.push((id, v)));
        out
    }

    #[test]
    fn a_level_is_reported_once_and_at_its_latest() {
        let levels = Levels::new([9, 3, 200, 3]);
        let (three, nine) = (levels.slot(3).unwrap(), levels.slot(9).unwrap());
        assert_eq!(levels.slot(4), None);
        assert_eq!(taken(&levels), vec![]);

        for v in 0..1000 {
            levels.set(nine, v as f64);
        }
        levels.set(three, 0.5);
        assert_eq!(taken(&levels), vec![(3, 0.5), (9, 999.0)]);

        // The same value again is not news.
        levels.set(nine, 999.0);
        assert_eq!(taken(&levels), vec![]);

        // Unless whoever is asking has only just arrived.
        levels.forget();
        levels.set(nine, 999.0);
        assert_eq!(taken(&levels), vec![(9, 999.0)]);
    }

    #[test]
    fn a_table_wider_than_one_word_keeps_its_ids_straight() {
        let levels = Levels::new((0..300).map(|i| i * 2));
        for id in [0u32, 126, 128, 130, 598] {
            levels.set(levels.slot(id).unwrap(), id as f64);
        }
        let want: Vec<(u32, f64)> = [0u32, 126, 128, 130, 598]
            .iter()
            .map(|&id| (id, id as f64))
            .collect();
        assert_eq!(taken(&levels), want);
    }

    #[test]
    fn a_knob_being_turned_is_not_pulled_back_by_its_own_echo() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut shown = Shown::default();
        let mut told = Vec::new();

        // Three moves in the editor; the processor reports the first two late.
        assert!(shown.moved(1, 0.1, ms(0)));
        assert!(!shown.moved(1, 0.1, ms(1)), "that is where it was");
        shown.moved(1, 0.2, ms(16));
        shown.moved(1, 0.3, ms(32));
        assert!(!shown.heard(1, 0.1, ms(33)));
        assert!(!shown.heard(1, 0.2, ms(48)));
        shown.settle(ms(49), |id, v| told.push((id, v)));
        assert_eq!(told, vec![]);

        // It catches up, and there is nothing left to say.
        assert!(!shown.heard(1, 0.3, ms(64)));
        shown.settle(ms(1000), |id, v| told.push((id, v)));
        assert_eq!(told, vec![]);
    }

    #[test]
    fn what_the_processor_settled_on_is_shown_once_the_hand_lets_go() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut shown = Shown::default();
        let mut told = Vec::new();

        // The plugin clamped it, or an automation lane took it back.
        shown.moved(1, 5.0, ms(0));
        assert!(!shown.heard(1, 1.0, ms(10)));
        shown.settle(ms(200), |id, v| told.push((id, v)));
        assert_eq!(told, vec![]);
        shown.settle(ms(400), |id, v| told.push((id, v)));
        assert_eq!(told, vec![(1, 1.0)]);

        // Said once.
        shown.settle(ms(500), |id, v| told.push((id, v)));
        assert_eq!(told.len(), 1);
    }

    #[test]
    fn a_host_move_is_told_at_once_and_an_editors_own_is_not_told_back() {
        let now = Instant::now();
        let mut shown = Shown::default();
        shown.moved(1, 0.123_456_789_012, now);
        // Round the houses, and through an `f32` on the way.
        assert!(!shown.told(1, 0.123_456_789_012_f64 as f32 as f64, now));
        // An undo, immediately after.
        assert!(shown.told(1, 0.5, now));
        // The processor still has the old value for a block.
        assert!(!shown.heard(1, 0.123_456_789_012, now));
        assert!(!shown.heard(1, 0.5, now));
        let mut told = Vec::new();
        shown.settle(now + Duration::from_secs(1), |id, v| told.push((id, v)));
        assert_eq!(told, vec![]);
    }
}
