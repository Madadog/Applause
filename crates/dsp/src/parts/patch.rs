//! **A graph inside some notes, run** ([`super::graph`]), for a synthesiser that
//! works a few dozen samples at a time and some notes side by side.
//!
//! The instrument puts what each of its sources made into [`Patch::source`] and how
//! loud the note is into [`Patch::loud`], and [`Patch::run`] goes from box to box.
//! A box is worked out for every note before the next one is, so that the
//! instrument's own filters, which are given back to it, can have them abreast.
//!
//! All there is one of is either a mean for a tick or a line over it. What the
//! effects keep of a note is kept by *place*, which is where the instrument has the
//! note; what is being worked out, by *seat*, which is one of those that go together.

use super::boxes::{self, Said};
use super::graph::{Kind, Plan, FX, MOST, WIRES};
use crate::synth::osc::{Block, TICK};

/// The most samples there are in a tick.
pub(crate) const LONGEST: usize = 64;
pub(crate) type Line = [f32; LONGEST];
/// The most that a filter is late.
const LATE: usize = 3;
/// What is quieter than this is over, and for how long it has to be: longer than the
/// lowest resonator takes to go round.
const QUIET: f32 = 1e-5;
const WAITS: f32 = 0.06;
/// An instrument's own filter may whistle by itself for ever. With an amplifier behind
/// it nobody hears that once the note is over. Where there is none it gets quieter by
/// itself: what comes into it has been quieter than this, for so many seconds, and then
/// it takes one second to a thousandth.
const NOTHING: f32 = 1e-4;
const WHISTLES: f32 = 0.5;
/// So quiet, and it is as good as off.
const GONE_OUT: f32 = 1e-7;

/// What one effect keeps of one note.
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// What it was, and whether after the amplifier.
    what: Option<(Kind, bool)>,
    sides: [boxes::Kept; 2],
    /// Where its knobs were.
    was: [f32; 4],
}

/// What a note keeps.
#[derive(Clone, Copy, Debug)]
struct Kept {
    /// Which of the lines are its own.
    home: usize,
    fx: [Slot; FX],
    /// The end of each box's last tick, for what has to wait.
    past: [[[f32; LATE]; 2]; MOST],
    sides: usize,
    /// Turns the note went in a sample.
    pace: f32,
    /// How many samples nothing has been heard of it.
    quiet: u32,
    /// For how many samples nothing has come into each filter, and how loud it still is.
    still: [u32; 2],
    lasts: [f32; 2],
}

impl Kept {
    fn new(home: usize) -> Self {
        Self {
            home,
            fx: [Slot::default(); FX],
            past: [[[0.0; LATE]; 2]; MOST],
            sides: 1,
            pace: 0.0,
            quiet: 0,
            still: [0; 2],
            lasts: [1.0; 2],
        }
    }
}

/// From where to where something goes in a tick.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Way {
    first: f32,
    step: f32,
}

impl Way {
    /// From `a`, just before sample `start`, to `b` at the last of `n`.
    #[inline]
    pub(crate) fn new([a, b]: [f32; 2], start: usize, n: usize) -> Self {
        let step = (b - a) / (n - start) as f32;
        Self { first: a + step * (1.0 - start as f32), step }
    }
    #[inline]
    pub(crate) fn at(self, k: usize) -> f32 {
        self.first + self.step * k as f32
    }
}

/// One of the notes that go together.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seat {
    pub(crate) place: usize,
    /// Turns it makes in a sample.
    pub(crate) pace: f32,
    /// How far the first knob and the mix of each effect are moved.
    pub(crate) moved: [[f32; 2]; FX],
    /// Whether the note is over, and only what is after the amplifier sounds.
    pub(crate) over: bool,
    /// How much of it is left, where it had to make room.
    pub(crate) left: [f32; 2],
    /// Nobody sits there.
    pub(crate) empty: bool,
}

impl Default for Seat {
    fn default() -> Self {
        Self {
            place: 0,
            pace: 0.0,
            moved: [[0.0; 2]; FX],
            over: false,
            left: [1.0; 2],
            empty: false,
        }
    }
}

/// What is the same for all of them.
#[derive(Clone, Copy)]
pub(crate) struct Tick<'a> {
    pub(crate) plan: &'a Plan,
    pub(crate) knobs: &'a [[f32; 4]; FX],
    pub(crate) levels: &'a [f32; WIRES],
    pub(crate) sides: usize,
    /// The first sample there is, and how many.
    pub(crate) start: usize,
    pub(crate) n: usize,
    pub(crate) rate: f32,
}

pub(crate) struct Patch {
    kept: Vec<Kept>,
    /// The lines of the resonators: for each place, for each effect, two. They are
    /// asked for before anything plays, for any effect may become a resonator while
    /// it does; but nobody has to find room for them until one writes there, and one
    /// reads only what it has written.
    lines: Vec<f32>,
    /// What each box of each seat has made.
    sound: Vec<[Line; 2]>,
    /// How loud each seat's note is, left and right.
    loud: Vec<[Line; 2]>,
    /// Of which boxes of a seat there is anything, a bit for each.
    heard: Vec<u32>,
    /// How loud each wire is, at both ends of the tick.
    wires: [[f32; 2]; WIRES],
    on: bool,
}

/// A level no wire has.
const GONE: f32 = -9.0;

impl Patch {
    pub(crate) fn new(places: usize, seats: usize) -> Self {
        Self {
            kept: (0..places).map(Kept::new).collect(),
            lines: Vec::new(),
            sound: vec![[[0.0; LONGEST]; 2]; seats * MOST],
            loud: vec![[[0.0; LONGEST]; 2]; seats],
            heard: vec![0; seats],
            wires: [[GONE; 2]; WIRES],
            on: false,
        }
    }

    /// Make everything ready for working at `rate` at the most. Not on the audio
    /// thread.
    pub(crate) fn prepare(&mut self, rate: f32) {
        let long = boxes::line(rate) * 2 * FX * self.kept.len();
        if self.lines.len() != long {
            self.lines = vec![0.0; long];
        }
        (0..self.kept.len()).for_each(|place| self.forget(place));
        self.on = false;
    }

    /// A note is about to begin in a place, maybe the first there is with a graph.
    pub(crate) fn begin(&mut self, place: usize, plan: &Plan, levels: &[f32; WIRES]) {
        if plan.used && !self.on {
            self.go_on(plan, levels);
        }
        self.forget(place);
    }

    /// Nothing of the last note in a place is left.
    fn forget(&mut self, place: usize) {
        self.kept[place] = Kept::new(self.kept[place].home);
    }

    /// The note in `from` goes on in `to`.
    pub(crate) fn moved(&mut self, from: usize, to: usize) {
        self.kept.swap(from, to);
    }

    /// Whether nothing has come out of a place for so long that nothing will.
    pub(crate) fn is_quiet(&self, place: usize, rate: f32) -> bool {
        self.kept[place].quiet as f32 > WAITS * rate
    }

    /// The beginning of a tick: how loud the wires are in it.
    pub(crate) fn go_on(&mut self, plan: &Plan, levels: &[f32; WIRES]) {
        if !std::mem::replace(&mut self.on, plan.used) && plan.used {
            // Whatever is left here is of another sound.
            (0..self.kept.len()).for_each(|place| self.forget(place));
            self.wires = [[GONE; 2]; WIRES];
        }
        if !plan.used {
            return;
        }
        let was = self.wires;
        self.wires = [[GONE; 2]; WIRES];
        for n in plan.feeds().iter().filter_map(|f| f.wire()) {
            // One that is new is there at once: what it takes the place of is gone at
            // once.
            let from = if was[n][1] == GONE { levels[n] } else { was[n][1] };
            self.wires[n] = [from, levels[n]];
        }
    }

    /// Nothing has been made yet for a seat.
    pub(crate) fn sit(&mut self, seat: usize) {
        self.heard[seat] = 0;
    }

    /// Where source `of` (or whatever box) of a seat puts what it makes.
    pub(crate) fn source(&mut self, seat: usize, of: u8) -> &mut [Line; 2] {
        self.heard[seat] |= 1 << of;
        &mut self.sound[seat * MOST + of as usize]
    }

    /// The sources of all the seats, `MOST` to each.
    pub(crate) fn sources(&mut self) -> &mut [[Line; 2]] {
        &mut self.sound
    }

    pub(crate) fn loud(&mut self, seat: usize) -> &mut [Line; 2] {
        &mut self.loud[seat]
    }

    pub(crate) fn made(&self, seat: usize, of: u8) -> &[Line; 2] {
        &self.sound[seat * MOST + of as usize]
    }

    /// From box to box, and what comes out is the last of them. `shares` says how much
    /// of a source, or of a filter, goes by one of its usual ways on one side, and
    /// `filter` puts that box of every seat that is asked for through the
    /// instrument's own.
    pub(crate) fn run(
        &mut self,
        t: &Tick<'_>,
        seats: &[Seat],
        shares: impl Fn(usize, u8, u8, usize) -> [f32; 2],
        mut filter: impl FnMut(&mut Self, usize, &[bool]),
    ) {
        let plan = t.plan;
        let shape = plan.shape;
        for s in seats.iter().filter(|s| !s.empty) {
            self.widen(s.place, t);
        }
        for &b in plan.order() {
            let mut goes = [false; LONGEST];
            for (seat, s) in seats.iter().enumerate() {
                if s.empty || (s.over && !plan.is_after(b)) {
                    continue;
                }
                goes[seat] = true;
                self.gather(t, b, (seat, s.place), &shares);
                let here = seat * MOST + b as usize;
                if b == shape.out() {
                    if s.left != [1.0; 2] {
                        let left = Way::new(s.left, t.start, t.n);
                        for x in &mut self.sound[here][..t.sides] {
                            (t.start..t.n).for_each(|k| x[k] *= left.at(k));
                        }
                    }
                } else if b == shape.amp() {
                    let both = self.sound[here].iter_mut().zip(&self.loud[seat]);
                    for (x, loud) in both.take(t.sides) {
                        x.iter_mut().zip(loud).for_each(|(x, by)| *x *= by);
                    }
                } else if let Some(fx) = shape.fx_of(b) {
                    self.effect(t, (fx, b), seat, s);
                }
                self.heard[seat] |= 1 << b;
            }
            if let Some(f) = shape.filter_of(b) {
                let bare = !shape.amp || plan.is_after(b);
                let mut lasts = [[1.0; 2]; LONGEST];
                for (seat, s) in seats.iter().enumerate().filter(|_| bare) {
                    if goes[seat] {
                        lasts[seat] = self.lasts(t, (seat, s.place), b, f);
                    }
                }
                filter(self, f, &goes[..seats.len()]);
                for (seat, lasts) in lasts.iter().enumerate().take(seats.len()) {
                    if *lasts != [1.0; 2] {
                        let way = Way::new(*lasts, t.start, t.n);
                        for x in &mut self.sound[seat * MOST + b as usize][..t.sides] {
                            (t.start..t.n).for_each(|k| x[k] *= way.at(k));
                        }
                    }
                }
            }
        }
        for (seat, s) in seats.iter().enumerate().filter(|(_, s)| !s.empty) {
            self.end(t, seat, s);
        }
    }

    /// How loud filter `f` still is at both ends of the tick. Box `b` has what comes
    /// into it.
    fn lasts(&mut self, t: &Tick<'_>, (seat, place): (usize, usize), b: u8, f: usize) -> [f32; 2] {
        let comes = self.sound[seat * MOST + b as usize][..t.sides].iter().flatten();
        let silent = comes.fold(0.0f32, |m, x| m.max(x.abs())) < NOTHING;
        let (kept, n) = (&mut self.kept[place], t.n - t.start);
        kept.still[f] = if silent { kept.still[f].saturating_add(n as u32) } else { 0 };
        let was = kept.lasts[f];
        let now = match kept.still[f] as f32 > WHISTLES * t.rate {
            true if was < GONE_OUT => 0.0,
            true => was * 1e-3f32.powf(n as f32 / t.rate),
            false if was > 0.999 => 1.0,
            false => was + 0.2 * (1.0 - was),
        };
        kept.lasts[f] = now;
        [was, now]
    }

    /// Everything that goes into box `b` of one note.
    fn gather(
        &mut self,
        t: &Tick<'_>,
        b: u8,
        (seat, place): (usize, usize),
        shares: &impl Fn(usize, u8, u8, usize) -> [f32; 2],
    ) {
        let first = seat * MOST;
        // All a box gets is from others, so it can be added up where it will be.
        let mut to = [[0.0; LONGEST]; 2];
        let heard = self.heard[seat];
        for (side, to) in to.iter_mut().enumerate().take(t.sides) {
            for f in t.plan.feeding(b) {
                if heard & 1 << f.from == 0 {
                    continue;
                }
                let ends = match f.wire() {
                    // One that came while a note began, in the middle of a tick.
                    Some(n) if self.wires[n][1] == GONE => [t.levels[n]; 2],
                    Some(n) => self.wires[n],
                    None => shares(seat, f.from, f.part, side),
                };
                if ends == [0.0; 2] {
                    continue;
                }
                let from = &self.sound[first + f.from as usize][side];
                let late = usize::from(f.late).min(LATE);
                let waited;
                let from = match late {
                    0 => from,
                    _ => {
                        let mut y = [0.0; LONGEST];
                        y[late..t.n].copy_from_slice(&from[..t.n - late]);
                        let past = &self.kept[place].past[f.from as usize][side];
                        y[..late].copy_from_slice(&past[LATE - late..]);
                        waited = y;
                        &waited
                    }
                };
                let way = Way::new(ends, t.start, t.n);
                match f.past {
                    false if ends == [1.0; 2] => {
                        to.iter_mut().zip(from).for_each(|(to, x)| *to += x);
                    }
                    false => {
                        let both = to.iter_mut().zip(from).enumerate();
                        both.for_each(|(k, (to, x))| *to += x * way.at(k));
                    }
                    true => {
                        let both = to.iter_mut().zip(from).zip(&self.loud[seat][side]);
                        let both = both.enumerate();
                        both.for_each(|(k, ((to, x), loud))| *to += x * loud * way.at(k));
                    }
                }
            }
            // What was there before the note began, or is past the end of the tick.
            to[..t.start].fill(0.0);
            to[t.n..].fill(0.0);
        }
        self.sound[first + b as usize] = to;
    }

    /// The other side begins from where the first is.
    fn widen(&mut self, place: usize, t: &Tick<'_>) {
        let kept = &mut self.kept[place];
        let was = std::mem::replace(&mut kept.sides, t.sides);
        if !(was == 1 && t.sides == 2) {
            return;
        }
        let long = self.lines.len() / (2 * FX * self.kept.len());
        let kept = &mut self.kept[place];
        kept.past.iter_mut().for_each(|past| past[1] = past[0]);
        for (n, slot) in kept.fx.iter_mut().enumerate() {
            slot.sides[1] = slot.sides[0];
            if slot.what.is_some_and(|(kind, _)| kind == Kind::Comb) {
                let own = &mut self.lines[2 * (kept.home * FX + n) * long..][..2 * long];
                let (l, r) = own.split_at_mut(long);
                r.copy_from_slice(l);
            }
        }
    }

    fn effect(&mut self, t: &Tick<'_>, (fx, of): (usize, u8), seat: usize, s: &Seat) {
        let long = self.lines.len() / (2 * FX * self.kept.len());
        let kept = &mut self.kept[s.place];
        let kind = t.plan.kinds[fx];
        let what = Some((kind, t.plan.is_after(of)));
        let pace = if kept.pace == 0.0 { s.pace } else { kept.pace };
        let slot = &mut kept.fx[fx];
        let [a, second, third, mix] = t.knobs[fx];
        let share = |x: f32| x.clamp(0.0, 1.0);
        let [by, blend] = s.moved[fx];
        let now = [share(a + by), second, third, share(mix + blend)];
        if slot.what != what {
            *slot = Slot { what, was: now, ..Slot::default() };
        }
        let was = std::mem::replace(&mut slot.was, now);
        let way = |k: usize| Way::new([was[k], now[k]], t.start, t.n);
        let knobs: [Way; 4] = std::array::from_fn(way);
        let pace = Way::new([pace, s.pace], t.start, t.n);
        let own = &mut self.lines[2 * (kept.home * FX + fx) * long..][..2 * long];
        for from in (0..t.n).step_by(TICK) {
            if from + TICK <= t.start {
                continue;
            }
            let at = t.start.saturating_sub(from);
            // Just before the first sample, and at the last.
            let ends = |w: Way| [w.at(from + at) - w.step, w.at(from + TICK - 1)];
            let [main, second, third, mix] = knobs;
            let (b, c) = (ends(second), ends(third));
            let said = Said {
                kind,
                main: ends(main),
                push: None,
                was: [b[0], c[0]],
                now: [b[1], c[1]],
                mix: std::array::from_fn(|k| mix.at(from + k)),
                pace: ends(pace),
                rate: t.rate,
                at,
            };
            let sound = &mut self.sound[seat * MOST + of as usize];
            for (side, x) in sound.iter_mut().enumerate().take(t.sides) {
                let x: &mut Block = (&mut x[from..from + TICK]).try_into().expect("a block");
                let line = &mut own[side * long..][..long];
                boxes::run(&said, x, &mut slot.sides[side], line);
            }
        }
    }

    /// Keep what is needed in the next tick, and whether anything came out.
    fn end(&mut self, t: &Tick<'_>, seat: usize, s: &Seat) {
        let kept = &mut self.kept[s.place];
        kept.pace = s.pace;
        for f in t.plan.feeds().iter().filter(|f| f.late > 0) {
            let from = f.from as usize;
            let heard = self.heard[seat] & 1 << from != 0;
            let made = &self.sound[seat * MOST + from];
            for (past, x) in kept.past[from].iter_mut().zip(made) {
                match heard {
                    true => past.copy_from_slice(&x[t.n - LATE..t.n]),
                    false => *past = [0.0; LATE],
                }
            }
        }
        let out = &self.sound[seat * MOST + t.plan.shape.out() as usize];
        let all = out[..t.sides].iter().flat_map(|x| &x[t.start..t.n]);
        let loudest = all.fold(0.0f32, |m, x| m.max(x.abs()));
        kept.quiet = match loudest < QUIET {
            true => kept.quiet.saturating_add((t.n - t.start) as u32),
            false => 0,
        };
    }
}
