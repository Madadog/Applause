//! What a pluck puts into a string.

use super::measure::*;
use super::play::*;
use crate::strings::params::param as p;

#[test]
fn a_string_plucked_at_a_fraction_of_its_length_has_every_so_manyth_partial_missing() {
    for (place, missing) in [(50.0, 2), (100.0 / 3.0, 3), (25.0, 4), (20.0, 5), (12.5, 8)] {
        let x = Song::plain(
            "Nylon Guitar",
            &[(p::PLACE, place), (p::TOOL, 3.0), (p::HIGHS, 8.0)],
        )
        .note(0.0, 45, 0.8, 2.0)
        .heard(0.5);
        let f = hertz(45.0);
        let at = |n: usize| {
            let w = f * n as f64;
            db(level(
                &x[2_400..],
                RATE,
                partial(&x[2_400..], RATE, w, 30.0),
            ))
        };
        for n in 1..=2 * missing {
            let gone = n % missing == 0;
            // What the sum of a triangle says, for a string let go of at once.
            let sine = (std::f64::consts::PI * n as f64 * f64::from(place) / 100.0).sin();
            let first = (std::f64::consts::PI * f64::from(place) / 100.0).sin();
            let says = 20.0 * (sine.abs() / first / n as f64).max(1e-4).log10();
            let has = at(n) - at(1);
            match gone {
                true => assert!(has < -60.0, "{place}%: partial {n} is there: {has:.0}"),
                // A quill is not a point, and no partial stays as it was.
                false => assert!(
                    (has - says).abs() < 4.0,
                    "{place}% {n}: {has:.1}, {says:.1}"
                ),
            }
        }
    }
}

/// How much of it is above 2 kHz, in dB.
pub fn bright(x: &[f32]) -> f64 {
    let d: Vec<f32> = x.windows(3).map(|w| w[0] - 2.0 * w[1] + w[2]).collect();
    db(rms(&d) / rms(x))
}

#[test]
fn harder_is_brighter_and_so_is_nearer_the_bridge_and_a_harder_thing() {
    let play = |sets: &[(u32, f32)], velocity| {
        let mut s = Song::plain("Steel Guitar", sets);
        bright(&s.note(0.0, 50, velocity, 2.0).heard(0.4))
    };
    let usual = play(&[], 0.6);
    assert!(play(&[], 1.0) > usual + 1.0);
    assert!(play(&[], 0.2) < usual - 1.0);
    assert!(play(&[(p::PLACE, 5.0)], 0.6) > usual + 3.0);
    assert!(play(&[(p::PLACE, 40.0)], 0.6) < usual);
    // Quill, pick, nail, fingertip, thumb.
    let things = [3.0, 2.0, 1.0, 0.0, 4.0].map(|t| play(&[(p::TOOL, t)], 0.6));
    assert!(things.is_sorted_by(|a, b| a > b), "{things:?}");
}

#[test]
fn nothing_stays_at_the_bridge_when_a_string_is_plucked() {
    // No body, no pickup: what there is, is the string.
    for (name, place) in [
        ("Nylon Guitar", 4.0),
        ("Nylon Guitar", 50.0),
        ("Violin", 8.0),
    ] {
        let x = Song::plain(name, &[(p::PLACE, place)])
            .note(0.0, 57, 0.8, 1.0)
            .heard(1.0);
        let mean = x[9_600..].iter().sum::<f32>() / (x.len() - 9_600) as f32;
        assert!(mean.abs() < 0.01 * peak(&x), "{name}: {mean}");
    }
}

#[test]
fn the_highs_of_every_plucked_string_die_first() {
    for name in [
        "Nylon Guitar",
        "Steel Guitar",
        "Harp",
        "Koto",
        "Harpsichord",
    ] {
        let x = Song::plain(name, &[]).note(0.0, 57, 0.9, 4.0).heard(2.0);
        let x = &x[4_800..];
        let f = hertz(57.0);
        let (low, high) = (ring(x, RATE, f, f), ring(&x[..24_000], RATE, 9.0 * f, f));
        assert!(high < 0.6 * low, "{name}: {low:.1} s and {high:.1} s");
    }
}

/// How loud every fret of every string of `name` is in a body of `kind`, in
/// dB, beside what its neighbours say it should be: the middle one of the
/// seven around it. A string by itself, so that a note is on the string it is
/// asked on.
pub fn frets(name: &str, top: f32, frets: u8) -> Vec<(f32, u8, f64, f64)> {
    let v = values(named(name));
    let open = v.strings();
    let mut all = Vec::new();
    for string in 0..open.n {
        let mut sets = vec![
            (p::TOP, top),
            (p::HUMAN, 0.0),
            (p::SYMPATHY, 0.0),
            (p::STRING, open.open[string]),
        ];
        sets.extend((1..12).map(|n| (p::STRING + n, 0.0)));
        let loud: Vec<f64> = (0..=frets)
            .map(|fret| {
                let key = open.open[string] as u8 + fret;
                let x = Song::of(named(name), &sets).note(0.0, key, 0.7, 1.0).heard(0.7);
                db(rms(&x[(0.02 * RATE) as usize..]))
            })
            .collect();
        for fret in 0..loud.len() {
            let (a, b) = (fret.saturating_sub(3), (fret + 4).min(loud.len()));
            let mut near = loud[a..b].to_vec();
            near.sort_by(f64::total_cmp);
            let middle = near[near.len() / 2];
            all.push((open.open[string], fret as u8, loud[fret], loud[fret] - middle));
        }
    }
    all
}

/// The instruments whose tops ring, how many frets each is played over, and
/// how many dB no fret of it is from its neighbours.
const BOXES: [(&str, u8, f64); 9] = [
    ("Nylon Guitar", 19, 2.5),
    ("Steel Guitar", 19, 2.5),
    ("Lute", 12, 2.7),
    ("Oud", 12, 3.8),
    ("Bluegrass Banjo", 19, 2.5),
    ("Mandolin", 17, 2.5),
    ("Ukulele", 15, 3.5),
    ("Pipa", 19, 2.5),
    // Its lowest string buzzes on the neck, and not at every fret alike.
    ("Shamisen", 17, 4.5),
];

fn furthest(all: &[(f32, u8, f64, f64)]) -> (f64, f64) {
    let worst = all.iter().map(|f| f.3.abs()).fold(0.0, f64::max);
    let rms = (all.iter().map(|f| f.3 * f.3).sum::<f64>() / all.len() as f64).sqrt();
    (worst, rms)
}

/// `cargo test -p applause-dsp --lib every_fret -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn every_fret_of_every_string_said() {
    for (name, most, _) in BOXES {
        for top in [0.0, 1.0] {
            let all = frets(name, top, most);
            let (worst, rms) = furthest(&all);
            println!("{name}, top {top}: the furthest out {worst:.1} dB, {rms:.2} as a rule");
            for string in all.chunks(most as usize + 1).filter(|_| top > 0.0) {
                let row: Vec<String> = string.iter().map(|f| format!("{:+.1}", f.3)).collect();
                println!("  {:4.0} ({:5.1} dB): {}", string[0].0, string[0].2, row.join(" "));
            }
        }
    }
}

/// No note of a guitar is a wolf: every fret of every string is as loud as
/// the frets around it, to within what nobody hears as one note sticking out.
/// With a few modes and no more, as it was, a fret of the nylon guitar was
/// 5.3 dB out and one of the steel 8.8.
#[test]
fn no_fret_of_a_box_whose_top_rings_sticks_out() {
    for (name, most, limit) in BOXES {
        let (worst, rms) = furthest(&frets(name, 1.0, most));
        assert!(worst < limit && rms < 1.0, "{name}: {worst:.1} dB, {rms:.2}");
    }
    let (worst, _) = furthest(&frets("Steel Guitar", 0.0, 19));
    assert!(worst > 5.0, "as it was: {worst:.1}");
}
