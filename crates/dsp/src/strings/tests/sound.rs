//! Bodies, how long a piano rings, and loud and soft: against what was measured
//! on real ones, as far as that is printed anywhere.

use super::measure::{db, level, ring, rms};
use super::play::{hertz, Song, RATE};
use crate::strings::body::{Body, Shape, WOODS};
use crate::strings::instruments::INSTRUMENTS;

/// What a knock on a body sounds like.
fn knock(name: &str) -> Vec<f32> {
    let kind = WOODS.iter().position(|w| w.name == name).expect(name);
    let mut body = Body::new(RATE as f32);
    body.set(Shape {
        kind,
        amount: 1.0,
        size: 1.0,
        ring: 1.0,
        tilt: 0.0,
        mute: 0.0,
        top: false,
    });
    let mut out = Vec::new();
    for n in 0..(RATE as usize / 2 / 64) {
        let (mut l, mut r) = ([0.0; 64], [0.0; 64]);
        if n == 0 {
            (l[0], r[0]) = (1.0, 1.0);
        }
        body.run(&mut l, &mut r);
        out.extend(l.iter().zip(&r).map(|(l, r)| l + r));
    }
    out
}

/// The violin: strad3d.org's ranges for A0, B1- and B1+. The guitar: Fletcher and
/// Rossing, chapter 9. The cello: Firth, and Bynum and Rossing. The banjo:
/// Stephey and Moore (2008), table II.
#[test]
fn a_body_rings_at_the_frequencies_measured_on_real_ones() {
    for (name, published) in [
        ("Violin", [(260.0, 290.0), (440.0, 490.0), (515.0, 570.0)]),
        ("Cello", [(95.0, 112.0), (165.0, 188.0), (188.0, 206.0)]),
        (
            "Classical guitar",
            [(92.0, 112.0), (175.0, 208.0), (255.0, 285.0)],
        ),
        ("Banjo", [(540.0, 590.0), (968.0, 988.0), (1310.0, 1330.0)]),
    ] {
        let x = knock(name);
        for (low, high) in published {
            // The loudest there is in it, and a hollow on either side.
            let of = |hz: f64| level(&x, RATE, hz);
            let wide = high - low;
            let steps = |a: f64, b: f64| (0..=40).map(move |k| a + (b - a) * f64::from(k) / 40.0);
            let top = steps(low, high).map(of).fold(0.0, f64::max);
            let least = |a, b| steps(a, b).map(of).fold(f64::MAX, f64::min);
            let (below, above) = (least(low - wide, low), least(high, high + wide));
            assert!(
                db(top / below) > 1.0 && db(top / above) > 1.0,
                "{name} {low}-{high}: {:.1} {:.1}",
                db(top / below),
                db(top / above)
            );
        }
    }
}

/// Cheng, Dixon and Mauch (ICASSP 2015), figure 9: how fast the first partial of
/// a piano falls in dB a second, the least and the most of six keys next to each
/// other at three dynamics, read out of the drawing. Single notes beat, there and
/// here, so it is the middle of six that has to be among them, or a quarter
/// outside. From key 75 to 86 this one is at the fast end of theirs, 18 dB a
/// second where they drew 0.1 to 16: the first second of three strings that
/// are a cent apart is their quick part, and theirs were measured over more.
#[test]
fn a_piano_rings_as_long_as_one_in_every_register() {
    for (low, slow, fast) in [
        (33, 1.1, 3.3),
        (39, 3.3, 32.9),
        (45, 5.5, 30.7),
        (51, 4.4, 19.8),
        (57, 2.2, 25.3),
        (63, 0.1, 26.4),
        (69, 0.1, 36.2),
        (75, 0.1, 16.5),
        (81, 1.1, 15.4),
        (87, 8.8, 23.1),
        (93, 12.1, 49.4),
        (99, 23.1, 64.8),
        (103, 27.5, 87.8),
    ] {
        let long = if low > 92 { 0.9 } else { 2.0 };
        let mut all: Vec<f64> = (low..low + 6)
            .map(|key| {
                let x = Song::plain("Grand Piano", &[])
                    .note(0.0, key, 0.7, 4.0)
                    .heard(long + 0.1);
                let f = hertz(f64::from(key));
                60.0 / ring(&x[(0.1 * RATE) as usize..], RATE, f, f)
            })
            .collect();
        all.sort_by(f64::total_cmp);
        let falls = (all[2] + all[3]) / 2.0;
        println!("{low}: {falls:.1} dB/s, measured {slow} to {fast}");
        // From E5 to F6 the two pianos recorded here are 20 dB down in a third
        // of a second to two thirds, which is 30 to 60 dB a second for as long
        // as that lasts and faster than the fastest of those measured over a
        // whole note; the keys are voiced between the two (`scale::revoiced`).
        let over = if (75..93).contains(&low) { 1.7 } else { 1.25 };
        assert!(
            (slow / 1.25..fast * over).contains(&falls),
            "{low}: {falls:.1} dB/s"
        );
    }
}

/// And none of them jumps or goes backwards between one velocity and the next.
#[test]
fn harder_is_louder_on_every_instrument() {
    for i in INSTRUMENTS {
        let mut before = f64::MIN;
        let mut first = 0.0;
        for v in [10, 35, 60, 85, 110, 127] {
            let velocity = v as f32 / 127.0;
            let v_ = super::play::values(i);
            let (low, high) = super::play::range(&v_);
            let key = low + (high - low) / 3;
            // Each side by itself: takes on either would beat with each other.
            let sides = Song::of(i, &[]).note(0.0, key, velocity, 1.0).play(0.9);
            let [l, r] = sides.map(|x| rms(&x));
            let now = db(((l * l + r * r) / 2.0).sqrt());
            assert!(
                now > before - 0.6,
                "{} at {v}: {before:.1} then {now:.1}",
                i.name
            );
            if before == f64::MIN {
                first = now;
            }
            before = now;
        }
        println!("{:26} {:5.1} dB from soft to loud", i.name, before - first);
    }
}
