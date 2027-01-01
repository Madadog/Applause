//! **The sampler keeping a recording as long as it was**, at whatever pitch, or in time
//! with the song: that it is in tune, that nothing is heard of the joins, and that what
//! is struck is struck once and when it should be.
//!
//! `cargo test -p applause-dsp --test sampler_time -- --nocapture` prints the figures.

use applause_dsp_shared as _;

#[allow(dead_code)]
#[path = "measure/mod.rs"]
mod measure;

use std::f64::consts::TAU;
use std::sync::Arc;

use applause_dsp::sampler::levels::Owned;
use applause_dsp::sampler::map::{Info, Looped, Map, Zone};
use applause_dsp::sampler::params::param as p;
use applause_dsp::sampler::synth::Sampler;
use applause_plugin::{NoteEvent, Plugin, Recording, SongPosition};
use measure::{db, rms};

const RATE: f32 = 48_000.0;
const KEPT: f32 = 1.0;
const IN_TIME: f32 = 2.0;

fn on(pitch: u8) -> NoteEvent {
    NoteEvent::On { frame: 0, pitch, velocity: 1.0, channel: 0 }
}

fn with(x: Vec<f32>, rate: f32, zone: Zone, sets: &[(u32, f32)]) -> Sampler {
    let frames = x.len() as u64;
    let sound: Option<Arc<dyn Recording>> = Some(Arc::new(Owned { channels: vec![x], rate }));
    let map = Map {
        sounds: vec![Info { name: String::new(), rate: rate as u32, frames }],
        zones: vec![zone],
        ..Map::default()
    };
    let mut s = Sampler::new();
    s.prepare(RATE, 512);
    s.set_param(p::VOLUME, 0.0);
    s.set_param(p::TOUCH, 0.0);
    sets.iter().for_each(|(id, v)| s.set_param(*id, *v));
    let desk = s.takes_state().unwrap();
    desk.put_sounds(&[sound]);
    desk.put_state(Some(&map.to_bytes()));
    s
}

fn play(s: &mut Sampler, seconds: f32, block: usize, key: u8) -> Vec<f32> {
    let n = (seconds * RATE) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for (k, (l, r)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
        let now = [on(key)];
        s.process(l, r, if k == 0 { &now } else { &[] });
    }
    l
}

/// A tone with harmonics, which a join in the wrong place tears.
fn tone(seconds: f32, hz: f64, rate: f32) -> Vec<f32> {
    let one = |i: usize| {
        let t = TAU * hz * i as f64 / f64::from(rate);
        (1..=6).map(|k| (t * f64::from(k) + f64::from(k * k)).sin() / f64::from(k)).sum::<f64>() * 0.2
    };
    (0..(seconds * rate) as usize).map(|i| one(i) as f32).collect()
}

/// Bursts of noise over a thump, at these seconds.
fn hits(at: &[f32], seconds: f32) -> Vec<f32> {
    let mut x = vec![0.0f32; (seconds * RATE) as usize];
    let mut seed = 1u32;
    for &at in at {
        let from = (at * RATE) as usize;
        for (i, x) in x[from..].iter_mut().enumerate().take(12_000) {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = seed as i32 as f32 / i32::MAX as f32;
            let t = i as f32 / RATE;
            *x += 0.3 * noise * (-t * 60.0).exp() + 0.5 * (TAU as f32 * 60.0 * t).sin() * (-t * 12.0).exp();
        }
    }
    x
}

/// Where the level jumps up, in seconds.
fn struck(x: &[f32]) -> Vec<f32> {
    const FRAME: usize = 48;
    let level: Vec<f32> = x.chunks(FRAME).map(|c| c.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>()).collect();
    let mut out: Vec<f32> = Vec::new();
    for k in 1..level.len() {
        let before = level[k.saturating_sub(15)..k].iter().copied().fold(0.0, f32::max);
        let at = (k * FRAME) as f32 / RATE;
        if level[k] > 0.05 && level[k] > 3.0 * before && out.last().is_none_or(|l| at - l > 0.03) {
            out.push(at);
        }
    }
    out
}

/// The loudest of what is in `x` and is no harmonic of `hz`, against all of it.
fn beside(x: &[f32], hz: f64) -> f32 {
    let mut rest = x.to_vec();
    let n = x.len() as f64;
    for k in 1..=40 {
        let w = TAU * hz * f64::from(k) / f64::from(RATE);
        if w > 3.0 {
            break;
        }
        let (mut a, mut b) = (0.0, 0.0);
        for (i, x) in x.iter().enumerate() {
            a += f64::from(*x) * (w * i as f64).cos();
            b += f64::from(*x) * (w * i as f64).sin();
        }
        let (a, b) = (2.0 * a / n, 2.0 * b / n);
        for (i, x) in rest.iter_mut().enumerate() {
            *x -= (a * (w * i as f64).cos() + b * (w * i as f64).sin()) as f32;
        }
    }
    db(rms(&rest) / rms(x))
}

/// How loud `hz` is in `x`.
fn of(x: &[f32], hz: f64) -> f32 {
    let (mut a, mut b) = (0.0, 0.0);
    for (i, x) in x.iter().enumerate() {
        let w = TAU * hz * i as f64 / f64::from(RATE);
        a += f64::from(*x) * w.cos();
        b += f64::from(*x) * w.sin();
    }
    (2.0 * a.hypot(b) / x.len() as f64) as f32
}

#[test]
fn at_its_own_pitch_and_speed_it_is_what_it_was() {
    let x = [hits(&[0.0, 0.3, 0.45], 1.0), tone(1.0, 220.0, RATE)].concat();
    for rate in [RATE, 44_100.0] {
        let plain = play(&mut with(x.clone(), rate, Zone::default(), &[]), 2.0, 256, 60);
        let kept = play(&mut with(x.clone(), rate, Zone::default(), &[(p::LENGTH, KEPT)]), 2.0, 256, 60);
        let off = plain.iter().zip(&kept).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 1e-5, "{rate}: {off}");
    }
}

#[test]
fn however_high_it_is_played_it_is_in_tune_and_as_long() {
    for hz in [55.0, 220.0, 587.0] {
        for key in [36u8, 48, 55, 59, 61, 67, 72, 84] {
            let want = hz * ((f64::from(key) - 60.0) / 12.0).exp2();
            let mut s = with(tone(2.0, hz, RATE), RATE, Zone::default(), &[(p::LENGTH, KEPT)]);
            let x = play(&mut s, 2.4, 256, key);
            let (steady, after) = (&x[9_600..86_400], &x[98_400..]);
            let (is, torn) = (of(steady, want) / of(&tone(2.0, hz, RATE)[9_600..86_400], hz), beside(steady, want));
            println!("{hz} Hz at {key}: {:.1} dB, {torn:.1} dB beside it", db(is));
            assert!((0.8..1.1).contains(&is), "{hz} at {key}: {is}");
            assert!(rms(after) < 1e-3, "{hz} at {key} is not over when it should be");
        }
    }
}

#[test]
fn what_is_struck_is_struck_once_and_in_time() {
    let at = [0.0, 0.25, 0.375, 0.5, 0.75, 1.0, 1.125, 1.5];
    let x = hits(&at, 2.0);
    for (speed, key) in [(0.5, 60), (0.75, 60), (1.3, 60), (2.0, 60), (1.0, 53), (1.0, 72), (0.6, 67)] {
        let sets = [(p::LENGTH, KEPT), (p::SPEED, speed)];
        let x = play(&mut with(x.clone(), RATE, Zone::default(), &sets), 2.0 / speed + 0.2, 256, key);
        let (found, want) = (struck(&x), at[1..].iter().map(|t| t / speed).collect::<Vec<_>>());
        println!("{speed} at {key}: {found:.3?}");
        let found: Vec<f32> = found.into_iter().filter(|t| *t > 0.02).collect();
        assert_eq!(found.len(), want.len(), "{speed} at {key}: {found:?} for {want:?}");
        for (a, b) in found.iter().zip(&want) {
            assert!((a - b).abs() < 0.005, "{speed} at {key}: {a} for {b}");
        }
    }
}

#[test]
fn in_time_with_the_song_a_bar_is_a_bar() {
    let x = hits(&[0.0, 0.5, 1.0, 1.5], 2.0);
    let sets = [(p::LENGTH, IN_TIME), (p::RECORDED, 120.0)];
    for tempo in [90.0, 150.0] {
        let mut s = with(x.clone(), RATE, Zone::default(), &sets);
        s.set_song(&[SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample: 0,
            beat: 0.0,
            tempo,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        }]);
        let x = play(&mut s, 2.5, 256, 60);
        let found: Vec<f32> = struck(&x).into_iter().filter(|t| *t > 0.02).collect();
        for (k, t) in found.iter().enumerate() {
            let want = (k + 1) as f32 * 60.0 / tempo as f32;
            assert!((t - want).abs() < 0.005, "{tempo}: {found:?}");
        }
        assert_eq!(found.len(), 3);
    }
}

#[test]
fn a_loop_goes_round_in_its_own_time_and_one_that_stands_still_goes_on() {
    let hz = 200.0;
    let zone = Zone { looped: Looped::Forward, loop_start: 24_000, loop_end: 72_000, ..Zone::default() };
    for (speed, key) in [(1.0, 67), (0.5, 60), (0.0, 60), (0.0, 48), (3.0, 53)] {
        let sets = [(p::LENGTH, KEPT), (p::SPEED, speed)];
        let mut s = with(tone(2.0, hz, RATE), RATE, zone.clone(), &sets);
        let x = play(&mut s, 6.0, 256, key);
        let want = hz * ((f64::from(key) - 60.0) / 12.0).exp2();
        let steady = &x[192_000..];
        let torn = beside(steady, want);
        println!("speed {speed} at {key}: {torn:.1} dB");
        let level = |x: &[f32]| x.chunks(2_400).map(rms).fold((f32::MAX, 0.0f32), |(a, b), r| (a.min(r), b.max(r)));
        let (least, most) = level(steady);
        assert!(least > 0.7 * most, "speed {speed} at {key}: {least} to {most}");
    }
}

/// Printed, and only that it is not out of all proportion is looked at.
#[test]
fn what_it_costs() {
    let x = [hits(&[0.0, 0.2, 0.5], 1.0), tone(3.0, 131.0, RATE)].concat();
    let cost = |sets: &[(u32, f32)]| {
        let mut s = with(x.clone(), RATE, Zone::default(), sets);
        let (mut l, mut r) = ([0.0; 128], [0.0; 128]);
        let keys: Vec<NoteEvent> = (40..72).map(on).collect();
        let (mut most, from) = (0.0f64, std::time::Instant::now());
        for k in 0..750 {
            let at = std::time::Instant::now();
            s.process(&mut l, &mut r, if k == 0 { &keys } else { &[] });
            most = most.max(at.elapsed().as_secs_f64());
        }
        // Two seconds.
        (from.elapsed().as_secs_f64() / 2.0 * 100.0, most * 1e3)
    };
    for (name, sets) in [("with its pitch", &[][..]), ("kept", &[(p::LENGTH, KEPT)]), ("half as fast", &[(p::LENGTH, KEPT), (p::SPEED, 0.5)])] {
        let (share, most) = cost(sets);
        println!("32 notes {name}: {share:.2} % of a core, {most:.2} ms the longest block of 2.67");
    }
}

#[test]
fn blocks_of_any_size_play_the_same() {
    let x = [hits(&[0.0, 0.2, 0.5], 1.0), tone(1.0, 131.0, RATE)].concat();
    let sets = [(p::LENGTH, KEPT), (p::SPEED, 0.7)];
    let one = play(&mut with(x.clone(), RATE, Zone::default(), &sets), 2.0, 512, 65);
    let other = play(&mut with(x, RATE, Zone::default(), &sets), 2.0, 37, 65);
    assert!(one == other);
}
