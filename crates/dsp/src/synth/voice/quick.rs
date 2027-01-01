//! **What goes at the speed of sound**: the slots whose source does.
//!
//! An envelope, the wheel or a slow LFO is worked out once in sixteen samples
//! and gone to in a straight line. An oscillator, the noise, or an LFO that
//! goes round forty times a second or more is a line of samples, and what it
//! moves has to follow every one of them. Both are slots, and whoever connects
//! one to a knob need not know which it is.
//!
//! A note with such a slot is worked out here, and one without in
//! [`Voice::render`], which knows nothing of it. The sixteen samples of one
//! thing are worked out before those of the next, so what pushes comes first
//! ([`Quicks::go_on`] says in what order). That cannot be where an oscillator
//! pushes itself, or two push each other. Those are worked out one sample at a
//! time, all copies of an oscillator side by side, and what comes round is a
//! sample late and the mean of two, or it would whistle at half the sample rate.
//!
//! Something that is new in a slot, or that is taken out of one, comes and goes
//! within sixteen samples, so nothing jumps.

use super::super::graph;
use super::super::osc::{Forms, Sway, FASTEST};
use super::super::wave::TURN;
use super::patched::Apart;
use super::round::{Cross, Lead, Maker, Reach, Round as GoesRound};
use super::*;

/// Who pushes, by place: the LFOs, the oscillators, the one underneath, and the
/// noise.
const MADE: usize = 6;
const OSC: usize = 2;
const SUB: usize = 4;
const NOISE: usize = 5;
/// The first three of those that can be pushed themselves: their place less
/// [`OSC`].
pub(super) const MAKERS: usize = 3;

/// Where a source is among those that push, if it is one that can.
fn pusher(from: Source) -> Option<usize> {
    Some(match from {
        Source::Lfo1 => 0,
        Source::Lfo2 => 1,
        Source::Osc1 => OSC,
        Source::Osc2 => OSC + 1,
        Source::Sub => SUB,
        Source::Noise => NOISE,
        _ => return None,
    })
}

const fn bit(to: Dest) -> u64 {
    1 << to as u64
}

/// The slots that push, on their way from where they were.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::synth) struct Quicks {
    all: [(Route, f32); SLOTS],
    any: bool,
    /// Whether anything was worked out for the last sixteen.
    lately: bool,
    stages: [Stage; MAKERS],
    /// Those that push, as the notes want them; which things are pushed, by
    /// [`bit`]; and who pushes, by place.
    wires: [Wire; SLOTS],
    used: usize,
    to: u64,
    from: u32,
}

/// What is worked out together: which of the makers, a bit for each, and
/// whether something in it goes round to where it came from.
#[derive(Clone, Copy, Debug, Default)]
struct Stage {
    who: u8,
    round: bool,
}

impl Quicks {
    /// Sixteen samples further, to what the slots say.
    pub(in crate::synth) fn go_on(&mut self, set: &Set) {
        // Notes that have a graph are worked out here whatever pushes.
        let wanted = set.quick || set.graph.used;
        if !self.any && !wanted && !self.lately {
            return;
        }
        self.lately = wanted;
        self.any = false;
        (self.used, self.to, self.from) = (0, 0, 0);
        for ((at, was), to) in self.all.iter_mut().zip(&set.quicks) {
            *was = at.reach;
            match (at.from, at.to) == (to.from, to.to) {
                true => at.reach = to.reach,
                // What is there goes first.
                false if at.reach != 0.0 => at.reach = 0.0,
                false => (*at, *was) = (*to, 0.0),
            }
            self.any |= at.from != Source::Off;
            if let Some(from) = pusher(at.from) {
                let (to, by) = (bit(at.to), Ramp::new(*was, at.reach, 0));
                self.wires[self.used] = Wire { from, to, by };
                self.used += 1;
                self.to |= to;
                self.from |= 1 << from;
            }
        }
        self.stages = self.stages(set.crossed);
    }

    /// The order to work the makers out in.
    fn stages(&self, crossed: bool) -> [Stage; MAKERS] {
        // Who each has to wait for.
        let mut waits = [0u8; MAKERS];
        if crossed {
            waits[0] = 1 << 1;
        }
        for (at, _) in &self.all {
            let Some(from) = pusher(at.from).filter(|from| (OSC..=SUB).contains(from)) else {
                continue;
            };
            let who = 1 << (from - OSC);
            match at.to {
                Dest::Pitch => waits.iter_mut().for_each(|w| *w |= who),
                Dest::Wave | Dest::Width | Dest::Phase | Dest::Cross => waits[0] |= who,
                Dest::Pitch2 | Dest::Wave2 | Dest::Width2 | Dest::Phase2 => waits[1] |= who,
                _ => {}
            }
        }
        // And for whom those have to.
        for by in 0..MAKERS {
            for n in 0..MAKERS {
                if waits[n] & 1 << by != 0 {
                    waits[n] |= waits[by];
                }
            }
        }
        let mut stages = [Stage::default(); MAKERS];
        let mut done = 0u8;
        for stage in &mut stages {
            let next = (0..MAKERS).filter(|n| done & 1 << n == 0).find_map(|n| {
                let round = |m: &usize| waits[n] & 1 << m != 0 && waits[*m] & 1 << n != 0;
                let who = (0..MAKERS)
                    .filter(round)
                    .fold(1 << n, |all, m| all | 1 << m);
                (waits[n] & !who & !done == 0).then_some(Stage {
                    who,
                    round: waits[n] & 1 << n != 0,
                })
            });
            *stage = next.unwrap_or_default();
            done |= stage.who;
        }
        stages
    }

    pub(super) fn any(&self) -> bool {
        self.any
    }

    /// How far the mean of what pushes moves `to`, for what cannot be pushed so
    /// quickly.
    pub(super) fn slowly(&self, to: Dest, mean: &[f32; MADE]) -> f32 {
        if self.to & bit(to) == 0 {
            return 0.0;
        }
        let here = self.all.iter().filter(|(at, _)| at.to == to);
        here.filter_map(|(at, _)| Some(mean[pusher(at.from)?] * at.reach))
            .sum()
    }
}

/// What a note keeps from one sixteen to the next for this.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Kept {
    /// Where each copy of the second oscillator was, pushes and all. The first
    /// one's are in [`Voice::pushed`].
    pushed: [u32; UNISON],
    /// Whether those are of the last sixteen.
    led: [bool; 2],
    /// How far ahead each was that all its copies are pushed alike.
    ahead: [Option<u32>; MAKERS],
    /// The last two samples of each maker, and how far behind its first saw was.
    ends: [[f32; 2]; MAKERS],
    behind: [f32; MAKERS],
    /// What each of those that push came to on average.
    pub(super) mean: [f32; MADE],
    /// What is to be done after the filter: how loud it is, and where.
    pub(super) out: Option<[Block; 2]>,
}

impl Kept {
    /// Maker `n` is not pushed for sixteen samples.
    fn forget(&mut self, n: usize) {
        self.ahead[n] = Some(0);
        if n < 2 {
            self.led[n] = false;
        }
    }

    /// Nothing pushes for sixteen samples.
    pub(super) fn rest(&mut self) {
        self.led = [false; 2];
        self.ahead = [Some(0); MAKERS];
        self.out = None;
    }
}

/// One that pushes: who, what, and how far.
#[derive(Clone, Copy, Debug, Default)]
struct Wire {
    from: usize,
    to: u64,
    by: Ramp,
}

/// All that push in one note, and what they have come to so far.
struct Wires<'a> {
    all: &'a Quicks,
    /// The two knobs of the first LFO.
    knobs: [Wire; 2],
    to: u64,
    from: u32,
    made: [Block; MADE],
}

impl Wires<'_> {
    /// Those that go to `to`.
    #[inline]
    fn those(&self, to: u64) -> impl Iterator<Item = &Wire> {
        let all = self.all.wires[..self.all.used].iter().chain(&self.knobs);
        all.filter(move |w| w.to == to)
    }

    fn pushes(&self, from: usize) -> bool {
        self.from & 1 << from != 0
    }

    /// How far everything together pushes `to`, at each sample.
    #[inline]
    fn on(&self, to: Dest) -> Option<Block> {
        if self.to & bit(to) == 0 {
            return None;
        }
        let mut sum = [0.0; TICK];
        for w in self.those(bit(to)) {
            let made = &self.made[w.from];
            for k in 0..TICK {
                sum[k] += made[k] * w.by.at(k);
            }
        }
        Some(sum)
    }

    /// `ramp` and what pushes it, where some of that is only made as it goes
    /// round.
    fn reach(&self, to: Dest, who: u8, ramp: Ramp) -> Reach {
        let mut flat: Block = std::array::from_fn(|k| ramp.at(k));
        let mut round = [Ramp::default(); MAKERS];
        let mut rounds = false;
        if self.to & bit(to) != 0 {
            for w in self.those(bit(to)) {
                let maker = w.from.wrapping_sub(OSC);
                if maker < MAKERS && who & 1 << maker != 0 {
                    round[maker] = round[maker].plus(w.by);
                    rounds = true;
                } else {
                    let made = &self.made[w.from];
                    for k in 0..TICK {
                        flat[k] += made[k] * w.by.at(k);
                    }
                }
            }
        }
        Reach {
            flat,
            round: rounds.then_some(round),
        }
    }
}

/// Sixteen samples of an LFO that goes `step` turns in each and has gone round
/// `turns` times after them. Its edges are bent as an oscillator's are.
fn swings(shape: Round, turns: f64, step: f32) -> Block {
    let first = turns - f64::from(step) * TICK as f64;
    let (place, loud, later) = match shape {
        Round::Sine => (0.0, 1.0, 0.0),
        Round::Triangle => (1.0, 1.0 / TRIANGLE, 0.0),
        // An oscillator's saw jumps half way round.
        Round::Rise => (2.0, 1.0, 0.5),
        Round::Fall => (2.0, -1.0, 0.5),
        Round::Square => (3.0, 1.0, 0.0),
        Round::Chance => {
            return std::array::from_fn(|k| shape.after(first + f64::from(step) * k as f64))
        }
    };
    let at = first + later;
    let at = ((at - at.floor()) * f64::from(TURN)) as u64 as u32;
    let form = Form::new(place, place, Ramp::default(), 0, step);
    let step = (step.min(FASTEST) * TURN) as u32;
    form.wave(&Phases::steady(at, step)).map(|x| x * loud)
}

/// `ramp`, and what pushes it.
#[inline]
fn moved(ramp: Ramp, push: &Option<Block>) -> Block {
    match push {
        Some(push) => std::array::from_fn(|k| ramp.at(k) + push[k]),
        None => std::array::from_fn(|k| ramp.at(k)),
    }
}

#[inline]
fn share(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// How many times as fast something goes that is `semis` higher.
#[inline]
fn faster(semis: f32) -> f32 {
    exp2(semis * (1.0 / 12.0))
}

const WAVES: [Dest; 2] = [Dest::Wave, Dest::Wave2];
const WIDTHS: [Dest; 2] = [Dest::Width, Dest::Width2];
const PHASES: [Dest; 2] = [Dest::Phase, Dest::Phase2];
const LEVELS: [Dest; 2] = [Dest::Level, Dest::Level2];

/// What does not change within the sixteen.
struct Way<'a> {
    set: &'a Set,
    at: usize,
    was: Aim,
    now: Aim,
    /// Turns a sample of each maker.
    by: [f32; MAKERS],
    apart: [[f32; UNISON]; 2],
    cross: Ramp,
    /// See [`Voice::render`].
    room: f32,
    /// Where each copy of the first oscillator began.
    leads: [u32; UNISON],
}

/// Each oscillator by itself, left and right.
type Sums<const N: usize> = [[Block; N]; 2];

impl Way<'_> {
    fn ramp(&self, of: impl Fn(&Aim) -> f32) -> Ramp {
        Ramp::new(of(&self.was), of(&self.now), self.at)
    }

    /// Turns a sample of copy `c` of oscillator `n`.
    fn step(&self, n: usize, c: usize) -> f32 {
        (self.by[n] * self.apart[n][c]).min(FASTEST)
    }

    /// Those of the quickest.
    fn quickest(&self, n: usize) -> f32 {
        let steps = (0..self.set.copies[n]).map(|c| self.step(n, c));
        steps.fold(0.0, f32::max)
    }

    /// How loud each copy of oscillator `n` is for all of them to be as loud as
    /// one.
    fn each(&self, n: usize) -> f32 {
        1.0 / (self.set.copies[n] as f32).sqrt()
    }
}

impl Voice {
    /// The slots that push, and what the LFOs and the noise come to.
    fn wires<'a>(&mut self, set: &Set, hands: &'a Hands) -> Wires<'a> {
        let all = &hands.quicks;
        let mut wires = Wires {
            all,
            knobs: [Wire::default(); 2],
            to: all.to,
            from: all.from,
            made: [[0.0; TICK]; MADE],
        };
        let (was, now) = (&self.was, &self.now);
        let pitch = Ramp::new(was.vibrato, now.vibrato, 0);
        let cutoff = Ramp::new(was.sway, now.sway, 0);
        let both = [(Dest::Pitch, pitch), (Dest::Cutoff, cutoff)];
        for (wire, (to, by)) in wires.knobs.iter_mut().zip(both) {
            if !by.none() {
                let to = bit(to);
                *wire = Wire { from: 0, to, by };
                wires.to |= to;
                wires.from |= 1;
            }
        }
        for (n, l) in set.lfo.iter().enumerate() {
            if !wires.pushes(n) {
                continue;
            }
            let turns = if l.together {
                hands.turns[n]
            } else {
                self.turns[n]
            };
            wires.made[n] = swings(l.shape, turns, self.paces[n]);
            if self.since < l.fade {
                let loud = self.since / l.fade;
                wires.made[n].iter_mut().for_each(|x| *x *= loud);
            }
        }
        wires
    }

    /// [`Voice::render`], with what pushes. Where there is a graph, each of those
    /// that make a sound is left by itself in `apart`, and none of it goes on to
    /// the drive.
    pub(super) fn render_quick<const N: usize>(
        &mut self,
        set: &Set,
        hands: &Hands,
        at: usize,
        apart_to: Option<&mut Apart<'_>>,
    ) {
        let (was, now) = (self.was, self.now);
        self.sides = N;
        let mut wires = self.wires(set, hands);
        let pace = |a: f32, b: f32| {
            let tone = (a + b) * 0.5;
            (exp2((tone - 69.0) * (1.0 / 12.0)) * set.a4).clamp(1e-6, FASTEST)
        };
        let by = [
            pace(was.tone[0], now.tone[0]),
            pace(was.tone[1], now.tone[1]),
            pace(was.sub_tone, now.sub_tone),
        ];
        let way = Way {
            set,
            at,
            was,
            now,
            by,
            apart: [0, 1].map(|n| match now.detune[n] == set.detune[n] {
                true => set.apart[n],
                false => apart(set.copies[n], now.detune[n]),
            }),
            cross: Ramp::new(was.cross, now.cross, at),
            room: ((0.5 - by[0]) / by[1] - 1.0).max(0.0) * (1.0 / std::f32::consts::TAU),
            leads: self.phase[0],
        };
        let levels = [0, 1].map(|n| way.ramp(|a| a.level[n]));
        let ring = way.ramp(|a| a.ring);
        let moves = way.ramp(|a| a.filter_fm);
        let sub = way.ramp(|a| a.sub);
        let noise = way.ramp(|a| a.noise);
        let all = wires.to;
        let pushed = |to: Dest| all & bit(to) != 0;

        let rings = !ring.none() || pushed(Dest::Ring);
        let sweeps = !moves.none() || pushed(Dest::FilterFm);
        let crosses = !way.cross.none() || pushed(Dest::Cross);
        let heard = |n: usize| !levels[n].none() || pushed(LEVELS[n]) || rings;
        let under = !sub.none() || pushed(Dest::Sub);
        let wanted = [
            heard(0) || wires.pushes(OSC),
            heard(1) || wires.pushes(OSC + 1) || crosses || sweeps,
            under || wires.pushes(SUB),
        ];
        if sweeps {
            wires.from |= 1 << (OSC + 1);
        }
        let hisses = !noise.none() || pushed(Dest::Noise);
        if hisses || wires.pushes(NOISE) {
            wires.made[NOISE] = self.hiss(set);
        }

        // The second's copies are kept only for pushing the first about.
        let mut kept = crosses.then_some([[0.0; TICK]; UNISON]);
        let mut sums: Sums<N> = [[[0.0; TICK]; N]; 2];
        for stage in &hands.quicks.stages {
            if stage.round {
                self.go_round(&way, stage.who, &mut wires, &mut sums, &mut kept);
                continue;
            }
            for n in (0..MAKERS).filter(|n| stage.who & 1 << n != 0) {
                match (wanted[n], n) {
                    (true, 0 | 1) => self.oscillator(&way, n, &mut wires, &mut sums, &mut kept),
                    (true, _) => self.underneath(&way, &mut wires),
                    // The second begins again with the first, heard or not.
                    (false, 0) => self.pass(&way, &wires),
                    (false, _) => self.quick.forget(n),
                }
            }
        }

        let drive = moved(way.ramp(|a| a.drive), &wires.on(Dest::Drive)).map(share);
        if let Some(to) = apart_to {
            to.heard = 0;
            let mut keep = |of: u8, x: [Block; N]| {
                to.heard |= 1 << of;
                for (ch, mut x) in x.into_iter().enumerate() {
                    x[..at].fill(0.0);
                    if of != graph::NOISE {
                        lift(&mut x, &mut to.top[of as usize][ch]);
                    }
                    to.sound[of as usize][ch] = x;
                }
            };
            for n in 0..2 {
                if heard(n) && (!levels[n].none() || pushed(LEVELS[n])) {
                    let level = moved(levels[n], &wires.on(LEVELS[n])).map(share);
                    let one = |sum: &Block| std::array::from_fn(|k| sum[k] * level[k]);
                    keep([graph::OSC_1, graph::OSC_2][n], sums[n].each_ref().map(one));
                }
            }
            if under {
                let level = moved(sub, &wires.on(Dest::Sub)).map(share);
                let w = &wires.made[SUB];
                let one = std::array::from_fn(|k| as_loud(set) * w[k] * level[k]);
                keep(graph::SUB, [one; N]);
            }
            if rings {
                let ring = moved(ring, &wires.on(Dest::Ring)).map(share);
                let [a, b] = &sums;
                keep(
                    graph::RING,
                    std::array::from_fn(|ch| {
                        std::array::from_fn(|k| a[ch][k] * b[ch][k] * ring[k])
                    }),
                );
            }
            if hisses {
                let level = moved(noise, &wires.on(Dest::Noise)).map(share);
                let w = &wires.made[NOISE];
                keep(
                    graph::NOISE,
                    [std::array::from_fn(|k| w[k] * level[k]); N],
                );
            }
            to.drive = drive;
            for n in 0..graph::FX {
                to.push[n] = [wires.on(Dest::FX[n]), wires.on(Dest::MIX[n])];
            }
        } else {
            let mut x = [[0.0f32; TICK]; N];
            for n in 0..2 {
                if heard(n) {
                    let level = moved(levels[n], &wires.on(LEVELS[n])).map(share);
                    for (x, sum) in x.iter_mut().zip(&sums[n]) {
                        for k in 0..TICK {
                            x[k] += sum[k] * level[k];
                        }
                    }
                }
            }
            if rings {
                let ring = moved(ring, &wires.on(Dest::Ring)).map(share);
                for (ch, x) in x.iter_mut().enumerate() {
                    for k in 0..TICK {
                        x[k] += sums[0][ch][k] * sums[1][ch][k] * ring[k];
                    }
                }
            }
            if under {
                let level = moved(sub, &wires.on(Dest::Sub)).map(share);
                let w = &wires.made[SUB];
                for x in &mut x {
                    for k in 0..TICK {
                        x[k] += as_loud(set) * w[k] * level[k];
                    }
                }
            }
            for (x, top) in x.iter_mut().zip(&mut self.top) {
                x[..at].fill(0.0);
                lift(x, top);
            }
            if hisses {
                let level = moved(noise, &wires.on(Dest::Noise)).map(share);
                let w = &wires.made[NOISE];
                for x in &mut x {
                    for k in at..TICK {
                        x[k] += w[k] * level[k];
                    }
                }
            }
            for ((x, ch), out) in x.iter_mut().zip(&mut self.channel).zip(&mut self.out) {
                ch.drive(x, &drive);
                *out = *x;
            }
        }
        self.sweep(&way, &wires, sweeps.then_some(moves));
        if pushed(Dest::Detune) || pushed(Dest::Detune2) {
            for (mean, made) in self.quick.mean.iter_mut().zip(&wires.made) {
                *mean = made.iter().sum::<f32>() * (1.0 / TICK as f32);
            }
        }
    }

    /// What pushes the filters, and what comes after them.
    fn sweep(&mut self, way: &Way<'_>, wires: &Wires<'_>, moves: Option<Ramp>) {
        let mut octaves = wires.on(Dest::Cutoff);
        if let Some(moves) = moves {
            // Five octaves either way, and finer near nothing.
            let moves = moved(moves, &wires.on(Dest::FilterFm));
            let sum = octaves.get_or_insert([0.0; TICK]);
            for k in 0..TICK {
                let x = share(moves[k]);
                sum[k] += wires.made[OSC + 1][k] * 5.0 * x * x;
            }
        }
        self.pushing = octaves.is_some();
        if let Some(octaves) = octaves {
            self.push = octaves.map(exp2);
        }
        self.sharper = wires.on(Dest::Resonance);
        self.thinner = wires.on(Dest::LowCut).map(|by| {
            let (set, octaves) = (way.set, way.ramp(|a| a.thinner));
            let mut each = [[0.0; TICK]; 2];
            for k in 0..TICK {
                [each[0][k], each[1][k]] = set.under(octaves.at(k) + by[k]);
            }
            each
        });
        let (loud, side) = (wires.on(Dest::Volume), wires.on(Dest::Pan));
        self.quick.out = (loud.is_some() || side.is_some()).then(|| {
            let loud = loud.map_or([1.0; TICK], |x| x.map(|x| (1.0 + x).clamp(0.0, 2.0)));
            match side {
                None => [loud; 2],
                Some(by) => {
                    // What a side has got already is taken off.
                    let had = way.ramp(|a| a.pan);
                    [-1.0, 1.0].map(|side| {
                        std::array::from_fn(|k| {
                            let had = had.at(k);
                            let to = (had + by[k]).clamp(-1.0, 1.0);
                            loud[k] * ((1.0 + side * to) / (1.0 + side * had).max(1e-3)).sqrt()
                        })
                    })
                }
            }
        });
    }

    /// How many times as fast oscillator `n` goes at each sample, if it is not
    /// as fast as it is.
    fn faster(wires: &Wires<'_>, n: usize) -> Option<Block> {
        let mut semis = wires.on(Dest::Pitch);
        if let Some(own) = (n == 1).then(|| wires.on(Dest::Pitch2)).flatten() {
            let all = semis.get_or_insert([0.0; TICK]);
            for k in 0..TICK {
                all[k] += own[k];
            }
        }
        semis.map(|x| x.map(faster))
    }

    /// The first oscillator, going on without a sound.
    fn pass(&mut self, way: &Way<'_>, wires: &Wires<'_>) {
        let times = Self::faster(wires, 0);
        let sway = Sway::new(times.as_ref(), None, &mut None, way.at, way.quickest(0));
        for c in 0..way.set.copies[0] {
            let phase = &mut self.phase[0][c];
            *phase = Phases::swayed(*phase, way.step(0, c), &sway).1;
        }
        self.quick.forget(0);
    }

    /// All copies of oscillator `n`, one after another.
    fn oscillator<const N: usize>(
        &mut self,
        way: &Way<'_>,
        n: usize,
        wires: &mut Wires<'_>,
        sums: &mut Sums<N>,
        kept: &mut Option<[Block; UNISON]>,
    ) {
        let (set, at) = (way.set, way.at);
        let synced = n == 1 && set.sync;
        let pushes = [Dest::Pitch, WAVES[n], WIDTHS[n], PHASES[n]];
        let mut pushed = pushes.into_iter().fold(0, |all, to| all | bit(to));
        if n == 1 {
            pushed |= bit(Dest::Pitch2);
        }
        let ahead = way.ramp(|a| a.ahead[n]);
        let still = wires.to & pushed == 0 && ahead.none();
        if still && !synced && !(n == 0 && kept.is_some()) {
            return self.as_it_is(way, n, wires, sums, kept);
        }
        let times = Self::faster(wires, n);
        let (place, width) = (wires.on(WAVES[n]), wires.on(WIDTHS[n]));
        let (places, widths) = (way.ramp(|a| a.place[n]), way.ramp(|a| a.width[n]));
        // Two waves will do where it is only between two.
        let push = wires.on(PHASES[n]);
        let ahead = (push.is_some() || !ahead.none()).then(|| moved(ahead, &push));
        let steady = times.is_none() && ahead.is_none();
        let one = place.is_none() && width.is_none() && (steady || !synced);
        let form =
            one.then(|| Form::new(way.was.place[n], way.now.place[n], widths, at, way.by[n]));
        let forms = form.is_none().then(|| {
            let place = moved(places, &place).map(|x| x.clamp(0.0, 4.0));
            let width = moved(widths, &width).map(|x| x.clamp(0.05, 0.95));
            Forms::new(&place, &width, way.by[n], &mut self.quick.behind[n])
        });
        let cross = kept.as_ref().filter(|_| n == 0).map(|_| {
            let amount = moved(way.cross, &wires.on(Dest::Cross)).map(share);
            amount.map(|x| 0.8 * x * x)
        });
        // One that begins again with another is pushed where it is worked out.
        let first = ahead.as_ref().filter(|_| !synced);
        let was = &mut self.quick.ahead[n];
        if at > 0 {
            *was = None;
        }
        let sway = Sway::new(times.as_ref(), first, was, at, way.quickest(n));
        let lead = synced.then(|| {
            let times = Self::faster(wires, 0);
            let sway = Sway::new(times.as_ref(), None, &mut None, at, way.quickest(0));
            (sway, times)
        });

        let fresh = (!self.quick.led[n.min(1)] || at > 0).then_some(at);
        let mut all = [0.0; TICK];
        for c in 0..set.copies[n] {
            let (from, step) = (self.phase[n][c], way.step(n, c));
            let (phases, to) = match (&cross, kept.as_ref()) {
                (Some(cross), Some(kept)) => {
                    let by = &kept[c % set.copies[1]];
                    let push = std::array::from_fn(|k| by[k] * cross[k].min(way.room));
                    let was = &mut self.pushed[c];
                    Phases::swayed_and_pushed(from, step, &sway, &push, was, fresh)
                }
                _ => Phases::swayed(from, step, &sway),
            };
            let w = if let Some((lead, its)) = &lead {
                let c1 = c % set.copies[0];
                let leads = Phases::swayed(way.leads[c1], way.step(0, c1), lead).0;
                let ratio = way.by[1] / way.by[0] * (way.apart[1][c] / way.apart[0][c1]);
                match (&form, &forms) {
                    (Some(form), _) => form.synced(&leads, ratio),
                    (_, Some(forms)) => {
                        let mut each = [ratio; TICK];
                        if let Some(own) = &times {
                            each.iter_mut().zip(own).for_each(|(x, own)| *x *= own);
                        }
                        if let Some(its) = its {
                            each.iter_mut().zip(its).for_each(|(x, its)| *x /= its);
                        }
                        forms.synced(&leads, &each, &ahead.unwrap_or([0.0; TICK]))
                    }
                    _ => [0.0; TICK],
                }
            } else {
                match (&form, &forms) {
                    (Some(form), _) => form.wave(&phases),
                    (_, Some(forms)) => forms.wave(&phases),
                    _ => [0.0; TICK],
                }
            };
            self.phase[n][c] = to;
            self.add(way, (n, c), &w, (wires, &mut all), sums, kept);
        }
        self.quick.led[n] = n == 0 && cross.is_some();
        self.make(n, all, wires);
    }

    /// All copies of an oscillator that nothing pushes.
    fn as_it_is<const N: usize>(
        &mut self,
        way: &Way<'_>,
        n: usize,
        wires: &mut Wires<'_>,
        sums: &mut Sums<N>,
        kept: &mut Option<[Block; UNISON]>,
    ) {
        let (set, at) = (way.set, way.at);
        let width = way.ramp(|a| a.width[n]);
        let form = Form::new(way.was.place[n], way.now.place[n], width, at, way.by[n]);
        let mut all = [0.0; TICK];
        for c in 0..set.copies[n] {
            let step = (way.step(n, c) * TURN) as u32;
            let phase = &mut self.phase[n][c];
            let from = phase.wrapping_sub(step.wrapping_mul(at as u32));
            *phase = from.wrapping_add(step.wrapping_mul(TICK as u32));
            let w = form.wave(&Phases::steady(from, step));
            self.add(way, (n, c), &w, (wires, &mut all), sums, kept);
        }
        // Whoever pushes it next begins from where it is.
        self.quick.forget(n);
        self.make(n, all, wires);
    }

    /// Put copy `c` of oscillator `n` with the others.
    #[inline(always)]
    fn add<const N: usize>(
        &self,
        way: &Way<'_>,
        (n, c): (usize, usize),
        w: &Block,
        (wires, all): (&Wires<'_>, &mut Block),
        sums: &mut Sums<N>,
        kept: &mut Option<[Block; UNISON]>,
    ) {
        for (sum, side) in sums[n].iter_mut().zip(&way.set.sides[n]) {
            let by = side[c];
            for k in 0..TICK {
                sum[k] += by * w[k];
            }
        }
        if wires.pushes(OSC + n) {
            let each = way.each(n);
            for k in 0..TICK {
                all[k] += w[k] * each;
            }
        }
        if let Some(kept) = kept.as_mut().filter(|_| n == 1) {
            kept[c] = *w;
        }
    }

    fn make(&mut self, n: usize, w: Block, wires: &mut Wires<'_>) {
        self.quick.ends[n] = [w[TICK - 1], w[TICK - 2]];
        wires.made[OSC + n] = w;
    }

    /// The one underneath.
    fn underneath(&mut self, way: &Way<'_>, wires: &mut Wires<'_>) {
        let place = way.set.sub_place;
        let form = Form::new(place, place, Ramp::default(), 0, way.by[2]);
        let phases = match Self::faster(wires, 0) {
            Some(times) => {
                let sway = Sway::new(Some(&times), None, &mut None, way.at, way.by[2]);
                let (phases, to) = Phases::swayed(self.sub, way.by[2], &sway);
                self.sub = to;
                phases
            }
            None => {
                let step = (way.by[2] * TURN) as u32;
                let from = self.sub.wrapping_sub(step.wrapping_mul(way.at as u32));
                self.sub = from.wrapping_add(step.wrapping_mul(TICK as u32));
                Phases::steady(from, step)
            }
        };
        self.make(2, form.wave(&phases), wires);
    }

    /// Those of `who` that push each other or themselves, a sample at a time:
    /// see [`round`](super::round).
    fn go_round<const N: usize>(
        &mut self,
        way: &Way<'_>,
        who: u8,
        wires: &mut Wires<'_>,
        sums: &mut Sums<N>,
        kept: &mut Option<[Block; UNISON]>,
    ) {
        let set = way.set;
        let still = Ramp::default();
        let reach = |to: Dest, ramp: Ramp| wires.reach(to, who, ramp);
        // Nothing at all if nothing pushes it.
        let any = |to: Dest| (wires.to & bit(to) != 0).then(|| reach(to, still));
        let flat = |x: f32| Reach {
            flat: [x; TICK],
            round: None,
        };
        let maker = |n: usize| match n {
            2 => Maker {
                place: flat(set.sub_place),
                width: flat(0.5),
                semis: None,
                ahead: None,
                steps: [way.by[2] * TURN; UNISON],
                each: std::array::from_fn(|c| if c == 0 { 1.0 } else { 0.0 }),
                by: way.by[2],
                phase: [self.sub; UNISON],
                was: None,
                behind: 0.0,
                ends: self.quick.ends[2],
                made: [[0.0; UNISON]; TICK],
            },
            _ => Maker {
                place: reach(WAVES[n], way.ramp(|a| a.place[n])),
                width: reach(WIDTHS[n], way.ramp(|a| a.width[n])),
                semis: (n == 1).then(|| any(Dest::Pitch2)).flatten(),
                ahead: Some(reach(PHASES[n], way.ramp(|a| a.ahead[n]))),
                steps: std::array::from_fn(|c| way.step(n, c) * TURN),
                each: std::array::from_fn(|c| if c < set.copies[n] { way.each(n) } else { 0.0 }),
                by: way.by[n],
                phase: self.phase[n],
                was: self.quick.led[n].then_some(match n {
                    0 => self.pushed,
                    _ => self.quick.pushed,
                }),
                behind: self.quick.behind[n],
                ends: self.quick.ends[n],
                made: [[0.0; UNISON]; TICK],
            },
        };
        let whose = |of: usize| std::array::from_fn(|c| c % set.copies[of]);
        let mut round = GoesRound {
            from: way.at,
            semis: any(Dest::Pitch),
            cross: kept.as_ref().filter(|_| who & 1 != 0).map(|kept| Cross {
                amount: reach(Dest::Cross, way.cross),
                room: way.room,
                whose: whose(1),
                made: std::array::from_fn(|k| std::array::from_fn(|c| kept[c][k])),
            }),
            lead: (set.sync && who & 2 != 0).then(|| {
                let whose: [usize; UNISON] = whose(0);
                Lead {
                    at: whose.map(|c| way.leads[c]),
                    steps: whose.map(|c| way.step(0, c) * TURN),
                }
            }),
            all: std::array::from_fn(|n| (who & 1 << n != 0).then(|| maker(n))),
        };
        round.go(set.path, set.copies == [1, 1]);

        for (n, maker) in round.all.iter().enumerate() {
            let Some(m) = maker else { continue };
            self.quick.ends[n] = m.ends;
            let mut all = [0.0; TICK];
            for (c, each) in m.each.iter().enumerate().filter(|(_, each)| **each > 0.0) {
                let w = std::array::from_fn(|k| m.made[k][c]);
                for (all, w) in all.iter_mut().zip(&w) {
                    *all += each * w;
                }
                if n < 2 {
                    for (sum, side) in sums[n].iter_mut().zip(&set.sides[n]) {
                        let by = side[c];
                        for k in 0..TICK {
                            sum[k] += by * w[k];
                        }
                    }
                }
                if let Some(kept) = kept.as_mut().filter(|_| n == 1) {
                    kept[c] = w;
                }
            }
            wires.made[OSC + n] = all;
            if n == 2 {
                self.sub = m.phase[0];
                continue;
            }
            self.phase[n] = m.phase;
            self.quick.behind[n] = m.behind;
            // What begins again with another was not pushed itself.
            self.quick.led[n] = m.was.is_some();
            let was = m.was.unwrap_or_default();
            match n {
                0 => self.pushed = was,
                _ => self.quick.pushed = was,
            }
        }
    }
}
