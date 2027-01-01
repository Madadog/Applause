//! **Forks in a chain**: a processor that takes the sound apart
//! ([`Plugin::take_apart`](applause_plugin::Plugin::take_apart)), and others that
//! work on one part of it each.
//!
//! A node's chain is a list however it is forked, and [`PartOf`] says of some in
//! it which part of which other they are on. The builder makes [`Step`]s of the
//! two, a program for the executor with nothing left to find out: run this one,
//! take that part in hand, let go of it, put them together. While a part is in
//! hand its buffers *are* the node's, swapped and not copied, so whatever is on
//! it runs as it would anywhere, a fork in a fork as well.
//!
//! Parts take as long as what is on them. Each waits for the latest where they
//! are put together ([`ForkPlan::wait`]), or the bands of one sound would be a
//! comb.

use applause_plugin::{Parts, PARTS};

use crate::id::ProcId;
use crate::program::ProcPlan;
use crate::state::{Config, DelayLine};

/// `proc` works on part `part` of what `split` takes apart.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PartOf {
    pub proc: ProcId,
    pub split: ProcId,
    pub part: u8,
}

/// One thing to do in a node's chain. `k` is a place in the chain, and `fork` one
/// in [`Program::forks`](crate::Program::forks).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Run { k: u32 },
    /// Take apart. The step that puts it together again is `end`.
    Apart { k: u32, fork: u32, end: u32 },
    /// Take one part in hand, and let go of it.
    Take { k: u32, fork: u32, part: u8 },
    Leave { fork: u32, part: u8 },
    Together { k: u32, fork: u32 },
}

/// A fork, resolved. Sorted by id in a program, as its processors are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ForkPlan {
    /// The processor that takes the sound apart.
    pub id: ProcId,
    /// How many samples each part waits for the latest.
    pub wait: [u32; PARTS],
    /// What its delay lines have to hold.
    pub capacity: u32,
}

/// The steps of a chain. A processor on a part of one that is not in the chain is
/// on none.
pub(crate) fn steps(
    chain: &[u32],
    procs: &[ProcPlan],
    parts: &[PartOf],
    forks: &[ForkPlan],
) -> Vec<Step> {
    let id = |k: usize| procs[chain[k] as usize].id;
    let place = |k: usize| {
        let of = parts.iter().find(|p| p.proc == id(k))?;
        let there = (0..chain.len()).any(|j| id(j) == of.split) && usize::from(of.part) < PARTS;
        there.then_some((of.split, of.part))
    };
    let places: Vec<_> = (0..chain.len()).map(place).collect();
    let mut out = Vec::with_capacity(chain.len());
    lay(None, &places, &id, forks, &mut out);
    out
}

fn lay(
    on: Option<(ProcId, u8)>,
    places: &[Option<(ProcId, u8)>],
    id: &dyn Fn(usize) -> ProcId,
    forks: &[ForkPlan],
    out: &mut Vec<Step>,
) {
    for at in (0..places.len()).filter(|&k| places[k] == on) {
        let (me, k) = (id(at), at as u32);
        let fork = forks.binary_search_by_key(&me, |f| f.id);
        let (Ok(fork), true) = (fork, places.iter().flatten().any(|p| p.0 == me)) else {
            out.push(Step::Run { k });
            continue;
        };
        let fork = fork as u32;
        let begin = out.len();
        out.push(Step::Apart { k, fork, end: 0 });
        for part in 0..PARTS as u8 {
            if places.contains(&Some((me, part))) {
                out.push(Step::Take { k, fork, part });
                lay(Some((me, part)), places, id, forks, out);
                out.push(Step::Leave { fork, part });
            }
        }
        let end = out.len() as u32;
        out[begin] = Step::Apart { k, fork, end };
        out.push(Step::Together { k, fork });
    }
}

/// Say of everything in a chain that the sound reaches `from` samples late how
/// late it is there, and how long the parts of its forks have to wait. How late
/// it comes out. Before the step `hold.0` it waits for `hold.1` samples more.
pub(crate) fn time(
    steps: &[Step],
    chain: &[u32],
    procs: &mut [ProcPlan],
    forks: &mut [ForkPlan],
    from: u32,
    hold: (u32, u32),
) -> u32 {
    let mut late = from;
    // When the parts began, and when each is done, of every fork gone into.
    let mut open: Vec<(u32, [u32; PARTS])> = Vec::new();
    // Up to where nothing is run, being in a fork that is bypassed.
    let mut out_until = 0;
    for (at, step) in steps.iter().enumerate() {
        let out = at < out_until;
        if at == hold.0 as usize {
            late += hold.1;
        }
        match *step {
            Step::Run { k } | Step::Apart { k, .. } => {
                let p = &mut procs[chain[k as usize] as usize];
                p.late = late;
                if !(p.bypass || out) {
                    late += p.latency;
                }
                p.out = late;
                if let (Step::Apart { end, .. }, false) = (*step, out) {
                    if p.bypass {
                        out_until = end as usize + 1;
                    } else {
                        open.push((late, [late; PARTS]));
                    }
                }
            }
            _ if out => {}
            Step::Take { .. } => late = open.last().map_or(late, |o| o.0),
            Step::Leave { part, .. } => {
                if let Some(o) = open.last_mut() {
                    o.1[usize::from(part)] = late;
                }
            }
            Step::Together { k, fork } => {
                let Some((_, done)) = open.pop() else { continue };
                late = done.into_iter().max().unwrap_or(late);
                forks[fork as usize].wait = done.map(|d| late - d);
                procs[chain[k as usize] as usize].out = late;
            }
        }
    }
    late
}

/// What a fork needs while it runs: room for its parts, and the lines they wait
/// in.
pub struct ForkCell {
    pub id: ProcId,
    /// Left and right of each part, as long as a node's own.
    pub parts: [[Vec<f32>; 2]; PARTS],
    pub lines: [DelayLine; PARTS],
}

impl ForkCell {
    /// Off the audio thread only: it allocates.
    pub fn new(plan: &ForkPlan, cfg: &Config) -> Self {
        Self {
            id: plan.id,
            parts: std::array::from_fn(|_| std::array::from_fn(|_| vec![0.0; cfg.max_block])),
            lines: std::array::from_fn(|_| DelayLine::new(plan.capacity as usize)),
        }
    }

    /// The first `n` samples of every part.
    pub(crate) fn block(&mut self, n: usize) -> Parts<'_> {
        self.parts.each_mut().map(|p| p.each_mut().map(|side| &mut side[..n]))
    }

    /// Have every part wait for the latest.
    pub(crate) fn align(&mut self, wait: &[u32; PARTS], n: usize) {
        for ((line, wait), [l, r]) in self.lines.iter_mut().zip(wait).zip(&mut self.parts) {
            line.process(*wait as usize, &mut l[..n], &mut r[..n]);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.lines.iter_mut().for_each(DelayLine::clear);
    }
}
