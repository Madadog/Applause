//! **Another sound like this one**: see [`crate::parts::vary`]. What a sound is
//! stays as it is: the waves it begins from, what is connected to what, whatever
//! decides the note, and how loud it all is.

use std::sync::LazyLock;

use applause_plugin::ParamInfo;

use super::graph;
use super::matrix::{Dest, Source};
use super::param as p;
use crate::parts::vary::Turned;

/// What to put which knobs at, the knobs being where `at` says. `much` is how far
/// they may go, 0 to 1, and another `seed` is another sound.
pub fn vary(at: &dyn Fn(u32) -> f32, much: f32, seed: u32) -> Vec<(u32, f32)> {
    let mut out = Turned::new(info, at, much, seed);
    let slots: Vec<(u32, Source, Dest)> = (0..p::SLOTS)
        .map(|n| (n, Source::at(at(p::source(n))), Dest::at(at(p::dest(n)))))
        .filter(|(n, from, _)| *from != Source::Off && at(p::amount(*n)) != 0.0)
        .collect();
    let uses = |from: Source| slots.iter().any(|(_, f, _)| *f == from);

    let second = [p::OSC_LEVEL_2, p::CROSS, p::RING, p::FILTER_FM].map(at);
    let second = second.iter().any(|v| *v > 0.0) || uses(Source::Osc2);
    for (morph, width, wave, used) in [
        (p::MORPH, p::PWM, p::WAVE, true),
        (p::MORPH_2, p::PWM_2, p::WAVE_2, second),
    ] {
        if !used {
            continue;
        }
        // Some way towards the next one on the line.
        out.turn(morph, 0.8);
        // The pulse is the last of them, and a square goes towards it.
        if p::place(at(wave), at(morph)) >= 3.0 {
            out.turn(width, 0.6);
        }
    }
    if second {
        for id in [p::OSC_LEVEL_2, p::CROSS, p::RING] {
            out.turn_on(id, 0.4);
        }
    }
    for id in [p::SUB_LEVEL, p::NOISE, p::FILTER_FM, p::DRIVE, p::CHORUS, p::DRIFT] {
        out.turn_on(id, 0.4);
    }
    if at(p::NOISE) > 0.0 {
        out.turn(p::NOISE_COLOUR, 0.5);
    }
    for (copies, detune, spread) in [
        (p::UNISON, p::DETUNE, p::SPREAD),
        (p::UNISON_2, p::DETUNE_2, p::SPREAD_2),
    ] {
        if at(copies) >= 1.5 {
            out.stretch(detune, 1.5);
            out.turn(spread, 0.4);
        }
    }

    out.stretch(p::CUTOFF, 3.0);
    out.turn(p::RESONANCE, 0.5);
    for id in [p::ENV_AMOUNT, p::VEL_FILTER, p::LFO_CUTOFF] {
        out.scale(id, 0.8);
    }
    for ([attack, decay, sustain, release, curve], used) in [
        ([p::ATTACK, p::DECAY, p::SUSTAIN, p::RELEASE, p::CURVE], true),
        (
            [p::FENV_ATTACK, p::FENV_DECAY, p::FENV_SUSTAIN, p::FENV_RELEASE, p::FENV_CURVE],
            at(p::ENV_AMOUNT) > 0.0 || uses(Source::FilterEnv),
        ),
        (
            [p::MENV_ATTACK, p::MENV_DECAY, p::MENV_SUSTAIN, p::MENV_RELEASE, p::MENV_CURVE],
            uses(Source::FreeEnv),
        ),
    ] {
        if !used {
            continue;
        }
        for id in [attack, decay, release] {
            out.stretch(id, 2.5);
        }
        // What dies away by itself still does.
        out.turn_on(sustain, 0.4);
        out.turn(curve, 0.3);
    }
    let first = at(p::LFO_PITCH) > 0.0 || at(p::LFO_CUTOFF) > 0.0 || uses(Source::Lfo1);
    for (sync, rate, fade, used) in [
        (p::LFO_SYNC, p::LFO_RATE, p::LFO_FADE, first),
        (p::LFO_2_SYNC, p::LFO_2_RATE, p::LFO_2_FADE, uses(Source::Lfo2)),
    ] {
        if used && at(sync) < 0.5 {
            out.stretch(rate, 2.0);
        }
        if used {
            out.stretch(fade, 2.0);
        }
    }
    for (n, _, to) in &slots {
        if !matches!(to, Dest::Pitch | Dest::Pitch2 | Dest::Volume) {
            out.scale(p::amount(*n), 0.8);
        }
    }
    out.effects(&graph::SHAPE);
    out.sets
}

fn info(id: u32) -> Option<&'static ParamInfo> {
    static ALL: LazyLock<Vec<ParamInfo>> = LazyLock::new(|| {
        let mut all = p::infos(|_| 0.0);
        all.sort_by_key(|p| p.id);
        all
    });
    ALL.get(id as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::presets;

    #[test]
    fn another_seed_is_another_sound_and_what_makes_it_that_one_stays() {
        for preset in presets::all() {
            let at = |id: u32| {
                let set = preset.sets.iter().rev().find(|s| s.0 == id);
                set.map_or(info(id).unwrap().default, |s| s.1)
            };
            let of = |id: u32| info(id).unwrap().clone();
            crate::parts::vary::tests::is_sound(preset.name, &of, &at, &vary);
            let tuned = [p::FINE, p::FINE_2, p::LFO_PITCH, p::GLIDE, p::LEVEL, p::OSC_LEVEL];
            let all = vary(&at, 1.0, 5);
            assert!(!all.iter().any(|(id, _)| tuned.contains(id)), "{}", preset.name);
        }
    }
}
