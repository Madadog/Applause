//! **What comes after the pickups**: the coil and its cable, a preamp with two
//! tone controls and a drive, the tremolo, an effect from the pedals of the time,
//! and an amplifier with its loudspeaker.
//!
//! The effect is one of [`analog::fx`](crate::analog::fx), and the amplifier and
//! the loudspeaker are the guitars' ([`strings::rig`](crate::strings::rig)): a
//! piano on a stage was plugged into the same ones.

use super::make::REED_FROM;
use super::params::param as p;
use super::pickup::Kind;
use super::TICK;
use crate::analog::fx::{Effect, MODELS};
use crate::analog::Quality;
use crate::effects::common::{db2lin, FilterMode, Glide};
use crate::keys::half::{settle, Down};
use crate::keys::knobs::Values;
use crate::keys::two::Two;
use crate::keys::valve::Valve;
use crate::strings::amp::{self, Knobs};
use crate::strings::cab::Mic;
use crate::strings::pedals::Pedals;
use crate::strings::rig::{Chain as Amp, Rig};

/// What the pickups of one kind are added up in, at the high rate, and how it
/// gets out of them.
#[derive(Clone, Debug)]
pub struct Coil {
    kind: Kind,
    pub fine: [f32; 4 * TICK],
    down: Down,
    was: f32,
    low: f32,
    by: f32,
    filters: [Two; 2],
    /// Samples since anything rang in it.
    idle: u32,
}

impl Coil {
    /// `times` is how many samples it is given for one.
    pub fn new(kind: Kind, times: usize, rate: f32) -> Self {
        use FilterMode::{HighPass, LowPass};
        // The coil against its cable, or the amplifier the reeds have.
        let (low, high, q) = match kind {
            Kind::Tine => (28.0, 7_500.0, 0.8),
            Kind::Reed => (45.0, 5_200.0, 0.75),
            Kind::String => (60.0, 5_400.0, 1.3),
        };
        Coil {
            kind,
            fine: [0.0; 4 * TICK],
            down: Down::new(times),
            was: 0.0,
            low: 0.0,
            by: 1.0 - (-std::f32::consts::TAU * REED_FROM / (rate * times as f32)).exp(),
            filters: [
                Two::new(HighPass, rate, low, 0.7, 0.0),
                Two::new(LowPass, rate, high, q, 0.0),
            ],
            idle: u32::MAX,
        }
    }

    pub fn times(&self) -> usize {
        self.down.times()
    }

    pub fn clear(&mut self) {
        self.fine.fill(0.0);
        self.down.clear();
        (self.was, self.low) = (0.0, 0.0);
        self.filters.iter_mut().for_each(Two::clear);
        self.idle = u32::MAX;
    }

    pub fn settle(&mut self) {
        self.down.settle();
        settle(std::slice::from_mut(&mut self.low));
        self.filters.iter_mut().for_each(Two::settle);
    }

    /// Add what is in it to `out`, and empty it. `rings` is whether anything
    /// was put there.
    pub fn out(&mut self, out: &mut [f32], rings: bool) {
        // As long as its filters ring.
        const LONG: u32 = 12_000;
        self.idle = match rings {
            true => 0,
            false => self.idle.saturating_add(out.len() as u32),
        };
        if self.idle > LONG * self.times() as u32 {
            return;
        }
        let fine = &mut self.fine[..out.len() * self.down.times()];
        match self.kind {
            // How far it has got to is held on a plate and leaks away.
            Kind::Reed => {
                for x in fine.iter_mut() {
                    self.low += self.by * (*x - self.low);
                    *x -= self.low;
                }
            }
            // A coil hears what changes.
            _ => {
                for x in fine.iter_mut() {
                    let now = *x;
                    *x = now - self.was;
                    self.was = now;
                }
            }
        }
        let mut y = [0.0f32; TICK];
        let y = &mut y[..out.len()];
        self.down.run(fine, y);
        fine.fill(0.0);
        for f in &mut self.filters {
            f.run(y);
        }
        for (out, y) in out.iter_mut().zip(y) {
            *out += *y;
        }
    }
}

/// The preamp's two tone controls: what each is, from where, and how steeply.
const SHELVES: [(FilterMode, f32, f32); 2] = [
    (FilterMode::LowShelf, 160.0, 0.6),
    (FilterMode::HighShelf, 2_200.0, 0.6),
];

/// How the preamp leans at `hz`, in dB, for whoever draws it.
pub fn lean(v: &Values, hz: f32) -> f32 {
    const RATE: f32 = 96_000.0;
    let lifts = [v.get(p::BASS), v.get(p::TREBLE)];
    let each = SHELVES.iter().zip(lifts);
    each.map(|(&(mode, at, q), db)| Two::new(mode, RATE, at, q, db).level(hz, RATE))
        .sum()
}

/// What a tremolo does to either side as it goes round.
#[derive(Clone, Copy, Debug)]
pub struct Trembles {
    pans: bool,
    hard: f32,
    level: f32,
}

impl Trembles {
    pub fn new(v: &Values) -> Self {
        // From a sine to a square with round corners, as a lamp that takes a
        // moment makes of one.
        let hard = 1.0 + 7.0 * v.part(p::SQUARE).powi(2);
        Trembles {
            pans: v.pick(p::TREMOLO) == 1,
            hard,
            level: (1.0 + hard * hard).sqrt() / hard,
        }
    }

    /// How loud the left and the right are, `round` turns into it and so deep:
    /// from one side to the other and back, as loud everywhere, or both up and
    /// down.
    #[inline(always)]
    pub fn at(&self, round: f32, deep: f32) -> [f32; 2] {
        let x = (round * std::f32::consts::TAU).sin() * self.hard;
        let x = x / (1.0 + x * x).sqrt() * self.level;
        match self.pans {
            true => {
                let at = std::f32::consts::FRAC_PI_4 * (1.0 + deep * x);
                [
                    at.cos() * std::f32::consts::SQRT_2,
                    at.sin() * std::f32::consts::SQRT_2,
                ]
            }
            false => [1.0 - deep * 0.5 * (1.0 - x); 2],
        }
    }
}

/// Where in the list of machines each of
/// [`EFFECTS`](super::params::EFFECTS) is.
const MACHINES: [&str; 6] = [
    "Off",
    "Phaser",
    "Juno Chorus",
    "Dimension",
    "String Ensemble",
    "BBD Flanger",
];

pub struct Chain {
    rate: f32,
    bass: Two,
    treble: Two,
    /// In dB.
    lift: [Glide; 2],
    lifted: [f32; 2],
    valve: Valve,
    drive: Glide,
    /// How far round the tremolo is, and how deep it goes now.
    round: f64,
    deep: Glide,
    /// Each side's part of it, for whoever looks.
    pub sides: [f32; 2],
    fx: Effect,
    /// What stands still, which the phaser makes some of, is kept out of what
    /// comes after it.
    stands: [Two; 2],
    effect: usize,
    machines: [usize; 6],
    amp: Amp,
    volume: Glide,
    /// What the whole of it is turned down by.
    trim: f32,
}

impl Chain {
    pub fn new(rate: f32) -> Self {
        let mut fx = Effect::new();
        fx.prepare(rate, Quality::Good);
        let machines = MACHINES.map(|name| MODELS.iter().position(|m| m.name == name).unwrap_or(0));
        Chain {
            rate,
            bass: Two::default(),
            treble: Two::default(),
            lift: [Glide::at(0.0); 2],
            lifted: [f32::NAN; 2],
            valve: Valve::new(rate),
            drive: Glide::at(0.0),
            round: 0.0,
            deep: Glide::at(0.0),
            sides: [1.0; 2],
            fx,
            stands: [Two::new(FilterMode::HighPass, rate, 12.0, 0.7, 0.0); 2],
            effect: 0,
            machines,
            amp: Amp::new(rate),
            volume: Glide::at(1.0),
            trim: 1.0,
        }
    }

    pub fn clear(&mut self) {
        self.bass.clear();
        self.treble.clear();
        self.valve.clear();
        self.round = 0.0;
        self.fx.reset();
        self.stands.iter_mut().for_each(Two::clear);
        self.amp.clear();
        for g in &mut self.lift {
            g.arrive();
        }
        self.drive.arrive();
        self.deep.arrive();
        self.volume.arrive();
    }

    pub fn settle(&mut self) {
        self.bass.settle();
        self.treble.settle();
        self.valve.settle();
        self.stands.iter_mut().for_each(Two::settle);
    }

    /// Everything as the parameters are, there in `over` samples.
    pub fn set(&mut self, v: &Values, over: u32) {
        self.lift[0].go(v.get(p::BASS), over);
        self.lift[1].go(v.get(p::TREBLE), over);
        self.drive.go(v.part(p::DRIVE), over);
        let deep = if v.on(p::TREMOLO) {
            v.part(p::DEPTH)
        } else {
            0.0
        };
        self.deep.go(deep, over);
        self.trim = match v.pick(p::KIND) {
            0 => 0.255,
            1 => 0.185,
            _ => 0.25,
        };
        self.volume.go(db2lin(v.get(p::VOLUME)) * self.trim, over);
        let effect = v.pick(p::EFFECT).min(5);
        if effect != self.effect {
            self.effect = effect;
            self.fx.set_model(self.machines[effect]);
            self.stands.iter_mut().for_each(Two::clear);
        }
        let (speed, much, mix) = (v.get(p::SPEED), v.get(p::AMOUNT), v.get(p::MIX));
        let knobs: &[(usize, f32)] = match effect {
            1 => &[(3, speed), (4, much), (2, 1.0), (6, mix)],
            // Its rate is one of two, or both; its depth is how much of it.
            2 => &[(0, f32::from(speed > 0.7)), (1, mix), (2, 0.0)],
            3 => &[(0, (much * 0.0399).floor()), (1, mix), (2, 0.0)],
            4 => &[
                (0, much),
                (1, much),
                (2, speed.clamp(0.2, 2.0)),
                (4, mix),
                (6, 0.0),
            ],
            5 => &[(1, much), (2, speed.min(5.0)), (4, mix), (5, 0.0)],
            _ => &[],
        };
        for &(k, x) in knobs {
            self.fx.set_knob(k, x);
        }
        let kind = v.pick(p::AMP);
        self.amp.set(Rig {
            pedals: NO_PEDALS,
            amp: Knobs {
                kind,
                gain: if kind > 0 { v.part(p::GAIN) } else { 0.0 },
                bass: 0.5,
                middle: 0.5,
                treble: 0.5,
                presence: 0.4,
                depth: 0.4,
                master: 0.4,
                sag: 1.0,
            },
            mic: Mic {
                cabinet: v.pick(p::CABINET),
                edge: v.part(p::EDGE),
                far: v.part(p::FAR),
                other: 0.0,
                loose: amp::loose(kind),
            },
            clean: 0.0,
        });
    }

    /// Once a tick, before it.
    pub fn tick(&mut self) {
        let lift = [
            self.lift[0].skip(TICK as u32),
            self.lift[1].skip(TICK as u32),
        ];
        if lift != self.lifted {
            self.lifted = lift;
            for (two, (n, lift)) in [&mut self.bass, &mut self.treble]
                .into_iter()
                .zip(lift.into_iter().enumerate())
            {
                let (mode, hz, q) = SHELVES[n];
                two.set(mode, self.rate, hz, q, lift);
            }
        }
        let drive = self.drive.skip(TICK as u32);
        self.valve.set(drive);
    }

    /// `l` holds it all, and is one side of it when it is done.
    pub fn run(&mut self, v: &Values, l: &mut [f32], r: &mut [f32]) {
        self.bass.run(l);
        self.treble.run(l);
        self.valve.run(l);
        self.tremble(v, l, r);
        if self.effect > 0 {
            self.fx.process(l, r);
            self.stands[0].run(l);
            self.stands[1].run(r);
        }
        if self.amp.on() {
            self.amp.run(l, r, None);
        }
        for (l, r) in l.iter_mut().zip(r) {
            let g = self.volume.next();
            *l *= g;
            *r *= g;
        }
    }

    /// The tremolo.
    fn tremble(&mut self, v: &Values, l: &mut [f32], r: &mut [f32]) {
        let still = self.deep.still() && self.deep.now() == 0.0;
        if still {
            r.copy_from_slice(l);
            self.sides = [1.0; 2];
            return;
        }
        let shape = Trembles::new(v);
        let step = f64::from(v.get(p::RATE)) / f64::from(self.rate);
        for (l, r) in l.iter_mut().zip(r) {
            let round = self.round as f32;
            self.round += step;
            self.round -= self.round.floor();
            self.sides = shape.at(round, self.deep.next());
            let y = *l;
            *l = y * self.sides[0];
            *r = y * self.sides[1];
        }
    }
}

/// None of a guitar's.
const NO_PEDALS: Pedals = Pedals {
    gate: 0.0,
    shuts: 0.0,
    under: 0.0,
    wah: 0,
    treadle: 0.0,
    boost: 0.0,
    tight: 0.0,
    dirt: 0,
    much: 0.0,
    tone: 0.5,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_is_there() {
        let c = Chain::new(48_000.0);
        assert!(c.machines[1..].iter().all(|m| *m > 0), "{:?}", c.machines);
    }
}
