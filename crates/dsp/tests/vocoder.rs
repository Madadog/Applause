//! **What the vocoder makes of a voice and a synth**: that what comes out has
//! the voice's shape on the synth's notes, either way round and at every rate;
//! that a band that is off is off; and what it does when one of the two is not
//! there.

use applause_dsp_shared as _;

mod singing;

use std::f64::consts::TAU;

use applause_dsp::tune::vocoder::{make, params::param as p};
use applause_plugin::{NoteEvent, Plugin};
use singing::*;

const RATE: f64 = 48_000.0;

type Sets<'a> = &'a [(u32, f32)];
const CRISP: Sets = &[(p::KIND, 1.0), (p::BANDS, 7.0), (p::WHITE, 100.0)];
const SPEAKS: (u32, f32) = (p::LAYOUT, 1.0);
const ALONE: (u32, f32) = (p::LAYOUT, 2.0);

fn vocoder(rate: f64, sets: &[Sets]) -> Box<dyn Plugin> {
    let mut v = make();
    v.prepare(rate as f32, 512);
    for (id, to) in sets.iter().copied().flatten() {
        v.set_param(*id, *to);
    }
    v
}

fn run(
    v: &mut dyn Plugin,
    x: &[f32],
    key: Option<&[f32]>,
    block: usize,
    notes: &[(usize, NoteEvent)],
) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    let mut at = 0;
    for (l, r) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        let n = l.len();
        let here = notes.iter().filter(|n| (at..at + l.len()).contains(&n.0));
        let here: Vec<NoteEvent> = here.map(|n| n.1.on_frame((n.0 - at) as u32)).collect();
        if let Some(key) = key {
            v.set_sidechain(&key[at..at + n]);
        }
        v.process(l, r, &here);
        at += n;
    }
    [l, r]
}

/// A line with everything in it: vowels on the move, a hiss, a gap.
fn voice(rate: f64) -> Vec<f32> {
    let note = |t: f64| 52.0 + 2.0 * t;
    let parts = [
        Part::Vowel(AH, EE, 0.5, &note),
        Part::Hiss(6_000.0, 2_500.0, 0.12, 0.5),
        Part::Vowel(OH, EH, 0.4, &note),
        Part::Rest(0.1),
        Part::Vowel(EE, OO, 0.4, &note),
    ];
    sing(rate, 0.01, &parts).wave
}

/// Saws on a chord, as a synth might be: −18 dB of it.
fn synth(rate: f64, n: usize) -> Vec<f32> {
    let notes = [45.0, 52.0, 57.05, 61.0];
    let mut x: Vec<f32> = (0..n)
        .map(|k| {
            let saw = |note: &f64| {
                let f = hz(*note);
                let many = (0.45 * rate / f) as usize;
                let turn = TAU * (f * k as f64 / rate).fract();
                // Enough of them for a tone with a top.
                (1..=many.min(120))
                    .map(|h| (h as f64 * turn).sin() / h as f64)
                    .sum::<f64>()
            };
            notes.iter().map(saw).sum::<f64>() as f32
        })
        .collect();
    let by = 10f64.powf((-18.0 - level(&x)) / 20.0) as f32;
    x.iter_mut().for_each(|x| *x *= by);
    x
}

fn level(x: &[f32]) -> f64 {
    let sum: f64 = x.iter().map(|x| f64::from(*x).powi(2)).sum();
    10.0 * (sum / x.len() as f64 + 1e-30).log10()
}

/// The loudness of `x` in a band about `at` Hz, so wide as a part of that, every
/// ten milliseconds, in dB.
fn band(rate: f64, x: &[f32], at: f64, wide: f64) -> Vec<f64> {
    let w = TAU * at / rate;
    let r = (-0.5 * w * wide).exp();
    let (mut a, mut b) = ([0.0f64; 2], [0.0f64; 2]);
    let hop = (0.01 * rate) as usize;
    let mut out = Vec::new();
    for piece in x.chunks_exact(hop) {
        let mut sum = 0.0;
        for x in piece {
            let mut y = f64::from(*x);
            for s in [&mut a, &mut b] {
                let z = y + 2.0 * r * w.cos() * s[0] - r * r * s[1];
                (s[1], s[0]) = (s[0], z);
                y = z * (1.0 - r);
            }
            sum += y * y;
        }
        out.push(10.0 * (sum / hop as f64 + 1e-7).log10());
    }
    out
}

const PLACES: [f64; 10] = [
    200.0, 320.0, 480.0, 700.0, 1_000.0, 1_450.0, 2_100.0, 3_000.0, 4_200.0, 6_000.0,
];

/// How far the shape of `b` is from that of `a`, in dB, wherever there is
/// anything of `a`: on average over all of its bands and moments.
fn apart(rate: f64, a: &[f32], b: &[f32]) -> f64 {
    let off: Vec<f64> = PLACES
        .iter()
        .flat_map(|hz| {
            let (a, b) = (band(rate, a, *hz, 0.5), band(rate, b, *hz, 0.5));
            let pairs: Vec<(f64, f64)> = a.into_iter().zip(b).collect();
            pairs.into_iter().filter(|p| p.0 > -58.0).map(|p| p.1 - p.0)
        })
        .collect();
    let mean = off.iter().sum::<f64>() / off.len() as f64;
    off.iter().map(|x| (x - mean).abs()).sum::<f64>() / off.len() as f64
}

#[test]
fn what_comes_out_has_the_shape_of_the_voice() {
    for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
        let says = voice(rate);
        let plays = synth(rate, says.len());
        let none = apart(rate, &says, &plays);
        println!("{rate}: the synth by itself is {none:.1} dB off the voice's shape");
        assert!(none > 3.5);
        for (name, sets, most) in [
            ("analogue, 8", &[(p::BANDS, 0.0)][..], 3.6),
            ("analogue, 16", &[(p::BANDS, 3.0)], 3.6),
            ("analogue, 40", &[(p::BANDS, 7.0)], 3.6),
            (
                "crisp, 16",
                &[(p::BANDS, 3.0), (p::KIND, 1.0), (p::WHITE, 100.0)],
                3.0,
            ),
            ("crisp, 40", CRISP, 3.0),
        ] {
            let sets = [sets, &[(p::EVEN, 0.0)]];
            let [y, _] = run(&mut *vocoder(rate, &sets), &plays, Some(&says), 256, &[]);
            let off = apart(rate, &says, &y);
            println!("    {name:13} {off:.1} dB");
            assert!(off < most, "{name} at {rate}: {off}");
        }
    }
}

#[test]
fn it_is_the_same_whichever_of_the_two_it_is_on() {
    let says = voice(RATE);
    let plays = synth(RATE, says.len());
    let a = run(&mut *vocoder(RATE, &[CRISP]), &plays, Some(&says), 256, &[]);
    let b = run(
        &mut *vocoder(RATE, &[CRISP, &[SPEAKS]]),
        &says,
        Some(&plays),
        256,
        &[],
    );
    // But for the first moment, when it is let in over what is on the track.
    let from = 2_000;
    let off: Vec<f32> = a[0][from..]
        .iter()
        .zip(&b[0][from..])
        .map(|(a, b)| a - b)
        .collect();
    assert!(level(&off) < level(&a[0]) - 60.0, "{}", level(&off));
}

#[test]
fn without_a_voice_there_is_nothing_and_without_a_side_chain_the_track_goes_by() {
    let says = voice(RATE);
    let plays = synth(RATE, says.len());
    let nothing = vec![0.0; says.len()];
    for sets in [&[(p::KIND, 0.0)][..], CRISP] {
        let [y, _] = run(
            &mut *vocoder(RATE, &[sets]),
            &plays,
            Some(&nothing),
            256,
            &[],
        );
        assert!(
            level(&y[4_800..]) < -140.0,
            "no voice: {}",
            level(&y[4_800..])
        );
        let [y, _] = run(
            &mut *vocoder(RATE, &[sets]),
            &nothing,
            Some(&says),
            256,
            &[],
        );
        assert!(level(&y) < -22.0, "no synth, only its hiss: {}", level(&y));
        let [y, _] = run(&mut *vocoder(RATE, &[sets]), &plays, None, 256, &[]);
        assert_eq!(y, plays, "no side-chain");
        let [y, _] = run(
            &mut *vocoder(RATE, &[sets, &[ALONE]]),
            &nothing,
            None,
            256,
            &[],
        );
        assert!(
            y.iter().all(|x| *x == 0.0),
            "the synth in here waits for a voice"
        );
    }
    // And when a voice has been and gone nothing is left of it.
    let mut line = says.clone();
    line.resize(says.len() + 96_000, 0.0);
    let [y, _] = run(&mut *vocoder(RATE, &[&[ALONE]]), &line, None, 256, &[]);
    assert!(y[says.len() + 72_000..].iter().all(|x| *x == 0.0));
}

#[test]
fn a_band_that_is_off_is_off_and_one_turned_up_is_up() {
    let says = voice(RATE);
    let plays = synth(RATE, says.len());
    let with = |sets: Sets| {
        let [y, _] = run(
            &mut *vocoder(RATE, &[CRISP, sets]),
            &plays,
            Some(&says),
            256,
            &[],
        );
        PLACES.map(|hz| {
            let all = band(RATE, &y, hz, 0.06);
            all.iter().sum::<f64>() / all.len() as f64
        })
    };
    let flat = with(&[]);
    // Of forty points the ones about 1 kHz.
    let about = |to: f32| -> Vec<(u32, f32)> { (9..=14).map(|k| (p::GAIN + k, to)).collect() };
    let (off, up) = (with(&about(-36.0)), with(&about(9.0)));
    let by = |a: &[f64; 10], k: usize| a[k] - flat[k];
    println!(
        "off: {:.1} dB at 1 kHz, {:.1} at 320 Hz; up: {:.1}",
        by(&off, 4),
        by(&off, 1),
        by(&up, 4)
    );
    assert!(by(&off, 4) < -12.0 && by(&up, 4) > 6.0);
    for k in [0, 1, 7, 8] {
        assert!(by(&off, k).abs() < 1.0 && by(&up, k).abs() < 1.0, "{k}");
    }
}

#[test]
fn the_more_bands_the_nearer_a_vowel() {
    let note = |_: f64| 40.0;
    let mut were = Vec::new();
    for mouth in [AH, EE, OO] {
        let says = sing(RATE, 0.0, &[Part::Vowel(mouth, mouth, 1.5, &note)]).wave;
        let shape = |x: &[f32]| {
            let at = |hz: f64| {
                let all = band(RATE, x, hz, 0.2);
                all[30..140]
                    .iter()
                    .map(|db| 10f64.powf(db / 10.0))
                    .sum::<f64>()
                    .log10()
                    * 10.0
            };
            (0..60)
                .map(|k| 250.0 * 2f64.powf(f64::from(k) / 16.0))
                .map(at)
                .collect::<Vec<f64>>()
        };
        let own = shape(&says);
        let off = [0.0, 3.0, 7.0].map(|bands| {
            let sets = [
                CRISP,
                &[ALONE, (p::WAVE, 3.0), (p::EVEN, 0.0), (p::BANDS, bands)],
            ];
            let [y, _] = run(&mut *vocoder(RATE, &sets), &says, None, 256, &[]);
            let off = shape(&y).into_iter().zip(&own).map(|(a, b)| a - b);
            let mean = off.clone().sum::<f64>() / 60.0;
            off.map(|x| (x - mean).abs()).sum::<f64>() / 60.0
        });
        were.push(off);
    }
    let mean = |k: usize| were.iter().map(|w| w[k]).sum::<f64>() / were.len() as f64;
    let (few, some, many) = (mean(0), mean(1), mean(2));
    println!("off the vowel's own shape: 8 bands {few:.1} dB, 16 {some:.1}, 40 {many:.1}");
    assert!(many < some && some < few && many < 2.0);
}

#[test]
fn a_throat_can_be_moved_and_a_vowel_held() {
    // One vowel, and what is spoken through is noise: its shape is the voice's.
    let note = |_: f64| 40.0;
    let says = sing(RATE, 0.0, &[Part::Vowel(AH, AH, 1.0, &note)]).wave;
    let shape = |sets: Sets| {
        let sets = [CRISP, &[ALONE, (p::WAVE, 3.0)], sets];
        let [y, _] = run(&mut *vocoder(RATE, &sets), &says, None, 256, &[]);
        let at = |hz: f64| {
            let all = band(RATE, &y, hz, 0.24);
            all[30..90].iter().sum::<f64>() / 60.0
        };
        (0..60)
            .map(|k| 300.0 * 2f64.powf(f64::from(k) / 15.0))
            .map(at)
            .collect::<Vec<f64>>()
    };
    let (own, up) = (shape(&[]), shape(&[(p::FORMANT, 7.0)]));
    // Fifteen to an octave: where the one is most like the other moved along.
    let apart = |by: usize| {
        let off = (0..60 - by).map(|k| up[k + by] - own[k]);
        let mean = off.clone().sum::<f64>() / (60 - by) as f64;
        off.map(|x| (x - mean).powi(2)).sum::<f64>() / (60 - by) as f64
    };
    let best = (0..20)
        .min_by(|a, b| apart(*a).total_cmp(&apart(*b)))
        .unwrap();
    let went = best as f64 * 12.0 / 15.0;
    println!("the throat moved by {went:.1} semitones of 7");
    assert!((went - 7.0).abs() < 1.2);

    // Held, it goes on when the voice has stopped.
    let mut line = says.clone();
    line.resize(says.len() + 48_000, 0.0);
    let mut v = vocoder(RATE, &[&[ALONE]]);
    let [a, _] = run(&mut *v, &line[..24_000], None, 256, &[]);
    v.turn(p::FREEZE, 1.0);
    let [b, _] = run(&mut *v, &line[24_000..], None, 256, &[]);
    let (then, now) = (level(&a[12_000..]), level(&b[b.len() - 12_000..]));
    assert!((then - now).abs() < 1.5, "{then} {now}");
    v.turn(p::FREEZE, 0.0);
    let [c, _] = run(&mut *v, &vec![0.0; 48_000], None, 256, &[]);
    assert!(level(&c[24_000..]) < -90.0);
}

#[test]
fn consonants_hiss_though_what_they_are_said_through_cannot() {
    let hiss = sing(
        RATE,
        0.0,
        &[Part::Rest(0.1), Part::Hiss(6_500.0, 2_000.0, 0.4, 0.4)],
    )
    .wave;
    // A synth with no top at all.
    let dull: Vec<f32> = (0..hiss.len())
        .map(|k| 0.18 * (TAU * 220.0 / RATE * k as f64).sin() as f32)
        .collect();
    let loud = |sets: Sets| {
        let [y, _] = run(&mut *vocoder(RATE, &[sets]), &dull, Some(&hiss), 256, &[]);
        let all = band(RATE, &y, 6_000.0, 0.24);
        all[20..45].iter().sum::<f64>() / 25.0
    };
    let none = loud(&[(p::HISS, 0.0)]);
    let (noise, own) = (
        loud(&[(p::HISS, 100.0)]),
        loud(&[(p::HISS, 0.0), (p::OWN, 100.0)]),
    );
    println!(
        "at 6 kHz: {none:.0} dB without, {noise:.0} with noise, {own:.0} with the voice's own"
    );
    assert!(noise > none + 15.0 && own > none + 15.0);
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
    let says = voice(RATE);
    let plays = synth(RATE, says.len());
    let notes = [
        on(3_000, 50),
        on(3_001, 57),
        end(20_000, 50),
        on(20_000, 53),
        end(50_000, 57),
    ];
    for sets in [
        &[][..],
        CRISP,
        &[SPEAKS, (p::SPREAD, 60.0)],
        &[ALONE, (p::MIX, 0.7), (p::WAIT, 11.0)],
    ] {
        let go = |block| {
            run(
                &mut *vocoder(RATE, &[sets]),
                &plays,
                Some(&says),
                block,
                &notes,
            )
        };
        let whole = go(512);
        for block in [1, 37, 256] {
            assert!(whole == go(block), "{sets:?} in blocks of {block}");
        }
    }
}

#[test]
fn the_synth_in_here_plays_what_is_held_and_the_wait_is_as_long_as_it_says() {
    let note = |_: f64| 40.0;
    let says = sing(RATE, 0.0, &[Part::Vowel(AH, AH, 1.2, &note)]).wave;
    let notes = [on(0, 57), on(0, 64)];
    let sets: [Sets; 2] = [CRISP, &[ALONE, (p::UNISON, 1.0), (p::EVEN, 0.0)]];
    let tone = |x: &[f32], note: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        let x = &x[14_400..14_400 + 32_768];
        for (k, x) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * k as f64 / 32_768.0).cos();
            let (s, c) = (TAU * hz(note) / RATE * k as f64).sin_cos();
            re += w * f64::from(*x) * c;
            im += w * f64::from(*x) * s;
        }
        10.0 * (re * re + im * im).log10()
    };
    let [y, _] = run(&mut *vocoder(RATE, &sets), &says, None, 256, &notes);
    for note in [57.0, 64.0] {
        assert!(
            tone(&y, note) > tone(&y, note + 0.6) + 25.0,
            "{note} is played"
        );
    }
    // With nobody playing, the chord that is set: A and E and A.
    let [y, _] = run(&mut *vocoder(RATE, &sets), &says, None, 256, &[]);
    assert!(tone(&y, 45.0) > tone(&y, 45.6) + 25.0);
    assert!(tone(&y, 64.6) < tone(&y, 45.0) - 20.0);

    let mut v = vocoder(RATE, &[&[(p::WAIT, 29.0), (p::MIX, 0.0)]]);
    let late = v.latency() as usize;
    assert_eq!(late, 1_392);
    let plays = synth(RATE, says.len());
    let [y, _] = run(&mut *v, &plays, Some(&says), 256, &[]);
    assert_eq!(y[late..], plays[..plays.len() - late]);
    assert_eq!(vocoder(RATE, &[&[]]).latency(), 0);
}

#[test]
fn every_knob_can_be_turned_while_it_speaks_without_a_click() {
    let says = voice(RATE);
    let plays = synth(RATE, says.len());
    // What is loudest above the voice's own top, where only a click would be.
    let most = |x: &[f32]| {
        let (mut a, mut b, mut c) = (0.0f32, 0.0f32, 0.0f32);
        let third = x.iter().map(|x| {
            let y = x - 3.0 * a + 3.0 * b - c;
            (c, b, a) = (b, a, *x);
            y.abs()
        });
        third.fold(0.0f32, f32::max)
    };
    let quiet: &[(u32, f32)] = &[(p::HISS, 0.0), (p::HIGH, 5_000.0)];
    let still = run(
        &mut *vocoder(RATE, &[CRISP, quiet]),
        &plays,
        Some(&says),
        64,
        &[],
    );
    let floor = most(&still[0]);
    for (id, a, b) in [
        (p::GAIN + 12, 6.0, -36.0),
        (p::FORMANT, 0.0, 12.0),
        (p::TILT, -4.0, 3.6),
        (p::WIDE, 80.0, 200.0),
        (p::LOW, 90.0, 300.0),
        (p::MIX, 1.0, 0.0),
        (p::OUTPUT, 0.0, -20.0),
        (p::SPREAD, 0.0, 100.0),
    ] {
        let mut v = vocoder(RATE, &[CRISP, quiet]);
        let mut y = Vec::new();
        for (k, (x, key)) in plays.chunks(64).zip(says.chunks(64)).enumerate() {
            v.turn(id, if k / 40 % 2 == 0 { a } else { b });
            let (mut l, mut r) = (x.to_vec(), x.to_vec());
            v.set_sidechain(key);
            v.process(&mut l, &mut r, &[]);
            y.extend(l);
        }
        let edge = most(&y);
        assert!(
            edge < 2.5 * floor.max(most(&plays)),
            "{id}: {edge} against {floor}"
        );
    }
}

/// The bands work in eights, and some of the last eight are none: turned down
/// to fewer, those had a step left over, and got louder for ever.
#[test]
fn fewer_bands_while_it_speaks_are_no_louder_than_they_should_be() {
    let one = voice(RATE);
    let says: Vec<f32> = one.iter().copied().cycle().take(4 * 48_000).collect();
    let plays = synth(RATE, says.len());
    let twenty: Sets = &[(p::KIND, 1.0), (p::BANDS, 4.0)];
    let forty: Sets = &[(p::KIND, 1.0), (p::BANDS, 7.0)];
    let [to_be, _] = run(&mut *vocoder(RATE, &[twenty]), &plays, Some(&says), 64, &[]);
    let to_be = level(&to_be[3 * 48_000..]);
    // In the middle of the first vowel, wherever the gains were going.
    for at in [7_680, 9_600, 12_160, 14_080] {
        let mut v = vocoder(RATE, &[forty]);
        let mut y = Vec::new();
        for (k, (x, key)) in plays.chunks(64).zip(says.chunks(64)).enumerate() {
            if k * 64 == at {
                v.turn(p::BANDS, 4.0);
            }
            let (mut l, mut r) = (x.to_vec(), x.to_vec());
            v.set_sidechain(key);
            v.process(&mut l, &mut r, &[]);
            y.extend(l);
        }
        let is = level(&y[3 * 48_000..]);
        assert!(is < to_be + 3.0, "turned at {at}: {is:.1} dB and not {to_be:.1}");
    }
}
