//! **Probes** — hearing the signal at any point of the graph, from outside.
//!
//! A meter says how loud a node is; a probe is the signal itself: what arrives
//! at a bus, what a compressor did, what one track adds to the master. A
//! client names up to [`MAX_PROBES`] [`ProbePoint`]s, and the audio thread
//! copies those points' blocks into a ring the client reads.
//!
//! # Named by id, wired by index
//!
//! A point names a node and a processor, so it survives any edit that keeps
//! them. The audio thread wants indices, so a `Bank` is wired to the running
//! program the first block after either of them changes, with a search and a
//! sort over at most 64 entries and nothing allocated. A point the program
//! does not hold is silent, and says so ([`Heard::lag`] is `None`).
//!
//! # What it costs when nobody is looking
//!
//! One `Option` check a block and one empty range a node. The ring and the
//! staging buffer are made with the bank and go with it, off the audio thread
//! both times: a bank arrives whole over one ring and leaves over another, as
//! a program does.
//!
//! # A reader that falls behind
//!
//! Loses whole blocks, never part of one and never the audio thread's time. A
//! block goes in only if all of it fits. Blocks carry the engine's own frame
//! [`clock`](ProbeBlock::clock), which counts the lost ones too, so a reader
//! sees exactly what it missed as a gap in the count.
//!
//! # Latency
//!
//! The signal after a look-ahead limiter is late, and so is everything after
//! it. The probe does not hold anything back to hide that: the audio thread
//! would need a delay line per point. It says how late each point runs
//! ([`Heard::lag`]), worked out from the same latencies the compensating
//! delays are, and the reader lines the points up: the sample a point heard at
//! clock `c` belongs at `c - lag`. Subtract it and every point of the graph is
//! on one time axis: both sides of a plugin, and parallel branches alike.

use std::ops::Range;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::id::{NodeId, ProcId};
use crate::program::Program;
use crate::state::Config;

/// How many points can be heard at once. A bit per point in one word, and a
/// bound on what a block can be asked to copy.
pub const MAX_PROBES: usize = 64;

/// How much audio the ring holds, for a reader that looks once a frame and
/// sometimes misses a few.
const RING_SECONDS: f32 = 0.35;

/// The shortest block the ring's headers are sized for. A shorter one costs
/// ring depth, not correctness.
const SHORT_BLOCK: usize = 32;

/// How many changes of mind can be waiting for the audio thread.
const BANK_SLOTS: usize = 8;

/// A place in the graph to listen.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum ProbePoint {
    /// Everything that reaches a node: what is routed and sent to it, its own
    /// clips, its monitored input. Before its input trim.
    Arriving(NodeId),
    /// The same after the trim and polarity: what its first processor is given.
    Input(NodeId),
    /// After one of a node's processors — bypassed or not, so a chain keeps
    /// its shape when a plugin is switched off.
    After(NodeId, ProcId),
    /// One part of what one of a node's processors takes the sound into, before
    /// anything on that part. Silent while nothing is on it.
    Part(NodeId, ProcId, u8),
    /// The node's output as it arrives where it is routed: after the fader,
    /// the pan and the compensating delay.
    Output(NodeId),
    /// What a send adds to its destination, at the send's level.
    Send { from: NodeId, to: NodeId },
    /// The master sum, before the master fader.
    Master,
    /// The mix: after the master fader, before the metronome and the monitor
    /// section.
    MasterOut,
}

impl ProbePoint {
    /// The node it is on, or `None` for the master's two.
    pub fn node(self) -> Option<NodeId> {
        match self {
            ProbePoint::Arriving(n)
            | ProbePoint::Input(n)
            | ProbePoint::After(n, _)
            | ProbePoint::Part(n, ..)
            | ProbePoint::Output(n) => Some(n),
            ProbePoint::Send { from, .. } => Some(from),
            ProbePoint::Master | ProbePoint::MasterOut => None,
        }
    }
}

/// Where in a node's block a point is taken, by the running program's indices.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    Arriving,
    Input,
    /// After the processor at this place in the chain.
    After(u32),
    /// A part of what that one takes apart.
    Part(u32, u8),
    Output,
    /// The send at this place in the node's list.
    Send(u32),
    Master,
    MasterOut,
}

/// The master's two points are wired to this "node", which sorts last.
const MASTER: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
struct Wire {
    node: u32,
    stage: Stage,
    slot: u32,
}

/// What a block says about itself.
#[derive(Clone, Copy, Debug)]
struct Head {
    clock: u64,
    at: u64,
    frames: u32,
    playing: bool,
}

/// Where a bank's blocks go.
enum Out {
    /// To a client, over a ring: the audio thread's.
    Ring {
        heads: Producer<Head>,
        samples: Producer<f32>,
    },
    /// Kept whole, for an offline render — where a hole is not a fair price
    /// and the caller is not on a deadline.
    Keep(Vec<Probed>),
}

/// One set of points, and everything needed to hear them.
pub(crate) struct Bank {
    points: Vec<ProbePoint>,
    /// `points` against the running program, sorted by node. Only the first
    /// `wired` mean anything.
    wires: [Wire; MAX_PROBES],
    wired: usize,
    /// How late each point runs, or `None` where the program has no such
    /// point. By slot.
    lag: [Option<u32>; MAX_PROBES],
    /// Which slots this block has filled.
    got: u64,
    /// A block of every point, left then right, `max_block` frames each.
    staged: Vec<f32>,
    stride: usize,
    out: Out,
}

impl Bank {
    fn new(points: &[ProbePoint], cfg: &Config, out: Out) -> Self {
        let points = points[..points.len().min(MAX_PROBES)].to_vec();
        Self {
            staged: vec![0.0; points.len() * 2 * cfg.max_block],
            stride: cfg.max_block,
            points,
            wires: [Wire {
                node: MASTER,
                stage: Stage::Master,
                slot: 0,
            }; MAX_PROBES],
            wired: 0,
            lag: [None; MAX_PROBES],
            got: 0,
            out,
        }
    }

    /// Find every point in `program`. Allocates nothing.
    fn wire(&mut self, program: &Program) {
        self.wired = 0;
        for (slot, &point) in self.points.iter().enumerate() {
            let found = find(point, program);
            self.lag[slot] = found.map(|(_, _, lag)| lag);
            if let Some((node, stage, _)) = found {
                self.wires[self.wired] = Wire {
                    node,
                    stage,
                    slot: slot as u32,
                };
                self.wired += 1;
            }
        }
        self.wires[..self.wired].sort_unstable_by_key(|w| w.node);
    }

    fn on(&self, node: u32) -> Range<usize> {
        let wires = &self.wires[..self.wired];
        let from = wires.partition_point(|w| w.node < node);
        let n = wires[from..].partition_point(|w| w.node == node);
        from..from + n
    }

    fn take(&mut self, on: Range<usize>, stage: Stage, l: &[f32], r: &[f32], gain: f32) {
        for k in on {
            let w = self.wires[k];
            if w.stage != stage {
                continue;
            }
            let at = w.slot as usize * 2 * self.stride;
            let (a, b) = self.staged[at..at + 2 * self.stride].split_at_mut(self.stride);
            if gain == 1.0 {
                a[..l.len()].copy_from_slice(l);
                b[..r.len()].copy_from_slice(r);
            } else {
                for (out, x) in a.iter_mut().zip(l) {
                    *out = x * gain;
                }
                for (out, x) in b.iter_mut().zip(r) {
                    *out = x * gain;
                }
            }
            self.got |= 1 << w.slot;
        }
    }

    /// Send the staged block off. One that does not fit is lost whole, and the
    /// next one's clock says so.
    fn finish(&mut self, head: Head) {
        let n = head.frames as usize;
        // A point nothing passed through this block (a hole in the graph, a
        // track that is not audible) is silent, not the block before again.
        for slot in 0..self.points.len() {
            if self.got & (1 << slot) == 0 {
                let at = slot * 2 * self.stride;
                self.staged[at..at + n].fill(0.0);
                self.staged[at + self.stride..at + self.stride + n].fill(0.0);
            }
        }
        let side = |slot: usize, right: usize| {
            let at = (slot * 2 + right) * self.stride;
            &self.staged[at..at + n]
        };
        match &mut self.out {
            Out::Ring { heads, samples } => {
                let want = self.points.len() * (1 + 2 * n);
                if samples.slots() < want || heads.is_full() {
                    return;
                }
                for (slot, lag) in self.lag[..self.points.len()].iter().enumerate() {
                    // A lag is a whole number far below 2^24, so it keeps its
                    // value in the ring the samples travel in.
                    let _ = samples.push(lag.map_or(-1.0, |n| n as f32));
                    for right in 0..2 {
                        push(samples, side(slot, right));
                    }
                }
                // After the samples, so a header is never seen without them.
                let _ = heads.push(head);
            }
            Out::Keep(kept) => {
                for (slot, p) in kept.iter_mut().enumerate() {
                    p.lag = self.lag[slot];
                    p.l.extend_from_slice(side(slot, 0));
                    p.r.extend_from_slice(side(slot, 1));
                }
            }
        }
    }
}

/// Copy `xs` in. The caller has checked there is room.
fn push(ring: &mut Producer<f32>, xs: &[f32]) {
    let Ok(mut chunk) = ring.write_chunk(xs.len()) else {
        return;
    };
    let (a, b) = chunk.as_mut_slices();
    let split = a.len();
    a.copy_from_slice(&xs[..split]);
    b.copy_from_slice(&xs[split..]);
    chunk.commit_all();
}

/// Where `point` is in `program`, and how late its signal runs there.
pub(crate) fn find(point: ProbePoint, program: &Program) -> Option<(u32, Stage, u32)> {
    let Some(id) = point.node() else {
        let stage = match point {
            ProbePoint::Master => Stage::Master,
            _ => Stage::MasterOut,
        };
        return Some((MASTER, stage, program.master_arrival()));
    };
    let i = program.nodes().binary_search_by_key(&id, |n| n.id).ok()?;
    let plan = &program.nodes()[i];
    let of = |proc| {
        let mut chain = plan.chain.iter().map(|&p| program.procs()[p as usize]);
        let k = chain.position(|p| p.id == proc)?;
        Some((k as u32, program.procs()[plan.chain[k] as usize]))
    };
    let all = plan.arrival + plan.spent;
    let (stage, lag) = match point {
        ProbePoint::Arriving(_) => (Stage::Arriving, plan.arrival),
        ProbePoint::Input(_) => (Stage::Input, plan.arrival),
        ProbePoint::After(_, proc) => {
            let (k, p) = of(proc)?;
            (Stage::After(k), p.out)
        }
        ProbePoint::Part(_, proc, part) => {
            let (k, p) = of(proc)?;
            (Stage::Part(k, part), p.late + if p.bypass { 0 } else { p.latency })
        }
        ProbePoint::Output(_) => (Stage::Output, all + plan.delay),
        ProbePoint::Send { to, .. } => {
            let k = plan
                .sends
                .iter()
                .position(|s| program.nodes()[s.dest as usize].id == to)?;
            // A pre-fader send leaves before the compensating delay.
            let delay = if plan.sends[k].pre { 0 } else { plan.delay };
            (Stage::Send(k as u32), all + delay)
        }
        ProbePoint::Master | ProbePoint::MasterOut => return None,
    };
    Some((i as u32, stage, lag))
}

/// The engine's end: the bank in use, and the two rings banks travel by.
pub(crate) struct Probes {
    bank: Option<Box<Bank>>,
    /// The bank does not match the running program.
    stale: bool,
    inbox: Consumer<Option<Box<Bank>>>,
    back: Producer<Box<Bank>>,
    /// Frames rendered for a device since the engine was built.
    clock: u64,
}

impl Probes {
    pub(crate) fn new() -> (Self, ProbePort) {
        let (tx, inbox) = RingBuffer::new(BANK_SLOTS);
        let (back, returned) = RingBuffer::new(BANK_SLOTS);
        let engine = Self {
            bank: None,
            stale: false,
            inbox,
            back,
            clock: 0,
        };
        (engine, ProbePort { tx, returned })
    }

    /// Take the newest bank sent, and send back the one it replaces. If there
    /// is no room to send one back, the change waits rather than dropping it
    /// here.
    pub(crate) fn pump(&mut self) {
        while !self.inbox.is_empty() && !self.back.is_full() {
            let Ok(next) = self.inbox.pop() else { return };
            if let Some(old) = std::mem::replace(&mut self.bank, next) {
                let _ = self.back.push(old);
            }
            self.stale = true;
        }
    }

    /// The program changed, so nothing is where it was.
    pub(crate) fn rewire(&mut self) {
        self.stale = true;
    }

    /// Use `bank` for as long as an offline render runs, or put back what it
    /// displaced.
    pub(crate) fn swap(&mut self, bank: Option<Box<Bank>>) -> Option<Box<Bank>> {
        self.stale = true;
        std::mem::replace(&mut self.bank, bank)
    }

    #[inline]
    pub(crate) fn begin(&mut self, program: &Program) {
        let Some(bank) = self.bank.as_deref_mut() else {
            return;
        };
        if std::mem::take(&mut self.stale) {
            bank.wire(program);
        }
        bank.got = 0;
    }

    /// The wires on the node at this index: empty unless somebody is
    /// listening to it.
    #[inline]
    pub(crate) fn on(&self, node: usize) -> Range<usize> {
        self.bank
            .as_deref()
            .map_or(0..0, |bank| bank.on(node as u32))
    }

    /// Copy a block for every wire in `on` that is at `stage`.
    #[inline]
    pub(crate) fn take(&mut self, on: &Range<usize>, stage: Stage, l: &[f32], r: &[f32]) {
        self.take_at(on, stage, l, r, 1.0);
    }

    /// The same at a gain: what a send adds.
    #[inline]
    pub(crate) fn take_at(
        &mut self,
        on: &Range<usize>,
        stage: Stage,
        l: &[f32],
        r: &[f32],
        gain: f32,
    ) {
        if on.is_empty() {
            return;
        }
        if let Some(bank) = self.bank.as_deref_mut() {
            bank.take(on.clone(), stage, l, r, gain);
        }
    }

    #[inline]
    pub(crate) fn master(&mut self, stage: Stage, l: &[f32], r: &[f32]) {
        if let Some(bank) = self.bank.as_deref_mut() {
            let on = bank.on(MASTER);
            bank.take(on, stage, l, r, 1.0);
        }
    }

    #[inline]
    pub(crate) fn finish(&mut self, at: u64, playing: bool, n: usize, offline: bool) {
        if let Some(bank) = self.bank.as_deref_mut() {
            bank.finish(Head {
                clock: self.clock,
                at,
                frames: n as u32,
                playing,
            });
        }
        if !offline {
            self.clock += n as u64;
        }
    }

    /// What an offline render's bank has kept since it was last emptied.
    pub(crate) fn kept(&mut self) -> &mut [Probed] {
        match self.bank.as_deref_mut().map(|b| &mut b.out) {
            Some(Out::Keep(kept)) => kept,
            _ => &mut [],
        }
    }
}

/// A bank that keeps everything, for an offline render.
pub(crate) fn keeping(points: &[ProbePoint], cfg: &Config) -> Box<Bank> {
    let kept = points
        .iter()
        .take(MAX_PROBES)
        .map(|&point| Probed {
            point,
            lag: None,
            l: Vec::new(),
            r: Vec::new(),
        })
        .collect();
    Box::new(Bank::new(points, cfg, Out::Keep(kept)))
}

/// One point's signal, captured during an offline render.
#[derive(Clone, Debug, PartialEq)]
pub struct Probed {
    pub point: ProbePoint,
    /// See [`Heard::lag`].
    pub lag: Option<u32>,
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

/// The session's end: where a new set of points goes in, and old ones come out
/// to be dropped.
pub(crate) struct ProbePort {
    tx: Producer<Option<Box<Bank>>>,
    returned: Consumer<Box<Bank>>,
}

impl ProbePort {
    /// Listen to `points` from the next block on. `None` if the engine has not
    /// taken the last few changes yet: ask again later.
    pub(crate) fn listen(&mut self, points: &[ProbePoint], cfg: &Config) -> Option<ProbeReader> {
        self.collect();
        if self.tx.is_full() {
            return None;
        }
        let frames = (cfg.sample_rate * RING_SECONDS) as usize;
        let frames = frames.max(cfg.max_block * 8);
        let blocks = frames / SHORT_BLOCK;
        let n = points.len().min(MAX_PROBES);
        let (heads, heads_rx) = RingBuffer::new(blocks);
        let (samples, samples_rx) = RingBuffer::new(n * (2 * frames + blocks));
        let bank = Bank::new(points, cfg, Out::Ring { heads, samples });
        let reader = ProbeReader {
            points: bank.points.clone(),
            heads: heads_rx,
            samples: samples_rx,
            block: Vec::new(),
        };
        let _ = self.tx.push(Some(Box::new(bank)));
        Some(reader)
    }

    /// Listen to nothing. `false` if it has to be asked again, as above.
    pub(crate) fn stop(&mut self) -> bool {
        self.collect();
        self.tx.push(None).is_ok()
    }

    /// Drop the banks the engine has finished with, on this thread.
    pub(crate) fn collect(&mut self) {
        while self.returned.pop().is_ok() {}
    }
}

/// The client's end of one set of points.
pub struct ProbeReader {
    points: Vec<ProbePoint>,
    heads: Consumer<Head>,
    samples: Consumer<f32>,
    block: Vec<f32>,
}

impl ProbeReader {
    /// What was asked for, in the order it was asked.
    pub fn points(&self) -> &[ProbePoint] {
        &self.points
    }

    /// Whether a block is waiting.
    pub fn ready(&self) -> bool {
        !self.heads.is_empty()
    }

    /// The next block, if there is one.
    pub fn read(&mut self) -> Option<ProbeBlock<'_>> {
        let head = self.heads.pop().ok()?;
        let want = self.points.len() * (1 + 2 * head.frames as usize);
        let chunk = self.samples.read_chunk(want).ok()?;
        let (a, b) = chunk.as_slices();
        self.block.clear();
        self.block.extend_from_slice(a);
        self.block.extend_from_slice(b);
        chunk.commit_all();
        Some(ProbeBlock {
            points: &self.points,
            clock: head.clock,
            at: head.at,
            playing: head.playing,
            frames: head.frames as usize,
            data: &self.block,
        })
    }
}

/// One block of every point in a set.
#[derive(Clone, Copy, Debug)]
pub struct ProbeBlock<'a> {
    points: &'a [ProbePoint],
    /// Frames the engine had rendered when this block began. The next block's
    /// is this plus [`frames`](Self::frames), or blocks were lost between
    /// them.
    pub clock: u64,
    /// Where the transport was, in samples.
    pub at: u64,
    /// Whether it was rolling. The graph runs either way.
    pub playing: bool,
    pub frames: usize,
    data: &'a [f32],
}

/// One point's part of a [`ProbeBlock`].
#[derive(Clone, Copy, Debug)]
pub struct Heard<'a> {
    pub point: ProbePoint,
    /// How many samples late the signal runs here: the one heard at clock `c`
    /// belongs, with every other point's, at `c - lag`. `None` if the running
    /// graph has no such point, and what is here is silence.
    pub lag: Option<u32>,
    pub l: &'a [f32],
    pub r: &'a [f32],
}

impl<'a> ProbeBlock<'a> {
    pub fn heard(&self) -> impl Iterator<Item = Heard<'a>> + '_ {
        let n = self.frames;
        self.points
            .iter()
            .zip(self.data.chunks_exact(1 + 2 * n))
            .map(move |(&point, d)| Heard {
                point,
                lag: (d[0] >= 0.0).then_some(d[0] as u32),
                l: &d[1..1 + n],
                r: &d[1 + n..],
            })
    }
}
