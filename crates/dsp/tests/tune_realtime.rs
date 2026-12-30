//! **The pitch corrector and the vocoder on the audio thread**: nothing is
//! allocated while a voice sings through them, notes come and every knob turns;
//! and what a voice costs is written down here.
//!
//! Its own binary, because it installs a counting global allocator.

#[path = "measure/clock.rs"]
mod clock;
mod singing;

use applause_dsp::tune::params::param as p;
use applause_plugin::{BuiltinId, NoteEvent};
use applause_rt::alloc::{count_allocs, CountingAllocator};
use singing::*;

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

fn voice(rate: f64) -> Vec<f32> {
    let line = |t: f64| 57.35 + 3.0 * t + 0.3 * (std::f64::consts::TAU * 5.5 * t).sin();
    let parts = [
        Part::Vowel(AH, EE, 0.6, &line),
        Part::Hiss(5_500.0, 3_000.0, 0.08, 0.4),
        Part::Rest(0.05),
        Part::Vowel(OH, AH, 0.27, &line),
    ];
    sing(rate, 0.01, &parts).wave
}

#[test]
fn neither_allocates_while_it_is_sung_through_and_played() {
    for id in [BuiltinId::VocalTune, BuiltinId::Vocoder] {
        let x = voice(48_000.0);
        let mut v = applause_dsp::make(id);
        v.prepare(48_000.0, 512);
        let infos = v.params();
        let watch = v.watch();
        let (mut l, mut r) = (vec![0.0f32; 512], vec![0.0f32; 512]);
        let mut notes = Vec::with_capacity(16);
        let ((), report) = count_allocs(|| {
            for block in 0..3_000usize {
                let n = [512, 64, 300, 1, 128][block % 5];
                for k in 0..n {
                    let at = (block * 211 + k) % x.len();
                    (l[k], r[k]) = (x[at], 0.8 * x[at]);
                }
                if let Some(watch) = &watch {
                    watch.look(block % 300 > 100, 0);
                }
                let info = &infos[block * 7 % infos.len()];
                let to = info.at((block * 37 % 101) as f32 / 100.0);
                match block % 11 {
                    0 => v.set_param(info.id, to),
                    _ => v.turn(info.id, to),
                }
                notes.clear();
                let pitch = 40 + (block * 5 % 40) as u8;
                let frame = (n / 2) as u32;
                notes.push(match block % 3 {
                    0 => NoteEvent::Off {
                        frame,
                        pitch: 40 + (block * 3 % 40) as u8,
                        channel: 0,
                    },
                    _ => NoteEvent::On {
                        frame,
                        pitch,
                        velocity: 0.8,
                        channel: 0,
                    },
                });
                v.set_sidechain(&r[..n]);
                v.process(&mut l[..n], &mut r[..n], &notes);
                if block % 700 == 699 {
                    v.all_notes_off();
                }
            }
        });
        assert_eq!(report.count, 0, "{id:?} allocated: {report}");
    }
}

/// Of one core, in hundredths, while something is sung: the best of several.
fn cost(rate: f64, sets: &[(u32, f32)], x: &[f32]) -> f64 {
    cost_of(BuiltinId::VocalTune, rate, sets, x)
}

fn cost_of(id: BuiltinId, rate: f64, sets: &[(u32, f32)], x: &[f32]) -> f64 {
    let mut v = applause_dsp::make(id);
    v.prepare(rate as f32, 256);
    for (id, to) in sets {
        v.set_param(*id, *to);
    }
    let mut best = f64::MAX;
    for _ in 0..5 {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        let began = clock::now();
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            // The vocoder has the voice on its side-chain as well.
            v.set_sidechain(&x[..l.len()]);
            v.process(l, r, &[]);
        }
        best = best.min(began.elapsed().as_secs_f64());
    }
    100.0 * best / (x.len() as f64 / rate)
}

#[test]
fn a_voice_costs_little_and_silence_nothing() {
    let mut pace = clock::Pace::new();
    let choir: Vec<(u32, f32)> = (0..4)
        .map(|k| (p::HARMONY + 10 * k, 7.0 + k as f32))
        .collect();
    println!("per cent of a core:");
    for rate in [48_000.0, 96_000.0, 192_000.0] {
        let x = voice(rate);
        let nothing = vec![0.0f32; x.len()];
        let early = cost(rate, &[(p::CHARACTER, 0.0), (p::FORMANTS, 1.0)], &x);
        let modern = cost(rate, &[], &x);
        let live = cost(rate, &[(p::LATENCY, 1.0)], &x);
        let robot = cost(rate, &[(p::CHARACTER, 2.0)], &x);
        let choir = cost(rate, &choir, &x);
        let idle = cost(rate, &[], &nothing);
        println!(
            "{rate:>7}: early {early:.2}, modern {modern:.2}, live {live:.2}, robot {robot:.2}, \
             with four harmonies {choir:.2}, silence {idle:.3}"
        );
        pace.look();
        let slower = pace.slow() * rate / 48_000.0;
        assert!(modern < 4.0 * slower && choir < 9.0 * slower && early < 2.0 * slower);
        assert!(robot < 6.0 * slower && live < 4.0 * slower && idle < 0.35 * slower);
    }
}

#[test]
fn a_vocoder_costs_little_and_silence_nothing() {
    use applause_dsp::tune::vocoder::params::param as p;
    let mut pace = clock::Pace::new();
    println!("the vocoder, per cent of a core:");
    for rate in [48_000.0, 96_000.0, 192_000.0] {
        let x = voice(rate);
        let of = |sets: &[(u32, f32)]| cost_of(BuiltinId::Vocoder, rate, sets, &x);
        let few = of(&[(p::BANDS, 3.0)]);
        let most = of(&[(p::BANDS, 7.0), (p::KIND, 1.0)]);
        let alone = of(&[(p::BANDS, 7.0), (p::KIND, 1.0), (p::LAYOUT, 2.0)]);
        let nothing = vec![0.0f32; x.len()];
        let idle = cost_of(BuiltinId::Vocoder, rate, &[], &nothing);
        println!(
            "{rate:>7}: 16 bands {few:.2}, 40 crisp {most:.2}, and its own synth {alone:.2}, \
             silence {idle:.3}"
        );
        pace.look();
        let slower = pace.slow() * rate / 48_000.0;
        assert!(few < 3.0 * slower && most < 6.0 * slower && alone < 8.0 * slower);
        assert!(idle < 0.35 * slower, "{idle}");
    }
}
