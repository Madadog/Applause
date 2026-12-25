//! **Each analog effect's tail is as long as what it gives back**, and not
//! much longer.
//!
//! A tail is how long a slot goes on sounding after what is played into it
//! stops, which a host uses to know when it may stop asking. Each model is
//! played a burst and, again, nothing (so that its own hiss and leaks are
//! the same both times and cancel), and what the burst left is followed until
//! it is 60 dB under the burst for good.

mod analog;

use applause_dsp_shared as _;

use analog::*;
use applause_dsp::analog::Quality;

/// A model, its knobs, and whether its tail is held to being not much longer
/// than what is heard.
type Case = (&'static str, Vec<(&'static str, f32)>, bool);

/// When, after the burst, what it left falls 60 dB under it for good, s.
fn heard_for(name: &str, q: Quality, knobs: &[(&str, f32)], longest: f32) -> (f32, f32) {
    let mut with = fx(name, q, RATE, knobs);
    let mut without = fx(name, q, RATE, knobs);
    let tail = with.tail();
    // Long enough to hear it go on past its tail, if it does.
    let burst = (0.3 * RATE) as usize;
    let n = burst + ((1.25 * tail + 0.3).min(longest) * RATE) as usize;
    let mut x = noise(burst, 0.5, 5);
    x.extend(silence(n - burst));
    let (l, r) = play(&mut with, &x);
    let (l0, r0) = play(&mut without, &silence(n));
    let left: Vec<f32> = l
        .iter()
        .zip(&l0)
        .zip(r.iter().zip(&r0))
        .map(|((a, b), (c, d))| (a - b).abs().max((c - d).abs()))
        .collect();
    let loud = rms(&left[burst / 2..burst]);
    let window = (0.01 * RATE) as usize;
    let mut last = burst;
    for (i, w) in left[burst..].chunks(window).enumerate() {
        if rms(w) > loud * 1e-3 {
            last = burst + (i + 1) * window;
        }
    }
    ((last - burst) as f32 / RATE, tail)
}

#[test]
fn every_tail_lasts_as_long_as_the_sound_and_not_much_longer() {
    // With what feeds back turned up a tail is the longest the slowest of
    // its notes could last (the tape's, one whose turns fit between its
    // heads); played noise, most of it is gone well before. Those are only
    // held to being long enough.
    let window = 14.0;
    let cases: Vec<Case> = vec![
        ("Juno Chorus", vec![], true),
        ("Dimension", vec![], true),
        ("String Ensemble", vec![], true),
        ("BBD Flanger", vec![], true),
        (
            "BBD Flanger",
            vec![("Feedback", 95.0), ("Manual", 15.0)],
            false,
        ),
        (
            "BBD Flanger",
            vec![("Feedback", -95.0), ("Manual", 15.0)],
            false,
        ),
        ("BBD Delay", vec![], true),
        ("BBD Delay", vec![("Repeat", 90.0), ("Time", 300.0)], false),
        ("Tape Echo", vec![], true),
        (
            "Tape Echo",
            vec![("Intensity", 90.0), ("Time", 250.0)],
            false,
        ),
        ("Spring Reverb", vec![], true),
        ("Spring Reverb", vec![("Decay", 5.0)], true),
        ("Plate Reverb", vec![], true),
        (
            "Plate Reverb",
            vec![("Decay", 6.0), ("Pre-delay", 150.0), ("Damping", 0.0)],
            true,
        ),
        ("Phaser", vec![("Colour", 1.0)], true),
        ("Rotary Speaker", vec![], true),
        ("Ring Modulator", vec![], true),
        ("Frequency Shifter", vec![], true),
        ("Frequency Shifter", vec![("Feedback", 95.0)], false),
        ("Drive", vec![], true),
    ];
    println!("\nhow long each is heard after a burst, and its tail, s:");
    let mut wrong = Vec::new();
    for (name, knobs, tight) in cases {
        let mut line = format!("{name:18} {:42}", format!("{knobs:?}"));
        for q in QUALITIES {
            let (heard, tail) = heard_for(name, q, &knobs, window);
            line += &format!("  {q:?} {heard:5.2} / {tail:5.2}");
            if heard > tail + 0.02 {
                wrong.push(format!(
                    "{name} {knobs:?} {q:?}: heard for {heard:.2} s, tail {tail:.2}"
                ));
            }
            if tight && tail > 3.0 * heard + 0.3 {
                wrong.push(format!(
                    "{name} {knobs:?} {q:?}: tail {tail:.2} s for {heard:.2} heard"
                ));
            }
        }
        println!("{line}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
