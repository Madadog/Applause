//! **The Voder played by hand**: ten fingers, a wrist, three stops and a pedal.

mod speaking;

use applause_dsp_shared as _;

use applause_dsp::speech::params::{own, param as p};
use applause_dsp::speech::script::Script;
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{NoteEvent, Plugin};
use speaking::{cents, part, pitch};

const RATE: f64 = 48_000.0;

/// Keys down and up: when, in blocks of 480 samples, which and how hard.
fn play(events: &[(usize, u8, f32)], blocks: usize) -> Vec<f32> {
    let mut s = SpeechSynth::new();
    s.prepare(RATE as f32, 480);
    let sets = [
        (p::GENERATOR, 1.0),
        (own(1, 3), 1.0),
        (p::DRIFT, 0.0),
        (p::VIBRATO, 0.0),
    ];
    s.load(&sets, &Script::default());
    let mut y = Vec::new();
    for b in 0..blocks {
        let now: Vec<NoteEvent> = (events.iter().filter(|e| e.0 == b))
            .map(|&(_, pitch, velocity)| match velocity > 0.0 {
                true => NoteEvent::On {
                    frame: 0,
                    pitch,
                    velocity,
                    channel: 0,
                },
                false => NoteEvent::Off { frame: 0, pitch, channel: 0 },
            })
            .collect();
        let (mut l, mut r) = ([0.0; 480], [0.0; 480]);
        s.process(&mut l, &mut r, &now);
        y.extend(l);
    }
    y
}

/// How loud it is between `from` and `to` hertz, from `at` seconds on for a
/// tenth of one.
fn band(y: &[f32], at: f64, from: f64, to: f64) -> f64 {
    let y = &y[(at * RATE) as usize..][..4800];
    let steps = ((to - from) / 20.0) as usize;
    let all = (0..steps).map(|k| part(y, from + 20.0 * k as f64, RATE).powi(2));
    all.sum::<f64>().sqrt()
}

#[test]
fn each_finger_is_a_band_and_the_pedal_is_the_pitch() {
    // The second and the eighth finger: "ee", as near as two fingers come.
    let y = play(&[(0, 48, 1.0), (1, 62, 0.8), (1, 72, 0.8)], 60);
    let [low, gap, high] = [(225.0, 450.0), (700.0, 2000.0), (2700.0, 3800.0)]
        .map(|(from, to)| band(&y, 0.3, from, to));
    println!("{low:.4} {gap:.4} {high:.4}");
    assert!(low > 4.0 * gap && high > 1.5 * gap, "{low} {gap} {high}");
    let hz = 440.0 * 2f64.powf((48.0 - 69.0) / 12.0);
    let at = &y[(0.3 * RATE) as usize..];
    assert!(cents(pitch(at, hz, RATE), hz).abs() < 5.0);
    // Harder is deeper.
    let soft = play(&[(1, 62, 0.4), (1, 72, 0.8)], 60);
    assert!(band(&soft, 0.3, 225.0, 450.0) < 0.5 * low);
}

#[test]
fn a_stop_is_a_silence_and_a_burst_and_the_wrist_makes_it_hiss() {
    let keys = [(0, 64, 0.8), (0, 69, 0.8), (40, 63, 0.9)];
    let y = play(&keys, 80);
    let loud = |from: f64, to: f64| {
        let y = &y[(from * RATE) as usize..(to * RATE) as usize];
        (y.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / y.len() as f64).sqrt()
    };
    let before = loud(0.2, 0.39);
    assert!(loud(0.445, 0.462) < 0.06 * before, "shut");
    assert!(loud(0.468, 0.488) > 0.015 * before, "and open with a burst");
    assert!(loud(0.6, 0.75) > 0.8 * before, "and then the vowel again");
    // The same two fingers with the wrist down have no pitch.
    let y = play(&[(0, 68, 0.8), (0, 69, 0.8), (0, 71, 0.8)], 60);
    let tone = |y: &[f32]| {
        let hz = 110.0;
        let y = &y[(0.3 * RATE) as usize..][..(0.2 * RATE) as usize];
        let lag = (RATE / hz) as usize;
        let ab: f64 = (lag..y.len()).map(|n| f64::from(y[n] * y[n - lag])).sum();
        let aa: f64 = y.iter().map(|v| f64::from(*v).powi(2)).sum();
        ab / aa
    };
    assert!(tone(&y) < 0.5, "{}", tone(&y));
    assert!(band(&y, 0.3, 1400.0, 2700.0) > 1e-4);
}

#[test]
fn when_every_finger_is_up_it_is_over() {
    let y = play(&[(0, 64, 0.8), (20, 64, 0.0)], 160);
    assert!(y[4800..9600].iter().any(|v| v.abs() > 0.01));
    assert!(y[48_000..].iter().all(|v| *v == 0.0));
}
