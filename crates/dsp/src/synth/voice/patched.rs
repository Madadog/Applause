//! **A note that has a graph** ([`graph`](super::super::graph)): what makes its
//! sound each by itself, and then box by box.
//!
//! All the voices have the same graph, so a box is worked out for every one of
//! them before the next box is: that way the filter still has four of them
//! abreast. What makes the sound is worked out by [`Voice::render_quick`], which
//! has each of its oscillators by itself anyway.
//!
//! Up to the amplifier there are as many channels as the copies of the
//! oscillators ask for, and after it as many as that, or two once a note stands
//! anywhere but in the middle.

use super::super::boxes::{self, Said};
use super::super::graph::{fx_of, Kind, AMP, BOXES, FILTER, FX, OUT, WIRES};
use super::super::N_VOICES;
use super::*;

/// What makes a sound in a note, each by itself, and what the boxes make of it.
pub(super) struct Apart<'a> {
    pub(super) sound: &'a mut [[Block; 2]; BOXES],
    /// Which of them there is anything of, a bit for each.
    pub(super) heard: u16,
    /// The last two samples of each, for putting the top back.
    pub(super) top: &'a mut [[[f32; 2]; 2]; graph::SOURCES.len() + 1],
    pub(super) drive: Block,
    /// What pushes the first knob and the mix of each effect.
    pub(super) push: [[Option<Block>; 2]; FX],
}

/// How many samples of a box are kept for what has to wait for the filter.
const LATE: usize = filter::LATE;

/// What one effect keeps of one note.
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// What it was, and whether after the amplifier.
    what: Option<(Kind, bool)>,
    sides: [boxes::Kept; 2],
    /// Where its knobs were.
    was: [f32; 4],
}

/// What a voice keeps for the graph, beside what it keeps anyway.
#[derive(Clone, Copy, Debug)]
pub(in crate::synth) struct Kept {
    fx: [Slot; FX],
    top: [[[f32; 2]; 2]; graph::SOURCES.len() + 1],
    past: [[[f32; LATE]; 2]; BOXES],
    /// How many channels there are before the amplifier, and after it.
    sides: [usize; 2],
    /// Turns the note went in a sample.
    pace: f32,
    /// How many samples nothing has been heard of it since it was over.
    quiet: u32,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            fx: [Slot::default(); FX],
            top: Default::default(),
            past: [[[0.0; LATE]; 2]; BOXES],
            sides: [1; 2],
            pace: 0.0,
            quiet: 0,
        }
    }
}

/// What is being worked out of a voice.
#[derive(Clone, Copy, Debug)]
pub(in crate::synth) struct Work {
    sound: [[Block; 2]; BOXES],
    heard: u16,
    drive: Block,
    push: [[Option<Block>; 2]; FX],
    /// How loud the note is, left and right.
    loud: [Block; 2],
    pace: [f32; 2],
    /// Whether the note is over, and only what is after the amplifier sounds.
    over: bool,
}

impl Default for Work {
    fn default() -> Self {
        Self {
            sound: [[[0.0; TICK]; 2]; BOXES],
            heard: 0,
            drive: [0.0; TICK],
            push: [[None; 2]; FX],
            loud: [[0.0; TICK]; 2],
            pace: [0.0; 2],
            over: false,
        }
    }
}

/// All of that for all the voices.
pub(in crate::synth) struct Racks {
    kept: [Kept; N_VOICES],
    work: Box<[Work; N_VOICES]>,
    /// The lines of the resonators: for each voice, for each effect, two. They
    /// are asked for once, before anything plays, for any effect may become a
    /// resonator while it does; but nobody has to find room for them until one
    /// writes there, and one reads only what it has written.
    lines: Vec<f32>,
    /// How loud each wire was.
    was: [f32; WIRES],
    on: bool,
}

impl Default for Racks {
    fn default() -> Self {
        Self {
            kept: [Kept::default(); N_VOICES],
            work: Box::new([Work::default(); N_VOICES]),
            lines: Vec::new(),
            was: [0.0; WIRES],
            on: false,
        }
    }
}

impl Racks {
    pub(in crate::synth) fn prepare(&mut self, rate: f32) {
        let long = boxes::line(rate) * 2 * FX * N_VOICES;
        if self.lines.len() != long {
            self.lines = vec![0.0; long];
        }
        self.kept = [Kept::default(); N_VOICES];
        self.on = false;
    }

    /// The beginning of a sixteen: how loud the wires are in it.
    pub(in crate::synth) fn go_on(&mut self, set: &Set) -> [Ramp; WIRES] {
        if !set.graph.used {
            self.on = false;
            return [Ramp::default(); WIRES];
        }
        let first = !std::mem::replace(&mut self.on, true);
        if first {
            // Whatever is left here is of another sound.
            self.kept.iter_mut().for_each(Kept::forget);
        }
        let mut wires = [Ramp::default(); WIRES];
        for f in set.graph.feeds() {
            if let Some(n) = f.wire() {
                let to = set.wires[n];
                // One that is new is there at once: what it takes the place of
                // is gone at once.
                let was = if self.was[n] == GONE { to } else { self.was[n] };
                wires[n] = Ramp::new(was, to, 0);
            }
        }
        self.was = [GONE; WIRES];
        for n in set.graph.feeds().iter().filter_map(|f| f.wire()) {
            self.was[n] = set.wires[n];
        }
        wires
    }

    pub(in crate::synth) fn all(&mut self) -> Rack<'_> {
        Rack {
            kept: &mut self.kept,
            work: &mut self.work[..],
            lines: &mut self.lines,
        }
    }

    pub(in crate::synth) fn of(&mut self, n: usize) -> Rack<'_> {
        let long = self.lines.len() / N_VOICES;
        Rack {
            kept: &mut self.kept[n..=n],
            work: &mut self.work[n..=n],
            lines: &mut self.lines[n * long..][..long],
        }
    }
}

/// A level no wire has.
const GONE: f32 = -9.0;

/// Some of them, for as many voices.
pub(in crate::synth) struct Rack<'a> {
    pub(super) kept: &'a mut [Kept],
    work: &'a mut [Work],
    lines: &'a mut [f32],
}

impl Kept {
    /// Nothing of the last note is left.
    pub(super) fn forget(&mut self) {
        *self = Self::default();
    }

    /// What is before the amplifier, or after it, has two sides from now on, and
    /// the other begins from where the first is.
    fn widen(&mut self, after: bool, set: &Set, lines: &mut [f32]) {
        self.sides[usize::from(after)] = 2;
        for (n, slot) in self.fx.iter_mut().enumerate() {
            if slot.what.is_some_and(|(_, a)| a == after) {
                slot.sides[1] = slot.sides[0];
                let long = lines.len() / (2 * FX);
                let (l, r) = lines[2 * n * long..][..2 * long].split_at_mut(long);
                if slot.what.is_some_and(|(kind, _)| kind == Kind::Comb) {
                    r.copy_from_slice(l);
                }
            }
        }
        for (of, past) in self.past.iter_mut().enumerate() {
            let here = of == usize::from(AMP) || set.graph.is_after(of as u8);
            if here == after {
                past[1] = past[0];
            }
        }
        if !after {
            self.top.iter_mut().for_each(|top| top[1] = top[0]);
        }
    }
}

impl Voice {
    /// The sixteen of this note as far as what makes its sound.
    fn begin_apart(
        &mut self,
        set: &Set,
        hands: &Hands,
        at: usize,
        kept: &mut Kept,
        work: &mut Work,
        lines: &mut [f32],
    ) {
        self.live = self.going();
        if !self.live {
            return;
        }
        work.over = !self.sounding();
        work.heard = 0;
        if work.over {
            (self.was, self.sides) = (self.now, 0);
            (self.pushing, self.sharper, self.thinner) = (false, None, None);
            work.drive = [self.now.drive; TICK];
            work.push = [[None; 2]; FX];
            work.pace = [kept.pace; 2];
            return;
        }
        self.ringing = set.graph.rings();
        kept.quiet = 0;
        if kept.sides[0] == 1 && set.wide {
            if !set.graph.is_after(FILTER) {
                self.widen();
            }
            kept.widen(false, set, lines);
        }
        let first = self.fresh;
        self.go_on(set, hands, at);
        let mut apart = Apart {
            sound: &mut work.sound,
            heard: 0,
            top: &mut kept.top,
            drive: [0.0; TICK],
            push: [[None; 2]; FX],
        };
        match kept.sides[0] {
            2 => self.render_quick::<2>(set, hands, at, Some(&mut apart)),
            _ => self.render_quick::<1>(set, hands, at, Some(&mut apart)),
        }
        (work.heard, work.drive, work.push) = (apart.heard, apart.drive, apart.push);
        for (ch, loud) in work.loud.iter_mut().enumerate() {
            let way = Ramp::new(self.was.out[ch], self.now.out[ch], at);
            *loud = std::array::from_fn(|k| way.at(k));
            if let Some(by) = &self.quick.out {
                loud.iter_mut().zip(&by[ch]).for_each(|(x, by)| *x *= by);
            }
        }
        let level = |a: &Aim| a.out[0] == a.out[1];
        let middle = level(&self.was) && level(&self.now) && self.quick.out.is_none();
        if kept.sides[1] == 1 && !(middle && kept.sides[0] == 1) {
            if set.graph.is_after(FILTER) {
                self.channel[1] = self.channel[0];
                self.under[1] = self.under[0];
            }
            kept.widen(true, set, lines);
        }
        let pace = exp2((self.seen.tone - 69.0) * (1.0 / 12.0)) * set.a4;
        let was = if first || kept.pace == 0.0 { pace } else { kept.pace };
        (work.pace, kept.pace) = ([was, pace], pace);
    }
}

/// Everything that goes into box `b` of one note.
fn gather(b: u8, set: &Set, hands: &Hands, kept: &Kept, work: &Work) -> [Block; 2] {
    let mut x = [[0.0; TICK]; 2];
    let after = set.graph.is_after(b);
    let sides = kept.sides[usize::from(after)];
    for f in set.graph.feeding(b) {
        let from = f.from as usize;
        if work.heard & 1 << from == 0 {
            continue;
        }
        let of_after = f.from == AMP || set.graph.is_after(f.from);
        let has = kept.sides[usize::from(of_after)];
        for (ch, x) in x.iter_mut().enumerate().take(sides) {
            let side = ch.min(has - 1);
            let (now, past) = (&work.sound[from][side], &kept.past[from][side]);
            let mut y = *now;
            if f.late > 0 {
                let late = usize::from(f.late).min(LATE);
                y[late..].copy_from_slice(&now[..TICK - late]);
                y[..late].copy_from_slice(&past[LATE - late..]);
            }
            if f.past {
                y.iter_mut().zip(&work.loud[ch]).for_each(|(y, by)| *y *= by);
            }
            match f.wire() {
                None => x.iter_mut().zip(&y).for_each(|(x, y)| *x += y),
                Some(n) => {
                    let level = hands.wires[n];
                    for k in 0..TICK {
                        x[k] += y[k] * level.at(k);
                    }
                }
            }
        }
    }
    x
}

/// What is quieter than this is over, and for how long it has to be: longer than
/// the lowest resonator takes to go round.
const QUIET: f32 = 1e-5;
const WAITS: f32 = 0.06;

/// [`super::tick`], with a graph.
pub(super) fn tick(voices: &mut [Voice], rack: Rack<'_>, set: &Set, hands: &Hands, at: usize) {
    let Rack { kept, work, lines } = rack;
    let plan = &set.graph;
    let long = lines.len() / voices.len().max(1);
    for (n, v) in voices.iter_mut().enumerate() {
        if v.live || v.going() {
            let lines = &mut lines[n * long..][..long];
            v.begin_apart(set, hands, at, &mut kept[n], &mut work[n], lines);
        }
    }
    for &b in plan.order() {
        let after = plan.is_after(b);
        let goes = |v: &Voice, w: &Work| v.live && (!w.over || (after && v.ringing));
        for (n, v) in voices.iter_mut().enumerate() {
            let (kept, work) = (&mut kept[n], &mut work[n]);
            if !goes(v, work) {
                continue;
            }
            let mut x = gather(b, set, hands, kept, work);
            let mut sides = kept.sides[usize::from(after)];
            match b {
                FILTER => {
                    for (x, ch) in x.iter_mut().zip(&mut v.channel).take(sides) {
                        ch.drive(x, &work.drive);
                    }
                    (v.out, v.sides) = (x, sides);
                    continue;
                }
                AMP => {
                    if kept.sides == [1, 2] {
                        x[1] = x[0];
                    }
                    sides = kept.sides[1];
                    for (x, loud) in x.iter_mut().zip(&work.loud).take(sides) {
                        x.iter_mut().zip(loud).for_each(|(x, by)| *x *= by);
                    }
                }
                OUT => {
                    if sides == 1 {
                        x[1] = x[0];
                    }
                    v.out = x;
                    continue;
                }
                _ => {
                    let Some(fx) = fx_of(b) else { continue };
                    let lines = &mut lines[n * long..][..long];
                    effect(fx, &mut x[..sides], (set, v, at), kept, work, lines);
                }
            }
            work.sound[b as usize] = x;
            work.heard |= 1 << b;
        }
        if b == FILTER {
            let mut waiting = [(0, 0); ABREAST];
            let mut many = 0;
            for n in 0..voices.len() {
                let sides = match goes(&voices[n], &work[n]) {
                    true => voices[n].sides,
                    false => 0,
                };
                for side in 0..sides {
                    waiting[many] = (n, side);
                    many += 1;
                    if many == ABREAST {
                        through(voices, &waiting, many, set, at);
                        many = 0;
                    }
                }
            }
            if many > 0 {
                through(voices, &waiting, many, set, at);
            }
            for (v, work) in voices.iter().zip(work.iter_mut()) {
                if goes(v, work) {
                    work.sound[FILTER as usize] = v.out;
                    work.heard |= 1 << FILTER;
                }
            }
        }
    }
    for (n, v) in voices.iter_mut().enumerate().filter(|(_, v)| v.live) {
        let (kept, work) = (&mut kept[n], &work[n]);
        for f in plan.feeds().iter().filter(|f| f.late > 0) {
            let from = f.from as usize;
            for (past, x) in kept.past[from].iter_mut().zip(&work.sound[from]) {
                match work.heard & 1 << from != 0 {
                    true => past.copy_from_slice(&x[TICK - LATE..]),
                    false => *past = [0.0; LATE],
                }
            }
        }
        if work.over {
            if !v.ringing {
                v.out = [[0.0; TICK]; 2];
            }
            let loudest = v.out.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs()));
            kept.quiet = if loudest < QUIET { kept.quiet + TICK as u32 } else { 0 };
            v.ringing &= plan.rings() && (kept.quiet as f32) < WAITS * set.rate;
        }
        v.out.iter_mut().for_each(|out| out[..at].fill(0.0));
        v.swing_back(at);
    }
}

/// One effect of one note.
fn effect(
    fx: usize,
    x: &mut [Block],
    (set, v, at): (&Set, &Voice, usize),
    kept: &mut Kept,
    work: &Work,
    lines: &mut [f32],
) {
    let kind = set.graph.kinds[fx];
    let what = Some((kind, set.graph.is_after(graph::fx(fx))));
    let slot = &mut kept.fx[fx];
    let [a, b, c, mix] = set.fx[fx];
    let share = |x: f32| x.clamp(0.0, 1.0);
    let now = [
        share(a + v.moved[fx][0]),
        b,
        c,
        share(mix + v.moved[fx][1]),
    ];
    if slot.what != what {
        *slot = Slot {
            what,
            was: now,
            ..Slot::default()
        };
    }
    let was = std::mem::replace(&mut slot.was, now);
    let [push, blend] = work.push[fx];
    let way = Ramp::new(was[3], now[3], at);
    let said = Said {
        kind,
        main: [was[0], now[0]],
        push,
        was: [was[1], was[2]],
        now: [now[1], now[2]],
        mix: match blend {
            None => std::array::from_fn(|k| way.at(k)),
            Some(by) => std::array::from_fn(|k| share(way.at(k) + by[k])),
        },
        pace: work.pace,
        rate: set.rate,
        at,
    };
    let long = lines.len() / (2 * FX);
    for (ch, x) in x.iter_mut().enumerate() {
        let line = &mut lines[(2 * fx + ch) * long..][..long];
        boxes::run(&said, x, &mut slot.sides[ch], line);
    }
}
