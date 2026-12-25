//! A string with something fixed to it stays a string, however stiff it is and
//! however far it is bent.

use super::measure::*;
use super::play::*;
use crate::strings::params::param as p;

/// How loud a note gets in 0.4 seconds when the wheel has it bent up by `bend`
/// semitones from the start. An electromagnet drives it, so it may swell, to a
/// tenth or three; one that grew was over a thousand by then.
fn bent(rate: f64, bend: f32, sets: &[(u32, f32)], key: u8) -> f32 {
    let wheel = [(p::WHEEL, 5.0), (p::BEND_RANGE, bend), (p::VOLUME, 0.0)];
    let sets = [&wheel, sets].concat();
    let mut s = Song::of(named("Everlasting Guitar"), &sets).at_rate(rate);
    s.cc(0.3, 1, 127).note(0.7, key, 0.927_854_54, 0.45);
    let [l, _] = s.play(1.1);
    peak(&l)
}

/// Louder than this is not a string.
const MOST: f32 = 1.0;

#[test]
fn a_stiff_bolted_string_does_not_grow_when_it_is_bent() {
    // What was thrown when this was found, and as much of it as it takes.
    let sets = [
        (p::HIGHS, 6.277_883_5),
        (p::STIFF, 129.267_91),
        (p::GIVE, 0.0),
        (p::BOLT, 13.724_762),
    ];
    let most = bent(96_000.0, 2.0, &sets, 36);
    assert!(most < MOST, "{most}");
}

#[test]
fn nor_does_one_of_any_stiffness_anywhere() {
    let mut grown = Vec::new();
    let mut tried = 0;
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        for (stiff, by_key) in [
            (1.0, 0.0),
            (20.0, -300.0),
            (129.0, -204.0),
            (200.0, 0.0),
            (200.0, 300.0),
        ] {
            for (bolt, at) in [
                (0.0, 14.0),
                (13.7, 14.0),
                (13.7, 40.0),
                (50.0, 5.0),
                (100.0, 30.0),
            ] {
                for (bend, key) in [
                    (0.0, 41),
                    (1.0, 64),
                    (2.0, 36),
                    (5.0, 47),
                    (12.0, 43),
                    (24.0, 41),
                ] {
                    let sets = [
                        (p::STIFF, stiff),
                        (p::STIFF_KEY, by_key),
                        (p::BOLT, bolt),
                        (p::BOLT_PLACE, at),
                        (p::RING, 20.0),
                        (p::HIGHS, 8.0),
                        (p::GIVE, 0.0),
                    ];
                    let most = bent(rate, bend, &sets, key);
                    tried += 1;
                    // Not a number is not less either.
                    if !matches!(most.partial_cmp(&MOST), Some(std::cmp::Ordering::Less)) {
                        grown.push(format!(
                            "{rate} {stiff} {by_key}, bolt {bolt} {at}, {bend} {key}: {most:.1e}"
                        ));
                    }
                }
            }
        }
    }
    assert!(
        grown.is_empty(),
        "{} of {tried} grow: {:#?}",
        grown.len(),
        &grown[..grown.len().min(12)]
    );
}
