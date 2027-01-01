//! **One note**: what it is on its way to be, worked out once a tick.
//!
//! A tick is sixteen samples, a third of a millisecond. At the start of each a
//! note works out where everything in it is to be at the end ([`Voice::aim`]:
//! envelopes, LFOs, whatever the slots move, eight pitches, eight levels), and
//! [`super::kernel`] goes there in straight lines. A note begins on its own
//! sample, so its first tick is a short one. What changes one that is sounding
//! already waits for the next.

use super::graph::{self, Plan as Around};
use super::kernel::{Common, Note, State};
use super::params::{index, LFOS, MACROS, OPS, SLOTS, UNISON};
use super::plan::{each, Plan};
use super::quick::{Plugged, Push, Turning, FILTER};
use super::{dest, source, DESTS, SOURCES};
use crate::effects::lfo::Shape as Round;
use crate::parts::env::{Envelopes, Shapes};
use crate::parts::routes::Routes;
use crate::parts::wide::{exp2, Eight};
use crate::synth::fast::{self, chance, sin_pi};
use crate::synth::filter::{Channel, Kind, Tuned};

/// One of the LFOs, as it is set.
#[derive(Clone, Copy, Debug)]
pub struct Lfo {
    pub shape: Round,
    /// Turns a second, unless it is tuned to the note: then so many semitones over it.
    pub rate: f32,
    pub tuned: Option<f32>,
    /// Whether what it moves follows every sample of it.
    pub quick: bool,
    pub fade: f32,
    pub together: bool,
    pub used: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Filter {
    pub kind: Kind,
    /// In Hz.
    pub cutoff: f32,
    /// Where its knob is, 0 to 1.
    pub q: f32,
    pub drive: f32,
    pub key_track: f32,
    /// In octaves.
    pub env: f32,
}

/// Everything the knobs say, as the notes want it. Worked out again only after
/// one has moved.
#[derive(Clone, Copy)]
pub struct Set {
    /// Samples a second, as many times over as it works at.
    pub rate: f32,
    /// How much of a turn the A over middle C is in one of those.
    pub a4: f32,
    /// Goes up whenever this is worked out again.
    pub version: u32,
    pub plan: Plan,
    pub common: Common,
    /// Semitones from the note, or as a note number for those that stay where
    /// they are.
    pub tune: [f32; OPS],
    pub follows: [f32; OPS],
    pub level: [f32; OPS],
    pub output: [f32; OPS],
    pub pan: [f32; OPS],
    pub phase: [f32; OPS],
    /// Which begin anywhere.
    pub free: u8,
    pub velocity: [f32; OPS],
    pub below: [f32; OPS],
    pub above: [f32; OPS],
    pub key_time: [f32; OPS],
    pub centre: f32,
    pub place: [f32; OPS],
    pub place_env: [f32; OPS],
    pub place_lfo: [f32; OPS],
    pub shapes: Shapes,
    /// The filter's envelope and the free one.
    pub others: Shapes,
    pub others_used: bool,
    /// The matrix as the knobs have it, and that in turns with the depth in it.
    pub amounts: [f32; OPS * OPS],
    pub depth: f32,
    pub cells: [f32; OPS * OPS],
    /// Whether a slot moves the matrix, the times or anything about how loud an
    /// operator is.
    pub moves_cells: bool,
    pub moves_times: bool,
    pub filter: Option<Filter>,
    pub lfo: [Lfo; LFOS],
    /// How far the first LFO moves the pitch, by itself and with the wheel up.
    pub vibrato: [f32; 2],
    /// The slots that are worked out once a tick, and those that are not, with the
    /// two knobs that are the first LFO's.
    pub routes: Routes<SLOTS>,
    pub plugged: Plugged,
    /// The LFOs that push something; whether the filter does; and which of the
    /// operators and it are wanted as they are on average.
    pub waves: u8,
    pub behind: bool,
    pub means: u16,
    pub macros: [f32; MACROS],
    pub copies: usize,
    pub apart: [f32; UNISON],
    pub loud: [[f32; UNISON]; 2],
    pub glide: f32,
    /// The graph inside a note; the knobs of its effects, and how loud its wires are.
    pub graph: Around,
    pub fx: [[f32; 4]; graph::FX],
    pub levels: [f32; graph::WIRES],
}

/// What all the notes share at this moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hands {
    /// Semitones.
    pub bend: f32,
    pub wheel: f32,
    pub pressure: f32,
    /// How far round each LFO is, where all the notes have one, at the end of
    /// this tick, and where they were at its beginning.
    pub turns: [f64; LFOS],
    pub turned: [f64; LFOS],
    /// How long the tick is.
    pub seconds: f32,
}

/// How far a note is from being over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Life {
    #[default]
    Over,
    Sounding,
    /// Its operators are done and its filter rings, or its graph.
    Ringing,
    /// Its place was needed for another.
    Cut,
}

/// How long one that is cut off takes to go.
const CUT: f32 = 0.004;
/// How long a filter may ring by itself, and how long it takes to be stopped.
const RING: f32 = 1.0;
const STOP: f32 = 0.05;
/// And how long its graph may: longer than the slowest resonator takes to be a
/// thousandth of what it was.
const LONG: f32 = 20.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Voice {
    pub life: Life,
    pub pitch: u8,
    pub velocity: f32,
    pub age: u64,
    /// Whether the key is down, and not only the pedal.
    pub held: bool,
    /// Whether it has been let go of.
    pub let_go: bool,
    /// This note's own bend: where it is heading, and where it is.
    pub tune: f32,
    tune_now: f32,
    /// And its own modulation, 0 to 1.
    pub modulation: f32,
    /// How hard its own key is pressed, `[0, 1]`: the most of this and of the
    /// whole keyboard's counts.
    pub pressure: f32,
    /// The pitch it has got to, and how long it still takes to the key's.
    pub tone: f32,
    sliding: f32,

    pub env: Envelopes,
    pub others: Envelopes,
    /// How far round its own LFOs are, and where they were last.
    turns: [f64; LFOS],
    pub lfo: [f32; LFOS],
    since: f32,
    seed: u32,
    /// Which [`Set`] what follows is from.
    version: u32,
    /// What velocity and key make of each level, and of each speed.
    gain: [f32; OPS],
    hurry: [f32; OPS],
    /// What the slots came to at the last look.
    by: By,
    by_slots: bool,
    /// Where each phase is moved to from where it would be.
    moved: [f32; OPS],
    /// How much of it is left once it is on its way out, and how long its
    /// filter has rung by itself.
    left: f32,
    /// The same at both ends of a tick.
    pub(super) fading: [f32; 2],
    /// How much of a turn the note goes round in a sample.
    pub(super) pace: f32,
    rung: f32,

    pub(super) channel: [Channel; 2],
    pub(super) tuned: [Tuned; 2],
    pub drive: [f32; 2],
    /// Where the resonance is on its knob.
    sharp: f32,
    /// In Hz, and its Q, for whoever draws it.
    pub cutoff: f32,
    pub q: f32,
}

/// Room for what the slots come to.
#[derive(Clone, Copy, Debug)]
struct By([f32; DESTS]);

impl Default for By {
    fn default() -> Self {
        Self([0.0; DESTS])
    }
}

impl By {
    /// Eight in a row: the same thing for each operator.
    #[inline(always)]
    fn ops<E: Eight>(&self, first: usize) -> E {
        E::of(self.0[first..first + OPS].try_into().expect("eight"))
    }
}

impl Voice {
    pub fn sounding(&self) -> bool {
        matches!(self.life, Life::Sounding)
    }

    /// The key is up, and the pedal.
    pub fn release(&mut self, set: &Set) {
        self.let_go = true;
        self.env.release(&set.shapes);
        self.others.release(&set.others);
    }

    /// Another needs its place: be gone in a moment.
    pub fn cut(&mut self) {
        self.life = Life::Cut;
        self.held = false;
    }

    /// Begin a note at sample `at` of a tick of `n`. `from` is the pitch it
    /// slides from, and `seed` a number no other note has.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn start<E: Eight>(
        &mut self,
        (note, state): (&mut Note, &mut [State; UNISON]),
        (set, hands): (&Set, &Hands),
        (pitch, velocity): (u8, f32),
        from: Option<f32>,
        seed: u32,
        at: usize,
        n: usize,
    ) {
        *self = Self {
            life: Life::Sounding,
            pitch,
            velocity: velocity.clamp(0.0, 1.0),
            held: true,
            age: self.age,
            tone: from.unwrap_or(pitch.into()),
            sliding: if from.is_some() { set.glide } else { 0.0 },
            seed,
            version: set.version.wrapping_sub(1),
            moved: set.phase,
            left: 1.0,
            fading: [1.0; 2],
            ..Self::default()
        };
        self.others.speed = [1.0; 8];
        for (turns, l) in self.turns.iter_mut().zip(&set.lfo) {
            // Chance is somewhere else for every note.
            if l.shape == Round::Chance {
                *turns = f64::from(seed % 100_000) * 37.0;
            }
        }
        self.scale(set);
        self.env.strike(&set.shapes);
        self.others.strike(&set.others);
        *note = Note {
            start: at,
            ..Note::default()
        };
        // Where everything is at its first sample, and then at its last.
        self.aim::<E>(note, set, hands, 1.0 / set.rate, 1);
        for span in [&mut note.level, &mut note.place] {
            span.stand(span.to);
        }
        note.sides.iter_mut().for_each(|s| s.stand(s.to));
        note.cells.stand(note.cells.to);
        note.quick.stand();
        self.drive[0] = self.drive[1];
        self.tuned[0] = self.tuned[1];
        let begins = self.moved;
        self.aim::<E>(note, set, hands, (n - at) as f32 / set.rate, n - at);

        // Copies are the same sound begun at different times, and not eight
        // operators each begun anywhere: what an operator does to another
        // depends on where they are to one another.
        let note_step = fast::exp2((self.tone - 69.0) * (1.0 / 12.0)) * set.a4;
        for (c, state) in state.iter_mut().enumerate().take(set.copies) {
            *state = State::default();
            let late = match set.copies {
                1 => 0.0,
                _ => own_chance(seed, 64 + c as u32),
            };
            for op in 0..OPS {
                let mut at = begins[op] + late * note.step[op] / note_step;
                if set.free >> op & 1 == 1 {
                    at += own_chance(seed, op as u32);
                }
                state.phase[op] = ((at - at.floor()) * 4_294_967_296.0) as u32;
            }
        }
        // How fast each may be pushed round, before anybody has looked.
        for op in each(set.plan.used) {
            let by = (0..OPS).map(|from| {
                let turns = note.cells.to[op * OPS + from].abs();
                std::f32::consts::TAU * turns * note.level.to[from] * note.step[from]
            });
            let mut fastest = note.step[op] + by.sum::<f32>();
            for wire in set.common.wires.to(op) {
                let far = note.quick.of(wire.id)[1].abs();
                let own = match usize::from(wire.from) {
                    by if by < OPS => note.step[by] * note.level.to[by],
                    // Whatever else it is, it is hardly as quick as this.
                    _ => note.step[op],
                };
                fastest += match wire.what {
                    Push::Turns => std::f32::consts::TAU * far * own,
                    Push::Pitch => note.step[op] * (fast::exp2(far) - 1.0),
                    _ => 0.0,
                };
            }
            note.fastest[op] = fastest.min(0.5);
        }
    }

    /// What it is bent by is where it is, for a note that goes on from it: one
    /// that was bent up to the next has got there.
    pub fn settle(&mut self) {
        self.tone += std::mem::take(&mut self.tune_now);
    }

    /// Go to another key without beginning again, or beginning only the
    /// envelopes; at once, or sliding there.
    pub fn go_to(&mut self, set: &Set, to: u8, velocity: f32, strike: bool, slide: bool) {
        self.pitch = to;
        self.sliding = if slide { set.glide } else { 0.0 };
        (self.held, self.let_go) = (true, false);
        (self.tune, self.modulation, self.pressure) = (0.0, 0.0, 0.0);
        if strike {
            self.velocity = velocity.clamp(0.0, 1.0);
            self.scale(set);
            self.env.strike(&set.shapes);
            self.others.strike(&set.others);
            (self.turns, self.since) = ([0.0; LFOS], 0.0);
            (self.life, self.left, self.rung) = (Life::Sounding, 1.0, 0.0);
            self.fading = [1.0; 2];
        } else {
            self.scale(set);
        }
    }

    /// What velocity and key make of the operators.
    fn scale(&mut self, set: &Set) {
        self.version = set.version;
        let octaves = (f32::from(self.pitch) - set.centre) * (1.0 / 12.0);
        for op in 0..OPS {
            let v = set.velocity[op];
            // Forty decibels from the softest to the hardest, one way or the
            // other.
            let soft = match v < 0.0 {
                true => v * self.velocity,
                false => v * (self.velocity - 1.0),
            };
            let key = match octaves < 0.0 {
                true => -octaves * set.below[op],
                false => octaves * set.above[op],
            };
            self.gain[op] = fast::exp2((40.0 * soft + key) * (1.0 / 6.020_6));
            self.hurry[op] = fast::exp2(octaves * set.key_time[op]);
        }
        self.env.speed = self.hurry;
    }

    /// Where an LFO is, −1 to 1.
    fn lfo_at(&self, n: usize, set: &Set, hands: &Hands) -> f32 {
        let l = &set.lfo[n];
        if !l.used {
            return 0.0;
        }
        let turns = match l.together {
            true => hands.turns[n],
            false => self.turns[n],
        };
        let x = match l.shape {
            Round::Sine => -sin_pi(2.0 * (turns - turns.floor()) as f32 - 1.0),
            shape => shape.after(turns),
        };
        match self.since < l.fade {
            true => x * self.since / l.fade,
            false => x,
        }
    }

    /// Say in `note` where those LFOs are at both ends of this tick that go at the
    /// speed of sound: they were at `was`.
    fn wind(&self, note: &mut Note, set: &Set, hands: &Hands, was: [f64; LFOS], seconds: f32) {
        for k in (0..LFOS).filter(|k| set.waves >> k & 1 == 1) {
            let l = &set.lfo[k];
            let turns = match l.together {
                // As much of the tick as there is of the note.
                true => {
                    let (from, to) = (hands.turned[k], hands.turns[k]);
                    [to - (to - from) * f64::from(seconds / hands.seconds), to]
                }
                false => [was[k], self.turns[k]],
            };
            let loud = match self.since < l.fade {
                true => self.since / l.fade,
                false => 1.0,
            };
            let turning = &mut note.quick.turning[k];
            *turning = Turning {
                turns,
                loud: [turning.loud[1], loud],
            };
        }
    }

    /// Go on for `seconds`, which is `n` samples, and say in `note` where
    /// everything is then.
    #[inline(always)]
    pub fn aim<E: Eight>(
        &mut self,
        note: &mut Note,
        set: &Set,
        hands: &Hands,
        seconds: f32,
        n: usize,
    ) {
        if self.version != set.version {
            self.scale(set);
            self.env.reshape(&set.shapes);
            self.others.reshape(&set.others);
        }
        if set.moves_times {
            let all = self.by.0[dest::TIMES];
            let time = self.by.ops::<E>(dest::op(dest::TIME, 0)) + E::all(all);
            (exp2(E::all(0.0) - time) * E::of(&self.hurry)).put(&mut self.env.speed);
        }
        self.env.after::<E>(seconds, &set.shapes);
        if set.others_used {
            self.others.after::<E>(seconds, &set.others);
        }
        self.since += seconds;
        let was = self.turns;
        for (k, l) in set.lfo.iter().enumerate() {
            if l.used && !l.together {
                let quicker = match self.by.0[dest::LFO_RATE + k] {
                    0.0 => 1.0,
                    by => fast::exp2(by),
                };
                let rate = match l.tuned {
                    None => l.rate,
                    // As an operator has it, or the two would drift apart.
                    Some(over) => {
                        let tone = self.tone + self.tune_now + hands.bend + over;
                        exp2::<f32>((tone - 69.0) * (1.0 / 12.0)) * 440.0
                    }
                };
                self.turns[k] += f64::from(rate * quicker * seconds);
            }
            self.lfo[k] = self.lfo_at(k, set, hands);
        }
        if set.waves != 0 {
            self.wind(note, set, hands, was, seconds);
        }
        // A few milliseconds to get to a new bend.
        self.tune_now += (self.tune - self.tune_now) * (seconds * 250.0).min(1.0);
        let key = f32::from(self.pitch);
        match self.sliding > seconds {
            true => {
                self.tone += (key - self.tone) * seconds / self.sliding;
                self.sliding -= seconds;
            }
            false => (self.tone, self.sliding) = (key, 0.0),
        }
        let wheel = (hands.wheel + self.modulation).min(1.0);
        // Without any, all of `by` is nothing.
        let (slots, led) = (!set.routes.each().is_empty(), set.plugged.used != 0);
        if self.by_slots && !slots {
            self.by = By::default();
        }
        if slots || led {
            let from = self.sources(note, set, hands, wheel);
            if slots {
                self.by = By::default();
                set.routes.add(&from, &mut self.by.0);
            }
            if led {
                let deep = self.vibrato(set, wheel) * (1.0 / 12.0);
                note.quick.go(&set.plugged, &from, deep);
            }
        }
        self.by_slots = slots;

        self.go_out(seconds, if set.graph.used { LONG } else { RING });
        self.fading = [self.fading[1], self.left];
        let (nothing, one) = (E::all(0.0), E::all(1.0));

        // The pitches.
        let vibrato = self.vibrato(set, wheel);
        let first = match set.lfo[0].quick {
            // It is a wire then.
            true => 0.0,
            false => self.lfo[0],
        };
        let tone = self.tone + self.tune_now + hands.bend + vibrato * first;
        let tone = tone + self.by.0[dest::PITCH];
        self.pace = exp2::<f32>((tone - 69.0) * (1.0 / 12.0)) * set.a4;
        let semis = E::of(&set.tune)
            + E::of(&set.follows) * E::all(tone)
            + self.by.ops::<E>(dest::op(dest::OP_PITCH, 0));
        let step = exp2((semis - E::all(69.0)) * E::all(1.0 / 12.0)) * E::all(set.a4);
        let step = step.least(E::all(0.5));
        step.put(&mut note.step);
        // Those too high to be a wave at all are let out of it.
        let there = part((E::all(0.48) - step) * E::all(25.0));

        let phase = E::of(&set.phase) + self.by.ops::<E>(dest::op(dest::OP_PHASE, 0));
        ((phase - E::of(&self.moved)) * E::all(1.0 / n as f32)).put(&mut note.shift);
        phase.put(&mut self.moved);

        let env = E::of(&self.env.level);
        let level = part(E::of(&set.level) + self.by.ops::<E>(dest::op(dest::LEVEL, 0)));
        if led {
            note.quick.level.go(level.each());
            note.quick.full.go((env * there).each());
            note.quick.gain = self.gain;
        }
        let level = (level * level * E::of(&self.gain)).least(one) * env * there;
        note.level.go(level.each());

        let lfo = E::of(&set.place_lfo) * E::all(first);
        let place = E::of(&set.place)
            + self.by.ops::<E>(dest::op(dest::PLACE, 0))
            + E::of(&set.place_env) * env
            + lfo;
        note.place.go(part(place).each());

        // How much is heard of each, and on which side.
        let output = part(E::of(&set.output) + self.by.ops::<E>(dest::op(dest::OUTPUT, 0)));
        let mut all = self.left;
        if self.by.0[dest::VOLUME] != 0.0 {
            // As far as the volume's knob would take it: sixty decibels.
            all *= fast::exp2(self.by.0[dest::VOLUME] * 9.966).min(8.0);
        }
        let all = E::all(all) * E::of(&set.common.sent);
        let knob = output;
        let output = output * output * all;
        let mut sides = [all; 2];
        match set.common.wide {
            false => {
                note.sides[0].go(output.each());
                note.sides[1] = note.sides[0];
            }
            true => {
                let by = self.by.ops::<E>(dest::op(dest::OP_PAN, 0)) + E::all(self.by.0[dest::PAN]);
                let pan = (E::of(&set.pan) + by + by).within(-1.0, 1.0);
                let left = (one - pan).most(nothing).sqrt();
                let right = (one + pan).most(nothing).sqrt();
                note.sides[0].go((output * left).each());
                note.sides[1].go((output * right).each());
                sides = [all * left, all * right];
            }
        }
        if set.common.louder {
            note.quick.output.go(knob.each());
            for (to, side) in note.quick.sides.iter_mut().zip(sides) {
                to.go(side.each());
            }
        }

        if set.moves_cells {
            let mut depth = (set.depth + 2.0 * self.by.0[dest::DEPTH]).clamp(0.0, 2.0);
            if led {
                // So that there is something for a push to be times.
                depth = depth.max(1e-3);
                note.quick.depth = [note.quick.depth[1], depth];
            }
            let mut cells = [0.0; OPS * OPS];
            for op in each(set.plan.used) {
                for from in
                    each((set.plan.before[op] | set.plan.around[op]) & set.common.matrix[op])
                {
                    let k = op * OPS + from;
                    let amount = set.amounts[k] + 2.0 * self.by.0[dest::CELLS + k];
                    cells[k] = depth * index(amount.clamp(-1.0, 1.0)) * set.common.sent[from];
                }
                for wire in set.common.wires.to(op) {
                    if let Push::Cell(from) = wire.what {
                        let k = op * OPS + usize::from(from);
                        let amount = set.amounts[k] + 2.0 * self.by.0[dest::CELLS + k];
                        let id = usize::from(wire.id);
                        let [before, now] = &mut note.quick.cells;
                        before[id] = now[id];
                        now[id] = amount.clamp(-1.0, 1.0);
                    }
                }
            }
            note.cells.go(cells);
        } else if note.cells.to != set.cells {
            note.cells.go(set.cells);
        } else if note.cells.from != set.cells {
            note.cells.from = set.cells;
        }
        (E::of(&note.fastest) * E::all(FORGET)).put(&mut note.fastest);
        (note.apart, note.loud) = (set.apart, set.loud);
        if self.by.0[dest::DETUNE] != 0.0 {
            let by = 100.0 * self.by.0[dest::DETUNE];
            let more = super::read::apart(set.copies, by);
            (E::of(&note.apart) * E::of(&more)).put(&mut note.apart);
        }
        if let Some(filter) = &set.filter {
            let was = (self.cutoff, self.sharp);
            self.aim_filter(filter, set, tone);
            if !set.common.wires.to(super::quick::to::FILTER).is_empty() {
                // The one before is as far down as it goes if there was no filter.
                let octaves = |hz: f32| (hz.max(20.0) / set.rate).log2();
                note.quick.cutoff = [octaves(was.0), octaves(self.cutoff)];
                note.quick.resonance = [was.1, self.sharp];
            }
        }
    }

    /// How far the first knob and the mix of each effect in its graph are moved.
    pub(super) fn for_graph(&self) -> [[f32; 2]; graph::FX] {
        std::array::from_fn(|n| [dest::FX, dest::FX_MIX].map(|first| self.by.0[first + n]))
    }

    /// How far the first LFO moves the pitch, in semitones.
    fn vibrato(&self, set: &Set, wheel: f32) -> f32 {
        set.vibrato[0] + set.vibrato[1] * wheel + 2.0 * self.by.0[dest::VIBRATO]
    }

    /// Where everything is that can move something; what goes at the speed of sound
    /// where it was on average.
    fn sources(&self, note: &Note, set: &Set, hands: &Hands, wheel: f32) -> [f32; SOURCES] {
        let mut from = [0.0; SOURCES];
        from[source::LFO..][..LFOS].copy_from_slice(&self.lfo);
        from[source::FILTER_ENV] = self.others.level[0];
        from[source::FREE_ENV] = self.others.level[1];
        from[source::OP_ENV..][..OPS].copy_from_slice(&self.env.level);
        from[source::VELOCITY] = self.velocity;
        from[source::KEY] = (f32::from(self.pitch) - 60.0) * (1.0 / 60.0);
        from[source::WHEEL] = wheel;
        from[source::PRESSURE] = hands.pressure.max(self.pressure);
        from[source::NOTE_BEND] = (self.tune_now * (1.0 / 12.0)).clamp(-1.0, 1.0);
        from[source::CHANCE] = chance(self.seed ^ 0x00ff_11aa);
        from[source::MACROS..][..MACROS].copy_from_slice(&set.macros);
        from[source::OP..][..OPS].copy_from_slice(&note.quick.means[..OPS]);
        from[source::FILTER] = note.quick.means[FILTER];
        from
    }

    /// Whatever is on its way out goes on going.
    fn go_out(&mut self, seconds: f32, longest: f32) {
        match self.life {
            Life::Cut => self.left -= seconds / CUT,
            Life::Ringing => {
                self.rung += seconds;
                if self.rung > longest {
                    self.left -= seconds / STOP;
                }
            }
            _ => return,
        }
        self.left = self.left.max(0.0);
    }

    fn aim_filter(&mut self, filter: &Filter, set: &Set, tone: f32) {
        let by = |d: usize| self.by.0[d];
        let env = (filter.env + 16.0 * by(dest::FILTER_ENV)) * self.others.level[0];
        let octaves = filter.key_track * (tone - 60.0) * (1.0 / 12.0) + env + by(dest::CUTOFF);
        let hz = filter.cutoff * fast::exp2(octaves.clamp(-12.0, 12.0));
        self.cutoff = hz.clamp(20.0, 0.45 * set.rate).min(24_000.0);
        self.sharp = (filter.q + by(dest::RESONANCE)).clamp(0.0, 1.0);
        self.q = 0.5 * fast::exp2(self.sharp * 36f32.log2());
        self.tuned[0] = self.tuned[1];
        self.tuned[1] = Tuned::new(filter.kind, self.cutoff, self.q, set.rate);
        self.drive[0] = self.drive[1];
        self.drive[1] = (filter.drive + by(dest::DRIVE)).clamp(0.0, 1.0);
    }

    /// Whether there is anything left to hear, now that `loudest` is the most
    /// that came out of it.
    pub fn look(&mut self, set: &Set, loudest: impl Fn() -> f32) {
        match self.life {
            Life::Over => {}
            Life::Cut if self.left <= 0.0 => self.life = Life::Over,
            Life::Cut => {}
            Life::Sounding => {
                if each(set.common.heard).all(|op| self.env.done(op)) {
                    self.held = false;
                    self.life = match set.filter {
                        Some(_) => Life::Ringing,
                        None if set.graph.used && set.graph.rings() => Life::Ringing,
                        None => Life::Over,
                    };
                }
            }
            Life::Ringing => {
                if self.left <= 0.0 || loudest() < 2e-5 {
                    self.life = Life::Over;
                }
            }
        }
    }
}

/// Something that is a part of a whole. (Written down here and not as a closure:
/// a closure is a function without the instructions the rest is worked out
/// with, and going in and out of one costs more than all it does.)
#[inline(always)]
fn part<E: Eight>(x: E) -> E {
    x.within(0.0, 1.0)
}

/// How quickly the fastest an operator has gone is forgotten, for each tick:
/// half of it in a sixtieth of a second.
const FORGET: f32 = 0.985;

/// A chance number for a note, 0 to 1, a different one for each `which`.
fn own_chance(seed: u32, which: u32) -> f32 {
    0.5 + 0.5 * chance(seed.wrapping_mul(97).wrapping_add(which))
}
