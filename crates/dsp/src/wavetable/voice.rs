//! **One note**: where everything in it is on its way to, worked out once a
//! tick.
//!
//! A tick is sixteen samples, a third of a millisecond. At the start of each a
//! note works out where everything is to be at its end ([`Voice::aim`]:
//! envelopes, LFOs, whatever the slots move, pitches, levels, filters), and
//! [`super::kernel`] and [`super::filters`] go there in straight lines. A note
//! begins on its own sample, so its first tick is a short one.
//!
//! A note is over when its first envelope is: that is the last thing it goes
//! through, filters and all.

use super::copies;
use super::filters::{Ask, Channel, Kind};
use super::graph::{self, Plan};
use super::kernel::{Common, Notes, Part, Strands, MAKERS, NOISE, SUB};
use super::lfo::{Curve, Wave};
use super::params::{Module, COPIES, ENVS, FILTERS, LFOS, MACROS, OSCS, PUSHED, PUSHERS, SLOTS, X};
use super::quick::{Plugged, Push, Turning, LFO};
use super::{dest, rack, source, DESTS, SOURCES};
use crate::analog::filters::Paper;
use crate::parts::env::{Envelopes, Shapes};
use crate::parts::routes::Routes;
use crate::parts::wide::Eight;
use crate::synth::fast::{self, chance, sin_pi};

/// One of the LFOs, as it is set.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lfo {
    pub wave: Wave,
    /// Turns a second; or times the note's own, if it is in tune with that.
    pub rate: f32,
    pub tuned: bool,
    /// Whether it goes so fast that what it moves has to follow every sample.
    pub quick: bool,
    pub runs: Runs,
    pub phase: f32,
    /// In seconds.
    pub smooth: f32,
    pub delay: f32,
    pub fade: f32,
    /// Whether it only goes up from nothing.
    pub up: bool,
    pub used: bool,
}

/// Whose an LFO is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Runs {
    /// Begun by each note.
    #[default]
    Each,
    /// One for all of them, in time with the song if it is told to be.
    Together,
    /// Begun by each note, and over after one turn.
    Once,
}

/// One of the two filters.
#[derive(Clone, Copy, Debug)]
pub struct Filter {
    pub kind: Kind,
    pub paper: Option<Paper>,
    /// Turns a sample, in octaves over one.
    pub pitch: f32,
    pub resonance: f32,
    pub drive: f32,
    pub character: f32,
    pub mix: f32,
    pub key_track: f32,
    /// How far apart the sides are, in octaves.
    pub spread: f32,
    /// In octaves of level.
    pub level: f32,
}

/// The oscillator underneath, or the noise.
#[derive(Clone, Copy, Debug, Default)]
pub struct Under {
    pub level: f32,
    pub pan: f32,
    pub to: f32,
    pub past: f32,
    /// Semitones from the note.
    pub tune: f32,
    pub colour: f32,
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
    pub common: Common,
    pub tables: [usize; OSCS],
    /// Which have a warp of the spectrum, and so frames made for them.
    pub makes: [bool; OSCS],

    /// Semitones from the note.
    pub tune: [f32; OSCS],
    pub follows: [bool; OSCS],
    /// How loud its knob says, before [`super::params::strength`], and its
    /// switch.
    pub level: [f32; OSCS],
    pub switch: [f32; OSCS],
    pub pan: [f32; OSCS],
    pub phase: [f32; OSCS],
    pub chance: [f32; OSCS],
    pub to: [f32; OSCS],
    pub past: [f32; OSCS],
    pub fan: [f32; OSCS],
    pub own: [[f32; X]; OSCS],
    /// Where each copy is, of how many there are to be, how far apart and how
    /// loud: for a note that has that to itself.
    pub copies: [Copies; OSCS],
    pub under: [Under; 2],

    pub filters: [Filter; FILTERS],
    pub series: f32,
    /// What pushes at the speed of sound: see [`super::quick`].
    pub plugged: Plugged,
    /// Which of the LFOs do.
    pub waves: u8,
    pub moves_times: bool,

    pub shapes: Shapes,
    pub lfo: [Lfo; LFOS],
    pub vibrato: [f32; 2],
    pub vibrato_rate: f32,
    pub drift: f32,
    pub velocity: f32,
    /// The slots whose source is slow, or what they move is.
    pub routes: Routes<SLOTS>,
    pub macros: [f32; MACROS],
    pub glide: f32,
    /// The graph inside a note; the knobs of its effects, and how loud its wires are.
    pub graph: Plan,
    pub fx: [[f32; 4]; graph::FX],
    pub levels: [f32; graph::WIRES],
}

/// How an oscillator's copies are, before a note does anything about it.
#[derive(Clone, Copy, Debug)]
pub struct Copies {
    /// How many the knob says, if a loop needs more than that.
    pub own: usize,
    pub off: [f32; COPIES],
    pub semis: [f32; COPIES],
    pub cents: f32,
    pub width: f32,
    pub blend: f32,
}

impl Default for Copies {
    fn default() -> Self {
        Self {
            own: 1,
            off: [0.0; COPIES],
            semis: [0.0; COPIES],
            cents: 0.0,
            width: 0.0,
            blend: 1.0,
        }
    }
}

impl Copies {
    /// How loud each of `all` is, there being `own` that are different.
    pub fn loud(&self, all: usize, blend: f32) -> [[f32; COPIES]; 2] {
        let loud = copies::loudness(self.own, self.width, blend);
        if all == self.own {
            return loud;
        }
        let same = |c: usize| (0..all).filter(|k| k % self.own == c % self.own).count();
        loud.map(|side| {
            std::array::from_fn(|c| match c < all {
                true => side[c % self.own] / same(c) as f32,
                false => 0.0,
            })
        })
    }
}

/// What all the notes share at this moment.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hands {
    /// Semitones.
    pub bend: f32,
    pub wheel: f32,
    pub pressure: f32,
    /// How far round each LFO is, where all the notes have one, at the end of
    /// this tick.
    pub turns: [f64; LFOS],
    /// And at its beginning.
    pub turned: [f64; LFOS],
}

/// What was drawn for the LFOs, and for the keys.
#[derive(Clone)]
pub struct Curves {
    pub lfo: [Curve; LFOS],
    pub key: Curve,
}

/// How far a note is from being over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Life {
    #[default]
    Over,
    Sounding,
    /// It is over, but for what is after the amplifier in its graph.
    Ringing,
    /// Its place was needed for another.
    Cut,
}

/// How long one that is cut off takes to go.
const CUT: f32 = 0.004;
/// How far a note wanders with *Drift* all the way up, in semitones, and how
/// many times a second it turns round.
const DRIFT: f32 = 0.12;
const DRIFTS: f32 = 0.9;
/// How quickly the fastest an oscillator has gone is forgotten, for each tick.
const FORGET: f32 = 0.985;
/// How many decibels there are between the softest note and the hardest.
const VELOCITY: f32 = 40.0;
/// Decibels to octaves of level.
const OCTAVE: f32 = 1.0 / 6.020_6;
/// How far a slot takes the volume, in octaves of level: as far as its knob goes,
/// which is sixty decibels.
pub const LOUDNESS: f32 = 9.966;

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
    /// Which way it is, if every other one goes the other way.
    turn: f32,

    pub env: Envelopes,
    /// How far round its own LFOs are, and where they are.
    turns: [f64; LFOS],
    pub lfo: [f32; LFOS],
    since: f32,
    vibrato: f32,
    seed: u32,
    /// Which [`Set`] what follows is from.
    version: u32,
    gain: f32,
    /// What the slots came to at the last look.
    pub(super) by: By,
    by_slots: bool,
    /// Where each phase is moved to from where it would be.
    moved: [f32; OSCS],
    /// How much of it is left once it is on its way out.
    left: f32,
    /// The same at both ends of a tick.
    pub(super) fading: [f32; 2],
    /// How much of a turn the note goes round in a sample.
    pub(super) pace: f32,
    /// What each oscillator was when its strands were last seen to.
    pub(super) was: [(Module, usize); OSCS],

    /// How loud all of it is after its filters, left and right, from the
    /// beginning of a tick to its end; and how much of the first filter goes
    /// through the second.
    pub(super) out: [[f32; 2]; 2],
    pub(super) series: [f32; 2],
    pub(super) asks: [[Ask; 2]; FILTERS],
    pub(super) channels: [[Channel; 2]; FILTERS],
    /// Where each oscillator's first knob is, and how fast it goes, for whoever
    /// draws it.
    pub(super) shown: [[f32; X]; OSCS],
}

/// Room for what the slots come to.
#[derive(Clone, Copy, Debug)]
pub(super) struct By(pub [f32; DESTS]);

impl Default for By {
    fn default() -> Self {
        Self([0.0; DESTS])
    }
}

impl By {
    #[inline(always)]
    fn osc(&self, n: usize, what: usize) -> f32 {
        self.0[dest::osc(n, what)]
    }
    #[inline(always)]
    fn filter(&self, n: usize, what: usize) -> f32 {
        self.0[dest::filter(n, what)]
    }
}

impl Voice {
    pub fn sounding(&self) -> bool {
        self.life == Life::Sounding
    }

    /// The key is up, and the pedal.
    pub fn release(&mut self, set: &Set) {
        self.let_go = true;
        self.env.release(&set.shapes);
    }

    /// Another needs its place: be gone in a moment.
    pub fn cut(&mut self) {
        self.life = Life::Cut;
        self.held = false;
    }

    /// Begin a note at sample `at` of a tick of `n`. `from` is the pitch it
    /// slides from, and `count` how many notes there have been.
    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    pub fn start<E: Eight>(
        &mut self,
        note: &mut Notes,
        (set, hands, curves): (&Set, &Hands, &Curves),
        (pitch, velocity): (u8, f32),
        from: Option<f32>,
        count: u32,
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
            turn: if count % 2 == 1 { 1.0 } else { -1.0 },
            seed: count,
            version: set.version.wrapping_sub(1),
            moved: set.phase,
            left: 1.0,
            fading: [1.0; 2],
            channels: self.channels,
            was: self.was,
            ..Self::default()
        };
        self.env.speed = [1.0; 8];
        self.begin_lfos(set);
        self.scale(set);
        self.env.strike(&set.shapes);
        *note = Notes::default();
        // Where everything is at its first sample, and then at its last.
        for left in [1, n - at] {
            self.aim::<E>(note, (set, hands, curves), left as f32 / set.rate, left);
            if left > 1 || n - at == 1 {
                break;
            }
            self.stand(note);
        }
        // How fast each may be pushed round, before anybody has looked.
        for o in 0..OSCS {
            let own = note.parts[o].step[1];
            let by = |wire: &super::quick::Wire| {
                let far = note.far.of(wire.id)[1].abs();
                let from = match usize::from(wire.from) {
                    from if from < MAKERS => note.parts[from].step[1],
                    from if from >= LFO => {
                        let [a, b] = note.turning[from - LFO].turns;
                        ((b - a) / (n - at) as f64) as f32
                    }
                    _ => 0.0,
                };
                match wire.what {
                    Push::Turns => std::f32::consts::TAU * far * from,
                    Push::Frequency => std::f32::consts::TAU * far * own,
                    Push::Pitch => (fast::exp2(far.min(8.0)) - 1.0) * own,
                    _ => 0.0,
                }
            };
            let by: f32 = set.common.wires.to(o).iter().map(by).sum();
            note.parts[o].fastest = (own + by).min(0.5);
        }
    }

    /// Be where it was going.
    fn stand(&mut self, note: &mut Notes) {
        note.parts.iter_mut().for_each(Part::stand);
        note.far.stand();
        self.out[0] = self.out[1];
        self.series[0] = self.series[1];
        self.asks.iter_mut().flatten().for_each(Ask::stand);
    }

    /// The phases a note's strands begin at, and whatever its modules keep; for
    /// the copies of oscillator `o` from `first` on.
    pub fn strew(&self, strands: &mut Strands, set: &Set, o: usize, first: usize) {
        let osc = &set.common.osc[o];
        for c in first..osc.copies {
            let which = (o * COPIES + c) as u32;
            // Those that a loop has more than were asked for begin as one.
            let own = (o * COPIES + c % set.copies[o].own) as u32;
            let at = self.moved[o] + set.chance[o] * own_chance(self.seed, own);
            let phase = super::rows::turns(at - at.floor());
            strands.phase[c] = phase;
            strands.last[0][c] = 0.0;
            strands.last[1][c] = 0.0;
            strands.known[c] = 0.0;
            for keep in &mut strands.keeps {
                keep[c] = 0;
            }
            match osc.module {
                // As far from one another as the first is from nothing: then it
                // is the wave it would have been.
                Module::Harmonics => strands.keeps[0][c] = phase,
                Module::Noise | Module::Cloud => strands.keeps[0][c] = seed_of(self.seed, which),
                Module::Pluck => strands.keeps[4][c] = seed_of(self.seed, which),
                _ => {}
            }
        }
    }

    /// And what the one underneath and the noise begin with.
    pub fn strew_under(&self, strands: &mut [Strands; MAKERS]) {
        strands[SUB] = Strands::default();
        strands[NOISE] = Strands::default();
        strands[NOISE].keeps[0][0] = seed_of(self.seed, 101);
        strands[NOISE].keeps[0][4] = seed_of(self.seed, 102);
    }

    fn begin_lfos(&mut self, set: &Set) {
        (self.since, self.vibrato) = (0.0, 0.0);
        self.lfo = [0.0; LFOS];
        for (turns, l) in self.turns.iter_mut().zip(&set.lfo) {
            // Chance is somewhere else for every note.
            *turns = match l.wave.is_chance() {
                true => f64::from(self.seed % 100_000) * 37.0,
                false => 0.0,
            };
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
            self.begin_lfos(set);
            (self.life, self.left, self.fading) = (Life::Sounding, 1.0, [1.0; 2]);
        }
    }

    /// What velocity makes of the level.
    fn scale(&mut self, set: &Set) {
        self.version = set.version;
        self.gain = fast::exp2(VELOCITY * OCTAVE * set.velocity * (self.velocity - 1.0));
    }

    /// Where LFO `n` is, −1 to 1.
    fn lfo_at(&self, n: usize, set: &Set, hands: &Hands, curves: &Curves) -> f32 {
        let l = &set.lfo[n];
        let turns = match l.runs {
            Runs::Together => hands.turns[n],
            Runs::Each => self.turns[n] + f64::from(l.phase),
            Runs::Once => (self.turns[n] + f64::from(l.phase)).min(1.0 - 1e-6),
        };
        let x = l.wave.after(turns, &curves.lfo[n]);
        let x = if l.up { 0.5 + 0.5 * x } else { x };
        x * self.let_in(l)
    }

    /// How much of an LFO there is yet.
    fn let_in(&self, l: &Lfo) -> f32 {
        match self.since - l.delay {
            s if s < 0.0 => 0.0,
            s if s < l.fade => s / l.fade,
            _ => 1.0,
        }
    }

    /// Where one that goes at the speed of sound gets to in this tick, having been
    /// at `from` and going round `rate` times a second.
    fn turning(&self, n: usize, set: &Set, hands: &Hands, from: f64, rate: f32) -> [f64; 2] {
        let l = &set.lfo[n];
        let phase = f64::from(l.phase);
        match l.runs {
            Runs::Each => [from + phase, self.turns[n] + phase],
            Runs::Once => [from, self.turns[n]].map(|x| (x + phase).min(1.0 - 1e-6)),
            Runs::Together => {
                // The song may have gone somewhere else.
                let [a, b] = [hands.turned[n], hands.turns[n]];
                let most = 4.0 * f64::from(rate) / 1_000.0 + 1e-3;
                [if (b - a).abs() > most { b } else { a }, b]
            }
        }
    }

    /// How far round LFO `n` is, 0 to 1, for whoever draws it.
    pub fn round(&self, n: usize, set: &Set, hands: &Hands) -> f32 {
        let l = &set.lfo[n];
        let turns = match l.runs {
            Runs::Together => hands.turns[n],
            Runs::Each => self.turns[n] + f64::from(l.phase),
            Runs::Once => (self.turns[n] + f64::from(l.phase)).min(1.0 - 1e-6),
        };
        (turns - turns.floor()) as f32
    }

    /// Go on for `seconds`, which is `n` samples, and say in `note` where
    /// everything is then.
    #[inline(always)]
    pub fn aim<E: Eight>(
        &mut self,
        note: &mut Notes,
        (set, hands, curves): (&Set, &Hands, &Curves),
        seconds: f32,
        n: usize,
    ) {
        if self.version != set.version {
            self.scale(set);
            self.env.reshape(&set.shapes);
        }
        if set.moves_times {
            for k in 0..ENVS {
                self.env.speed[k] = fast::exp2(-self.by.0[dest::ENV_TIMES + k]);
            }
        }
        self.env.after::<E>(seconds, &set.shapes);
        self.since += seconds;
        for (k, l) in set.lfo.iter().enumerate() {
            if !l.used {
                continue;
            }
            let from = self.turns[k];
            let mut rate = l.rate;
            if l.tuned {
                let tone = self.tone + self.tune_now + hands.bend;
                rate *= turns_at(tone, set) * set.rate;
            }
            if l.runs != Runs::Together && self.since >= l.delay {
                if self.by.0[dest::LFO_RATE + k] != 0.0 {
                    rate *= fast::exp2(self.by.0[dest::LFO_RATE + k]);
                }
                self.turns[k] += f64::from(rate * seconds);
            }
            if set.waves >> k & 1 == 1 {
                // What smooths it leaves less of it the faster it goes.
                let slow = std::f32::consts::TAU * rate * l.smooth * 0.4;
                let turning = &mut note.turning[k];
                *turning = Turning {
                    turns: self.turning(k, set, hands, from, rate),
                    loud: [turning.loud[1], self.let_in(l) / (1.0 + slow * slow).sqrt()],
                };
            }
            let to = self.lfo_at(k, set, hands, curves);
            let quick = if l.smooth > 0.0 {
                seconds / (seconds + l.smooth * 0.4)
            } else {
                1.0
            };
            self.lfo[k] += (to - self.lfo[k]) * quick;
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
        let slots = !set.routes.each().is_empty();
        if self.by_slots && !slots {
            self.by = By::default();
        }
        if slots || set.plugged.used != 0 {
            let from = self.sources(note, set, hands, curves, wheel);
            if slots {
                self.move_by_slots(set, &from);
            }
            let cells = &self.by.0[dest::CELLS..][..PUSHED * PUSHERS];
            note.far.go(&set.plugged, &from, cells);
        }
        self.by_slots = slots;
        if self.life == Life::Cut {
            self.left = (self.left - seconds / CUT).max(0.0);
            self.fading = [self.fading[1], self.left];
        }

        let vibrato = set.vibrato[0] + set.vibrato[1] * wheel + 2.0 * self.by.0[dest::VIBRATO];
        let mut tone = self.tone + self.tune_now + hands.bend + self.by.0[dest::PITCH];
        self.pace = turns_at(tone, set);
        if vibrato > 0.0 {
            self.vibrato = (self.vibrato + set.vibrato_rate * seconds).fract();
            tone -= vibrato * sin_pi(2.0 * self.vibrato - 1.0);
        }
        for o in 0..OSCS {
            if set.common.plan.used >> o & 1 == 1 {
                self.aim_osc(o, &mut note.parts[o], set, tone, n);
            }
        }
        for k in 0..2 {
            if set.common.under[k] {
                self.aim_under(k, &mut note.parts[OSCS + k], set, tone);
            }
        }
        self.aim_filters(set, tone);
        self.aim_out(set);
    }

    fn aim_osc(&mut self, o: usize, part: &mut Part, set: &Set, tone: f32, n: usize) {
        part.go_on();
        let by = &self.by;
        let mut semis = set.tune[o] + by.osc(o, dest::OSC_PITCH);
        semis += if set.follows[o] { tone } else { 60.0 };
        if set.drift > 0.0 {
            let at = f64::from(self.since * DRIFTS) + f64::from(self.seed % 1_000) * 7.3;
            semis += set.drift * DRIFT * wander(at + 1_000.0 * o as f64);
        }
        let step = match by.0[dest::push(o, dest::FREQUENCY)] {
            0.0 => turns_at(semis, set),
            by => turns_at(semis, set) * (1.0 + std::f32::consts::TAU * by).max(0.0),
        };
        // Those too high to be a wave at all are let out of it.
        let there = ((0.48 - step) * 25.0).clamp(0.0, 1.0);
        part.step[1] = step.min(0.48);

        let phase = set.phase[o] + by.osc(o, dest::PHASE) + by.0[dest::push(o, dest::TURNS)];
        part.shift = (phase - self.moved[o]) / n as f32;
        self.moved[o] = phase;

        let module = set.common.osc[o].module;
        let own = dest::own(o, module);
        let knobs = super::params::moving_of(module);
        for (k, what) in knobs.iter().enumerate() {
            part.x[1][k] = moved(*what, set.own[o][k], by.0[own + k]);
        }
        self.shown[o] = part.x[1];
        part.fan = (set.fan[o] + by.osc(o, dest::FAN)).clamp(0.0, 1.0);

        let level = (set.level[o] + by.osc(o, dest::LEVEL)).clamp(0.0, 1.0);
        let full = set.switch[o] * there * (1.0 + by.0[dest::push(o, dest::RING)]);
        let pan = set.pan[o] + 2.0 * by.osc(o, dest::OSC_PAN);
        let to = set.to[o] + by.osc(o, dest::TO);
        part.level[1] = level;
        part.full[1] = spread(full, pan, to, set.past[o]);
        part.loud[1] = part.full[1].map(|x| x * level * level);
        part.fastest *= FORGET;

        let (more, blend) = (by.osc(o, dest::DETUNE), by.osc(o, dest::BLEND));
        let all = set.common.osc[o].copies;
        part.apart = (more != 0.0).then(|| {
            let c = &set.copies[o];
            copies::ratios(&c.off, &c.semis, (c.cents + 100.0 * more).clamp(0.0, 200.0))
        });
        part.each = (blend != 0.0 && all > 1).then(|| {
            let c = &set.copies[o];
            let now = c.loud(all, (c.blend + blend).clamp(0.0, 1.0));
            [
                part.each.map_or(set.common.osc[o].loud[0], |was| was[1]),
                now,
            ]
        });
    }

    fn aim_under(&self, k: usize, part: &mut Part, set: &Set, tone: f32) {
        part.go_on();
        let u = &set.under[k];
        let by = &self.by.0;
        let (level, colour) = match k {
            0 => (by[dest::SUB_LEVEL], 0.0),
            _ => (by[dest::NOISE_LEVEL], 2.0 * by[dest::NOISE_COLOUR]),
        };
        part.step[1] = turns_at(tone + u.tune, set).min(0.48);
        part.x[1][0] = (u.colour + colour).clamp(-1.0, 1.0);
        let level = (u.level + level).clamp(0.0, 1.0);
        part.level[1] = level;
        part.full[1] = spread(1.0, u.pan, u.to, u.past);
        part.loud[1] = part.full[1].map(|x| x * level * level);
    }

    fn aim_filters(&mut self, set: &Set, tone: f32) {
        let by = &self.by;
        for (f, filter) in set.filters.iter().enumerate() {
            if filter.kind == Kind::Off {
                continue;
            }
            let octaves = filter.key_track * (tone - 60.0) * (1.0 / 12.0)
                + by.0[dest::CUTOFFS]
                + by.filter(f, dest::CUTOFF);
            let share = |x: f32, what: usize| (x + by.filter(f, what)).clamp(0.0, 1.0);
            let level = filter.level + 6.0 * by.filter(f, dest::FILTER_LEVEL);
            // All but the cutoff is the same on both sides.
            let level = fast::exp2(level.clamp(-10.0, 4.0));
            let resonance = share(filter.resonance, dest::RESONANCE);
            let drive = share(filter.drive, dest::DRIVE);
            let character = share(filter.character, dest::CHARACTER);
            let mix = share(filter.mix, dest::MIX);
            for (side, ask) in self.asks[f].iter_mut().enumerate() {
                let apart = if side == 0 { -0.5 } else { 0.5 };
                let pitch = filter.pitch + octaves + filter.spread * apart;
                ask.go(pitch, resonance, drive, character, mix, level);
            }
        }
    }

    fn aim_out(&mut self, set: &Set) {
        let mut all = self.env.level[0] * self.gain * self.left;
        if self.by.0[dest::VOLUME] != 0.0 {
            all *= fast::exp2(self.by.0[dest::VOLUME] * LOUDNESS).min(8.0);
        }
        let pan = (2.0 * self.by.0[dest::PAN]).clamp(-1.0, 1.0);
        self.out[0] = self.out[1];
        self.out[1] = match pan == 0.0 {
            true => [all; 2],
            false => [all * (1.0 - pan).sqrt(), all * (1.0 + pan).sqrt()],
        };
        self.series[0] = self.series[1];
        self.series[1] = (set.series + self.by.0[dest::SERIES]).clamp(0.0, 1.0);
    }

    /// Where everything is that can move something else.
    #[inline(always)]
    fn sources(
        &self,
        note: &Notes,
        set: &Set,
        hands: &Hands,
        curves: &Curves,
        wheel: f32,
    ) -> [f32; SOURCES] {
        let mut from = [0.0; SOURCES];
        from[source::ENV..][..ENVS].copy_from_slice(&self.env.level[..ENVS]);
        from[source::LFO..][..LFOS].copy_from_slice(&self.lfo);
        from[source::MACROS..][..MACROS].copy_from_slice(&set.macros);
        from[source::VELOCITY] = self.velocity;
        from[source::KEY] = (self.tone - 60.0) * (1.0 / 60.0);
        from[source::KEY_CURVE] = curves.key.at(self.tone * (1.0 / 127.0));
        from[source::WHEEL] = wheel;
        from[source::PRESSURE] = hands.pressure.max(self.pressure);
        from[source::NOTE_BEND] = (self.tune_now * (1.0 / 12.0)).clamp(-1.0, 1.0);
        from[source::CHANCE] = chance(self.seed ^ 0x00ff_11aa);
        from[source::TURN] = self.turn;
        from[source::ONE] = 1.0;
        from[source::OSC..][..PUSHERS].copy_from_slice(&note.means);
        from
    }

    /// Add up what every slot does to what it moves.
    #[inline(always)]
    fn move_by_slots(&mut self, set: &Set, from: &[f32; SOURCES]) {
        self.by = By::default();
        for route in set.routes.each() {
            let to = &mut self.by.0[route.to];
            if dest::rings(route.to) {
                // The more of it is multiplied, the less is left as it was.
                let via = if route.via == 0 { 1.0 } else { from[route.via] };
                let left = 1.0 - (route.reach * via).abs();
                *to = (1.0 + *to) * (left + route.now(from)) - 1.0;
            } else {
                *to += route.now(from);
            }
        }
    }

    /// How far each of the effects' knobs is moved by this note.
    pub fn for_effects(&self) -> &[f32] {
        &self.by.0[dest::EFFECTS..][..rack::MOVED.len()]
    }

    /// And how far the first knob and the mix of each effect in its graph.
    pub(super) fn for_graph(&self) -> [[f32; 2]; graph::FX] {
        std::array::from_fn(|n| [dest::FX, dest::FX_MIX].map(|first| self.by.0[first + n]))
    }

    /// Whether there is anything left to hear. `quiet` is whether nothing has come out
    /// of its graph for a while.
    pub fn look(&mut self, set: &Set, quiet: impl FnOnce() -> bool) {
        let rings = set.graph.used && set.graph.rings();
        if rings && self.life == Life::Sounding && self.env.done(0) {
            (self.life, self.held) = (Life::Ringing, false);
            return;
        }
        let over = match self.life {
            Life::Over => return,
            Life::Cut => self.left <= 0.0,
            Life::Sounding => self.env.done(0),
            Life::Ringing => !rings || quiet(),
        };
        if over {
            (self.life, self.held) = (Life::Over, false);
        }
    }
}

/// How much of a turn a pitch goes round in a sample.
#[inline(always)]
fn turns_at(semis: f32, set: &Set) -> f32 {
    fast::exp2(((semis - 69.0) * (1.0 / 12.0)).clamp(-20.0, 20.0)) * set.a4
}

/// Where a knob of a module is when it is moved by a part of its way.
#[inline(always)]
fn moved(what: u32, x: f32, by: f32) -> f32 {
    use super::params::knob::*;
    if by == 0.0 {
        return x;
    }
    match what {
        AMOUNT_A | AMOUNT_B | ODD | STRETCH => (x + 2.0 * by).clamp(-1.0, 1.0),
        PULSE => (x + 0.96 * by).clamp(0.02, 0.98),
        COUNT => {
            let most = super::harmonics::MOST as f32;
            (x * fast::exp2(by.clamp(-1.0, 1.0) * most.log2())).clamp(1.0, most)
        }
        _ => (x + by).clamp(0.0, 1.0),
    }
}

/// How loud something is at the first filter, at the second, and past both,
/// left and right of each.
#[inline(always)]
fn spread(level: f32, pan: f32, to: f32, past: f32) -> [f32; super::kernel::OUTS] {
    let pan = pan.clamp(-1.0, 1.0);
    let sides = match pan == 0.0 {
        true => [level; 2],
        false => [level * (1.0 - pan).sqrt(), level * (1.0 + pan).sqrt()],
    };
    let (to, past) = (to.clamp(0.0, 1.0), past.clamp(0.0, 1.0));
    let [first, second] = [(1.0 - past) * (1.0 - to), (1.0 - past) * to];
    let [l, r] = sides;
    [
        l * first,
        r * first,
        l * second,
        r * second,
        l * past,
        r * past,
    ]
}

/// A smooth way from one place to another, a new one each time round.
fn wander(turns: f64) -> f32 {
    let whole = turns.floor();
    let part = (turns - whole) as f32;
    let at = |n: f64| chance((n as i64 as u32).wrapping_mul(0x9e37_79b1));
    let (a, b) = (at(whole), at(whole + 1.0));
    a + (b - a) * part * part * (3.0 - 2.0 * part)
}

/// A chance number for a note, 0 to 1, a different one for each `which`.
fn own_chance(seed: u32, which: u32) -> f32 {
    0.5 + 0.5 * chance(seed.wrapping_mul(97).wrapping_add(which))
}

/// Something for a row of chance to begin with, which is never nothing.
fn seed_of(seed: u32, which: u32) -> u32 {
    let x = seed.wrapping_mul(0x0100_0193) ^ which.wrapping_mul(0x9e37_79b9);
    (x ^ x >> 15).wrapping_mul(0x85eb_ca6b) | 1
}
