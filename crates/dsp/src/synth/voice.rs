//! **One note**, as the new engine plays it.
//!
//! Sixteen samples at a time. At the start of every sixteen a voice works out
//! where everything in it is to be at their end ([`Aim`]: envelopes, LFOs, the
//! slots of the matrix, the pitch, the filter), and then the sound goes there in
//! straight lines. So what costs a sine or a power is paid for three thousand
//! times a second and not forty-eight, and the rest is loops the compiler does
//! four samples abreast.
//!
//! A note begins on its own sample: it has a short first sixteen. What changes
//! a note that is sounding already (a key let go, a wheel) waits for the next,
//! a third of a millisecond at most.

mod patched;
mod quick;
mod round;

pub(super) use self::patched::{Rack, Racks};
pub(super) use self::quick::Quicks;
use super::env::{Env, Shape, Stage};
use super::fast::{chance, exp2, sin_pi, Four};
use super::filter::{self, Channel, Kind, Lanes, Tuned, ABREAST};
use super::graph;
use super::matrix::{Dest, Route, Source};
use super::osc::{Block, Form, Phases, Ramp, TICK, TRIANGLE};
use super::{SLOTS, UNISON};
use crate::effects::lfo::Shape as Round;
use crate::parts::wide::Path;

/// One of the two LFOs, as it is set.
#[derive(Clone, Copy, Debug)]
pub(super) struct Lfo {
    pub(super) shape: Round,
    /// Turns a second.
    pub(super) rate: f32,
    pub(super) fade: f32,
    pub(super) together: bool,
    pub(super) used: bool,
    /// How many times as fast as the note it goes, if it keeps to that.
    pub(super) ratio: Option<f32>,
    /// Whether what it moves has to follow every sample of it.
    pub(super) quick: bool,
}

/// Everything the knobs say, as the voices want it. Worked out again only
/// after one has moved.
#[derive(Clone, Copy, Debug)]
pub(super) struct Set {
    pub(super) rate: f32,
    /// How much of a turn the A over middle C is in a sample.
    pub(super) a4: f32,
    pub(super) place: [f32; 2],
    pub(super) width: [f32; 2],
    /// Semitones from the note.
    pub(super) tune: [f32; 2],
    pub(super) level: [f32; 2],
    pub(super) sub: f32,
    pub(super) sub_place: f32,
    pub(super) sub_tune: f32,
    pub(super) noise: f32,
    /// How quickly the noise is followed for its dark half, and how much of
    /// that and of the rest is heard.
    pub(super) colour: [f32; 3],
    pub(super) sync: bool,
    pub(super) cross: f32,
    pub(super) ring: f32,
    /// How many copies there are of each oscillator.
    pub(super) copies: [usize; 2],
    pub(super) detune: [f32; 2],
    /// Whether the second has copies of its own, or as many as the first and
    /// just as far apart.
    pub(super) own: bool,
    /// What each copy is times the note, at that detune.
    pub(super) apart: [[f32; UNISON]; 2],
    /// How loud each is, left and right.
    pub(super) sides: [[[f32; UNISON]; 2]; 2],
    pub(super) wide: bool,
    pub(super) kind: Kind,
    pub(super) cutoff: f32,
    pub(super) q: f32,
    pub(super) drive: f32,
    pub(super) key_track: f32,
    pub(super) env_amount: f32,
    pub(super) vel_filter: f32,
    pub(super) filter_fm: f32,
    pub(super) low_cut: f32,
    /// Whether that is anywhere but at its lowest, or could be.
    pub(super) cuts: bool,
    pub(super) amp: Shape,
    pub(super) filt: Shape,
    pub(super) free: Shape,
    pub(super) free_used: bool,
    pub(super) lfo: [Lfo; 2],
    pub(super) lfo_pitch: f32,
    pub(super) lfo_cutoff: f32,
    /// How far the wheel takes the vibrato: not at all once it has been given
    /// something else to do.
    pub(super) wheel_vibrato: f32,
    pub(super) routes: [Route; SLOTS],
    pub(super) routed: usize,
    /// The slots that go at the speed of sound, each in its own place, and
    /// whether there is anything that does, or that pushes a phase.
    pub(super) quicks: [Route; SLOTS],
    pub(super) quick: bool,
    /// Whether the second oscillator pushes the first, or could.
    pub(super) crossed: bool,
    /// How to work out eight numbers at once on this machine.
    pub(super) path: Path,
    pub(super) drift: f32,
    pub(super) velocity: f32,
    pub(super) glide: f32,
    /// How far from the middle notes stand.
    pub(super) strewn: f32,
    /// What goes into what, and the knobs of the effects there are in it.
    pub(super) graph: graph::Plan,
    pub(super) fx: [[f32; 4]; graph::FX],
    /// How loud each of its wires is.
    pub(super) wires: [f32; graph::WIRES],
}

/// What all the voices share at this moment.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hands {
    /// Semitones.
    pub(super) bend: f32,
    pub(super) wheel: f32,
    pub(super) pressure: f32,
    /// How far round each LFO is, where all the notes have one, at the end of
    /// this sixteen.
    pub(super) turns: [f64; 2],
    pub(super) quicks: Quicks,
    /// How loud each wire of the graph is.
    pub(super) wires: [Ramp; graph::WIRES],
}

impl Set {
    /// Where the low cut is, so many octaves over its knob: see
    /// [`filter::under`].
    #[inline]
    fn under(&self, octaves: f32) -> [f32; 2] {
        let hz = self.low_cut * exp2(octaves);
        filter::under(hz.clamp(filter::NO_CUT, 8_000.0), self.rate)
    }
}

/// How far from the note each copy is, −1 to 1. Not evenly, or they would beat
/// together.
pub fn strewn(copies: usize) -> [f32; UNISON] {
    const OFF: [f32; UNISON] = [0.0, 0.0, 0.11, -0.07, 0.05, -0.12, 0.08, 0.0];
    let mut out = [0.0; UNISON];
    if copies > 1 {
        for (k, o) in out.iter_mut().enumerate().take(copies) {
            *o = 2.0 * k as f32 / (copies - 1) as f32 - 1.0;
            if k > 0 && k + 1 < copies {
                *o += OFF[k] * 2.0 / (copies - 1) as f32;
            }
        }
    }
    out
}

/// What `detune` (hundredths of a semitone) makes of each copy.
pub(super) fn apart(copies: usize, detune: f32) -> [f32; UNISON] {
    strewn(copies).map(|o| exp2(o * detune * (1.0 / 1_200.0)))
}

/// Where everything in a voice is at one moment.
#[derive(Clone, Copy, Debug, Default)]
struct Aim {
    place: [f32; 2],
    width: [f32; 2],
    /// Semitones, as a MIDI note number.
    tone: [f32; 2],
    sub_tone: f32,
    level: [f32; 2],
    sub: f32,
    noise: f32,
    cross: f32,
    ring: f32,
    detune: [f32; 2],
    tuned: Tuned,
    filter_fm: f32,
    /// See [`filter::under`].
    low: [f32; 2],
    /// How many octaves over its knob that is.
    thinner: f32,
    /// How many turns each oscillator is pushed ahead.
    ahead: [f32; 2],
    drive: f32,
    /// Left and right, envelope and all.
    out: [f32; 2],
    pan: f32,
    /// How far the first LFO's own knobs have it move the pitch, in semitones,
    /// and the cutoff, in octaves, while it is a line of samples.
    vibrato: f32,
    sway: f32,
}

/// What is worth showing of a voice.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Seen {
    pub(super) cutoff: f32,
    pub(super) q: f32,
    pub(super) drive: f32,
    pub(super) place: [f32; 2],
    pub(super) width: [f32; 2],
    pub(super) lfo: [f32; 2],
    pub(super) tone: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Voice {
    pub(super) pitch: u8,
    pub(super) velocity: f32,
    pub(super) age: u64,
    /// Whether the key is down, and not only the pedal.
    pub(super) held: bool,
    /// This note's own bend: where it is heading and where it is.
    pub(super) tune: f32,
    tune_now: f32,
    /// And its own modulation, 0 to 1.
    pub(super) modulation: f32,
    /// How hard its own key is pressed, `[0, 1]`: the most of this and of the
    /// whole keyboard's counts.
    pub(super) pressure: f32,

    /// The pitch it has got to, and how long it still takes to the key's.
    tone: f32,
    sliding: f32,

    pub(super) amp: Env,
    pub(super) filt: Env,
    pub(super) free: Env,
    /// How far round its own LFOs are, and how long it has sounded.
    turns: [f64; 2],
    /// How far they go in a sample.
    paces: [f32; 2],
    since: f32,
    seed: u32,
    /// Where it stands, −1 to 1.
    stands: f32,

    phase: [[u32; UNISON]; 2],
    pushed: [u32; UNISON],
    sub: u32,
    noise: [u32; 4],
    dark: f32,
    /// The last two samples of the oscillators, for putting the top back.
    top: [[f32; 2]; 2],
    channel: [Channel; 2],
    /// What the low cut remembers.
    under: [[f32; 2]; 2],
    /// What the filter's cutoff is times where it is, if something is moving it
    /// that fast.
    push: Block,
    pushing: bool,
    /// The same for its resonance ([`filter::sharper`]); and where the low cut
    /// is then ([`filter::under`]).
    sharper: Option<Block>,
    thinner: Option<[Block; 2]>,
    quick: quick::Kept,
    /// Where everything was at the end of the last sixteen, and is at the end
    /// of this.
    was: Aim,
    now: Aim,
    fresh: bool,
    /// How many channels there are up to the filter: none while it is silent,
    /// and two only when there are copies on either side.
    sides: usize,
    pub(super) seen: Seen,

    /// Whether there is anything in the sixteen samples being played.
    pub(super) live: bool,
    pub(super) out: [Block; 2],
    /// What is left of a note this one cut off, left and right: where it is,
    /// and how far it goes in a sample. It goes on as it was going and swings
    /// back to nothing.
    tail: [[f32; 2]; 2],
    /// How far something moves each effect's first knob, and its mix.
    moved: [[f32; 2]; graph::FX],
    /// Whether what is after the amplifier in the graph still sounds, or could.
    pub(super) ringing: bool,
}

/// Where note `n` stands: far from the last one and from the one before, and
/// over many of them everywhere alike.
fn stands(n: u32) -> f32 {
    (f64::from(n) * 0.618_033_988_75).fract() as f32 * 2.0 - 1.0
}

/// Where an LFO is that has gone round so many times.
#[inline]
fn swing(shape: Round, turns: f64) -> f32 {
    match shape {
        Round::Sine => -sin_pi(2.0 * (turns - turns as i64 as f64) as f32 - 1.0),
        shape => shape.after(turns),
    }
}

/// How much louder the one underneath is, for its sine and its triangle to be
/// as loud as the square sounds.
fn as_loud(set: &Set) -> f32 {
    match set.sub_place < 2.0 {
        true => 1.0 / TRIANGLE,
        false => 0.8,
    }
}

/// How quickly that swings back: most of it in two milliseconds.
const TAIL: f32 = 0.03;

impl Voice {
    pub(super) fn sounding(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    /// Whether there is anything in it to hear.
    pub(super) fn going(&self) -> bool {
        self.sounding() || self.ringing || self.tail != [[0.0; 2]; 2]
    }

    pub(super) fn release(&mut self) {
        self.amp.release();
        self.filt.release();
        self.free.release();
    }

    /// Begin a note at sample `at` of the sixteen being played. `from` is the
    /// pitch it slides from, and `seed` a number no other note has.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start(
        &mut self,
        set: &Set,
        hands: &Hands,
        pitch: u8,
        velocity: f32,
        from: Option<f32>,
        seed: u32,
        at: usize,
        rack: Rack<'_>,
    ) {
        let cut = match self.live {
            true => self.out.map(|out| {
                let before = if at > 0 { out[at - 1] } else { out[0] };
                [out[at], out[at] - before]
            }),
            false => [[0.0; 2]; 2],
        };
        let mut new = Self {
            pitch,
            velocity: velocity.clamp(0.0, 1.0),
            held: true,
            age: self.age,
            tone: from.unwrap_or(pitch.into()),
            sliding: if from.is_some() { set.glide } else { 0.0 },
            seed,
            stands: stands(seed),
            tail: cut,
            fresh: true,
            ..Self::default()
        };
        new.amp.strike();
        new.filt.strike();
        new.free.strike();
        for (n, turns) in new.turns.iter_mut().enumerate() {
            // Chance is somewhere else for every note.
            if set.lfo[n].shape == Round::Chance {
                *turns = f64::from(seed % 100_000) * 37.0;
            }
        }
        for (n, all) in new.phase.iter_mut().enumerate() {
            if set.copies[n] < 2 && set.drift == 0.0 {
                continue;
            }
            for (c, p) in all.iter_mut().enumerate() {
                let x = chance(seed.wrapping_mul(32).wrapping_add((n * 16 + c) as u32));
                *p = (x * 2_147_483_000.0) as i32 as u32;
            }
        }
        for (k, n) in new.noise.iter_mut().enumerate() {
            *n = (chance(seed.wrapping_add(k as u32 * 977)) * 2_000_000_000.0) as i32 as u32 | 1;
        }
        *self = new;
        if set.graph.used {
            rack.kept[0].forget();
        }
        tick(std::slice::from_mut(self), rack, set, hands, at);
    }

    /// Go to another key without beginning again, or beginning only the
    /// envelopes, at once or sliding there.
    pub(super) fn go_to(&mut self, set: &Set, to: u8, velocity: f32, strike: bool, slide: bool) {
        self.pitch = to;
        self.sliding = if slide { set.glide } else { 0.0 };
        self.held = true;
        (self.tune, self.modulation, self.pressure) = (0.0, 0.0, 0.0);
        if strike {
            self.velocity = velocity.clamp(0.0, 1.0);
            self.amp.strike();
            self.filt.strike();
            self.free.strike();
            (self.turns, self.since) = ([0.0; 2], 0.0);
        }
    }

    /// What it is bent by is where it is, for a note that goes on from it: one
    /// that was bent up to the next has got there.
    pub(super) fn settle(&mut self) {
        self.tone += std::mem::take(&mut self.tune_now);
    }

    /// The pitch it is at, for the next note to slide from.
    pub(super) fn tone(&self) -> f32 {
        self.tone
    }

    /// Go on with a note the old engine was playing.
    pub(super) fn adopt(&mut self, set: &Set, hands: &Hands, n: Adopted, seed: u32) {
        *self = Self {
            pitch: n.pitch,
            velocity: n.velocity,
            held: n.held,
            age: n.age,
            tune: n.tune,
            tune_now: n.tune,
            modulation: n.modulation,
            tone: n.pitch.into(),
            seed,
            stands: stands(seed),
            amp: Env::resume(n.amp.0, n.amp.1, &set.amp),
            filt: Env::resume(n.filt.0, n.filt.1, &set.filt),
            free: Env::resume(n.amp.0, n.amp.1, &set.free),
            since: 100.0,
            phase: [[(n.phase * 4_294_967_296.0) as i64 as u32; UNISON]; 2],
            noise: [seed | 1, 77, 5_551, 987_654_321],
            fresh: true,
            ..Self::default()
        };
        self.turns[0] = n.lfo.into();
        self.now = self.aim(set, hands, 0.0);
        self.fresh = false;
        self.channel[0].set(self.now.tuned, n.filtered);
        self.channel[1] = self.channel[0];
    }

    /// The note as the old engine can go on with it.
    pub(super) fn hand_over(&self) -> Option<Adopted> {
        self.sounding().then(|| Adopted {
            pitch: self.pitch,
            velocity: self.velocity,
            held: self.held,
            age: self.age,
            tune: self.tune,
            modulation: self.modulation,
            amp: (self.amp.stage, self.amp.level),
            filt: (self.filt.stage, self.filt.level),
            phase: self.phase[0][0] as f32 * (1.0 / 4_294_967_296.0),
            lfo: (self.turns[0] - self.turns[0].floor()) as f32,
            filtered: self.channel[0].last(self.now.tuned),
        })
    }

    /// Where an LFO is, −1 to 1.
    fn lfo(&self, n: usize, set: &Set, hands: &Hands) -> f32 {
        let l = &set.lfo[n];
        if !l.used {
            return 0.0;
        }
        let turns = if l.together {
            hands.turns[n]
        } else {
            self.turns[n]
        };
        let x = swing(l.shape, turns);
        match self.since < l.fade {
            true => x * self.since / l.fade,
            false => x,
        }
    }

    /// Go on for `seconds` and say where everything is then.
    fn aim(&mut self, set: &Set, hands: &Hands, seconds: f32) -> Aim {
        let amp = self.amp.after(seconds, &set.amp);
        let filt = self.filt.after(seconds, &set.filt);
        let free = match set.free_used {
            true => self.free.after(seconds, &set.free),
            false => 0.0,
        };
        self.since += seconds;
        for (n, l) in set.lfo.iter().enumerate() {
            let rate = match l.ratio {
                Some(ratio) => {
                    let tone = self.tone + self.tune_now + hands.bend;
                    440.0 * exp2((tone - 69.0) * (1.0 / 12.0)) * ratio
                }
                None => l.rate,
            };
            if l.used && !l.together {
                self.turns[n] += f64::from(rate * seconds);
            }
            self.paces[n] = rate / set.rate;
        }
        let lfo = [0, 1].map(|n| self.lfo(n, set, hands));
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
        let mut by = [0.0f32; Dest::COUNT];
        for route in &set.routes[..set.routed] {
            let x = match route.from {
                Source::Off => 0.0,
                Source::Lfo1 => lfo[0],
                Source::Lfo2 => lfo[1],
                Source::FilterEnv => filt,
                Source::FreeEnv => free,
                Source::Velocity => self.velocity,
                Source::Key => (key - 60.0) * (1.0 / 60.0),
                Source::Wheel => wheel,
                Source::Pressure => hands.pressure.max(self.pressure),
                Source::NoteBend => (self.tune_now * (1.0 / 12.0)).clamp(-1.0, 1.0),
                Source::Chance => chance(self.seed ^ 0x00ff_11aa),
                Source::AmpEnv => amp,
                // They are lines of samples: see [`quick`].
                Source::Osc1 | Source::Osc2 | Source::Sub | Source::Noise => 0.0,
            };
            by[route.to as usize] += x * route.reach;
        }
        for to in [Dest::Detune, Dest::Detune2] {
            by[to as usize] += hands.quicks.slowly(to, &self.quick.mean);
        }
        let by = |d: Dest| by[d as usize];
        if set.graph.used {
            let of = |n: usize| [by(Dest::FX[n]), by(Dest::MIX[n])];
            self.moved = std::array::from_fn(of);
        }

        // A player's tuning: a little off to begin with, and wandering.
        let (mut off, mut open) = (0.0, 0.0);
        if set.drift > 0.0 {
            let own = [1, 2, 3, 4].map(|k| chance(self.seed.wrapping_mul(4).wrapping_add(k)));
            let sway = |rate: f32, from: f32| {
                let t = self.since * rate + from;
                sin_pi(2.0 * (t - t as i32 as f32) - 1.0)
            };
            off = set.drift * (0.07 * own[0] + 0.06 * sway(0.35 + 0.15 * own[2], own[1] + 1.0));
            open = set.drift * (0.15 * own[3] + 0.08 * sway(0.23 + 0.1 * own[1], own[2] + 1.0));
        }

        let vibrato = set.lfo_pitch + set.wheel_vibrato * wheel;
        // What it moves as a line of samples it does not move here as well.
        let quick = set.lfo[0].quick;
        let one = if quick { 0.0 } else { lfo[0] };
        let tone = self.tone + self.tune_now + hands.bend + one * vibrato + by(Dest::Pitch) + off;
        let octaves = filt * set.env_amount
            + self.velocity * set.vel_filter
            + one * set.lfo_cutoff
            + set.key_track * (self.tone - 60.0) * (1.0 / 12.0)
            + by(Dest::Cutoff)
            + open;
        let cutoff = (set.cutoff * exp2(octaves)).clamp(20.0, (set.rate * 0.45).max(20.0));
        let sharper = by(Dest::Resonance);
        let q = match sharper == 0.0 {
            true => set.q,
            // The knob's travel is from 0.5 to 18, thirty-six times.
            false => (set.q * exp2(sharper * filter::OCTAVES)).clamp(0.5, 18.0),
        };
        let share = |x: f32| x.clamp(0.0, 1.0);
        let drive = share(set.drive + by(Dest::Drive));
        let loud = amp
            * (1.0 - set.velocity + set.velocity * self.velocity)
            * (1.0 + by(Dest::Volume)).clamp(0.0, 2.0);
        let pan = (by(Dest::Pan) + set.strewn * self.stands).clamp(-1.0, 1.0);
        let detuned = 100.0 * by(Dest::Detune);
        let second = if set.own { 0.0 } else { detuned } + 100.0 * by(Dest::Detune2);
        let apart = |n: usize, by: f32| (set.detune[n] + by).clamp(0.0, 100.0);
        let place = [
            (set.place[0] + by(Dest::Wave)).clamp(0.0, 4.0),
            (set.place[1] + by(Dest::Wave2)).clamp(0.0, 4.0),
        ];
        let width = [
            (set.width[0] + by(Dest::Width)).clamp(0.05, 0.95),
            (set.width[1] + by(Dest::Width2)).clamp(0.05, 0.95),
        ];
        self.seen = Seen {
            cutoff,
            q,
            drive,
            place,
            width,
            lfo,
            tone,
        };
        Aim {
            place,
            width,
            tone: [tone + set.tune[0], tone + set.tune[1] + by(Dest::Pitch2)],
            sub_tone: tone + set.sub_tune,
            level: [
                share(set.level[0] + by(Dest::Level)),
                share(set.level[1] + by(Dest::Level2)),
            ],
            sub: share(set.sub + by(Dest::Sub)),
            noise: share(set.noise + by(Dest::Noise)),
            cross: share(set.cross + by(Dest::Cross)),
            ring: share(set.ring + by(Dest::Ring)),
            detune: [apart(0, detuned), apart(1, second)],
            tuned: Tuned::new(set.kind, cutoff, q, set.rate),
            filter_fm: share(set.filter_fm + by(Dest::FilterFm)),
            low: match set.cuts {
                true => set.under(by(Dest::LowCut)),
                false => [0.0; 2],
            },
            thinner: by(Dest::LowCut),
            ahead: [by(Dest::Phase), by(Dest::Phase2)],
            drive,
            out: match pan == 0.0 {
                true => [loud; 2],
                false => [loud * (1.0 - pan).sqrt(), loud * (1.0 + pan).sqrt()],
            },
            pan,
            vibrato: if quick { vibrato } else { 0.0 },
            sway: if quick { set.lfo_cutoff } else { 0.0 },
        }
    }

    /// Work out the samples from `at` to the end of the sixteen, as far as the
    /// filter.
    fn begin(&mut self, set: &Set, hands: &Hands, at: usize) {
        self.ringing = false;
        self.live = self.going();
        if std::mem::take(&mut self.sides) == 1 && set.wide {
            self.widen();
        }
        if self.sounding() {
            self.go_on(set, hands, at);
            let quick = set.quick || hands.quicks.any() || self.was.ahead != [0.0; 2];
            match (quick, set.wide) {
                (false, true) => self.render::<2>(set, at),
                (false, false) => self.render::<1>(set, at),
                (true, true) => self.render_quick::<2>(set, hands, at, None),
                (true, false) => self.render_quick::<1>(set, hands, at, None),
            }
        }
    }

    /// The other side begins from where the middle was.
    fn widen(&mut self) {
        self.channel[1] = self.channel[0];
        (self.top[1], self.under[1]) = (self.top[0], self.under[0]);
    }

    /// Where everything is to be at the end of the sixteen.
    fn go_on(&mut self, set: &Set, hands: &Hands, at: usize) {
        self.was = match std::mem::take(&mut self.fresh) {
            true => self.aim(set, hands, 0.0),
            false => self.now,
        };
        self.now = self.aim(set, hands, (TICK - at) as f32 / set.rate);
    }

    /// And from there on.
    fn finish(&mut self, at: usize) {
        match self.sides {
            0 => self.out = [[0.0; TICK]; 2],
            sides => {
                if sides == 1 {
                    self.out[1] = self.out[0];
                }
                for (ch, out) in self.out.iter_mut().enumerate() {
                    let loud = Ramp::new(self.was.out[ch], self.now.out[ch], at);
                    for (k, o) in out.iter_mut().enumerate() {
                        *o *= loud.at(k);
                    }
                    if let Some(by) = &self.quick.out {
                        for (o, by) in out.iter_mut().zip(&by[ch]) {
                            *o *= by;
                        }
                    }
                    out[..at].fill(0.0);
                }
            }
        }
        self.swing_back(at);
    }

    /// What is left of a note this one cut off.
    fn swing_back(&mut self, at: usize) {
        if self.tail != [[0.0; 2]; 2] {
            for (out, [x, by]) in self.out.iter_mut().zip(&mut self.tail) {
                for o in &mut out[at..] {
                    *o += *x;
                    *by -= 2.0 * TAIL * *by + TAIL * TAIL * *x;
                    *x += *by;
                }
                if x.abs() < 1e-6 && by.abs() < 1e-6 {
                    (*x, *by) = (0.0, 0.0);
                }
            }
        }
    }

    /// The oscillators, the noise and the drive, into `out`, for `N` channels.
    fn render<const N: usize>(&mut self, set: &Set, at: usize) {
        let (was, now) = (self.was, self.now);
        self.sides = N;
        (self.sharper, self.thinner) = (None, None);
        self.quick.rest();
        let ramp = |a: f32, b: f32| Ramp::new(a, b, at);
        // Turns a sample, half way through.
        let pace = |a: f32, b: f32| {
            let tone = (a + b) * 0.5;
            (exp2((tone - 69.0) * (1.0 / 12.0)) * set.a4).clamp(1e-6, 0.49)
        };
        let levels = [0, 1].map(|n| ramp(was.level[n], now.level[n]));
        let (cross, ring) = (ramp(was.cross, now.cross), ramp(was.ring, now.ring));
        let moves = ramp(was.filter_fm, now.filter_fm);
        self.pushing = !moves.none();
        let first = !levels[0].none() || !ring.none();
        let second = !levels[1].none() || !ring.none() || !cross.none() || self.pushing;
        let form = |n: usize, by: f32| {
            let width = ramp(was.width[n], now.width[n]);
            Form::new(was.place[n], now.place[n], width, at, by)
        };
        let by = [0, 1].map(|n| match n == 0 || second {
            true => pace(was.tone[n], now.tone[n]),
            false => 1e-6,
        });
        let form1 = form(0, by[0]);
        let form2 = second.then(|| form(1, by[1]));
        let apart = [0, 1].map(|n| match now.detune[n] == set.detune[n] {
            true => set.apart[n],
            false => apart(set.copies[n], now.detune[n]),
        });
        // No further than there is room for: what a pushed wave gains in width
        // has to fit under half the sample rate.
        let room = ((0.5 - by[0]) / by[1] - 1.0).max(0.0) * (1.0 / std::f32::consts::TAU);

        // How far each copy goes in a sample, and where it is at the first of
        // the sixteen: it has got to where it is at sample `at`.
        let step = |n: usize, c: usize| {
            let by = (by[n] * apart[n][c]).min(0.49);
            (by * 4_294_967_296.0) as u32
        };
        let from = |phase: &mut u32, step: u32| {
            let from = phase.wrapping_sub(step.wrapping_mul(at as u32));
            *phase = from.wrapping_add(step.wrapping_mul(TICK as u32));
            from
        };
        let mut leads = [(0, 0); UNISON];
        for (c, lead) in leads.iter_mut().enumerate().take(set.copies[0]) {
            let step = step(0, c);
            *lead = (from(&mut self.phase[0][c], step), step);
        }
        // Where there are more of one than of the other they go round again.
        let partner = |c: usize, n: usize| c % set.copies[n];

        let mut x = [[0.0f32; TICK]; N];
        // Each oscillator by itself, for the ring.
        let mut each = [[[0.0f32; TICK]; N]; 2];
        let mut add = |n: usize, c: usize, w: &Block| {
            for ch in 0..N {
                let (side, level) = (set.sides[n][ch][c], levels[n]);
                for k in 0..TICK {
                    x[ch][k] += side * w[k] * level.at(k);
                }
                if !ring.none() {
                    for k in 0..TICK {
                        each[n][ch][k] += side * w[k];
                    }
                }
            }
        };
        // The second's copies are kept only for pushing the first about.
        let mut kept = match cross.none() {
            true => None,
            false => Some([[0.0; TICK]; UNISON]),
        };
        if let Some(form) = &form2 {
            let mut all = [0.0; TICK];
            for c in 0..set.copies[1] {
                let w = match set.sync {
                    true => {
                        let c1 = partner(c, 0);
                        let (from, step) = leads[c1];
                        let ratio = by[1] / by[0] * (apart[1][c] / apart[0][c1]);
                        form.synced(&Phases::steady(from, step), ratio)
                    }
                    false => {
                        let step = step(1, c);
                        form.wave(&Phases::steady(from(&mut self.phase[1][c], step), step))
                    }
                };
                add(1, c, &w);
                if self.pushing {
                    for (all, w) in all.iter_mut().zip(&w) {
                        *all += w;
                    }
                }
                if let Some(kept) = &mut kept {
                    kept[c] = w;
                }
            }
            if self.pushing {
                // Five octaves either way, and finer near nothing.
                let each = 5.0 / (set.copies[1] as f32).sqrt();
                for k in 0..TICK {
                    let x = moves.at(k);
                    self.push[k] = exp2(all[k] * each * x * x);
                }
            }
        }
        if first {
            for (c, &(from, step)) in leads.iter().enumerate().take(set.copies[0]) {
                let lead = Phases::steady(from, step);
                let w = match &kept {
                    None => form1.wave(&lead),
                    Some(kept) => {
                        let w2 = &kept[partner(c, 1)];
                        let push = std::array::from_fn(|k| {
                            let x = cross.at(k);
                            w2[k] * (0.8 * x * x).min(room)
                        });
                        let fresh = match was.cross == 0.0 || at > 0 {
                            true => Some(0),
                            false => None,
                        };
                        form1.wave(&lead.pushed(&push, &mut self.pushed[c], fresh))
                    }
                };
                add(0, c, &w);
            }
        }
        if !ring.none() {
            for (ch, x) in x.iter_mut().enumerate() {
                for k in 0..TICK {
                    x[k] += each[0][ch][k] * each[1][ch][k] * ring.at(k);
                }
            }
        }
        let sub = ramp(was.sub, now.sub);
        if !sub.none() {
            let by = pace(was.sub_tone, now.sub_tone);
            let step = (by * 4_294_967_296.0) as u32;
            let from = self.sub.wrapping_sub(step.wrapping_mul(at as u32));
            self.sub = from.wrapping_add(step.wrapping_mul(TICK as u32));
            let form = Form::new(set.sub_place, set.sub_place, Ramp::default(), 0, by);
            let w = form.wave(&Phases::steady(from, step));
            let g = as_loud(set);
            for x in &mut x {
                for k in 0..TICK {
                    x[k] += g * w[k] * sub.at(k);
                }
            }
        }
        for (x, top) in x.iter_mut().zip(&mut self.top) {
            x[..at].fill(0.0);
            lift(x, top);
        }
        let noise = ramp(was.noise, now.noise);
        if !noise.none() {
            let n = self.hiss(set);
            for x in &mut x {
                for k in at..TICK {
                    x[k] += n[k] * noise.at(k);
                }
            }
        }

        let drive = ramp(was.drive, now.drive);
        for ((x, ch), out) in x.iter_mut().zip(&mut self.channel).zip(&mut self.out) {
            ch.drive(x, drive);
            *out = *x;
        }
    }

    /// Sixteen samples of noise of the colour that is set.
    fn hiss(&mut self, set: &Set) -> Block {
        let mut out = [0.0; TICK];
        for four in out.as_chunks_mut::<4>().0 {
            for (s, o) in self.noise.iter_mut().zip(four) {
                *s ^= *s << 13;
                *s ^= *s >> 17;
                *s ^= *s << 5;
                *o = *s as i32 as f32 * (1.0 / 2_147_483_648.0);
            }
        }
        let [a, low, rest] = set.colour;
        if a < 1.0 {
            for o in &mut out {
                self.dark += a * (*o - self.dark);
                *o = low * self.dark + rest * (*o - self.dark);
            }
        }
        out
    }
}

/// Work out the samples of all of `voices` from `at` to the end of the sixteen:
/// each as far as the filter, through it four channels at a time, and out.
pub(super) fn tick(voices: &mut [Voice], rack: Rack<'_>, set: &Set, hands: &Hands, at: usize) {
    if set.graph.used {
        return patched::tick(voices, rack, set, hands, at);
    }
    for v in voices.iter_mut().filter(|v| v.live || v.going()) {
        v.begin(set, hands, at);
    }
    let mut waiting = [(0, 0); ABREAST];
    let mut n = 0;
    for v in 0..voices.len() {
        let sides = if voices[v].live { voices[v].sides } else { 0 };
        for side in 0..sides {
            waiting[n] = (v, side);
            n += 1;
            if n == ABREAST {
                through(voices, &waiting, n, set, at);
                n = 0;
            }
        }
    }
    if n > 0 {
        through(voices, &waiting, n, set, at);
    }
    for v in voices.iter_mut().filter(|v| v.live) {
        v.finish(at);
    }
}

/// Sixteen samples of four, as [`Lanes`] has them.
#[inline]
fn side_by_side(x: [Block; ABREAST]) -> [Four; TICK] {
    std::array::from_fn(|k| Four::of([0, 1, 2, 3].map(|n| x[n][k])))
}

/// The first `n` of these channels through the filter. Any others are there to
/// make up the four.
#[inline]
fn through(voices: &mut [Voice], at: &[(usize, usize); ABREAST], n: usize, set: &Set, from: usize) {
    let mut lanes = Lanes::of(at.map(|(v, side)| {
        let v = &voices[v];
        (&v.out[side], &v.channel[side], v.was.tuned, v.now.tuned)
    }));
    let swept = |&(v, _): &(usize, usize)| voices[v].pushing || voices[v].sharper.is_some();
    match at.iter().take(n).any(swept) {
        true => {
            let by = side_by_side(at.map(|(v, _)| match voices[v].pushing {
                true => voices[v].push,
                false => [1.0; TICK],
            }));
            let sharper = at.iter().take(n).any(|&(v, _)| voices[v].sharper.is_some());
            let sharper = sharper.then(|| {
                let none = [filter::sharper(set.kind, 0.0); TICK];
                side_by_side(at.map(|(v, _)| match &voices[v].sharper {
                    Some(by) => by.map(|x| filter::sharper(set.kind, x)),
                    None => none,
                }))
            });
            lanes.run_pushed(set.kind, from, &by, sharper.as_ref());
        }
        false => lanes.run(set.kind, from),
    }
    if set.cuts || at.iter().any(|&(v, _)| voices[v].was.low[1] > 0.0) {
        let four =
            |f: &dyn Fn(&Voice, usize) -> f32| Four::of(at.map(|(v, side)| f(&voices[v], side)));
        let mut s = [0, 1].map(|n| four(&|v, side| v.under[side][n]));
        let ends = [
            [0, 1].map(|n| four(&|v, _| v.was.low[n])),
            [0, 1].map(|n| four(&|v, _| v.now.low[n])),
        ];
        let pushed = at.iter().take(n).any(|&(v, _)| voices[v].thinner.is_some());
        let pushed = pushed.then(|| {
            let [g, part] = [0, 1].map(|n| {
                side_by_side(at.map(|(v, _)| match &voices[v].thinner {
                    Some(each) => each[n],
                    None => {
                        let way = Ramp::new(voices[v].was.low[n], voices[v].now.low[n], from);
                        std::array::from_fn(|k| way.at(k))
                    }
                }))
            });
            std::array::from_fn(|k| [g[k], part[k]])
        });
        lanes.low_cut(&mut s, ends, pushed.as_ref(), from);
        let s = s.map(Four::each);
        for (n, &(v, side)) in at.iter().enumerate().take(n) {
            voices[v].under[side] = s.map(|s| if s[n].abs() < 1e-18 { 0.0 } else { s[n] });
        }
    }
    let out = lanes.out();
    for (n, &(v, side)) in at.iter().enumerate().take(n) {
        voices[v].out[side] = out[n];
        lanes.leave(n, &mut voices[v].channel[side]);
    }
}

/// Put back what smoothing the edges has taken off the top: level to 12 kHz,
/// within a quarter of a decibel. A sample late.
#[inline]
fn lift(x: &mut Block, top: &mut [f32; 2]) {
    const A: f32 = 0.24;
    let mut long = [0.0; TICK + 2];
    long[..2].copy_from_slice(top);
    long[2..].copy_from_slice(x);
    top.copy_from_slice(&long[TICK..]);
    for k in 0..TICK {
        x[k] = (1.0 + 2.0 * A) * long[k + 1] - A * (long[k] + long[k + 2]);
    }
}

/// A note of the old engine's, as far as the new one can take it over.
#[derive(Clone, Copy, Debug)]
pub(super) struct Adopted {
    pub(super) pitch: u8,
    pub(super) velocity: f32,
    pub(super) held: bool,
    pub(super) age: u64,
    pub(super) tune: f32,
    pub(super) modulation: f32,
    pub(super) amp: (Stage, f32),
    pub(super) filt: (Stage, f32),
    /// In turns, where the new waves would be.
    pub(super) phase: f32,
    pub(super) lfo: f32,
    /// The last two samples out of the filter.
    pub(super) filtered: [f32; 2],
}

/// For [`super::bench`]: each stretch of a voice's sixteen, by name.
#[cfg(test)]
pub(super) fn pieces(
    v: &mut Voice,
    set: &Set,
    hands: &Hands,
    time: &mut dyn FnMut(&str, &mut dyn FnMut()),
) {
    time("aiming", &mut || {
        v.now = std::hint::black_box(v.aim(set, hands, 1e-5))
    });
    time("rendering", &mut || {
        v.render::<1>(std::hint::black_box(set), 0)
    });
    time("finishing", &mut || v.finish(0));
    let mut racks = Racks::default();
    time("a whole voice", &mut || {
        tick(std::slice::from_mut(v), racks.of(0), set, hands, 0)
    });
}
