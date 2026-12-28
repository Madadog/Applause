//! **What goes at the speed of sound**: the slots whose source does.
//!
//! An envelope, the wheel or a slow LFO is worked out once in sixteen samples
//! and gone to in a straight line. What a note plays, or an LFO that goes round
//! forty times a second or more, is a line of samples, and what it moves has to
//! follow every one of them. There is no other difference: both are slots, and
//! whoever connects one to a knob need not know which it is.
//!
//! Such a slot is a *wire*: who pushes ([`LFO`], [`SOUND`], [`FILTERED`]), what is
//! pushed ([`Push`]), and how far. How far is a straight line over the sixteen
//! like everything slow, so a push costs a multiplication and an addition for a
//! sample, eight samples at once. The wheel's vibrato is one as well when its LFO
//! is quick, as far as the wheel is up.
//!
//! A wire that is new in a note that sounds begins at nothing. One that is taken
//! out, or led somewhere else, goes to nothing over sixteen samples, and only
//! then is what is there now taken up: so nothing jumps, and neither does a slot
//! whose LFO becomes quick or slow.
//!
//! What cannot be pushed so quickly (where a note starts, how fast an LFO goes) is
//! moved by where a quick LFO stands, and by what the sound comes to on average,
//! every sixteen samples.

use super::filter::{Course, Kind};
use super::matrix::{Dest, Matrix, Slot, Source};
use super::params::param as p;
use super::seam::STEP;
use crate::effects::lfo::Shape;
use crate::parts::wide::{exp2, on_path, sine, Eight, Path};

/// The eights in a step.
const ROWS: usize = STEP / 8;

/// The samples of a step, counted.
const ALONG: [[f32; 8]; ROWS] = {
    let mut n = [[0.0; 8]; ROWS];
    let mut i = 0;
    while i < STEP {
        n[i / 8][i % 8] = i as f32;
        i += 1;
    }
    n
};

/// A number for each sample of a step.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct Line(pub [f32; STEP]);

impl Line {
    pub const NONE: Self = Self([0.0; STEP]);

    /// The `k`th eight of it.
    #[inline(always)]
    pub fn get<E: Eight>(&self, k: usize) -> E {
        E::of(&self.0.as_chunks::<8>().0[k % ROWS])
    }
    #[inline(always)]
    pub fn set<E: Eight>(&mut self, k: usize, x: E) {
        x.put(&mut self.0.as_chunks_mut::<8>().0[k % ROWS]);
    }

    pub fn mean(&self) -> f32 {
        self.0.iter().sum::<f32>() / STEP as f32
    }
}

/// The `k`th eight of the straight line between two ends, the first sample being
/// at the first of them.
#[inline(always)]
fn ramp<E: Eight>(ends: [f32; 2], k: usize) -> E {
    let step = (ends[1] - ends[0]) / STEP as f32;
    E::all(ends[0]) + E::all(step) * E::of(&ALONG[k])
}

/// Who can push: the two LFOs, what is played, and what the filter makes of it.
pub const LFO: usize = 0;
pub const SOUND: usize = 2;
pub const FILTERED: usize = 3;
const PUSHERS: usize = 4;
/// Nobody.
const NOBODY: u8 = u8::MAX;

/// What is pushed, and what one of it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Push {
    /// How fast the recording is read, by an octave.
    #[default]
    Pitch,
    /// The cutoff, by an octave.
    Cutoff,
    /// By a decibel.
    Resonance,
    /// By an octave of loudness.
    Volume,
    /// From the middle to one side.
    Pan,
}

impl Push {
    const COUNT: usize = 5;
}

/// Semitones, in octaves.
const SEMI: f32 = 1.0 / 12.0;

/// What a slot to `to` pushes, if that can follow, and how much a step of the
/// matrix's is of it.
fn push(to: Dest) -> Option<(Push, f32)> {
    match to {
        Dest::Pitch | Dest::Fine => Some((Push::Pitch, SEMI)),
        Dest::Cutoff => Some((Push::Cutoff, 1.0)),
        Dest::Resonance => Some((Push::Resonance, 1.0)),
        Dest::Volume => Some((Push::Volume, 1.0)),
        Dest::Pan => Some((Push::Pan, 1.0)),
        Dest::Vibrato | Dest::Start | Dest::Lfo1 | Dest::Lfo2 => None,
    }
}

/// How many wires there can be: one for each slot, and the wheel's vibrato.
const MOST: usize = p::SLOTS + 1;
const VIBRATO: usize = p::SLOTS;

/// Who pushes what.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plug {
    from: u8,
    to: Push,
}

impl Plug {
    const NONE: Self = Self {
        from: NOBODY,
        to: Push::Pitch,
    };
}

/// The wires as the knobs have them.
#[derive(Clone, Copy, Debug)]
pub struct Plugged {
    plugs: [Plug; MOST],
    /// How far each pushes; that of the vibrato is a note's own.
    far: [f32; MOST],
    /// Those there are, a bit each.
    used: u16,
}

impl Plugged {
    /// What `matrix` has that goes at the speed of sound, `quick` saying which
    /// LFOs do; and what is left of it.
    pub fn out_of(matrix: Matrix, quick: [bool; 2]) -> (Self, Matrix) {
        let mut out = Self {
            plugs: [Plug::NONE; MOST],
            far: [0.0; MOST],
            used: 0,
        };
        let mut put = |id: usize, from: usize, to: Push, far: f32| {
            let from = from as u8;
            (out.plugs[id], out.far[id]) = (Plug { from, to }, far);
            out.used |= 1 << id;
        };
        if quick[0] && matrix.has(Dest::Vibrato) {
            put(VIBRATO, LFO, Push::Pitch, 0.0);
        }
        let slow = matrix.without(|slot: &Slot| {
            let from = match Source::ALL[usize::from(slot.from)] {
                Source::Lfo1 if quick[0] => LFO,
                Source::Lfo2 if quick[1] => LFO + 1,
                Source::Sound => SOUND,
                Source::Filtered => FILTERED,
                _ => return false,
            };
            let Some((to, one)) = push(Dest::ALL[usize::from(slot.to)]) else {
                return false;
            };
            put(slot.number.into(), from, to, slot.reach * one);
            true
        });
        (out, slow)
    }

    pub fn any(&self) -> bool {
        self.used != 0
    }
}

/// The places of the bits that are set, from the lowest.
#[inline(always)]
fn bits(mut of: u16) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        let k = of.trailing_zeros() as usize;
        of &= of.wrapping_sub(1);
        (k < 16).then_some(k)
    })
}

/// The wires of a note, and how far each pushes.
#[derive(Clone, Copy, Debug)]
pub struct Wires {
    plugs: [Plug; MOST],
    /// At the beginning of the step, and at its end.
    far: [[f32; MOST]; 2],
    /// Those that push at all in this step, by what they push; and who does. A bit
    /// each.
    to: [u16; Push::COUNT],
    from: u8,
    used: u16,
}

impl Wires {
    pub const NONE: Self = Self {
        plugs: [Plug::NONE; MOST],
        far: [[0.0; MOST]; 2],
        to: [0; Push::COUNT],
        from: 0,
        used: 0,
    };

    /// On by a step, to what `plugged` has and `vibrato` semitones. While what the
    /// filter did last is not `known`, nothing that waits for it begins. From
    /// [`NONE`](Self::NONE) it is as if they had been there all along.
    pub fn go(&mut self, plugged: &Plugged, vibrato: f32, known: bool) {
        let all = self.used | plugged.used;
        (self.to, self.from, self.used) = ([0; Push::COUNT], 0, 0);
        for id in bits(all) {
            let (plug, before) = (plugged.plugs[id], self.far[1][id]);
            let mut now = 0.0;
            if before == 0.0 || self.plugs[id] == plug {
                self.plugs[id] = plug;
                now = match id {
                    _ if plug.from == FILTERED as u8 && !known => 0.0,
                    VIBRATO if plug != Plug::NONE => vibrato * SEMI,
                    _ => plugged.far[id],
                };
            }
            (self.far[0][id], self.far[1][id]) = (before, now);
            if before != 0.0 || now != 0.0 {
                let Plug { from, to } = self.plugs[id];
                self.to[to as usize] |= 1 << id;
                self.from |= 1 << from;
                self.used |= 1 << id;
            }
        }
    }

    /// Whether any of them pushes in this step.
    #[inline]
    pub fn any(&self) -> bool {
        self.used != 0
    }

    /// Whether anything pushes `to`.
    #[inline(always)]
    pub fn moves(&self, to: Push) -> bool {
        self.to[to as usize] != 0
    }

    /// Whether `from` pushes anything.
    #[inline(always)]
    pub fn hears(&self, from: usize) -> bool {
        self.from >> from & 1 == 1
    }

    /// Those to `to`: who pushes, and how far at both ends.
    #[inline(always)]
    fn each(&self, to: Push) -> impl Iterator<Item = (usize, [f32; 2])> + '_ {
        let [before, now] = &self.far;
        bits(self.to[to as usize]).map(|id| (self.plugs[id].from.into(), [before[id], now[id]]))
    }

    /// How far the sound pushes the pitch, at both ends.
    pub fn itself(&self) -> [f32; 2] {
        let own = self.each(Push::Pitch).filter(|(from, _)| *from == SOUND);
        own.fold([0.0; 2], |a, (_, b)| [a[0] + b[0], a[1] + b[1]])
    }
}

/// Where an LFO goes in a step.
#[derive(Clone, Copy, Debug)]
pub struct Turning {
    pub shape: Shape,
    /// How often it has been round, at the beginning and at the end.
    pub turns: [f64; 2],
    /// How much of it is let through.
    pub depth: [f32; 2],
}

/// What each who can push does in a step.
#[derive(Clone, Copy, Debug)]
pub struct Lines(pub [Line; PUSHERS]);

impl Lines {
    pub const NONE: Self = Self([Line::NONE; PUSHERS]);
}

/// How far all the wires to `to` push the `k`th eight, but for those of `not`.
#[inline(always)]
fn pushed<E: Eight>(wires: &Wires, lines: &Lines, to: Push, not: usize, k: usize) -> E {
    let mut sum = E::all(0.0);
    for (from, far) in wires.each(to) {
        if from != not {
            sum = sum + lines.0[from % PUSHERS].get::<E>(k) * ramp(far, k);
        }
    }
    sum
}

/// The samples of an LFO.
#[inline(always)]
fn wave<E: Eight>(at: &Turning, out: &mut Line) {
    let each = (at.turns[1] - at.turns[0]) / STEP as f64;
    let begun = (at.turns[0] - at.turns[0].floor()) as f32;
    let one = E::all(1.0);
    for (k, along) in ALONG.iter().enumerate() {
        let part = (E::all(begun) + E::all(each as f32) * E::of(along)).part();
        let x = match at.shape {
            Shape::Sine => sine(one - part - part),
            Shape::Rise => part + part - one,
            Shape::Fall => one - part - part,
            Shape::Square => one.or(E::all(-1.0), part, E::all(0.5)),
            Shape::Triangle => {
                let part = (part + E::all(0.25)).part();
                one - E::all(4.0) * (part - E::all(0.5)).abs()
            }
            Shape::Chance => {
                let at = |i: f32| at.shape.after(at.turns[0] + each * f64::from(i));
                E::of(&along.map(at))
            }
        };
        out.set(k, x * ramp(at.depth, k));
    }
}

/// Which way of adding up `wide` means.
fn path(wide: bool) -> Path {
    match wide {
        true => Path::Avx2,
        false => Path::Sse2,
    }
}

/// Work out the LFOs that push something.
pub fn turn(wide: bool, wires: &Wires, lfos: &[Turning; 2], lines: &mut Lines) {
    #[inline(always)]
    fn work<E: Eight>(wires: &Wires, lfos: &[Turning; 2], lines: &mut Lines) {
        for (n, at) in lfos.iter().enumerate() {
            if wires.hears(LFO + n) {
                wave::<E>(at, &mut lines.0[LFO + n]);
            }
        }
    }
    on_path!(
        path(wide),
        work(wires: &Wires, lfos: &[Turning; 2], lines: &mut Lines)
    )
}

/// How far the reading goes on at each sample, on its way from one speed to
/// another and pushed by all but the sound itself, but never further than `top`;
/// and the furthest of them.
pub fn steps(
    wide: bool,
    wires: &Wires,
    lines: &Lines,
    speed: [f32; 2],
    top: f32,
    out: &mut Line,
) -> f32 {
    #[inline(always)]
    fn work<E: Eight>(
        wires: &Wires,
        lines: &Lines,
        speed: [f32; 2],
        top: f32,
        out: &mut Line,
        most: &mut f32,
    ) {
        let mut furthest = E::all(0.0);
        for k in 0..ROWS {
            let push = pushed::<E>(wires, lines, Push::Pitch, SOUND, k);
            let step = (ramp::<E>(speed, k) * exp2(push)).within(0.0, top);
            furthest = furthest.most(step);
            out.set(k, step);
        }
        *most = furthest.top();
    }
    let most = &mut 0.0;
    on_path!(
        path(wide),
        work(
            wires: &Wires,
            lines: &Lines,
            speed: [f32; 2],
            top: f32,
            out: &mut Line,
            most: &mut f32,
        )
    );
    *most
}

/// Both sides' mean, and no more than a whole however loud it is: nothing goes
/// further than what is connected says.
pub fn middle(x: &[[f32; STEP]; 2]) -> Line {
    Line(std::array::from_fn(|i| {
        (0.5 * (x[0][i] + x[1][i])).clamp(-1.0, 1.0)
    }))
}

/// Where the filter is at each sample, on its way from one cutoff in Hz and
/// resonance in dB to the others.
pub fn course(
    wide: bool,
    wires: &Wires,
    lines: &Lines,
    kind: Kind,
    [from, to]: [[f32; 2]; 2],
    rate: f32,
) -> Course {
    #[inline(always)]
    fn work<E: Eight>(
        wires: &Wires,
        lines: &Lines,
        kind: Kind,
        ends: [[f32; 2]; 2],
        out: &mut Course,
    ) {
        for k in 0..ROWS {
            let far = |to: Push| pushed::<E>(wires, lines, to, PUSHERS, k);
            let cutoff = ramp::<E>(ends[0], k) * exp2(far(Push::Cutoff));
            let resonance = ramp::<E>(ends[1], k) + far(Push::Resonance);
            out.set(k, kind, cutoff, resonance);
        }
    }
    let mut course = Course::NONE;
    let ends = [[from[0] / rate, to[0] / rate], [from[1], to[1]]];
    let out = &mut course;
    on_path!(
        path(wide),
        work(wires: &Wires, lines: &Lines, kind: Kind, ends: [[f32; 2]; 2], out: &mut Course)
    );
    course
}

/// How loud a note is, and which side it is on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Loud {
    pub gain: f32,
    pub pan: f32,
}

/// Make `x` as loud as it is to be on each side.
pub fn loud(
    wide: bool,
    wires: &Wires,
    lines: &Lines,
    [from, to]: [Loud; 2],
    x: &mut [[f32; STEP]; 2],
) {
    #[inline(always)]
    fn work<E: Eight>(
        wires: &Wires,
        lines: &Lines,
        from: Loud,
        to: Loud,
        x: &mut [[f32; STEP]; 2],
    ) {
        let (none, one) = (E::all(0.0), E::all(1.0));
        let [l, r] = x;
        let (l, r) = (l.as_chunks_mut::<8>().0, r.as_chunks_mut::<8>().0);
        for (k, (l, r)) in l.iter_mut().zip(r).enumerate() {
            let far = |to: Push| pushed::<E>(wires, lines, to, PUSHERS, k);
            let gain = ramp::<E>([from.gain, to.gain], k) * exp2(far(Push::Volume));
            let pan = ramp::<E>([from.pan, to.pan], k) + far(Push::Pan);
            let pan = pan.within(-1.0, 1.0);
            (E::of(l) * gain * (one - pan.most(none))).put(l);
            (E::of(r) * gain * (one + pan.least(none))).put(r);
        }
    }
    on_path!(
        path(wide),
        work(wires: &Wires, lines: &Lines, from: Loud, to: Loud, x: &mut [[f32; STEP]; 2])
    )
}
