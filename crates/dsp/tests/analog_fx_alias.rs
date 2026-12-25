//! **What the analog effects fold back down**, as numbers.
//!
//! Wherever something bends it makes harmonics, and those past half the rate
//! come back down as notes nobody played. For every model that bends, a tone is
//! played hot through it and every harmonic up to the fortieth that went past
//! half the rate is looked for where it would have come down, under 18 kHz
//! (above that, at 48 kHz, nobody hears it and the half-band filters are still
//! turning over). The loudest of them, and all of them together, against the
//! tone, are printed; Good must keep the loudest 60 dB down and Best 70.
//!
//! ```text
//! cargo test -p applause-dsp --test analog_fx_alias -- --nocapture
//! ```

mod analog;

use applause_dsp_shared as _;

use analog::*;
use applause_dsp::analog::Quality;

/// A model, its knobs, and the tones it is played.
type Case = (
    &'static str,
    &'static str,
    Vec<(&'static str, f32)>,
    Vec<f32>,
);

fn cases() -> Vec<Case> {
    let hot = |kind: f32| {
        vec![
            ("Kind", kind),
            ("Drive", 24.0),
            ("Tone", 0.0),
            ("Bias", 20.0),
            ("Mix", 100.0),
        ]
    };
    vec![
        ("Drive", "valve", hot(0.0), vec![1_000.0, 3_100.0, 6_900.0]),
        (
            "Drive",
            "transistor",
            hot(1.0),
            vec![1_000.0, 3_100.0, 6_900.0],
        ),
        ("Drive", "tape", hot(2.0), vec![1_000.0, 3_100.0, 6_900.0]),
        ("Drive", "diode", hot(3.0), vec![1_000.0, 3_100.0, 6_900.0]),
        (
            "Tape Echo",
            "+18 dB into the tape",
            vec![
                ("Drive", 18.0),
                ("Heads", 0.0),
                ("Intensity", 0.0),
                ("Wow", 0.0),
                ("Mix", 100.0),
            ],
            vec![1_000.0, 3_100.0],
        ),
        (
            "Rotary Speaker",
            "its amplifier, rotors still",
            vec![("Speed", 0.0), ("Drive", 100.0), ("Mix", 100.0)],
            vec![1_000.0, 3_100.0],
        ),
        (
            "Phaser",
            "JFETs, standing still",
            vec![("Parts", 0.0), ("Depth", 0.0), ("Mix", 100.0)],
            vec![1_000.0, 3_100.0],
        ),
        (
            "Phaser",
            "OTAs, standing still",
            vec![("Parts", 1.0), ("Depth", 0.0), ("Mix", 100.0)],
            vec![1_000.0, 3_100.0],
        ),
        (
            "Spring Reverb",
            "its driver at full dwell",
            vec![("Dwell", 100.0), ("Mix", 100.0), ("Decay", 1.0)],
            vec![1_000.0, 3_100.0],
        ),
    ]
}

/// The loudest and the sum of what folded, dB, over a case's tones.
fn measure(q: Quality, case: &Case) -> (f64, f64) {
    let (name, _, knobs, tones) = case;
    let mut worst = (-200.0f64, -200.0f64);
    for &f in tones {
        let mut e = fx(name, q, RATE, knobs);
        // Rotors take a while to stop.
        let settle = if *name == "Rotary Speaker" { 4.0 } else { 0.5 };
        let n = ((settle + 0.7) * RATE) as usize;
        let (l, _) = play(&mut e, &tone(f, 0.8, n, RATE));
        let tail = &l[n - (0.6 * RATE) as usize..];
        let (one, all) = folded(tail, f64::from(f), RATE, 18_000.0);
        worst = (worst.0.max(one), worst.1.max(all));
    }
    worst
}

#[test]
fn what_bends_folds_back_little_at_good_and_less_at_best() {
    println!("\nwhat folds back under 18 kHz at 48 kHz, dB against the tone (loudest / all):");
    let mut failed = Vec::new();
    for case in cases() {
        let mut line = format!("{:16} {:28}", case.0, case.1);
        for q in QUALITIES {
            let (one, all) = measure(q, &case);
            line += &format!("  {q:?} {one:6.1} / {all:6.1}");
            let least = match q {
                Quality::Eco => f64::MAX,
                Quality::Good => -60.0,
                Quality::Best => -70.0,
            };
            if one > least {
                failed.push(format!("{} ({}) at {q:?}: {one:.1} dB", case.0, case.1));
            }
        }
        println!("{line}");
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn a_ring_modulator_folds_back_little_at_good_and_less_at_best() {
    // Every m·f ± n·c that went past half the rate, where it came down, against
    // the loudest that did not.
    let (f, c) = (1_731.3f64, 2_297.1f64);
    let fs = f64::from(RATE);
    let mut legit = Vec::new();
    let mut folded = Vec::new();
    for m in 1..=9 {
        for n in 1..=31 {
            for g in [
                m as f64 * f + n as f64 * c,
                (m as f64 * f - n as f64 * c).abs(),
            ] {
                if g < fs / 2.0 {
                    legit.push(g);
                } else {
                    let g = g % fs;
                    folded.push(if g > fs / 2.0 { fs - g } else { g });
                }
            }
        }
    }
    println!("\nthe ring modulator, 1.73 kHz times 2.30 kHz, what folds back under 18 kHz:");
    for (kind, name) in [(0.0, "diode"), (1.0, "transistor")] {
        let mut line = format!("{name:12}");
        for q in QUALITIES {
            let mut e = fx(
                "Ring Modulator",
                q,
                RATE,
                &[
                    ("Frequency", c as f32),
                    ("Kind", kind),
                    ("Leak", 0.0),
                    ("Mix", 100.0),
                    ("Drive", 100.0),
                ],
            );
            let n = RATE as usize;
            let (l, _) = play(&mut e, &tone(f as f32, 0.8, n, RATE));
            let tail = &l[n / 2..];
            let top = at(tail, c - f, RATE).max(at(tail, c + f, RATE));
            let worst = folded
                .iter()
                .filter(|g| {
                    **g > 30.0 && **g < 18_000.0 && legit.iter().all(|l| (l - **g).abs() > 30.0)
                })
                .map(|g| at(tail, *g, RATE))
                .fold(0.0, f64::max);
            let worst = db(worst / top);
            line += &format!("  {q:?} {worst:6.1}");
            match q {
                Quality::Good => assert!(worst < -60.0, "{name} Good: {worst:.1}"),
                Quality::Best => assert!(worst < -70.0, "{name} Best: {worst:.1}"),
                Quality::Eco => {}
            }
        }
        println!("{line}");
    }
}
