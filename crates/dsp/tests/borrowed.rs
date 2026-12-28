//! **The instruments' effects on a track of their own**: that each is what it
//! was in the instrument, comes out about as loud as what went in, is silent
//! when nothing goes in, and what it costs.

use applause_dsp_shared as _;

use applause_dsp::effects::{GuitarAmp, Machine};
use applause_dsp::{analog::fx, strings::params::param as p};
use applause_plugin::{BuiltinId, MachineId, Plugin};

/// The time this thread was given, which a busy machine does not stretch.
#[path = "measure/clock.rs"]
mod clock;

const SR: f32 = 48_000.0;

fn all() -> Vec<BuiltinId> {
    let mut out: Vec<_> = MachineId::ALL.into_iter().map(BuiltinId::Machine).collect();
    out.extend([
        BuiltinId::GuitarAmp,
        BuiltinId::Room,
        BuiltinId::DrumBus,
        BuiltinId::Section,
    ]);
    out
}

/// Plucks at -12 dB, not quite the same on either side.
fn plucks(secs: f32) -> [Vec<f32>; 2] {
    let n = (secs * SR) as usize;
    let side = |shift: f32| {
        (0..n).map(move |i| {
            let t = i as f32 / SR;
            let since = t % 0.5;
            let hz = [110.0, 146.8, 196.0, 246.9][(t / 0.5) as usize % 4];
            let tone = |k: f32| (std::f32::consts::TAU * hz * k * since + shift).sin() / k;
            0.13 * (-3.0 * since).exp() * (tone(1.0) + tone(2.0) + tone(3.0) + tone(5.0))
        })
    };
    [side(0.0).collect(), side(0.3).collect()]
}

fn run(p: &mut dyn Plugin, [l, r]: &mut [Vec<f32>; 2], block: usize) {
    for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        p.process(l, r, &[]);
    }
}

fn rms(x: &[Vec<f32>; 2]) -> f32 {
    let n = (x[0].len() + x[1].len()) as f32;
    (x.iter().flatten().map(|x| x * x).sum::<f32>() / n).sqrt()
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

#[test]
fn every_machine_is_a_model_and_every_model_is_a_machine() {
    let names: Vec<_> = MachineId::ALL.iter().map(|m| m.name()).collect();
    // All but the first, which is nothing.
    let models: Vec<_> = fx::MODELS[1..].iter().map(|m| m.name).collect();
    assert_eq!(names, models);
}

#[test]
fn a_machine_sounds_as_it_does_in_the_synthesiser() {
    for (n, id) in MachineId::ALL.into_iter().enumerate() {
        let mut inside = fx::Effect::new();
        inside.prepare(SR, applause_dsp::analog::Quality::Good);
        inside.set_model(n + 1);
        for (k, knob) in fx::MODELS[n + 1].knobs.iter().enumerate() {
            if matches!(knob.name, "Hiss" | "Leak") {
                inside.set_knob(k, 0.0);
            }
        }
        let mut alone = Machine::new(id);
        alone.prepare(SR, 256);
        let (mut a, mut b) = (plucks(0.6), plucks(0.6));
        let [l, r] = &mut a;
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            inside.process(l, r);
        }
        run(&mut alone, &mut b, 256);
        assert!(a == b, "{}", id.name());
    }
}

#[test]
fn each_comes_out_about_as_loud_as_it_went_in_and_ends() {
    for id in all() {
        let mut p = applause_dsp::make(id);
        p.prepare(SR, 256);
        let mut x = plucks(3.0);
        let before = rms(&x);
        run(&mut *p, &mut x, 256);
        let change = db(rms(&x) / before);
        println!("{:<18} {change:+.1} dB", id.display_name());
        assert!(
            change.abs() < 7.0,
            "{} is {change:+.1} dB",
            id.display_name()
        );
        // Long enough for the longest of them, a plate.
        let mut rest = [vec![0.0; 48_000 * 9], vec![0.0; 48_000 * 9]];
        run(&mut *p, &mut rest, 256);
        let last = rest.map(|x| x[48_000 * 8..].to_vec());
        assert!(db(rms(&last)) < -90.0, "{} goes on", id.display_name());
    }
}

#[test]
fn a_block_of_any_size_sounds_the_same() {
    for id in [BuiltinId::DrumBus, BuiltinId::Section] {
        let play = |block| {
            let mut p = applause_dsp::make(id);
            p.prepare(SR, block);
            let mut x = plucks(1.0);
            run(&mut *p, &mut x, block);
            x
        };
        let (a, b) = (play(256), play(48));
        let apart = a.iter().flatten().zip(b.iter().flatten());
        let most = apart.map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(most < 1e-4, "{} by {most}", id.display_name());
    }
}

#[test]
fn a_section_begins_with_the_sound_however_the_blocks_are_cut() {
    // Silence, something, long enough nothing for it to come to rest, and again.
    let mut x = [vec![0.0; 1_003], vec![0.0; 1_003]];
    for silence in [5_001, 77] {
        for (x, more) in x.iter_mut().zip(plucks(0.05)) {
            x.extend(more);
            x.extend(vec![0.0; silence]);
        }
    }
    let play = |block| {
        let mut p = applause_dsp::make(BuiltinId::Section);
        p.prepare(SR, 512);
        let mut x = x.clone();
        run(&mut *p, &mut x, block);
        x
    };
    let whole = play(512);
    assert!(whole != x, "it does something");
    for block in [1, 7, 16, 100] {
        assert!(play(block) == whole, "blocks of {block}");
    }
}

#[test]
fn a_new_amplifier_bends_and_one_with_nothing_on_does_not() {
    let mut amp = GuitarAmp::new();
    // What a parameter says it is made as is what it is made as.
    for info in amp.params() {
        assert_eq!(info.value, info.default, "{}", info.name);
    }
    let off = [(p::AMP, 0.0), (p::DRIVE, 0.0), (p::CABINET, 0.0)];
    for (id, v) in off.into_iter().chain([(GuitarAmp::OUTPUT, 0.0)]) {
        amp.set_param(id, v);
    }
    amp.prepare(SR, 256);
    let (plain, mut x) = (plucks(1.0), plucks(1.0));
    run(&mut amp, &mut x, 256);
    assert!(plain == x, "with everything off it is not there");
}

#[test]
fn what_each_costs() {
    for id in all() {
        let mut p = applause_dsp::make(id);
        p.prepare(SR, 256);
        let mut x = plucks(1.0);
        run(&mut *p, &mut x, 256);
        let mut x = plucks(1.0);
        let from = clock::now();
        run(&mut *p, &mut x, 256);
        let busy = from.elapsed().as_secs_f64() * 100.0;
        let mut nothing = [vec![0.0; 48_000], vec![0.0; 48_000]];
        for _ in 0..10 {
            run(&mut *p, &mut nothing, 256);
            nothing.iter_mut().for_each(|x| x.fill(0.0));
        }
        let from = clock::now();
        run(&mut *p, &mut nothing, 256);
        let idle = from.elapsed().as_secs_f64() * 100.0;
        println!(
            "{:<18} {busy:5.2} % of a core, {idle:5.2} % with nothing",
            id.display_name()
        );
        let level = db(nothing.iter().flatten().fold(0.0f32, |a, x| a.max(x.abs())));
        println!("    {level:.0} dB left");
        assert!(idle < 0.5 * busy, "{} works at nothing", id.display_name());
        assert!(busy < 60.0, "{} takes {busy} %", id.display_name());
    }
}
