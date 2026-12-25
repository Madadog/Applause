//! Stable identity — the thing continuity is defined in terms of.
//!
//! A swap has to answer one question about every part of the graph: *is this
//! the same one I was already running?* If yes it keeps its voices, its delay
//! tail and its meter ballistics; if no it starts clean. That question is
//! answered by id and by nothing else — never by position in a list, where a
//! chain reorder would misalign everything addressed by index.
//!
//! Two properties matter, and both are the *allocator's* responsibility (see
//! [`IdAlloc`], and in the real system the session that owns one):
//!
//! * **Stable** — the same processor keeps its id across every recompile, or
//!   it restarts silently on an unrelated edit.
//! * **Never reused** — a freed id handed back out is an ABA bug: the new
//!   processor inherits the old one's voices. So the counter is monotonic.
//!
//! Ids are `Ord` because [`reconcile`](crate::reconcile) is a **merge join**
//! over id-sorted arrays. That is not an incidental use of the trait — the
//! ordering is what makes the swap O(n) and allocation-free.

/// Identifies a node: a track, a bus, the master. Engine-local — the engine
/// never sees the model, so the session maps model ids onto these (an identity
/// mapping is fine and is what keeps a log readable).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct NodeId(pub u64);

/// Identifies a processor instance — one plugin in one node's chain.
///
/// The identity is the *instance*, not the plugin: moving a reverb from track
/// 1 to track 2 keeps its id and therefore its reverb tail, while replacing it
/// with a different reverb takes a new id and starts silent.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct ProcId(pub u64);

/// Identifies one recording pass — a **take**.
///
/// Minted by the session and named in the program, never invented by the
/// engine: a take id is the name a recording will be filed under, and the
/// audio thread has no business choosing one. That is also what makes loop
/// recording expressible — the session supplies the ids for the passes ahead of
/// time and the engine just walks the list.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct TakeId(pub u64);

/// A monotonic id source. The session owns one per graph; it exists here so
/// the "never reused" rule has a place to be enforced rather than remembered.
///
/// Wrapping is not handled because it cannot be reached: at one new id per
/// audio block at 48 kHz / 64 frames, exhausting `u64` takes ~390 million
/// years.
#[derive(Debug, Default)]
pub struct IdAlloc {
    next: u64,
}

impl IdAlloc {
    pub fn new() -> Self {
        Self { next: 1 } // 0 stays free as an obvious "unset" in a debugger
    }

    pub fn node(&mut self) -> NodeId {
        self.next += 1;
        NodeId(self.next)
    }

    pub fn proc(&mut self) -> ProcId {
        self.next += 1;
        ProcId(self.next)
    }

    pub fn take(&mut self) -> TakeId {
        self.next += 1;
        TakeId(self.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Node and processor ids come from the *same* counter, so a debugger never
    /// shows two live objects wearing the same number. Cheap, and it makes a
    /// mis-typed id in a log obvious rather than plausible.
    #[test]
    fn ids_are_unique_across_kinds_and_never_repeat() {
        let mut a = IdAlloc::new();
        let ids: Vec<u64> = (0..100)
            .map(|i| if i % 2 == 0 { a.node().0 } else { a.proc().0 })
            .collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len(), "an id was handed out twice");
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "ids must increase");
    }
}
