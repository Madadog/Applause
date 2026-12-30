//! **How well the pitch corrector hears**: on voices whose pitch is known.
use applause_dsp_shared as _;

mod singing;

use applause_dsp::tune::ear::{Ear, Heard, PLACES};
use singing::*;

struct Marks {
    /// Of the moments there is a pitch at: how many were found to have none,
    /// and how many were heard more than half a semitone out.
    missed: f64,
    gross: f64,
    /// The rest, in cents: how far out on average, and nine out of ten less.
    fine: f64,
    most: f64,
    /// Of the moments without one, how many were heard to have one.
    invented: f64,
}

fn listen(sung: &Sung, range: [f32; 2]) -> Marks {
    let rate = sung.rate as f32;
    let unit = (sung.rate / 50_000.0).ceil() as usize;
    let (look, hop) = (1024 * unit, 256 * unit);
    let mut ear = Ear::new(rate, look, hop);
    ear.set_range(range[0], range[1]);
    let (mut with, mut without) = (0.0f64, 0.0f64);
    let (mut missed, mut gross, mut invented) = (0.0f64, 0.0f64, 0.0f64);
    let mut off = Vec::new();
    for (k, piece) in sung.wave.chunks(hop).enumerate() {
        ear.hear((k * hop) as i64, piece);
        let t = ((k + 1) * hop) as i64 - look as i64;
        if t < 0 || piece.len() < hop {
            continue;
        }
        let heard: Heard = ear.listen(t);
        for (p, place) in PLACES.iter().enumerate() {
            let at = t as f64 + place * hop as f64;
            let Some(truth) = sung.notes.get(at.max(0.0) as usize) else {
                continue;
            };
            match truth {
                Some(note) => {
                    with += 1.0;
                    if !heard.voiced {
                        missed += 1.0;
                        continue;
                    }
                    let by = 100.0 * (singing::note(f64::from(heard.hz[p])) - note).abs();
                    match by > 50.0 {
                        true => gross += 1.0,
                        false => off.push(by),
                    }
                }
                None => {
                    without += 1.0;
                    // At the very edge of a vowel the answer is a matter of
                    // taste.
                    let near = (0..hop as i64 * 4).step_by(64).any(|d| {
                        let look = |i: i64| sung.notes.get(i.max(0) as usize).copied().flatten();
                        look(at as i64 + d).or(look(at as i64 - d)).is_some()
                    });
                    invented += f64::from(u8::from(heard.voiced && !near));
                }
            }
        }
    }
    off.sort_by(f64::total_cmp);
    Marks {
        missed: 100.0 * missed / with.max(1.0),
        gross: 100.0 * gross / with.max(1.0),
        fine: off.iter().sum::<f64>() / off.len().max(1) as f64,
        most: off.get(off.len() * 9 / 10).copied().unwrap_or(0.0),
        invented: 100.0 * invented / without.max(1.0),
    }
}

/// White noise under it, so many decibels down.
fn with_noise(mut sung: Sung, down: f64) -> Sung {
    let power = sung.wave.iter().map(|x| f64::from(x * x)).sum::<f64>() / sung.wave.len() as f64;
    let loud = (3.0 * power).sqrt() * 10f64.powf(-down / 20.0);
    let mut seed = 99u32;
    for x in &mut sung.wave {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *x += (loud * (f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0)) as f32;
    }
    sung
}

#[test]
fn the_pitch_of_a_voice_is_found_all_the_way_up() {
    println!("{:34} missed  gross   fine   9/10  invented", "");
    let any = [65.0, 1_100.0];
    let say = |what: String, m: Marks, limits: [f64; 3]| {
        println!(
            "{what:34} {:5.1} % {:5.2} % {:5.2} {:6.2} ct {:5.1} %",
            m.missed, m.gross, m.fine, m.most, m.invented
        );
        assert!(m.gross <= limits[0], "{what}: {} % gross errors", m.gross);
        assert!(m.fine <= limits[1], "{what}: {} cents out", m.fine);
        assert!(m.missed <= limits[2], "{what}: {} % missed", m.missed);
    };
    for hz_ in [70.0, 98.0, 147.0, 220.0, 330.0, 494.0, 740.0, 1_080.0] {
        for (name, mouth) in [("ah", AH), ("ee", EE), ("oo", OO)] {
            let n = note(hz_);
            let sung = sing(48_000.0, 0.01, &[Part::Vowel(mouth, mouth, 1.0, &|_| n)]);
            say(
                format!("{hz_} Hz, {name}"),
                listen(&sung, any),
                [0.5, 2.0, 2.0],
            );
        }
    }
    for low in [45.0, 57.0, 69.0] {
        let shake = |t: f64| low + 0.7 * (std::f64::consts::TAU * 5.8 * t).sin();
        let glide = |t: f64| low + 12.0 * (0.5 - 0.5 * (std::f64::consts::PI * t).cos());
        let sung = sing(48_000.0, 0.01, &[Part::Vowel(AH, OH, 1.5, &shake)]);
        say(
            format!("vibrato about {low}"),
            listen(&sung, any),
            [0.5, 6.0, 2.0],
        );
        let sung = sing(48_000.0, 0.01, &[Part::Vowel(AH, EE, 1.0, &glide)]);
        say(
            format!("an octave's glide from {low}"),
            listen(&sung, any),
            [1.0, 6.0, 2.0],
        );
    }
    let line = |low: f64| {
        let one = move |_: f64| low;
        let two = move |t: f64| low + 4.0 + 0.3 * (30.0 * t).sin();
        let three = move |t: f64| low + 7.0 - 1.5 * (-t / 0.05).exp();
        let parts = [
            Part::Hiss(6_500.0, 2_500.0, 0.12, 0.5),
            Part::Vowel(AH, EE, 0.4, &one),
            Part::Hiss(2_500.0, 1_500.0, 0.05, 0.6),
            Part::Vowel(EH, OO, 0.5, &two),
            Part::Rest(0.1),
            Part::Hiss(4_000.0, 3_000.0, 0.1, 0.3),
            Part::Vowel(OH, AH, 0.6, &three),
            Part::Rest(0.2),
        ];
        sing(48_000.0, 0.02, &parts)
    };
    for low in [43.0, 55.0, 67.0] {
        say(
            format!("a line from {low}"),
            listen(&line(low), any),
            [1.0, 6.0, 4.0],
        );
        let noisy = with_noise(line(low), 20.0);
        say(
            format!("a line from {low}, 20 dB of noise"),
            listen(&noisy, any),
            [1.0, 8.0, 6.0],
        );
        let noisy = with_noise(line(low), 10.0);
        say(
            format!("a line from {low}, 10 dB of noise"),
            listen(&noisy, any),
            [2.0, 12.0, 25.0],
        );
    }
}

/// The voices above were made for this and could be wrong where the ear is. The
/// speech synth's was not: it sings words, and holds each note where it is.
#[test]
fn another_singer_is_heard_as_well() {
    use applause_dsp::speech::params::param as s;
    use applause_plugin::{BuiltinId, NoteEvent};
    let mut singer = applause_dsp::make(BuiltinId::Speech);
    singer.prepare(48_000.0, 480);
    // It sings, one note at a time, and is steady.
    for (id, to) in [
        (s::MODE, 1.0),
        (s::VOICES, 1.0),
        (s::DRIFT, 0.0),
        (s::VIBRATO, 0.0),
    ] {
        singer.set_param(id, to);
    }
    let tune = [69u8, 72, 71, 67, 57, 64, 52, 45];
    let mut wave = Vec::new();
    for block in 0..tune.len() * 50 {
        let mut notes = Vec::new();
        if block % 50 == 0 {
            let (frame, velocity) = (0, 0.8);
            if let Some(pitch) = (block / 50).checked_sub(1).map(|k| tune[k]) {
                notes.push(NoteEvent::Off { frame, pitch, channel: 0 });
            }
            let pitch = tune[block / 50];
            notes.push(NoteEvent::On {
                frame,
                pitch,
                velocity,
                channel: 0,
            });
        }
        let (mut l, mut r) = ([0.0f32; 480], [0.0f32; 480]);
        singer.process(&mut l, &mut r, &notes);
        wave.extend(l);
    }
    let mut ear = Ear::new(48_000.0, 1_024, 256);
    ear.set_range(65.0, 1_100.0);
    let mut most = [0.0f64; 8];
    for (k, piece) in wave.as_chunks::<256>().0.iter().enumerate() {
        ear.hear((k * 256) as i64, piece);
        let t = ((k + 1) * 256) as i64 - 1_024;
        let heard = if t < 0 { continue } else { ear.listen(t) };
        // Once it has come to the note, and until the next.
        let (n, since) = (t as usize / 24_000, t as usize % 24_000);
        if (11_000..22_000).contains(&since) {
            assert!(heard.voiced, "note {n}, {since} in");
            let off = singing::note(f64::from(heard.hz[1])) - f64::from(tune[n]);
            most[n] = most[n].max(100.0 * off.abs());
        }
    }
    println!("the speech synth, cents out at most: {most:.1?}");
    assert!(most.iter().all(|m| *m < 6.0), "{most:?}");
}
