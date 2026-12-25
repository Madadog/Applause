//! That they are what they are called: what is known of the sound of each kind,
//! as far as it can be measured.

use super::measure::*;
use super::play::*;
use crate::winds::params::param as p;

/// The first partials of a held note, in dB, and the part of it they are from.
fn partials(name: &str, sets: &[(u32, f32)], key: u8, velocity: f32) -> [f64; 13] {
    let mut s = Song::plain(name, sets);
    let x = s.note(0.0, key, velocity, 1.2).heard(1.2);
    let f = pitch(&x[24_000..56_000], RATE, hertz(key.into()));
    std::array::from_fn(|k| match k {
        0 => 0.0,
        k => db(level(&x[24_000..56_000], RATE, f * k as f64)),
    })
}

/// Where the middle of the power is, in Hz.
fn middle(name: &str, sets: &[(u32, f32)], key: u8, velocity: f32) -> f64 {
    let all = partials(name, sets, key, velocity);
    let (mut a, mut b) = (0.0, 0.0);
    for (k, l) in all.iter().enumerate().skip(1) {
        let power = 10f64.powf(l / 10.0);
        a += power * k as f64 * hertz(key.into());
        b += power;
    }
    a / b
}

#[test]
fn a_clarinet_is_hollow_and_a_saxophone_is_not() {
    let hollow = |name: &str, key: u8| {
        let l = partials(name, &[], key, 0.7);
        l[2].max(l[4]) - 0.5 * (l[1] + l[3])
    };
    assert!(hollow("Clarinet", 55) < -10.0, "{}", hollow("Clarinet", 55));
    assert!(hollow("Alto Saxophone", 55) > -6.0);
    assert!(hollow("Oboe", 62) > -6.0);
}

#[test]
fn a_clarinet_is_less_hollow_higher_up() {
    let even = |key: u8| {
        let l = partials("Clarinet", &[], key, 0.7);
        l[2] - l[1]
    };
    assert!(even(84) > even(52) + 5.0, "{} and {}", even(84), even(52));
}

#[test]
fn a_flute_is_nearly_a_sine_high_up_and_not_low_down() {
    let l = partials("Flute", &[], 91, 0.6);
    assert!(l[2] < l[1] - 12.0 && l[3] < l[1] - 25.0, "{l:?}");
    let l = partials("Flute", &[], 62, 0.8);
    assert!(l[2] > l[1] - 14.0, "{l:?}");
}

#[test]
fn brass_blares_when_it_is_blown_hard_and_a_flugelhorn_less() {
    let more = |name: &str, key: u8| middle(name, &[], key, 1.0) / middle(name, &[], key, 0.2);
    assert!(more("Trumpet", 58) > 1.4, "{}", more("Trumpet", 58));
    assert!(more("Trombone", 46) > 1.4, "{}", more("Trombone", 46));
    assert!(more("Trumpet", 58) > 1.1 * more("Flugelhorn", 58));
}

#[test]
fn an_oboe_is_loud_about_1100_hertz_whatever_it_plays() {
    // With its own hills and without: the note is another every time and the
    // place is the same.
    for key in [60, 64, 67, 71] {
        let with = partials("Oboe", &[], key, 0.7);
        let without = partials("Oboe", &[(p::HILL + 1, 0.0)], key, 0.7);
        let raised = |k: usize| with[k] - without[k];
        let near = |hz: f64| ((hz / hertz(key.into())).round() as usize).clamp(1, 12);
        let here = raised(near(1100.0));
        let above = raised(near(3600.0));
        assert!(here > above + 3.0, "{key}: {here:.1} and {above:.1}");
    }
}

#[test]
fn a_mute_is_quieter_and_every_one_is_another() {
    let mut heard: Vec<[f64; 13]> = Vec::new();
    for mute in 0..crate::winds::bell::MUTES.len() {
        let l = partials("Trumpet", &[(p::MUTE, mute as f32)], 65, 0.8);
        for (other, had) in heard.iter().enumerate() {
            let far = l
                .iter()
                .zip(had)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(far > 3.0, "mutes {mute} and {other}: {far:.1} dB");
        }
        heard.push(l);
    }
    let harmon = middle("Trumpet, Harmon Mute", &[], 65, 0.7);
    assert!(harmon > 1.2 * middle("Trumpet", &[], 65, 0.7), "{harmon}");
}

#[test]
fn a_mute_is_for_a_bell_and_nothing_else_has_one() {
    let with = |name: &str, mute: f32| {
        Song::plain(name, &[(p::MUTE, mute)])
            .note(0.0, 65, 0.7, 0.4)
            .heard(0.5)
    };
    for name in ["Alto Saxophone", "Flute", "Oboe"] {
        assert!(with(name, 3.0) == with(name, 0.0), "{name}");
    }
    assert!(with("Trumpet", 3.0) != with("Trumpet", 0.0));
}

#[test]
fn what_is_low_speaks_in_time() {
    for (name, key) in [
        ("Bassoon", 34),
        ("Contrabassoon", 24),
        ("Baritone Saxophone", 36),
        ("Bass Clarinet", 34),
        ("Tuba", 28),
        ("Trombone", 40),
        ("Bass Flute", 48),
    ] {
        let x = Song::plain(name, &[]).note(0.0, key, 0.8, 1.0).heard(1.0);
        let whole = rms(&x[24_000..43_000]);
        let long = (2.0 * RATE / hertz(key.into())) as usize;
        let speaks = x
            .windows(long)
            .step_by(48)
            .position(|w| rms(w) > 0.5 * whole);
        let ms = speaks.unwrap_or(9999);
        assert!(ms < 140, "{name}: {ms} ms");
    }
}

#[test]
fn a_vibrato_is_as_fast_and_as_wide_as_it_is_set() {
    let sets = [
        (p::VIBRATO, 40.0),
        (p::VIBRATO_RATE, 5.0),
        (p::VIBRATO_WAIT, 0.0),
        (p::VIBRATO_GROW, 0.01),
    ];
    let mut s = Song::plain("Alto Saxophone", &sets);
    s.note(0.0, 69, 0.7, 2.0);
    let mut at = Vec::new();
    s.watched(2.0, 64, |_, s| at.extend(s.playing().first().map(|p| p.2)));
    let at = &at[at.len() / 4..at.len() - 8];
    let (lo, hi) = at
        .iter()
        .fold((f32::MAX, f32::MIN), |a, x| (a.0.min(*x), a.1.max(*x)));
    assert!((hi - lo - 0.8).abs() < 0.1, "{lo} to {hi}");
    let mean = at.iter().sum::<f32>() / at.len() as f32;
    let turns = at
        .windows(2)
        .filter(|w| w[0] < mean && w[1] >= mean)
        .count();
    let seconds = at.len() as f64 * 64.0 / RATE;
    assert!(
        (turns as f64 / seconds - 5.0).abs() < 0.8,
        "{turns} in {seconds}"
    );
}

#[test]
fn a_trombone_slides_between_notes_and_a_clarinet_steps() {
    let between = |name: &str| {
        let mut s = Song::plain(name, &[(p::BELOW, 0.0)]);
        s.marked(0.0, 53, 0.7, 0.55, "")
            .marked(0.5, 57, 0.7, 0.8, "slide");
        let mut n = 0;
        s.watched(1.2, 64, |_, s| {
            let at = s.playing().first().map_or(0.0, |p| p.2);
            let off = (at - at.round()).abs();
            n += usize::from(at > 53.2 && at < 56.8 && off > 0.1);
        });
        n
    };
    assert!(between("Trombone") > 20, "{}", between("Trombone"));
    assert!(between("Clarinet") < 5, "{}", between("Clarinet"));
}
