//! **What every effect costs, and a number for what comes out of it**: to hold
//! one build against another. The second number is of the samples' bits, so that
//! where it stays the same the sound did.
//!
//! ```text
//! cargo run --release -p applause-dsp --example fx_cost [effect[: part of a preset] [how often]]
//! ```
//!
//! With `shaken` in place of how often, only the numbers for the sound, of each
//! effect set at random and turned at random while it plays, at three rates and
//! in blocks of every length. With `FX_DUMP=folder` set the samples themselves are
//! left there as well, as raw `f32`, for what is not the same to the bit to be
//! measured. With `FX_ALIKE=1` the two sides are the same, as those of a voice
//! recorded with one microphone are.

use applause_dsp::shelf::presets;
use applause_plugin::{BuiltinId, PluginKind, SongPosition};
use std::time::Instant;

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

/// Two seconds of a chord, noise that dies away and clicks, the sides unlike
/// unless `FX_ALIKE` is set.
fn sound() -> (Vec<f32>, Vec<f32>) {
    let alike = std::env::var_os("FX_ALIKE").is_some();
    let mut seed = 0x2545_f491u32;
    let tone = |t: f32, hz: f32| (t * hz * std::f32::consts::TAU).sin();
    (0..RATE as usize * 2)
        .map(|k| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let x = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            let t = k as f32 / RATE;
            let hit = (-(t % 0.25) * 18.0).exp();
            let left = 0.25 * tone(t, 110.0) + 0.15 * tone(t, 554.4) + 0.5 * x * hit;
            let right = 0.25 * tone(t, 110.0) + 0.15 * tone(t, 659.3) - 0.3 * x * hit;
            (left, if alike { left } else { right })
        })
        .unzip()
}

/// A number for the bits of all of it.
fn bits(l: &[f32], r: &[f32]) -> u64 {
    l.iter().chain(r).fold(0xcbf2_9ce4_8422_2325, |h, x| {
        (h ^ x.to_bits() as u64).wrapping_mul(0x100_0000_01b3)
    })
}

fn song(sample: usize, rate: f32) -> SongPosition {
    let beat = sample as f64 * 2.0 / rate as f64;
    SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample: sample as _,
        beat,
        tempo: 120.0,
        meter: (4, 4),
        bar: (beat / 4.0) as _,
        bar_start: (beat / 4.0).floor() * 4.0,
        looping: None,
    }
}

fn shaken(id: BuiltinId) {
    let (x, y) = sound();
    for seed in 0..24u32 {
        let mut state = seed.wrapping_mul(0x9e37_79b9) | 1;
        let mut chance = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 8) as f32 / (1 << 24) as f32
        };
        let rate = [44_100.0, 48_000.0, 96_000.0][seed as usize % 3];
        let mut p = applause_dsp::make(id);
        let infos = p.params();
        // The first of them as it comes, but for what is turned.
        for info in infos.iter().filter(|_| seed > 0) {
            p.set_param(info.id, info.at(chance()));
        }
        p.prepare(rate, 512);
        let (mut l, mut r) = (x[..60_000].to_vec(), y[..60_000].to_vec());
        l[45_000..].fill(0.0);
        r[45_000..].fill(0.0);
        let mut from = 0;
        for n in [512, 64, 1, 333, 256, 7].into_iter().cycle() {
            let to = (from + n).min(l.len());
            p.set_song(&[song(from, rate)]);
            if seed % 4 == 3 {
                p.set_sidechain(&y[from..to]);
            }
            if chance() < 0.1 && !infos.is_empty() {
                let info = &infos[(chance() * infos.len() as f32) as usize];
                p.turn(info.id, info.at(chance()));
            }
            p.process(&mut l[from..to], &mut r[from..to], &[]);
            from = to;
            if from == l.len() {
                break;
            }
        }
        println!("{:016x}  {id:?} {seed}", bits(&l, &r));
        if let Some(folder) = std::env::var_os("FX_DUMP") {
            let bytes: Vec<u8> = l.iter().chain(&r).flat_map(|x| x.to_le_bytes()).collect();
            let name = format!("{id:?}_{seed}.f32");
            std::fs::write(std::path::Path::new(&folder).join(name), bytes).unwrap();
        }
    }
}

fn main() {
    let only = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    let shake = std::env::args().nth(2).is_some_and(|x| x == "shaken");
    let times = std::env::args()
        .nth(2)
        .and_then(|n| n.parse().ok())
        .unwrap_or(5);
    let (x, y) = sound();
    for id in BuiltinId::ALL {
        // The instruments are slow to make.
        let head = only.split(':').next().unwrap_or_default();
        if !format!("{id:?}").to_lowercase().contains(head) {
            continue;
        }
        if applause_dsp::make(id).kind() != PluginKind::Effect {
            continue;
        }
        if shake {
            shaken(id);
            continue;
        }
        let rest = std::iter::once(("as it comes", &[][..], None));
        let shelf = presets(id)
            .iter()
            .map(|p| (p.name, &p.sets[..], p.state.as_deref()));
        for (name, sets, state) in rest.chain(shelf) {
            let name = format!("{id:?}: {name}");
            if !name.to_lowercase().contains(&only) {
                continue;
            }
            let mut best = f64::MAX;
            let mut sum = 0u64;
            for _ in 0..times {
                let mut p = applause_dsp::make(id);
                p.prepare(RATE, BLOCK);
                for &(param, to) in sets {
                    p.set_param(param, to);
                }
                if let (Some(takes), Some(state)) = (p.takes_state(), state) {
                    takes.put_state(Some(state));
                }
                let (mut l, mut r) = (x.clone(), y.clone());
                let mut ns = 0.0;
                for (k, (l, r)) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)).enumerate() {
                    p.set_song(&[song(k * BLOCK, RATE)]);
                    let from = Instant::now();
                    p.process(l, r, &[]);
                    ns += from.elapsed().as_nanos() as f64;
                }
                best = best.min(ns / x.len() as f64);
                sum = bits(&l, &r);
            }
            println!("{best:8.1} ns  {sum:016x}  {name}");
        }
    }
}
