//! **The drums themselves**, as numbers for [`super::struck`].
//!
//! # Where the numbers are from
//!
//! What a drum *is* (a skin of so many hertz over a body of air, a plate with
//! its modes packed so close) was written down first, from what is known of
//! round skins and flat plates. How loud and how long each octave of it is was
//! then searched for: `tools/drum_fit.py` moves the numbers until a hit is, on
//! the average and to within what one recorded drum is from another, as far
//! from every recording of that piece on the machine it was run on as they are
//! from each other.
//!
//! So these are averages. The kick, the snare, the toms, the hats, the ride,
//! the crash, the splash, the side stick and the cowbell each stand for five to
//! twenty drums; the variants ("big", "jazz", "dry", "dark", the brushes) for
//! two to five of those. The china, the rimshot, the agogos and the bongos had
//! two to five recordings. The congas, the timbales, the triangles, the cabasa
//! and the shaker had one or two, and are the closest to being a portrait of
//! somebody's. No sample of any recording is in here or anywhere else in the
//! repository: a drum is some forty decibels and seconds, rounded to the
//! nearest decibel and two figures.
//!
//! Where the recordings do not agree the score hardly minds which way it goes,
//! and that is mostly how a drum is tuned and how long it is let ring. There
//! the variants were set by hand, to what sets such a drum apart: a big kick at
//! 48 Hz and a small one at 70, a dry snare for half as long as a loose one.
//!
//! The recordings were those of the Hydrogen kits (GPL and CC-BY-SA), of
//! avldrums (the same) and of FluidR3 (MIT).

use super::struck::{Curve, Noise, Shape, Spec};

/// Bronze, hit on the bow: what all the cymbals start from.
const PLATE: Spec = Spec {
    shape: Shape::Plate {
        low: 260.0,
        high: 16_500.0,
        lean: 0.5,
    },
    hz: 1.0,
    modes: 256,
    seed: 1,
    ring: Curve::flat(-200.0),
    secs: Curve::flat(1.0),
    uneven: (3.0, 2.0),
    ragged: 0.4,
    contact: (9_000.0, 0.5),
    soft: Curve([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -1.0, 1.0]),
    strike: 0.0,
    bend: (0.0, 0.02),
    under: (1.0, 0.0),
    bloom: Curve::flat(-200.0),
    open: (0.004, 0.03, 0.3),
    slap: Noise::NONE,
    wires: Noise::NONE,
    chatter: 0.0,
    wide: 0.3,
    keep: 0.9,
};

/// A head with its other one under it.
const SKIN: Spec = Spec {
    shape: Shape::Skin {
        air: 0.5,
        pairs: 0.01,
    },
    hz: 110.0,
    modes: 96,
    uneven: (1.0, 1.0),
    ragged: 0.2,
    contact: (1_500.0, 0.6),
    soft: Curve([0.0, 0.0, 4.0, 7.5, 11.0, 13.0, 16.0, 17.0, 14.0]),
    strike: 0.3,
    bend: (0.15, 0.03),
    under: (1.3, 0.3),
    wide: 0.15,
    keep: 0.5,
    ..PLATE
};

/// A single head over a shell, played with the hands.
const HAND: Spec = Spec { modes: 64, ..SKIN };

/// Two bent sheets of steel: their first modes are about a fifth apart.
const STEEL: Spec = Spec {
    shape: Shape::Bar {
        modes: &[
            (1.0, -3.0, 1.0),
            (1.51, -2.0, 1.0),
            (2.65, -14.0, 0.7),
            (3.17, -12.0, 0.7),
            (3.96, -16.0, 0.6),
            (5.02, -14.0, 0.5),
        ],
        low: 1_900.0,
        high: 14_000.0,
    },
    modes: 64,
    seed: 51,
    uneven: (4.0, 1.5),
    wide: 0.1,
    keep: 0.5,
    ..PLATE
};

/// Two cones: near an octave and a half between the first two modes.
const CONES: Spec = Spec {
    shape: Shape::Bar {
        modes: &[
            (1.0, -2.0, 1.0),
            (2.71, -5.0, 0.7),
            (4.88, -12.0, 0.5),
            (6.33, -14.0, 0.4),
        ],
        low: 3_000.0,
        high: 14_000.0,
    },
    seed: 52,
    ..STEEL
};

/// Beads: all noise.
const GOURD: Spec = Spec { modes: 0, ..STEEL };

/// The snare's wires when something else shakes them.
pub const BUZZ: Noise = SNARE.wires;

pub const KICK: Spec = Spec {
    hz: 55.0,
    modes: 96,
    seed: 1,
    ring: Curve([-4.0, -10.0, -16.0, -22.0, -30.0, -38.0, -47.0, -55.0, -63.0]),
    secs: Curve([0.33, 0.37, 0.31, 0.21, 0.15, 0.11, 0.095, 0.098, 0.095]),
    uneven: (0.86, 1.0),
    ragged: 0.23,
    contact: (74.0, 0.6),
    strike: 0.0,
    bend: (0.56, 0.035),
    under: (1.07, 0.11),
    slap: Noise {
        level: [-27.0, -30.0, -32.0, -33.0, -34.0, -37.0, -44.0, -52.0],
        secs: [0.073, 0.087, 0.1, 0.12, 0.11, 0.082, 0.056, 0.038],
        rise: 0.00087,
        tail: (3.0, 0.3),
    },
    wide: 0.15,
    ..SKIN
};

/// Twenty-four inches, hit hard with the front head on.
pub const KICK_BIG: Spec = Spec {
    hz: 48.0,
    modes: 96,
    seed: 1,
    ring: Curve([-6.0, -8.0, -10.0, -18.0, -27.0, -37.0, -47.0, -56.0, -67.0]),
    secs: Curve([0.77, 1.0, 0.58, 0.26, 0.13, 0.089, 0.087, 0.09, 0.097]),
    uneven: (1.0, 1.0),
    ragged: 0.18,
    contact: (47.0, 0.6),
    strike: 0.0,
    bend: (0.61, 0.034),
    under: (1.06, 0.11),
    slap: Noise {
        level: [-31.0, -33.0, -34.0, -34.0, -34.0, -37.0, -43.0, -50.0],
        secs: [0.051, 0.067, 0.091, 0.12, 0.15, 0.16, 0.092, 0.05],
        rise: 0.0011,
        tail: (3.0, 0.43),
    },
    wide: 0.15,
    ..KICK
};

/// Eighteen inches, tuned to sing.
pub const KICK_JAZZ: Spec = Spec {
    hz: 70.0,
    modes: 96,
    seed: 1,
    ring: Curve([-3.0, -8.0, -13.0, -19.0, -27.0, -36.0, -46.0, -55.0, -65.0]),
    secs: Curve([0.47, 0.55, 0.46, 0.29, 0.18, 0.14, 0.13, 0.12, 0.11]),
    uneven: (0.77, 1.0),
    ragged: 0.48,
    contact: (59.0, 0.6),
    strike: 0.0,
    bend: (0.61, 0.039),
    under: (1.06, 0.15),
    slap: Noise {
        level: [-27.0, -28.0, -31.0, -32.0, -33.0, -38.0, -44.0, -50.0],
        secs: [0.065, 0.087, 0.12, 0.16, 0.18, 0.12, 0.063, 0.031],
        rise: 0.00097,
        tail: (3.0, 0.42),
    },
    wide: 0.15,
    ..KICK
};

/// With a blanket in it.
pub const KICK_DRY: Spec = Spec {
    hz: 62.0,
    modes: 96,
    seed: 1,
    ring: Curve([-2.0, -7.0, -12.0, -19.0, -27.0, -36.0, -46.0, -55.0, -65.0]),
    secs: Curve([0.19, 0.28, 0.2, 0.13, 0.085, 0.06, 0.054, 0.051, 0.048]),
    uneven: (0.66, 1.0),
    ragged: 0.39,
    contact: (60.0, 0.6),
    strike: 0.0,
    bend: (0.63, 0.04),
    under: (1.05, 0.13),
    slap: Noise {
        level: [-29.0, -31.0, -33.0, -34.0, -34.0, -38.0, -44.0, -50.0],
        secs: [0.028, 0.041, 0.059, 0.079, 0.077, 0.061, 0.04, 0.023],
        rise: 0.00058,
        tail: (3.0, 0.35),
    },
    wide: 0.15,
    ..KICK
};

pub const SNARE: Spec = Spec {
    hz: 186.0,
    modes: 96,
    seed: 1,
    ring: Curve([-4.0, -7.0, -10.0, -16.0, -22.0, -28.0, -35.0, -41.0, -47.0]),
    secs: Curve([0.31, 0.27, 0.23, 0.19, 0.15, 0.12, 0.094, 0.076, 0.064]),
    uneven: (0.95, 1.0),
    ragged: 0.26,
    contact: (1_900.0, 0.5),
    strike: 0.0,
    bend: (0.18, 0.019),
    under: (1.75, 0.49),
    slap: Noise {
        level: [-17.0, -16.0, -16.0, -15.0, -18.0, -23.0, -28.0, -34.0],
        secs: [0.067, 0.057, 0.049, 0.04, 0.033, 0.029, 0.026, 0.022],
        rise: 0.0005,
        tail: (3.0, 0.15),
    },
    wires: Noise {
        level: [-23.0, -21.0, -19.0, -20.0, -19.0, -18.0, -30.0, -42.0],
        secs: [0.66, 0.48, 0.34, 0.23, 0.35, 0.39, 0.25, 0.17],
        rise: 0.015,
        tail: (2.0, 0.13),
    },
    chatter: 0.31,
    wide: 0.15,
    soft: Curve([0.0, 0.0, 0.0, 1.5, 2.0, 1.5, -0.5, -2.0, -1.0]),
    ..SKIN
};

/// Deep, loose and loud.
pub const SNARE_BIG: Spec = Spec {
    hz: 160.0,
    modes: 96,
    seed: 1,
    ring: Curve([-4.0, -8.0, -13.0, -18.0, -24.0, -30.0, -37.0, -43.0, -47.0]),
    secs: Curve([0.51, 0.38, 0.31, 0.25, 0.2, 0.14, 0.12, 0.099, 0.09]),
    uneven: (0.93, 1.0),
    ragged: 0.4,
    contact: (1_500.0, 0.5),
    strike: 0.0,
    bend: (0.17, 0.02),
    under: (1.75, 0.53),
    slap: Noise {
        level: [-19.0, -18.0, -18.0, -19.0, -21.0, -25.0, -31.0, -36.0],
        secs: [0.063, 0.055, 0.05, 0.044, 0.036, 0.031, 0.025, 0.021],
        rise: 0.00059,
        tail: (3.0, 0.15),
    },
    wires: Noise {
        level: [-25.0, -22.0, -20.0, -20.0, -19.0, -19.0, -32.0, -44.0],
        secs: [0.97, 0.68, 0.52, 0.42, 0.65, 0.62, 0.3, 0.17],
        rise: 0.019,
        tail: (2.0, 0.28),
    },
    chatter: 0.29,
    wide: 0.15,
    ..SNARE
};

/// Tight heads, wires just touching.
pub const SNARE_JAZZ: Spec = Spec {
    hz: 222.0,
    modes: 96,
    seed: 1,
    ring: Curve([-3.0, -4.0, -10.0, -17.0, -23.0, -29.0, -34.0, -39.0, -43.0]),
    secs: Curve([0.47, 0.36, 0.28, 0.21, 0.16, 0.11, 0.091, 0.074, 0.062]),
    uneven: (0.99, 1.0),
    ragged: 0.33,
    contact: (1_300.0, 0.5),
    strike: 0.0,
    bend: (0.15, 0.014),
    under: (1.78, 0.67),
    slap: Noise {
        level: [-21.0, -19.0, -16.0, -17.0, -17.0, -22.0, -28.0, -34.0],
        secs: [0.072, 0.058, 0.051, 0.04, 0.033, 0.028, 0.025, 0.023],
        rise: 0.00058,
        tail: (3.0, 0.17),
    },
    wires: Noise {
        level: [-24.0, -22.0, -20.0, -19.0, -16.0, -14.0, -29.0, -43.0],
        secs: [0.91, 0.53, 0.33, 0.31, 0.49, 0.4, 0.27, 0.19],
        rise: 0.018,
        tail: (2.0, 0.16),
    },
    chatter: 0.3,
    wide: 0.15,
    ..SNARE
};

/// Taped, close.
pub const SNARE_DRY: Spec = Spec {
    hz: 198.0,
    modes: 96,
    seed: 1,
    ring: Curve([1.0, -2.0, -8.0, -15.0, -22.0, -28.0, -34.0, -39.0, -44.0]),
    secs: Curve([0.16, 0.13, 0.12, 0.092, 0.063, 0.043, 0.037, 0.032, 0.03]),
    uneven: (0.83, 1.0),
    ragged: 0.42,
    contact: (1_400.0, 0.5),
    strike: 0.0,
    bend: (0.14, 0.013),
    under: (1.73, 0.53),
    slap: Noise {
        level: [-16.0, -15.0, -15.0, -17.0, -19.0, -23.0, -28.0, -33.0],
        secs: [0.059, 0.05, 0.045, 0.035, 0.028, 0.023, 0.021, 0.021],
        rise: 0.0005,
        tail: (3.0, 0.15),
    },
    wires: Noise {
        level: [-22.0, -17.0, -14.0, -17.0, -17.0, -18.0, -29.0, -40.0],
        secs: [0.55, 0.3, 0.18, 0.13, 0.19, 0.24, 0.11, 0.058],
        rise: 0.014,
        tail: (2.0, 0.15),
    },
    chatter: 0.23,
    wide: 0.15,
    ..SNARE
};

/// Head and rim at once.
pub const RIMSHOT: Spec = Spec {
    hz: 163.0,
    modes: 96,
    seed: 1,
    ring: Curve([-15.0, -9.0, -8.0, -12.0, -15.0, -22.0, -31.0, -39.0, -47.0]),
    secs: Curve([0.37, 0.29, 0.31, 0.29, 0.25, 0.19, 0.13, 0.077, 0.06]),
    uneven: (1.4, 1.0),
    ragged: 0.8,
    contact: (930.0, 0.5),
    strike: 0.46,
    bend: (0.48, 0.064),
    under: (2.12, 0.23),
    slap: Noise {
        level: [-6.0, -9.0, -11.0, -13.0, -17.0, -22.0, -27.0, -34.0],
        secs: [0.041, 0.044, 0.048, 0.045, 0.042, 0.03, 0.025, 0.02],
        rise: 0.0005,
        tail: (3.0, 0.059),
    },
    wires: Noise {
        level: [-26.0, -20.0, -17.0, -17.0, -16.0, -25.0, -30.0, -35.0],
        secs: [0.47, 0.39, 0.32, 0.33, 0.41, 0.2, 0.15, 0.15],
        rise: 0.017,
        tail: (2.0, 0.31),
    },
    chatter: 0.53,
    wide: 0.15,
    ..SNARE
};

/// The stick laid across and knocked on the rim: the rim, the shell and the stick, none of which has a pitch to speak of.
pub const STICK: Spec = Spec {
    shape: Shape::Plate {
        low: 170.0,
        high: 9_000.0,
        lean: 0.25,
    },
    modes: 64,
    seed: 11,
    ring: Curve([-36.0, -22.0, -7.0, -11.0, -12.0, -14.0, -18.0, -23.0, -29.0]),
    secs: Curve([0.18, 0.15, 0.12, 0.094, 0.12, 0.11, 0.082, 0.063, 0.05]),
    uneven: (0.0, 1.0),
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-21.0, -20.0, -19.0, -19.0, -18.0, -21.0, -29.0, -39.0],
        secs: [0.12, 0.15, 0.2, 0.17, 0.16, 0.15, 0.065, 0.029],
        rise: 0.0005,
        tail: (3.0, 0.42),
    },
    wide: 0.1,
    soft: Curve([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ..PLATE
};

/// A fan of wires slapped flat on a coated head.
pub const BRUSH: Spec = Spec {
    hz: 200.0,
    modes: 96,
    seed: 1,
    ring: Curve([-4.0, -6.0, -9.0, -14.0, -20.0, -27.0, -34.0, -39.0, -44.0]),
    secs: Curve([0.28, 0.23, 0.22, 0.19, 0.13, 0.099, 0.074, 0.054, 0.043]),
    uneven: (0.54, 1.0),
    ragged: 0.63,
    contact: (1_300.0, 0.5),
    strike: 0.0,
    bend: (0.26, 0.028),
    under: (1.77, 0.8),
    slap: Noise {
        level: [-20.0, -18.0, -17.0, -16.0, -15.0, -17.0, -23.0, -29.0],
        secs: [0.056, 0.055, 0.056, 0.056, 0.056, 0.047, 0.042, 0.037],
        rise: 0.0011,
        tail: (3.0, 0.25),
    },
    wires: Noise {
        level: [-25.0, -23.0, -21.0, -19.0, -15.0, -16.0, -27.0, -38.0],
        secs: [0.8, 0.4, 0.22, 0.3, 0.44, 0.31, 0.13, 0.063],
        rise: 0.02,
        tail: (2.0, 0.13),
    },
    chatter: 0.34,
    wide: 0.15,
    ..SNARE
};

/// And drawn round on it, which is all wire and hardly a hit.
pub const SWIRL: Spec = Spec {
    hz: 200.0,
    modes: 96,
    seed: 1,
    ring: Curve([-5.0, -6.0, -11.0, -17.0, -22.0, -27.0, -34.0, -40.0, -44.0]),
    secs: Curve([0.44, 0.25, 0.2, 0.18, 0.15, 0.13, 0.1, 0.064, 0.038]),
    uneven: (0.0, 1.0),
    ragged: 0.21,
    contact: (1_300.0, 0.5),
    strike: 0.0,
    bend: (0.36, 0.024),
    under: (1.75, 0.48),
    slap: Noise {
        level: [-15.0, -15.0, -13.0, -12.0, -10.0, -17.0, -25.0, -33.0],
        secs: [0.068, 0.062, 0.06, 0.058, 0.085, 0.049, 0.033, 0.023],
        rise: 0.00053,
        tail: (3.0, 0.26),
    },
    wires: Noise {
        level: [-25.0, -22.0, -18.0, -16.0, -12.0, -9.0, -23.0, -37.0],
        secs: [0.54, 0.37, 0.3, 0.3, 0.33, 0.25, 0.16, 0.099],
        rise: 0.015,
        tail: (2.0, 0.18),
    },
    chatter: 0.51,
    wide: 0.15,
    ..SNARE
};

pub const TOM: Spec = Spec {
    hz: 102.0,
    modes: 96,
    seed: 1,
    ring: Curve([-5.0, -11.0, -15.0, -20.0, -25.0, -30.0, -36.0, -43.0, -50.0]),
    secs: Curve([1.9, 1.4, 0.95, 0.6, 0.37, 0.24, 0.15, 0.1, 0.066]),
    uneven: (0.6, 1.0),
    ragged: 0.056,
    contact: (1_500.0, 0.6),
    strike: 0.12,
    bend: (0.22, 0.044),
    under: (1.04, 0.11),
    slap: Noise {
        level: [-20.0, -21.0, -22.0, -23.0, -24.0, -28.0, -32.0, -36.0],
        secs: [0.12, 0.11, 0.1, 0.089, 0.075, 0.054, 0.039, 0.028],
        rise: 0.0005,
        tail: (3.0, 0.28),
    },
    wide: 0.15,
    ..SKIN
};

pub const TOM_LOW: Spec = Spec {
    hz: 68.6,
    modes: 96,
    seed: 2,
    ring: Curve([-8.0, -12.0, -13.0, -15.0, -21.0, -27.0, -37.0, -47.0, -57.0]),
    secs: Curve([1.8, 0.83, 0.87, 0.97, 0.43, 0.21, 0.12, 0.1, 0.1]),
    uneven: (0.61, 1.0),
    ragged: 0.11,
    contact: (1_200.0, 0.6),
    strike: 0.2,
    bend: (0.29, 0.051),
    under: (1.08, 0.091),
    slap: Noise {
        level: [-29.0, -25.0, -23.0, -23.0, -24.0, -30.0, -37.0, -44.0],
        secs: [0.11, 0.2, 0.22, 0.16, 0.11, 0.07, 0.044, 0.027],
        rise: 0.0005,
        tail: (3.0, 0.49),
    },
    wide: 0.15,
    ..TOM
};

pub const TOM_HIGH: Spec = Spec {
    hz: 117.0,
    modes: 96,
    seed: 3,
    ring: Curve([-6.0, -8.0, -13.0, -17.0, -20.0, -24.0, -31.0, -43.0, -56.0]),
    secs: Curve([0.97, 0.98, 1.0, 0.93, 0.54, 0.28, 0.17, 0.13, 0.099]),
    uneven: (0.0, 1.0),
    ragged: 0.44,
    contact: (1_300.0, 0.6),
    strike: 0.11,
    bend: (0.25, 0.082),
    under: (1.23, 0.055),
    slap: Noise {
        level: [-28.0, -24.0, -23.0, -24.0, -27.0, -32.0, -37.0, -41.0],
        secs: [0.12, 0.14, 0.12, 0.1, 0.093, 0.072, 0.039, 0.015],
        rise: 0.0005,
        tail: (3.0, 0.3),
    },
    wide: 0.15,
    ..TOM
};

pub const CLOSED_HAT: Spec = Spec {
    shape: Shape::Plate {
        low: 240.0,
        high: 16_000.0,
        lean: 0.48,
    },
    modes: 192,
    seed: 1,
    ring: Curve([
        -37.0, -32.0, -28.0, -27.0, -27.0, -27.0, -21.0, -16.0, -12.0,
    ]),
    secs: Curve([0.22, 0.29, 0.38, 0.38, 0.37, 0.37, 0.42, 0.4, 0.2]),
    uneven: (1.7, 2.0),
    ragged: 0.22,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-72.0, -53.0, -43.0, -34.0, -27.0, -21.0, -15.0, -6.0],
        secs: [0.14, 0.18, 0.24, 0.29, 0.3, 0.3, 0.3, 0.3],
        rise: 0.0022,
        tail: (2.0, 0.0067),
    },
    wide: 0.3,
    ..PLATE
};

/// Heavier, older and not so clean.
pub const CLOSED_HAT_DARK: Spec = Spec {
    shape: Shape::Plate {
        low: 200.0,
        high: 16_000.0,
        lean: 0.58,
    },
    modes: 192,
    seed: 12,
    ring: Curve([
        -21.0, -21.0, -20.0, -21.0, -23.0, -24.0, -19.0, -14.0, -13.0,
    ]),
    secs: Curve([0.2, 0.28, 0.35, 0.37, 0.38, 0.38, 0.39, 0.37, 0.22]),
    uneven: (1.2, 2.0),
    ragged: 0.18,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-64.0, -46.0, -38.0, -32.0, -26.0, -21.0, -15.0, -9.0],
        secs: [0.13, 0.19, 0.26, 0.31, 0.33, 0.31, 0.3, 0.28],
        rise: 0.0021,
        tail: (2.0, 0.024),
    },
    wide: 0.3,
    ..CLOSED_HAT
};

/// Closed with the foot: no stick, and a bite as they meet.
pub const PEDAL_HAT: Spec = Spec {
    shape: Shape::Plate {
        low: 240.0,
        high: 16_000.0,
        lean: 0.42,
    },
    modes: 192,
    seed: 1,
    ring: Curve([
        -35.0, -25.0, -15.0, -23.0, -29.0, -33.0, -32.0, -28.0, -25.0,
    ]),
    secs: Curve([0.1, 0.13, 0.22, 0.27, 0.32, 0.35, 0.39, 0.34, 0.22]),
    uneven: (0.0, 2.0),
    ragged: 0.46,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-63.0, -38.0, -22.0, -18.0, -14.0, -10.0, -4.0, 2.0],
        secs: [0.17, 0.19, 0.19, 0.21, 0.22, 0.22, 0.19, 0.15],
        rise: 0.016,
        tail: (2.0, 0.0),
    },
    wide: 0.3,
    ..CLOSED_HAT
};

pub const OPEN_HAT: Spec = Spec {
    shape: Shape::Plate {
        low: 240.0,
        high: 16_000.0,
        lean: 0.29,
    },
    modes: 256,
    seed: 1,
    ring: Curve([
        -41.0, -36.0, -31.0, -25.0, -29.0, -29.0, -20.0, -19.0, -19.0,
    ]),
    secs: Curve([0.54, 0.89, 1.3, 1.8, 1.8, 1.8, 1.8, 1.7, 0.94]),
    uneven: (2.5, 2.0),
    ragged: 0.079,
    contact: (9_000.0, 0.5),
    bloom: Curve([
        -80.0, -81.0, -71.0, -67.0, -81.0, -81.0, -76.0, -77.0, -78.0,
    ]),
    open: (0.0023, 0.017, 0.32),
    slap: Noise {
        level: [-46.0, -43.0, -39.0, -35.0, -31.0, -26.0, -17.0, -6.0],
        secs: [0.4, 0.46, 0.56, 0.69, 0.83, 0.95, 0.71, 0.14],
        rise: 0.0005,
        tail: (3.0, 0.5),
    },
    wide: 0.3,
    ..CLOSED_HAT
};

pub const OPEN_HAT_DARK: Spec = Spec {
    shape: Shape::Plate {
        low: 200.0,
        high: 16_000.0,
        lean: 0.28,
    },
    modes: 256,
    seed: 12,
    ring: Curve([
        -26.0, -25.0, -23.0, -19.0, -25.0, -25.0, -19.0, -20.0, -22.0,
    ]),
    secs: Curve([0.55, 0.82, 1.2, 1.7, 1.9, 2.0, 2.0, 1.6, 1.0]),
    uneven: (2.7, 2.0),
    ragged: 0.0,
    contact: (9_000.0, 0.5),
    bloom: Curve([
        -67.0, -69.0, -61.0, -59.0, -75.0, -76.0, -75.0, -81.0, -81.0,
    ]),
    open: (0.0018, 0.012, 0.33),
    slap: Noise {
        level: [-39.0, -37.0, -35.0, -33.0, -30.0, -26.0, -19.0, -8.0],
        secs: [0.42, 0.52, 0.61, 0.71, 0.81, 0.83, 0.42, 0.14],
        rise: 0.0005,
        tail: (3.0, 0.48),
    },
    wide: 0.3,
    ..OPEN_HAT
};

pub const RIDE: Spec = Spec {
    shape: Shape::Plate {
        low: 270.0,
        high: 16_000.0,
        lean: 0.42,
    },
    modes: 256,
    seed: 1,
    ring: Curve([
        -31.0, -32.0, -32.0, -33.0, -33.0, -32.0, -23.0, -18.0, -14.0,
    ]),
    secs: Curve([0.93, 1.7, 3.2, 3.9, 4.8, 4.1, 3.0, 1.7, 0.098]),
    uneven: (2.9, 2.0),
    ragged: 0.47,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-29.0, -26.0, -24.0, -21.0, -17.0, -13.0, -8.0, -2.0],
        secs: [0.029, 0.029, 0.03, 0.031, 0.035, 0.041, 0.057, 0.092],
        rise: 0.00053,
        tail: (1.0, 0.11),
    },
    wide: 0.3,
    ..PLATE
};

/// Thin, hammered by hand, and left to spread.
pub const RIDE_DARK: Spec = Spec {
    shape: Shape::Plate {
        low: 230.0,
        high: 16_000.0,
        lean: 0.47,
    },
    modes: 256,
    seed: 14,
    ring: Curve([
        -14.0, -18.0, -22.0, -25.0, -27.0, -27.0, -21.0, -18.0, -15.0,
    ]),
    secs: Curve([1.0, 2.0, 3.8, 5.3, 6.5, 6.4, 4.3, 2.2, 0.11]),
    uneven: (2.0, 2.0),
    ragged: 0.52,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-17.0, -18.0, -18.0, -18.0, -15.0, -13.0, -9.0, -4.0],
        secs: [0.032, 0.033, 0.033, 0.034, 0.036, 0.04, 0.059, 0.089],
        rise: 0.0005,
        tail: (1.0, 0.09),
    },
    wide: 0.3,
    ..RIDE
};

/// The cup in the middle of the ride: fewer modes answer, and those for longer.
pub const BELL: Spec = Spec {
    shape: Shape::Plate {
        low: 250.0,
        high: 16_000.0,
        lean: 0.48,
    },
    modes: 256,
    seed: 5,
    ring: Curve([
        -32.0, -34.0, -35.0, -36.0, -38.0, -29.0, -14.0, -16.0, -22.0,
    ]),
    secs: Curve([1.7, 2.6, 3.9, 4.7, 5.4, 3.5, 1.3, 0.48, 0.16]),
    uneven: (5.5, 2.0),
    ragged: 0.92,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-21.0, -22.0, -22.0, -22.0, -19.0, -15.0, -10.0, -5.0],
        secs: [0.095, 0.067, 0.049, 0.043, 0.04, 0.04, 0.046, 0.057],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    wide: 0.3,
    soft: Curve([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 4.0]),
    ..RIDE
};

pub const CRASH: Spec = Spec {
    shape: Shape::Plate {
        low: 270.0,
        high: 16_000.0,
        lean: 0.27,
    },
    modes: 256,
    seed: 1,
    ring: Curve([
        -45.0, -37.0, -28.0, -20.0, -24.0, -27.0, -27.0, -27.0, -27.0,
    ]),
    secs: Curve([1.3, 1.5, 1.7, 2.0, 1.4, 1.0, 0.76, 0.31, 0.095]),
    uneven: (2.3, 2.0),
    ragged: 0.28,
    contact: (9_000.0, 0.5),
    bloom: Curve([-45.0, -38.0, -31.0, -25.0, -22.0, -19.0, -2.0, -7.0, -20.0]),
    open: (0.003, 0.026, 0.54),
    slap: Noise {
        level: [-72.0, -71.0, -72.0, -72.0, -70.0, -72.0, -72.0, -72.0],
        secs: [0.0095, 0.0081, 0.0085, 0.0091, 0.01, 0.012, 0.012, 0.013],
        rise: 0.0005,
        tail: (1.0, 0.0019),
    },
    wide: 0.3,
    soft: Curve([-4.0, -4.0, -4.0, -4.5, -1.5, 2.0, 6.0, 6.0, 3.0]),
    ..PLATE
};

pub const CRASH_DARK: Spec = Spec {
    shape: Shape::Plate {
        low: 240.0,
        high: 16_000.0,
        lean: 0.29,
    },
    modes: 256,
    seed: 13,
    ring: Curve([
        -33.0, -27.0, -22.0, -18.0, -23.0, -27.0, -29.0, -31.0, -33.0,
    ]),
    secs: Curve([1.3, 1.5, 1.9, 2.5, 1.6, 1.3, 0.93, 0.51, 0.15]),
    uneven: (2.4, 2.0),
    ragged: 0.19,
    contact: (9_000.0, 0.5),
    bloom: Curve([-36.0, -30.0, -24.0, -19.0, -19.0, -17.0, -3.0, -12.0, -27.0]),
    open: (0.0025, 0.033, 0.58),
    slap: Noise {
        level: [-66.0, -68.0, -70.0, -72.0, -69.0, -75.0, -76.0, -75.0],
        secs: [0.0069, 0.0079, 0.0085, 0.0096, 0.011, 0.012, 0.013, 0.015],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    wide: 0.3,
    ..CRASH
};

pub const SPLASH: Spec = Spec {
    shape: Shape::Plate {
        low: 370.0,
        high: 16_000.0,
        lean: 0.32,
    },
    modes: 224,
    seed: 21,
    ring: Curve([
        -46.0, -38.0, -32.0, -27.0, -23.0, -20.0, -22.0, -27.0, -30.0,
    ]),
    secs: Curve([0.45, 0.67, 0.86, 0.93, 1.0, 0.75, 0.56, 0.41, 0.3]),
    uneven: (2.3, 2.0),
    ragged: 0.0,
    contact: (9_000.0, 0.5),
    bloom: Curve([-50.0, -40.0, -32.0, -25.0, -19.0, -14.0, -9.0, -6.0, -14.0]),
    open: (0.00059, 0.006, 0.29),
    slap: Noise {
        level: [-73.0, -73.0, -73.0, -73.0, -73.0, -73.0, -73.0, -73.0],
        secs: [0.012, 0.0091, 0.01, 0.0098, 0.013, 0.014, 0.011, 0.007],
        rise: 0.0005,
        tail: (1.0, 0.028),
    },
    wide: 0.3,
    ..CRASH
};

pub const CHINA: Spec = Spec {
    shape: Shape::Plate {
        low: 240.0,
        high: 16_000.0,
        lean: 0.58,
    },
    modes: 256,
    seed: 1,
    ring: Curve([
        -33.0, -32.0, -32.0, -33.0, -28.0, -20.0, -19.0, -28.0, -37.0,
    ]),
    secs: Curve([0.68, 0.86, 1.2, 0.77, 0.6, 0.31, 0.14, 0.12, 0.097]),
    uneven: (3.5, 2.0),
    ragged: 0.17,
    contact: (9_000.0, 0.5),
    bloom: Curve([-37.0, -35.0, -33.0, -29.0, -22.0, -10.0, -1.0, -7.0, -25.0]),
    open: (0.0013, 0.0014, 0.25),
    slap: Noise {
        level: [-72.0, -72.0, -72.0, -68.0, -72.0, -72.0, -72.0, -69.0],
        secs: [0.019, 0.0092, 0.011, 0.013, 0.023, 0.021, 0.014, 0.0058],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    wide: 0.3,
    ..CRASH
};

pub const BONGO_HIGH: Spec = Spec {
    hz: 397.0,
    modes: 64,
    seed: 41,
    ring: Curve([-13.0, -6.0, 1.0, -2.0, -9.0, -18.0, -28.0, -42.0, -57.0]),
    secs: Curve([0.78, 0.28, 0.11, 0.062, 0.092, 0.097, 0.12, 0.16, 0.17]),
    uneven: (1.1, 1.0),
    ragged: 0.0,
    contact: (2_200.0, 0.6),
    strike: 0.5,
    bend: (0.15, 0.033),
    under: (1.59, 0.18),
    slap: Noise {
        level: [-25.0, -25.0, -24.0, -26.0, -27.0, -31.0, -36.0, -37.0],
        secs: [0.44, 0.31, 0.14, 0.065, 0.055, 0.049, 0.053, 0.055],
        rise: 0.0005,
        tail: (3.0, 0.33),
    },
    wide: 0.15,
    ..HAND
};

pub const BONGO_LOW: Spec = Spec {
    hz: 277.0,
    modes: 64,
    seed: 42,
    ring: Curve([-7.0, -6.0, -4.0, -8.0, -16.0, -24.0, -32.0, -42.0, -54.0]),
    secs: Curve([0.49, 0.21, 0.13, 0.35, 0.29, 0.22, 0.18, 0.16, 0.11]),
    uneven: (2.4, 1.0),
    ragged: 0.0,
    contact: (2_300.0, 0.6),
    strike: 0.34,
    bend: (0.0, 0.052),
    under: (1.33, 0.072),
    slap: Noise {
        level: [-30.0, -25.0, -22.0, -25.0, -27.0, -30.0, -35.0, -39.0],
        secs: [0.95, 0.12, 0.095, 0.066, 0.048, 0.037, 0.029, 0.026],
        rise: 0.0005,
        tail: (3.0, 0.23),
    },
    wide: 0.15,
    ..HAND
};

pub const CONGA_HIGH: Spec = Spec {
    hz: 272.0,
    modes: 64,
    seed: 43,
    ring: Curve([-13.0, -9.0, -6.0, -12.0, -19.0, -26.0, -36.0, -46.0, -54.0]),
    secs: Curve([0.65, 0.67, 0.64, 0.5, 0.31, 0.19, 0.13, 0.097, 0.072]),
    uneven: (0.25, 1.0),
    ragged: 0.11,
    contact: (1_600.0, 0.6),
    strike: 0.08,
    bend: (0.0, 0.086),
    under: (1.31, 0.16),
    slap: Noise {
        level: [-30.0, -30.0, -30.0, -29.0, -28.0, -31.0, -36.0, -42.0],
        secs: [0.14, 0.11, 0.078, 0.054, 0.042, 0.031, 0.03, 0.029],
        rise: 0.0005,
        tail: (3.0, 0.075),
    },
    wide: 0.15,
    ..HAND
};

pub const CONGA_LOW: Spec = Spec {
    hz: 224.0,
    modes: 64,
    seed: 44,
    ring: Curve([-11.0, -10.0, -9.0, -19.0, -28.0, -34.0, -40.0, -48.0, -56.0]),
    secs: Curve([0.81, 0.73, 0.69, 0.58, 0.28, 0.18, 0.13, 0.1, 0.077]),
    uneven: (0.037, 1.0),
    ragged: 0.071,
    contact: (1_700.0, 0.6),
    strike: 0.26,
    bend: (0.0, 0.15),
    under: (1.47, 0.39),
    slap: Noise {
        level: [-30.0, -26.0, -26.0, -28.0, -30.0, -33.0, -39.0, -44.0],
        secs: [0.11, 0.14, 0.092, 0.062, 0.046, 0.036, 0.029, 0.021],
        rise: 0.0005,
        tail: (3.0, 0.052),
    },
    wide: 0.15,
    ..HAND
};

pub const CONGA_MUTE: Spec = Spec {
    hz: 291.0,
    modes: 64,
    seed: 45,
    ring: Curve([-16.0, -29.0, -37.0, -20.0, 3.0, -19.0, -38.0, -50.0, -62.0]),
    secs: Curve([0.29, 0.37, 0.32, 0.25, 0.19, 0.12, 0.089, 0.089, 0.063]),
    uneven: (0.0, 1.0),
    ragged: 0.082,
    contact: (4_300.0, 0.6),
    strike: 0.3,
    bend: (0.0, 0.063),
    under: (1.43, 0.24),
    slap: Noise {
        level: [-30.0, -19.0, -17.0, -17.0, -24.0, -31.0, -31.0, -25.0],
        secs: [0.021, 0.079, 0.072, 0.051, 0.039, 0.037, 0.045, 0.035],
        rise: 0.0005,
        tail: (3.0, 0.26),
    },
    wide: 0.15,
    ..HAND
};

pub const TIMBALE_HIGH: Spec = Spec {
    hz: 291.0,
    modes: 96,
    seed: 46,
    ring: Curve([-7.0, -11.0, -12.0, -14.0, -17.0, -22.0, -32.0, -44.0, -57.0]),
    secs: Curve([0.58, 0.68, 0.79, 1.5, 0.83, 0.3, 0.13, 0.099, 0.072]),
    uneven: (0.0, 1.0),
    ragged: 0.16,
    contact: (760.0, 0.6),
    strike: 0.15,
    bend: (0.0, 0.017),
    under: (1.27, 0.0),
    slap: Noise {
        level: [-30.0, -24.0, -18.0, -16.0, -15.0, -21.0, -31.0, -41.0],
        secs: [0.036, 0.21, 0.45, 0.44, 0.14, 0.061, 0.031, 0.017],
        rise: 0.0005,
        tail: (3.0, 0.32),
    },
    wide: 0.15,
    ..HAND
};

pub const TIMBALE_LOW: Spec = Spec {
    hz: 215.0,
    modes: 96,
    seed: 47,
    ring: Curve([-12.0, -7.0, -9.0, -15.0, -20.0, -27.0, -35.0, -44.0, -52.0]),
    secs: Curve([1.3, 0.86, 0.86, 1.7, 0.6, 0.17, 0.13, 0.12, 0.11]),
    uneven: (0.0, 1.0),
    ragged: 0.32,
    contact: (1_400.0, 0.6),
    strike: 0.23,
    bend: (0.0, 0.028),
    under: (1.29, 0.046),
    slap: Noise {
        level: [-34.0, -23.0, -14.0, -17.0, -19.0, -26.0, -35.0, -41.0],
        secs: [0.056, 0.18, 0.43, 0.18, 0.087, 0.053, 0.037, 0.025],
        rise: 0.0005,
        tail: (3.0, 0.4),
    },
    wide: 0.15,
    ..HAND
};

pub const COWBELL: Spec = Spec {
    hz: 470.0,
    ring: Curve([-65.0, -65.0, -65.0, 3.0, -20.0, -32.0, -37.0, -33.0, -23.0]),
    secs: Curve([0.4, 0.4, 0.4, 0.18, 0.13, 0.35, 0.92, 0.097, 0.011]),
    uneven: (9.0, 1.5),
    ragged: 0.8,
    contact: (9_400.0, 0.5),
    slap: Noise {
        level: [-34.0, -32.0, -26.0, -24.0, -18.0, -17.0, -22.0, -28.0],
        secs: [0.056, 0.73, 0.28, 0.1, 0.068, 0.056, 0.048, 0.049],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    ..STEEL
};

pub const AGOGO_HIGH: Spec = Spec {
    hz: 1_480.0,
    ring: Curve([-63.0, -63.0, -63.0, 5.0, -6.0, -19.0, -28.0, -11.0, -5.0]),
    secs: Curve([0.4, 0.4, 0.4, 0.0048, 0.26, 0.86, 0.54, 0.18, 0.049]),
    uneven: (6.9, 1.5),
    ragged: 0.042,
    contact: (8_600.0, 0.5),
    slap: Noise {
        level: [-31.0, -30.0, -22.0, -22.0, -16.0, -16.0, -16.0, -3.0],
        secs: [0.084, 0.065, 0.067, 0.034, 0.022, 0.026, 0.049, 0.054],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    ..CONES
};

pub const AGOGO_LOW: Spec = Spec {
    hz: 959.0,
    ring: Curve([-60.0, -60.0, -60.0, -9.0, -18.0, -22.0, -20.0, -18.0, -22.0]),
    secs: Curve([0.4, 0.4, 0.4, 0.0099, 0.97, 0.62, 0.42, 0.17, 0.023]),
    uneven: (9.0, 1.5),
    ragged: 0.079,
    contact: (14_000.0, 0.5),
    slap: Noise {
        level: [-32.0, -25.0, -23.0, -20.0, -14.0, -11.0, -10.0, -13.0],
        secs: [0.039, 0.073, 0.093, 0.078, 0.04, 0.035, 0.045, 0.03],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    ..CONES
};

pub const TRIANGLE: Spec = Spec {
    shape: Shape::Plate {
        low: 420.0,
        high: 16_000.0,
        lean: 0.58,
    },
    modes: 48,
    seed: 54,
    ring: Curve([
        -73.0, -79.0, -85.0, -66.0, -52.0, -37.0, -39.0, -28.0, -13.0,
    ]),
    secs: Curve([0.27, 0.72, 1.4, 1.9, 4.6, 9.0, 9.0, 1.3, 0.22]),
    uneven: (9.0, 2.0),
    ragged: 0.0,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-49.0, -46.0, -43.0, -44.0, -45.0, -48.0, -49.0, -48.0],
        secs: [0.051, 0.048, 0.04, 0.04, 0.042, 0.032, 0.023, 0.015],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    wide: 0.2,
    ..STEEL
};

pub const TRIANGLE_MUTE: Spec = Spec {
    shape: Shape::Plate {
        low: 420.0,
        high: 16_000.0,
        lean: 0.39,
    },
    modes: 48,
    seed: 54,
    ring: Curve([
        -69.0, -70.0, -72.0, -63.0, -54.0, -35.0, -37.0, -27.0, -13.0,
    ]),
    secs: Curve([0.043, 0.11, 0.17, 0.3, 0.47, 5.2, 9.0, 1.2, 0.22]),
    uneven: (9.0, 2.0),
    ragged: 0.5,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-45.0, -47.0, -44.0, -45.0, -42.0, -45.0, -49.0, -51.0],
        secs: [0.057, 0.059, 0.026, 0.041, 0.053, 0.031, 0.017, 0.017],
        rise: 0.0005,
        tail: (1.0, 0.0),
    },
    wide: 0.2,
    ..TRIANGLE
};

pub const TAMBOURINE: Spec = Spec {
    shape: Shape::Plate {
        low: 420.0,
        high: 17_000.0,
        lean: 1.0,
    },
    modes: 64,
    seed: 55,
    ring: Curve([
        -64.0, -62.0, -60.0, -57.0, -50.0, -39.0, -26.0, -15.0, -15.0,
    ]),
    secs: Curve([0.069, 0.082, 0.1, 0.11, 0.12, 0.15, 0.24, 0.36, 0.35]),
    uneven: (0.0, 1.5),
    ragged: 0.56,
    contact: (9_000.0, 0.5),
    slap: Noise {
        level: [-34.0, -36.0, -35.0, -33.0, -27.0, -19.0, -13.0, -5.0],
        secs: [0.12, 0.11, 0.11, 0.13, 0.25, 0.48, 0.28, 0.22],
        rise: 0.0032,
        tail: (2.0, 0.22),
    },
    wide: 0.1,
    ..STEEL
};

pub const SHAKER: Spec = Spec {
    slap: Noise {
        level: [-39.0, -37.0, -34.0, -29.0, -24.0, -19.0, -12.0, 4.0],
        secs: [0.21, 0.18, 0.15, 0.17, 0.21, 0.27, 0.4, 0.17],
        rise: 0.021,
        tail: (2.0, 0.26),
    },
    ..GOURD
};

pub const CABASA: Spec = Spec {
    slap: Noise {
        level: [-7.0, -5.0, -2.0, 1.0, 13.0, 25.0, 30.0, 42.0],
        secs: [0.092, 0.098, 0.1, 0.11, 0.12, 0.11, 0.091, 0.086],
        rise: 1.0,
        tail: (2.0, 0.0),
    },
    ..GOURD
};

pub const MARACA: Spec = Spec {
    slap: Noise {
        level: [-26.0, -26.0, -24.0, -19.0, -14.0, -1.0, 13.0, 15.0],
        secs: [0.16, 0.14, 0.12, 0.12, 0.12, 0.12, 0.11, 0.087],
        rise: 0.061,
        tail: (2.0, 0.0),
    },
    ..GOURD
};

/// By name, for the tools.
pub const NAMED: &[(&str, Spec)] = &[
    ("kick", KICK),
    ("kickbig", KICK_BIG),
    ("kickjazz", KICK_JAZZ),
    ("kickdry", KICK_DRY),
    ("snare", SNARE),
    ("snarebig", SNARE_BIG),
    ("snarejazz", SNARE_JAZZ),
    ("snaredry", SNARE_DRY),
    ("rimshot", RIMSHOT),
    ("stick", STICK),
    ("brush", BRUSH),
    ("swish", SWIRL),
    ("tom", TOM),
    ("tomlow", TOM_LOW),
    ("tomhigh", TOM_HIGH),
    ("closed", CLOSED_HAT),
    ("closeddark", CLOSED_HAT_DARK),
    ("pedal", PEDAL_HAT),
    ("open", OPEN_HAT),
    ("opendark", OPEN_HAT_DARK),
    ("ride", RIDE),
    ("ridedark", RIDE_DARK),
    ("bell", BELL),
    ("crash", CRASH),
    ("crashdark", CRASH_DARK),
    ("splash", SPLASH),
    ("china", CHINA),
    ("bongohi", BONGO_HIGH),
    ("bongolo", BONGO_LOW),
    ("congahi", CONGA_HIGH),
    ("congalo", CONGA_LOW),
    ("congamute", CONGA_MUTE),
    ("timbalehi", TIMBALE_HIGH),
    ("timbalelo", TIMBALE_LOW),
    ("cowbell", COWBELL),
    ("agogohi", AGOGO_HIGH),
    ("agogolo", AGOGO_LOW),
    ("triangle", TRIANGLE),
    ("trianglemute", TRIANGLE_MUTE),
    ("tambourine", TAMBOURINE),
    ("shaker", SHAKER),
    ("cabasa", CABASA),
    ("maraca", MARACA),
];
