//! **Loudspeakers**, modelled: a cone is a handful of resonances and what lies
//! between them, and so is a telephone.
//!
//! Each is a chain of second-order filters, and what a click makes of it is the
//! response. A cone does not move as one above a kilohertz or so; the lumps
//! that makes are strewn by a dice that always falls the same way. The guitar
//! cabinets are there twice: with the microphone in front of the dust cap,
//! where the top is, and in front of the edge, where there is less of it and
//! the near and the far side of the cone arrive apart.

use super::super::common::{biquad_from, biquad_turn, Biquad, FilterMode};
use super::alike;
use super::shape::{close, Dice};
use super::spaces::RATE;

/// One of them.
pub struct Speaker {
    pub number: u32,
    pub name: &'static str,
    pub about: &'static str,
    /// Below here there is nothing: where, how much it rings there, and how
    /// many times over.
    low: (f32, f32, usize),
    high: (f32, f32, usize),
    /// Where it is louder or softer: how much in dB, and how sharply.
    lumps: &'static [(f32, f32, f32)],
    /// How far the cone breaks up, in dB either way, and from where to where.
    breaks: (f32, f32, f32),
    /// What comes a little later: how many milliseconds, and how loud.
    again: &'static [(f32, f32)],
}

/// How many samples one lasts at most.
const LONG: usize = 6_000;

pub fn all() -> &'static [Speaker] {
    &ALL
}

static ALL: [Speaker; 12] = [
    Speaker {
        number: 0,
        name: "Guitar 1x12, Centre",
        about: "A modelled open-backed cabinet with one 12-inch cone, heard at the dust cap",
        low: (92.0, 1.5, 1),
        high: (5_200.0, 0.9, 2),
        lumps: &[
            (170.0, 2.0, 1.0),
            (430.0, -3.5, 0.9),
            (1_250.0, 1.5, 1.2),
            (2_900.0, 7.0, 1.3),
            (4_300.0, 3.0, 2.5),
        ],
        breaks: (3.5, 900.0, 6_000.0),
        again: &[(1.9, -0.09)],
    },
    Speaker {
        number: 1,
        name: "Guitar 1x12, Edge",
        about: "The same cabinet, heard at the edge of the cone",
        low: (92.0, 1.5, 1),
        high: (3_900.0, 0.75, 2),
        lumps: &[
            (170.0, 3.5, 1.0),
            (430.0, -1.5, 0.9),
            (1_250.0, 0.5, 1.2),
            (2_300.0, 3.5, 1.2),
        ],
        breaks: (4.0, 900.0, 5_000.0),
        again: &[(0.17, 0.42), (2.0, -0.1)],
    },
    Speaker {
        number: 2,
        name: "Guitar 4x12, Centre",
        about: "A modelled closed cabinet with four 12-inch cones, heard at one dust cap",
        low: (78.0, 1.15, 2),
        high: (4_900.0, 0.95, 2),
        lumps: &[
            (125.0, 4.0, 1.4),
            (390.0, -5.0, 0.8),
            (800.0, -1.5, 1.4),
            (2_500.0, 6.0, 1.0),
            (3_700.0, 4.0, 2.2),
        ],
        breaks: (3.0, 1_100.0, 6_000.0),
        again: &[(0.72, 0.16), (1.05, 0.1)],
    },
    Speaker {
        number: 3,
        name: "Guitar 4x12, Edge",
        about: "The same cabinet, heard at the edge of the cone",
        low: (78.0, 1.15, 2),
        high: (3_600.0, 0.75, 2),
        lumps: &[
            (125.0, 5.0, 1.4),
            (390.0, -3.0, 0.8),
            (1_000.0, 1.0, 1.2),
            (2_000.0, 3.0, 1.0),
        ],
        breaks: (3.5, 1_100.0, 5_000.0),
        again: &[(0.2, 0.45), (0.64, 0.2), (1.15, 0.1)],
    },
    Speaker {
        number: 4,
        name: "Practice Amp",
        about: "A modelled 8-inch speaker in a box too small for it",
        low: (165.0, 2.2, 1),
        high: (5_600.0, 1.1, 2),
        lumps: &[
            (330.0, 4.0, 1.6),
            (700.0, -4.0, 1.2),
            (1_700.0, 4.0, 1.8),
            (3_600.0, 7.0, 2.0),
        ],
        breaks: (5.0, 700.0, 7_000.0),
        again: &[(0.62, -0.25), (1.3, 0.12)],
    },
    Speaker {
        number: 5,
        name: "Bass 8x10",
        about: "A modelled closed cabinet with eight 10-inch cones, heard a metre off",
        low: (56.0, 0.85, 1),
        high: (4_000.0, 0.8, 2),
        lumps: &[
            (95.0, 3.0, 1.1),
            (300.0, -2.5, 0.9),
            (720.0, -2.0, 1.3),
            (1_900.0, 4.0, 1.1),
        ],
        breaks: (2.5, 1_200.0, 5_000.0),
        again: &[(0.31, 0.35), (0.83, 0.22), (1.42, 0.14)],
    },
    Speaker {
        number: 10,
        name: "Kitchen Radio",
        about: "A modelled small loudspeaker in a plastic box",
        low: (260.0, 1.6, 2),
        high: (5_200.0, 1.3, 2),
        lumps: &[
            (480.0, 3.0, 2.0),
            (950.0, 5.0, 2.4),
            (1_500.0, -4.0, 2.0),
            (2_600.0, 5.0, 2.6),
        ],
        breaks: (5.0, 600.0, 7_000.0),
        again: &[(0.38, -0.3), (0.81, 0.18)],
    },
    Speaker {
        number: 11,
        name: "Old Wireless",
        about: "A modelled paper cone in a wooden cabinet",
        low: (120.0, 1.4, 1),
        high: (3_100.0, 0.9, 3),
        lumps: &[
            (210.0, 5.0, 2.0),
            (520.0, -3.0, 1.4),
            (1_100.0, 3.0, 1.5),
            (2_200.0, 4.0, 2.0),
        ],
        breaks: (4.0, 500.0, 4_000.0),
        again: &[(0.9, 0.3), (1.9, -0.18), (3.1, 0.1)],
    },
    Speaker {
        number: 12,
        name: "Telephone",
        about: "A modelled earpiece: 300 to 3400 Hz and a rattle",
        low: (330.0, 1.1, 3),
        high: (3_300.0, 1.2, 3),
        lumps: &[
            (1_050.0, 5.0, 3.0),
            (1_700.0, -3.0, 2.5),
            (2_450.0, 7.0, 4.0),
        ],
        breaks: (3.0, 500.0, 3_500.0),
        again: &[(0.21, -0.2)],
    },
    Speaker {
        number: 13,
        name: "Megaphone",
        about: "A modelled folded horn",
        low: (520.0, 2.0, 2),
        high: (4_600.0, 1.5, 2),
        lumps: &[
            (900.0, 6.0, 4.0),
            (1_350.0, 9.0, 5.0),
            (2_100.0, -5.0, 3.0),
            (2_700.0, 9.0, 5.0),
            (3_900.0, 5.0, 5.0),
        ],
        breaks: (5.0, 600.0, 6_000.0),
        again: &[(1.35, -0.42), (2.7, 0.2), (4.05, -0.1)],
    },
    Speaker {
        number: 14,
        name: "Laptop",
        about: "A modelled pair of speakers the size of a coin",
        low: (520.0, 1.2, 2),
        high: (15_000.0, 0.7, 1),
        lumps: &[
            (850.0, 5.0, 3.0),
            (2_200.0, -4.0, 1.6),
            (4_200.0, 5.0, 2.0),
            (8_500.0, 6.0, 3.0),
        ],
        breaks: (6.0, 1_500.0, 14_000.0),
        again: &[(0.09, 0.35), (0.42, -0.2)],
    },
    Speaker {
        number: 15,
        name: "Public Address",
        about: "A modelled horn on a platform roof",
        low: (380.0, 1.4, 2),
        high: (5_000.0, 0.9, 2),
        lumps: &[
            (620.0, 5.0, 3.0),
            (1_150.0, 6.0, 3.5),
            (1_900.0, -3.0, 2.0),
            (3_100.0, 7.0, 3.0),
        ],
        breaks: (4.0, 600.0, 6_000.0),
        again: &[
            (2.2, 0.3),
            (5.1, -0.25),
            (11.0, 0.22),
            (17.5, 0.16),
            (29.0, 0.1),
        ],
    },
];

impl Speaker {
    /// What it makes of a click.
    pub fn click(&self) -> Vec<f32> {
        let mut x = vec![0.0f32; LONG];
        x[0] = 1.0;
        for (ms, level) in self.again {
            x[(ms * 0.001 * RATE) as usize] += level;
        }
        let mut unheard = vec![0.0f32; LONG];
        let mut pass = |mode, hz, q, db| {
            let mut filter = Biquad::default();
            let turn = biquad_turn(RATE, hz);
            let turned = (alike::sin(turn), alike::cos(turn));
            let gain = alike::powf(10.0, db / 40.0);
            filter.set(biquad_from(mode, turned, q, gain));
            filter.process(&mut x, &mut unheard);
        };
        for (which, (hz, q, times)) in [
            (FilterMode::HighPass, self.low),
            (FilterMode::LowPass, self.high),
        ] {
            for k in 0..times {
                // Only the first of them rings.
                pass(which, hz, if k == 0 { q } else { 0.707 }, 0.0);
            }
        }
        for (hz, db, q) in self.lumps {
            pass(FilterMode::Peak, *hz, *q, *db);
        }
        let mut dice = Dice::new(900 + self.number / 2);
        let (db, from, to) = self.breaks;
        for k in 0..14 {
            let at = (k as f32 + dice.next()) / 14.0;
            let sharp = 4.0 + 8.0 * dice.next();
            pass(
                FilterMode::Peak,
                from * alike::powf(to / from, at),
                sharp,
                db * dice.either() * 1.5,
            );
        }
        close(&mut x, LONG / 4);
        x
    }
}
