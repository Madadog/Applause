//! **How many processor cores work on the sound.**
//!
//! Tracks that have nothing to do with one another can be worked out at the same time. How
//! is the engine's ([`Helpers`]); how many is this machine's, and kept by whoever has its
//! settings. A session that was told nothing has one, like a test.

use std::sync::Arc;

use applause_engine::{Along, Helpers, MOST_CORES};
use applause_hosts::apart::Lent;

use crate::Session;

/// What is enough, where nobody says: what all of a song waits for, its longest track and its
/// busses, is seldom a smaller part of it than that.
const ENOUGH: usize = 8;

pub(super) struct Cores {
    wanted: usize,
    /// How many the engine was given.
    given: usize,
}

impl Default for Cores {
    fn default() -> Self {
        Self { wanted: 1, given: 1 }
    }
}

/// How many this machine has, as far as a program of its own can use them. No more than an
/// engine can.
pub fn cores() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from).min(MOST_CORES)
}

/// As many of them as is best left to the sound: one is for the window, and for whatever
/// else the machine does.
pub fn suitable_cores() -> usize {
    (cores() - 1).clamp(1, ENOUGH)
}

/// How long a plugin in another process is waited for is the audio thread's to know.
struct AsLong(Lent);

impl Along for AsLong {
    fn begins(&self) {
        self.0.give();
    }

    fn helps(&self) {
        self.0.take();
    }
}

impl Session {
    /// Have `wanted` processor cores work on the sound, or as many as [suit this
    /// machine](suitable_cores). Nothing sounds different for it.
    pub fn use_cores(&mut self, wanted: Option<usize>) {
        // A browser has one thread for the sound, and begins no more while it plays.
        let most = if cfg!(target_family = "wasm") { 1 } else { MOST_CORES };
        self.cores.wanted = wanted.unwrap_or_else(suitable_cores).clamp(1, most);
        self.hand_cores();
    }

    /// How many work on it.
    pub fn cores_used(&self) -> usize {
        self.cores.given
    }

    /// A new engine has nobody to help it.
    pub(super) fn forget_cores(&mut self) {
        self.cores.given = 1;
        self.hand_cores();
    }

    fn hand_cores(&mut self) {
        if self.cores.wanted == self.cores.given {
            return;
        }
        let along = Arc::new(AsLong(Lent::default()));
        // Made before the engine is taken and dropped after it is given back: the sound
        // card waits for neither.
        let helpers = Helpers::new(self.cores.wanted, &self.cfg, Some(along));
        let old = self.cell.take().set_helpers(helpers);
        drop(old);
        // Also where there are not as many: the next time is no better.
        self.cores.given = self.cores.wanted;
    }
}
