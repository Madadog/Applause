//! **What goes at the speed of sound**: the slots whose source does.
//!
//! An envelope, the wheel or a slow LFO is worked out once a tick and gone to in
//! a straight line. An oscillator, a filter, or an LFO that goes round forty
//! times a second or more is a line of samples, and what it moves has to follow
//! every one of them. There is no other difference: both are slots, and whoever
//! connects one to a knob need not know which it is.
//!
//! What such a slot comes to is a *wire* ([`Wire`]): who pushes, what is pushed,
//! and how far. How far is a straight line over a tick like everything slow, so
//! an envelope can let a push in, and a push costs a multiplication and an
//! addition for a sample. Those that go to an oscillator are added up for its
//! strands ([`super::kernel`]), those that go to a filter or a level for its note
//! ([`super::after`]).
//!
//! Every wire has a number of its own by which a note keeps how far it pushed at
//! the end of the last tick ([`Amounts`]). One that is new begins there at
//! nothing. One that is taken out, or that is led somewhere else, stays for a
//! tick in which it goes to nothing, and only then is what is there now taken
//! up: so nothing jumps, and neither does a slot whose LFO becomes quick or slow.
//!
//! What cannot be pushed so quickly (where something is in the room, how far
//! copies are apart, the times of an envelope) is moved by what the source comes
//! to on average over a tick.
//!
//! The *cells* are how all this was once set: a table of who pushes whom with a
//! knob for each. They are not offered any more, and projects that have them
//! sound as they did: each that is not at nothing is a wire as well.

use super::kernel::{has, Desk, Stage, FILTER, MAKERS, NOISE, SUB, TOGETHER};
use super::lfo::{Curve, Wave};
use super::params::{FILTERS, LFOS, OSCS, PUSHED, PUSHERS, SLOTS};
use super::rows::{halves, round, turns, Slope, LONGEST};
use super::source;
use crate::parts::routes::bent;
use crate::parts::wide::{sine, Eight, EightWhole};

/// All that can push: the oscillators, the one underneath, the noise and the
/// filters, and after those the LFOs.
pub const QUICK: usize = PUSHERS + LFOS;
pub const LFO: usize = PUSHERS;
/// Nobody.
pub const NOBODY: u8 = u8::MAX;
/// How many wires can have a number: one for each slot, and after those one for
/// each cell.
pub const MOST: usize = SLOTS + PUSHED * PUSHERS;
/// How many can go to one place.
pub const EACH: usize = SLOTS + PUSHERS;
/// To how many places a slot can go at once: *Pitch* is that of all oscillators.
const PLACES: usize = OSCS;

/// Where a wire goes: an oscillator, a filter, a level, or a note's volume.
pub mod to {
    use super::{FILTERS, MAKERS, OSCS};
    pub const FILTER: usize = OSCS;
    pub const LEVEL: usize = FILTER + FILTERS;
    pub const ALL: usize = LEVEL + MAKERS;
    pub const COUNT: usize = ALL + 1;
}

/// What of it is pushed, and what an amount of 1 is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Push {
    /// The phase of an oscillator, by a turn: its pitch stays where it is.
    #[default]
    Turns,
    /// Its frequency, through nothing and out the other side: by as much as a
    /// phase that is pushed by a turn at the frequency itself.
    Frequency,
    /// Its pitch, by an octave.
    Pitch,
    /// How loud it is, for those it pushes as well: times one and this.
    Times,
    /// It is multiplied by the other: at 1 there is nothing else left.
    Ring,
    /// The knob of its module with this place, by one.
    Own(u8),
    /// What a filter has: a cutoff by an octave, the next four by one, and how
    /// loud it is by an octave.
    Cutoff,
    Resonance,
    Drive,
    Character,
    Mix,
    Loud,
    /// How loud something is heard, by all of the way there is; or all of a note.
    Level,
}

/// Something that is pushed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wire {
    /// Its number in [`Amounts`].
    pub id: u8,
    /// Who pushes, and who that is multiplied by, if there is anybody.
    pub from: u8,
    pub and: u8,
    pub what: Push,
    /// How the first is bent: see [`bent`]; 1 for straight.
    pub bend: f32,
}

/// All of them, those that go to the same place together.
#[derive(Clone, Copy, Debug)]
pub struct Wires {
    all: [Wire; SLOTS * PLACES + PUSHED * PUSHERS],
    /// Where the last for each place is followed by the first for the next.
    ends: [u8; to::COUNT],
}

impl Wires {
    pub const NONE: Self = Self {
        all: [Wire {
            id: 0,
            from: 0,
            and: NOBODY,
            what: Push::Turns,
            bend: 1.0,
        }; SLOTS * PLACES + PUSHED * PUSHERS],
        ends: [0; to::COUNT],
    };

    /// Those that go to `place`.
    #[inline(always)]
    pub fn to(&self, place: usize) -> &[Wire] {
        let from = match place {
            0 => 0,
            _ => self.ends[place - 1],
        };
        &self.all[from.into()..self.ends[place].into()]
    }
}

/// A wire by its number, with everything about it that there is no way between.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plug {
    pub from: u8,
    pub and: u8,
    pub to: [(u8, Push); PLACES],
    /// How many of those there are; none for no wire at all.
    pub count: u8,
}

/// And how far it pushes, for a note to work out.
#[derive(Clone, Copy, Debug, Default)]
pub enum Far {
    /// It is on its way out.
    #[default]
    Nothing,
    /// So far, times a slow source that is bent, if there is one.
    Slot { reach: f32, via: u8, bend: f32 },
    /// What a cell's knob says and what the slots do to that, −1 to 1; and what
    /// that is squared for and times.
    Cell { at: f32, square: bool, times: f32 },
}

/// The wires as the knobs have them.
#[derive(Clone, Copy)]
pub struct Plugged {
    pub plugs: [Plug; MOST],
    pub far: [Far; MOST],
    pub bends: [f32; MOST],
    /// Those there are any of, a bit each.
    pub used: u128,
}

impl Plugged {
    pub const NONE: Self = Self {
        plugs: [Plug {
            from: 0,
            and: NOBODY,
            to: [(0, Push::Turns); PLACES],
            count: 0,
        }; MOST],
        far: [Far::Nothing; MOST],
        bends: [1.0; MOST],
        used: 0,
    };

    /// Put `plug` in as number `id`, unless another is still there that has to go
    /// first; whether to look again in a tick.
    pub fn put(&mut self, was: &Self, id: usize, plug: Plug, far: Far, bend: f32) -> bool {
        let before = &was.plugs[id];
        let going = matches!(was.far[id], Far::Nothing);
        if before.count == 0 || going || *before == plug {
            if plug.count > 0 {
                (self.plugs[id], self.far[id], self.bends[id]) = (plug, far, bend);
                self.used |= 1 << id;
            }
            return false;
        }
        (self.plugs[id], self.bends[id]) = (*before, was.bends[id]);
        self.used |= 1 << id;
        true
    }

    /// The numbers of those there are.
    pub fn each(&self) -> impl Iterator<Item = usize> {
        let mut left = self.used;
        std::iter::from_fn(move || {
            let id = left.trailing_zeros() as usize;
            left &= left.wrapping_sub(1);
            (id < 128).then_some(id)
        })
    }

    /// All of them by where they go.
    pub fn wires(&self) -> Wires {
        let mut out = Wires::NONE;
        let mut count = 0;
        for place in 0..to::COUNT {
            for id in self.each() {
                let plug = &self.plugs[id];
                for (at, what) in &plug.to[..plug.count.into()] {
                    if usize::from(*at) == place {
                        out.all[count] = Wire {
                            id: id as u8,
                            from: plug.from,
                            and: plug.and,
                            what: *what,
                            bend: self.bends[id],
                        };
                        count += 1;
                    }
                }
            }
            out.ends[place] = count as u8;
        }
        out
    }
}

/// How far each wire pushes, at the beginning of a tick and at its end.
#[derive(Clone, Copy, Debug)]
pub struct Amounts(pub [[f32; MOST]; 2]);

impl Default for Amounts {
    fn default() -> Self {
        Self([[0.0; MOST]; 2])
    }
}

impl Amounts {
    /// Wire `id`'s, at both ends.
    #[inline(always)]
    pub fn of(&self, id: u8) -> [f32; 2] {
        [self.0[0][usize::from(id)], self.0[1][usize::from(id)]]
    }

    pub fn stand(&mut self) {
        self.0[0] = self.0[1];
    }

    /// Go on to where they are to be, the slow sources being at `from`, and what
    /// the slots do to the cells at `cells`.
    #[inline(always)]
    pub fn go(&mut self, plugged: &Plugged, from: &[f32], cells: &[f32]) {
        let [before, now] = &mut self.0;
        for id in plugged.each() {
            before[id] = now[id];
            now[id] = match plugged.far[id] {
                Far::Nothing => 0.0,
                Far::Slot { reach, via: 0, .. } => reach,
                Far::Slot { reach, via, bend } => {
                    let x = from[usize::from(via)];
                    reach * if bend == 1.0 { x } else { bent(x, bend) }
                }
                Far::Cell { at, square, times } => {
                    let a = (at + 2.0 * cells[id - SLOTS]).clamp(-1.0, 1.0);
                    times * if square { a * a.abs() } else { a }
                }
            };
        }
    }
}

/// Which of those that can push a source is, `quick` being the LFOs that go fast
/// enough.
pub fn pusher(from: usize, quick: [bool; LFOS]) -> Option<usize> {
    match from {
        s if (source::OSC..source::OSC + PUSHERS).contains(&s) => Some(s - source::OSC),
        s if (source::LFO..source::LFO + LFOS).contains(&s) => {
            let n = s - source::LFO;
            quick[n].then_some(LFO + n)
        }
        _ => None,
    }
}

/// What a source at `x` comes to when it is bent, eight at a time.
#[inline(always)]
pub fn bent_rows<E: Eight>(x: E, k: f32) -> E {
    let one = E::all(1.0);
    let a = x.abs().least(one);
    (a / (a + (one - a) * E::all(k))).signed(x)
}

// -- the LFOs --

/// Where an LFO of a note goes in a tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turning {
    /// How often it has been round, at the tick's beginning and at its end.
    pub turns: [f64; 2],
    /// How much of it is let through.
    pub loud: [f32; 2],
}

/// Work out the LFOs that go round at the speed of sound: `wanted` has a bit for
/// each.
#[inline(always)]
pub fn waves<E: Eight>(
    s: &Stage<'_>,
    desk: &mut Desk,
    lfos: &[super::voice::Lfo; LFOS],
    curves: &[Curve; LFOS],
    wanted: u8,
) {
    let (first, last) = (s.start / 8, s.n / 8);
    let one = E::all(1.0);
    for n in (0..LFOS).filter(|n| has(wanted, *n)) {
        let (lfo, curve) = (&lfos[n], &curves[n]);
        for (seat, line) in s.seats.iter().zip(&mut desk.waves[n]) {
            let at = &s.notes[usize::from(*seat)].turning[n];
            let each = (at.turns[1] - at.turns[0]) / (s.n - s.start) as f64;
            // Where it would have been before the first sample of the tick.
            let from = at.turns[0] - each * s.start as f64;
            let begun = E::Whole::all(turns((from - from.floor()) as f32));
            let step = turns(each as f32);
            let ahead: [u32; 8] = std::array::from_fn(|k| step.wrapping_mul(k as u32 + 1));
            let ahead = E::Whole::of(&ahead);
            let loud = Slope::<E>::new(at.loud[0], at.loud[1], s.start, s.n);
            for k in first..last {
                let on = E::Whole::all(step.wrapping_mul(8 * k as u32));
                let phase = begun + on + ahead;
                let x = match lfo.wave {
                    Wave::Sine => sine(halves::<E>(phase)),
                    Wave::Rise => round::<E>(phase) * E::all(2.0) - one,
                    Wave::Fall => one - round::<E>(phase) * E::all(2.0),
                    Wave::Square => {
                        let part = round::<E>(phase);
                        one.or(E::all(-1.0), part, E::all(0.5))
                    }
                    Wave::Triangle => {
                        // It begins at nothing and goes up.
                        let part = round::<E>(phase + E::Whole::all(1 << 30));
                        one - (part * E::all(4.0) - E::all(2.0)).abs()
                    }
                    wave => {
                        let at = |j: usize| from + each * (8 * k + j + 1) as f64;
                        let all: [f32; 8] = std::array::from_fn(|j| wave.after(at(j), curve));
                        E::of(&all)
                    }
                };
                let x = match lfo.up {
                    true => x * E::all(0.5) + E::all(0.5),
                    false => x,
                };
                line.set(k, x * loud.at(k));
            }
        }
    }
}

const _: () = {
    assert!(SUB == OSCS && NOISE == OSCS + 1 && FILTER == MAKERS);
    assert!(FILTER + FILTERS == LFO && MOST <= 128 && EACH <= 64);
    assert!(TOGETHER == 8 && LONGEST.is_multiple_of(8));
};
