//! **The sounds it comes with**: forty, in ten families, each nothing but the
//! parameters it moves from where they rest.
//!
//! Each is as loud as the others: the loudest 400 ms of a note struck at
//! middle C and an octave under is within a few decibels of −20 dB, which
//! `presets_are_about_as_loud_as_each_other` in the tests holds them to.

use std::sync::LazyLock;

use super::filters::Type;
use super::modulate::{Dest, Source};
use super::params::param as p;

/// The families, in the order they are listed.
pub const FAMILIES: [&str; 10] = [
    "Pads",
    "Bells and mallets",
    "Organs",
    "Choirs and vowels",
    "Glass",
    "Evolving",
    "Basses",
    "Leads",
    "Plucks",
    "Drones and noises",
];

pub struct Preset {
    pub name: &'static str,
    pub family: &'static str,
    pub sets: Vec<(u32, f32)>,
}

/// The formulas, by number.
mod f {
    pub const SINE: f32 = 0.0;
    pub const SAW: f32 = 1.0;
    pub const SQUARE: f32 = 2.0;
    pub const TRIANGLE: f32 = 3.0;
    pub const PULSE: f32 = 4.0;
    pub const BRIGHT: f32 = 5.0;
    pub const COMB: f32 = 6.0;
    pub const STIFF: f32 = 7.0;
    pub const BELL: f32 = 8.0;
    pub const BAR: f32 = 9.0;
    pub const DRUM: f32 = 10.0;
    pub const UNDERTONES: f32 = 11.0;
    pub const DRAWBARS: f32 = 12.0;
}

/// The tables, by number.
mod t {
    pub const BRIGHTER: f32 = 0.0;
    pub const VOWELS: f32 = 2.0;
    pub const SWEEP: f32 = 3.0;
    pub const BUILD: f32 = 4.0;
    pub const ORGAN: f32 = 6.0;
    pub const DIGITAL: f32 = 7.0;
}

/// A sound being written down.
#[derive(Default)]
struct S(Vec<(u32, f32)>);

impl S {
    fn set(mut self, id: u32, v: f32) -> S {
        self.0.retain(|(i, _)| *i != id);
        self.0.push((id, v));
        self
    }

    /// Layer `n` a formula.
    fn formula(self, n: usize, which: f32, shape: f32) -> S {
        self.set(p::layer(n, p::KIND), 0.0)
            .set(p::layer(n, p::FORMULA), which)
            .set(p::layer(n, p::SHAPE), shape)
    }

    /// Layer `n` a table, at `position`.
    fn table(self, n: usize, which: f32, position: f32) -> S {
        self.set(p::layer(n, p::KIND), 1.0)
            .set(p::layer(n, p::TABLE), which)
            .set(p::layer(n, p::POSITION), position)
    }

    fn level(self, n: usize, db: f32) -> S {
        self.set(p::layer(n, p::LEVEL), db)
    }

    fn two(self, across: f32) -> S {
        self.set(p::LAYERS, 1.0).set(p::MORPH_X, across)
    }

    fn four(self, across: f32, up: f32) -> S {
        self.set(p::LAYERS, 2.0)
            .set(p::MORPH_X, across)
            .set(p::MORPH_Y, up)
    }

    fn amp(self, attack: f32, decay: f32, sustain: f32, release: f32) -> S {
        self.set(p::ATTACK, attack)
            .set(p::AMP_DECAY, decay)
            .set(p::SUSTAIN, sustain)
            .set(p::RELEASE, release)
    }

    /// Envelope 2 (`n` = 0) or 3 (`n` = 1).
    fn env(self, n: u32, attack: f32, decay: f32, sustain: f32, release: f32) -> S {
        let at = p::ENV + 4 * n;
        self.set(at, attack)
            .set(at + 1, decay)
            .set(at + 2, sustain)
            .set(at + 3, release)
    }

    fn lfo(self, n: u32, shape: f32, rate: f32) -> S {
        let at = p::LFO + 4 * n;
        self.set(at + p::LFO_SHAPE, shape)
            .set(at + p::LFO_RATE, rate)
    }

    fn filter(self, n: usize, kind: Type, cutoff: f32, resonance: f32, slope: f32) -> S {
        self.set(p::filter(n, p::TYPE), kind as usize as f32)
            .set(p::filter(n, p::CUTOFF), cutoff)
            .set(p::filter(n, p::RESONANCE), resonance)
            .set(p::filter(n, p::SLOPE), slope)
    }

    fn follow(self, n: usize, track: f32) -> S {
        self.set(p::filter(n, p::TRACK), track)
    }

    /// Matrix slot `n`.
    fn route(self, n: u32, from: Source, to: Dest, amount: f32) -> S {
        let at = p::MATRIX + 3 * n;
        self.set(at, from as usize as f32)
            .set(at + 1, to as usize as f32)
            .set(at + 2, amount)
    }

    fn unison(self, voices: f32, detune: f32, width: f32) -> S {
        self.set(p::UNISON, voices)
            .set(p::DETUNE, detune)
            .set(p::UNISON_WIDTH, width)
    }

    fn vibrato(self, cents: f32, rate: f32, delay: f32) -> S {
        self.set(p::VIB_DEPTH, cents)
            .set(p::VIB_RATE, rate)
            .set(p::VIB_DELAY, delay)
    }

    fn air(self, db: f32, at: f32, octaves: f32) -> S {
        self.set(p::AIR, db)
            .set(p::AIR_FREQ, at)
            .set(p::AIR_WIDTH, octaves)
    }

    fn chiff(self, db: f32, at: f32, decay: f32) -> S {
        self.set(p::CHIFF, db)
            .set(p::CHIFF_FREQ, at)
            .set(p::CHIFF_DECAY, decay)
    }

    fn dying(self, decay: f32, damp: f32) -> S {
        self.set(p::DECAY, decay).set(p::DAMP, damp)
    }

    fn mono(self, legato: bool, glide: f32) -> S {
        self.set(p::PLAY, if legato { 2.0 } else { 1.0 })
            .set(p::GLIDE, glide)
    }

    fn volume(self, db: f32) -> S {
        self.set(p::VOLUME, db)
    }
}

use Dest as D;
use Source as From;

fn all() -> Vec<Preset> {
    let mut out = Vec::new();
    let mut add = |family: usize, name: &'static str, s: S| {
        out.push(Preset {
            name,
            family: FAMILIES[family],
            sets: s.0,
        })
    };
    let s = S::default;

    // --- Pads -------------------------------------------------------------
    add(
        0,
        "Warm Pad",
        s().formula(0, f::SAW, 0.5)
            .formula(1, f::TRIANGLE, 0.5)
            .two(0.4)
            .set(p::PARTIALS, 96.0)
            .unison(3.0, 10.0, 0.8)
            .set(p::SPREAD, 0.4)
            .filter(0, Type::Low, 1800.0, 0.15, 1.0)
            .env(0, 1.2, 2.0, 0.4, 1.5)
            .route(2, From::Env2, D::Cutoff1, 0.3)
            .lfo(0, 0.0, 0.2)
            .route(3, From::Lfo1, D::MorphX, 0.3)
            .amp(0.6, 1.0, 1.0, 1.5)
            .set(p::TILT, -1.0)
            .volume(-4.0),
    );
    add(
        0,
        "String Pad",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 128.0)
            .unison(5.0, 14.0, 0.9)
            .filter(0, Type::Low, 3000.0, 0.1, 1.0)
            .set(p::ODD_PAN, 0.3)
            .vibrato(12.0, 5.0, 0.5)
            .set(p::BREATH, 0.1)
            .amp(0.4, 1.0, 1.0, 1.2)
            .volume(-5.0),
    );
    add(
        0,
        "Wide Pad",
        s().table(0, t::BRIGHTER, 0.4)
            .lfo(0, 0.0, 0.1)
            .route(2, From::Lfo1, D::Position, 0.25)
            .unison(4.0, 9.0, 1.0)
            .set(p::SPREAD, 0.8)
            .air(-30.0, 6000.0, 3.0)
            .amp(1.0, 1.0, 1.0, 2.0)
            .volume(-4.5),
    );
    add(
        0,
        "Dark Pad",
        s().formula(0, f::BRIGHT, 0.2)
            .set(p::PARTIALS, 48.0)
            .filter(0, Type::Low, 700.0, 0.2, 1.0)
            .follow(0, 0.5)
            .env(0, 1.5, 3.0, 0.5, 2.0)
            .route(2, From::Env2, D::Cutoff1, 0.2)
            .unison(2.0, 6.0, 0.7)
            .amp(0.8, 1.0, 1.0, 1.8)
            .volume(-4.0),
    );

    // --- Bells and mallets --------------------------------------------------
    add(
        1,
        "Church Bell",
        s().formula(0, f::BELL, 0.0)
            .set(p::PARTIALS, 32.0)
            .dying(6.0, 0.8)
            .amp(0.001, 8.0, 0.0, 4.0)
            .set(p::SPREAD, 0.3)
            .volume(-5.0),
    );
    add(
        1,
        "Tubular Bell",
        s().formula(0, f::BELL, 1.0)
            .set(p::PARTIALS, 24.0)
            .dying(4.0, 0.6)
            .amp(0.001, 6.0, 0.0, 3.0)
            .set(p::TILT, -1.5)
            .volume(-3.0),
    );
    add(
        1,
        "Marimba",
        s().formula(0, f::BAR, 0.0)
            .set(p::PARTIALS, 8.0)
            .dying(0.6, 1.2)
            .chiff(-24.0, 1500.0, 0.02)
            .amp(0.001, 1.2, 0.0, 0.3)
            .volume(4.0),
    );
    add(
        1,
        "Vibes",
        s().formula(0, f::BAR, 0.3)
            .set(p::PARTIALS, 6.0)
            .dying(2.5, 1.5)
            .lfo(0, 0.0, 5.0)
            .route(2, From::Lfo1, D::Volume, 0.12)
            .amp(0.002, 4.0, 0.0, 1.0)
            .volume(-1.0),
    );

    // --- Organs -----------------------------------------------------------
    add(
        2,
        "Drawbar Organ",
        s().formula(0, f::DRAWBARS, 0.0)
            .set(p::PARTIALS, 9.0)
            .chiff(-30.0, 3000.0, 0.01)
            .vibrato(15.0, 6.5, 0.0)
            .amp(0.005, 1.0, 1.0, 0.05)
            .volume(0.0),
    );
    add(
        2,
        "Full Organ",
        s().formula(0, f::DRAWBARS, 1.0)
            .set(p::PARTIALS, 9.0)
            .filter(0, Type::Low, 9000.0, 0.0, 0.0)
            .chiff(-28.0, 3000.0, 0.01)
            .amp(0.005, 1.0, 1.0, 0.06)
            .volume(-7.0),
    );
    add(
        2,
        "Pipe Organ",
        s().table(0, t::ORGAN, 0.5)
            .set(p::PARTIALS, 64.0)
            .air(-36.0, 2500.0, 2.0)
            .chiff(-20.0, 2000.0, 0.05)
            .amp(0.04, 1.0, 1.0, 0.2)
            .volume(-6.5),
    );
    add(
        2,
        "Reed Organ",
        s().formula(0, f::PULSE, 0.6)
            .set(p::PARTIALS, 40.0)
            .set(p::TILT, -2.0)
            .air(-40.0, 3000.0, 2.0)
            .amp(0.03, 1.0, 1.0, 0.1)
            .volume(-4.0),
    );

    // --- Choirs and vowels ------------------------------------------------
    add(
        3,
        "Ah Choir",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 64.0)
            .filter(1, Type::Vowel, 1000.0, 0.5, 1.0)
            .set(p::VOWEL, 0.0)
            .unison(5.0, 10.0, 0.8)
            .vibrato(20.0, 5.0, 0.3)
            .set(p::BREATH, 0.15)
            .amp(0.3, 1.0, 1.0, 0.8)
            .volume(10.5),
    );
    add(
        3,
        "Oo Choir",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 48.0)
            .filter(1, Type::Vowel, 1000.0, 0.6, 1.0)
            .set(p::VOWEL, 4.0)
            .unison(4.0, 9.0, 0.8)
            .vibrato(18.0, 5.0, 0.4)
            .set(p::BREATH, 0.25)
            .set(p::BREATH_WIDTH, 0.4)
            .air(-36.0, 1500.0, 2.0)
            .set(p::AIR_FOLLOW, 0.5)
            .amp(0.4, 1.0, 1.0, 1.0)
            .volume(5.0),
    );
    add(
        3,
        "Vowel Morph",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 64.0)
            .filter(1, Type::Vowel, 1000.0, 0.5, 1.0)
            .set(p::VOWEL, 2.0)
            .lfo(0, 1.0, 0.25)
            .route(2, From::Lfo1, D::Vowel, 0.5)
            .unison(3.0, 8.0, 0.7)
            .amp(0.2, 1.0, 1.0, 0.8)
            .volume(4.5),
    );
    add(
        3,
        "Talking Lead",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 64.0)
            .mono(true, 0.08)
            .filter(1, Type::Vowel, 1000.0, 0.6, 1.0)
            .set(p::VOWEL, 1.0)
            .env(0, 0.15, 0.4, 0.3, 0.3)
            .route(2, From::Env2, D::Vowel, 0.5)
            .route(3, From::Wheel, D::Vowel, 0.6)
            .vibrato(20.0, 5.5, 0.3)
            .amp(0.01, 1.0, 1.0, 0.2)
            .volume(6.5),
    );

    // --- Glass ------------------------------------------------------------
    add(
        4,
        "Glass Harmonica",
        s().formula(0, f::SINE, 0.0)
            .formula(1, f::STIFF, 0.8)
            .two(0.35)
            .set(p::PARTIALS, 12.0)
            .dying(8.0, 0.5)
            .set(p::BREATH, 0.05)
            .set(p::SPREAD, 0.5)
            .vibrato(6.0, 4.5, 0.2)
            .amp(0.15, 1.0, 1.0, 1.0)
            .volume(-1.5),
    );
    add(
        4,
        "Crystal",
        s().formula(0, f::STIFF, 1.0)
            .set(p::PARTIALS, 24.0)
            .dying(3.0, 1.0)
            .set(p::SPREAD, 0.7)
            .set(p::ODD_PAN, 0.5)
            .amp(0.001, 4.0, 0.0, 2.0)
            .volume(-1.5),
    );
    add(
        4,
        "Glass Pad",
        s().table(0, t::DIGITAL, 0.6)
            .lfo(0, 0.0, 0.15)
            .route(2, From::Lfo1, D::Position, 0.2)
            .filter(0, Type::High, 400.0, 0.1, 1.0)
            .unison(3.0, 7.0, 1.0)
            .set(p::SPREAD, 1.0)
            .amp(1.5, 1.0, 1.0, 2.0)
            .volume(-4.0),
    );

    // --- Evolving ---------------------------------------------------------
    add(
        5,
        "Slow Morph",
        s().formula(0, f::SAW, 0.5)
            .formula(1, f::SQUARE, 0.5)
            .formula(2, f::BELL, 0.5)
            .table(3, t::VOWELS, 0.3)
            .four(0.0, 0.0)
            .lfo(0, 0.0, 0.07)
            .lfo(1, 0.0, 0.11)
            .route(2, From::Lfo1, D::MorphX, 0.5)
            .route(3, From::Lfo2, D::MorphY, 0.5)
            .set(p::MORPH_X, 0.5)
            .set(p::MORPH_Y, 0.5)
            .set(p::BLUR, 0.3)
            .unison(2.0, 6.0, 0.8)
            .amp(1.0, 1.0, 1.0, 2.0)
            .volume(-7.5),
    );
    add(
        5,
        "Shifting Tides",
        s().table(0, t::SWEEP, 0.0)
            .env(0, 4.0, 4.0, 1.0, 3.0)
            .route(2, From::Env2, D::Position, 1.0)
            .lfo(0, 0.0, 0.09)
            .route(3, From::Lfo1, D::Shift, 0.08)
            .unison(3.0, 8.0, 0.9)
            .amp(2.0, 1.0, 1.0, 3.0)
            .volume(-2.5),
    );
    add(
        5,
        "Blurred Sweep",
        s().table(0, t::BUILD, 0.3)
            .lfo(0, 4.0, 3.0)
            .route(2, From::Lfo1, D::Position, 0.6)
            .set(p::BLUR, 0.6)
            .unison(2.0, 5.0, 0.8)
            .amp(0.5, 1.0, 1.0, 1.5)
            .volume(-6.0),
    );
    add(
        5,
        "Phaser Pad",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 128.0)
            .filter(0, Type::Phaser, 800.0, 0.4, 1.0)
            .lfo(0, 1.0, 0.2)
            .route(2, From::Lfo1, D::Cutoff1, 0.25)
            .unison(3.0, 8.0, 0.8)
            .amp(0.5, 1.0, 1.0, 1.5)
            .volume(-0.5),
    );

    // --- Basses -----------------------------------------------------------
    add(
        6,
        "Sub Bass",
        s().formula(0, f::SINE, 0.0)
            .formula(1, f::TRIANGLE, 0.5)
            .two(0.3)
            .set(p::PARTIALS, 8.0)
            .amp(0.003, 0.3, 0.8, 0.1)
            .volume(0.0),
    );
    add(
        6,
        "Saw Bass",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 128.0)
            .filter(0, Type::Low, 400.0, 0.4, 1.0)
            .env(0, 0.001, 0.25, 0.0, 0.2)
            .route(2, From::Env2, D::Cutoff1, 0.5)
            .mono(true, 0.05)
            .amp(0.002, 1.0, 1.0, 0.1)
            .volume(-12.0),
    );
    add(
        6,
        "Formant Bass",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 96.0)
            .filter(0, Type::Low, 1200.0, 0.2, 1.0)
            .filter(1, Type::Vowel, 1000.0, 0.6, 1.0)
            .set(p::VOWEL, 3.0)
            .env(0, 0.01, 0.3, 0.2, 0.2)
            .route(2, From::Env2, D::Vowel, -0.4)
            .mono(false, 0.0)
            .amp(0.003, 1.0, 1.0, 0.1)
            .volume(8.0),
    );
    add(
        6,
        "Hollow Bass",
        s().formula(0, f::SQUARE, 0.5)
            .set(p::PARTIALS, 48.0)
            .set(p::TILT, -3.0)
            .dying(1.5, 1.0)
            .amp(0.003, 1.5, 0.5, 0.15)
            .volume(1.5),
    );

    // --- Leads ------------------------------------------------------------
    add(
        7,
        "Bright Lead",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 128.0)
            .mono(true, 0.06)
            .vibrato(25.0, 5.5, 0.4)
            .unison(2.0, 6.0, 0.5)
            .filter(0, Type::Low, 6000.0, 0.2, 1.0)
            .env(0, 0.005, 0.5, 0.4, 0.3)
            .route(2, From::Env2, D::Cutoff1, 0.25)
            .amp(0.005, 1.0, 1.0, 0.15)
            .volume(-6.0),
    );
    add(
        7,
        "Comb Lead",
        s().formula(0, f::COMB, 0.3)
            .set(p::PARTIALS, 96.0)
            .mono(false, 0.0)
            .env(0, 0.001, 0.6, 0.2, 0.3)
            .route(2, From::Env2, D::Shape, 0.6)
            .vibrato(15.0, 5.5, 0.3)
            .amp(0.003, 1.0, 1.0, 0.15)
            .volume(0.0),
    );
    add(
        7,
        "Whistle",
        s().formula(0, f::SINE, 0.0)
            .set(p::PARTIALS, 3.0)
            .mono(true, 0.1)
            .set(p::BREATH, 0.35)
            .set(p::BREATH_WIDTH, 0.15)
            .vibrato(20.0, 5.0, 0.2)
            .air(-40.0, 3000.0, 1.5)
            .set(p::AIR_FOLLOW, 1.0)
            .amp(0.03, 1.0, 1.0, 0.1)
            .volume(-1.5),
    );
    add(
        7,
        "Square Lead",
        s().formula(0, f::SQUARE, 0.5)
            .set(p::PARTIALS, 96.0)
            .filter(0, Type::Low, 3500.0, 0.25, 1.0)
            .route(2, From::Pressure, D::Cutoff1, 0.3)
            .vibrato(10.0, 5.5, 0.5)
            .amp(0.004, 1.0, 1.0, 0.12)
            .volume(-4.0),
    );

    // --- Plucks -----------------------------------------------------------
    add(
        8,
        "Pluck",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 96.0)
            .dying(0.8, 1.2)
            .chiff(-30.0, 4000.0, 0.01)
            .set(p::PHASES, 2.0)
            .amp(0.001, 1.0, 0.0, 0.3)
            .volume(3.5),
    );
    add(
        8,
        "Harp",
        s().formula(0, f::STIFF, 0.2)
            .set(p::PARTIALS, 32.0)
            .dying(2.0, 1.2)
            .set(p::ODD_EVEN, -0.3)
            .amp(0.001, 3.0, 0.0, 1.0)
            .volume(0.0),
    );
    add(
        8,
        "Kalimba",
        s().formula(0, f::BAR, 0.6)
            .set(p::PARTIALS, 6.0)
            .dying(0.6, 1.5)
            .chiff(-26.0, 2500.0, 0.008)
            .amp(0.001, 1.5, 0.0, 0.5)
            .volume(4.0),
    );
    add(
        8,
        "Spectral Pluck",
        s().formula(0, f::BRIGHT, 0.7)
            .set(p::PARTIALS, 160.0)
            .dying(0.6, 1.0)
            .set(p::SPREAD, 0.6)
            // Its partials' peaks apart, so that the strike is not one spike.
            .set(p::PHASES, 2.0)
            .amp(0.001, 1.5, 0.0, 0.4)
            .volume(1.5),
    );

    // --- Drones and noises --------------------------------------------------
    add(
        9,
        "Wind",
        s().formula(0, f::SINE, 0.0)
            .level(0, -36.0)
            .air(-6.0, 800.0, 3.0)
            .lfo(0, 4.0, 0.3)
            .route(2, From::Lfo1, D::Air, 0.15)
            .set(p::NOISE_WIDTH, 1.0)
            .amp(1.5, 1.0, 1.0, 2.0)
            .volume(5.0),
    );
    add(
        9,
        "Breath Drone",
        s().formula(0, f::UNDERTONES, 0.6)
            .formula(1, f::DRUM, 0.2)
            .two(0.3)
            .set(p::PARTIALS, 24.0)
            .set(p::BREATH, 0.4)
            .air(-30.0, 1200.0, 2.0)
            .lfo(0, 0.0, 0.05)
            .route(2, From::Lfo1, D::Tilt, 0.3)
            .amp(2.0, 1.0, 1.0, 3.0)
            .volume(-1.5),
    );
    add(
        9,
        "Comb Drone",
        s().formula(0, f::SAW, 0.5)
            .set(p::PARTIALS, 192.0)
            .filter(0, Type::Comb, 400.0, 0.7, 1.0)
            .follow(0, 1.0)
            .lfo(0, 0.0, 0.03)
            .route(2, From::Lfo1, D::Cutoff1, 0.12)
            .unison(3.0, 4.0, 1.0)
            .amp(1.5, 1.0, 1.0, 3.0)
            .volume(8.0),
    );
    add(
        9,
        "Surf",
        s().formula(0, f::SINE, 0.0)
            .level(0, -36.0)
            .air(-3.0, 1500.0, 5.0)
            .lfo(0, 0.0, 0.12)
            .route(2, From::Lfo1, D::Air, 0.25)
            .set(p::NOISE_WIDTH, 1.0)
            .amp(2.0, 1.0, 1.0, 3.0)
            .volume(-8.5),
    );
    out
}

/// Every one of them.
pub static PRESETS: LazyLock<Vec<Preset>> = LazyLock::new(all);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_family_has_some_and_every_name_is_its_own() {
        let mut names = std::collections::HashSet::new();
        for p in PRESETS.iter() {
            assert!(names.insert(p.name), "{} twice", p.name);
        }
        for f in FAMILIES {
            let n = PRESETS.iter().filter(|p| p.family == f).count();
            assert!((3..=5).contains(&n), "{f}: {n}");
        }
        assert!((30..=40).contains(&PRESETS.len()));
    }
}
