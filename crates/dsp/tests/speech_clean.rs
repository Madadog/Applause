//! **Nothing in it that should not be there**: no tones beside the ones that
//! are sung, but where the machine itself had them, and no clicks.

mod speaking;

use applause_dsp_shared as _;

use applause_dsp::speech::params::{own, param as p};
use applause_dsp::speech::people::way::{BACKING, CHOIR, PERSON, TUNED, VOCODED};
use applause_dsp::speech::script::Script;
use applause_dsp::speech::throat::{generator, GENERATORS};
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{NoteEvent, Plugin};
use speaking::{part, Stage, Sung};

/// A voice with nothing in it but the voice.
fn plain(number: usize) -> Vec<(u32, f32)> {
    vec![
        (p::GENERATOR, number as f32),
        (p::MODE, 1.0),
        (p::BREATH, 0.0),
        (p::DRIFT, 0.0),
        (p::SCATTER, 0.0),
        (p::VIBRATO, 0.0),
        (p::GLIDE, 0.001),
        // The vocoder's carrier is one saw, not several that beat.
        (own(10, 1), 0.0),
        (own(VOCODED, 1), 0.0),
        // And who sings by themselves does so by themselves.
        (own(BACKING, 0), 0.0),
        (own(BACKING, 1), 1.0),
        (own(CHOIR, 0), 1.0),
    ]
}

/// How much of `y` is not one of the harmonics of `hz`, in decibels under the
/// whole of it. A third of a second, at a pitch that fits into that.
fn beside(y: &[f32], hz: f64, rate: f64) -> f64 {
    let all: f64 = (0..y.len())
        .map(|n| {
            let w = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / y.len() as f64).cos();
            (f64::from(y[n]) * w).powi(2)
        })
        .sum::<f64>()
        / y.len() as f64;
    // A tone of height 1 is 3/16 of a square under this window, and `part` says
    // how high.
    let tones: f64 = (1..)
        .map(|k| f64::from(k) * hz)
        .take_while(|f| *f < 0.5 * rate - hz)
        .map(|f| part(y, f, rate).powi(2) * 3.0 / 16.0)
        .sum();
    10.0 * ((all - tones).max(all * 1e-9) / all).log10()
}

#[test]
fn there_is_nothing_between_the_harmonics_but_what_the_machine_had() {
    let rate = 48_000.0;
    let look = |params: &[(u32, f32)], key: u8| {
        let y = Stage::default().play(params, &[Sung(0.1, 2.0, key, "[AA1]")]);
        let hz = 440.0 * 2f64.powf((f64::from(key) - 69.0) / 12.0);
        // As many whole cycles as a third of a second has.
        let long = ((rate / 3.0 * hz / rate).round() * rate / hz).round() as usize;
        beside(&y[(0.8 * rate) as usize..][..long], hz, rate)
    };
    for g in GENERATORS {
        // Whistles have no harmonics, and the playback's tone is its own.
        if [2, 12].contains(&g.number) {
            continue;
        }
        let params = plain(g.number);
        let (low, high) = (look(&params, 45), look(&params, 74));
        println!(
            "{:20} {low:6.1} dB at 110 Hz, {high:6.1} dB at 587 Hz",
            g.name
        );
        // The ones whose own clock is all there is between two pulses, and the
        // ones that only have so many bits.
        let most = match g.number {
            0 | 1 | 3 | 10 => -35.0,
            11 => -25.0,
            // Nobody's folds do the same twice, and they breathe.
            PERSON | TUNED | CHOIR | BACKING => -12.0,
            VOCODED => -20.0,
            _ => -13.0,
        };
        assert!(low < most && high < most, "{}: {low:.1} {high:.1}", g.name);
    }
    // What is the machine's own is a switch.
    let mut teeth = plain(7);
    let on_the_sample = look(&teeth, 74);
    teeth.push((own(7, 4), 1.0));
    teeth.push((own(7, 2), 0.0));
    let between = look(&teeth, 74);
    println!("teeth between samples {between:.1} dB for {on_the_sample:.1}");
    assert!(between < on_the_sample + 1.0);
}

/// The loudest there is over six kilohertz in two milliseconds, from sample
/// `from` to `to`.
fn crack(y: &[f32], from: usize, to: usize) -> f32 {
    // Four differences: a filter that lets nothing through that is slow.
    let d: Vec<f32> = (y.windows(5))
        .map(|w| (w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4]) / 16.0)
        .collect();
    (d[from..to].windows(96).step_by(48))
        .map(|w| (w.iter().map(|v| v * v).sum::<f32>() / 96.0).sqrt())
        .fold(0.0, f32::max)
}

#[test]
fn a_voice_that_is_cut_off_does_not_click() {
    let on = |pitch: u8| NoteEvent::On {
        frame: 11,
        pitch,
        velocity: 0.9,
        channel: 0,
    };
    let off = |pitch: u8| NoteEvent::Off { frame: 7, pitch, channel: 0 };
    for g in GENERATORS {
        // Taken for another note, let go of, and stopped.
        for (way, events, more) in [
            (
                "stolen",
                vec![on(64)],
                vec![(p::VOICES, 1.0), (p::ATTACK, 0.2)],
            ),
            ("let go", vec![off(50)], vec![(p::RELEASE, 0.005)]),
        ] {
            let mut params = plain(g.number);
            params.extend(more);
            // Smooth numbers, so that what is left is the ending.
            let mut s = SpeechSynth::new();
            s.prepare(48_000.0, 256);
            let mut script = Script::default();
            script.words = "[AA1]".into();
            s.load(&params, &script);
            let mut y = Vec::new();
            for block in 0..160 {
                let events = match block {
                    0 => vec![on(50)],
                    100 => events.clone(),
                    _ => vec![],
                };
                let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
                s.process(&mut l, &mut r, &events);
                y.extend(l);
            }
            let at = 100 * 256;
            let steady = crack(&y, at - 9600, at - 480);
            let cut = crack(&y, at, at + 2400);
            assert!(
                cut < 2.0 * steady + 2e-4,
                "{} {way}: {cut:.5} for {steady:.5}",
                g.name
            );
        }
    }
    assert_eq!(generator(99).number, 0);
}
