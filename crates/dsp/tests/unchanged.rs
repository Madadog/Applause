//! **Old projects sound the same**, held to bit for bit: every effect against
//! the code it had before it learned anything new (`before/`), over music-like
//! and nasty signals, at several settings, rates and block sizes.

mod before;
mod measure;

use applause_dsp_shared as _;

use applause_plugin::{BuiltinId, Plugin};
use before::ALL;

/// A few seconds of chord, noise bursts, a click, silence and a full-scale
/// square: something for every kind of effect to get wrong.
fn signal(rate: f32) -> (Vec<f32>, Vec<f32>) {
    let n = rate as usize * 2;
    let mut seed = 0x2545_f491u32;
    let mut noise = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let tone = |k: usize, hz: f32| (k as f32 * hz / rate * std::f32::consts::TAU).sin();
    (0..n)
        .map(|k| {
            let t = k as f32 / rate;
            let x = noise();
            match t {
                t if t < 0.6 => (
                    0.3 * tone(k, 110.0) + 0.2 * tone(k, 554.4) + 0.05 * x,
                    0.3 * tone(k, 110.0) + 0.2 * tone(k, 659.3),
                ),
                t if t < 0.9 => (0.5 * x * (0.9 - t), -0.4 * x * (0.9 - t)),
                t if t < 1.0 => (0.0, 0.0),
                t if t < 1.2 => (tone(k, 80.0).signum(), tone(k, 81.0).signum()),
                t if t < 1.20003 => (1.0, 0.0),
                _ => (0.0, 0.0),
            }
        })
        .unzip()
}

/// Run `p` as the session would: prepared, then set, then played in blocks
/// that are not all as long as each other.
fn render(p: &mut dyn Plugin, rate: f32, settings: &[(u32, f32)], key: bool) -> Vec<f32> {
    p.prepare(rate, 512);
    for &(id, v) in settings {
        p.set_param(id, v);
    }
    let (mut l, mut r) = signal(rate);
    let detector: Vec<f32> = l.iter().rev().copied().collect();
    let mut from = 0;
    for n in [512, 64, 128, 1, 333, 480].into_iter().cycle() {
        let to = (from + n).min(l.len());
        if key {
            p.set_sidechain(&detector[from..to]);
        }
        p.process(&mut l[from..to], &mut r[from..to], &[]);
        from = to;
        if from == l.len() {
            break;
        }
    }
    l.extend(r);
    l
}

/// Every set of `settings`, by the old code and the new.
fn same(id: BuiltinId, old: fn() -> Box<dyn Plugin>, settings: &[&[(u32, f32)]]) {
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        for set in settings {
            for key in [false, true] {
                let was = render(&mut *old(), rate, set, key);
                let is = render(&mut *applause_dsp::make(id), rate, set, key);
                let off = was
                    .iter()
                    .zip(&is)
                    .position(|(a, b)| a.to_bits() != b.to_bits());
                assert_eq!(
                    off,
                    None,
                    "{id:?} at {rate} with {set:?} (side-chain: {key}): {:?} is now {:?}",
                    off.map(|k| was[k]),
                    off.map(|k| is[k]),
                );
            }
        }
    }
}

/// And every parameter it had is still there under its number, named the
/// same, starting where it did and reaching at least as far.
fn same_knobs(id: BuiltinId, old: fn() -> Box<dyn Plugin>) {
    let now = applause_dsp::make(id).params();
    for was in old().params() {
        let is = now.iter().find(|p| p.id == was.id);
        let is = is.unwrap_or_else(|| panic!("{id:?} lost {}", was.name));
        assert_eq!(is.value, was.value, "{id:?} {}", was.name);
        assert_eq!(is.default, was.default, "{id:?} {}", was.name);
        assert!(
            is.min <= was.min && is.max >= was.max,
            "{id:?} {}",
            was.name
        );
    }
    let mut ids: Vec<u32> = now.iter().map(|p| p.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(
        ids.len(),
        now.len(),
        "{id:?} has two parameters of one number"
    );
}

#[test]
fn the_eq_is_what_it_was() {
    let old = || Box::new(before::Equalizer::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Eq,
        old,
        &[
            &[],
            &[(1, 6.0), (3, -9.0), (6, 4.0)],
            &[(0, 60.0), (1, -24.0), (2, 3_300.0), (3, 24.0), (4, 9.0)],
            &[(5, 20_000.0), (6, -18.0), (2, 50.0), (3, 3.0), (4, 0.1)],
        ],
    );
    same_knobs(BuiltinId::Eq, old);
}

#[test]
fn the_compressor_is_what_it_was() {
    let old = || Box::new(before::Compressor::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Compressor,
        old,
        &[
            &[],
            &[(0, -36.0), (1, 2.5), (2, 0.3), (3, 40.0), (4, 9.0)],
            &[(0, -50.0), (1, 20.0), (2, 100.0), (3, 900.0)],
            &[(0, 0.0), (1, 1.0), (4, 24.0)],
        ],
    );
    same_knobs(BuiltinId::Compressor, old);
}

#[test]
fn the_gate_is_what_it_was() {
    let old = || Box::new(before::Gate::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Gate,
        old,
        &[
            &[],
            &[(0, -12.0), (1, 0.1), (2, 20.0), (3, -20.0)],
            &[(0, -60.0), (1, 50.0), (2, 700.0), (3, -90.0)],
        ],
    );
    same_knobs(BuiltinId::Gate, old);
}

#[test]
fn the_delay_is_what_it_was() {
    let old = || Box::new(before::Delay::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Delay,
        old,
        &[
            &[],
            &[(0, 0.0123), (1, 0.95), (2, 1.0)],
            &[(0, 1.7), (1, 0.0), (2, 0.5)],
            &[(0, 0.09), (1, 0.8), (2, 0.0)],
        ],
    );
    same_knobs(BuiltinId::Delay, old);
}

#[test]
fn the_reverb_is_what_it_was() {
    let old = || Box::new(before::Reverb::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Reverb,
        old,
        &[
            &[],
            &[(0, 1.0), (1, 0.0), (3, 1.0)],
            &[(0, 0.2), (1, 1.0), (2, 0.3), (3, 0.5)],
        ],
    );
    same_knobs(BuiltinId::Reverb, old);
}

#[test]
fn the_saturator_is_what_it_was() {
    let old = || Box::new(before::Saturator::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Saturator,
        old,
        &[
            &[],
            &[(0, 20.0), (1, 0.5), (2, -12.0)],
            &[(0, 1.0), (1, 0.0), (2, 6.0)],
        ],
    );
    same_knobs(BuiltinId::Saturator, old);
}

#[test]
fn the_filters_are_what_they_were() {
    let old = || Box::new(before::Filter::new()) as Box<dyn Plugin>;
    let one = |mode: f32, hz: f32, q: f32, db: f32| [(0, mode), (1, hz), (2, q), (3, db)];
    same(
        BuiltinId::Filter,
        old,
        &[
            &[],
            &one(1.0, 35.0, 0.5, 0.0),
            &one(2.0, 900.0, 12.0, 0.0),
            &one(3.0, 5_000.0, 2.0, 0.0),
            &one(4.0, 120.0, 0.7, 9.0),
            &one(5.0, 8_000.0, 0.7, -9.0),
            &one(6.0, 1_000.0, 4.0, 18.0),
        ],
    );
    same_knobs(BuiltinId::Filter, old);
    let old = || Box::new(before::LowPass::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::LowPass,
        old,
        &[&[], &[(0, 80.0), (1, 6.0)], &[(0, 18_000.0)]],
    );
    same_knobs(BuiltinId::LowPass, old);
}

#[test]
fn the_chorus_and_the_flanger_are_what_they_were() {
    let old = || Box::new(before::Chorus::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Chorus,
        old,
        &[
            &[],
            &[(0, 4.0), (1, 10.0), (2, 1.0)],
            &[(0, 0.1), (1, 0.0), (2, 0.5)],
        ],
    );
    same_knobs(BuiltinId::Chorus, old);
    let old = || Box::new(before::Flanger::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::Flanger,
        old,
        &[
            &[],
            &[(0, 5.0), (1, 10.0), (2, 0.95), (3, 1.0)],
            &[(0, 0.1), (1, 0.0), (2, 0.0), (3, 0.3)],
        ],
    );
    same_knobs(BuiltinId::Flanger, old);
}

#[test]
fn the_gain_and_the_stereo_tool_are_what_they_were() {
    let old = || Box::new(before::Gain::new()) as Box<dyn Plugin>;
    same(BuiltinId::Gain, old, &[&[], &[(0, -7.3)], &[(0, 24.0)]]);
    same_knobs(BuiltinId::Gain, old);
    let old = || Box::new(before::StereoUtil::new()) as Box<dyn Plugin>;
    same(
        BuiltinId::StereoUtil,
        old,
        &[
            &[],
            &[(0, 1.7), (1, 0.3)],
            &[(0, 0.2), (1, -0.8)],
            &[(0, 2.0), (1, -0.1), (2, 1.0)],
        ],
    );
    same_knobs(BuiltinId::StereoUtil, old);
}

/// How a parameter moves, from 0 to 1 and back, before block `k`.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// Somewhere new every few blocks, as held points and an undo or a preset
    /// take it.
    Steps,
    /// A little every block, with a rest now and then: a line in a lane.
    Ramps,
}

impl Way {
    fn at(self, k: usize, knob: usize) -> f32 {
        match self {
            Way::Steps => ((k / (5 + knob)) * (37 + knob) % 101) as f32 / 100.0,
            Way::Ramps if k % 90 > 70 => 0.4,
            Way::Ramps => (k as f32 * 0.011 * (knob + 1) as f32).fract(),
        }
    }
}

/// Play `p` with every one of `moves` set before every block.
fn render_moving(
    p: &mut dyn Plugin,
    moves: &[(u32, f32, f32)],
    way: Way,
    blocks: &[usize],
    key: bool,
) -> Vec<f32> {
    p.prepare(48_000.0, 512);
    let (mut l, mut r) = signal(48_000.0);
    let detector: Vec<f32> = l.iter().rev().copied().collect();
    let mut from = 0;
    for (k, n) in blocks.iter().cycle().enumerate() {
        for (i, &(id, min, max)) in moves.iter().enumerate() {
            p.set_param(id, min + (max - min) * way.at(k, i));
        }
        let to = (from + n).min(l.len());
        if key {
            p.set_sidechain(&detector[from..to]);
        }
        p.process(&mut l[from..to], &mut r[from..to], &[]);
        from = to;
        if from == l.len() {
            break;
        }
    }
    l.extend(r);
    l
}

/// What moves a parameter in an old project lands as it landed: every one there
/// was, each alone and then all of them together.
#[test]
fn what_moves_in_an_old_project_sounds_as_it_did() {
    for (id, old) in ALL {
        let knobs: Vec<(u32, f32, f32)> = old()
            .params()
            .iter()
            .map(|p| (p.id, p.min, p.max))
            .collect();
        let each = knobs.iter().map(std::slice::from_ref);
        for moves in each.chain([&knobs[..]]) {
            for blocks in [&[64][..], &[256], &[512], &[256, 64, 333, 1, 512]] {
                for way in [Way::Steps, Way::Ramps] {
                    for key in [false, true] {
                        let was = render_moving(&mut *old(), moves, way, blocks, key);
                        let new = &mut *applause_dsp::make(id);
                        let is = render_moving(new, moves, way, blocks, key);
                        let mut pairs = was.iter().zip(&is);
                        let off = pairs.position(|(a, b)| a.to_bits() != b.to_bits());
                        assert_eq!(off, None, "{id:?}, {moves:?}, {way:?}, {blocks:?}, {key}");
                    }
                }
            }
        }
    }
}

/// And a knob let go of leaves nothing behind it: once it has arrived, what
/// moves lands at once again.
#[test]
fn after_a_hand_has_been_on_it_a_lane_lands_as_it_did() {
    for (id, old) in ALL {
        let (mut was, mut is) = (old(), applause_dsp::make(id));
        let knobs = was.params();
        for (p, new) in [(&mut was, false), (&mut is, true)] {
            p.prepare(48_000.0, 512);
            p.process(&mut [0.0; 512], &mut [0.0; 512], &[]);
            for k in &knobs {
                match new {
                    true => p.turn(k.id, k.at(0.7)),
                    false => p.set_param(k.id, k.at(0.7)),
                }
            }
            // Silence in: what is left is where the knobs are.
            for _ in 0..40 {
                p.process(&mut [0.0; 512], &mut [0.0; 512], &[]);
            }
        }
        let (mut l, mut r) = signal(48_000.0);
        let (mut ol, mut or) = (l.clone(), r.clone());
        for from in (0..l.len()).step_by(256) {
            for k in &knobs {
                let v = k.at((from / 256 % 60) as f32 / 60.0);
                was.set_param(k.id, v);
                is.set_param(k.id, v);
            }
            let at = from..(from + 256).min(l.len());
            was.process(&mut ol[at.clone()], &mut or[at.clone()], &[]);
            is.process(&mut l[at.clone()], &mut r[at], &[]);
        }
        // The new loop of these two counts its turns exactly and the old one
        // adds them up in single precision, so the sweep comes back to the old
        // loop some 2e-5 of a turn from where rounding had it: 0.004 and 0.013
        // here. Were the lane to glide it would be 1.6 and 1.9.
        let least = match id {
            BuiltinId::Chorus | BuiltinId::Flanger => 0.05,
            _ => 0.0,
        };
        let pairs = l.iter().chain(&r).zip(ol.iter().chain(&or));
        let by = pairs.fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        println!("after a hand: {id:?}: {by}");
        assert!(by <= least, "{id:?}: {by}");
    }
}

/// A bounce prepares every processor again before it begins, and is not to hear
/// the end of what a hand was doing: the same sound as from one that was set so
/// from the start, for every parameter there is.
#[test]
fn prepared_again_it_is_where_the_knobs_are() {
    for (id, _) in ALL {
        for info in applause_dsp::make(id).params() {
            let to = info.at(if info.value > info.at(0.5) { 0.2 } else { 0.8 });
            let play = |p: &mut dyn Plugin| {
                let (mut l, mut r) = signal(48_000.0);
                for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
                    p.process(l, r, &[]);
                }
                l.extend(r);
                l
            };
            // Both have played, because the sweep of the old chorus goes on
            // from where it was and always did.
            let [mut fresh, mut turned] = [0, 1].map(|_| {
                let mut p = measure::ready(id, &[]);
                p.process(&mut [0.0; 256], &mut [0.0; 256], &[]);
                p
            });
            turned.turn(info.id, to);
            turned.prepare(measure::RATE, 512);
            fresh.prepare(measure::RATE, 512);
            fresh.set_param(info.id, to);
            let (a, b) = (play(&mut *fresh), play(&mut *turned));
            let off = a
                .iter()
                .zip(&b)
                .position(|(a, b)| a.to_bits() != b.to_bits());
            assert_eq!(off, None, "{id:?}: {}", info.name);
        }
    }
}

/// What an effect costs as it comes, beside what its old code did. Worth
/// reading from `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp
/// --test unchanged -- --nocapture cost`.
#[test]
fn what_it_costs_to_have_learned_something() {
    let x = measure::noise(48_000, 0.4);
    for (id, old) in ALL {
        let mut was = old();
        was.prepare(measure::RATE, 512);
        let was = measure::cost(&mut *was, &x);
        let is = measure::cost(&mut *measure::ready(id, &[]), &x);
        println!("cost: {id:?}: {was:.1} ns a sample before, {is:.1} now");
        assert!(is < was * 2.0 + 10.0, "{id:?}: {was} and now {is}");
    }
}
