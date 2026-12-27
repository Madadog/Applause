//! **What stands between the guitar and whoever listens**: the [pedals]
//! (super::pedals), the [amplifier](super::amp) and the [cabinet](super::cab),
//! one after another, a whole one of them for either side, so that two players
//! hard left and right have an amplifier each.
//!
//! With one player both sides are the same, and the same sum is not done twice:
//! it is told by looking.

use super::amp::{self, Knobs, Plain, Valves};
use super::cab::{Cab, Mic};
use super::course::TICK;
use super::finer::{share, times, Fine, Finer, Pair, MOST};
use super::pedals::{Dirt, Gate, Pedals, Under, Wah};
use crate::parts::wide::{on_path, Eight, Path};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rig {
    pub pedals: Pedals,
    pub amp: Knobs,
    pub mic: Mic,
    /// Everything under so many hertz goes past the pedals and the amplifier,
    /// clean, and is put back after the cabinet; 0 for none of it.
    pub clean: f32,
}

pub struct Chain {
    path: Path,
    rate: f32,
    rig: Option<Rig>,
    gate: Gate,
    under: Under,
    wah: Wah,
    finer: Finer,
    dirt: Dirt,
    valves: Valves,
    plain: Plain,
    cab: Cab,
    split: Split,
}

/// What is under a frequency and what is over it, which together are what it was.
#[derive(Default)]
struct Split {
    share: f32,
    low: [Pair; 2],
    /// How loud what is under it is, and how quickly that is followed.
    loud: Pair,
    follow: [f32; 2],
}

/// What is clean is held to about this, as whoever splits a bass in two does:
/// what is driven is as loud as ever when the string is not.
const HELD: f32 = 0.2;

impl Split {
    fn set(&mut self, hz: f32, rate: f32) {
        self.share = share(hz, rate);
        self.follow = [0.004, 0.12].map(|s| 1.0 - (-1.0 / (s * rate)).exp());
    }

    fn run(&mut self, l: &mut [f32], r: &mut [f32], lows: &mut [Pair]) {
        for (low, (l, r)) in lows.iter_mut().zip(l.iter_mut().zip(r.iter_mut())) {
            let x = [*l, *r];
            let mut v = x;
            for pole in &mut self.low {
                for k in 0..2 {
                    pole[k] += self.share * (v[k] - pole[k]);
                }
                v = *pole;
            }
            for k in 0..2 {
                let a = v[k].abs();
                let up = a > self.loud[k];
                self.loud[k] += self.follow[usize::from(!up)] * (a - self.loud[k]);
                low[k] = v[k] * 2.0 * HELD / (HELD + self.loud[k]);
            }
            [*l, *r] = [x[0] - v[0], x[1] - v[1]];
        }
        self.low.iter_mut().for_each(|x| super::finer::settle(x));
        super::finer::settle(&mut self.loud);
    }
}

impl Chain {
    pub fn new(rate: f32) -> Self {
        let fine = rate * times(rate) as f32;
        Chain {
            path: Path::best(),
            rate,
            rig: None,
            gate: Gate::new(rate),
            under: Under::new(rate),
            wah: Wah::new(rate),
            finer: Finer::new(rate),
            dirt: Dirt::new(fine),
            valves: Valves::new(fine),
            plain: Plain::new(fine),
            cab: Cab::new(rate),
            split: Split::default(),
        }
    }

    pub fn set(&mut self, rig: Rig) {
        if self.rig == Some(rig) {
            return;
        }
        self.rig = Some(rig);
        self.gate.set(&rig.pedals);
        self.dirt.set(&rig.pedals);
        match rig.amp.kind {
            0 => self.plain.set(rig.amp.gain),
            _ => self.valves.set(rig.amp),
        }
        self.cab.set(Mic {
            loose: amp::loose(rig.amp.kind),
            ..rig.mic
        });
        self.split.set(rig.clean.max(20.0), self.rate);
    }

    pub fn clear(&mut self) {
        self.gate.clear();
        self.under.clear();
        self.wah.clear();
        self.finer.clear();
        self.dirt.clear();
        self.valves.clear();
        self.plain.clear();
        self.cab.clear();
        (self.split.low, self.split.loud) = Default::default();
    }

    /// Whether it does anything.
    pub fn on(&self) -> bool {
        self.rig.is_some_and(|r| {
            let p = &r.pedals;
            let pedals = p.bend() || p.gate > 0.0 || p.under > 0.0 || p.wah > 0;
            self.cab.on() || r.amp.kind > 0 || r.amp.gain > 0.0 || pedals
        })
    }

    /// `treadle`, if a hand or a foot is on it, is where the wah is.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], treadle: Option<f32>) {
        let Some(rig) = self.rig else { return };
        let n = l.len();
        let p = &rig.pedals;
        let mut lows = [[0.0f32; 2]; TICK];
        if rig.clean > 0.0 {
            self.split.run(l, r, &mut lows[..n]);
        }
        let mut gains = [[1.0f32; 2]; TICK];
        let gated = self.gate.on();
        if gated {
            self.gate.hear(l, r, &mut gains[..n]);
            shut(l, r, &gains);
        }
        if p.under > 0.0 {
            self.under.run(p.under, l, r);
        }
        if p.wah > 0 || treadle.is_some() {
            let at = treadle.unwrap_or(p.treadle);
            self.wah.run(p.wah == 2 && treadle.is_none(), at, l, r);
        }
        let (valves, curve) = (rig.amp.kind > 0, rig.amp.gain > 0.0);
        if valves || curve || p.bend() {
            #[inline(always)]
            fn work<E: Eight>(chain: &mut Chain, rig: Rig, l: &mut [f32], r: &mut [f32]) {
                chain.bend::<E>(rig, l, r);
            }
            let (path, chain) = (self.path, &mut *self);
            let (a, b) = (&mut *l, &mut *r);
            on_path!(
                path,
                work(chain: &mut Chain, rig: Rig, a: &mut [f32], b: &mut [f32])
            );
        }
        if gated {
            shut(l, r, &gains);
        }
        self.cab.run(l, r);
        if rig.clean > 0.0 {
            for (low, (l, r)) in lows.iter().zip(l.iter_mut().zip(r.iter_mut())) {
                *l += low[0];
                *r += low[1];
            }
        }
    }

    /// What there is that bends, at a rate that is high enough for it.
    #[inline(always)]
    fn bend<E: Eight>(&mut self, rig: Rig, l: &mut [f32], r: &mut [f32]) {
        let mut fine: Fine = [[0.0; 2]; MOST * TICK];
        self.finer.up(l, r, &mut fine);
        let x = &mut fine[..self.finer.many(l.len())];
        if rig.pedals.bend() {
            self.dirt.run::<E>(x);
        }
        if rig.amp.kind > 0 {
            self.valves.run::<E>(x);
        } else if rig.amp.gain > 0.0 {
            self.plain.run(x);
        }
        self.finer.down(&fine, l, r);
    }
}

fn shut(l: &mut [f32], r: &mut [f32], gains: &[Pair]) {
    for (g, (l, r)) in gains.iter().zip(l.iter_mut().zip(r.iter_mut())) {
        *l *= g[0];
        *r *= g[1];
    }
}
