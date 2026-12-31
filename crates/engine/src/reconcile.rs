//! **The swap.** Moving a live graph from one program to another without
//! stopping it, allocating, or dropping anything on the audio thread.
//!
//! The one genuinely hard problem in the engine. The difficulty is not the
//! swapping — that's a pointer. It is that the graph is *mid-note* when it
//! happens, and every piece of it that survives the edit has to not notice.
//!
//! # The shape of the answer
//!
//! Both sides are **sorted by id**, so the swap is a merge join:
//!
//! ```text
//!   old ids   ── 3 ── 7 ── 9 ──────── 14 ──
//!   new ids   ── 3 ──────  9 ── 11 ── 14 ──
//!                 │        │     │     │
//!              carry    carry   add  carry     … and 7 is retired
//! ```
//!
//! One pass, no hashing, no lookup structure to build, no allocation, and the
//! three outcomes fall out of the three comparison results rather than having
//! to be computed. `old` only in old → **retire**; `new` only in new →
//! **install**; both → **carry**.
//!
//! # Why the compiler pre-builds the destination
//!
//! The new cell array arrives from the compiler with fresh cells already in it
//! for whatever the program adds — buffers sized, plugins `prepare`d — and a
//! hole (`None`) everywhere it expects the engine to carry something across.
//! So the audio thread's entire contribution is `new[j] = old[i].take()`: a
//! move. Nothing it does can allocate, because everything that needed
//! allocating was allocated by whoever built the array.
//!
//! It also makes one otherwise-awkward case ordinary. A sample-rate change
//! keeps every id but invalidates every instance; the compiler expresses that
//! by emitting a fresh cell for everything, and the merge retires the old ones
//! because their destination is already occupied. No flag, no special path.
//!
//! # What can't be carried
//!
//! A node's event cursor. It indexes the *running program's* event list, and
//! after the swap that list is gone — the new one may be longer, shorter, or
//! differently spaced. So it is re-derived by binary search at the playhead,
//! which is `seek_cursors` below — the same function a transport locate
//! uses, because a program swap is a locate that doesn't move.

use std::sync::Arc;

use crate::fork::ForkCell;
use crate::program::{Event, Program};
use crate::retire::{Disposal, Retired};
use crate::state::{Cells, NodeCell, ProcCell};

/// What a swap did. Counted rather than logged: this is engine telemetry, on
/// the same footing as xruns, and a frontend can show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swap {
    pub nodes_carried: u32,
    pub nodes_added: u32,
    pub nodes_retired: u32,
    pub procs_carried: u32,
    pub procs_added: u32,
    pub procs_retired: u32,
    /// Cells the compiler said to carry that were not running — a compiler
    /// bug, not a user's. The engine cannot fix it (fixing it would mean
    /// building a cell, which means allocating), so it leaves the hole, skips
    /// that node or processor while rendering, and counts it here.
    ///
    /// Anything above zero means someone published a program built against a
    /// state the engine wasn't in.
    pub faults: u32,
}

impl Swap {
    pub fn changed(&self) -> bool {
        self.nodes_added + self.nodes_retired + self.procs_added + self.procs_retired > 0
    }
}

/// The merge join, over one pair of cell arrays.
///
/// Generic over the cell type because nodes and processors need exactly the
/// same thing, and this function is subtle enough that it should exist once.
///
/// * `old` — cells currently running, sorted by id. On return it holds exactly
///   the ones the new program has no use for, ready to be retired wholesale.
/// * `new` — the compiler's destination array: fresh cells and holes.
/// * `new_id` — the new program's id at a given index, read straight out of
///   the plan. An accessor rather than a slice on purpose: materializing the
///   ids would mean allocating, on the one thread that must not.
fn merge<C, Id: Ord>(
    old: &mut [Option<C>],
    new: &mut [Option<C>],
    new_id: impl Fn(usize) -> Id,
    id_of: impl Fn(&C) -> Id,
) -> (u32, u32, u32, u32) {
    let (mut carried, mut added, mut retired, mut faults) = (0, 0, 0, 0);
    let (mut i, mut j) = (0, 0);

    while i < old.len() && j < new.len() {
        // A hole on the old side is a fault from a previous swap: there is
        // nothing to carry and nothing to retire, so just step past it.
        let Some(cell) = old[i].as_ref() else {
            i += 1;
            continue;
        };
        match id_of(cell).cmp(&new_id(j)) {
            // Only in the old program: gone. Leave it where it is — `old`
            // travels to the disposal thread when the merge finishes.
            std::cmp::Ordering::Less => {
                retired += 1;
                i += 1;
            }
            // Only in the new program: the compiler should have built it.
            std::cmp::Ordering::Greater => {
                if new[j].is_some() {
                    added += 1;
                } else {
                    faults += 1;
                }
                j += 1;
            }
            // In both. Carry it — unless the compiler pre-filled the slot, in
            // which case it is deliberately replacing this instance: the fresh
            // one counts as installed and the running one as retired, because
            // both of those things happened (the sample-rate-change case).
            std::cmp::Ordering::Equal => {
                if new[j].is_none() {
                    new[j] = old[i].take();
                    carried += 1;
                } else {
                    added += 1;
                    retired += 1;
                }
                i += 1;
                j += 1;
            }
        }
    }

    // Whatever is left on either side didn't match anything on the other.
    while i < old.len() {
        if old[i].is_some() {
            retired += 1;
        }
        i += 1;
    }
    while j < new.len() {
        if new[j].is_some() {
            added += 1;
        } else {
            faults += 1;
        }
        j += 1;
    }

    (carried, added, retired, faults)
}

/// Re-derive every node's position in its (new) event list.
///
/// `partition_point` is a binary search, so this is O(log n) per node and
/// allocates nothing. Called on a swap and on a transport locate — they are
/// the same operation seen from two directions.
pub(crate) fn seek_cursors(program: &Program, cells: &mut Cells, playhead: u64) {
    for (plan, cell) in program.nodes().iter().zip(cells.nodes.iter_mut()) {
        if let Some(cell) = cell {
            cell.cursor = seek(&plan.events, playhead);
        }
    }
}

/// Index of the first event at or after `at`.
#[inline]
pub(crate) fn seek(events: &[Event], at: u64) -> usize {
    events.partition_point(|e| e.at < at)
}

/// Swap `program`/`cells` for `next`/`next_cells`, carrying what survives and
/// handing the remains to `disposal`.
///
/// **Allocation-free.** Every container involved was built by the caller of
/// the compiler; this function only moves them.
pub(crate) fn reconcile(
    program: &mut Arc<Program>,
    cells: &mut Cells,
    next: Arc<Program>,
    next_cells: Cells,
    playhead: u64,
    disposal: &mut Disposal,
) -> Swap {
    debug_assert_eq!(
        next.nodes().len(),
        next_cells.nodes.len(),
        "plan and cells run parallel"
    );
    debug_assert_eq!(
        next.procs().len(),
        next_cells.procs.len(),
        "plan and cells run parallel"
    );

    let mut old_cells = std::mem::replace(cells, next_cells);
    let old_program = std::mem::replace(program, next);
    let plan: &Program = program;

    let (nodes_carried, nodes_added, nodes_retired, node_faults) = merge(
        &mut old_cells.nodes,
        &mut cells.nodes,
        |j| plan.nodes()[j].id,
        |c: &NodeCell| c.id,
    );
    let (procs_carried, procs_added, procs_retired, proc_faults) = merge(
        &mut old_cells.procs,
        &mut cells.procs,
        |j| plan.procs()[j].id,
        |c: &ProcCell| c.id,
    );

    let (.., fork_faults) = merge(
        &mut old_cells.forks,
        &mut cells.forks,
        |j| plan.forks()[j].id,
        |c: &ForkCell| c.id,
    );

    seek_cursors(plan, cells, playhead);

    // The old arrays now hold exactly the orphans. One ring slot, one move.
    // `has_room` was checked before we started, so this cannot fail — but if
    // it somehow did, dropping here would be the wrong answer, so we would
    // rather leak into the next swap than stall the callback.
    disposal.retire(Retired {
        program: Some(old_program),
        cells: old_cells,
    });

    Swap {
        nodes_carried,
        nodes_added,
        nodes_retired,
        procs_carried,
        procs_added,
        procs_retired,
        faults: node_faults + proc_faults + fork_faults,
    }
}
