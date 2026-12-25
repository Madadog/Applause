//! **The cabinet and the microphone** in front of it.
//!
//! A loudspeaker for a guitar is not meant to be true. It gives out at five
//! kilohertz, all at once; from one and a half up its paper no longer moves in
//! one piece and adds humps and hollows of its own; and at the bottom it and
//! the air in the box ring together, or, with the back open, what comes out
//! behind takes away what comes out in front. All of that is a filter, and one
//! with no more delay than it has to have, so it is made of some ten of two
//! poles each.
//!
//! The numbers are ranges and shapes as makers print them for speakers of ten,
//! twelve and fifteen inches: where they ring (75 to 85 Hz for twelve), where
//! they are loudest (2 to 4 kHz) and how steeply they stop. The humps between
//! are of that size and in those places, and nobody's in particular. No
//! recording of a cabinet was used.
//!
//! # Where the microphone is
//!
//! Over the middle of the paper it hears the highs and at the edge it does not
//! (a cone beams, and its edge is slow); close to it the lows are lifted, as
//! they are by every microphone that has a direction (Olson 1957: the distance
//! over the wavelength), and from further off the floor is heard too. The second
//! one is a ribbon: no hump at five kilohertz, and less above.

use super::course::TICK;
use super::finer::{settle, share, Pair};
use crate::effects::common::{biquad_coeffs, db2lin, Biquad, FilterMode};

/// One filter of it: what kind, hertz, its Q, and dB.
type Part = (FilterMode, f32, f32, f32);

const HP: FilterMode = FilterMode::HighPass;
const LP: FilterMode = FilterMode::LowPass;
const BELL: FilterMode = FilterMode::Peak;

/// One of them.
pub struct Cabinet {
    pub name: &'static str,
    parts: &'static [Part],
    /// Where it and its box ring, for what that does to an amplifier.
    rings: f32,
}

/// The names, which the parameter needs as a constant; a test holds them to
/// [`CABS`].
pub const CABINETS: &[&str] = &[
    "None",
    "Guitar, open back",
    "Guitar, closed back",
    "Bass",
    "Four of twelve, new",
    "Four of twelve, old",
    "Two of twelve, open",
    "One of ten",
    "Eight of ten, bass",
    "One of fifteen, bass",
];

/// **Permanent order.** The first three that are there were there before there
/// was a microphone to move, and are as they were with it where it rests.
pub static CABS: &[Cabinet] = &[
    Cabinet {
        name: "None",
        parts: &[],
        rings: 0.0,
    },
    Cabinet {
        name: "Guitar, open back",
        parts: &[
            (HP, 82.0, 0.9, 0.0),
            (BELL, 420.0, 0.8, -4.0),
            (BELL, 2600.0, 1.1, 5.0),
            (LP, 4800.0, 0.6, 0.0),
            (LP, 5200.0, 1.1, 0.0),
        ],
        rings: 95.0,
    },
    Cabinet {
        name: "Guitar, closed back",
        parts: &[
            (HP, 70.0, 1.1, 0.0),
            (BELL, 125.0, 1.0, 3.0),
            (BELL, 500.0, 0.8, -3.0),
            (BELL, 2900.0, 1.4, 5.0),
            (LP, 4400.0, 0.6, 0.0),
            (LP, 4900.0, 1.2, 0.0),
        ],
        rings: 115.0,
    },
    Cabinet {
        name: "Bass",
        parts: &[
            (HP, 38.0, 0.8, 0.0),
            (BELL, 90.0, 0.9, 2.5),
            (BELL, 450.0, 0.7, -3.0),
            (BELL, 1500.0, 1.0, 2.0),
            (LP, 3600.0, 0.6, 0.0),
        ],
        rings: 65.0,
    },
    // Loudest at two and a half, and a second hump before it stops.
    Cabinet {
        name: "Four of twelve, new",
        parts: &[
            (HP, 72.0, 1.0, 0.0),
            (BELL, 112.0, 1.2, 4.0),
            (BELL, 390.0, 0.9, -3.5),
            (BELL, 800.0, 2.0, 1.5),
            (BELL, 1500.0, 3.0, -3.0),
            (BELL, 2400.0, 1.3, 6.5),
            (BELL, 3250.0, 4.0, -3.5),
            (BELL, 4300.0, 2.6, 3.5),
            (LP, 5000.0, 1.0, 0.0),
            (LP, 5400.0, 0.6, 0.0),
            (LP, 6200.0, 1.3, 0.0),
        ],
        rings: 110.0,
    },
    // Softer paper: more of it between one and two, and it stops sooner.
    Cabinet {
        name: "Four of twelve, old",
        parts: &[
            (HP, 78.0, 0.9, 0.0),
            (BELL, 120.0, 1.1, 3.0),
            (BELL, 420.0, 0.8, -2.5),
            (BELL, 1250.0, 1.5, 3.0),
            (BELL, 1900.0, 4.0, -2.0),
            (BELL, 2700.0, 1.5, 5.0),
            (BELL, 3600.0, 4.0, -3.0),
            (LP, 4600.0, 1.1, 0.0),
            (LP, 5000.0, 0.7, 0.0),
            (LP, 6000.0, 1.0, 0.0),
        ],
        rings: 115.0,
    },
    Cabinet {
        name: "Two of twelve, open",
        parts: &[
            (HP, 95.0, 0.8, 0.0),
            (BELL, 190.0, 1.2, 2.5),
            (BELL, 480.0, 1.0, -3.0),
            (BELL, 1100.0, 2.0, 1.5),
            (BELL, 2000.0, 1.8, 3.5),
            (BELL, 3100.0, 2.2, 5.0),
            (BELL, 4000.0, 5.0, -3.0),
            (LP, 5200.0, 1.2, 0.0),
            (LP, 6200.0, 0.8, 0.0),
        ],
        rings: 95.0,
    },
    Cabinet {
        name: "One of ten",
        parts: &[
            (HP, 130.0, 0.9, 0.0),
            (BELL, 240.0, 1.4, 3.0),
            (BELL, 650.0, 1.0, -2.0),
            (BELL, 1700.0, 1.5, 4.0),
            (BELL, 2500.0, 4.0, -3.0),
            (BELL, 3700.0, 2.0, 5.0),
            (LP, 5200.0, 1.3, 0.0),
            (LP, 6500.0, 0.8, 0.0),
        ],
        rings: 130.0,
    },
    Cabinet {
        name: "Eight of ten, bass",
        parts: &[
            (HP, 48.0, 0.9, 0.0),
            (BELL, 85.0, 1.0, 3.0),
            (BELL, 380.0, 0.8, -3.0),
            (BELL, 1000.0, 1.4, 2.0),
            (BELL, 2400.0, 1.6, 4.5),
            (BELL, 3300.0, 3.0, -2.0),
            (LP, 4600.0, 1.0, 0.0),
            (LP, 5400.0, 0.7, 0.0),
        ],
        rings: 62.0,
    },
    Cabinet {
        name: "One of fifteen, bass",
        parts: &[
            (HP, 40.0, 1.1, 0.0),
            (BELL, 62.0, 1.1, 3.5),
            (BELL, 300.0, 0.8, -2.5),
            (BELL, 1300.0, 1.3, 3.0),
            (LP, 2600.0, 1.0, 0.0),
            (LP, 3400.0, 0.7, 0.0),
        ],
        rings: 50.0,
    },
];

/// Where the microphone is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mic {
    /// Which of [`CABS`].
    pub cabinet: usize,
    /// From over the middle of the paper to over its edge.
    pub edge: f32,
    /// From a thumb's width away to a step.
    pub far: f32,
    /// How much of the ribbon there is in it.
    pub other: f32,
    /// How far the speaker's resistance is heard through the amplifier.
    pub loose: f32,
}

/// Where it rests: there, it does nothing to the cabinet it is in front of.
pub const EDGE: f32 = 0.35;
pub const FAR: f32 = 0.15;

/// The most filters a cabinet has, and the microphones after it.
const PARTS: usize = 18;
/// The longest way round by the floor, in seconds.
const FLOOR: f32 = 0.0042;

pub struct Cab {
    rate: f32,
    set: Option<Mic>,
    filters: [Biquad; PARTS],
    all: usize,
    ribbon: [Biquad; 3],
    other: f32,
    /// What came a moment ago, for the floor.
    past: Vec<Pair>,
    at: usize,
    late: usize,
    floor: f32,
    dull: f32,
    soft: Pair,
}

impl Cab {
    pub fn new(rate: f32) -> Self {
        Cab {
            rate,
            set: None,
            filters: Default::default(),
            all: 0,
            ribbon: Default::default(),
            other: 0.0,
            past: vec![[0.0; 2]; (FLOOR * rate) as usize + TICK + 2],
            at: 0,
            late: 0,
            floor: 0.0,
            dull: share(2500.0, rate),
            soft: [0.0; 2],
        }
    }

    pub fn on(&self) -> bool {
        self.all > 0
    }

    pub fn clear(&mut self) {
        self.filters.iter_mut().for_each(Biquad::reset);
        self.ribbon.iter_mut().for_each(Biquad::reset);
        self.past.fill([0.0; 2]);
        self.soft = [0.0; 2];
    }

    pub fn set(&mut self, m: Mic) {
        if self.set == Some(m) {
            return;
        }
        let other = self.set.is_none_or(|was| was.cabinet != m.cabinet);
        self.set = Some(m);
        let rate = self.rate;
        let cab = &CABS[m.cabinet.min(CABS.len() - 1)];
        let mut n = 0;
        let mut add = |list: &mut [Biquad; PARTS], (mode, hz, q, db): Part| {
            if hz < 0.45 * rate
                && (db != 0.0
                    || !matches!(
                        mode,
                        FilterMode::Peak | FilterMode::HighShelf | FilterMode::LowShelf
                    ))
            {
                list[n].set(biquad_coeffs(mode, rate, hz, q, db));
                n += 1;
            }
        };
        let f = &mut self.filters;
        if !cab.parts.is_empty() {
            for part in cab.parts {
                add(f, *part);
            }
            // The amplifier pushes harder where the speaker resists it more: where
            // it rings, and from a kilohertz up, where its coil does.
            add(f, (BELL, cab.rings, 1.6, 4.0 * m.loose));
            add(f, (FilterMode::HighShelf, 2200.0, 0.5, 2.5 * m.loose));
            // Off the middle of the paper.
            let off = m.edge - EDGE;
            add(f, (FilterMode::HighShelf, 2600.0, 0.7, -14.0 * off));
            add(f, (BELL, 4600.0, 1.6, -8.0 * off));
            // Further away: the lows as a microphone with a direction has them.
            let off = m.far - FAR;
            add(f, (FilterMode::LowShelf, 220.0, 0.6, -10.0 * off));
        }
        self.all = n;
        self.other = if n > 0 { m.other } else { 0.0 };
        let [a, b, c] = &mut self.ribbon;
        a.set(biquad_coeffs(BELL, rate, 4200.0, 0.8, -6.0));
        b.set(biquad_coeffs(
            FilterMode::HighShelf,
            rate,
            3000.0,
            0.6,
            -5.0,
        ));
        c.set(biquad_coeffs(FilterMode::LowShelf, rate, 260.0, 0.7, 2.5));
        let off = (m.far - FAR).max(0.0) / (1.0 - FAR);
        // The way round by the floor, longer than the way there by this much: less
        // of it the further off it is.
        self.late = ((FLOOR - 0.0018 * off) * rate) as usize;
        self.floor = if n > 0 { 0.5 * off } else { 0.0 };
        if other {
            self.clear();
        }
    }

    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        for f in &mut self.filters[..self.all] {
            f.process(l, r);
        }
        if self.other > 0.0 {
            let n = l.len();
            let (mut a, mut b) = ([0.0f32; TICK], [0.0f32; TICK]);
            a[..n].copy_from_slice(l);
            b[..n].copy_from_slice(r);
            for f in &mut self.ribbon {
                f.process(&mut a[..n], &mut b[..n]);
            }
            let much = self.other;
            for (x, y) in l.iter_mut().zip(&a).chain(r.iter_mut().zip(&b)) {
                *x += much * (y - *x);
            }
        }
        if self.floor > 0.0 {
            let long = self.past.len();
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                self.past[self.at] = [*l, *r];
                let from = (self.at + long - self.late) % long;
                self.at = (self.at + 1) % long;
                let x = self.past[from];
                for k in 0..2 {
                    self.soft[k] += self.dull * (x[k] - self.soft[k]);
                }
                *l += self.floor * self.soft[0];
                *r += self.floor * self.soft[1];
            }
            settle(&mut self.soft);
        }
    }
}

/// How loud it comes out of a cabinet, against what goes in, for a sound that has
/// as much in every octave from 100 Hz to 5 kHz: for a test.
#[cfg(test)]
pub fn through(cabinet: usize, hz: f64, rate: f32) -> f64 {
    let cab = &CABS[cabinet];
    let z = |n: i32| {
        let w = -std::f64::consts::TAU * hz / f64::from(rate) * f64::from(n);
        (w.cos(), w.sin())
    };
    cab.parts
        .iter()
        .map(|&(mode, f, q, db)| {
            let [b0, b1, b2, a1, a2] = biquad_coeffs(mode, rate, f, q, db).map(f64::from);
            let sum = |c: [f64; 3]| {
                let (re, im) = (0..3).fold((0.0, 0.0), |a, n| {
                    let (x, y) = z(n);
                    (a.0 + c[n as usize] * x, a.1 + c[n as usize] * y)
                });
                re.hypot(im)
            };
            20.0 * (sum([b0, b1, b2]) / sum([1.0, a1, a2])).log10()
        })
        .sum()
}

/// What `db` is as a number to multiply by.
pub fn loud(db: f32) -> f32 {
    db2lin(db)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_the_cabinets() {
        let names: Vec<_> = CABS.iter().map(|c| c.name).collect();
        assert_eq!(names, CABINETS);
        for c in CABS {
            assert!(c.parts.len() + 5 <= PARTS, "{}", c.name);
        }
    }
}
