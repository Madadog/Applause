//! **What the pitch corrector does to a voice**, on voices whose pitch and
//! throat are known: where they land, in cents and in how long; that a throat
//! stays where it was, or goes with the pitch when it is to; that consonants
//! come through as they went in, when it says they will; and that what is left
//! alone is left alone, mixed or not.

use applause_dsp_shared as _;

mod singing;

use std::f64::consts::{PI, TAU};

use applause_dsp::fft::Fft;
use applause_dsp::tune::{ear::Ear, make, params::param as p};
use applause_plugin::{NoteEvent, Plugin};
use singing::*;

const RATE: f64 = 48_000.0;

type Sets<'a> = &'a [(u32, f32)];

/// At once, and every note as it is written.
const HARD: Sets = &[(p::SPEED, 0.0), (p::HUMANISE, 0.0)];
const MODERN: (u32, f32) = (p::CHARACTER, 1.0);
const EARLY: (u32, f32) = (p::CHARACTER, 0.0);
const ROBOT: (u32, f32) = (p::CHARACTER, 2.0);
const LIVE: (u32, f32) = (p::LATENCY, 1.0);
/// Early, spliced: the throat goes with the pitch.
const GOES: (u32, f32) = (p::FORMANTS, 1.0);

fn tuned(rate: f64, sets: &[Sets]) -> Box<dyn Plugin> {
    let mut v = make();
    v.prepare(rate as f32, 512);
    for (id, to) in sets.iter().copied().flatten() {
        v.set_param(*id, *to);
    }
    v
}

/// What becomes of `x`, moved back by what it says it is late by.
fn through(
    v: &mut dyn Plugin,
    x: &[f32],
    block: usize,
    notes: &[(usize, NoteEvent)],
) -> [Vec<f32>; 2] {
    let late = v.latency() as usize;
    let mut l = x.to_vec();
    l.resize(x.len() + late, 0.0);
    let mut r = l.clone();
    let mut at = 0;
    for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        let here = notes.iter().filter(|n| (at..at + l.len()).contains(&n.0));
        let here: Vec<NoteEvent> = here.map(|n| n.1.on_frame((n.0 - at) as u32)).collect();
        v.process(l, r, &here);
        at += l.len();
    }
    [l.split_off(late), r.split_off(late)]
}

fn sung(sets: &[Sets], x: &[f32]) -> Vec<f32> {
    let [l, _] = through(&mut *tuned(RATE, sets), x, 256, &[]);
    l
}

/// The notes in it, one every five milliseconds, by an ear that is proved
/// elsewhere (`tune_pitch.rs`) to be right within a cent or two.
fn heard(rate: f64, x: &[f32]) -> Vec<(f64, Option<f64>)> {
    let look = if rate > 50_000.0 { 2_048 } else { 1_024 };
    let look = if rate > 100_000.0 { 4_096 } else { look };
    let hop = look / 4;
    let mut ear = Ear::new(rate as f32, look, hop);
    ear.set_range(45.0, 1_300.0);
    let mut out = Vec::new();
    for (k, piece) in x.chunks_exact(hop).enumerate() {
        ear.hear((k * hop) as i64, piece);
        let t = ((k + 1) * hop) as i64 - look as i64;
        if t > 0 {
            let h = ear.listen(t);
            out.push((t as f64 / rate, h.voiced.then(|| note(f64::from(h.hz[1])))));
        }
    }
    out
}

/// How far off `target` it is, in cents, between two times: on average, and the
/// middle nine tenths of it at the most.
fn off(x: &[(f64, Option<f64>)], from: f64, to: f64, target: f64) -> (f64, f64) {
    let there: Vec<_> = x.iter().filter(|h| (from..to).contains(&h.0)).collect();
    let notes = there.iter().filter_map(|h| h.1);
    let mut all: Vec<f64> = notes.map(|n| 100.0 * (n - target)).collect();
    assert!(
        all.len() * 10 >= there.len() * 9,
        "{} of {}",
        all.len(),
        there.len()
    );
    let mean = all.iter().sum::<f64>() / all.len() as f64;
    all.sort_by(|a, b| (a - mean).abs().total_cmp(&(b - mean).abs()));
    (mean, (all[all.len() * 9 / 10] - mean).abs())
}

fn level(x: &[f32]) -> f64 {
    let sum: f64 = x.iter().map(|x| f64::from(*x).powi(2)).sum();
    10.0 * (sum / x.len() as f64 + 1e-30).log10()
}

fn less(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a - b).collect()
}

/// How loud each harmonic of `f` is in `x`, in dB: a throat, read off a held
/// note.
fn throat(x: &[f32], f: f64) -> Vec<f64> {
    let n = 16_384;
    let from = x.len() / 2 - n / 2;
    let window = |k: usize| 0.5 - 0.5 * (TAU * k as f64 / n as f64).cos();
    let mut re: Vec<f32> = (0..n).map(|k| x[from + k] * window(k) as f32).collect();
    let mut im = vec![0.0; n];
    Fft::new(n).forward(&mut re, &mut im);
    let power = |k: usize| f64::from(re[k]).powi(2) + f64::from(im[k]).powi(2);
    (1..)
        .map(|h| h as f64 * f / RATE * n as f64)
        .take_while(|at| *at < 5_500.0 / RATE * n as f64)
        .map(|at| {
            let near = at.round() as usize;
            10.0 * (near - 3..=near + 3).map(power).sum::<f64>().log10()
        })
        .collect()
}

/// The loudness of a throat at a frequency, between the harmonics.
fn at(throat: &[f64], f: f64, hz: f64) -> f64 {
    let x = (hz / f - 1.0).clamp(0.0, throat.len() as f64 - 1.001);
    let k = x as usize;
    throat[k] + (throat[k + 1] - throat[k]) * (x - k as f64)
}

/// By how many semitones the second throat is the first one moved, and how far
/// apart they are then, in dB.
fn moved(a: (&[f64], f64), b: (&[f64], f64)) -> (f64, f64) {
    let apart = |by: f64| {
        let ratio = 2f64.powf(by / 12.0);
        let off: Vec<f64> = (0..60)
            .map(|k| 300.0 * (3_300.0f64 / 300.0).powf(f64::from(k) / 59.0))
            .map(|hz| at(b.0, b.1, hz * ratio.max(1.0)) - at(a.0, a.1, hz * ratio.max(1.0) / ratio))
            .collect();
        let mean = off.iter().sum::<f64>() / 60.0;
        (off.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / 60.0).sqrt()
    };
    let tries = (-90..=90).map(|k| f64::from(k) * 0.1);
    tries
        .map(|by| (by, apart(by)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap()
}

#[test]
fn a_voice_that_is_off_lands_on_the_note() {
    // Forty cents off, with the vibrato a singer has: half a semitone across.
    println!(
        "{:22} {:>14} {:>14} {:>14}",
        "", "at once", "25 ms", "100 ms"
    );
    let mut worst = 0.0f64;
    for (name, sets) in [
        ("Early, spliced", &[EARLY, GOES][..]),
        ("Early, throat kept", &[EARLY]),
        ("Modern", &[MODERN]),
        ("Modern, playing live", &[MODERN, LIVE]),
        ("Early, playing live", &[EARLY, GOES, LIVE]),
        ("Robot", &[ROBOT]),
    ] {
        print!("{name:22}");
        for speed in [0.0, 25.0, 100.0] {
            let (mut mean, mut most) = (0.0f64, 0.0f64);
            for low in [40.0, 52.0, 64.0, 76.0] {
                let one = move |t: f64| low + 0.4 + 0.1 * (TAU * 5.5 * t).sin();
                let mouth = if low > 70.0 { OO } else { AH };
                let x = sing(RATE, 0.01, &[Part::Vowel(mouth, mouth, 1.5, &one)]).wave;
                let speeds = [(p::SPEED, speed), (p::HUMANISE, 0.0)];
                let y = heard(RATE, &sung(&[sets, &speeds], &x));
                let settled = 0.15 + f64::from(speed) * 0.006;
                let (m, a) = off(&y, settled, 1.4, low);
                (mean, most) = (mean.max(m.abs()), most.max(a));
                if speed == 0.0 && a > 3.0 {
                    print!("[{low}: {a:.1}]");
                }
            }
            print!(" {mean:5.1} ±{most:5.1} ct");
            assert!(mean < 2.5, "{name} at {speed} ms: {mean}");
            if speed == 0.0 {
                worst = worst.max(most);
            }
        }
        println!();
    }
    assert!(worst < 4.0, "set to go at once it is steady: {worst}");
}

#[test]
fn how_fast_it_gets_there_is_what_the_knob_says() {
    // From one note to the next with nothing between, the second 45 cents flat.
    let two = |t: f64| if t < 0.7 { 57.0 } else { 58.55 };
    let x = sing(RATE, 0.0, &[Part::Vowel(AH, AH, 1.6, &two)]).wave;
    let mut was = 0.0;
    for speed in [0.0, 20.0, 60.0, 150.0, 400.0] {
        let sets = [(p::SPEED, speed), (p::HUMANISE, 0.0)];
        let y = heard(RATE, &sung(&[&[MODERN], &sets], &x));
        // Until it is within a third of what it was out by.
        let there = y
            .iter()
            .find(|h| h.0 > 0.71 && h.1.is_some_and(|n| (n - 59.0).abs() < 0.15));
        let took = there.map_or(1.0, |h| h.0 - 0.7) * 1e3;
        println!("{speed:4} ms: there after {took:.0} ms");
        assert!(took >= was, "a slower one is slower");
        let allowed = f64::from(speed) * 1.5 + 22.0;
        assert!(
            took < allowed && took > f64::from(speed) * 0.7,
            "{speed}: {took}"
        );
        was = took;
    }
}

#[test]
fn a_throat_stays_where_it_was_or_goes_along() {
    println!("{:32} {:>10} {:>10}", "", "moved by", "left over");
    let sing_at = |note: f64| {
        let held = move |_: f64| note;
        sing(RATE, 0.001, &[Part::Vowel(AH, AH, 1.2, &held)]).wave
    };
    let x = sing_at(45.0);
    let own = throat(&x, hz(45.0));
    let check = |name: &str, sets: &[(u32, f32)], by: f64, goes: f64, within: f64, apart: f64| {
        let y = sung(&[HARD, sets], &x);
        let f = hz(45.0 + by);
        let (went, left) = moved((&own, hz(45.0)), (&throat(&y, f), f));
        println!("{name:32} {went:7.1} st {left:7.1} dB");
        assert!((went - goes).abs() <= within, "{name}: {went} for {goes}");
        assert!(left < apart, "{name}: {left}");
    };
    for by in [-5.0, 5.0] {
        let shift = (p::TRANSPOSE, by as f32);
        check(
            &format!("Modern, {by:+} semitones"),
            &[MODERN, shift],
            by,
            0.0,
            0.3,
            2.2,
        );
        check(
            &format!("Early, kept, {by:+}"),
            &[EARLY, shift],
            by,
            0.0,
            0.4,
            2.6,
        );
        check(
            &format!("Early, spliced, {by:+}"),
            &[EARLY, GOES, shift],
            by,
            by,
            0.4,
            2.2,
        );
        check(
            &format!("Robot, {by:+}"),
            &[ROBOT, shift],
            by,
            0.0,
            0.5,
            4.0,
        );
        let formant = (p::FORMANT, by as f32);
        check(
            &format!("Modern, only the throat {by:+}"),
            &[MODERN, formant],
            0.0,
            by,
            0.4,
            2.6,
        );
        let back = (p::FORMANT, -by as f32);
        check(
            &format!("Modern, {by:+} and throat {:+}", -by),
            &[MODERN, shift, back],
            by,
            -by,
            0.5,
            3.0,
        );
    }
}

#[test]
fn consonants_and_clicks_come_through_as_they_went_in_and_when_it_says() {
    let click = {
        let mut x = vec![0.0; 24_000];
        x[9_137] = 0.8;
        x
    };
    let hiss = sing(
        RATE,
        0.0,
        &[Part::Rest(0.1), Part::Hiss(6_000.0, 3_000.0, 0.3, 0.5)],
    )
    .wave;
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for sets in [
            &[MODERN][..],
            &[EARLY],
            &[EARLY, GOES],
            &[MODERN, LIVE],
            &[EARLY, GOES, LIVE],
        ] {
            let mut v = tuned(rate, &[HARD, sets]);
            let ms = f64::from(v.latency()) / rate * 1e3;
            let live = sets.contains(&LIVE);
            assert!(
                if live { ms < 15.0 } else { ms < 30.0 },
                "{ms} ms at {rate}"
            );
            let [l, r] = through(&mut *v, &click, 128, &[]);
            assert_eq!(l, r);
            assert!(
                level(&less(&l, &click)) < level(&click) - 100.0,
                "{sets:?} at {rate}"
            );
            let [l, _] = through(&mut *tuned(rate, &[HARD, sets]), &hiss, 128, &[]);
            let left = level(&less(&l, &hiss)) - level(&hiss);
            assert!(left < -100.0, "{sets:?} at {rate}: {left} dB");
        }
    }
}

#[test]
fn a_consonant_in_a_line_keeps_its_edges() {
    let vowel = |_: f64| 57.4;
    let parts = [
        Part::Vowel(AH, EH, 0.4, &vowel),
        Part::Rest(0.03),
        Part::Hiss(5_000.0, 4_000.0, 0.06, 0.6),
        Part::Vowel(EH, OO, 0.4, &vowel),
    ];
    let x = sing(RATE, 0.005, &parts).wave;
    let at = |from: f64, to: f64| (from * RATE) as usize..(to * RATE) as usize;
    for (name, sets) in [
        ("Early", [EARLY, GOES]),
        ("Modern", [MODERN, (p::FORMANT, 0.0)]),
    ] {
        let y = sung(&[HARD, &sets], &x);
        let hiss = at(0.44, 0.48);
        let left = level(&less(&y[hiss.clone()], &x[hiss.clone()])) - level(&x[hiss]);
        let gap = at(0.412, 0.422);
        println!(
            "{name}: the hiss is changed by {left:.0} dB; the gap holds {:.0} dB",
            level(&y[gap.clone()])
        );
        assert!(left < -60.0);
        assert!(level(&y[gap]) < level(&y) - 40.0, "nothing smears into it");
    }
}

#[test]
fn what_is_left_alone_is_left_alone_and_can_be_mixed_with_what_it_was() {
    let line = |t: f64| 57.3 + 0.3 * (TAU * 5.5 * t).sin() - 2.0 * (-t / 0.06).exp();
    let x = sing(RATE, 0.01, &[Part::Vowel(AH, EE, 1.2, &line)]).wave;
    let alone: Vec<(u32, f32)> = (0..12).map(|k| (p::NOTE + k, 3.0)).collect();
    let inside = 7_000..50_000;
    for sets in [&[MODERN][..], &[MODERN, LIVE], &[EARLY], &[EARLY, GOES]] {
        let y = sung(&[&alone, sets], &x);
        let left = level(&less(&y, &x)[inside.clone()]) - level(&x[inside.clone()]);
        println!("{sets:?} left alone: {left:.1} dB off what it was");
        assert!(left < -20.0);
        // Half of each is as loud as either, all the way up.
        let half = sung(&[&alone, sets, &[(p::MIX, 0.5)]], &x);
        let dip = level(&half[inside.clone()]) - level(&x[inside.clone()]);
        assert!(dip.abs() < 0.1, "{dip}");
        // And none of it is what went in, to the bit.
        assert_eq!(sung(&[HARD, sets, &[(p::MIX, 0.0)]], &x), x);
    }
    // A singer who is right all but a cent or so can be mixed as well.
    let near = |t: f64| 57.0 + 0.015 * (TAU * 0.7 * t).sin();
    let x = sing(RATE, 0.01, &[Part::Vowel(AH, EE, 1.2, &near)]).wave;
    let half = sung(&[HARD, &[MODERN, (p::MIX, 0.5)]], &x);
    let dip = level(&half[inside.clone()]) - level(&x[inside]);
    println!("within two cents and half of each: {dip:.2} dB");
    assert!(dip > -1.0);
}

#[test]
fn silence_stays_silence_and_a_voice_leaves_none_behind() {
    let held = |_: f64| 57.4;
    let mut x = vec![0.0; 9_600];
    x.extend(sing(RATE, 0.01, &[Part::Vowel(AH, AH, 0.4, &held)]).wave);
    let end = x.len();
    x.resize(end + 48_000, 0.0);
    let all = [
        &[MODERN, (p::BREATH, 100.0), (p::HARMONY, 7.0)][..],
        &[EARLY, GOES],
        &[ROBOT, (p::UNISON, 5.0)],
    ];
    for sets in all {
        let y = sung(&[HARD, sets], &x);
        assert!(
            y[..9_600 - 768].iter().all(|x| *x == 0.0),
            "{sets:?} before"
        );
        assert!(y[9_600 + 4_800..end - 4_800].iter().any(|x| x.abs() > 0.01));
        assert!(y[end + 2_600..].iter().all(|x| *x == 0.0), "{sets:?} after");
        let nothing = vec![0.0; 9_600];
        assert!(sung(&[HARD, sets], &nothing).iter().all(|x| *x == 0.0));
    }
}

fn on(at: usize, pitch: u8) -> (usize, NoteEvent) {
    let velocity = 0.8;
    (
        at,
        NoteEvent::On {
            frame: 0,
            pitch,
            velocity,
            channel: 0,
        },
    )
}

fn end(at: usize, pitch: u8) -> (usize, NoteEvent) {
    (at, NoteEvent::Off { frame: 0, pitch, channel: 0 })
}

#[test]
fn the_length_of_a_block_makes_no_difference_to_the_bit() {
    let line = |t: f64| 57.3 + 4.0 * t + 0.3 * (TAU * 5.5 * t).sin();
    let parts = [
        Part::Vowel(AH, EE, 0.5, &line),
        Part::Hiss(5_000.0, 3_000.0, 0.05, 0.4),
        Part::Vowel(OH, AH, 0.3, &line),
    ];
    let x = sing(RATE, 0.01, &parts).wave;
    let notes = [
        on(3_000, 60),
        on(3_001, 64),
        end(15_000, 60),
        on(15_000, 67),
        end(30_000, 64),
    ];
    let harmony = [
        (p::HARMONY, 7.0),
        (p::HARMONY + 10, 13.0),
        (p::BREATH, 50.0),
    ];
    for sets in [
        &[MODERN][..],
        &[EARLY, GOES],
        &[ROBOT, (p::UNISON, 3.0)],
        &[MODERN, LIVE],
    ] {
        for from in [0.0, 1.0] {
            let sets: [Sets; 3] = [
                sets,
                &harmony,
                &[(p::FROM, from), (p::SCALE, 1.0), (p::MIX, 0.8)],
            ];
            let whole = through(&mut *tuned(RATE, &sets), &x, 512, &notes);
            for block in [1, 37, 256] {
                let other = through(&mut *tuned(RATE, &sets), &x, block, &notes);
                assert!(whole == other, "{sets:?} in blocks of {block}");
            }
        }
    }
}

#[test]
fn it_works_the_same_at_every_rate() {
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0] {
        let line = |t: f64| 57.35 + 0.1 * (TAU * 5.5 * t).sin();
        let x = sing(rate, 0.01, &[Part::Vowel(AH, EE, 1.0, &line)]).wave;
        for sets in [&[MODERN][..], &[EARLY, GOES], &[ROBOT]] {
            let [l, _] = through(&mut *tuned(rate, &[HARD, sets]), &x, 256, &[]);
            let (mean, most) = off(&heard(rate, &l), 0.15, 0.9, 57.0);
            assert!(
                mean.abs() < 2.0 && most < 4.0,
                "{sets:?} at {rate}: {mean} ±{most}"
            );
            let loud = level(&l) - level(&x);
            assert!(loud.abs() < 4.0, "{sets:?} at {rate}: {loud} dB");
        }
    }
}

#[test]
fn it_sings_the_notes_of_another_track() {
    let held = |_: f64| 57.3;
    let x = sing(RATE, 0.01, &[Part::Vowel(AH, AH, 2.0, &held)]).wave;
    let second = 24_000;
    let notes = [
        on(0, 60),
        end(second, 60),
        on(second, 52),
        end(2 * second, 52),
        on(2 * second, 69),
        end(3 * second, 69),
    ];
    let plays = |any: f32, sets: Sets| {
        let sets: [Sets; 3] = [HARD, sets, &[(p::FROM, 1.0), (p::OCTAVES, any)]];
        let [l, _] = through(&mut *tuned(RATE, &sets), &x, 256, &notes);
        heard(RATE, &l)
    };
    for sets in [&[MODERN][..], &[EARLY, GOES], &[ROBOT]] {
        // As they are played, and in whichever octave is nearest.
        let y = plays(0.0, sets);
        for (k, want) in [60.0, 52.0, 69.0, 57.0].into_iter().enumerate() {
            let from = 0.5 * k as f64;
            let (mean, _) = off(&y, from + 0.12, from + 0.45, want);
            assert!(mean.abs() < 3.0, "{sets:?}: {mean} off {want}");
            // And at the time: a hop or so either side.
            if k > 0 {
                let (mean, _) = off(&y, from + 0.025, from + 0.045, want);
                assert!(mean.abs() < 60.0, "{sets:?}: {mean} off {want} right after");
            }
        }
        if sets != [ROBOT] {
            let y = plays(1.0, sets);
            for (k, want) in [60.0, 52.0, 57.0].into_iter().enumerate() {
                let from = 0.5 * k as f64;
                let (mean, _) = off(&y, from + 0.12, from + 0.45, want);
                assert!(mean.abs() < 3.0, "{sets:?}: {mean} off {want}");
            }
        }
    }
}

/// How loud `x` is at `f`, in dB.
fn tone(x: &[f32], f: f64) -> f64 {
    let n = 32_768;
    let from = x.len() / 2 - n / 2;
    let (mut re, mut im) = (0.0, 0.0);
    for (k, x) in x[from..from + n].iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * k as f64 / n as f64).cos();
        let (s, c) = (TAU * f / RATE * k as f64).sin_cos();
        re += w * f64::from(*x) * c;
        im += w * f64::from(*x) * s;
    }
    10.0 * (re * re + im * im).log10()
}

/// How much louder the tone at `note` is than what is a quarter tone from it.
fn stands_out(x: &[f32], note: f64) -> f64 {
    let beside = tone(x, hz(note - 0.5)).max(tone(x, hz(note + 0.5)));
    tone(x, hz(note)) - beside
}

#[test]
fn harmonies_are_notes_of_the_scale_and_the_robot_sings_chords() {
    let held = |_: f64| 57.3;
    let x = sing(RATE, 0.002, &[Part::Vowel(AH, AH, 1.5, &held)]).wave;
    // A minor's scale, from A: a third up is C, a fifth up E, a third down F.
    let voices = [
        (p::KEY, 9.0),
        (p::SCALE, 2.0),
        (p::LEAD, -60.0),
        (p::HARMONY, 7.0),
        (p::HARMONY + p::LOOSE, 0.0),
        (p::HARMONY + 10, 9.0),
        (p::HARMONY + 10 + p::LOOSE, 0.0),
        (p::HARMONY + 20, 5.0),
        (p::HARMONY + 20 + p::LOOSE, 0.0),
    ];
    let y = sung(&[HARD, &[MODERN], &voices], &x);
    for note in [60.0, 64.0, 53.0] {
        let by = stands_out(&y, note);
        println!("harmony at {note}: {by:.0} dB clear");
        assert!(by > 15.0, "{note}: {by}");
    }
    let lead = tone(&y, hz(57.0)) - tone(&y, hz(60.0));
    assert!(lead < -40.0, "and the lead is off: {lead}");

    let chord = [on(0, 48), on(0, 55), on(0, 64), on(0, 71)];
    let mut v = tuned(RATE, &[HARD, &[ROBOT, (p::FROM, 1.0)]]);
    let [l, _] = through(&mut *v, &x, 256, &chord);
    for note in [48.0, 55.0, 64.0, 71.0] {
        let by = stands_out(&l, note);
        println!("robot at {note}: {by:.0} dB clear");
        assert!(by > 15.0, "{note}: {by}");
    }
}

/// How far each of the strongest harmonics of a held note at `note` drops for
/// four of its cycles, in dB under where it mostly is: the worst of them.
fn worst_dip(x: &[f32], note: f64) -> f64 {
    // Two cycles to either side: its neighbours come to nothing in that.
    let half = (2.0 * RATE / hz(note)).round() as i64;
    let all = |h: f64| -> Vec<f64> {
        let w = TAU * hz(note) * h / RATE;
        let at = (12_000..x.len() as i64 - 12_000).step_by(96);
        let level = |mid: i64| {
            let (mut re, mut im) = (0.0, 0.0);
            for d in -half..half {
                let rise = 0.5 + 0.5 * (PI * d as f64 / half as f64).cos();
                let (s, c) = (w * (mid + d) as f64).sin_cos();
                let x = rise * f64::from(x[(mid + d) as usize]);
                (re, im) = (re + x * c, im + x * s);
            }
            10.0 * (re * re + im * im).log10()
        };
        let mut all: Vec<f64> = at.map(level).collect();
        all.sort_by(f64::total_cmp);
        all
    };
    let harmonics: Vec<_> = (1..=8).map(|h| all(f64::from(h))).collect();
    let middle = |a: &[f64]| a[a.len() / 2];
    let loudest = (harmonics.iter().map(|a| middle(a))).fold(-200.0, f64::max);
    (harmonics.iter())
        .filter(|a| middle(a) > loudest - 20.0)
        .map(|a| middle(a) - a[0])
        .fold(0.0, f64::max)
}

#[test]
fn a_vibrato_through_another_mouth_does_not_flutter() {
    let mut worst = 0.0f64;
    for note in 48..64 {
        let shaking = |t: f64| f64::from(note) + 0.4 * (TAU * 5.5 * t).sin();
        for (name, mouth) in [("ah", AH), ("oo", OO)] {
            let x = sing(RATE, 0.0, &[Part::Vowel(mouth, mouth, 1.0, &shaking)]).wave;
            let dips = [-5.0, -3.0, 3.0, 5.0].map(|formant| {
                let y = sung(&[HARD, &[MODERN, (p::FORMANT, formant)]], &x);
                worst_dip(&y, f64::from(note))
            });
            println!("{note} {name}: down by {dips:.1?} dB at most");
            worst = dips.into_iter().fold(worst, f64::max);
        }
    }
    assert!(worst < 4.0, "{worst}");
}

#[test]
fn a_harmony_goes_from_note_to_note_beside_the_lead() {
    use applause_dsp::tune::ear::Ear;
    // Sung from A to C to E to B, with an eighth of a second between: a third
    // above that is three semitones, or four over the C.
    let line = |t: f64| {
        let notes = [57.2, 60.3, 63.8, 59.2];
        let (k, x) = ((t / 0.5) as usize, (t / 0.5).fract());
        let next = notes[(k + 1).min(3)];
        let part = ((x - 0.75) / 0.25).clamp(0.0, 1.0);
        notes[k.min(3)] + (next - notes[k.min(3)]) * part * part * (3.0 - 2.0 * part)
    };
    let x = sing(RATE, 0.0, &[Part::Vowel(AH, AH, 2.0, &line)]).wave;
    let minor = [MODERN, (p::KEY, 9.0), (p::SCALE, 2.0), (p::SPEED, 25.0)];
    let third = [
        (p::LEAD, -60.0),
        (p::HARMONY, 7.0),
        (p::HARMONY + p::LOOSE, 0.0),
    ];
    let heard = |y: &[f32]| -> Vec<f64> {
        let mut ear = Ear::new(RATE as f32, 1024, 256);
        let hops = y.as_chunks::<256>().0.iter().enumerate();
        hops.map(|(k, piece)| {
            ear.hear(k as i64 * 256, piece);
            let now = ear.listen((k as i64 + 1) * 256 - 1024);
            if now.voiced {
                note(f64::from(now.hz[1]))
            } else {
                f64::NAN
            }
        })
        .collect()
    };
    let lead = heard(&sung(&[&minor], &x));
    let other = heard(&sung(&[&minor, &third], &x));
    let apart: Vec<f64> = (lead.iter().zip(&other))
        .map(|(a, b)| b - a)
        .filter(|by| by.is_finite())
        .collect();
    let (least, most) = (apart.iter()).fold((9.0f64, 0.0f64), |m, x| (m.0.min(*x), m.1.max(*x)));
    println!(
        "the third above is {least:.2} to {most:.2} semitones above, {} times",
        apart.len()
    );
    assert!(apart.len() > 300, "{}", apart.len());
    assert!(least > 2.8 && most < 4.2, "{least} {most}");
}

#[test]
fn a_harmony_octaves_away_is_no_louder_for_it() {
    let held = |_: f64| 57.3;
    let voice = sing(RATE, 0.0, &[Part::Vowel(AH, AH, 0.6, &held)]).wave;
    for octaves in 0..4 {
        // It is an octave above the lead, and the throat goes along.
        let sets = [
            EARLY,
            GOES,
            (p::HARMONY, 11.0),
            (p::HARMONY + p::LEVEL, 0.0),
            (p::LEAD, -60.0),
            (p::OCTAVE, f32::min(octaves as f32, 2.0)),
            (p::TRANSPOSE, if octaves == 3 { 12.0 } else { 0.0 }),
        ];
        let [l, _] = through(&mut *tuned(RATE, &[&sets]), &voice, 256, &[]);
        let level = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
        let by = 20.0 * (level(&l[9_600..]) / level(&voice[9_600..])).log10();
        let peak = l[9_600..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        println!("{} octaves up: {by:+.1} dB, peak {peak:.2}", octaves + 1);
        assert!(by.abs() < 2.0 && peak < 0.8, "{octaves}: {by} dB, {peak}");
    }
}

#[test]
fn nothing_anyone_sends_it_makes_it_shout() {
    let mut seed = 7u32;
    let mut white = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        seed as f32 / u32::MAX as f32 - 0.5
    };
    let noise: Vec<f32> = (0..24_000).map(|_| white()).collect();
    let square: Vec<f32> = (0..24_000)
        .map(|k| if k % 700 < 350 { 0.9 } else { -0.9 })
        .collect();
    let high: Vec<f32> = (0..24_000)
        .map(|k| (TAU * 0.44 * k as f64).sin() as f32)
        .collect();
    let still = vec![0.7f32; 24_000];
    let mut odd = noise.clone();
    odd[5_000] = f32::NAN;
    odd[6_000] = f32::INFINITY;
    for x in [&noise, &square, &high, &still, &odd] {
        for sets in [
            &[
                MODERN,
                (p::TRANSPOSE, 12.0),
                (p::OCTAVE, 2.0),
                (p::BREATH, 100.0),
            ][..],
            &[
                MODERN,
                (p::TRANSPOSE, -12.0),
                (p::OCTAVE, -2.0),
                (p::FORMANT, 12.0),
            ],
            &[EARLY, GOES, (p::TRANSPOSE, 12.0), (p::OCTAVE, 2.0)],
            &[ROBOT, (p::CARRIER, 3.0), (p::FORMANT, -12.0)],
        ] {
            let mut v = tuned(RATE, &[HARD, sets, &[(p::HARMONY, 11.0)]]);
            let _ = through(&mut *v, x, 256, &[]);
            // Whatever that was, a voice after it is a voice.
            let held = |_: f64| 57.3;
            let voice = sing(RATE, 0.0, &[Part::Vowel(AH, AH, 0.6, &held)]).wave;
            let [l, _] = through(&mut *v, &voice, 256, &[]);
            let peak = l[9_600..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                peak.is_finite() && peak < 4.0 && peak > 0.05,
                "{sets:?}: {peak}"
            );
        }
    }
}
