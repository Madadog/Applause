//! What a pickup makes of a string that moves over it.

use super::measure::*;
use crate::strings::pole::{Field, Pole};

const RATE: f32 = 48_000.0;

/// A string swinging at `hz` as fast as `v`, heard.
fn swing(bend: f32, v: f32, hz: f32) -> Vec<f32> {
    let field = Field::new(bend, 0.24, RATE);
    let mut pole = Pole::default();
    (0..24_000)
        .map(|n| v * (std::f32::consts::TAU * hz * n as f32 / RATE).sin())
        .map(|v| {
            let mut louder = [v];
            pole.hear(&mut louder, 1, &field);
            v * louder[0]
        })
        .collect()
}

#[test]
fn a_wider_swing_has_more_of_its_octave_in_it_and_a_quicker_one_less() {
    let octave = |v, hz: f32| {
        let x = swing(1.0, v, hz);
        let f = f64::from(hz);
        db(level(&x[4_800..], 48_000.0, 2.0 * f) / level(&x[4_800..], 48_000.0, f))
    };
    // Twice as wide is 6 dB more of it, and an octave up 6 dB less.
    assert!((octave(0.04, 100.0) - octave(0.02, 100.0) - 6.0).abs() < 0.5);
    assert!((octave(0.04, 200.0) - octave(0.04, 100.0) + 6.0).abs() < 0.5);
    // A pickup that hears speed alone adds nothing.
    let x = swing(0.0, 0.5, 100.0);
    assert!(level(&x[4_800..], 48_000.0, 200.0) < 1e-4);
}

#[test]
fn no_swing_is_heard_louder_than_the_magnet_lets_it() {
    for v in [1.0, 10.0, 1_000.0] {
        let most = peak(&swing(2.0, v, 40.0)) / v;
        assert!(most < 3.5, "{v}: {most}");
    }
}
