//! **Every generator is a voice**: about as loud as the others, silent when it
//! is over, still there whatever is done to its settings, the same on every
//! soundcard, and its vowels are the vowels they should be.

mod speaking;

use applause_dsp_shared as _;

use applause_dsp::speech::params::{about, own, param as p};
use applause_dsp::speech::people::way::{backing, choir, BACKING, CHOIR, VOCODED};
use applause_dsp::speech::throat::GENERATORS;
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{NoteEvent, Plugin};
use speaking::*;

const TEXT: &str = "Hello. We saw a big cat, and she saw us.";

fn with(generator: usize, more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    [(p::GENERATOR, generator as f32)]
        .iter()
        .chain(more)
        .copied()
        .collect()
}

#[test]
fn they_are_about_as_loud_as_one_another_and_fall_silent() {
    for g in GENERATORS {
        let y = said(48_000.0, &with(g.number, &[]), TEXT);
        assert!(y.iter().all(|y| y.is_finite()));
        // Where there is something to hear.
        let mut pieces: Vec<f32> = y.chunks(2400).map(loud).collect();
        pieces.sort_by(f32::total_cmp);
        let level = 20.0 * pieces[pieces.len() * 3 / 4].log10();
        println!(
            "{:20} {level:6.1} dB, at most {:.2}, {:.2} s",
            g.name,
            most(&y),
            y.len() as f32 / 48e3
        );
        assert!((-33.0..=-21.0).contains(&level), "{}: {level} dB", g.name);
        assert!(most(&y) < 0.5, "{}: {}", g.name, most(&y));
        assert!(y.len() < 48_000 * 6, "{} goes on", g.name);
    }
}

#[test]
fn every_soundcard_hears_the_same() {
    // The level in bands, at each rate.
    let bands = |rate: f64, g: usize| -> Vec<f32> {
        let y = said(rate, &with(g, &[(p::DRIFT, 0.0)]), "we are far away now");
        let mut out = Vec::new();
        for hz in [300.0, 1000.0, 3000.0] {
            let low = bass(&y, hz, rate);
            out.push(20.0 * loud(&low).max(1e-6).log10());
        }
        out
    };
    for g in GENERATORS {
        let usual = bands(48_000.0, g.number);
        for rate in [44_100.0, 96_000.0, 192_000.0] {
            for (a, b) in usual.iter().zip(bands(rate, g.number)) {
                assert!((a - b).abs() < 1.6, "{} at {rate}: {a} {b}", g.name);
            }
        }
    }
}

/// Numbers that look like chance and are the same every time.
struct Chance(u32);

impl Chance {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32
    }
}

#[test]
fn nothing_makes_them_howl() {
    // More of them for a night: ROUNDS=2000.
    let rounds = std::env::var("ROUNDS").ok().and_then(|n| n.parse().ok());
    let rounds = rounds.unwrap_or(25);
    let mut s = SpeechSynth::new();
    let ids: Vec<u32> = s.params().iter().map(|p| p.id).collect();
    let mut chance = Chance(0x1234_5671);
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for rate in [44_100.0, 192_000.0] {
        s.prepare(rate, 256);
        for g in GENERATORS {
            for round in 0..rounds {
                for &id in &ids {
                    let k = about(id).expect("one of its own");
                    // At an end as often as not.
                    let x = match chance.next() {
                        x if x < 0.25 => 0.0,
                        x if x > 0.75 => 1.0,
                        _ => chance.next(),
                    };
                    s.set_param(id, k.min + (k.max - k.min) * x);
                }
                s.set_param(p::GENERATOR, g.number as f32);
                s.set_param(p::VOLUME, 0.0);
                s.set_param(p::VOICES, 4.0);
                let on = |k: u8| NoteEvent::On {
                    frame: 0,
                    pitch: 30 + (chance.0 % 60) as u8 + k,
                    velocity: 1.0,
                    channel: 0,
                };
                let events = [on(0), on(5)];
                for block in 0..40 {
                    let off = NoteEvent::Off {
                        frame: 3,
                        pitch: 60,
                        channel: 0,
                    };
                    let events: &[NoteEvent] = match block {
                        0 => &events,
                        20 => std::slice::from_ref(&off),
                        _ => &[],
                    };
                    if block == 10 {
                        // Turned while it sounds.
                        for &id in ids
                            .iter()
                            .filter(|id| **id != p::GENERATOR && **id != p::VOLUME)
                        {
                            let k = about(id).expect("one of its own");
                            s.set_param(id, k.min + (k.max - k.min) * chance.next());
                        }
                        s.set_param(p::VOICES, 4.0);
                    }
                    s.process(&mut l, &mut r, events);
                    let top = most(&l).max(most(&r));
                    assert!(
                        l.iter().chain(&r).all(|y| y.is_finite()) && top < 5.0,
                        "{} round {round} block {block}: {top}",
                        g.name
                    );
                }
                s.all_notes_off();
                s.process(&mut l, &mut r, &[]);
            }
        }
    }
}

/// The loudness of every harmonic of a held vowel.
fn harmonics(y: &[f32], hz: f64, rate: f64, to: f64) -> Vec<(f64, f64)> {
    (1..=(to / hz) as usize)
        .map(|k| (k as f64 * hz, part(y, k as f64 * hz, rate)))
        .collect()
}

/// Where the first two resonances are, from how loud the harmonics are: the
/// weighted middle of the strongest three round each of the two best peaks.
fn formants(h: &[(f64, f64)], near: [f64; 2]) -> [f64; 2] {
    near.map(|near| {
        // The top nearest to it, beside what a voice has there anyway.
        let loud = |k: usize| h[k].1 * h[k].0;
        let off = |k: usize| (h[k].0 / near).log2().abs();
        let best = (1..h.len() - 1)
            .filter(|k| loud(*k) >= loud(k - 1) && loud(*k) >= loud(k + 1))
            .min_by(|a, b| off(*a).total_cmp(&off(*b)))
            .expect("a top");
        let round = &h[best - 1..=best + 1];
        let all: f64 = round.iter().map(|h| h.1 * h.1).sum();
        round.iter().map(|h| h.0 * h.1 * h.1).sum::<f64>() / all
    })
}

#[test]
fn the_vowels_are_where_peterson_and_barney_found_them() {
    // The averages of 33 men, in hertz (JASA 24, 1952).
    let vowels = [
        ("IY", [270.0, 2290.0]),
        ("IH", [390.0, 1990.0]),
        ("EH", [530.0, 1840.0]),
        ("AE", [660.0, 1720.0]),
        ("AA", [730.0, 1090.0]),
        ("AO", [570.0, 840.0]),
        ("UH", [440.0, 1020.0]),
        ("UW", [300.0, 870.0]),
        ("AH", [640.0, 1190.0]),
        ("ER", [490.0, 1350.0]),
    ];
    let rate = 48_000.0;
    for g in GENERATORS {
        // Three whistles have no harmonics, and in bands there are tops
        // everywhere: they are looked at below.
        if [1, 10, 12, VOCODED].contains(&g.number) {
            continue;
        }
        let mut worst = [0.0f64; 2];
        for (name, want) in vowels {
            let mark = format!("[{name}1]");
            let notes = [Sung(0.1, 1.2, 43, Box::leak(mark.into_boxed_str()))];
            let params = with(
                g.number,
                &[
                    (p::MODE, 1.0),
                    (p::VIBRATO, 0.0),
                    (p::DRIFT, 0.0),
                    (p::BREATH, 0.0),
                    (own(2, 0), 1.0),
                    // One man out of each of these.
                    (p::SCATTER, 0.0),
                    (own(CHOIR, choir::SINGERS), 1.0),
                    (own(CHOIR, choir::WHO), 3.0),
                    (own(BACKING, backing::STACK), 0.0),
                    (own(BACKING, backing::DOUBLES), 1.0),
                    (own(BACKING, backing::FOLDS), 0.0),
                ],
            );
            let stage = Stage {
                long: 1.3,
                ..Stage::default()
            };
            let y = stage.play(&params, &notes);
            let hz = 98.0;
            let h = harmonics(
                &y[(0.5 * rate) as usize..(1.0 * rate) as usize],
                hz,
                rate,
                3200.0,
            );
            let got = formants(&h, want);
            for n in 0..2 {
                let off = (got[n] / want[n]).log2().abs() * 12.0;
                worst[n] = worst[n].max(off);
                let most = if g.number == 8 { 4.0 } else { 3.3 };
                assert!(
                    off < most,
                    "{} {name} F{}: {:.0} for {:.0}",
                    g.name,
                    n + 1,
                    got[n],
                    want[n]
                );
            }
        }
        println!(
            "{:20} at most {:.1} and {:.1} semitones off",
            g.name, worst[0], worst[1]
        );
    }
}

#[test]
fn bands_and_whistles_go_where_the_resonances_go() {
    let rate = 48_000.0;
    for number in [1, 10, 12] {
        let level = |mark: &'static str, from: f64, to: f64| {
            let params = with(number, &[(p::MODE, 1.0), (p::BREATH, 0.0)]);
            let y = Stage::default().play(&params, &[Sung(0.1, 1.5, 45, mark)]);
            let y = &y[(0.5 * rate) as usize..(0.56 * rate) as usize];
            let steps = ((to - from) / 20.0) as usize;
            let sum: f64 = (0..steps)
                .map(|k| part(y, from + 20.0 * k as f64, rate).powi(2))
                .sum();
            10.0 * sum.max(1e-18).log10()
        };
        // "ee" has nothing at 1200 hertz, where "ah" has its second one, and
        // "ah" has less at 2300 than "ee" beside that.
        let (ee, ee_gap) = (
            level("[IY1]", 2000.0, 2700.0),
            level("[IY1]", 1000.0, 1400.0),
        );
        let (ah_high, ah) = (
            level("[AA1]", 2000.0, 2700.0),
            level("[AA1]", 1000.0, 1400.0),
        );
        assert!(ee > ee_gap + 4.0, "{number}: {ee:.1} {ee_gap:.1}");
        assert!(ah > ah_high + 8.0, "{number}: {ah:.1} {ah_high:.1}");
    }
}

#[test]
fn a_stop_is_silent_and_a_hiss_is_where_it_should_be() {
    for g in GENERATORS {
        let rate = 48_000.0;
        let stage = Stage {
            long: 2.0,
            ..Stage::default()
        };
        let params = with(g.number, &[(p::MODE, 1.0), (p::CONSONANTS, 200.0)]);
        // "sa": under the hiss there is nothing; "sha" is lower than "sa".
        let mid = |mark: &'static str| {
            let y = stage.play(&params, &[Sung(1.0, 0.5, 45, mark)]);
            let y = &y[(0.86 * rate) as usize..(0.95 * rate) as usize];
            let (mut sum, mut all) = (0.0, 0.0);
            let (mut high, mut low) = (0.0, 0.0);
            for hz in (500..9000).step_by(50) {
                let a = part(y, f64::from(hz), rate).powi(2);
                sum += a * f64::from(hz);
                all += a;
                match hz {
                    2100..3000 => low += a,
                    3350.. => high += a,
                    _ => {}
                }
            }
            (sum / all, loud(y), 10.0 * (high / low).log10())
        };
        let ((s, s_loud, s_up), (sh, _, sh_up)) = (mid("sa"), mid("sha"));
        println!(
            "{:20} s {s:.0} {s_up:.1} dB, sh {sh:.0} {sh_up:.1} dB",
            g.name
        );
        assert!(s_loud > 0.003, "{}: {s_loud}", g.name);
        assert!(s_up > sh_up + 2.5, "{}: s {s_up:.1}, sh {sh_up:.1}", g.name);
        // Two bits are a rattle so high up.
        let least = if g.number == 8 { 1500.0 } else { 2400.0 };
        assert!(s > least, "{}: s {s:.0}", g.name);
        // Between two vowels a "p" shuts the mouth.
        let y = said(rate, &with(g.number, &[(p::SPEED, 50.0)]), "[AA1 P AA1]");
        let levels: Vec<f32> = y.chunks(480).map(loud).collect();
        let top = levels.iter().copied().fold(0.0, f32::max);
        let first = levels.iter().position(|l| *l > 0.5 * top).unwrap();
        let last = levels.iter().rposition(|l| *l > 0.5 * top).unwrap();
        let least = levels[first..last].iter().copied().fold(f32::MAX, f32::min);
        assert!(least < 0.06 * top, "{}: {least} of {top}", g.name);
    }
}
