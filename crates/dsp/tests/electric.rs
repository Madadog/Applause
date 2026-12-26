//! **The electric piano, measured**: in tune, brighter for a harder blow,
//! barking for a nearer pickup, over when it should be, and the same however it
//! is asked for.
//!
//! What is measured is printed: `--nocapture` shows the tables.

use applause_dsp_shared as _;

mod played;

use applause_dsp::fft::Fft;
use applause_dsp::keys::electric::make::stretched;
use applause_dsp::keys::electric::params::param as p;
use applause_dsp::keys::electric::{presets, ElectricPiano};
use played::*;

const KINDS: [&str; 3] = ["tine", "reed", "string"];

/// Nothing but what swings and its pickup, as built and not as worn.
fn bare(kind: usize) -> Vec<(u32, f32)> {
    vec![
        (p::KIND, kind as f32),
        (p::AGE, 0.0),
        (p::STRETCH, 0.0),
        (p::KNOCK, 0.0),
        (p::DAMPER, 0.0),
        (p::DRIVE, 0.0),
        (p::BAR, 0.0),
    ]
}

fn with(kind: usize, more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let mut sets = bare(kind);
    sets.extend_from_slice(more);
    sets
}

/// One key struck and held.
fn note(sets: &[(u32, f32)], key: u8, velocity: f32, seconds: f32) -> Vec<f32> {
    let mut piano = ElectricPiano::new();
    let what = [(0.0, On(key, velocity))];
    let [l, _] = play(&mut piano, sets, &what, seconds, How::default());
    l
}

#[test]
fn every_key_is_in_tune() {
    println!("key      equal to so many cents: tine, reed, string; and all the way stretched");
    for key in (21..=108).step_by(3) {
        let mut row = format!("{key:3} {:7.1} Hz", key_hz(key));
        for (kind, name) in KINDS.into_iter().enumerate() {
            // Softly, for a string: the pickup makes tones between its partials,
            // which are not quite whole times the note, and under the lowest.
            let x = note(&bare(kind), key, [0.5, 0.5, 0.05][kind], 0.6);
            let hz = pitch(cut(&x, 0.1, 0.5, RATE), key_hz(key), RATE);
            let off = cents(hz, key_hz(key));
            row += &format!("{off:+7.2}");
            assert!(off.abs() < 0.5, "{key}, {}: {off:+.2}", name);
        }
        let x = note(&with(0, &[(p::STRETCH, 100.0)]), key, 0.5, 0.6);
        let due = f64::from(stretched(f32::from(key)));
        let near = key_hz(key) * (due / 1200.0).exp2();
        let off = cents(pitch(cut(&x, 0.1, 0.5, RATE), near, RATE), key_hz(key));
        println!("{row}   {off:+7.2}");
        assert!((off - due).abs() < 0.5);
    }
}

#[test]
fn it_is_in_tune_at_every_rate() {
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for (kind, name) in KINDS.into_iter().enumerate() {
            let mut piano = ElectricPiano::new();
            let how = How {
                rate,
                ..How::default()
            };
            let [l, _] = play(&mut piano, &bare(kind), &[(0.0, On(69, 0.6))], 0.6, how);
            let x = cut(&l, 0.1, 0.5, rate);
            let off = cents(pitch(x, 440.0, rate), 440.0);
            assert!(off.abs() < 0.3, "{} at {rate}: {off:+.2}", name);
        }
    }
}

/// Seconds to be down by 60 dB, from how much it loses in between.
fn dies(x: &[f32], from: f32, to: f32) -> f64 {
    let long = 0.1;
    let a = db(rms(cut(x, from, from + long, RATE)));
    let b = db(rms(cut(x, to, to + long, RATE)));
    60.0 * f64::from(to - from) / (a - b)
}

#[test]
fn it_rings_for_as_long_as_it_says_and_longer_low_down() {
    println!("key   seconds to be down by 60 dB: tine, reed, string");
    let mut was = [f64::MAX; 3];
    for key in [36, 48, 60, 72, 84] {
        let mut row = format!("{key:3} ");
        for (kind, name) in KINDS.into_iter().enumerate() {
            let x = note(&bare(kind), key, 0.4, 2.0);
            let long = dies(&x, 0.3, 1.2);
            row += &format!("{long:7.2}");
            assert!(long < was[kind], "{} {key}", name);
            was[kind] = long;
        }
        println!("{row}");
    }
    // Twice the time is twice the time.
    for (kind, name) in KINDS.into_iter().enumerate() {
        let one = dies(&note(&bare(kind), 60, 0.4, 2.0), 0.3, 1.2);
        let two = dies(
            &note(&with(kind, &[(p::DECAY, 2.0)]), 60, 0.4, 2.0),
            0.3,
            1.2,
        );
        assert!((two / one - 2.0).abs() < 0.25, "{}: {one} {two}", name);
    }
}

#[test]
fn a_harder_blow_is_louder_and_brighter() {
    println!("middle C, velocity: level in dB, middle of the spectrum in Hz");
    for (kind, name) in KINDS.into_iter().enumerate() {
        let mut was = (f64::MIN, 0.0);
        let mut row = format!("{:7}", name);
        for velocity in [0.15, 0.4, 0.7, 1.0] {
            let x = note(&bare(kind), 60, velocity, 0.4);
            let is = (db(rms(&x)), middle(cut(&x, 0.0, 0.2, RATE), RATE));
            row += &format!("  {:6.1} {:5.0}", is.0, is.1);
            assert!(is.0 > was.0 && is.1 > was.1, "{} {velocity}", name);
            was = is;
        }
        println!("{row}");
    }
}

#[test]
fn a_harder_hammer_is_brighter() {
    for (kind, name) in KINDS.into_iter().enumerate() {
        let bright = |hard: f32| {
            let x = note(&with(kind, &[(p::HARDNESS, hard)]), 60, 0.6, 0.2);
            middle(&x, RATE)
        };
        let (soft, hard) = (bright(0.0), bright(100.0));
        println!("{}: {soft:.0} Hz with felt, {hard:.0} Hz with wood", name);
        assert!(hard > 1.15 * soft);
    }
}

/// Its first eight harmonics against the loudest of them, in dB.
fn harmonics(x: &[f32], hz: f64) -> [f64; 8] {
    let all: [f64; 8] = std::array::from_fn(|k| part(x, (k + 1) as f64 * hz, RATE).0);
    let most = all.iter().fold(0.0f64, |m, x| m.max(*x));
    all.map(|x| db(x / most))
}

#[test]
fn it_barks_the_more_the_nearer_the_pickup_is() {
    println!("middle C at 0.8, harmonics 1 to 8 in dB, bell and bar off");
    for (kind, name) in KINDS.into_iter().enumerate().take(2) {
        let mut was = f64::MAX;
        for mm in [0.4, 0.8, 1.3, 2.5, 4.0] {
            let sets = with(kind, &[(p::DISTANCE, mm), (p::BELL, 0.0)]);
            let x = note(&sets, 60, 0.8, 0.5);
            let h = harmonics(cut(&x, 0.1, 0.4, RATE), key_hz(60));
            let row: String = h.iter().map(|h| format!("{h:6.0}")).collect();
            println!("{:5} from {mm} mm {row}", name);
            // All of the third and over.
            let bark: f64 = h[2..].iter().map(|h| 10f64.powf(0.1 * h)).sum();
            assert!(bark < was, "{} at {mm}", name);
            was = bark;
        }
        // Straight before the pole, the note is not there and its octave is.
        let sets = with(kind, &[(p::POSITION, 0.0), (p::BELL, 0.0)]);
        let x = note(&sets, 60, 0.6, 0.5);
        let h = harmonics(cut(&x, 0.1, 0.4, RATE), key_hz(60));
        assert!(h[0] < -60.0 && h[1] == 0.0, "{}: {h:?}", name);
    }
}

/// The loudest thing in `x` that is no harmonic of `hz`, against the loudest
/// there is, in dB, from 40 Hz to 20 kHz.
fn stranger(x: &[f32], hz: f64, rate: f32) -> f64 {
    let n = 1 << x.len().ilog2();
    let window = |k: usize| {
        let t = std::f64::consts::TAU * k as f64 / n as f64;
        (0.42 - 0.5 * t.cos() + 0.08 * (2.0 * t).cos()).powi(2) as f32
    };
    let mut re: Vec<f32> = (0..n).map(|k| x[k] * window(k)).collect();
    let mut im = vec![0.0; n];
    Fft::new(n).forward(&mut re, &mut im);
    let (mut ours, mut strange) = (0.0f32, 0.0f32);
    for k in 0..n / 2 {
        let f = k as f64 * f64::from(rate) / n as f64;
        if !(40.0..20_000.0).contains(&f) {
            continue;
        }
        let level = re[k].hypot(im[k]);
        let off = (f - (f / hz).round() * hz).abs();
        let which = if off < 12.0 { &mut ours } else { &mut strange };
        *which = which.max(level);
    }
    db(f64::from(strange / ours))
}

#[test]
fn nothing_is_folded_back() {
    println!("struck as hard as can be, the pickup as near as can be: the loudest");
    println!("thing that is no harmonic, in dB");
    let mut worst = f64::MIN;
    for rate in [44_100.0f32, 48_000.0, 96_000.0] {
        for (kind, name) in KINDS.into_iter().enumerate().take(2) {
            let mut row = format!("{rate} {:5}", name);
            for key in [48, 60, 72, 84, 96, 108] {
                let more = [(p::DISTANCE, 0.4), (p::BELL, 0.0), (p::DECAY, 4.0)];
                let mut piano = ElectricPiano::new();
                let what = [(0.0, On(key, 1.0))];
                let how = How {
                    rate,
                    ..How::default()
                };
                let [l, _] = play(&mut piano, &with(kind, &more), &what, 1.6, how);
                let is = stranger(cut(&l, 0.3, 1.5, rate), key_hz(key), rate);
                row += &format!("{is:7.0}");
                worst = worst.max(is);
            }
            println!("{row}");
        }
    }
    assert!(worst < -88.0, "{worst:.0} dB");
}

#[test]
fn a_key_struck_again_adds_to_what_it_is_doing() {
    for (kind, name) in KINDS.into_iter().enumerate() {
        let once = note(&bare(kind), 60, 0.6, 1.0);
        let strike = |when: f32| {
            let mut piano = ElectricPiano::new();
            let what = [
                (0.0, Cc(64, 127)),
                (0.0, On(60, 0.6)),
                (0.3, Off(60)),
                (when, On(60, 0.6)),
            ];
            let [l, _] = play(&mut piano, &bare(kind), &what, 1.0, How::default());
            l
        };
        // Up to the second blow nothing is different, pedal or not.
        let again = strike(0.5);
        let n = (0.5 * RATE) as usize - 40;
        assert_eq!(once[..n], again[..n], "{}", name);
        // No sharper a corner there than any first blow makes, twice over.
        let first = corner(cut(&once, 0.0, 0.1, RATE));
        let second = corner(cut(&again, 0.49, 0.6, RATE));
        println!("{}: corners {first:.4} and {second:.4}", name);
        assert!(second < 2.0 * first);
        // Where in its swing it is struck is heard: half a turn on is not the
        // same.
        let half = strike(0.5 + 0.5 / key_hz(60) as f32);
        let level = |x: &[f32]| db(rms(cut(x, 0.6, 0.8, RATE)));
        let (a, b) = (level(&again), level(&half));
        println!("{}: {a:.1} dB, and half a turn later {b:.1}", name);
        assert!((a - b).abs() > 0.3);
        assert!(a.max(b) > level(&once) + 1.0);
    }
}

#[test]
fn the_damper_stops_it_and_the_pedal_holds_it() {
    for (kind, name) in KINDS.into_iter().enumerate() {
        let held = |pedal: u8| {
            let mut piano = ElectricPiano::new();
            let what = [
                (0.0, Cc(64, pedal)),
                (0.0, On(60, 0.7)),
                (0.3, Off(60)),
                (1.0, Cc(64, 0)),
            ];
            let [l, _] = play(&mut piano, &bare(kind), &what, 2.5, How::default());
            let after = db(rms(cut(&l, 0.55, 0.65, RATE)) / rms(cut(&l, 0.2, 0.3, RATE)));
            (after, peak(cut(&l, 2.2, 2.5, RATE)))
        };
        let (off, on) = (held(0), held(127));
        println!(
            "{}: {:.0} dB without the pedal, {:.0} with it",
            name, off.0, on.0
        );
        assert!(off.0 < -50.0 && on.0 > -14.0);
        assert_eq!((off.1, on.1), (0.0, 0.0), "and then nothing at all");
    }
}

/// Everything at once: chords, pedal, bends, and knobs turned.
fn busy() -> Vec<(f32, Do)> {
    let mut what = vec![
        (0.0, Cc(64, 127)),
        (0.31, Cc(64, 0)),
        (0.2, Bend(3000)),
        (0.37, Bend(0)),
    ];
    for (k, key) in [36, 48, 55, 60, 64, 67, 79, 91].into_iter().enumerate() {
        what.push((0.003 + 0.017 * k as f32, On(key, 0.3 + 0.08 * k as f32)));
        what.push((0.25 + 0.013 * k as f32, Off(key)));
    }
    what
}

#[test]
fn the_size_of_the_blocks_does_not_change_a_bit_of_it() {
    for (kind, name) in KINDS.into_iter().enumerate() {
        let sets = [
            (p::KIND, kind as f32),
            (p::TREMOLO, 1.0),
            (p::AGE, 80.0),
            (p::DRIVE, 50.0),
        ];
        let run = |blocks: &'static [usize]| {
            let mut piano = ElectricPiano::new();
            let how = How {
                blocks,
                ..How::default()
            };
            play(&mut piano, &sets, &busy(), 0.7, how)
        };
        let whole = run(&[512]);
        assert!(peak(&whole[0]) > 0.05);
        for blocks in [&[1][..], &[7, 64, 3], &[256], &[13]] {
            assert_eq!(whole, run(blocks), "{} {blocks:?}", name);
        }
    }
}

#[test]
fn an_amplifier_and_effects_do_not_mind_it_much() {
    for effect in 1..6 {
        let sets = [
            (p::EFFECT, effect as f32),
            (p::AMP, 2.0),
            (p::CABINET, 3.0),
            (p::GAIN, 50.0),
        ];
        let run = |blocks: &'static [usize]| {
            let mut piano = ElectricPiano::new();
            let how = How {
                blocks,
                ..How::default()
            };
            play(&mut piano, &sets, &busy(), 0.5, how)
        };
        let (a, b) = (run(&[512]), run(&[37]));
        let off = a[0]
            .iter()
            .zip(&b[0])
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        println!("effect {effect}: {off:.2e} apart");
        assert!(off < 1e-3, "{effect}: {off}");
    }
}

#[test]
fn eight_at_a_time_is_four_at_a_time_to_the_bit() {
    for kind in 0..3 {
        let run = |plain: bool| {
            let mut piano = ElectricPiano::new();
            if plain {
                piano.plainly();
            }
            play(
                &mut piano,
                &[(p::KIND, kind as f32)],
                &busy(),
                0.5,
                How::default(),
            )
        };
        assert_eq!(run(false), run(true));
    }
}

#[test]
fn it_is_the_same_wherever_the_song_is_started() {
    // After a rest nothing is left of what was before.
    let sets = [(p::TREMOLO, 1.0), (p::KNOCK, 80.0)];
    let mut piano = ElectricPiano::new();
    let what = [(0.0, On(50, 0.9)), (0.1, Off(50)), (2.5, On(60, 0.7))];
    let [late, _] = play(&mut piano, &sets, &what, 3.0, How::default());
    let mut piano = ElectricPiano::new();
    let [first, _] = play(
        &mut piano,
        &sets,
        &[(0.0, On(60, 0.7))],
        0.5,
        How::default(),
    );
    let from = (2.5 * RATE) as usize;
    assert_eq!(late[from..from + 20_000], first[..20_000]);
}

#[test]
fn the_tremolo_goes_from_side_to_side_or_up_and_down() {
    let run = |kind: f32| {
        let mut piano = ElectricPiano::new();
        let sets = with(0, &[(p::TREMOLO, kind), (p::RATE, 5.0), (p::DEPTH, 100.0)]);
        play(
            &mut piano,
            &sets,
            &[(0.0, On(60, 0.6))],
            1.4,
            How::default(),
        )
    };
    let still = run(0.0);
    let steps = |x: &[f32]| -> Vec<f64> {
        let x = cut(x, 0.4, 1.2, RATE);
        x.as_chunks::<960>().0.iter().map(|x| rms(x)).collect()
    };
    let swing = |x: &[f64]| {
        let (least, most) = x
            .iter()
            .fold((1e9f64, 0.0f64), |(a, b), x| (a.min(*x), b.max(*x)));
        db(most / least)
    };
    let [l, r] = run(1.0);
    let (l, r, dry) = (steps(&l), steps(&r), steps(&still[0]));
    // One side goes as the other comes, and both together are as loud as ever.
    let both: Vec<f64> = l.iter().zip(&r).map(|(l, r)| l.hypot(*r)).collect();
    let even: Vec<f64> = both.iter().zip(&dry).map(|(b, d)| b / d).collect();
    println!(
        "from side to side: {:.0} dB a side, {:.2} dB both",
        swing(&l),
        swing(&even)
    );
    assert!(swing(&l) > 15.0 && swing(&r) > 15.0 && swing(&even) < 0.6);
    let [l, r] = run(2.0);
    assert_eq!(l, r);
    assert!(swing(&steps(&l)) > 15.0);
}

#[test]
fn moving_the_pickup_under_a_note_does_not_click() {
    for (kind, name) in KINDS.into_iter().enumerate() {
        let run = |moves: bool| {
            let mut piano = ElectricPiano::new();
            let mut what = vec![(0.0, On(48, 0.6))];
            if moves {
                what.extend([
                    (0.4, Set(p::DISTANCE, 0.5)),
                    (0.5, Set(p::POSITION, 90.0)),
                    (0.6, Set(p::DISTANCE, 3.0)),
                    (0.7, Set(p::DRIVE, 60.0)),
                    (0.75, Set(p::BASS, 9.0)),
                ]);
            }
            let sets = with(kind, &[(p::BELL, 0.0)]);
            let [l, _] = play(&mut piano, &sets, &what, 0.9, How::default());
            corner(cut(&l, 0.35, 0.9, RATE))
        };
        let (still, moved) = (run(false), run(true));
        println!("{}: corners {still:.4} left alone, {moved:.4} moved", name);
        assert!(moved < 0.05, "{moved}");
    }
}

#[test]
fn age_is_a_little_of_everything_and_the_same_every_time() {
    let spread = |age: f32| -> Vec<f64> {
        (55..67)
            .map(|key| {
                let x = note(&with(0, &[(p::AGE, age)]), key, 0.5, 0.6);
                cents(
                    pitch(cut(&x, 0.1, 0.5, RATE), key_hz(key), RATE),
                    key_hz(key),
                )
            })
            .collect()
    };
    let (new, old) = (spread(0.0), spread(100.0));
    println!("an octave, as worn as can be, in cents: {old:.1?}");
    assert!(new.iter().all(|c| c.abs() < 0.5));
    assert!(old.iter().any(|c| c.abs() > 2.0) && old.iter().all(|c| c.abs() < 9.0));
    assert_eq!(old, spread(100.0));
}

#[test]
fn every_sound_is_as_loud_as_the_next_and_none_is_over_the_top() {
    let mut wrong = String::new();
    for preset in presets() {
        let (is, top) = chord(&mut ElectricPiano::new(), preset);
        println!("{:34} {is:6.1} LUFS  {top:5.1} dB at most", preset.name);
        if (is - CHORD).abs() > 1.0 || top > -0.1 {
            let at = preset.sets.iter().find(|s| s.0 == p::VOLUME).unwrap().1;
            wrong += &format!("{}: volume {:.1}\n", preset.name, at + CHORD - is);
        }
    }
    assert!(wrong.is_empty(), "to be as loud:\n{wrong}");
}

#[test]
fn every_sound_swings_as_far_up_as_down() {
    for preset in presets() {
        let what: Vec<(f32, Do)> = [40, 52, 59, 64].map(|k| (0.0, On(k, 0.8))).to_vec();
        let sides = play(
            &mut ElectricPiano::new(),
            &preset.sets,
            &what,
            2.0,
            How::default(),
        );
        for y in sides {
            let mean = y.iter().sum::<f32>() / y.len() as f32;
            assert!(mean.abs() < 1e-3, "{}: {mean:.5}", preset.name);
        }
    }
}
