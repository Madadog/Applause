//! **What moves things in the sampler at the speed of sound**: that an LFO over
//! forty turns a second, one in tune with the note, and the sound itself do to
//! every sample what the sums say, that it is one and the same LFO on either
//! side of forty, and that nothing clicks when one comes or goes.
//!
//! The recordings are sines, so what is to come out can be written down.

use applause_dsp_shared as _;

#[allow(dead_code)]
#[path = "measure/mod.rs"]
mod measure;

use std::f64::consts::{LN_2, PI, TAU};
use std::sync::Arc;

use applause_dsp::parts::care::Care;
use applause_dsp::sampler::filter::Kind;
use applause_dsp::sampler::levels::Owned;
use applause_dsp::sampler::map::{Info, Looped, Map, Zone};
use applause_dsp::sampler::matrix::{Dest, Source};
use applause_dsp::sampler::params::{param as p, NOTE};
use applause_dsp::sampler::synth::Sampler;
use applause_plugin::{NoteEvent, Plugin, Recording};
use measure::{at, bend};

const RATE: f64 = 48_000.0;
/// How long a turn of the recorded sine is, and how high that is: a whole number
/// of samples, so that it goes round without a seam.
const TURN: usize = 24;
const TONE: f64 = RATE / TURN as f64;

const FREE: f32 = 0.0;
/// The choices of how many times the note that are half of it and once.
const HALF: f32 = 2.0;
const ONCE: f32 = 3.0;

fn on(frame: usize, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame: frame as u32,
        pitch,
        velocity: 1.0,
        channel: 0,
    }
}

/// The recorded sine `i` samples on, `i` with a fraction.
fn tone(i: f64) -> f64 {
    0.5 * (TAU * i / TURN as f64).sin()
}

fn recorded(channels: Vec<Vec<f32>>) -> Option<Arc<dyn Recording>> {
    let rate = RATE as f32;
    Some(Arc::new(Owned { channels, rate }))
}

/// A second of it, as long as it is held.
fn sine() -> Option<Arc<dyn Recording>> {
    recorded(vec![(0..48_000).map(|i| tone(i as f64) as f32).collect()])
}

/// The key it was recorded at: 440 Hz, whatever is recorded.
const KEY: u8 = 69;

fn zone() -> Zone {
    Zone {
        root: KEY,
        looped: Looped::Forward,
        ..Zone::default()
    }
}

/// One that plays `sound` as loud as it is, with these parameters.
fn with(sound: Option<Arc<dyn Recording>>, zone: &Zone, sets: &[(u32, f32)]) -> Sampler {
    let mut s = Sampler::new();
    s.prepare(RATE as f32, 512);
    let plain = [(p::VOLUME, 0.0), (p::TOUCH, 0.0), (p::MATRIX + 2, 0.0)];
    for (id, v) in plain.iter().chain(sets) {
        s.set_param(*id, *v);
    }
    let info = Info {
        rate: RATE as u32,
        frames: sound.as_ref().map_or(0, |s| s.frames() as u64),
        ..Info::default()
    };
    let map = Map {
        sounds: vec![info],
        zones: vec![zone.clone()],
        ..Map::default()
    };
    let desk = s.takes_state().unwrap();
    desk.put_sounds(&[sound]);
    desk.put_state(Some(&map.to_bytes()));
    s
}

/// `n` samples of both sides, `events` at the first of them.
fn play(s: &mut Sampler, n: usize, block: usize, events: &[NoteEvent]) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    for (k, (l, r)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
        s.process(l, r, if k == 0 { events } else { &[] });
    }
    [l, r]
}

/// What `from` does to `to` by `amount`, in slot `n`.
fn slot(n: u32, from: Source, to: Dest, amount: f32) -> [(u32, f32); 3] {
    let id = p::MATRIX + 3 * n;
    [
        (id, from as u8 as f32),
        (id + 1, to as u8 as f32),
        (id + 2, amount),
    ]
}

fn rate(hz: f32) -> [(u32, f32); 2] {
    let id = |what| p::lfo(0, what);
    [(id(p::LFO_RATE), hz), (id(p::LFO_TIME), FREE)]
}

fn tuned(ratio: f32) -> [(u32, f32); 2] {
    let id = |what| p::lfo(0, what);
    [(id(p::LFO_TIME), NOTE as f32), (id(p::LFO_RATIO), ratio)]
}

/// The left of a held note of the sine.
fn held(sets: &[&[(u32, f32)]], n: usize) -> Vec<f32> {
    let [l, _] = play(
        &mut with(sine(), &zone(), &sets.concat()),
        n,
        512,
        &[on(0, KEY)],
    );
    l
}

/// The modified Bessel function of the first kind.
fn rising(order: usize, x: f64) -> f64 {
    let all = 2_000;
    let each = |k: usize| {
        let a = PI * (k as f64 + 0.5) / f64::from(all);
        (x * a.cos()).exp() * (order as f64 * a).cos()
    };
    (0..all as usize).map(each).sum::<f64>() / f64::from(all)
}

/// And the plain one.
fn bessel(order: usize, x: f64) -> f64 {
    let all = 2_000;
    let each = |k: usize| {
        let a = PI * (k as f64 + 0.5) / f64::from(all);
        (order as f64 * a - x * a.sin()).cos()
    };
    (0..all as usize).map(each).sum::<f64>() / f64::from(all)
}

/// The tones a tone gets on either side, by what an LFO moves: a level, a side
/// and a pitch.
#[test]
fn an_lfo_at_the_speed_of_sound_makes_the_tones_it_is_to_make() {
    for (who, lfo, by) in [
        ("free", rate(300.0), 300.0),
        ("in tune", tuned(ONCE), 440.0),
        ("half the note", tuned(HALF), 220.0),
    ] {
        let tones = |to: Dest, amount: f32, about: f64| {
            let x = held(&[&lfo, &slot(1, Source::Lfo1, to, amount)], 60_000);
            [0.0, 1.0, -1.0, 2.0].map(|n| {
                let hz = about + n * by;
                f64::from(at(&x[12_000..], hz as f32))
            })
        };
        let near = |is: [f64; 4], to_be: [f64; 4], what: &str| {
            let off = is.iter().zip(to_be).map(|(a, b)| (a - 0.5 * b.abs()).abs());
            let off = off.fold(0.0, f64::max);
            println!("{who}, {what}: {is:.4?}, {off:.5} off");
            assert!(
                off < 1e-3,
                "{who}, {what}: {is:.4?} and half of {to_be:.4?}"
            );
        };
        // An octave of loudness either way.
        let i = [0, 1, 2].map(|n| rising(n, LN_2));
        near(
            tones(Dest::Volume, 0.25, TONE),
            [i[0], i[1], i[1], i[2]],
            "volume",
        );
        // Only half of each turn is any less on the left.
        let side = [1.0 - 0.6 / PI, 0.15, 0.15, 0.6 * 2.0 / (3.0 * PI) / 2.0];
        near(tones(Dest::Pan, 0.6, TONE), side, "pan");
        // As far up as down in octaves is further up in Hz.
        for (to, amount, semis) in [(Dest::Pitch, 0.05, 1.2), (Dest::Fine, 0.9, 0.9)] {
            let octaves = LN_2 * semis / 12.0;
            let about = TONE * rising(0, octaves);
            let index = TONE * 2.0 * rising(1, octaves) / by;
            let j = [0, 1, 2].map(|n| bessel(n, index));
            let is = tones(to, amount, about);
            // Its second harmonic is little enough here to be left out.
            let off = (is[0] - 0.5 * j[0]).abs().max((is[1] - 0.5 * j[1]).abs());
            println!("{who}, {to:?}: {is:.4?} and half of {j:.4?}");
            assert!(off < 0.012, "{who}, {to:?}: {is:.4?} and half of {j:.4?}");
        }
    }
}

/// What a filter with two poles makes of `x`, its cutoff in Hz and its resonance
/// in dB being what they are at each sample.
fn low(x: impl Iterator<Item = f64>, mut set: impl FnMut(usize, f64) -> (f64, f64)) -> Vec<f64> {
    let (mut a, mut b) = (0.0, 0.0);
    let each = |(i, x): (usize, f64)| {
        let (cutoff, resonance) = set(i, x);
        let g = (PI * (cutoff / RATE).min(0.49)).tan();
        let k = 2f64.sqrt() * 10f64.powf(-resonance.clamp(0.0, 40.0) / 20.0);
        let band = (a + g * (x - b)) / (1.0 + g * (g + k));
        let low = b + g * band;
        (a, b) = (2.0 * band - a, 2.0 * low - b);
        low
    };
    x.enumerate().map(each).collect()
}

/// The furthest `is` is from `to_be` at any sample.
fn off(is: &[f32], to_be: &[f64]) -> f64 {
    let each = is.iter().zip(to_be).map(|(a, b)| (f64::from(*a) - b).abs());
    each.fold(0.0, f64::max)
}

/// Sample by sample against the same sums done one at a time.
#[test]
fn a_filter_goes_where_it_is_pushed_at_every_sample() {
    let filter = [
        (p::FILTER, Kind::Low12 as u8 as f32),
        (p::CUTOFF, 1_500.0),
        (p::RESONANCE, 12.0),
    ];
    let lfo = |i: usize| (TAU * 300.0 * i as f64 / RATE).sin();
    let n = 6_000;
    let all = || (0..n).map(|i| tone(i as f64));
    let still = low(all(), |_, _| (1_500.0, 12.0));
    let sixteen_late = |i: usize| i.checked_sub(16).map_or(0.0, |i| still[i]);
    for (from, to, amount, to_be) in [
        (
            Source::Lfo1,
            Dest::Cutoff,
            0.25,
            low(all(), |i, _| (1_500.0 * (1.5 * lfo(i)).exp2(), 12.0)),
        ),
        (
            Source::Lfo1,
            Dest::Resonance,
            0.3,
            low(all(), |i, _| (1_500.0, 12.0 + 9.0 * lfo(i))),
        ),
        (
            Source::Sound,
            Dest::Cutoff,
            0.5,
            low(all(), |_, x| (1_500.0 * (3.0 * x).exp2(), 12.0)),
        ),
        (
            Source::Sound,
            Dest::Resonance,
            0.5,
            low(all(), |_, x| (1_500.0, 12.0 + 15.0 * x)),
        ),
        (
            Source::Filtered,
            Dest::Resonance,
            0.02,
            // A little enough that what it does to itself hardly counts.
            low(all(), |i, _| (1_500.0, 12.0 + 0.6 * sixteen_late(i))),
        ),
    ] {
        let x = held(&[&rate(300.0), &filter, &slot(2, from, to, amount)], n);
        let (off, much) = (off(&x, &to_be), off(&x, &still));
        println!("{from:?} to {to:?}: {off:.5} off, where it moves it by {much:.3}");
        assert!(off < 2e-3, "{from:?} to {to:?}: {off}");
        assert!(
            much > 10.0 * off,
            "{from:?} moves {to:?} by no more than {much}"
        );
    }
}

/// The sound turns itself up and down, and makes its own pitch go up and down.
#[test]
fn the_sound_moves_itself() {
    let n = 6_000;
    let x = held(&[&slot(0, Source::Sound, Dest::Volume, 0.5)], n);
    let to_be: Vec<f64> = (0..n)
        .map(|i| tone(i as f64))
        .map(|x| x * (2.0 * x).exp2())
        .collect();
    let off_by = off(&x, &to_be);
    assert!(off_by < 1e-4, "volume: {off_by}");

    // Its filter's output does the same with what comes out of that; but one that
    // rings far over the top goes no further than is said.
    for (cutoff, resonance) in [(1_500.0, 0.0), (TONE as f32, 24.0)] {
        let filter = [
            (p::FILTER, Kind::Low12 as u8 as f32),
            (p::CUTOFF, cutoff),
            (p::RESONANCE, resonance),
        ];
        let plain = held(&[&filter], n);
        let x = held(&[&filter, &slot(0, Source::Filtered, Dest::Volume, 0.5)], n);
        let to_be: Vec<f64> = plain
            .iter()
            .map(|x| f64::from(*x))
            .map(|x| x * (2.0 * x.clamp(-1.0, 1.0)).exp2())
            .collect();
        let top = to_be.iter().fold(1.0, |a: f64, x| a.max(x.abs()));
        let off_by = off(&x, &to_be) / top;
        assert!(off_by < 1e-4, "volume, from the filter: {off_by} of {top}");
        assert_eq!(top > 10.0, resonance > 0.0, "{top}");
    }

    // Each step on is as long as the sample before says.
    let x = held(&[&slot(0, Source::Sound, Dest::Pitch, 0.25)], n);
    let (mut place, mut last) = (0.0, 0.0);
    let to_be: Vec<f64> = (0..n)
        .map(|_| {
            let is = tone(place);
            place += (0.5 * f64::exp2(last)).max(0.0) * 2.0;
            last = 0.5 * is;
            is
        })
        .collect();
    // How loud it is says how fast it goes, and a kernel is flat within a fiftieth
    // of a decibel: a twentieth of a cent, which adds up.
    let off_by = off(&x, &to_be);
    println!("pitch: {off_by:.5} off");
    assert!(off_by < 0.02, "pitch: {off_by}");
}

/// Two sides move as one: by what is in the middle of them.
#[test]
fn a_sound_on_one_side_counts_half() {
    let one: Vec<f32> = (0..48_000).map(|i| tone(i as f64) as f32).collect();
    let sound = || recorded(vec![one.clone(), vec![0.0; one.len()]]);
    let sets = slot(0, Source::Sound, Dest::Volume, 1.0);
    let [l, r] = play(
        &mut with(sound(), &zone(), &sets),
        4_800,
        512,
        &[on(0, KEY)],
    );
    let to_be: Vec<f64> = (0..4_800)
        .map(|i| tone(i as f64))
        .map(|x| x * (4.0 * 0.5 * x).exp2())
        .collect();
    assert!(off(&l, &to_be) < 1e-4);
    assert!(r.iter().all(|x| *x == 0.0));
}

/// An LFO that is a little too slow to be a line of samples does what one does
/// that is a little quicker; and so does one under the wheel.
#[test]
fn an_lfo_is_the_same_whichever_way_it_is_worked_out() {
    let filter = [
        (p::FILTER, Kind::Low24 as u8 as f32),
        (p::CUTOFF, 1_800.0),
        (p::RESONANCE, 6.0),
    ];
    for (to, amount) in [
        (Dest::Pitch, 0.02),
        (Dest::Fine, 0.5),
        (Dest::Vibrato, 0.5),
        (Dest::Cutoff, 0.15),
        (Dest::Resonance, 0.3),
        (Dest::Volume, 0.15),
        (Dest::Pan, 0.5),
    ] {
        for shape in 0..5 {
            let tones = |hz: f32| {
                // The velocity is all the way up.
                let from = match to {
                    Dest::Vibrato => Source::Velocity,
                    _ => Source::Lfo1,
                };
                let shape = [(p::lfo(0, p::LFO_SHAPE), shape as f32)];
                let sets = [&rate(hz)[..], &shape, &filter, &slot(0, from, to, amount)];
                let x = held(&sets, 60_000);
                [-1.0, 0.0, 1.0].map(|n| at(&x[12_000..], TONE as f32 + n * hz))
            };
            let (slow, quick) = (tones(39.9), tones(40.1));
            assert!(slow[0] > 0.01, "{to:?}: nothing moves");
            for (a, b) in slow.iter().zip(quick) {
                assert!(
                    (a - b).abs() < 0.006,
                    "{to:?}, {shape}: {slow:.4?} {quick:.4?}"
                );
            }
        }
    }
}

/// It keeps to the note wherever that goes, and to the key where the pitch does
/// not follow it.
#[test]
fn an_lfo_in_tune_goes_with_the_note() {
    let volume = slot(0, Source::Lfo1, Dest::Volume, 0.25);
    let side = 0.5 * rising(1, LN_2);
    for (key, tune, follow, tone, by) in [
        (KEY, 0.0, 100.0, TONE, 440.0),
        (KEY - 12, 0.0, 100.0, TONE / 2.0, 220.0),
        (KEY, 7.0, 100.0, TONE * 1.498_307, 659.255),
        (KEY - 12, 0.0, 0.0, TONE, 220.0),
    ] {
        let sets = [&tuned(ONCE)[..], &volume, &[(p::PITCH, tune)]].concat();
        let zone = Zone { follow, ..zone() };
        let [x, _] = play(&mut with(sine(), &zone, &sets), 60_000, 512, &[on(0, key)]);
        let is = f64::from(at(&x[12_000..], (tone + by) as f32));
        assert!(
            (is - side).abs() < 2e-3,
            "{key} {tune} {follow}: {is} and {side}"
        );
    }
}

/// What cannot follow every sample goes by what the sound is on average.
#[test]
fn the_sound_moves_what_is_slow_as_well() {
    // Something steady turns an LFO's rate up from five to ten.
    let steady = recorded(vec![vec![0.5; 48_000]]);
    let sets = [
        slot(0, Source::Sound, Dest::Lfo1, 0.5),
        slot(1, Source::Lfo1, Dest::Volume, 0.25),
    ];
    let [x, _] = play(
        &mut with(steady, &zone(), &sets.concat()),
        96_000,
        512,
        &[on(0, KEY)],
    );
    let x: Vec<f32> = x.iter().map(|x| x - 0.5 * rising(0, LN_2) as f32).collect();
    let (is, was) = (f64::from(at(&x, 10.0)), at(&x, 5.0));
    let so = (is - rising(1, LN_2)).abs() < 1e-3 && was < 1e-3;
    assert!(so, "{is} at 10 Hz and {was} at 5");
}

/// Connections are made, led elsewhere and taken out while a note sounds, and its
/// LFO is turned from slow to quick and back.
#[test]
fn nothing_clicks_when_one_comes_or_goes() {
    let filter = [(p::FILTER, Kind::Low24 as u8 as f32), (p::CUTOFF, 3_000.0)];
    let first = |from: Source, to: Dest, amount: f32| slot(0, from, to, amount).to_vec();
    let moved = |hz: f32| vec![(p::lfo(0, p::LFO_RATE), hz)];
    let none = || vec![(p::MATRIX, 0.0)];
    let mut worst = 0.0f32;
    for (to, other) in [
        (Dest::Pitch, Dest::Volume),
        (Dest::Cutoff, Dest::Pan),
        (Dest::Resonance, Dest::Pitch),
        (Dest::Volume, Dest::Cutoff),
        (Dest::Pan, Dest::Resonance),
    ] {
        let mut s = with(sine(), &zone(), &[&filter[..], &rate(70.0)].concat());
        play(&mut s, 9_600, 512, &[on(0, KEY)]);
        for (what, sets) in [
            ("a quick LFO is connected", first(Source::Lfo1, to, 0.05)),
            ("it is led elsewhere", first(Source::Lfo1, other, 0.05)),
            ("it is slow", moved(3.0)),
            ("it is quick", moved(70.0)),
            ("the sound is in its place", first(Source::Sound, to, 0.05)),
            ("and the filter", first(Source::Filtered, to, 0.05)),
            ("it goes further", first(Source::Filtered, to, 0.08)),
            ("there is nothing", none()),
            ("the filter is back", first(Source::Filtered, other, 0.05)),
        ] {
            // In the middle of a step as well as between two.
            play(&mut s, 1_605, 512, &[]);
            let [l, r] = play(&mut s, 2_400, 512, &[]);
            let usual = bend(&l).max(bend(&r));
            for (id, v) in sets {
                s.set_param(id, v);
            }
            let [l, r] = play(&mut s, 2_400, 512, &[]);
            let now = bend(&l[..200]).max(bend(&r[..200]));
            let after = bend(&l[400..]).max(bend(&r[400..]));
            let over = now / usual.max(after);
            worst = worst.max(over);
            assert!(
                over < 1.25,
                "{to:?}: {what}: {now} where {usual} and {after} are usual"
            );
        }
    }
    println!("at the worst, {worst:.3} times as bent as what is before and after");
}

/// Everything quick at once, round a loop that is shorter than what a kernel reads
/// at times, there and back, and faded.
fn busy() -> Vec<(u32, f32)> {
    [
        &tuned(HALF)[..],
        &[
            (p::FILTER, Kind::High24 as u8 as f32),
            (p::CUTOFF, 400.0),
            (p::lfo(0, p::LFO_DELAY), 0.05),
            (p::lfo(1, p::LFO_RATE), 230.0),
            (p::lfo(1, p::LFO_SHAPE), 5.0),
        ],
        &slot(0, Source::Lfo1, Dest::Pitch, 0.4),
        &slot(1, Source::Sound, Dest::Pitch, 0.7),
        &slot(2, Source::Lfo2, Dest::Cutoff, 0.3),
        &slot(3, Source::Filtered, Dest::Resonance, 0.5),
        &slot(4, Source::Sound, Dest::Pan, 0.8),
        &slot(5, Source::Filtered, Dest::Lfo2, 0.8),
        &slot(6, Source::Lfo2, Dest::Volume, 0.2),
        &slot(7, Source::Pressure, Dest::Vibrato, 1.0),
    ]
    .concat()
}

#[test]
fn it_is_the_same_in_blocks_of_any_length_and_on_any_machine_to_the_last_bit() {
    let side = |by: f64| -> Vec<f32> {
        let each = |i: usize| (tone(i as f64 * by) + 0.4 * tone(i as f64 * by * 7.3)) as f32;
        (0..20_000).map(each).collect()
    };
    let sound = recorded(vec![side(1.0), side(0.77)]);
    for (looped, from, to) in [
        (Looped::Forward, 9_000, 9_100),
        (Looped::Both, 3_000, 9_000),
        (Looped::Held, 5_000, 8_000),
        (Looped::Off, 0, 0),
    ] {
        for quality in 0..Care::ALL.len() {
            let zone = Zone {
                looped,
                loop_start: from,
                loop_end: to,
                cross: 700,
                ..zone()
            };
            let mut sets = busy();
            sets.push((p::QUALITY, quality as f32));
            let go = |block: usize, wide: bool| {
                let mut s = with(sound.clone(), &zone, &sets);
                s.set_wide(wide);
                let touch = NoteEvent::ChannelPressure {
                    frame: 0,
                    value: 90,
                    channel: 0,
                };
                let chord = [touch, on(0, KEY - 20), on(0, KEY + 3), on(0, KEY + 30)];
                let mut all = play(&mut s, 30_000, block, &chord);
                let up = [69 - 20, 69 + 3, 69 + 30].map(|pitch| NoteEvent::Off { frame: 0, pitch, channel: 0 });
                for (all, more) in all.iter_mut().zip(play(&mut s, 9_000, block, &up)) {
                    all.extend(more);
                }
                all.map(|x| x.into_iter().map(f32::to_bits).collect::<Vec<_>>())
            };
            let whole = go(512, true);
            let any = whole[0].iter().any(|x| f32::from_bits(*x).abs() > 0.05);
            assert!(any, "{looped:?} {quality}: nothing sounds");
            for (block, wide) in [(512, false), (1, true), (77, true), (256, false)] {
                let same = go(block, wide) == whole;
                assert!(
                    same,
                    "{looped:?} {quality}: not the same at {block}, {wide}"
                );
            }
        }
    }
}

/// A loop that is pushed about is what the same sound is written out in full,
/// however far up it goes.
#[test]
fn a_loop_has_no_seam_when_its_pitch_is_pushed() {
    let long = 480 * TURN;
    let all = |n: usize| recorded(vec![(0..n).map(|i| tone(i as f64) as f32).collect()]);
    let around = Zone {
        loop_start: 20 * TURN as u64,
        loop_end: 120 * TURN as u64,
        ..zone()
    };
    let through = Zone {
        looped: Looped::Off,
        ..zone()
    };
    for (key, amount) in [(KEY, 0.3), (KEY + 12, 0.5), (KEY + 36, 0.7)] {
        // Three samples to a turn, which one that pushes itself has far up, are never
        // twice the same.
        let who = [Source::Lfo1, Source::Sound];
        for from in &who[..if key > KEY + 12 { 1 } else { 2 }] {
            let sets = [&rate(300.0)[..], &slot(0, *from, Dest::Pitch, amount)].concat();
            let go = |sound, zone: &Zone| {
                let [l, _] = play(&mut with(sound, zone, &sets), 9_600, 512, &[on(0, key)]);
                // The very first is what a copy has before the beginning.
                l[32..].to_vec()
            };
            let (looped, whole) = (go(all(long), &around), go(all(960_000), &through));
            let whole: Vec<f64> = whole.into_iter().map(f64::from).collect();
            let off = off(&looped, &whole);
            println!("{from:?} from {key}: {off:.6} off");
            assert!(off < 1e-4, "{from:?} from {key}: {off}");
        }
    }
}
