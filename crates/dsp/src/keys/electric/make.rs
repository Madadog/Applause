//! **How each key is built**: what swings, at which frequencies and for how
//! long, and what strikes it.
//!
//! * A **tine** is a wire held at one end. It swings as a whole at the note, and
//!   in pieces at 6.3, 17.5 and 34 times it if it were bare (Euler and Bernoulli's
//!   beam); the spring that tunes it moves those a little, differently on every
//!   key. Beside it is a heavy bar tuned near it, with which it shares what it
//!   has: some of the note goes quickly and the rest stays.
//! * A **reed** is a tongue of steel with a lump of solder at the end, which
//!   puts the ways it swings in pieces further up. It has nobody to share with
//!   and is over sooner.
//! * A **string** is pushed up at one end by a tangent under the key and stays
//!   pushed as long as the key is down. The step runs along it and back, and is
//!   heard by one or two pickups on its way. Let go, the rest of the string is
//!   part of it again, and that is wrapped in yarn.
//!
//! What strikes a tine or a reed is a hammer with a tip that gives, harder the
//! more it is pressed in: `force = stiffness × depth^2.5`. How long it stays, and
//! so how bright the note is, follows from that and from how fast it came: a
//! hammer three times as fast is off again in six tenths of the time.
//!
//! How far everything swings, how long it rings and how wide the tips are is
//! set, by round numbers over the keyboard, to what is written about these
//! instruments; none of it is measured off one.

use super::bank::{Eight, MOST};
use super::params::param as p;
use super::pickup::Kind;
use crate::keys::knobs::Values;

/// The middle of the keyboard, for everything that is said to be so much there
/// and more or less elsewhere.
const MIDDLE: f32 = 60.0;
/// How fast the hardest blow is, in mm a second.
pub const FASTEST: f32 = 3000.0;
/// Nothing rings above this: it would be folded at 44.1 kHz.
const TOP: f64 = 18_000.0;

/// Doubles every so many keys.
fn every(key: f32, keys: f32) -> f32 {
    ((key - MIDDLE) / keys).exp2()
}

/// From −1 to 1, the same for one key and one question for ever.
fn chance(key: u8, what: u32) -> f32 {
    let mut x = (u32::from(key) << 8 | what).wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    (x ^ (x >> 16)) as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// How far the tuner has pulled `key` off equal temperament, in cents, with the
/// stretch all the way up: 15 flat four and a half octaves down from E7, where
/// it is 26 sharp, as these instruments were tuned by their makers.
pub fn stretched(key: f32) -> f32 {
    let x = (key - MIDDLE) / 40.0;
    6.0 * x + 20.0 * x * x * x
}

/// One key of an instrument.
#[derive(Clone, Copy, Debug)]
pub struct Make {
    pub kind: Kind,
    pub key: u8,
    pub hz: f64,
    /// How much room it has at its pickup, against the middle key.
    pub room: f32,
    /// What makes it as loud as the others.
    pub loud: f32,
    /// How far this key's own pickup is from where they are all said to be:
    /// aside, and as so many times as wide.
    pub aside: f32,
    pub wide: f32,
    /// Where it is struck, from the held end.
    strike: f64,
    /// The mass of what swings, in hammers.
    mass: f64,
    ring: f32,
    bell: f32,
    bar: f32,
    /// The two tones of a tine and its bar are so many hertz apart.
    apart: f64,
    tangled: f32,
    /// How long the damper lets it ring.
    damper: f32,
    /// How stiff the tip of the hammer is; or how long the tangent takes, going
    /// half as fast as it can, in seconds.
    pub stiff: f32,
    modes: usize,
    pickups: usize,
    /// How far along a string the first pickup is.
    along: f64,
}

/// How far it is, for a pickup's position out of one.
pub fn along(position: f32) -> f64 {
    f64::from(0.06 + 0.4 * position)
}
/// And how much further the second.
pub const APART: f64 = 0.17;

/// Where along a tine or a reed the hammer lands, for the strike point out of
/// one.
pub fn struck(point: f32) -> f64 {
    f64::from(0.1 + 0.36 * point.clamp(0.0, 1.0))
}

/// One way it swings.
struct Mode {
    hz: f64,
    seconds: f64,
    ear: f64,
    feel: f64,
    /// Against the first.
    push: f64,
}

/// βL of a beam held at one end.
const BEAM: [f64; 4] = [1.875_104, 4.694_091, 7.854_757, 10.995_541];

/// How far a beam held at one end is out at `x` along it, against its tip, in
/// way `n`.
pub fn bent(n: usize, x: f64) -> f64 {
    let b = BEAM[n];
    let a = (b.cosh() + b.cos()) / (b.sinh() + b.sin());
    let at = |x: f64| (b * x).cosh() - (b * x).cos() - a * ((b * x).sinh() - (b * x).sin());
    at(x) / at(1.0)
}

/// How steeply the tip of a hammer pushes back.
pub const TIP: f64 = 2.5;

impl Make {
    /// `rate` is the one it is stepped at.
    pub fn new(key: u8, v: &Values, rate: f64) -> Make {
        let kind = Kind::at(v.get(p::KIND));
        let at = f32::from(key);
        // Beyond the ends of the longest keyboards they are built like the
        // last key.
        let built = at.clamp(21.0, 108.0);
        let age = v.part(p::AGE);
        let odd = |what: u32| age * chance(key, what);
        let cents = v.get(p::TUNE) + v.part(p::STRETCH) * stretched(built) + 7.0 * age * odd(1);
        let hz = 440.0 * ((f64::from(at) - 69.0) / 12.0 + f64::from(cents) / 1200.0).exp2();
        let hardness = (v.part(p::HARDNESS) + 0.18 * odd(2)).clamp(0.0, 1.0);
        let softer = ((0.5 - hardness) * 2.6).exp2();
        let strike = struck(v.part(p::STRIKE) + 0.06 * odd(3));
        // How far it swings at the hardest, in mm; and how long the hammer stays
        // on something that does not give, coming half as fast, in seconds.
        let (far, stays, room, ring) = match kind {
            Kind::Tine => (
                0.85 / every(built, 17.0),
                0.000_9 * softer / every(built, 15.0),
                1.0 / every(built, 44.0),
                (8.0 / every(built, 20.0)).min(18.0),
            ),
            Kind::Reed => (
                0.62 / every(built, 26.0),
                0.001_05 * softer / every(built, 16.0),
                1.0 / every(built, 44.0),
                (3.2 / every(built, 17.0)).min(8.0),
            ),
            Kind::String => (
                1.0,
                0.000_8 * softer / every(built, 36.0),
                1.5,
                (3.0 / every(built, 24.0)).min(6.0),
            ),
        };
        let ring = ring * v.get(p::DECAY) * (0.7 * odd(4)).exp2();
        let w = std::f64::consts::TAU * hz;
        // The hammer leaves with about what it came with: that push has to move
        // it so far.
        let mass = bent(0, strike) * 1.8 * f64::from(FASTEST) / (f64::from(far) * w);
        // As loud a key up as a key down, near enough, for as hard a blow.
        let shrill = if kind == Kind::Tine {
            1.0
        } else {
            every(built, 60.0)
        };
        // Into the preamp at a quarter of what it takes, struck as one does.
        let level = match kind {
            Kind::Tine => 0.134,
            Kind::Reed => 0.2,
            Kind::String => 0.125,
        };
        let even = level * shrill * (far / room / 0.85).powf(-0.75) * (0.3 * odd(5)).exp2();
        let slope = match kind {
            // What comes out of a coil grows with the frequency, and is
            // divided by it again; the capacitor's does, up to where its
            // resistor leaves off.
            Kind::Reed => (1.0 + (REED_FROM / hz as f32).powi(2)).sqrt(),
            _ => (rate / w) as f32,
        };
        let mut make = Make {
            kind,
            key,
            hz,
            room,
            loud: even * slope,
            aside: 0.3 * odd(6),
            wide: (0.4 * odd(7)).exp2(),
            strike,
            mass,
            ring,
            bell: v.part(p::BELL) * odd(8).exp2(),
            bar: v.part(p::BAR),
            apart: f64::from(0.12 + 0.5 * age * (1.0 + chance(key, 9))),
            tangled: chance(key, 10),
            damper: v.get(p::RELEASE),
            stiff: 0.0,
            modes: 8,
            pickups: v.pick(p::PICKUPS),
            along: along(v.part(p::POSITION)),
        };
        make.stiff = match kind {
            Kind::String => stays,
            _ => make.tip(f64::from(stays), rate) as f32,
        };
        if kind == Kind::String {
            make.modes = ((11_000.0 / hz) as usize).clamp(1, MOST);
        }
        make
    }

    /// How stiff a tip that stays for `stays` seconds is, coming half as fast as
    /// the fastest, but never so stiff that `rate` could not follow it.
    fn tip(&self, stays: f64, rate: f64) -> f64 {
        let v = 0.5 * f64::from(FASTEST);
        // 2√π Γ(1 + 1/3.5) / Γ(1/2 + 1/3.5).
        const SHAPE: f64 = 2.705;
        let deep = stays * v / SHAPE;
        let stiff = (TIP + 1.0) / 2.0 * v * v / deep.powf(TIP + 1.0);
        // How much what is struck gives, all the ways it can swing.
        let gives: f64 = (0..4).map(|n| bent(n, self.strike).powi(2)).sum();
        let deepest = deep * 2f64.powf(2.0 / (TIP + 1.0));
        let most = 0.6 * rate * rate / (TIP * deepest.powf(TIP - 1.0) * (1.0 + gives / self.mass));
        stiff.min(most)
    }

    /// How many ways it swings.
    pub fn modes(&self) -> usize {
        self.modes
    }

    fn mode(&self, n: usize) -> Mode {
        let ring = f64::from(self.ring);
        let up = f64::from(every(f32::from(self.key).clamp(21.0, 108.0), 24.0));
        let none = Mode {
            hz: 0.0,
            seconds: 0.0,
            ear: 0.0,
            feel: 0.0,
            push: 0.0,
        };
        match (self.kind, n) {
            (Kind::String, n) => {
                let k = (n + 1) as f64;
                let stiff = 1.2e-4 * f64::from(every(f32::from(self.key), 14.0));
                let hz = k * self.hz * ((1.0 + stiff * k * k) / (1.0 + stiff)).sqrt();
                Mode {
                    hz,
                    seconds: ring / (1.0 + (hz / 2_600.0).powf(1.4)),
                    // See [`Make::listen`].
                    ear: 0.0,
                    feel: 0.0,
                    push: 2.0 / (k * std::f64::consts::PI),
                }
            }
            // The tine and the tine with its bar.
            (Kind::Tine, 0 | 1) => {
                let bar = f64::from(self.bar) * 0.75;
                let b = bent(0, self.strike);
                let (hz, ring, part) = match n {
                    0 => (self.hz, ring * (1.0 - 0.6 * f64::from(self.bar)), 1.0 - bar),
                    _ => (self.hz - self.apart, ring * 1.25, bar),
                };
                Mode {
                    hz,
                    seconds: ring,
                    ear: part,
                    feel: b * part,
                    push: b,
                }
            }
            (Kind::Tine, 2..=4) => {
                let b = bent(n - 1, self.strike);
                let odd = 1.0 + 0.035 * f64::from(self.tangled);
                let times = [6.75, 17.9, 34.6][n - 2] * odd;
                Mode {
                    hz: self.hz * times,
                    seconds: [1.5, 0.45, 0.16][n - 2] / up * (0.3 + 0.7 * ring / 8.0 * up).min(1.5),
                    ear: [0.6, 0.6, 0.5][n - 2] * f64::from(self.bell),
                    feel: b,
                    push: b,
                }
            }
            // The bar by itself, which nobody tuned.
            (Kind::Tine, 5) => {
                let b = 0.05;
                Mode {
                    hz: self.hz * (3.4 + 0.5 * f64::from(self.tangled)),
                    seconds: 0.5 / up,
                    ear: f64::from(self.bell),
                    feel: 0.0,
                    push: b,
                }
            }
            (Kind::Reed, 0) => {
                let b = bent(0, self.strike);
                Mode {
                    hz: self.hz,
                    seconds: ring,
                    ear: 1.0,
                    feel: b,
                    push: b,
                }
            }
            (Kind::Reed, 1..=3) => {
                let b = bent(n, self.strike);
                let times = [7.3, 20.5, 39.0][n - 1] * (1.0 + 0.03 * f64::from(self.tangled));
                Mode {
                    hz: self.hz * times,
                    seconds: [0.32, 0.12, 0.05][n - 1] / up,
                    ear: [0.7, 0.6, 0.4][n - 1] * f64::from(self.bell),
                    feel: b,
                    push: b,
                }
            }
            _ => none,
        }
    }

    /// Set `bank` to it: everything but where each mode is, which is left as it
    /// was. `bend` is how many times its own pitch it is at, `damped` whether
    /// the damper is on it.
    pub fn put(&self, bank: &mut [Eight], bend: f64, damped: bool, rate: f64) {
        for (at, e) in bank.iter_mut().enumerate() {
            for k in 0..8 {
                let n = at * 8 + k;
                if n >= self.modes {
                    e.none(k);
                    continue;
                }
                let m = self.mode(n);
                // Let go, a string is longer by what the yarn is round.
                let longer = match self.kind == Kind::String && damped {
                    true => 0.94,
                    false => 1.0,
                };
                let hz = m.hz * bend * longer;
                if hz <= 0.0 || hz > TOP {
                    e.none(k);
                    continue;
                }
                let mut seconds = m.seconds;
                if damped {
                    let felt = f64::from(self.damper) / (m.hz / self.hz).powf(0.4);
                    seconds = 1.0 / (1.0 / seconds + 1.0 / felt);
                }
                e.tune(k, hz, seconds, rate);
                // The top ones go before the limit, and not all at once.
                let fade = ((TOP - hz) / 3_000.0).min(1.0);
                e.ear[k] = (m.ear * fade) as f32;
                e.feel[k] = m.feel as f32;
                let w = std::f64::consts::TAU * hz;
                e.blow[k] = (-m.push / (w * self.mass()) / rate) as f32;
            }
        }
        if self.kind == Kind::String {
            self.hear(bank);
        }
    }

    /// Where a string's pickups are: how much of each way it swings is there. It
    /// is worked out from one to the next, so that it can be done while they
    /// are moved.
    pub fn listen(&mut self, bank: &mut [Eight], position: f32) {
        self.along = along(position);
        self.hear(bank);
    }

    fn hear(&self, bank: &mut [Eight]) {
        let (first, second) = match self.pickups {
            0 => (1.4, 0.0),
            1 => (1.0, 1.0),
            _ => (1.0, -1.0),
        };
        let turn = |x: f64| std::f64::consts::PI * x;
        let mut sum = [(first, self.along), (second, self.along + APART)].map(|(much, x)| {
            let (sin, cos) = turn(x).sin_cos();
            // The last sine, this one, and what makes the next of them.
            [0.0, much * sin, 2.0 * cos]
        });
        for ear in bank.iter_mut().flat_map(|e| &mut e.ear) {
            *ear = (sum[0][1] + sum[1][1]) as f32;
            for s in &mut sum {
                (s[0], s[1]) = (s[1], s[2] * s[1] - s[0]);
            }
        }
    }

    fn mass(&self) -> f64 {
        match self.kind {
            // It is not pushed but put.
            Kind::String => 1.0,
            _ => self.mass,
        }
    }
}

/// Under this a reed's pickup hears how fast, and over it how far.
pub const REED_FROM: f32 = 900.0;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::electric::params::TABLE;

    #[test]
    fn a_beam_swings_as_the_books_have_it() {
        // In its second way it is still at 0.783 of its length.
        assert!(bent(1, 0.783).abs() < 0.01, "{}", bent(1, 0.783));
        assert!((bent(0, 0.5) - 0.3395).abs() < 1e-3, "{}", bent(0, 0.5));
        for n in 0..4 {
            assert!(bent(n, 0.0).abs() < 1e-12);
        }
    }

    #[test]
    fn no_blow_is_too_stiff_to_follow() {
        for kind in [0.0, 1.0] {
            for hard in [0.0, 50.0, 100.0] {
                for key in [0, 21, 60, 108, 127] {
                    let mut v = Values::new(&TABLE);
                    v.set(p::KIND, kind);
                    v.set(p::HARDNESS, hard);
                    let m = Make::new(key, &v, 176_400.0);
                    assert!(m.stiff.is_finite() && m.stiff > 0.0, "{m:?}");
                    assert!(m.mass > 0.0 && m.loud.is_finite());
                }
            }
        }
    }
}
