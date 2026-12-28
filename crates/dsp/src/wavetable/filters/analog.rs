//! **The machines**, eight at a time.
//!
//! They are the circuits of [`crate::analog::filters`], solved by the very code
//! that solves them there. What is left out is what is round them: a unit's own
//! spread, its hiss, and the coupling capacitor at its output (the instrument has
//! one of its own). Something is added: the bass that a ladder loses as its
//! resonance comes can be put back ([`makes_up`]).

use super::{Keeps, Kind, Work, LAST};
use crate::analog::filters::{Body, Circuit, Numbers, Paper, Turn, ALL};
use crate::parts::wide::Eight;

/// How much louder a filter with four poles in a row is made for the bass that
/// its feedback `k` takes away, at a *Bass* of `c`.
pub fn makes_up(c: f32, k: f32, kind: Kind) -> f32 {
    1.0 + c * k * taken(kind)
}

/// How much of its bass a unit of feedback takes, as far as it is put back.
fn taken(kind: Kind) -> f32 {
    match kind {
        Kind::DiodeLadder => 0.1,
        _ => 0.5,
    }
}

#[inline(always)]
pub fn run<E: Eight>(paper: &Paper, kind: Kind, w: &mut Work<'_>, keeps: &mut Keeps) {
    let bass = kind.model().is_some_and(|m| m.keeps_bass);
    let bass = bass.then(|| taken(kind));
    match &paper.body {
        Body::Cascade(c) => through::<E, _>(&mut c.turned(&mut All), paper, bass, w, keeps),
        Body::Diode(d) => {
            // Its coupling capacitor stays where it is: the cutoff's tangent has
            // nothing to say about it.
            let mut d = d.turned(&mut All);
            d.gh = E::all(COUPLING);
            through::<E, _>(&mut d, paper, bass, w, keeps);
        }
        Body::Key(k) => through::<E, _>(&mut k.turned(&mut All), paper, bass, w, keeps),
        Body::Svf(s) => through::<E, _>(&mut s.turned(&mut All), paper, bass, w, keeps),
        // None of the kinds is one: it wants a lamp.
        Body::Gate(_) => {}
    }
}

/// `tan(π · 50 Hz / 96 kHz)`: at another rate it is another frequency, as low.
const COUPLING: f32 = 0.001_636_2;

#[inline(always)]
fn through<E: Eight, C: Circuit<E>>(
    c: &mut C,
    paper: &Paper,
    bass: Option<f32>,
    w: &mut Work<'_>,
    keeps: &mut Keeps,
) {
    c.remembered(&mut Take(keeps, 0));
    let (none, half) = (E::all(0.0), E::all(0.5));
    let mut last = keeps[LAST].get::<E>();
    for t in w.from..w.to {
        // A circuit wants it half way here from the sample before; one that has
        // only just begun was there already.
        let now = w.g[t].get::<E>();
        let g = half * (last.or(now, none, last) + now);
        last = now;
        let k = w.resonance.at::<E>(t).within(0.0, 1.0) * E::all(paper.k_top);
        let mut y = c.tick::<ALL>(w.x[t].get::<E>(), g, k);
        if let Some(taken) = bass {
            // It is put back after the curves, which are none the wiser.
            y = y * (E::all(1.0) + w.character.at::<E>(t) * k * E::all(taken));
        }
        w.x[t].set(y);
    }
    keeps[LAST].set(last);
    c.remembered(&mut Put(keeps, 0));
}

/// A number for all eight.
struct All;

impl<E: Eight> Turn<f32, E> for All {
    #[inline(always)]
    fn one(&mut self, x: f32) -> E {
        E::all(x)
    }
}

/// What was kept, row after row.
struct Take<'a>(&'a Keeps, usize);
/// And back to where it is kept.
struct Put<'a>(&'a mut Keeps, usize);

impl<E: Eight> Turn<E, E> for Take<'_> {
    #[inline(always)]
    fn one(&mut self, _: E) -> E {
        self.1 += 1;
        self.0[self.1 - 1].get()
    }
}

impl<E: Eight> Turn<E, E> for Put<'_> {
    #[inline(always)]
    fn one(&mut self, x: E) -> E {
        self.1 += 1;
        self.0[self.1 - 1].set(x);
        x
    }
}
