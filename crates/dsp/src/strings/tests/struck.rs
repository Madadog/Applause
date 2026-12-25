//! Hammers, against what has been measured on pianos.

use crate::strings::course::{Course, Make};

/// Seconds a hammer touches the string for.
fn touches(pitch: f32, speed: f32, weight: f32, contact: f32, power: f32) -> f32 {
    let rate = 96_000.0;
    let mut c = Course::new(rate, 1, 20.0);
    c.become_like(&Make {
        rate,
        open: pitch,
        stiff: 3e-4,
        ring: 10.0,
        high: 1.0,
        sections: 4,
        ..Make::default()
    });
    c.stop(pitch, false, 0.0);
    c.strike(speed, weight, contact, power, 0.12);
    let mut n = 0;
    while c.struck() && n < 96_000 {
        c.render([&mut [0.0], &mut [0.0]]);
        n += 1;
    }
    n as f32 / rate as f32
}

#[test]
fn a_felt_hammer_stays_on_the_string_for_as_long_as_on_a_piano() {
    // The hammers and strings of Chaigne and Askenfelt (1994, table I), and what
    // Askenfelt and Jansson (1990) saw: around 4 ms at C2, 2 at C4 and under 1 at
    // C7, and less the harder it is played.
    let notes = [
        (36.0, 0.14, 0.0011, 2.8..4.6),
        (60.0, 0.75, 0.000_75, 1.8..2.9),
        (96.0, 4.7, 0.000_45, 0.5..1.2),
    ];
    for (pitch, weight, contact, real) in notes {
        let mut last = f32::MAX;
        for speed in [0.1, 0.25, 0.5, 1.0] {
            let ms = 1000.0 * touches(pitch, speed, weight, contact, 2.5);
            assert!(real.contains(&ms), "{pitch} at {speed}: {ms} ms");
            assert!(ms < last, "{pitch}: harder is not shorter");
            last = ms;
        }
    }
}
