//! What touches a string is worked out some samples at a time where it can be,
//! and what is heard has to be the same as if it were not.

use crate::strings::course::{Course, Make, Strand, TICK};

/// Two waves of one string or of two, heard by pickups or through a bridge.
fn made(electric: bool, twice: bool) -> Course {
    let mut c = Course::new(48_000.0, 1, 30.0);
    let mut make = Make {
        open: 45.0,
        twice,
        strands: 2,
        join: 0.3,
        electric,
        pickups: [(0.07, 0.6), (0.24, 0.4)],
        magnet: 0.5,
        ..Make::default()
    };
    make.strand[1] = Strand {
        off: 0.07,
        heard: [0.8, 1.1],
        ..make.strand[0]
    };
    c.become_like(&make);
    c
}

#[test]
fn what_touches_a_string_a_few_samples_at_a_time_is_as_if_it_were_one_at_a_time() {
    type Touch = (&'static str, fn(&mut Course));
    let touches: [Touch; 7] = [
        ("a hammer", |c| c.strike(3.0, 0.3, 0.001, 2.5, 0.12)),
        ("a bow", |c| {
            c.bow(0.11);
            c.speed.go(0.2, 500);
            c.force.go(0.5, 500);
        }),
        ("a magnet", |c| {
            c.pluck(0.3, 0.2, 0.0005, 0.1, 1.0);
            c.drive(0.02, 0.01);
        }),
        ("a loudspeaker", |c| {
            c.pluck(0.3, 0.2, 0.0005, 0.1, 1.0);
            c.howl(3.0, 0.02, 0.2, 0.01);
        }),
        ("a bolt", |c| {
            c.bolt(0.6, 0.39);
            c.pluck(0.3, 0.2, 0.0005, 0.1, 1.0);
        }),
        ("a bolt over a pickup", |c| {
            c.bolt(0.6, 0.24);
            c.pluck(0.3, 0.2, 0.0005, 0.1, 1.0);
        }),
        ("a fret", |c| {
            c.wall(0.4, 0.0001, 0.7, 0.2);
            c.pluck(0.8, 0.2, 0.0005, 0.1, 0.5);
        }),
    ];
    for (what, touch) in touches {
        for (electric, twice) in [(false, false), (false, true), (true, false)] {
            let (mut is, mut was) = (made(electric, twice), made(electric, twice));
            was.one_by_one = true;
            let mut loudest = 0.0f32;
            for t in 0..400 {
                let heard = [&mut is, &mut was].map(|c| {
                    match t {
                        0 | 150 => touch(c),
                        60 => c.tune(45.3, 900),
                        90 => c.stop(47.0, true, 0.003),
                        _ => {}
                    }
                    let (mut l, mut r) = ([0.0f32; TICK], [0.0f32; TICK]);
                    let n = [TICK, 37, 5][t % 3];
                    c.render([&mut l[..n], &mut r[..n]]);
                    (l, r)
                });
                loudest = heard[0].0.iter().fold(loudest, |a, x| a.max(x.abs()));
                assert_eq!(heard[0], heard[1], "{what}, {electric} {twice}, at {t}");
            }
            assert!(loudest > 1e-3, "{what}, {electric} {twice}: {loudest}");
        }
    }
}
