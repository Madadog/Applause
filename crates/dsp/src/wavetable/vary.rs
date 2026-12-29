//! **The same sound, but another**: every knob that makes a difference as things are
//! turned a little, by chance, for whoever is looking for something near what they
//! have.
//!
//! What a sound is stays as it is: which modules and tables and filters, what is
//! connected to what, whatever decides the note, and how loud it all is. So a bass is
//! still a bass, and in tune.

use applause_plugin::ParamInfo;

use super::board::{board, dest, source};
use super::params::{
    envelope, filter, hiss, info, knob, lfo, moving_of, osc, side, sub, turns, Module, ENVS,
    FILTERS, LFOS, NOISE, OSCS, SLOTS, SUB,
};
use super::rack;
use super::warps::Kind;
use crate::parts::env::knob as env;
use crate::parts::routes::Measure;
use crate::synth::fast::chance;

/// What to put which knobs at, the knobs being where `at` says. `much` is how far
/// they may go, 0 to 1, and another `seed` is another sound.
pub fn vary(at: &dyn Fn(u32) -> f32, much: f32, seed: u32) -> Vec<(u32, f32)> {
    let mut out = Out {
        at,
        much: much.clamp(0.0, 1.0),
        seed,
        sets: vec![],
    };
    let on = |id: u32| at(id) >= 0.5;
    let slots: Vec<_> = (0..SLOTS as u32)
        .filter_map(|n| Some((n, board().slot(n, at)?)))
        .collect();
    let uses = |s: usize| slots.iter().any(|(_, r)| r.from == s || r.via == s);
    for n in 0..OSCS {
        if !on(osc(n, knob::ON)) && !uses(source::OSC + n) {
            continue;
        }
        let m = Module::at(at(osc(n, knob::MODULE)));
        for what in moving_of(m) {
            let still = match *what {
                knob::AMOUNT_A => Kind::at(at(osc(n, knob::WARP_A))) == Kind::Off,
                knob::AMOUNT_B => Kind::at(at(osc(n, knob::WARP_B))) == Kind::Off,
                // One that is not synced is not to be, and harmonics that are
                // harmonics are to stay so.
                knob::SYNC | knob::STRETCH | knob::STIFF => at(osc(n, *what)) == 0.0,
                _ => false,
            };
            if !still {
                out.turn(osc(n, *what), 1.0);
            }
        }
        if m == Module::Cloud {
            // As it is moved with the rest, but for what puts it out of tune.
            out.keep(osc(n, knob::SCATTER));
        }
        if at(osc(n, knob::COPIES)) >= 1.5 {
            out.stretch(osc(n, knob::DETUNE), 1.5);
            out.turn(osc(n, knob::BLEND), 0.6);
            out.turn(osc(n, knob::FAN), 0.4);
        }
        // Against the others; alone it would only be louder or softer.
        if n > 0 {
            out.turn(osc(n, knob::LEVEL), 0.4);
        }
    }
    for (first, colour) in [(SUB, None), (NOISE, Some(hiss::COLOUR))] {
        if on(first + sub::ON) {
            out.turn(first + sub::LEVEL, 0.4);
            if let Some(colour) = colour {
                out.turn(first + colour, 0.6);
            }
        }
    }
    for n in (0..FILTERS).filter(|n| on(filter(*n, side::KIND))) {
        out.stretch(filter(n, side::CUTOFF), 3.0);
        for what in [side::RESONANCE, side::DRIVE, side::CHARACTER] {
            out.turn(filter(n, what), 0.6);
        }
    }
    for n in 0..ENVS {
        if n > 0 && !uses(source::ENV + n) {
            continue;
        }
        for what in [env::ATTACK, env::DECAY, env::FALL, env::RELEASE] {
            out.stretch(envelope(n) + what, 2.5);
        }
        // What dies away by itself still does.
        if at(envelope(n) + env::SUSTAIN) > 0.0 {
            out.turn(envelope(n) + env::SUSTAIN, 0.4);
        }
    }
    for n in (0..LFOS).filter(|n| uses(source::LFO + n)) {
        if at(lfo(n) + turns::SYNC) < 0.5 {
            out.stretch(lfo(n) + turns::RATE, 2.5);
        }
        out.turn(lfo(n) + turns::PHASE, 1.0);
    }
    for (n, route) in &slots {
        let pitch = matches!(board().dests[route.to].measure, Measure::Semis);
        let frequency = (0..OSCS).any(|o| route.to == dest::push(o, dest::FREQUENCY));
        if pitch || frequency || [dest::VIBRATO, dest::VOLUME].contains(&route.to) {
            continue;
        }
        // Further or less far, and never the other way.
        let id = board().amount(*n);
        let by = 1.0 + 0.8 * out.much * out.draw(id);
        out.put(id, at(id) * by);
    }
    let own = |n: usize, k: usize| rack::own(n, k);
    for id in rack::MOVED {
        // An echo that comes back louder than it went would never end.
        if on(rack::switch_of(id)) && id != own(rack::at::DELAY, 4) {
            out.turn(id, 0.4);
        }
    }
    out.sets
}

struct Out<'a> {
    at: &'a dyn Fn(u32) -> f32,
    much: f32,
    seed: u32,
    sets: Vec<(u32, f32)>,
}

impl Out<'_> {
    /// −1 to 1, and more often near nothing.
    fn draw(&self, id: u32) -> f32 {
        let one = |k: u32| chance(self.seed.wrapping_mul(0x2545_f491) ^ (id << 1 | k));
        0.5 * (one(0) + one(1))
    }

    /// Turn it by up to `far` of the way it goes.
    fn turn(&mut self, id: u32, far: f32) {
        let Some(info) = info(id) else { return };
        let now = info.travel((self.at)(id));
        let by = self.much * far * self.draw(id);
        self.put(id, value(info, now + by));
    }

    /// Up to so many octaves more or less of it: for what is counted in seconds or
    /// in turns a second.
    fn stretch(&mut self, id: u32, octaves: f32) {
        let by = self.much * octaves * self.draw(id);
        self.put(id, (self.at)(id) * by.exp2());
    }

    fn keep(&mut self, id: u32) {
        self.sets.retain(|s| s.0 != id);
    }

    fn put(&mut self, id: u32, value: f32) {
        self.keep(id);
        if let Some(info) = info(id) {
            self.sets.push((id, value.clamp(info.min, info.max)));
        }
    }
}

fn value(info: &ParamInfo, along: f32) -> f32 {
    info.at(along.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::super::params;
    use super::super::presets;
    use super::*;

    #[test]
    fn another_seed_is_another_sound_and_what_makes_it_that_one_stays() {
        for preset in presets() {
            let at = |id: u32| {
                let set = preset.sets.iter().rev().find(|s| s.0 == id);
                set.map_or_else(|| info(id).map_or(0.0, |i| i.default), |s| s.1)
            };
            let [a, b] = [1, 2].map(|seed| vary(&at, 0.5, seed));
            assert!(a.len() > 5 && a != b, "{}", preset.name);
            assert_eq!(a, vary(&at, 0.5, 1));
            for (id, v) in &a {
                let info = info(*id).unwrap();
                assert!(
                    (info.min..=info.max).contains(v),
                    "{}: {}",
                    preset.name,
                    info.name
                );
                assert!(!info.stepped, "{}: {}", preset.name, info.name);
                assert!(*id > params::SERIES, "{}: {}", preset.name, info.name);
            }
            // And not at all is not at all.
            for (id, v) in vary(&at, 0.0, 3) {
                let span = info(id).unwrap();
                assert!(
                    (v - at(id)).abs() < 1e-3 * (span.max - span.min),
                    "{}",
                    span.name
                );
            }
        }
    }
}
