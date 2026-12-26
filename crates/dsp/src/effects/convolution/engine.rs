//! **The convolution itself**: every sample that goes in, times every sample of
//! an impulse response, at once and for next to nothing.
//!
//! The response is cut in pieces. The first 128 samples of it are multiplied
//! out one by one ([`HEAD`]), so that the first of them is heard in the very
//! sample that caused it. The rest is done by transforms, in three sizes
//! ([`SIZES`]), each piece as large as how late it is allows.
//!
//! # No block is asked for more than its share
//!
//! A transform of 8192 points falls due every 4096 samples, and done when it
//! falls due it would all be in one block. So a piece of that size is only used
//! for what is heard at least twice as late as it is long, which leaves the time
//! of a whole piece to work it out in. The work is a list of small things (a
//! part of a pass, one stretch of the response), and every 64 samples as much of
//! the list is done as brings it level with the clock. No thread is needed
//! for that, and nothing is ever waited for.
//!
//! All of it goes by a clock in samples and not by the blocks the host happens
//! to use, so those do not change a bit of what comes out.
//!
//! # Changing the response
//!
//! What has gone in is remembered as spectra, which are of the sound alone: a new
//! response is multiplied with all that has gone in already, and is there as if
//! it always had been. Each size works both out for as long as it takes to
//! fade from the one to the other.

use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

use applause_plugin::Inbox;

use super::super::common::ease;
use super::fourier::{Fourier, Lanes, Pair, V};
use super::sums::*;

/// How much of the response is multiplied out, and how often the rest is seen
/// to.
pub const HEAD: usize = 128;

/// How often the larger pieces are seen to: twice as often, so that a small
/// block with a tick in it is not asked for much more than one without.
const TURN: usize = HEAD / 2;

/// The sizes of the pieces, and where in the response the first of each is.
const SIZES: [(usize, usize); 3] = [(128, 128), (1024, 2048), (4096, 8192)];

/// The largest of them.
const LARGEST: usize = SIZES[SIZES.len() - 1].0;

/// How long a change of response takes at least, in samples.
const FADE: usize = 1024;

/// An impulse response, cut up and transformed.
pub struct Ir {
    /// Whether each side is heard on both, which takes four responses, or only
    /// on its own, which takes two.
    pub(super) crosses: bool,
    frames: usize,
    /// The first of it, backwards.
    pub(super) head: [[f32; HEAD]; 4],
    /// For each size, its pieces one after another: two or four spectra, eight
    /// bins at a time, a real part and an imaginary part each.
    parts: [Vec<V>; SIZES.len()],
    counts: [usize; SIZES.len()],
}

/// The transforms, which everybody shares.
fn fourier(level: usize) -> &'static Arc<Fourier> {
    static ALL: OnceLock<[Arc<Fourier>; SIZES.len()]> = OnceLock::new();
    &ALL.get_or_init(|| SIZES.map(|(n, _)| Arc::new(Fourier::new(2 * n))))[level]
}

/// How many groups of eight bins a piece has.
const fn groups(n: usize) -> usize {
    n / 8 + 1
}

impl Ir {
    /// Of what each side sends to itself, or, with four, of left to left, left
    /// to right, right to left and right to right. Slow: off the audio thread.
    pub fn new(sides: &[&[f32]]) -> Self {
        let crosses = sides.len() >= 4;
        let two = [
            sides.first().copied().unwrap_or(&[]),
            sides.get(1).or(sides.first()).copied().unwrap_or(&[]),
        ];
        let sides = if crosses { &sides[..4] } else { &two[..] };
        let frames = sides.iter().map(|s| s.len()).max().unwrap_or(0);
        let lanes = Lanes::here();
        let mut head = [[0.0; HEAD]; 4];
        for (head, side) in head.iter_mut().zip(sides) {
            for (to, x) in head.iter_mut().rev().zip(*side) {
                *to = *x;
            }
        }
        let mut counts = [0; SIZES.len()];
        let parts = std::array::from_fn(|k| {
            let (n, from) = SIZES[k];
            let until = SIZES.get(k + 1).map_or(usize::MAX, |s| s.1).min(frames);
            counts[k] = until.saturating_sub(from).div_ceil(n);
            let mut out = Vec::with_capacity(counts[k] * groups(n) * sides.len() * 2);
            let fourier = fourier(k);
            let mut x: Pair = [vec![0.0; 2 * n], vec![0.0; 2 * n]];
            let mut spare = x.clone();
            let mut bins = [vec![[V::default(); 4]; groups(n)], Vec::new()];
            bins[1] = bins[0].clone();
            // The halves left out of `split` twice, and the transform back.
            let scale = 1.0 / (4 * 2 * n) as f32;
            for part in 0..counts[k] {
                let at = from + part * n;
                for (pair, bins) in sides.chunks(2).zip(&mut bins) {
                    for (x, side) in x.iter_mut().zip(pair) {
                        x.fill(0.0);
                        let piece = side.get(at..).unwrap_or(&[]);
                        for (x, h) in x.iter_mut().zip(&piece[..n.min(piece.len())]) {
                            *x = h * scale;
                        }
                    }
                    fourier.forward(lanes, &mut x, &mut spare);
                    split(lanes, [&x[0], &x[1]], bins, 0, groups(n));
                }
                for g in 0..groups(n) {
                    out.extend(bins[0][g]);
                    if crosses {
                        out.extend(bins[1][g]);
                    }
                }
            }
            out
        });
        Self {
            crosses,
            frames,
            head,
            parts,
            counts,
        }
    }

    /// How many of the largest pieces it has, which is as many of them as have
    /// to be remembered of what goes in.
    fn large(&self) -> usize {
        self.counts[SIZES.len() - 1]
    }

    /// How long it is, in samples.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// What it takes, in bytes.
    pub fn bytes(&self) -> usize {
        let floats: usize = self.parts.iter().map(|p| p.len() * 8).sum();
        4 * floats + std::mem::size_of::<Self>()
    }
}

/// Room to remember one more piece of what goes in.
pub struct Block {
    bins: Vec<Bins>,
    /// There is nothing in it.
    silent: bool,
}

impl Block {
    fn new(n: usize) -> Self {
        Self {
            bins: vec![Bins::default(); groups(n)],
            silent: true,
        }
    }
}

/// A response on its way to the audio thread, with as much memory as it will
/// need there; and what is no longer needed, on its way back. An empty one only
/// takes away what the one before it has left.
#[derive(Default)]
pub struct Parcel {
    ir: Option<Arc<Ir>>,
    room: Vec<Block>,
}

impl Parcel {
    /// Off the audio thread.
    pub fn new(ir: Arc<Ir>) -> Self {
        let room = (0..ir.large()).map(|_| Block::new(LARGEST)).collect();
        Self { ir: Some(ir), room }
    }
}

/// The two sums of a multiplication: what is heard on the left and on the
/// right.
type Sum = Vec<Bins>;

/// Where a piece of work has got to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Forward {
        pass: usize,
        from: usize,
    },
    Split,
    /// Of the response there is, or the one there is to be: all its pieces, and
    /// then again for the bins further up, so that the sum stays near at hand.
    Multiply {
        new: bool,
        tile: usize,
        part: usize,
    },
    Join {
        new: bool,
    },
    Back {
        new: bool,
        pass: usize,
        from: usize,
    },
    Store {
        new: bool,
    },
    Done,
}

impl Stage {
    fn multiply(new: bool) -> Self {
        let (tile, part) = (0, 0);
        Stage::Multiply { new, tile, part }
    }
}

/// How far one part of the convolution is from one response to the next. The
/// smaller the part, the sooner it is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// At the one there is.
    Here,
    /// So many samples along; both are worked out.
    Going(usize),
    There,
}

/// The two responses a part has to do with: the one it is at or leaving, and
/// the one it is going to.
type Between<'a> = [Option<&'a Ir>; 2];

/// How many groups of bins are summed at a time.
const TILE: usize = 64;

/// How many steps of a pass are done at once.
const PIECE: usize = 512;

/// One size of piece: what has gone in, and what is to come out.
struct Level {
    n: usize,
    fourier: Arc<Fourier>,
    /// The piece before, and the one being filled.
    input: Pair,
    /// Whether there is anything in either.
    heard: [bool; 2],
    /// What has gone in, the newest first.
    ring: VecDeque<Block>,
    x: Pair,
    spare: Pair,
    sum: Sum,
    /// What is being played, and what is being worked out for afterwards.
    play: Pair,
    made: Pair,
    /// Whether there is nothing in either.
    still: [bool; 2],
    stage: Stage,
    /// Work done and to do, in nanoseconds or thereabouts.
    spent: u32,
    total: u32,
    way: Way,
    /// To go to the new response with the next piece.
    leaves: bool,
    /// At once, or a piece later.
    at_once: bool,
}

impl Level {
    fn new(k: usize, room: usize) -> Self {
        let (n, from) = SIZES[k];
        let pair = |n: usize| [vec![0.0; n], vec![0.0; n]];
        let until = SIZES.get(k + 1).map(|s| s.1);
        let blocks = until.map_or(0, |until| (until - from) / n);
        let mut ring = VecDeque::with_capacity(blocks.max(room) + 1);
        ring.extend((0..blocks).map(|_| Block::new(n)));
        Self {
            n,
            fourier: Arc::clone(fourier(k)),
            input: pair(2 * n),
            heard: [false; 2],
            ring,
            x: pair(2 * n),
            spare: pair(2 * n),
            sum: vec![Bins::default(); groups(n)],
            play: pair(n),
            made: pair(n),
            still: [true; 2],
            stage: Stage::Done,
            spent: 0,
            total: 0,
            way: Way::Here,
            leaves: false,
            at_once: from == n,
        }
    }

    /// Take in `HEAD` samples, which end at `clock`.
    fn feed(&mut self, new: [&[f32]; 2], loud: bool, clock: usize) {
        let at = self.n + (clock + self.n - HEAD) % self.n;
        for (input, new) in self.input.iter_mut().zip(new) {
            input[at..at + HEAD].copy_from_slice(new);
        }
        self.heard[1] |= loud;
    }

    /// How long a pass of `steps` takes.
    fn pass_cost(steps: usize) -> u32 {
        steps as u32 * 5 / 4
    }

    /// Of so many groups of bins of a piece.
    fn multiply_cost(groups: usize, ir: &Ir) -> u32 {
        (groups * if ir.crosses { 16 } else { 9 }) as u32
    }

    /// The rest that one response takes.
    fn rest_cost(&self) -> u32 {
        let passes = self.fourier.passes() as u32 * Self::pass_cost(self.fourier.steps());
        passes + self.n as u32 * 2
    }

    /// How long the way is.
    fn long(&self) -> usize {
        FADE.max(self.n)
    }

    /// Begin with the piece that has just been filled.
    fn begin(&mut self, k: usize, irs: Between<'_>) {
        if std::mem::take(&mut self.leaves) {
            self.way = Way::Going(0);
        }
        let [old, new] = self.between(irs);
        let silent = self.heard == [false; 2];
        let count = |ir: Option<&Ir>| ir.map_or(0, |ir| ir.counts[k]);
        let most = count(old).max(count(new)).min(self.ring.len());
        if most > 0 {
            let mut block = self.ring.pop_back().expect("there are some");
            block.silent = silent;
            self.ring.push_front(block);
        } else {
            // Nobody wants to know, so what is remembered is out of date.
            self.ring.iter_mut().for_each(|b| b.silent = true);
        }
        (self.spent, self.total) = (0, 0);
        let sounds = |ir: Option<&Ir>| {
            let blocks = self.ring.iter().take(count(ir));
            blocks.filter(|b| !b.silent).count() as u32
        };
        let (was, is) = (sounds(old), sounds(new));
        if was + is == 0 {
            // Nothing in it: it costs nothing.
            self.stage = Stage::Done;
            if !std::mem::replace(&mut self.still[1], true) {
                self.made.iter_mut().for_each(|m| m.fill(0.0));
            }
            if let Way::Going(_) = self.way {
                self.way = Way::Going(self.long());
            }
        } else {
            self.still[1] = false;
            for (sounding, ir) in [(was, old), (is, new)] {
                if let Some(ir) = ir {
                    let all = Self::multiply_cost(groups(self.n), ir);
                    self.total += self.rest_cost() + sounding * all;
                }
            }
            if silent {
                self.stage = Stage::multiply(false);
            } else {
                for (x, input) in self.x.iter_mut().zip(&self.input) {
                    x.copy_from_slice(input);
                }
                self.stage = Stage::Forward { pass: 0, from: 0 };
                self.total += self.rest_cost();
            }
        }
        let n = self.n;
        for input in &mut self.input {
            input.copy_within(n.., 0);
        }
        self.heard = [self.heard[1], false];
    }

    /// The response it is at, and the one it is going to if it is.
    fn between<'a>(&self, [old, new]: Between<'a>) -> Between<'a> {
        match self.way {
            Way::Here => [old, None],
            Way::Going(_) => [old, new],
            Way::There => [new, None],
        }
    }

    /// Do one thing, and say about how long it took.
    fn step(&mut self, k: usize, lanes: Lanes, irs: Between<'_>) -> u32 {
        let [old, new] = self.between(irs);
        let of = |is_new: bool| if is_new { new } else { old };
        let all = groups(self.n);
        let (next, cost) = match self.stage {
            Stage::Forward { pass, from } => {
                let (at, cost) = self.transform(lanes, pass, from, false);
                let next = match at {
                    Some((pass, from)) => Stage::Forward { pass, from },
                    None => Stage::Split,
                };
                (next, cost)
            }
            Stage::Split => {
                let [re, im] = &self.x;
                split(lanes, [re, im], &mut self.ring[0].bins, 0, all);
                (Stage::multiply(false), self.n as u32)
            }
            Stage::Multiply { new, tile, part } => {
                let bins = tile..(tile + TILE).min(all);
                if part == 0 {
                    self.sum[bins.clone()].fill(Bins::default());
                }
                let ir = of(new).filter(|ir| part < ir.counts[k] && part < self.ring.len());
                let Some(ir) = ir else {
                    self.stage = match bins.end < all {
                        true => Stage::Multiply {
                            new,
                            tile: bins.end,
                            part: 0,
                        },
                        false => Stage::Join { new },
                    };
                    return 0;
                };
                let next = Stage::Multiply {
                    new,
                    tile,
                    part: part + 1,
                };
                let block = &self.ring[part];
                if block.silent {
                    self.stage = next;
                    return 0;
                }
                let wide = if ir.crosses { 8 } else { 4 };
                let h = &ir.parts[k][part * all * wide..][bins.start * wide..bins.end * wide];
                let (x, sum) = (&block.bins[bins.clone()], &mut self.sum[bins.clone()]);
                match ir.crosses {
                    true => multiply_four(lanes, x, h, sum),
                    false => multiply_two(lanes, x, h, sum),
                }
                (next, Self::multiply_cost(bins.len(), ir))
            }
            Stage::Join { new } => {
                let [re, im] = &mut self.x;
                join(lanes, &self.sum, re, im);
                let (pass, from) = (0, 0);
                (Stage::Back { new, pass, from }, self.n as u32)
            }
            Stage::Back { new, pass, from } => {
                let (at, cost) = self.transform(lanes, pass, from, true);
                let next = match at {
                    Some((pass, from)) => Stage::Back { new, pass, from },
                    None => Stage::Store { new },
                };
                (next, cost)
            }
            Stage::Store { new } => {
                self.store(new);
                let next = match (new, self.way) {
                    (false, Way::Going(_)) => Stage::multiply(true),
                    _ => Stage::Done,
                };
                (next, self.n as u32)
            }
            Stage::Done => (Stage::Done, 0),
        };
        self.stage = next;
        cost
    }

    /// A part of a pass, from `x` to `spare`, which are changed over when it is
    /// complete. Where to go on, if there is any more.
    fn transform(
        &mut self,
        lanes: Lanes,
        pass: usize,
        from: usize,
        back: bool,
    ) -> (Option<(usize, usize)>, u32) {
        let steps = self.fourier.steps();
        let to = (from + PIECE).min(steps);
        let ([xr, xi], [yr, yi]) = (&self.x, &mut self.spare);
        match back {
            false => (self.fourier).pass(lanes, pass, from..to, [xr, xi], [yr, yi]),
            true => (self.fourier).pass(lanes, pass, from..to, [xi, xr], [yi, yr]),
        }
        let cost = Self::pass_cost(to - from);
        if to < steps {
            return (Some((pass, to)), cost);
        }
        std::mem::swap(&mut self.x, &mut self.spare);
        let next = (pass + 1 < self.fourier.passes()).then_some((pass + 1, 0));
        (next, cost)
    }

    /// Keep what has come of it: the second half, the first being what a
    /// transform makes of the end running into the beginning.
    fn store(&mut self, new: bool) {
        let (n, long) = (self.n, self.long() as f32);
        for (made, x) in self.made.iter_mut().zip(&self.x) {
            let x = &x[n..];
            match (new, self.way) {
                (true, Way::Going(at)) => {
                    for (i, (made, x)) in made.iter_mut().zip(x).enumerate() {
                        *made += (x - *made) * ease(((at + i) as f32 / long).min(1.0));
                    }
                }
                _ => made.copy_from_slice(x),
            }
        }
        if let (true, Way::Going(at)) = (new, self.way) {
            self.way = Way::Going(at + n);
        }
    }

    /// The clock has come round to a whole piece: play what was worked out for
    /// now.
    fn turn_over(&mut self) {
        std::mem::swap(&mut self.play, &mut self.made);
        self.still.swap(0, 1);
    }

    /// Be level with the clock, which is at a multiple of [`TURN`].
    fn work(&mut self, k: usize, clock: usize, lanes: Lanes, irs: Between<'_>) {
        let at = clock % self.n;
        if at == 0 {
            if !self.at_once {
                self.turn_over();
            }
            self.begin(k, irs);
        }
        let (part, parts) = (at / TURN + 1, self.n / TURN);
        // What is due at once is not put off.
        let last = part == parts || self.at_once;
        let share = u64::from(self.total) * part as u64 / parts as u64;
        while self.stage != Stage::Done && (last || u64::from(self.spent) < share) {
            self.spent += self.step(k, lanes, irs);
        }
        if last {
            self.settle();
        }
        if self.at_once {
            self.turn_over();
        }
    }

    /// A piece of work is done. If it got all the way to the new response with
    /// it, that is the one it is at.
    fn settle(&mut self) {
        if matches!(self.way, Way::Going(at) if at >= self.long()) {
            self.way = Way::There;
        }
    }
}

/// Convolves two sides of sound with whatever response it was last given.
pub struct Convolver {
    lanes: Lanes,
    levels: [Level; SIZES.len()],
    /// The response there is, and the one it is going to.
    irs: [Box<Parcel>; 2],
    now: usize,
    moving: bool,
    /// What is multiplied out one by one has a way to go as well.
    head: Way,
    clock: usize,
    /// Samples since something last went in.
    quiet: usize,
    loud: bool,
}

impl Convolver {
    /// For responses of up to `longest` samples. What most of the memory goes on
    /// comes with them.
    pub fn new(longest: usize) -> Self {
        let room = longest.div_ceil(LARGEST) + 1;
        Self {
            lanes: Lanes::here(),
            levels: std::array::from_fn(|k| Level::new(k, room)),
            irs: Default::default(),
            now: 0,
            moving: false,
            head: Way::Here,
            clock: 0,
            quiet: usize::MAX,
            loud: false,
        }
    }

    /// The same sums without the wide registers, for a test.
    pub fn plain(mut self) -> Self {
        self.lanes = Lanes::Plain;
        self
    }

    /// Take a new response, if one has been left and the last has been arrived
    /// at. If there is nothing in here that could click, it is changed at once.
    pub fn receive(&mut self, inbox: &Inbox<Parcel>) -> bool {
        let other = 1 - self.now;
        if self.moving || !inbox.take(&mut self.irs[other]) {
            return false;
        }
        let new = &mut self.irs[other];
        let Some(ir) = &new.ir else {
            return false;
        };
        let ring = &mut self.levels[SIZES.len() - 1].ring;
        while ring.len() < ir.large().min(ring.capacity()) {
            let Some(block) = new.room.pop() else { break };
            ring.push_back(block);
        }
        match self.is_resting() {
            true => self.arrive(),
            false => {
                self.moving = true;
                self.head = Way::Going(0);
                self.levels.iter_mut().for_each(|l| l.leaves = true);
            }
        }
        true
    }

    /// Be at the new response, and leave with the old one what there is no more
    /// use for. The two change places, and every part stays at the one it is at.
    fn arrive(&mut self) {
        let was = self.now;
        self.now = 1 - was;
        self.moving = false;
        self.head = Way::Here;
        for level in &mut self.levels {
            (level.way, level.leaves) = (Way::Here, false);
        }
        let [a, b] = &mut self.irs;
        let (old, new) = if was == 0 { (a, b) } else { (b, a) };
        std::mem::swap(&mut old.room, &mut new.room);
        let want = new.ir.as_ref().map_or(0, |ir| ir.large());
        let ring = &mut self.levels[SIZES.len() - 1].ring;
        while ring.len() > want && old.room.len() < old.room.capacity() {
            old.room.extend(ring.pop_back());
        }
    }

    /// The response it is at, or leaving.
    pub fn ir(&self) -> Option<&Ir> {
        self.irs[self.now].ir.as_deref()
    }

    /// Whether it is between two responses, and can take no other.
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    fn between(&self) -> Between<'_> {
        [self.now, 1 - self.now].map(|k| self.irs[k].ir.as_deref())
    }

    /// Whether nothing is left in it, and nothing will come of nothing.
    pub fn is_resting(&self) -> bool {
        let [now, new] = self.between().map(|ir| ir.map_or(0, |ir| ir.frames));
        let longest = if self.moving { now.max(new) } else { now };
        self.quiet >= longest + 4 * LARGEST
    }

    /// Convolve as much as there is of `input`. What comes back within some 40
    /// ms is put in `early` and the rest in `late`.
    pub fn run(&mut self, input: [&[f32]; 2], early: [&mut [f32]; 2], late: [&mut [f32]; 2]) {
        let n = input[0].len();
        let (mut early, mut late) = (early, late);
        let silent = input.iter().all(|x| x.iter().all(|x| *x == 0.0));
        if silent && self.is_resting() {
            for out in early.iter_mut().chain(&mut late) {
                out[..n].fill(0.0);
            }
            if self.moving {
                self.arrive();
            }
            // As far round as if it had been at work.
            self.clock = (self.clock + n) % LARGEST;
            self.quiet = self.quiet.saturating_add(n);
            return;
        }
        let mut done = 0;
        while done < n {
            let at = self.clock % HEAD;
            let m = (HEAD - at).min(n - done);
            let piece = done..done + m;
            self.hear(input.map(|x| &x[piece.clone()]), at);
            self.first(at, early.each_mut().map(|e| &mut e[piece.clone()]));
            for (s, late) in late.iter_mut().enumerate() {
                let [_, b, c] = &self.levels;
                let (b, c) = (
                    &b.play[s][self.clock % b.n..][..m],
                    &c.play[s][self.clock % c.n..][..m],
                );
                for ((out, b), c) in late[piece.clone()].iter_mut().zip(b).zip(c) {
                    *out = b + c;
                }
            }
            self.clock += m;
            done += m;
            if at < TURN && at + m >= TURN {
                self.turn(self.clock - (at + m - TURN));
            }
            if self.clock % HEAD == 0 {
                self.tick();
                self.clock %= LARGEST;
            }
        }
    }

    /// Take in up to `HEAD` samples, `at` of which are there.
    fn hear(&mut self, new: [&[f32]; 2], at: usize) {
        let m = new[0].len();
        let mut quiet = m;
        for (input, new) in self.levels[0].input.iter_mut().zip(new) {
            let input = &mut input[HEAD + at..][..m];
            for (to, x) in input.iter_mut().zip(new) {
                // What is that small is only slow.
                *to = if x.abs() < 1e-25 { 0.0 } else { *x };
            }
            let last = input.iter().rposition(|x| *x != 0.0);
            quiet = quiet.min(last.map_or(m, |k| m - 1 - k));
        }
        self.loud |= quiet < m;
        self.quiet = match quiet < m {
            true => quiet,
            false => self.quiet.saturating_add(m),
        };
    }

    /// What is multiplied out one by one, and with it what the smallest pieces
    /// have to say.
    fn first(&mut self, at: usize, early: [&mut [f32]; 2]) {
        let m = early[0].len();
        let level = &self.levels[0];
        let mut out = [[0.0f32; HEAD]; 2];
        let input = [&level.input[0][..], &level.input[1]];
        let [old, new] = self.between();
        let ir = if self.head == Way::There { new } else { old };
        if let Some(ir) = ir {
            fir(self.lanes, ir, input, at, m, &mut out);
        }
        if let Way::Going(way) = self.head {
            let mut then = [[0.0f32; HEAD]; 2];
            if let Some(ir) = new {
                fir(self.lanes, ir, input, at, m, &mut then);
            }
            for (out, then) in out.iter_mut().zip(&then) {
                for (i, (out, then)) in out[..m].iter_mut().zip(then).enumerate() {
                    *out += (then - *out) * ease(((way + i) as f32 / FADE as f32).min(1.0));
                }
            }
        }
        for ((early, out), play) in early.into_iter().zip(&out).zip(&level.play) {
            for ((early, x), p) in early.iter_mut().zip(out).zip(&play[at..]) {
                *early = x + p;
            }
        }
        if let Way::Going(way) = self.head {
            self.head = match way + m >= FADE {
                true => Way::There,
                false => Way::Going(way + m),
            };
        }
    }

    /// Half of a tick has gone by: go on with what is due later.
    fn turn(&mut self, clock: usize) {
        let irs = [self.now, 1 - self.now].map(|k| self.irs[k].ir.as_deref());
        for (k, level) in self.levels.iter_mut().enumerate().skip(1) {
            level.work(k, clock, self.lanes, irs);
        }
    }

    /// `HEAD` samples have gone by.
    fn tick(&mut self) {
        let loud = std::mem::take(&mut self.loud);
        let (small, large) = self.levels.split_at_mut(1);
        let new = [&small[0].input[0][HEAD..], &small[0].input[1][HEAD..]];
        for level in large {
            level.feed(new, loud, self.clock);
        }
        small[0].heard[1] = loud;
        let irs = [self.now, 1 - self.now].map(|k| self.irs[k].ir.as_deref());
        for (k, level) in self.levels.iter_mut().enumerate() {
            level.work(k, self.clock, self.lanes, irs);
        }
        let there = |level: &Level| level.way == Way::There;
        if self.moving && self.head == Way::There && self.levels.iter().all(there) {
            self.arrive();
        }
    }
}
