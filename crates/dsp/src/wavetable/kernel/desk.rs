//! **What the oscillators are worked out from and into**: how each is set, what a
//! note's part of one is over a tick, and room for eight strands at a time.

use super::super::params::{Module, COPIES as C, FILTERS, LFOS, OSCS, PUSHERS, X};
use super::super::quick::{Amounts, Turning, Wires, EACH, QUICK};
use super::super::rows::{Bits, Line, Row, Rows, Stretch, Way, GROUP, LONGEST};
use super::super::warps::Kind;
use super::super::{cloud, edges, frames, harmonics, pluck, table};
use crate::fm::plan::Plan;
use crate::parts::bank::Bank;
use crate::parts::wide::Eight;

/// What can push: the oscillators, and after them the one underneath and the
/// noise.
pub const MAKERS: usize = OSCS + 2;
pub const SUB: usize = OSCS;
pub const NOISE: usize = OSCS + 1;
/// The first of the two filters, among all that can push.
pub const FILTER: usize = MAKERS;
/// Two filters and what goes past them, left and right of each.
pub const OUTS: usize = 6;
/// How many numbers of its own a strand has room for.
pub const KEEPS: usize = 10;
/// The most notes that go through together.
pub const TOGETHER: usize = 8;

/// An oscillator as it is set, the same for every note.
#[derive(Clone, Copy, Debug)]
pub struct Osc {
    pub module: Module,
    pub copies: usize,
    /// Each copy's place, −1 to 1, and what its pitch is times the note's.
    pub off: [f32; C],
    pub apart: [f32; C],
    /// How loud each is, left and right, and how loud it was a tick ago.
    pub loud: [[[f32; C]; 2]; 2],
    pub warps: [Kind; 2],
    pub stepped: bool,
    /// What else the module has that does not move: see each.
    pub picks: [f32; 4],
}

impl Default for Osc {
    fn default() -> Self {
        Self {
            module: Module::Table,
            copies: 1,
            off: [0.0; C],
            apart: [1.0; C],
            loud: [[[1.0; C]; 2]; 2],
            warps: [Kind::Off; 2],
            stepped: false,
            picks: [0.0; 4],
        }
    }
}

/// What is the same for every note.
#[derive(Clone, Copy, Debug)]
pub struct Common {
    pub osc: [Osc; OSCS],
    pub plan: Plan,
    /// Everything that is pushed at the speed of sound.
    pub wires: Wires,
    /// Which of the five are heard, and which are wanted as a note's own sum:
    /// by a filter, by a level, or by something that goes no faster than a tick.
    pub heard: u8,
    pub leads: u8,
    /// Those two of the five that are not in the plan and are wanted.
    pub under: [bool; 2],
    /// What sort of wave the one underneath has: its shape and its width.
    pub sub: [f32; 2],
    /// How much of a second a sample is.
    pub second: f32,
    /// How different the noise is on the two sides, 0 to 1.
    pub hiss_width: f32,
    /// Whether left and right differ.
    pub wide: bool,
    /// Whether anything is pushed by a filter's output.
    pub behind: bool,
    /// Which of all that push something that goes no faster than a tick, and so
    /// is moved by what they come to on average.
    pub follows: u8,
}

/// An oscillator of a note over a tick: where each thing is at its beginning,
/// and where at its end.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Turns a sample, and how many more there are in this tick because where
    /// it begins is being moved.
    pub step: [f32; 2],
    pub shift: f32,
    pub x: [[f32; X]; 2],
    /// How far apart the copies are in the first of those.
    pub fan: f32,
    pub loud: [[f32; OUTS]; 2],
    /// Where its level is, and how loud it would be with that all the way up:
    /// for one whose level is pushed.
    pub level: [f32; 2],
    pub full: [[f32; OUTS]; 2],
    /// The fastest it has gone round lately, pushes and all, in turns a sample.
    pub fastest: f32,
    /// How far apart its copies are, if that is not as everybody's, and how
    /// loud each is.
    pub apart: Option<[f32; C]>,
    pub each: Option<[[[f32; C]; 2]; 2]>,
    /// What it reads instead of its table, if that is made for it.
    pub made: Option<frames::Made>,
}

impl Default for Part {
    fn default() -> Self {
        Self {
            step: [0.0; 2],
            shift: 0.0,
            x: [[0.0; X]; 2],
            fan: 0.0,
            loud: [[0.0; OUTS]; 2],
            level: [0.0; 2],
            full: [[0.0; OUTS]; 2],
            fastest: 0.0,
            apart: None,
            each: None,
            made: None,
        }
    }
}

impl Part {
    /// Be on the way from where it was going to somewhere else.
    pub fn go_on(&mut self) {
        self.step[0] = self.step[1];
        self.x[0] = self.x[1];
        self.loud[0] = self.loud[1];
        self.level[0] = self.level[1];
        self.full[0] = self.full[1];
    }
    /// Be there.
    pub fn stand(&mut self) {
        self.step[0] = self.step[1];
        self.x[0] = self.x[1];
        self.loud[0] = self.loud[1];
        self.level[0] = self.level[1];
        self.full[0] = self.full[1];
        self.shift = 0.0;
    }
    pub(super) fn silent(&self) -> bool {
        self.loud == [[0.0; OUTS]; 2]
    }
}

/// What the strands of an oscillator of a note are between one tick and the
/// next.
#[derive(Clone, Copy, Debug)]
pub struct Strands {
    pub phase: [u32; C],
    /// Whatever the module keeps, as bits.
    pub keeps: [[u32; C]; KEEPS],
    /// The last sample, and the one before it.
    pub last: [[f32; C]; 2],
    /// Where in its wave each was at that, pushed as far as it was, and 1 if there
    /// was one: a note that begins has been nowhere, and is there at once.
    pub was: [u32; C],
    pub known: [f32; C],
}

impl Default for Strands {
    fn default() -> Self {
        Self {
            phase: [0; C],
            keeps: [[0; C]; KEEPS],
            last: [[0.0; C]; 2],
            was: [0; C],
            known: [0.0; C],
        }
    }
}

/// A group's samples, after the last two of the tick before.
pub type Made = [Row; LONGEST + 2];

/// What the others do to an oscillator, added up.
pub struct Pushes {
    pub turns: Rows,
    pub faster: Rows,
    /// How much higher, in octaves; what that comes to is then in `faster`.
    pub pitch: Rows,
    /// What it is multiplied by.
    pub gain: Rows,
    /// How much further each of the module's knobs is.
    pub own: [Rows; X],
    /// What one of them makes, once it is bent or multiplied by another.
    pub(super) made: Rows,
}

/// Which of those there is anything in.
pub mod pushed {
    pub const TURNS: u16 = 1;
    pub const FASTER: u16 = 2;
    pub const GAIN: u16 = 4;
    pub const PITCH: u16 = 8;
    /// The `k`th of the module's knobs.
    pub const fn own(k: usize) -> u16 {
        16 << k
    }
}

/// Where a module puts things by between one pass and the next.
pub struct Bench {
    /// How far round each sample is, once the warps have been over it, and how
    /// much of a turn goes by there in a sample; and that before any warp.
    pub xs: Rows,
    pub speed: Rows,
    pub steps: Rows,
    pub gain: Rows,
    /// Whether any of the eight is near where one stretch of its turn gives way
    /// to the next.
    pub near: [bool; LONGEST],
}

/// Room to work in.
pub struct Desk {
    pub out: [[Made; C]; MAKERS],
    /// The oscillators that push one with more copies than they have, as many
    /// times over as there are of those.
    pub(super) fed: [[Made; OSCS]; OSCS],
    /// And those that push and have no copies, in the order that the notes are
    /// in in each group; which of them are there already.
    pub(super) laid: [[Made; GROUP]; QUICK - OSCS],
    pub(super) there: [u8; QUICK - OSCS],
    /// Where those jump that push the phase of another, who of them has said so in this
    /// tick, and that in the order that somebody with more copies wants it.
    pub(super) edges: [[edges::Edges; C]; OSCS],
    pub(super) tells: u8,
    pub(super) laid_edges: [edges::Edges; OSCS],
    /// What pushes each oscillator.
    pub(super) push: [Pushes; OSCS],
    pub(super) phases: [Bits; LONGEST],
    pub(super) bench: Bench,
    pub(super) shared: [[Shared; GROUP]; OSCS],
    pub(super) levels: [harmonics::Levels; OSCS],
    pub(super) grains: [cloud::Grains; OSCS],
    /// The LFOs that go round at the speed of sound, for each note.
    pub waves: [[Line; TOGETHER]; LFOS],
    /// Every maker of every note, its copies added up.
    pub mixed: [[[Line; 2]; TOGETHER]; MAKERS],
}

impl Desk {
    pub fn new() -> Box<Self> {
        // As it is, zeros in all of it, without having been on the stack first.
        // SAFETY: it is made of numbers, and nothing is a number as good as any.
        unsafe { Box::<Self>::new_zeroed().assume_init() }
    }
}

/// What is the same for all the copies of a note, in the order that a group
/// has its notes in.
pub struct Shared {
    pub x: [Way; X],
    pub fan: Row,
    /// How far each of the wires that go to it pushes.
    pub(super) far: [Way; EACH],
}

/// Eight strands of an oscillator over a tick.
pub struct Group<'a> {
    /// Which of the notes each is of, and which of its copies.
    pub note: [usize; GROUP],
    pub copy: [usize; GROUP],
    pub phase: Bits,
    /// How far it goes in the next sample, and how much further in each after.
    pub inc: Bits,
    pub more: Bits,
    pub step: Way,
    pub off: Row,
    pub keeps: [Bits; KEEPS],
    /// How fast each goes round at most.
    pub fastest: Row,
    /// Where each was at the sample before, pushes and all, and whether it was
    /// anywhere: 1 or 0.
    pub was: Bits,
    pub known: Row,
    pub ready: table::Ready<'a>,
}

/// Everything a module has to go by.
pub struct Job<'j, 'a> {
    pub osc: &'j Osc,
    pub g: &'j mut Group<'a>,
    pub shared: &'j Shared,
    pub push: &'j Pushes,
    pub used: u16,
    pub phases: &'j [Bits; LONGEST],
    pub bench: &'j mut Bench,
    /// Where sample `t` is at `t + 2`.
    pub out: &'j mut Made,
    pub levels: &'j harmonics::Levels,
    pub grains: &'j cloud::Grains,
    pub lines: &'j mut pluck::Lines,
    pub r: Stretch,
}

impl Job<'_, '_> {
    /// Where the `k`th of the module's knobs is at sample `t`, pushes and all.
    #[inline(always)]
    pub fn x<E: Eight>(&self, k: usize, t: usize) -> E {
        let x = self.shared.x[k].at::<E>(t);
        match self.used & pushed::own(k) != 0 {
            true => x + self.push.own[k][t].get(),
            false => x,
        }
    }
}

/// What the work is done on: the notes, by the places in `seats`.
pub struct Stage<'s> {
    pub common: &'s Common,
    pub banks: [&'s Bank; OSCS],
    pub notes: &'s mut [Notes],
    pub strands: &'s mut [[Strands; MAKERS]],
    pub seats: &'s [u8],
    pub lines: &'s mut pluck::Lines,
    /// The first sample of the tick that there is, and how many it has.
    pub start: usize,
    pub n: usize,
}

/// A note as this wants it, for one tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Notes {
    pub parts: [Part; MAKERS],
    /// How far everything that pushes at the speed of sound does so.
    pub far: Amounts,
    /// Where the LFOs that go that fast are.
    pub turning: [Turning; LFOS],
    /// What the filters made in the tick before.
    pub behind: [Line; FILTERS],
    /// And what each came to on average that moves something slower.
    pub means: [f32; PUSHERS],
}
