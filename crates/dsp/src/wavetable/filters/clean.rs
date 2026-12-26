//! **The clean ones**: a state-variable filter, solved for each sample as if
//! there were no sample in between (A. Simper), once, or twice in a row.
//!
//! What goes in, the band and the low pass, each times something, is every
//! second-order shape there is. The two in a row of a 24 dB one are the two
//! halves of a Butterworth filter as long as there is no resonance; the
//! resonance then goes to one of them.

use super::{Keeps, Kind, Work};
use crate::parts::wide::{exp2, Eight};

/// How damped it is at a resonance of `r`: from a Q of a half to one of forty.
const DAMPS: f32 = -6.3;
/// The gain of a peak or a shelf, either way, in octaves of level.
const GAINS: f32 = 3.0;
/// The two halves of a Butterworth filter of the fourth order.
const HALVES: [f32; 2] = [0.765_366_9, 1.847_759];

#[inline(always)]
pub fn run<E: Eight>(kind: Kind, w: &mut Work<'_>, keeps: &mut Keeps) {
    match kind {
        Kind::Low12 => once::<E, 0>(w, keeps),
        Kind::Low24 => twice::<E, 0>(w, keeps),
        Kind::High12 => once::<E, 1>(w, keeps),
        Kind::High24 => twice::<E, 1>(w, keeps),
        Kind::Band12 => once::<E, 2>(w, keeps),
        Kind::Band24 => twice::<E, 2>(w, keeps),
        Kind::Notch => once::<E, 3>(w, keeps),
        Kind::Peak => once::<E, 4>(w, keeps),
        Kind::LowShelf => once::<E, 5>(w, keeps),
        Kind::HighShelf => once::<E, 6>(w, keeps),
        _ => once::<E, 7>(w, keeps),
    }
}

/// Two integrators.
#[derive(Clone, Copy)]
struct Two<E>(E, E);

impl<E: Eight> Two<E> {
    /// The band and the low pass of `x`.
    #[inline(always)]
    fn step(&mut self, x: E, g: E, k: E) -> (E, E) {
        let a1 = E::all(1.0) / (E::all(1.0) + g * (g + k));
        let v3 = x - self.1;
        let band = (self.0 + g * v3) * a1;
        let low = self.1 + g * band;
        self.0 = band + band - self.0;
        self.1 = low + low - self.1;
        (band, low)
    }
}

/// The square root of the gain of a peak or a shelf.
#[inline(always)]
fn gain<E: Eight>(c: E) -> E {
    exp2((c - E::all(0.5)) * E::all(GAINS))
}

#[inline(always)]
fn once<E: Eight, const SHAPE: u8>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let one = E::all(1.0);
    let mut two = Two(keeps[0].get::<E>(), keeps[1].get::<E>());
    // How damped it is goes straight between two looks, as the rest does.
    let at = |t: usize| exp2(w.resonance.before(t).get::<E>() * E::all(DAMPS) + one);
    let k = super::Way::new(at(w.from), at(w.to), w.from, w.to);
    for t in w.from..w.to {
        let (x, mut g, mut k) = (w.x[t].get::<E>(), w.g[t].get::<E>(), k.at::<E>(t));
        let c = w.character.at::<E>(t);
        let y = match SHAPE {
            0 => two.step(x, g, k).1,
            1 => {
                let (band, low) = two.step(x, g, k);
                x - k * band - low
            }
            2 => k * two.step(x, g, k).0,
            3 => x - k * two.step(x, g, k).0,
            4 => {
                let a = gain::<E>(c);
                k = k / a;
                x + k * (a * a - one) * two.step(x, g, k).0
            }
            5 => {
                let a = gain::<E>(c);
                g = g / a.sqrt();
                k = k.most(E::all(0.5));
                let (band, low) = two.step(x, g, k);
                x + k * (a - one) * band + (a * a - one) * low
            }
            6 => {
                let a = gain::<E>(c);
                g = g * a.sqrt();
                k = k.most(E::all(0.5));
                let (band, low) = two.step(x, g, k);
                a * a * (x - k * band - low) + a * k * band + low
            }
            _ => {
                let (band, low) = two.step(x, g, k);
                let c = c + c;
                let (left, right) = ((one - c).most(E::all(0.0)), (c - one).most(E::all(0.0)));
                let high = x - k * band - low;
                low * left + k * band * (one - left - right) + high * right
            }
        };
        w.x[t].set(y);
    }
    keeps[0].set(two.0);
    keeps[1].set(two.1);
}

#[inline(always)]
fn twice<E: Eight, const SHAPE: u8>(w: &mut Work<'_>, keeps: &mut Keeps) {
    let mut first = Two(keeps[0].get::<E>(), keeps[1].get::<E>());
    let mut second = Two(keeps[2].get::<E>(), keeps[3].get::<E>());
    let at = |t: usize| {
        let k = exp2(w.resonance.before(t).get::<E>() * E::all(DAMPS + 1.0));
        k * E::all(if SHAPE == 2 { 1.6 } else { HALVES[0] })
    };
    let k = super::Way::new(at(w.from), at(w.to), w.from, w.to);
    for t in w.from..w.to {
        let (x, g, k) = (w.x[t].get::<E>(), w.g[t].get::<E>(), k.at::<E>(t));
        let calm = E::all(if SHAPE == 2 { 1.6 } else { HALVES[1] });
        let y = match SHAPE {
            0 => second.step(first.step(x, g, calm).1, g, k).1,
            1 => {
                let (band, low) = first.step(x, g, calm);
                let x = x - calm * band - low;
                let (band, low) = second.step(x, g, k);
                x - k * band - low
            }
            _ => k * second.step(calm * first.step(x, g, calm).0, g, k).0,
        };
        w.x[t].set(y);
    }
    keeps[0].set(first.0);
    keeps[1].set(first.1);
    keeps[2].set(second.0);
    keeps[3].set(second.1);
}

/// How much of a wave at `r` times the cutoff gets through.
pub fn response(kind: Kind, r: f64, resonance: f32, character: f32) -> f64 {
    // With s = jr, everything over s² + ks + 1.
    let part = |k: f64, [x0, x1, x2]: [f64; 3], r: f64| {
        let over = ((1.0 - r * r).powi(2) + (k * r).powi(2)).sqrt();
        ((x0 - x2 * r * r).powi(2) + (x1 * r).powi(2)).sqrt() / over
    };
    let damps = f64::from(DAMPS) * f64::from(resonance);
    let k = 2.0 * damps.exp2();
    let k2 = ((f64::from(DAMPS) + 1.0) * f64::from(resonance)).exp2();
    let a = ((f64::from(character) - 0.5) * f64::from(GAINS)).exp2();
    let c = 2.0 * f64::from(character);
    match kind {
        Kind::Low12 => part(k, [1.0, 0.0, 0.0], r),
        Kind::High12 => part(k, [0.0, 0.0, 1.0], r),
        Kind::Band12 => part(k, [0.0, k, 0.0], r),
        Kind::Low24 | Kind::High24 => {
            let what = match kind {
                Kind::Low24 => [1.0, 0.0, 0.0],
                _ => [0.0, 0.0, 1.0],
            };
            let [first, second] = HALVES.map(f64::from);
            part(first * k2, what, r) * part(second, what, r)
        }
        Kind::Band24 => {
            let k = 1.6 * k2;
            part(1.6, [0.0, 1.6, 0.0], r) * part(k, [0.0, k, 0.0], r)
        }
        Kind::Notch => part(k, [1.0, 0.0, 1.0], r),
        Kind::Peak => part(k / a, [1.0, k * a, 1.0], r),
        Kind::LowShelf => {
            let k = k.max(0.5);
            part(k, [a * a, k * a, 1.0], r * a.sqrt())
        }
        Kind::HighShelf => {
            let k = k.max(0.5);
            part(k, [1.0, k * a, a * a], r / a.sqrt())
        }
        _ => {
            let (left, right) = ((1.0 - c).max(0.0), (c - 1.0).max(0.0));
            part(k, [left, k * (1.0 - left - right), right], r)
        }
    }
}
