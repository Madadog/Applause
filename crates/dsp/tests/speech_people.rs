//! **People that are made up**: that they sing in tune when they are pulled,
//! that those behind them know the key, that a choir is on the beat, and that
//! none of it costs more than it may.

mod speaking;

use applause_dsp_shared as _;

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::speech::params::{own, param as p};
use applause_dsp::speech::people::way::{
    backing, choir, person, tuned, vocoded, BACKING, CHOIR, PERSON, TUNED, VOCODED,
};
use applause_dsp::speech::presets::{Sound, SOUNDS, VOCALISES};
use applause_dsp::speech::script::Script;
use applause_dsp::speech::throat::generator;
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{NoteEvent, Plugin};
use applause_speech::{say, spread, Phoneme};
use speaking::{loud, part, pitch, Stage, Sung};

const RATE: f64 = 48_000.0;

fn of(number: usize, more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let mut params = vec![
        (p::GENERATOR, number as f32),
        (p::MODE, 1.0),
        (p::VIBRATO, 0.0),
    ];
    params.extend(more);
    params
}

fn hz(note: f64) -> f64 {
    440.0 * 2f64.powf((note - 69.0) / 12.0)
}

fn semis(hz: f64) -> f64 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// `from` to `to` seconds of it.
fn cut(y: &[f32], from: f64, to: f64) -> &[f32] {
    &y[(from * RATE) as usize..(to * RATE) as usize]
}

/// The note it is on, wherever that is between two: the one whose harmonics it
/// has the most of.
fn near(y: &[f32], from: f64, to: f64) -> f64 {
    let many = ((to - from) / 0.1) as i32;
    let fits = |n: f64| {
        let all = (1..9).map(|k| part(y, f64::from(k) * hz(n), RATE));
        all.sum::<f64>()
    };
    (0..=many)
        .map(|k| from + 0.1 * f64::from(k))
        .max_by(|a, b| fits(*a).total_cmp(&fits(*b)))
        .unwrap()
}

/// How loud it is between two pitches in hertz.
fn band(y: &[f32], from: f64, to: f64) -> f64 {
    let many = 40;
    let at = |k: i32| from * (to / from).powf(f64::from(k) / f64::from(many));
    (0..many).map(|k| part(y, at(k), RATE).powi(2)).sum::<f64>()
}

#[test]
fn a_singer_who_is_not_quite_in_tune_is_pulled_onto_the_note() {
    let sing = |slow: f32| {
        let out = [
            (p::DRIFT, 100.0),
            (own(TUNED, tuned::SLOW), slow),
            (own(TUNED, tuned::OUT), 4.0),
        ];
        let notes = [Sung(0.2, 2.6, 57, "ah")];
        let y = Stage::default().play(&of(TUNED, &out), &notes);
        // How far out at most, from half a second in.
        (0..18)
            .map(|k| 0.7 + 0.1 * f64::from(k))
            .map(|t| semis(pitch(cut(&y, t, t + 0.1), hz(57.0), RATE)) - 57.0)
            .fold(0.0f64, |m, off| m.max(off.abs()))
    };
    let (pulled, hardly) = (sing(0.0), sing(0.4));
    println!("out by {pulled:.3} semitones pulled at once, {hardly:.3} slowly");
    assert!(pulled < 0.06, "{pulled}");
    assert!(hardly > 2.0 * pulled, "{hardly}");
}

#[test]
fn a_slide_becomes_a_stair_of_the_notes_of_the_key() {
    // Four tenths of a second from C to G, in C major.
    let at = |to: f32, t: f64| {
        let more = [
            (p::VOICES, 1.0),
            (p::GLIDE, 0.5),
            (p::DRIFT, 0.0),
            (own(TUNED, tuned::TO), to),
            (own(TUNED, tuned::OUT), 0.0),
        ];
        let notes = [Sung(0.2, 0.8, 60, "ah"), Sung(1.0, 1.6, 67, "-")];
        let y = Stage::default().play(&of(TUNED, &more), &notes);
        near(cut(&y, t, t + 0.07), 58.0, 69.0)
    };
    let key = [60.0, 62.0, 64.0, 65.0, 67.0, 69.0];
    let off = |x: f64| key.iter().map(|k: &f64| (x - k).abs()).fold(9.0, f64::min);
    let times = [1.08, 1.14, 1.2, 1.26, 1.32];
    // It may be on its way from one to the next at one of them.
    let on = times.iter().filter(|t| off(at(1.0, **t)) < 0.15).count();
    assert!(on >= 3, "{:?}", times.map(|t| at(1.0, t)));
    let passed = times.map(|t| at(1.0, t));
    assert!(
        passed.iter().any(|x| (61.5..65.5).contains(x)),
        "{passed:?}"
    );
}

#[test]
fn a_third_over_is_the_one_the_key_has() {
    let sing = |note: u8| {
        let more = [
            (own(BACKING, backing::STACK), 3.0),
            (own(BACKING, backing::DOUBLES), 1.0),
            (own(BACKING, backing::KEY), 0.0),
            (own(BACKING, backing::SCALE), 1.0),
            (own(BACKING, backing::SCOOPS), 0.0),
            (p::SCATTER, 0.0),
            (p::DRIFT, 0.0),
        ];
        let y = Stage::default().play(&of(BACKING, &more), &[Sung(0.2, 2.4, note, "ah")]);
        let y = cut(&y, 1.0, 2.2);
        let over = |n: f64| part(y, hz(f64::from(note) + n), RATE);
        (over(3.0), over(4.0))
    };
    // E over C, which is four semitones, and F over D, which is three.
    let (minor, major) = sing(60);
    assert!(major > 8.0 * minor, "{minor} {major}");
    let (minor, major) = sing(62);
    assert!(minor > 8.0 * major, "{minor} {major}");
}

#[test]
fn the_middle_of_a_choir_is_on_the_beat() {
    let more = [
        (own(CHOIR, choir::SINGERS), 16.0),
        (p::SCATTER, 50.0),
        (p::ATTACK, 0.005),
    ];
    let y = Stage::default().play(&of(CHOIR, &more), &[Sung(1.0, 1.5, 60, "[AA1]")]);
    let over: Vec<f32> = (0..250)
        .map(|k| loud(cut(&y, f64::from(k) * 0.01, f64::from(k) * 0.01 + 0.03)))
        .collect();
    let most = over[130..230].iter().sum::<f32>() / 100.0;
    let at = over.iter().position(|v| *v > 0.5 * most).unwrap() as f64 * 0.01 + 0.015;
    println!("half of them are in at {at:.3} s");
    assert!((at - 1.0).abs() < 0.05, "{at}");
    assert!(loud(cut(&y, 0.0, 0.8)) < 1e-4, "and nobody is far too soon");
}

#[test]
fn nobody_in_a_choir_is_the_one_beside_them() {
    // Several who are one are one voice as many times as loud; several who are
    // several beat against each other.
    let shakes = |scatter: f32| {
        let more = [(own(CHOIR, choir::SINGERS), 8.0), (p::SCATTER, scatter)];
        let y = Stage::default().play(&of(CHOIR, &more), &[Sung(0.1, 2.7, 57, "[AA1]")]);
        let over: Vec<f64> = (0..40)
            .map(|k| 0.7 + 0.05 * f64::from(k))
            .map(|t| part(cut(&y, t, t + 0.1), 2.0 * hz(57.0), RATE))
            .collect();
        let mean = over.iter().sum::<f64>() / over.len() as f64;
        (over.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / over.len() as f64).sqrt() / mean
    };
    let (one, many) = (shakes(0.0), shakes(60.0));
    println!("a harmonic goes up and down by {one:.3} alike, {many:.3} unlike");
    assert!(many > 2.5 * one && many > 0.15, "{one} {many}");
}

#[test]
fn the_mouth_opens_for_a_note_over_its_vowel() {
    // "oo" is at 300 Hz, and this note at 880.
    let sing = |opens: f32| {
        let more = [
            (own(PERSON, person::FOLDS), 1.0),
            (own(PERSON, person::OPENS), opens),
            (p::SIZE, 84.0),
        ];
        let y = Stage::default().play(&of(PERSON, &more), &[Sung(0.2, 2.0, 81, "[UW1]")]);
        loud(cut(&y, 0.8, 1.8))
    };
    let (shut, open) = (sing(0.0), sing(1.0));
    println!("{shut:.4} with the mouth as it is, {open:.4} opened");
    assert!(open > 1.4 * shut, "{shut} {open}");
}

#[test]
fn a_vocoder_says_it_at_the_pitch_that_is_played_or_at_one() {
    let sing = |plays: f32, key: u8| {
        let more = [
            (own(VOCODED, vocoded::PLAYS), plays),
            (own(VOCODED, vocoded::WAVE), 0.0),
            (p::PITCH, 100.0),
            (p::DRIFT, 0.0),
        ];
        Stage::default().play(&of(VOCODED, &more), &[Sung(0.2, 2.0, key, "ah")])
    };
    let at = |y: &[f32], near: f64| pitch(cut(y, 1.0, 1.8), near, RATE);
    for key in [50, 59] {
        let got = semis(at(&sing(0.0, key), hz(f64::from(key))));
        assert!((got - f64::from(key)).abs() < 0.1, "{key}: {got}");
        let got = at(&sing(1.0, key), 100.0);
        assert!((got - 100.0).abs() < 1.5, "one pitch: {got}");
    }
}

#[test]
fn what_is_frozen_goes_on_being_said() {
    // From "ah" to "ee": the second resonance goes from 1.1 to 2.3 kHz.
    let sing = |freeze: f32| {
        let more = [
            (own(VOCODED, vocoded::FREEZE), freeze),
            (own(VOCODED, vocoded::WAVE), 0.0),
        ];
        let notes = [Sung(0.2, 1.0, 45, "[AA1]"), Sung(1.2, 1.4, 45, "[IY1]")];
        let more = [&more[..], &[(p::VOICES, 1.0)]].concat();
        let y = Stage::default().play(&of(VOCODED, &more), &notes);
        let y = cut(&y, 1.8, 2.4).to_vec();
        band(&y, 1950.0, 2700.0) / band(&y, 900.0, 1400.0)
    };
    let (goes, stays) = (sing(0.0), sing(1.0));
    println!("high over middle: {goes:.3} as it goes, {stays:.3} frozen");
    assert!(goes > 6.0 * stays, "{goes} {stays}");
}

#[test]
fn a_shout_goes_down_again() {
    let shout = Sound::named("Gang shout").unwrap().params();
    let mut params = shout;
    params.extend([
        (p::MODE, 1.0),
        (p::SCATTER, 0.0),
        (p::ROUGH, 0.0),
        (own(BACKING, backing::DOUBLES), 1.0),
        (own(BACKING, backing::STACK), 0.0),
    ]);
    let y = Stage::default().play(&params, &[Sung(0.2, 1.4, 57, "[EH1]")]);
    let at = |t: f64| near(cut(&y, t, t + 0.08), 46.0, 61.0);
    let (soon, late) = (at(0.32), at(0.9));
    assert!(late < soon - 2.0, "{soon} {late}");
}

#[test]
fn among_low_men_some_sing_an_octave_under() {
    let sing = |under: f32| {
        let more = [
            (own(CHOIR, choir::SINGERS), 8.0),
            (own(CHOIR, choir::WHO), 8.0),
            (own(CHOIR, choir::UNDER), under),
            (p::SCATTER, 20.0),
        ];
        let y = Stage::default().play(&of(CHOIR, &more), &[Sung(0.2, 2.4, 50, "ah")]);
        let y = cut(&y, 1.0, 2.4);
        // The first, third and fifth harmonic of those who are under are nobody
        // else's.
        [1.0, 3.0, 5.0]
            .map(|k| part(y, k * hz(38.0), RATE))
            .iter()
            .sum::<f64>()
    };
    let (none, some) = (sing(0.0), sing(1.0));
    assert!(some > 8.0 * none, "{none} {some}");
}

#[test]
fn every_one_of_their_knobs_can_be_heard() {
    for number in PERSON..=BACKING {
        let g = generator(number);
        // Where each of them has something to do.
        let set: Vec<(u32, f32)> = match number {
            TUNED => vec![
                (own(TUNED, tuned::STACK), 3.0),
                (own(TUNED, tuned::TO), 1.0),
                (own(TUNED, tuned::SLOW), 0.05),
            ],
            PERSON => vec![(p::MODE, 0.0)],
            CHOIR => vec![(own(CHOIR, choir::WHO), 3.0)],
            _ => vec![],
        };
        let sing = |more: &[(u32, f32)]| {
            let mut params = of(number, &[(p::SCATTER, 40.0), (p::DRIFT, 40.0)]);
            params.extend(&set);
            params.extend(more);
            // E has another third in C than in B.
            let notes = [Sung(0.2, 0.8, 57, "see"), Sung(1.0, 1.0, 76, "-")];
            let mut y = Stage::default().play(&params, &notes);
            if number == PERSON {
                y.extend(speaking::said(RATE, &params, "So it goes."));
                let sings: Vec<_> = params.iter().copied().chain([(p::MODE, 1.0)]).collect();
                y.extend(Stage::default().play(&sings, &notes));
            }
            y
        };
        let plain = sing(&[]);
        for (k, knob) in g.knobs.iter().enumerate() {
            let now = set.iter().find(|s| s.0 == own(number, k));
            let now = now.map_or(knob.rest, |s| s.1);
            let to = match now < 0.5 * (knob.min + knob.max) {
                true => knob.max,
                false => knob.min,
            };
            let other = sing(&[(own(number, k), to)]);
            let off: Vec<f32> = plain.iter().zip(&other).map(|(a, b)| a - b).collect();
            let off = loud(&off) / loud(&plain);
            assert!(off > 0.005, "{}, {}: {off}", g.name, knob.name);
        }
    }
}

#[test]
fn every_syllable_that_can_be_picked_is_what_it_says() {
    let sung: Vec<Vec<Phoneme>> = (VOCALISES.iter())
        .map(|(_, words)| {
            let said = say(&words.replace("- ", ""));
            let all = said.phones.iter().map(|p| p.what);
            all.filter(|p| !p.is_pause()).collect()
        })
        .collect();
    for (k, (name, words)) in VOCALISES.iter().enumerate() {
        println!("{name:12} {:?} {:?}", spread(words), sung[k]);
    }
    for (name, sounds) in [
        ("ah", &[Phoneme::AA] as &[Phoneme]),
        ("ooh", &[Phoneme::UW]),
        ("oh", &[Phoneme::OW]),
        ("mm", &[Phoneme::M]),
        ("ee", &[Phoneme::IY]),
        ("la", &[Phoneme::L, Phoneme::AA]),
        ("hey", &[Phoneme::HH, Phoneme::EY]),
    ] {
        let at = VOCALISES.iter().position(|v| v.0 == name).unwrap();
        assert_eq!(sung[at][..sounds.len()], *sounds, "{name}");
    }
}

#[test]
fn a_voice_that_is_there_to_sing_says_what() {
    for s in SOUNDS {
        let picked = VOCALISES.iter().any(|v| v.1 == s.words);
        assert!(s.words.is_empty() || picked, "{}: {}", s.name, s.words);
    }
}

/// Sixteen who sing every note of a chord of four.
#[test]
fn a_choir_on_a_chord_is_well_under_half_a_core() {
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut s = SpeechSynth::new();
        s.prepare(48_000.0, 256);
        let more = [(own(CHOIR, choir::SINGERS), 16.0)];
        let mut script = Script::default();
        script.words = "ah".into();
        s.load(&of(CHOIR, &more), &script);
        let on = [48, 55, 64, 72].map(|pitch| NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 0.8,
            channel: 0,
        });
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        s.process(&mut l, &mut r, &on);
        for _ in 0..100 {
            s.process(&mut l, &mut r, &[]);
        }
        let begun = clock::now();
        for _ in 0..190 {
            s.process(&mut l, &mut r, &[]);
        }
        best = best.min(begun.elapsed().as_nanos() as f64 / (190.0 * 256.0));
        assert!(loud(&l) > 1e-3);
    }
    let share = best * 48_000.0 / 1e9;
    println!(
        "sixteen on four notes: {best:.0} ns a sample, {:.1} % of a core",
        share * 100.0
    );
    assert!(share < 0.5, "{share}");
}
