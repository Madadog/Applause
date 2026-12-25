//! **The knobs**, by number. A number is saved in projects and never changes
//! its meaning; what is new is added at the end.
//!
//! The cables are knobs too: three each (where from, where to, how much), so
//! that a preset, an undo, an automation lane and the generic editor treat a
//! cable as they treat anything else. The patch is a short list of numbers
//! out of two fixed lists of jacks, which is what parameters are good at;
//! state (as the Chip Synth's drawings are) is for what has no fixed size.
//!
//! A model's own knobs (an oscillator's, the filter's, an effect's) are kept
//! from 0 to 1 and read through the model's own range ([`knob_value`]), so a
//! number saved for one model is still a number the next one can take.

use applause_plugin::ParamInfo;

use super::jacks::{inp, out, CABLES, INS, OUTS};
use crate::analog::{filters, fx, osc, Knob, Quality};

pub const QUALITY: u32 = 0;
pub const VOICES: u32 = 1;
/// How worn the machine is: 0 a perfect circuit, 1 an old one.
pub const ANALOG: u32 = 2;
pub const LEVEL: u32 = 3;
pub const GLIDE: u32 = 4;
pub const GLIDE_KIND: u32 = 5;
pub const LEGATO: u32 = 6;
pub const PRIORITY: u32 = 7;
pub const BEND: u32 = 8;
/// How far the wheel shakes the pitch, by the second LFO, in semitones.
pub const VIBRATO: u32 = 9;
/// How far apart the voices stand, left and right.
pub const SPREAD: u32 = 10;
/// Whether a note starts the oscillators' cycles again.
pub const KEY_RESET: u32 = 11;

/// The two oscillators', each from its own base.
pub const VCO1: u32 = 16;
pub const VCO2: u32 = 32;
pub const MODEL: u32 = 0;
pub const OCTAVE: u32 = 1;
pub const SEMI: u32 = 2;
pub const FINE: u32 = 3;
/// Which of its waves goes to the mixer and the ring.
pub const WAVE: u32 = 4;
pub const WIDTH: u32 = 5;
pub const PWM: u32 = 6;
pub const LIN_FM: u32 = 7;
pub const EXP_FM: u32 = 8;
pub const SYNC: u32 = 9;
/// The model's own, from here.
pub const OSC_KNOBS: u32 = 10;
pub const N_OSC_KNOBS: usize = 6;

pub const NOISE_KIND: u32 = 48;
/// The mixer's six levels, then how hard it is driven.
pub const MIX: u32 = 49;
pub const MIX_DRIVE: u32 = 55;
pub const RING_KIND: u32 = 56;
pub const FOLD: u32 = 57;
pub const FOLD_SYMMETRY: u32 = 58;
pub const FOLD_KIND: u32 = 59;

pub const FILTER_MODEL: u32 = 64;
pub const CUTOFF: u32 = 65;
pub const RESONANCE: u32 = 66;
pub const FILTER_DRIVE: u32 = 67;
/// How far the envelope, the LFO and the key move the cutoff.
pub const FILTER_ENV: u32 = 68;
pub const FILTER_LFO: u32 = 69;
pub const FILTER_KEY: u32 = 70;
pub const FILTER_KNOBS: u32 = 71;

pub const VCA_MODE: u32 = 80;
pub const VCA_VELOCITY: u32 = 81;
/// How open it is with nothing in its CV: a drone.
pub const VCA_BASE: u32 = 82;

/// Attack, decay, sustain and release, from each base.
pub const ENV1: u32 = 84;
pub const ENV2: u32 = 88;

pub const FUNC_RISE: u32 = 92;
pub const FUNC_FALL: u32 = 93;
pub const FUNC_SHAPE: u32 = 94;
pub const FUNC_LOOP: u32 = 95;

/// Rate, shape and whether a note starts it again, from each base.
pub const LFO1: u32 = 96;
pub const LFO2: u32 = 99;

pub const SLEW_RISE: u32 = 102;
pub const SLEW_FALL: u32 = 103;
pub const ATT_A: u32 = 104;
pub const ATT_B: u32 = 105;

/// Three effect slots of twelve: model, amount, then the model's own knobs.
pub const FX: u32 = 112;
pub const FX_STRIDE: u32 = 12;
pub const FX_SLOTS: usize = 3;
pub const FX_MODEL: u32 = 0;
pub const FX_AMOUNT: u32 = 1;
pub const FX_KNOBS: u32 = 2;

/// The cables, three each: from, to, amount.
pub const CABLE: u32 = 160;
pub const COUNT: u32 = CABLE + 3 * CABLES as u32;

pub fn cable_from(c: usize) -> u32 {
    CABLE + 3 * c as u32
}
pub fn cable_to(c: usize) -> u32 {
    cable_from(c) + 1
}
pub fn cable_amount(c: usize) -> u32 {
    cable_from(c) + 2
}
pub fn fx(slot: usize, what: u32) -> u32 {
    FX + FX_STRIDE * slot as u32 + what
}
pub fn vco(n: usize, what: u32) -> u32 {
    [VCO1, VCO2][n] + what
}

pub const GLIDES: [&str; 2] = ["RC", "Linear"];
pub const PRIORITIES: [&str; 3] = ["Last", "Low", "High"];
pub const WAVES: [&str; 4] = ["Saw", "Pulse", "Tri", "Sine"];
pub const SYNCS: [&str; 3] = ["Off", "Hard", "Soft"];
pub const RINGS: [&str; 2] = ["Diode", "Transistor"];
pub const FOLDS: [&str; 2] = ["Sine", "Triangle"];
pub const VCA_MODES: [&str; 2] = ["Linear", "Exponential"];
pub const LFO_SHAPES: [&str; 6] = ["Sine", "Triangle", "Saw", "Ramp", "Square", "Random"];
pub const ONOFF: [&str; 2] = ["Off", "On"];
pub const LFO_STARTS: [&str; 2] = ["Free", "Key"];

/// A model's knob from its place from 0 to 1.
pub fn knob_value(k: &Knob, at: f32) -> f32 {
    let at = at.clamp(0.0, 1.0);
    if !k.steps.is_empty() {
        return (at * (k.steps.len() - 1) as f32).round();
    }
    if k.log && k.min > 0.0 {
        k.min * (k.max / k.min).powf(at)
    } else {
        k.min + (k.max - k.min) * at
    }
}

/// And its place from a value.
pub fn knob_place(k: &Knob, v: f32) -> f32 {
    if !k.steps.is_empty() {
        return v / (k.steps.len().max(2) - 1) as f32;
    }
    if k.log && k.min > 0.0 {
        (v / k.min).max(1e-9).ln() / (k.max / k.min).ln()
    } else {
        (v - k.min) / (k.max - k.min)
    }
    .clamp(0.0, 1.0)
}

/// Every knob, with its value now.
pub fn infos(value: impl Fn(u32) -> f32) -> Vec<ParamInfo> {
    let mut all = Vec::new();
    let mut add = |section: &str, list: Vec<ParamInfo>| {
        for p in list {
            let v = value(p.id);
            let mut p = p.in_section(section);
            p.value = v;
            all.push(p);
        }
    };
    let line = |id, name: &str, min, max, d| ParamInfo::new(id, name, min, max, d);
    let pick = |id, name: &str, names: &[&str], d| ParamInfo::choice(id, name, names, d);
    let step = |id, name: &str, min, max, d| ParamInfo::stepped(id, name, min, max, d);
    let time = |id, name: &str, d| ParamInfo::new(id, name, 0.001, 10.0, d).log();
    add(
        "Machine",
        vec![
            pick(QUALITY, "quality", &Quality::NAMES, 1.0),
            step(VOICES, "voices", 1.0, super::N_VOICES as f32, 8.0),
            line(ANALOG, "analog", 0.0, 1.0, 0.3),
            line(LEVEL, "level", 0.0, 1.5, 0.4),
            line(GLIDE, "glide", 0.0, 2.0, 0.0),
            pick(GLIDE_KIND, "glide kind", &GLIDES, 0.0),
            pick(LEGATO, "legato", &ONOFF, 0.0),
            pick(PRIORITY, "priority", &PRIORITIES, 0.0),
            step(BEND, "bend range", 0.0, 24.0, 2.0),
            line(VIBRATO, "vibrato", 0.0, 2.0, 0.5),
            line(SPREAD, "stereo spread", 0.0, 1.0, 0.3),
            pick(KEY_RESET, "key reset", &ONOFF, 0.0),
        ],
    );
    let model_names: Vec<&str> = osc::MODELS.iter().map(|m| m.name).collect();
    for (n, section) in ["VCO 1", "VCO 2"].into_iter().enumerate() {
        let name = |what: &str| format!("vco {} {what}", n + 1);
        let mut list = vec![
            pick(vco(n, MODEL), &name("model"), &model_names, [0.0, 1.0][n]),
            step(vco(n, OCTAVE), &name("octave"), -3.0, 3.0, 0.0),
            step(vco(n, SEMI), &name("semitones"), -12.0, 12.0, 0.0),
            line(vco(n, FINE), &name("fine"), -100.0, 100.0, [0.0, 7.0][n]),
            pick(vco(n, WAVE), &name("wave"), &WAVES, 0.0),
            line(vco(n, WIDTH), &name("width"), 0.02, 0.98, 0.5),
            line(vco(n, PWM), &name("pwm"), 0.0, 1.0, 0.0),
            line(vco(n, LIN_FM), &name("lin fm"), 0.0, 2.0, 0.0),
            line(vco(n, EXP_FM), &name("exp fm"), -1.0, 1.0, 0.0),
            pick(vco(n, SYNC), &name("sync"), &SYNCS, 0.0),
        ];
        for k in 0..N_OSC_KNOBS {
            let id = vco(n, OSC_KNOBS + k as u32);
            list.push(line(
                id,
                &name(&format!("knob {}", k + 1)),
                0.0,
                1.0,
                own_default(id),
            ));
        }
        add(section, list);
    }
    let mix_names = [
        "mix vco 1",
        "mix vco 2",
        "mix sub",
        "mix noise",
        "mix ring",
        "mix feedback",
    ];
    let mut list: Vec<ParamInfo> = mix_names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            line(
                MIX + i as u32,
                n,
                0.0,
                1.0,
                [0.8, 0.6, 0.0, 0.0, 0.0, 0.0][i],
            )
        })
        .collect();
    list.push(line(MIX_DRIVE, "mix drive", 0.0, 1.0, 0.0));
    list.push(pick(NOISE_KIND, "noise colour", &osc::noise::KINDS, 0.0));
    list.push(pick(RING_KIND, "ring kind", &RINGS, 0.0));
    add("Mixer", list);
    add(
        "Folder",
        vec![
            line(FOLD, "fold", 0.0, 1.0, 0.0),
            line(FOLD_SYMMETRY, "fold symmetry", -1.0, 1.0, 0.0),
            pick(FOLD_KIND, "fold kind", &FOLDS, 0.0),
        ],
    );
    let filter_names: Vec<&str> = filters::MODELS.iter().map(|m| m.name).collect();
    let mut list = vec![
        pick(FILTER_MODEL, "filter model", &filter_names, 0.0),
        line(CUTOFF, "cutoff", 20.0, 20_000.0, 2000.0).log(),
        line(RESONANCE, "resonance", 0.0, 1.0, 0.2),
        line(FILTER_DRIVE, "filter drive", 0.0, 1.0, 0.2),
        line(FILTER_ENV, "filter env", -1.0, 1.0, 0.4),
        line(FILTER_LFO, "filter lfo", -1.0, 1.0, 0.0),
        line(FILTER_KEY, "filter key", 0.0, 1.2, 0.5),
    ];
    for k in 0..crate::analog::MAX_KNOBS {
        let id = FILTER_KNOBS + k as u32;
        list.push(line(
            id,
            &format!("filter knob {}", k + 1),
            0.0,
            1.0,
            own_default(id),
        ));
    }
    add("Filter", list);
    add(
        "VCA",
        vec![
            pick(VCA_MODE, "vca mode", &VCA_MODES, 1.0),
            line(VCA_VELOCITY, "vca velocity", 0.0, 1.0, 0.5),
            line(VCA_BASE, "vca base", 0.0, 1.0, 0.0),
        ],
    );
    for (n, base) in [ENV1, ENV2].into_iter().enumerate() {
        let name = |what: &str| format!("env {} {what}", n + 1);
        add(
            ["Env 1", "Env 2"][n],
            vec![
                time(base, &name("attack"), 0.005),
                time(base + 1, &name("decay"), [0.4, 0.6][n]),
                line(base + 2, &name("sustain"), 0.0, 1.0, [0.2, 0.7][n]),
                time(base + 3, &name("release"), [0.3, 0.4][n]),
            ],
        );
    }
    add(
        "Function",
        vec![
            time(FUNC_RISE, "func rise", 0.1),
            time(FUNC_FALL, "func fall", 0.3),
            line(FUNC_SHAPE, "func shape", -1.0, 1.0, 0.0),
            pick(FUNC_LOOP, "func loop", &ONOFF, 0.0),
        ],
    );
    for (n, base) in [LFO1, LFO2].into_iter().enumerate() {
        let name = |what: &str| format!("lfo {} {what}", n + 1);
        add(
            ["LFO 1", "LFO 2"][n],
            vec![
                line(base, &name("rate"), 0.02, 50.0, [0.8, 5.5][n]).log(),
                pick(base + 1, &name("shape"), &LFO_SHAPES, 1.0),
                pick(base + 2, &name("start"), &LFO_STARTS, 0.0),
            ],
        );
    }
    add(
        "Utility",
        vec![
            time(SLEW_RISE, "slew rise", 0.05),
            time(SLEW_FALL, "slew fall", 0.05),
            line(ATT_A, "atten a", -1.0, 1.0, 0.5),
            line(ATT_B, "atten b", -1.0, 1.0, -0.5),
        ],
    );
    let fx_names: Vec<&str> = fx::MODELS.iter().map(|m| m.name).collect();
    for slot in 0..FX_SLOTS {
        let name = |what: &str| format!("fx {} {what}", slot + 1);
        let mut list = vec![
            pick(fx(slot, FX_MODEL), &name("model"), &fx_names, 0.0),
            line(fx(slot, FX_AMOUNT), &name("amount"), 0.0, 1.0, 1.0),
        ];
        for k in 0..crate::analog::MAX_KNOBS {
            let id = fx(slot, FX_KNOBS + k as u32);
            list.push(line(
                id,
                &name(&format!("knob {}", k + 1)),
                0.0,
                1.0,
                own_default(id),
            ));
        }
        add("Effects", list);
    }
    let froms: Vec<String> = OUTS
        .iter()
        .map(|j| match j.module {
            "" => j.name.to_string(),
            m => format!("{m} {}", j.name),
        })
        .collect();
    let tos: Vec<String> = INS
        .iter()
        .map(|j| match j.module {
            "" => j.name.to_string(),
            m => format!("{m} {}", j.name),
        })
        .collect();
    let named = |names: &[String]| -> Vec<(f32, String)> {
        names
            .iter()
            .enumerate()
            .map(|(i, n)| (i as f32, n.clone()))
            .collect()
    };
    for c in 0..CABLES {
        let name = |what: &str| format!("cable {} {what}", c + 1);
        add(
            "Cables",
            vec![
                step(
                    cable_from(c),
                    &name("from"),
                    0.0,
                    (out::COUNT - 1) as f32,
                    0.0,
                )
                .named(named(&froms)),
                step(cable_to(c), &name("to"), 0.0, (inp::COUNT - 1) as f32, 0.0)
                    .named(named(&tos)),
                line(cable_amount(c), &name("amount"), -1.0, 1.0, 1.0),
            ],
        );
    }
    all
}

/// Which model's own knob `id` is, and which of its knobs: for the defaults,
/// which are those of the model each part starts as.
pub fn own_knob(id: u32) -> Option<(&'static crate::analog::Model, usize)> {
    let in_range = |base: u32, n: usize| {
        (base..base + n as u32)
            .contains(&id)
            .then(|| (id - base) as usize)
    };
    for n in 0..2 {
        if let Some(k) = in_range(vco(n, OSC_KNOBS), N_OSC_KNOBS) {
            return Some((&osc::MODELS[n], k));
        }
    }
    if let Some(k) = in_range(FILTER_KNOBS, crate::analog::MAX_KNOBS) {
        return Some((&filters::MODELS[0], k));
    }
    for slot in 0..FX_SLOTS {
        if let Some(k) = in_range(fx(slot, FX_KNOBS), crate::analog::MAX_KNOBS) {
            return Some((&fx::MODELS[0], k));
        }
    }
    None
}

fn own_default(id: u32) -> f32 {
    own_knob(id)
        .and_then(|(m, k)| m.knobs.get(k))
        .map_or(0.0, |knob| knob_place(knob, knob.default))
}

/// The knobs as they are when nothing has been turned.
pub fn defaults() -> Vec<f32> {
    let mut v = vec![0.0; COUNT as usize];
    for p in infos(|_| 0.0) {
        v[p.id as usize] = p.default;
    }
    v
}

/// What to set to make `model` of `knobs_from` start as it says: its number
/// at `model_id`, and each of its own knobs at its default.
pub fn pick_model(
    model_id: u32,
    knobs_from: u32,
    room: usize,
    model: usize,
    list: &[crate::analog::Model],
) -> Vec<(u32, f32)> {
    let mut sets = vec![(model_id, model as f32)];
    let own = list.get(model).map_or(&[][..], |m| m.knobs);
    for k in 0..room {
        let at = own
            .get(k)
            .map_or(0.0, |knob| knob_place(knob, knob.default));
        sets.push((knobs_from + k as u32, at));
    }
    sets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_number_has_one_knob_and_every_name_is_its_own() {
        let all = infos(|_| 0.0);
        let mut ids: Vec<u32> = all.iter().map(|p| p.id).collect();
        ids.sort();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before);
        assert!(ids.iter().all(|&i| i < COUNT));
        let mut names: Vec<_> = all.iter().map(|p| &p.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
    }

    #[test]
    fn a_models_knob_goes_there_and_back() {
        for m in osc::MODELS.iter().chain(filters::MODELS).chain(fx::MODELS) {
            for k in m.knobs {
                let at = knob_place(k, k.default);
                assert!(
                    (knob_value(k, at) - k.default).abs() < 1e-3 * (1.0 + k.default.abs()),
                    "{}",
                    k.name
                );
            }
        }
    }
}
