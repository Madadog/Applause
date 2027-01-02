//! **Another sound like this one**: see [`crate::parts::vary`]. Which operators
//! there are, their ratios and who pushes whom stay as they are, and so does how
//! loud each is that is heard: how bright it is, and how that comes and goes, is
//! what makes another sound of it.

use super::board::{board, dest, source};
use super::graph;
use super::params::{self as p, cell, env, knob, lfo, op, LFOS, OPS, SLOTS};
use crate::parts::routes::Measure;
use crate::parts::vary::Turned;
use applause_plugin::ParamInfo;

/// What to put which knobs at, the knobs being where `at` says. `much` is how far
/// they may go, 0 to 1, and another `seed` is another sound.
pub fn vary(at: &dyn Fn(u32) -> f32, much: f32, seed: u32) -> Vec<(u32, f32)> {
    let mut out = Turned::new(info, at, much, seed);
    let on = |id: u32| at(id) >= 0.5;
    let slots: Vec<_> = (0..SLOTS as u32)
        .filter_map(|n| Some((n, board().slot(n, at)?)))
        .collect();
    let uses = |s: usize| slots.iter().any(|(_, r)| r.from == s || r.via == s);
    let works = |n: usize| on(op(n, knob::ON));
    for n in (0..OPS).filter(|n| works(*n)) {
        // As hard as the others are pushed, and itself. In a loop, harder is soon
        // noise, so that goes less far.
        for to in (0..OPS).filter(|to| works(*to)) {
            let id = cell(to, n);
            if at(id) != 0.0 {
                let loops = to == n || at(cell(n, to)) != 0.0;
                out.scale(id, if loops { 0.4 } else { 0.8 });
            }
        }
        envelope(&mut out, op(n, knob::ENVELOPE));
        for id in [knob::PLACE, knob::PLACE_ENV, knob::PLACE_LFO] {
            out.turn_on(op(n, id), 0.5);
        }
    }
    if at(p::COPIES) >= 1.5 {
        out.stretch(p::DETUNE, 1.5);
        out.turn(p::SPREAD, 0.4);
    }
    if on(p::FILTER) {
        out.stretch(p::CUTOFF, 3.0);
        out.turn(p::RESONANCE, 0.5);
        out.turn(p::DRIVE, 0.4);
        out.scale(p::FILTER_ENV, 0.8);
        if at(p::FILTER_ENV) != 0.0 || uses(source::FILTER_ENV) {
            envelope(&mut out, p::FILTER_ENVELOPE);
        }
    }
    if uses(source::FREE_ENV) {
        envelope(&mut out, p::FREE_ENVELOPE);
    }
    for n in 0..LFOS {
        let moves = n == 0 && at(p::VIBRATO) > 0.0;
        if (moves || uses(source::LFO + n)) && !on(lfo(n) + lfo::SYNC) {
            out.stretch(lfo(n) + lfo::RATE, 2.0);
        }
    }
    for (n, route) in &slots {
        let pitch = matches!(board().dests[route.to].measure, Measure::Semis);
        if !pitch && ![dest::VIBRATO, dest::VOLUME].contains(&route.to) {
            out.scale(board().amount(*n), 0.8);
        }
    }
    out.effects(&graph::SHAPE);
    out.sets
}

fn envelope(out: &mut Turned<'_>, first: u32) {
    for what in [env::ATTACK, env::DECAY, env::FALL, env::RELEASE] {
        out.stretch(first + what, 2.0);
    }
    // What dies away by itself still does.
    for what in [env::MIDDLE, env::SUSTAIN] {
        out.turn_on(first + what, 0.3);
    }
}

fn info(id: u32) -> Option<&'static ParamInfo> {
    p::all().iter().find(|p| p.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fm::presets::presets;

    #[test]
    fn another_seed_is_another_sound_and_what_makes_it_that_one_stays() {
        for preset in presets() {
            let at = |id: u32| {
                let set = preset.sets.iter().rev().find(|s| s.0 == id);
                set.map_or(info(id).map_or(0.0, |i| i.default), |s| s.1)
            };
            let of = |id: u32| info(id).unwrap().clone();
            crate::parts::vary::tests::is_sound(preset.name, &of, &at, &vary);
            let ratios = [knob::COARSE, knob::FINE, knob::DETUNE, knob::HZ, knob::OUTPUT];
            let stay: Vec<u32> = (0..OPS).flat_map(|n| ratios.map(|k| op(n, k))).collect();
            let all = vary(&at, 1.0, 5);
            assert!(!all.iter().any(|(id, _)| stay.contains(id)), "{}", preset.name);
        }
    }
}
