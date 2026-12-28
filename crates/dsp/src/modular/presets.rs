//! **The sounds that come with the semi-modular**, in families, each as the
//! knobs that are not where they rest (cables included).
//!
//! Models are named by name (`Build::filter`, `Build::effect`), so a sound
//! asks for "Diode Ladder" and gets it once the shelf has one, and the plain
//! filter until then. Every preset is as loud as the others
//! (`tests/modular_presets.rs` plays each and measures it).

use std::sync::OnceLock;

use super::jacks::{inp, out, CABLES};
use super::params::{self as p, *};
use crate::analog::{filters, fx, osc};

/// What a preset is for. They are listed in this order.
pub const FAMILIES: [&str; 10] = [
    "Basses",
    "Leads",
    "Pads",
    "Brass",
    "Keys",
    "Plucks",
    "Percussion",
    "West Coast",
    "Drones and Noises",
    "Sequences",
];

pub struct Preset {
    pub name: &'static str,
    pub family: &'static str,
    pub sets: Vec<(u32, f32)>,
}

/// A preset being written.
struct Build {
    sets: Vec<(u32, f32)>,
    cables: usize,
}

impl Build {
    fn new() -> Self {
        Self {
            sets: Vec::new(),
            cables: 0,
        }
    }

    fn set(mut self, id: u32, v: f32) -> Self {
        self.sets.retain(|s| s.0 != id);
        self.sets.push((id, v));
        self
    }

    fn sets(mut self, list: &[(u32, f32)]) -> Self {
        for &(id, v) in list {
            self = self.set(id, v);
        }
        self
    }

    /// Oscillator `n` (0 or 1) as `model`, sending `wave` to the mixer.
    fn vco(self, n: usize, model: &str, wave: usize) -> Self {
        let m = osc::MODELS
            .iter()
            .position(|m| m.name == model)
            .unwrap_or(0);
        let picked = pick_model(
            vco(n, MODEL),
            vco(n, OSC_KNOBS),
            N_OSC_KNOBS,
            m,
            osc::MODELS,
        );
        self.sets(&picked).set(vco(n, WAVE), wave as f32)
    }

    /// One of the model's own knobs, by name, as its value.
    fn own(self, n: usize, knob: &str, v: f32) -> Self {
        let m = self.value(vco(n, MODEL)) as usize;
        let Some((k, info)) = osc::MODELS[m]
            .knobs
            .iter()
            .enumerate()
            .find(|(_, k)| k.name == knob)
        else {
            panic!("{} has no knob named {knob}", osc::MODELS[m].name);
        };
        self.set(vco(n, OSC_KNOBS + k as u32), knob_place(info, v))
    }

    fn value(&self, id: u32) -> f32 {
        self.sets
            .iter()
            .rev()
            .find(|s| s.0 == id)
            .map_or_else(|| defaults()[id as usize], |s| s.1)
    }

    fn tune(self, n: usize, octave: f32, semi: f32, fine: f32) -> Self {
        self.set(vco(n, OCTAVE), octave)
            .set(vco(n, SEMI), semi)
            .set(vco(n, FINE), fine)
    }

    /// The filter, by name.
    fn filter(self, model: &str, cutoff: f32, resonance: f32) -> Self {
        let m = filters::MODELS
            .iter()
            .position(|m| m.name == model)
            .unwrap_or_else(|| panic!("there is no filter named {model}"));
        let picked = pick_model(
            FILTER_MODEL,
            FILTER_KNOBS,
            crate::analog::MAX_KNOBS,
            m,
            filters::MODELS,
        );
        self.sets(&picked)
            .set(CUTOFF, cutoff)
            .set(RESONANCE, resonance)
    }

    /// One of the filter model's own knobs, by name, as its value (a
    /// switch's position by its name).
    fn filter_knob(self, knob: &str, v: &str) -> Self {
        let m = self.value(FILTER_MODEL) as usize;
        let Some((k, info)) = filters::MODELS[m]
            .knobs
            .iter()
            .enumerate()
            .find(|(_, k)| k.name == knob)
        else {
            panic!("{} has no knob named {knob}", filters::MODELS[m].name);
        };
        let at = match info.steps.iter().position(|s| *s == v) {
            Some(step) => step as f32,
            None => v
                .parse()
                .unwrap_or_else(|_| panic!("{knob} has no step named {v}")),
        };
        self.set(FILTER_KNOBS + k as u32, knob_place(info, at))
    }

    /// How far the envelope, the LFO and the key move the cutoff.
    fn moves(self, env: f32, lfo: f32, key: f32) -> Self {
        self.set(FILTER_ENV, env)
            .set(FILTER_LFO, lfo)
            .set(FILTER_KEY, key)
    }

    /// An effect in `slot`, by name, and how much of it is heard.
    fn effect(self, slot: usize, model: &str, amount: f32) -> Self {
        let m = fx::MODELS
            .iter()
            .position(|m| m.name == model)
            .unwrap_or_else(|| panic!("there is no effect named {model}"));
        let picked = pick_model(
            p::fx(slot, FX_MODEL),
            p::fx(slot, FX_KNOBS),
            crate::analog::MAX_KNOBS,
            m,
            fx::MODELS,
        );
        self.sets(&picked).set(p::fx(slot, FX_AMOUNT), amount)
    }

    fn env(self, n: usize, a: f32, d: f32, s: f32, r: f32) -> Self {
        let base = [ENV1, ENV2][n];
        self.set(base, a)
            .set(base + 1, d)
            .set(base + 2, s)
            .set(base + 3, r)
    }

    /// The mixer's levels: VCO 1, VCO 2, sub, noise, ring, feedback.
    fn mix(self, levels: [f32; 6]) -> Self {
        let mut b = self;
        for (i, v) in levels.into_iter().enumerate() {
            b = b.set(MIX + i as u32, v);
        }
        b
    }

    fn lfo(self, n: usize, rate: f32, shape: usize) -> Self {
        let base = [LFO1, LFO2][n];
        self.set(base, rate).set(base + 1, shape as f32)
    }

    fn mono(self, glide: f32, legato: bool) -> Self {
        self.set(VOICES, 1.0)
            .set(GLIDE, glide)
            .set(LEGATO, if legato { 1.0 } else { 0.0 })
    }

    fn cable(mut self, from: u8, to: u8, amount: f32) -> Self {
        let c = self.cables;
        assert!(c < CABLES);
        self.cables += 1;
        self.set(cable_from(c), from as f32)
            .set(cable_to(c), to as f32)
            .set(cable_amount(c), amount)
    }

    fn level(self, v: f32) -> Self {
        self.set(LEVEL, v)
    }

    /// Only what is not where it rests.
    fn done(self) -> Vec<(u32, f32)> {
        let d = defaults();
        let mut sets: Vec<(u32, f32)> = self
            .sets
            .into_iter()
            .filter(|&(id, v)| d[id as usize] != v)
            .collect();
        sets.sort_by_key(|s| s.0);
        sets
    }
}

const SAW: usize = 0;
const PULSE: usize = 1;
const TRI: usize = 2;
const SINE: usize = 3;

fn vin(n: usize, k: u8) -> u8 {
    [inp::VCO1, inp::VCO2][n] + k
}

pub fn all() -> &'static [Preset] {
    static ALL: OnceLock<Vec<Preset>> = OnceLock::new();
    ALL.get_or_init(make)
}

/// The one called `name`.
pub fn named(name: &str) -> Option<&'static Preset> {
    all().iter().find(|p| p.name == name)
}

fn make() -> Vec<Preset> {
    let mut list = Vec::new();
    let mut add = |family: &'static str, name: &'static str, b: Build| {
        list.push(Preset {
            name,
            family,
            sets: b.done(),
        })
    };
    let b = Build::new;

    // -- Basses --
    add(
        "Basses",
        "Round Bass",
        b().level(0.76)
            .vco(0, "Saw Core", SAW)
            .vco(1, "CEM3340", PULSE)
            .tune(1, -1.0, 0.0, 4.0)
            .mix([0.8, 0.6, 0.0, 0.0, 0.0, 0.0])
            .filter("Ladder", 320.0, 0.3)
            .moves(0.45, 0.0, 0.5)
            .env(0, 0.002, 0.25, 0.1, 0.1)
            .env(1, 0.002, 0.5, 0.8, 0.08)
            .mono(0.02, true),
    );
    add(
        "Basses",
        "Acid Squelch",
        b().level(1.50)
            .vco(0, "Saw Core", SAW)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Diode ladder", 420.0, 0.8)
            .moves(0.65, 0.0, 0.6)
            .set(FILTER_DRIVE, 0.6)
            .env(0, 0.001, 0.18, 0.0, 0.08)
            .env(1, 0.001, 0.3, 0.7, 0.05)
            .set(GLIDE_KIND, 1.0)
            .mono(0.06, true),
    );
    add(
        "Basses",
        "Juno Sub Bass",
        b().level(0.50)
            .vco(0, "DCO", PULSE)
            .vco(1, "DCO", SAW)
            .mix([0.7, 0.0, 0.8, 0.0, 0.0, 0.0])
            .filter("OTA 4-pole", 420.0, 0.1)
            .moves(0.3, 0.0, 0.5)
            .env(0, 0.003, 0.3, 0.2, 0.1)
            .env(1, 0.002, 0.4, 0.9, 0.08)
            .mono(0.0, false),
    );
    add(
        "Basses",
        "Sync Growl",
        b().level(0.75)
            .vco(0, "CEM3340", SAW)
            .vco(1, "CEM3340", SAW)
            .tune(1, 0.0, 7.0, 0.0)
            .set(vco(1, SYNC), 1.0)
            .set(vco(1, EXP_FM), 0.5)
            .mix([0.0, 0.9, 0.5, 0.0, 0.0, 0.0])
            .filter("Ladder", 700.0, 0.25)
            .moves(0.4, 0.0, 0.5)
            .env(0, 0.001, 0.35, 0.2, 0.1)
            .env(1, 0.002, 0.5, 0.8, 0.1)
            .mono(0.0, false),
    );
    add(
        "Basses",
        "FM Thump",
        b().level(0.67)
            .vco(0, "Triangle Core", TRI)
            .vco(1, "Triangle Core", SINE)
            .set(vco(0, LIN_FM), 0.9)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Clean", 2500.0, 0.0)
            .moves(0.2, 0.0, 0.5)
            // The ring as a VCA: the second oscillator, by the envelope, into
            // the first's FM, so the thump is bright only as it starts.
            .set(RING_KIND, 1.0)
            .cable(out::ENV1, inp::RING_B, 1.0)
            .cable(out::RING, vin(0, inp::LIN_FM), 1.0)
            .env(0, 0.001, 0.12, 0.0, 0.1)
            .env(1, 0.001, 0.6, 0.6, 0.1)
            .mono(0.0, false),
    );
    add(
        "Basses",
        "Wide Detuned Bass",
        b().level(0.51)
            .vco(0, "MS-20", SAW)
            .vco(1, "MS-20", SAW)
            .tune(0, -1.0, 0.0, -9.0)
            .tune(1, -1.0, 0.0, 9.0)
            .mix([0.7, 0.7, 0.0, 0.0, 0.0, 0.0])
            .filter("Sallen-Key", 550.0, 0.45)
            .moves(0.45, 0.0, 0.5)
            .env(0, 0.002, 0.3, 0.25, 0.1)
            .env(1, 0.002, 0.6, 0.85, 0.08)
            .mono(0.0, false),
    );

    // -- Leads --
    add(
        "Leads",
        "Fat Lead",
        b().level(0.73)
            .vco(0, "Saw Core", SAW)
            .vco(1, "Saw Core", SAW)
            .tune(1, 0.0, 0.0, 8.0)
            .mix([0.7, 0.7, 0.0, 0.0, 0.0, 0.0])
            .filter("Ladder", 1400.0, 0.3)
            .moves(0.35, 0.0, 0.7)
            .env(0, 0.01, 0.5, 0.4, 0.2)
            .env(1, 0.005, 0.3, 0.9, 0.2)
            .set(VIBRATO, 0.6)
            .mono(0.08, true)
            .effect(1, "BBD Delay", 0.3),
    );
    add(
        "Leads",
        "Sync Sweep",
        b().level(0.77)
            .vco(0, "CEM3340", SAW)
            .vco(1, "CEM3340", SAW)
            .tune(1, 1.0, 0.0, 0.0)
            .set(vco(1, SYNC), 1.0)
            .set(vco(1, EXP_FM), 0.7)
            .mix([0.2, 0.9, 0.0, 0.0, 0.0, 0.0])
            .filter("Ladder", 3000.0, 0.15)
            .moves(0.2, 0.0, 0.7)
            .env(0, 0.002, 0.8, 0.1, 0.3)
            .env(1, 0.005, 0.4, 0.85, 0.25)
            .mono(0.03, true)
            .effect(1, "BBD Delay", 0.25),
    );
    add(
        "Leads",
        "Screaming Ladder",
        b().level(1.16)
            .vco(0, "Saw Core", SAW)
            .vco(1, "Saw Core", PULSE)
            .tune(1, 0.0, 0.0, -6.0)
            .mix([0.8, 0.5, 0.0, 0.0, 0.0, 0.0])
            .set(MIX_DRIVE, 0.5)
            .filter("Ladder", 900.0, 0.88)
            .moves(0.5, 0.15, 0.8)
            .env(0, 0.02, 0.6, 0.35, 0.3)
            .env(1, 0.005, 0.3, 0.9, 0.25)
            .lfo(0, 5.0, 0)
            .mono(0.05, true)
            .effect(1, "Tape Echo", 0.3),
    );
    add(
        "Leads",
        "MS-20 Square",
        b().level(0.46)
            .vco(0, "MS-20", PULSE)
            .vco(1, "MS-20", PULSE)
            .set(vco(0, WIDTH), 0.35)
            .set(vco(0, PWM), 0.3)
            .tune(1, 0.0, 0.0, 5.0)
            .mix([0.8, 0.4, 0.0, 0.0, 0.0, 0.0])
            .filter("Sallen-Key", 1800.0, 0.55)
            .moves(0.35, 0.0, 0.7)
            .env(0, 0.005, 0.4, 0.4, 0.2)
            .env(1, 0.005, 0.3, 0.9, 0.2)
            .lfo(0, 0.4, 1)
            .mono(0.04, true),
    );
    add(
        "Leads",
        "Ring Lead",
        b().level(0.78)
            .vco(0, "ARP 2600", SAW)
            .vco(1, "ARP 2600", TRI)
            .tune(1, 1.0, 7.0, 3.0)
            .mix([0.6, 0.0, 0.0, 0.0, 0.8, 0.0])
            .filter("SSM2040", 2400.0, 0.3)
            .moves(0.3, 0.0, 0.7)
            .env(0, 0.005, 0.5, 0.5, 0.3)
            .env(1, 0.005, 0.3, 0.9, 0.3)
            .mono(0.05, true)
            .effect(1, "Tape Echo", 0.25),
    );

    // -- Pads --
    add(
        "Pads",
        "Warm Pad",
        b().level(0.64)
            .vco(0, "CEM3340", SAW)
            .vco(1, "CEM3340", SAW)
            .tune(1, 0.0, 0.0, 9.0)
            .mix([0.6, 0.6, 0.0, 0.0, 0.0, 0.0])
            .filter("CEM3320", 1100.0, 0.25)
            .moves(0.25, 0.08, 0.5)
            .env(0, 1.0, 2.0, 0.5, 1.5)
            .env(1, 1.2, 1.0, 0.9, 1.8)
            .lfo(0, 0.25, 0)
            .set(ANALOG, 0.5)
            .effect(0, "Dimension", 0.7),
    );
    add(
        "Pads",
        "PWM Strings",
        b().level(0.40)
            .vco(0, "DCO", PULSE)
            .vco(1, "DCO", SAW)
            .tune(1, 0.0, 0.0, 0.0)
            .set(vco(0, PWM), 0.7)
            .mix([0.7, 0.3, 0.3, 0.0, 0.0, 0.0])
            .filter("OTA 4-pole", 1600.0, 0.15)
            .filter_knob("Slope", "12 dB")
            .moves(0.15, 0.0, 0.6)
            .env(0, 0.6, 1.0, 0.7, 1.0)
            .env(1, 0.5, 1.0, 0.9, 1.2)
            .lfo(0, 0.6, 1)
            .effect(0, "String Ensemble", 0.8),
    );
    add(
        "Pads",
        "Glass Pad",
        b().level(0.38)
            .vco(0, "Triangle Core", SINE)
            .vco(1, "Triangle Core", SINE)
            .tune(1, 0.0, 7.0, 3.0)
            .mix([0.7, 0.5, 0.0, 0.0, 0.0, 0.0])
            .set(FOLD, 0.15)
            .filter("State-variable", 5000.0, 0.1)
            .moves(0.0, 0.0, 0.3)
            .env(1, 1.5, 1.0, 0.9, 2.0)
            .lfo(1, 0.13, 0)
            .cable(out::LFO2, inp::FOLD_CV, 0.15)
            .effect(1, "Plate Reverb", 0.35),
    );
    add(
        "Pads",
        "Drifting Pad",
        b().level(0.56)
            .vco(0, "ARP 2600", SAW)
            .vco(1, "ARP 2600", PULSE)
            .tune(1, 0.0, 0.0, -7.0)
            .set(vco(1, WIDTH), 0.3)
            .mix([0.6, 0.5, 0.0, 0.0, 0.0, 0.0])
            .filter("Ladder", 900.0, 0.35)
            .moves(0.2, 0.15, 0.5)
            .env(0, 1.5, 2.0, 0.6, 2.0)
            .env(1, 1.5, 1.0, 0.9, 2.5)
            .lfo(0, 0.09, 0)
            .set(ANALOG, 0.9)
            .effect(0, "BBD Flanger", 0.4),
    );

    // -- Brass --
    add(
        "Brass",
        "Analog Brass",
        b().level(0.49)
            .vco(0, "Saw Core", SAW)
            .vco(1, "Saw Core", SAW)
            .tune(1, 0.0, 0.0, 6.0)
            .mix([0.7, 0.7, 0.0, 0.0, 0.0, 0.0])
            .filter("Ladder", 650.0, 0.15)
            .moves(0.5, 0.0, 0.6)
            .env(0, 0.09, 0.6, 0.45, 0.25)
            .env(1, 0.05, 0.4, 0.85, 0.25)
            .effect(0, "Juno Chorus", 0.3),
    );
    add(
        "Brass",
        "Brass Section",
        b().level(0.50)
            .vco(0, "CEM3340", SAW)
            .vco(1, "CEM3340", SAW)
            .tune(1, 0.0, 0.0, -8.0)
            .mix([0.7, 0.7, 0.0, 0.0, 0.0, 0.0])
            .filter("CEM3320", 800.0, 0.2)
            .moves(0.45, 0.0, 0.6)
            .env(0, 0.15, 0.8, 0.55, 0.35)
            .env(1, 0.08, 0.5, 0.85, 0.35)
            .set(ANALOG, 0.45)
            .effect(0, "Juno Chorus", 0.4),
    );
    add(
        "Brass",
        "Bright Horn",
        b().level(0.60)
            .vco(0, "MS-20", SAW)
            .vco(1, "MS-20", PULSE)
            .set(vco(1, WIDTH), 0.4)
            .mix([0.8, 0.4, 0.0, 0.0, 0.0, 0.0])
            .filter("Sallen-Key", 1100.0, 0.3)
            .moves(0.45, 0.0, 0.7)
            .env(0, 0.04, 0.4, 0.5, 0.2)
            .env(1, 0.03, 0.3, 0.9, 0.2)
            .mono(0.02, true),
    );

    // -- Keys --
    add(
        "Keys",
        "Poly Keys",
        b().level(0.47)
            .vco(0, "CEM3340", PULSE)
            .vco(1, "CEM3340", SAW)
            .set(vco(0, WIDTH), 0.35)
            .tune(1, 0.0, 0.0, 5.0)
            .mix([0.7, 0.4, 0.0, 0.0, 0.0, 0.0])
            .filter("CEM3320", 1800.0, 0.15)
            .moves(0.3, 0.0, 0.8)
            .env(0, 0.002, 0.8, 0.2, 0.3)
            .env(1, 0.002, 1.4, 0.0, 0.3)
            .effect(0, "Phaser", 0.5),
    );
    add(
        "Keys",
        "Bell Piano",
        b().level(0.48)
            .vco(0, "Triangle Core", SINE)
            .vco(1, "Triangle Core", SINE)
            .tune(1, 2.0, 2.0, 0.0)
            .set(vco(0, LIN_FM), 0.35)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Clean", 6000.0, 0.0)
            .moves(0.0, 0.0, 0.3)
            .env(1, 0.002, 1.8, 0.0, 0.4)
            .set(RING_KIND, 1.0)
            .cable(out::ENV1, inp::RING_B, 1.0)
            .cable(out::RING, vin(0, inp::LIN_FM), 1.0)
            .env(0, 0.002, 0.4, 0.0, 0.3)
            .effect(1, "Plate Reverb", 0.25),
    );
    add(
        "Keys",
        "Clav",
        b().level(1.25)
            .vco(0, "CEM3340", PULSE)
            .set(vco(0, WIDTH), 0.12)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("State-variable", 2400.0, 0.45)
            .filter_knob("Band pass", "On")
            .moves(0.4, 0.0, 0.8)
            .env(0, 0.001, 0.2, 0.0, 0.1)
            .env(1, 0.001, 0.6, 0.0, 0.1)
            .effect(0, "Phaser", 0.6),
    );

    // -- Plucks --
    add(
        "Plucks",
        "Pluck",
        b().level(0.76)
            .vco(0, "Saw Core", SAW)
            .vco(1, "Saw Core", PULSE)
            .tune(1, 1.0, 0.0, 3.0)
            .mix([0.8, 0.3, 0.0, 0.0, 0.0, 0.0])
            .filter("Ladder", 300.0, 0.25)
            .moves(0.75, 0.0, 0.7)
            .env(0, 0.001, 0.15, 0.0, 0.15)
            .env(1, 0.001, 0.5, 0.0, 0.3),
    );
    add(
        "Plucks",
        "Wooden Pluck",
        b().level(0.83)
            .vco(0, "Triangle Core", TRI)
            .mix([0.8, 0.0, 0.0, 0.3, 0.0, 0.0])
            .set(NOISE_KIND, 1.0)
            .filter("State-variable", 900.0, 0.2)
            .moves(0.6, 0.0, 0.8)
            .env(0, 0.001, 0.06, 0.0, 0.05)
            .env(1, 0.001, 0.25, 0.0, 0.15)
            .effect(1, "Spring Reverb", 0.2),
    );
    add(
        "Plucks",
        "Harp Pluck",
        b().level(0.58)
            .vco(0, "ARP 2600", SINE)
            .vco(1, "ARP 2600", TRI)
            .tune(1, 1.0, 0.0, 0.0)
            .mix([0.7, 0.4, 0.0, 0.0, 0.0, 0.0])
            .filter("CEM3320", 3500.0, 0.1)
            .moves(0.25, 0.0, 0.6)
            .env(0, 0.001, 0.3, 0.0, 0.3)
            .env(1, 0.001, 1.2, 0.0, 0.8)
            .effect(1, "Plate Reverb", 0.3),
    );

    // -- Percussion --
    add(
        "Percussion",
        "Analog Kick",
        b().level(0.31)
            .vco(0, "ARP 2600", SINE)
            .tune(0, -2.0, 0.0, 0.0)
            .set(vco(0, EXP_FM), 1.0)
            .mix([1.0, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Clean", 18_000.0, 0.0)
            .moves(0.0, 0.0, 0.0)
            .env(0, 0.001, 0.05, 0.0, 0.05)
            .env(1, 0.001, 0.4, 0.0, 0.3)
            .set(VCA_MODE, 0.0)
            .set(VCA_VELOCITY, 0.3),
    );
    add(
        "Percussion",
        "Noise Snare",
        b().level(0.808)
            .vco(0, "Triangle Core", TRI)
            .tune(0, -1.0, 0.0, 0.0)
            .mix([0.5, 0.0, 0.0, 0.9, 0.0, 0.0])
            .filter("State-variable", 5000.0, 0.2)
            .moves(0.3, 0.0, 0.0)
            .env(0, 0.001, 0.1, 0.0, 0.1)
            .env(1, 0.001, 0.18, 0.0, 0.15)
            .set(VCA_VELOCITY, 0.4),
    );
    add(
        "Percussion",
        "Metal Hat",
        b().level(1.15)
            .vco(0, "CEM3340", PULSE)
            .vco(1, "CEM3340", PULSE)
            .tune(0, 2.0, 0.0, 0.0)
            .tune(1, 2.0, 6.0, 37.0)
            .mix([0.0, 0.0, 0.0, 0.3, 1.0, 0.0])
            .set(RING_KIND, 0.0)
            .filter("CMOS", 7000.0, 0.3)
            .filter_knob("Mode", "High pass")
            .moves(0.0, 0.0, 0.0)
            .env(1, 0.001, 0.06, 0.0, 0.05)
            .set(VCA_VELOCITY, 0.5),
    );
    add(
        "Percussion",
        "Tom",
        b().level(0.33)
            .vco(0, "Triangle Core", SINE)
            .tune(0, -1.0, 0.0, 0.0)
            .set(vco(0, EXP_FM), 0.35)
            .mix([0.9, 0.0, 0.0, 0.08, 0.0, 0.0])
            .filter("Clean", 4000.0, 0.0)
            .moves(0.0, 0.0, 0.0)
            .env(0, 0.001, 0.15, 0.0, 0.1)
            .env(1, 0.001, 0.45, 0.0, 0.3)
            .set(VCA_MODE, 0.0),
    );

    // -- West Coast --
    add(
        "West Coast",
        "Complex Bong",
        b().level(0.71)
            .vco(0, "Complex", SAW)
            .own(0, "Ratio", 1.5)
            .own(0, "Index", 1.2)
            .own(0, "Timbre", 0.5)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Low-pass gate", 180.0, 0.1)
            .moves(0.95, 0.0, 0.5)
            .env(0, 0.001, 0.35, 0.0, 0.3)
            .env(1, 0.001, 0.4, 0.0, 0.3)
            .cable(out::ENV1, inp::VCA_CV, 1.0)
            .effect(1, "Spring Reverb", 0.3),
    );
    add(
        "West Coast",
        "Folded Bass",
        b().level(0.59)
            .vco(0, "Triangle Core", SINE)
            .tune(0, -1.0, 0.0, 0.0)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .set(FOLD, 0.15)
            .set(FOLD_SYMMETRY, 0.2)
            .filter("Clean", 4000.0, 0.0)
            .moves(0.0, 0.0, 0.5)
            .env(0, 0.002, 0.3, 0.1, 0.15)
            .cable(out::ENV1, inp::FOLD_CV, 0.6)
            .mono(0.0, false),
    );
    add(
        "West Coast",
        "Timbre Sweep",
        b().level(0.38)
            .vco(0, "Complex", SAW)
            .own(0, "Ratio", 2.0)
            .own(0, "Index", 0.6)
            .own(0, "Timbre", 0.2)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Clean", 8000.0, 0.0)
            .moves(0.0, 0.0, 0.3)
            .env(1, 0.3, 1.0, 0.8, 1.2)
            .lfo(0, 0.2, 1)
            .set(FOLD, 0.1)
            .cable(out::LFO1, inp::FOLD_CV, 0.3)
            .effect(1, "Plate Reverb", 0.25),
    );
    add(
        "West Coast",
        "Struck Metal",
        b().level(0.56)
            .vco(0, "Complex", SINE)
            .own(0, "Ratio", 3.53)
            .own(0, "Index", 2.2)
            .mix([0.9, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Low-pass gate", 300.0, 0.0)
            .moves(0.9, 0.0, 0.6)
            .env(0, 0.001, 0.8, 0.0, 0.6)
            .cable(out::ENV1, inp::VCA_CV, 1.0)
            .effect(1, "Spring Reverb", 0.35)
            .effect(2, "Frequency Shifter", 0.3),
    );

    // -- Drones and Noises --
    add(
        "Drones and Noises",
        "Fifths Drone",
        b().level(0.39)
            .vco(0, "ARP 2600", SAW)
            .vco(1, "ARP 2600", SAW)
            .tune(0, -1.0, 0.0, 0.0)
            .tune(1, -1.0, 7.0, 2.0)
            .mix([0.6, 0.6, 0.0, 0.0, 0.0, 0.0])
            .filter("Diode pairs", 500.0, 0.6)
            .moves(0.0, 0.4, 0.3)
            .lfo(0, 0.07, 0)
            .set(VCA_BASE, 0.5)
            .env(1, 2.0, 1.0, 0.5, 3.0)
            .set(VOICES, 1.0)
            .set(ANALOG, 0.8)
            .effect(1, "Plate Reverb", 0.4),
    );
    add(
        "Drones and Noises",
        "Wind",
        b().level(0.615)
            .mix([0.0, 0.0, 0.0, 0.9, 0.0, 0.0])
            .set(NOISE_KIND, 1.0)
            .filter("Pole mixer", 700.0, 0.75)
            .filter_knob("Mode", "BP4")
            .moves(0.0, 0.6, 0.3)
            .lfo(0, 0.11, 5)
            .env(1, 1.5, 1.0, 0.9, 2.5)
            .cable(out::SLEW, inp::CUTOFF + 1, 1.0)
            .cable(out::LFO1, inp::SLEW_IN, 1.0)
            .set(SLEW_RISE, 1.5)
            .set(SLEW_FALL, 1.5)
            .set(VOICES, 2.0)
            .effect(1, "Plate Reverb", 0.3),
    );
    add(
        "Drones and Noises",
        "Feedback Howl",
        b().level(0.63)
            .vco(0, "Saw Core", PULSE)
            .mix([0.4, 0.0, 0.0, 0.1, 0.0, 0.7])
            .set(MIX_DRIVE, 0.7)
            .filter("Diode pairs", 900.0, 0.6)
            .moves(0.3, 0.2, 0.5)
            .env(1, 0.3, 1.0, 0.8, 1.0)
            .mono(0.0, false),
    );
    add(
        "Drones and Noises",
        "Transistor Rain",
        b().level(0.78)
            .mix([0.0, 0.0, 0.0, 0.9, 0.0, 0.0])
            .set(NOISE_KIND, 3.0)
            .filter("Slewing", 1500.0, 0.6)
            .filter_knob("Mode", "Band pass")
            .moves(0.0, 0.0, 0.0)
            .lfo(0, 9.0, 4)
            .cable(out::SH, inp::CUTOFF + 1, 0.8)
            .set(FILTER_LFO, 1.0)
            .env(1, 0.5, 1.0, 0.9, 1.5)
            .set(VOICES, 2.0),
    );

    // -- Sequences: hold a key --
    add(
        "Sequences",
        "Random Steps",
        b().level(1.50)
            .vco(0, "CEM3340", SAW)
            .vco(1, "CEM3340", PULSE)
            .tune(1, -1.0, 0.0, 0.0)
            .mix([0.7, 0.4, 0.0, 0.0, 0.0, 0.0])
            .filter("Ladder", 600.0, 0.5)
            .moves(0.5, 0.0, 0.6)
            .lfo(0, 6.0, 4)
            .cable(out::PITCH, vin(0, inp::PITCH), 1.0)
            .cable(out::SH, vin(0, inp::PITCH), 0.25)
            .cable(out::PITCH, vin(1, inp::PITCH), 1.0)
            .cable(out::SH, vin(1, inp::PITCH), 0.25)
            .cable(out::LFO1, inp::ENV1_GATE, 1.0)
            .cable(out::LFO1, inp::ENV2_GATE, 1.0)
            .env(0, 0.001, 0.15, 0.0, 0.05)
            .env(1, 0.001, 0.2, 0.3, 0.05)
            .mono(0.0, false)
            .effect(1, "Tape Echo", 0.35),
    );
    add(
        "Sequences",
        "Fifth Arpeggio",
        b().level(1.33)
            .vco(0, "DCO", SAW)
            .mix([0.8, 0.0, 0.5, 0.0, 0.0, 0.0])
            .filter("OTA 4-pole", 900.0, 0.4)
            .moves(0.45, 0.0, 0.6)
            .lfo(0, 8.0, 4)
            .lfo(1, 2.0, 4)
            .cable(out::PITCH, vin(0, inp::PITCH), 1.0)
            .cable(out::LFO2, vin(0, inp::PITCH), 0.29)
            .cable(out::LFO1, inp::ENV1_GATE, 1.0)
            .cable(out::LFO1, inp::ENV2_GATE, 1.0)
            .env(0, 0.001, 0.08, 0.0, 0.05)
            .env(1, 0.001, 0.16, 0.2, 0.05)
            .mono(0.0, false)
            .effect(1, "BBD Delay", 0.35),
    );
    add(
        "Sequences",
        "Bouncing Function",
        b().level(0.96)
            .vco(0, "Triangle Core", SINE)
            .vco(1, "Triangle Core", SINE)
            .tune(1, 1.0, 7.0, 0.0)
            .set(vco(0, LIN_FM), 0.6)
            .mix([0.8, 0.0, 0.0, 0.0, 0.0, 0.0])
            .filter("Low-pass gate", 400.0, 0.0)
            .moves(0.9, 0.0, 0.5)
            .set(FUNC_LOOP, 1.0)
            .set(FUNC_RISE, 0.002)
            .set(FUNC_FALL, 0.25)
            .set(FUNC_SHAPE, 0.7)
            .cable(out::FUNC, inp::CUTOFF, 1.0)
            .cable(out::FUNC, inp::VCA_CV, 1.0)
            .cable(out::FUNC, vin(0, inp::LIN_FM), 1.0)
            .mono(0.0, false)
            .effect(1, "Spring Reverb", 0.3),
    );
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_enough_in_every_family_and_every_name_is_its_own() {
        let all = all();
        assert!((30..=50).contains(&all.len()), "{}", all.len());
        for f in FAMILIES {
            assert!(all.iter().filter(|p| p.family == f).count() >= 3, "{f}");
        }
        let mut names: Vec<_> = all.iter().map(|p| p.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
    }
}
