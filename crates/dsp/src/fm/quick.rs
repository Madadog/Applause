//! **What goes at the speed of sound**: the slots whose source does.
//!
//! An envelope, the wheel or a slow LFO is worked out once a tick and gone to in
//! a straight line. An operator, the filter, or an LFO that goes round forty
//! times a second or more is a line of samples, and what it moves has to follow
//! every one of them. There is no other difference: both are slots, and whoever
//! connects one to a knob need not know which it is.
//!
//! What such a slot comes to is a *wire* ([`Wire`]): who pushes, what is pushed,
//! and how far. How far is a straight line over a tick like everything slow, so
//! an envelope can let a push in, and a push costs a multiplication and an
//! addition for a sample. Those that go to an operator are added up for each
//! strand, from the same strand of whoever pushes, as the matrix does it
//! ([`super::kernel`], [`super::round`]). Those that go to the filter are added up
//! for each note, from all its copies together ([`filters`]).
//!
//! Every wire has a number of its own by which a note keeps how far it pushed at
//! the end of the last tick. One that is new begins there at nothing. One that is
//! taken out, or that is led somewhere else, stays for a tick in which it goes to
//! nothing, and only then is what is there now taken up: so nothing jumps, and
//! neither does a slot whose LFO becomes quick or slow.
//!
//! What cannot be pushed so quickly (where something is in the room, how far
//! copies are apart, the times of an envelope) is moved by what the source comes
//! to on average over a tick.

use super::board::source;
use super::kernel::{eights, get, halves, put, turns, Line, Note, Others, Span, Way, LONGEST};
use super::params::{LFOS, OPS, SLOTS, VOICES};
use super::plan::{each, has};
use super::voice::{Set, Voice};
use crate::effects::lfo::Shape;
use crate::parts::routes::bent;
use crate::parts::wide::{exp2, sine, Eight, EightWhole};
use crate::synth::filter::{Kind, Tuned};

/// Places for notes: those that are played, and those that are cut off to make
/// room for others.
pub const PLACES: usize = 2 * VOICES;

/// Who can push: the operators, the filter, and after those the LFOs that go fast
/// enough.
pub const FILTER: usize = OPS;
pub const LFO: usize = FILTER + 1;
pub const PUSHERS: usize = LFO + LFOS;
/// Nobody.
pub const NOBODY: u8 = u8::MAX;

/// The wires' numbers: one for each slot, and then those that have a knob of their
/// own, which are the first LFO's: how far it moves the pitch, and each
/// operator's place in its table.
pub const VIBRATO: usize = SLOTS;
pub const PLACE: usize = VIBRATO + 1;
pub const MOST: usize = PLACE + OPS;
/// How many can go to one place.
pub const EACH: usize = SLOTS + 2;

/// Where a wire goes: an operator, how much of one is heard, how loud a note is,
/// or the filter.
pub mod to {
    use super::OPS;
    pub const OUTPUT: usize = OPS;
    pub const VOLUME: usize = OUTPUT + OPS;
    pub const FILTER: usize = VOLUME + 1;
    pub const COUNT: usize = FILTER + 1;
}

/// What of it is pushed, and what an amount of 1 is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Push {
    /// The phase of an operator, by a turn, whatever the matrix does to it: its
    /// pitch stays where it is.
    #[default]
    Turns,
    /// Its pitch, by an octave.
    Pitch,
    /// Its level's knob, and its place in its table, by all of the way there is.
    Level,
    Place,
    /// The knob in the matrix for this one pushing it, and what all of those are
    /// times.
    Cell(u8),
    Depth,
    /// The knob that says how much of it is heard.
    Output,
    /// How loud everything is, by an octave.
    Volume,
    /// What the filter has: its cutoff by an octave, the others by all there is.
    Cutoff,
    Resonance,
    Drive,
}

/// Something that is pushed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wire {
    /// Its number.
    pub id: u8,
    /// Who pushes, and who that is multiplied by, if there is anybody.
    pub from: u8,
    pub and: u8,
    pub what: Push,
    /// How the first is bent: see [`bent`]; 1 for straight.
    pub bend: f32,
}

/// How many there can be in all: a slot may go to every operator.
const ALL: usize = SLOTS * OPS + 2 * OPS;

/// All of them, those that go to the same place together.
#[derive(Clone, Copy, Debug)]
pub struct Wires {
    all: [Wire; ALL],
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
        }; ALL],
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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plug {
    pub from: u8,
    pub and: u8,
    pub to: [(u8, Push); OPS],
    /// How many of those there are; none for no wire at all.
    pub count: u8,
}

impl Plug {
    pub const NONE: Self = Self {
        from: 0,
        and: NOBODY,
        to: [(0, Push::Turns); OPS],
        count: 0,
    };

    /// Where it goes, and what it pushes there.
    pub fn goes(&self) -> &[(u8, Push)] {
        &self.to[..self.count.into()]
    }

    /// Who is at the other end of it.
    pub fn ends(&self) -> impl Iterator<Item = usize> {
        let ends = [self.from, self.and].into_iter();
        ends.filter(|by| *by != NOBODY).map(usize::from)
    }
}

/// And how far it pushes, for a note to work out.
#[derive(Clone, Copy, Debug, Default)]
pub enum Far {
    /// It is on its way out.
    #[default]
    Nothing,
    /// So far, times a slow source that is bent, if there is one, and times the
    /// filter's envelope if it is `by_env`.
    Slot {
        reach: f32,
        via: u8,
        bend: f32,
        by_env: bool,
    },
    /// As far as the vibrato goes.
    Vibrato,
}

/// The numbers of the bits that are set, those under `MOST`.
#[derive(Clone, Copy)]
pub struct Bits<const MOST: usize>(pub u32);

impl<const MOST: usize> Iterator for Bits<MOST> {
    type Item = usize;
    #[inline(always)]
    fn next(&mut self) -> Option<usize> {
        let n = self.0.trailing_zeros() as usize;
        self.0 &= self.0.wrapping_sub(1);
        (n < MOST).then_some(n)
    }
}

/// The wires as the knobs have them.
#[derive(Clone, Copy)]
pub struct Plugged {
    pub plugs: [Plug; MOST],
    pub far: [Far; MOST],
    pub bends: [f32; MOST],
    /// Those there are any of, a bit each.
    pub used: u32,
}

impl Plugged {
    pub const NONE: Self = Self {
        plugs: [Plug::NONE; MOST],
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
    #[inline(always)]
    pub fn each(&self) -> Bits<MOST> {
        Bits(self.used)
    }

    /// All of them by where they go.
    pub fn wires(&self) -> Wires {
        let mut out = Wires::NONE;
        let mut count = 0;
        for place in 0..to::COUNT {
            for id in self.each() {
                let plug = &self.plugs[id];
                for (_, what) in plug
                    .goes()
                    .iter()
                    .filter(|(at, _)| usize::from(*at) == place)
                {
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
            out.ends[place] = count as u8;
        }
        out
    }
}

/// Which of those that can push a source is, `quick` being the LFOs that go fast
/// enough.
pub fn pusher(from: usize, quick: [bool; LFOS]) -> Option<usize> {
    match from {
        s if (source::OP..source::OP + OPS).contains(&s) => Some(s - source::OP),
        source::FILTER => Some(FILTER),
        s if (source::LFO..source::LFO + LFOS).contains(&s) => {
            let n = s - source::LFO;
            quick[n].then_some(LFO + n)
        }
        _ => None,
    }
}

/// Where an LFO of a note goes in a tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turning {
    /// How often it has been round, at the tick's beginning and at its end.
    pub turns: [f64; 2],
    /// How much of it is let through.
    pub loud: [f32; 2],
}

/// What a note keeps for all this. Nothing of it is looked at while there are no
/// wires.
#[derive(Clone, Copy, Debug)]
pub struct Quick {
    /// How far each wire pushes, at the beginning of a tick and at its end.
    pub far: [[f32; MOST]; 2],
    /// Where each operator's level is on its knob, what velocity and key make of
    /// that, and how much of it its envelope lets through.
    pub level: Span<OPS>,
    pub gain: [f32; OPS],
    pub full: Span<OPS>,
    /// Where the knob is that says how much of each is heard, and what that is
    /// times on either side.
    pub output: Span<OPS>,
    pub sides: [Span<OPS>; 2],
    /// Where the knob in the matrix is that a wire pushes, by the wire's number,
    /// and what all of them are times, which is never quite nothing.
    pub cells: [[f32; MOST]; 2],
    pub depth: [f32; 2],
    /// How many octaves the filter is over the rate it works at, and where its
    /// resonance is on its knob.
    pub cutoff: [f32; 2],
    pub resonance: [f32; 2],
    pub turning: [Turning; LFOS],
    /// What the operators and the filter came to on average in the last tick,
    /// those of them that move something slower.
    pub means: [f32; LFO],
    /// What came out of the filter in the last tick, which is as soon as anything
    /// before it can be pushed by it.
    pub behind: Line,
}

impl Default for Quick {
    fn default() -> Self {
        Self {
            far: [[0.0; MOST]; 2],
            level: Span::default(),
            gain: [0.0; OPS],
            full: Span::default(),
            output: Span::default(),
            sides: [Span::default(); 2],
            cells: [[0.0; MOST]; 2],
            depth: [1.0; 2],
            cutoff: [0.0; 2],
            resonance: [0.0; 2],
            turning: [Turning::default(); LFOS],
            means: [0.0; LFO],
            behind: [0.0; LONGEST],
        }
    }
}

impl Quick {
    /// Go on to where the wires are to be, the slow sources being at `from` and the
    /// vibrato `vibrato` octaves deep.
    #[inline(always)]
    pub fn go(&mut self, plugged: &Plugged, from: &[f32], vibrato: f32) {
        let [before, now] = &mut self.far;
        for id in plugged.each() {
            before[id] = now[id];
            now[id] = match plugged.far[id] {
                Far::Nothing => 0.0,
                Far::Vibrato => vibrato,
                Far::Slot {
                    reach,
                    via,
                    bend,
                    by_env,
                } => {
                    let mut x = reach;
                    if via != 0 {
                        let by = from[usize::from(via)];
                        x *= if bend == 1.0 { by } else { bent(by, bend) };
                    }
                    if by_env {
                        x *= from[source::FILTER_ENV];
                    }
                    x
                }
            };
        }
    }

    /// Be where everything is going to be.
    pub fn stand(&mut self) {
        self.far[0] = self.far[1];
        self.cells[0] = self.cells[1];
        for span in [&mut self.level, &mut self.full, &mut self.output] {
            span.stand(span.to);
        }
        self.sides.iter_mut().for_each(|s| s.stand(s.to));
        for ends in [&mut self.depth, &mut self.cutoff, &mut self.resonance] {
            ends[0] = ends[1];
        }
    }

    /// How far wire `id` pushes at both ends of the tick.
    #[inline(always)]
    pub fn of(&self, id: u8) -> [f32; 2] {
        [0, 1].map(|end| self.far[end][usize::from(id)])
    }
}

/// What is at the other ends of the wires, for one strand or for one note.
#[derive(Clone, Copy)]
pub(super) struct Ends<'a> {
    pub ops: Others<'a>,
    /// Which of those there are any samples of.
    pub there: u8,
    pub filter: &'a Line,
    pub waves: &'a Waves,
    /// The note's place.
    pub place: usize,
}

/// The LFOs that go at the speed of sound, for every note.
pub(super) type Waves = [[Line; PLACES]; LFOS];

impl<'a> Ends<'a> {
    #[inline(always)]
    pub fn line(&self, by: u8) -> Option<&'a Line> {
        match usize::from(by) {
            by if by < OPS => has(self.there, by).then(|| self.ops.of(by)),
            FILTER => Some(self.filter),
            by => Some(&self.waves[by - LFO][self.place]),
        }
    }
}

/// What a source at `x` comes to when it is bent, eight at a time.
#[inline(always)]
pub(super) fn bent_rows<E: Eight>(x: E, k: f32) -> E {
    let one = E::all(1.0);
    let a = x.abs().least(one);
    (a / (a + (one - a) * E::all(k))).signed(x)
}

/// What those of `wires` that push `what` come to over a tick, and whether that is
/// anything.
#[inline(always)]
pub(super) fn add_up<E: Eight>(
    wires: &[Wire],
    what: Push,
    quick: &Quick,
    ends: Ends<'_>,
    (start, n): (usize, usize),
    to: &mut Line,
) -> bool {
    let mut any = false;
    for wire in wires.iter().filter(|w| w.what == what) {
        let [a, b] = quick.of(wire.id);
        let Some(from) = ends.line(wire.from) else {
            continue;
        };
        let and = match wire.and {
            NOBODY => None,
            by => ends.line(by),
        };
        if (a == 0.0 && b == 0.0) || (and.is_none() && wire.and != NOBODY) {
            continue;
        }
        let far = Way::<E>::new(a, b, start, n);
        for at in eights(start, n) {
            let mut x = get::<E>(from, at);
            if wire.bend != 1.0 {
                x = bent_rows(x, wire.bend);
            }
            if let Some(and) = and {
                x = x * get(and, at);
            }
            x = x * far.at(at);
            if any {
                x = x + get(to, at);
            }
            put(to, at, x);
        }
        any = true;
    }
    any
}

/// The knob at `a` once it is pushed by `x`, from 0 to 1, and squared as those
/// are that say how strong something is: by how much more that is than it was.
#[inline(always)]
pub(super) fn stronger<E: Eight>(a: E, x: E, gain: E) -> E {
    let to = (a + x).within(0.0, 1.0);
    let one = E::all(1.0);
    (to * to * gain).least(one) - (a * a * gain).least(one)
}

/// What an amount in the matrix is in turns: see [`super::params::index`].
#[inline(always)]
pub(super) fn index_of<E: Eight>(a: E) -> E {
    E::all(super::params::MOST_TURNS) * a * a.abs()
}

/// How many octaves louder the volume may be made, and how many softer.
#[inline(always)]
pub(super) fn louder<E: Eight>(octaves: E) -> E {
    exp2(octaves.within(-20.0, 3.0))
}

// -- a tick, before the operators and after them --

/// Room for what there is of each note beside its operators.
pub(super) struct Room {
    pub waves: Waves,
    /// What each operator makes that something other than an operator is pushed by,
    /// all copies together.
    pub sent: [[Line; OPS]; PLACES],
    /// Where the filter is at each sample, as [`Tuned`] has it, and its drive.
    pub tuned: [[Line; 2]; PLACES],
    pub drive: [Line; PLACES],
    /// What some wires come to.
    push: Line,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            waves: [[[0.0; LONGEST]; PLACES]; LFOS],
            sent: [[[0.0; LONGEST]; OPS]; PLACES],
            tuned: [[[0.0; LONGEST]; 2]; PLACES],
            drive: [[0.0; LONGEST]; PLACES],
            push: [0.0; LONGEST],
        }
    }
}

/// The notes of a tick that are to be worked out, a bit for the place of each, and
/// how many samples of them.
#[derive(Clone, Copy)]
pub(super) struct Stage {
    pub places: u32,
    pub n: usize,
}

impl Stage {
    #[inline(always)]
    pub(super) fn each(self) -> Bits<PLACES> {
        Bits(self.places)
    }
}

/// Before the operators: the LFOs that push something, and nothing yet of what the
/// operators send.
#[inline(always)]
pub(super) fn before<E: Eight>(stage: Stage, notes: &[Note], set: &Set, room: &mut Room) {
    for op in each(set.common.leads) {
        for k in stage.each() {
            room.sent[k][op] = [0.0; LONGEST];
        }
    }
    for l in Bits::<LFOS>(set.waves.into()) {
        for k in stage.each() {
            let (note, to) = (&notes[k], &mut room.waves[l][k]);
            wave::<E>(
                set.lfo[l].shape,
                &note.quick.turning[l],
                note.start,
                stage.n,
                to,
            );
        }
    }
}

/// An LFO, a sample at a time.
#[inline(always)]
fn wave<E: Eight>(shape: Shape, at: &Turning, start: usize, n: usize, to: &mut Line) {
    let one = E::all(1.0);
    let each = (at.turns[1] - at.turns[0]) / (n - start) as f64;
    // Where it would have been before the first sample of the tick.
    let from = at.turns[0] - each * start as f64;
    let begun = E::Whole::all(turns((from - from.floor()) as f32));
    let step = turns(each as f32);
    let ahead: [u32; 8] = std::array::from_fn(|k| step.wrapping_mul(k as u32 + 1));
    let ahead = E::Whole::of(&ahead);
    let loud = Way::<E>::new(at.loud[0], at.loud[1], start, n);
    for at in eights(start, n) {
        let phase = begun + E::Whole::all(step.wrapping_mul(at as u32)) + ahead;
        let x = match shape {
            Shape::Sine => sine(halves::<E>(phase)),
            Shape::Rise => part::<E>(phase) * E::all(2.0) - one,
            Shape::Fall => one - part::<E>(phase) * E::all(2.0),
            Shape::Square => one.or(E::all(-1.0), part::<E>(phase), E::all(0.5)),
            Shape::Triangle => {
                // It begins at nothing and goes up.
                let part = part::<E>(phase + E::Whole::all(1 << 30));
                one - (part * E::all(4.0) - E::all(2.0)).abs()
            }
            Shape::Chance => {
                let turns = |j: usize| from + each * (at + j + 1) as f64;
                E::of(&std::array::from_fn(|j| shape.after(turns(j))))
            }
        };
        put(to, at, x * loud.at(at));
    }
    to[..start].fill(0.0);
}

/// How far round a phase is, 0 to 1.
#[inline(always)]
fn part<E: Eight>(phase: E::Whole) -> E {
    phase.down(8).real() * E::all(1.0 / 16_777_216.0)
}

/// Between the operators and the filter: where the filter is at each sample, for
/// every note, as far as something pushes it.
#[inline(always)]
pub(super) fn filters<E: Eight>(
    stage: Stage,
    voices: &[Voice],
    notes: &[Note],
    set: &Set,
    kind: Kind,
    room: &mut Room,
) {
    let wires = set.common.wires.to(to::FILTER);
    let pushed = |what: Push| wires.iter().any(|w| w.what == what);
    let n = stage.n;
    let top = (24_000.0 / set.rate).min(0.45).log2();
    let bottom = (20.0 / set.rate).log2();
    for k in stage.each() {
        let (note, voice) = (&notes[k], &voices[k]);
        let (quick, start) = (&note.quick, note.start);
        let ends = Ends {
            ops: Others::all(&room.sent[k]),
            there: set.common.leads,
            filter: &quick.behind,
            waves: &room.waves,
            place: k,
        };
        let push = &mut room.push;
        let [g, damping] = &mut room.tuned[k];
        let [from, till]: [Tuned; 2] = voice.tuned;
        if pushed(Push::Cutoff) && add_up::<E>(wires, Push::Cutoff, quick, ends, (start, n), push) {
            let way = Way::<E>::new(quick.cutoff[0], quick.cutoff[1], start, n);
            for at in eights(start, n) {
                let octaves = (way.at(at) + get(push, at)).within(bottom, top);
                put(g, at, tan(exp2(octaves) * E::all(std::f32::consts::PI)));
            }
        } else {
            straight_on::<E>(from.g, till.g, (start, n), g);
        }
        if pushed(Push::Resonance)
            && add_up::<E>(wires, Push::Resonance, quick, ends, (start, n), push)
        {
            let way = Way::<E>::new(quick.resonance[0], quick.resonance[1], start, n);
            let (rest, all) = kind.held();
            for at in eights(start, n) {
                let up = (way.at(at) + get(push, at)).within(0.0, 1.0);
                let held = match kind {
                    Kind::Ladder => up * E::all(all),
                    _ => exp2(up * E::all((all / rest).log2())) * E::all(rest),
                };
                put(damping, at, held);
            }
        } else {
            straight_on::<E>(from.k, till.k, (start, n), damping);
        }
        if pushed(Push::Drive) {
            let ([a, b], to) = (voice.drive, &mut room.drive[k]);
            if add_up::<E>(wires, Push::Drive, quick, ends, (start, n), push) {
                let way = Way::<E>::new(a, b, start, n);
                for at in eights(start, n) {
                    put(to, at, (way.at(at) + get(push, at)).within(0.0, 1.0));
                }
            } else {
                straight_on::<E>(a, b, (start, n), to);
            }
        }
    }
}

/// From `a` to `b`, for what goes where it is going anyway.
#[inline(always)]
fn straight_on<E: Eight>(a: f32, b: f32, (start, n): (usize, usize), to: &mut Line) {
    let way = Way::<E>::new(a, b, start, n);
    for at in eights(start, n) {
        put(to, at, way.at(at));
    }
}

/// The tangent of `x`, as [`crate::synth::fast::tan`] has it.
#[inline(always)]
fn tan<E: Eight>(x: E) -> E {
    let all = E::all;
    let q = x * x;
    x * (all(945.0) + q * (q - all(105.0))) / (all(945.0) + q * (all(15.0) * q - all(420.0)))
}

/// After everything: what came out of the filter, which is in `made` for each note,
/// and what those come to that move something slower.
#[inline(always)]
pub(super) fn after<E: Eight>(
    stage: Stage,
    notes: &mut [Note],
    set: &Set,
    room: &Room,
    made: &[[Line; 2]],
) {
    let n = stage.n;
    for k in stage.each() {
        let (start, quick) = (notes[k].start, &mut notes[k].quick);
        if set.behind {
            let [left, right] = &made[k];
            quick.behind = [0.0; LONGEST];
            for at in eights(start, n) {
                let mut x = get::<E>(left, at);
                if set.common.wide {
                    x = (x + get(right, at)) * E::all(0.5);
                }
                put(&mut quick.behind, at, x.within(-4.0, 4.0));
            }
        }
        for by in Bits::<LFO>(set.means.into()) {
            let line = if by == FILTER {
                &quick.behind
            } else {
                &room.sent[k][by]
            };
            let mut sum = E::all(0.0);
            for at in eights(start, n) {
                sum = sum + get(line, at);
            }
            quick.means[by] = sum.each().iter().sum::<f32>() / (n - start) as f32;
        }
    }
}
