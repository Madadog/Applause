//! The room: how long each rings, that it says where a player sits, and that
//! it is quiet when it has finished.

use super::measure::*;
use super::play::*;
use crate::strings::params::param as p;
use crate::strings::room::{Room, Shape, ROOMS};

fn shape(kind: usize) -> Shape {
    Shape {
        kind,
        amount: 0.35,
        ring: 1.0,
        far: 0.1,
    }
}

/// A click on one side or both, and what comes back for so many seconds.
fn clap(kind: usize, sides: [f32; 2], seconds: f64, rate: f32) -> [Vec<f32>; 2] {
    let mut room = Room::new(rate);
    room.set(shape(kind));
    let n = (seconds * f64::from(rate)) as usize;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    (l[0], r[0]) = (sides[0], sides[1]);
    for (l, r) in l.chunks_mut(32).zip(r.chunks_mut(32)) {
        room.run(l, r);
    }
    [l, r]
}

/// Seconds until what is left of `x` is 60 dB under all of it, from how it
/// falls between 5 and 25 dB under (Schroeder 1965).
fn rings(x: &[f32], rate: f64) -> f64 {
    let mut left = 0.0f64;
    let after: Vec<f64> = x
        .iter()
        .rev()
        .map(|v| {
            left += f64::from(*v).powi(2);
            left
        })
        .collect();
    let all = left;
    let under = |d: f64| {
        after
            .iter()
            .rev()
            .position(|e| 10.0 * (e / all).log10() < -d)
    };
    let (a, b) = (under(5.0).unwrap(), under(25.0).unwrap());
    3.0 * (b - a) as f64 / rate
}

#[test]
fn each_room_rings_as_long_as_one_of_its_size() {
    // A booth is dead in a fifth of a second, and a hall takes two.
    let wants = [(0.08, 0.25), (0.2, 0.6), (0.5, 1.3), (1.2, 2.6)];
    let mut last = 0.0;
    for (kind, (least, most)) in (1..ROOMS.len()).zip(wants) {
        let [l, _] = clap(kind, [1.0, 1.0], 5.0, 48_000.0);
        // Without the click itself.
        let t = rings(&l[1..], 48_000.0);
        assert!((least..most).contains(&t), "{}: {t:.2} s", ROOMS[kind].name);
        assert!(t > last);
        last = t;
    }
}

#[test]
fn whoever_sits_on_the_left_is_echoed_from_the_left_first() {
    for kind in 1..ROOMS.len() {
        let [l, r] = clap(kind, [1.0, 0.0], 0.5, 48_000.0);
        let first = |x: &[f32]| x[1..].iter().position(|v| v.abs() > 1e-4).unwrap();
        assert!(first(&l) < first(&r), "{}", ROOMS[kind].name);
        // And the other way round, to the sample.
        let [a, b] = clap(kind, [0.0, 1.0], 0.5, 48_000.0);
        assert_eq!(first(&b), first(&l));
        assert_eq!(first(&a), first(&r));
        // What is in the middle is echoed alike on both sides at first.
        let [a, b] = clap(kind, [1.0, 1.0], 0.5, 48_000.0);
        assert_eq!(first(&a), first(&b));
    }
}

#[test]
fn a_room_is_not_another_loudness_and_no_room_is_nothing_at_all() {
    let mut hiss = crate::strings::touch::Hiss(7);
    let noise: Vec<f32> = (0..96_000).map(|_| 0.1 * hiss.draw()).collect();
    for kind in 0..ROOMS.len() {
        let mut room = Room::new(48_000.0);
        room.set(shape(kind));
        let (mut l, mut r) = (noise.clone(), noise.clone());
        for (l, r) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            room.run(l, r);
        }
        let by = db(rms(&l[48_000..]) / rms(&noise[48_000..]));
        match kind {
            0 => assert_eq!(l, noise),
            _ => assert!(
                (-2.5..2.5).contains(&by),
                "{}: {by:.1} dB",
                ROOMS[kind].name
            ),
        }
        assert!(db(rms(&r[48_000..]) / rms(&l[48_000..])).abs() < 1.5);
    }
}

#[test]
fn a_room_finishes_and_is_then_not_there() {
    for kind in 1..ROOMS.len() {
        let mut room = Room::new(48_000.0);
        room.set(shape(kind));
        let mut heard = 0;
        for n in 0..(8 * 48_000 / 32) {
            let (mut l, mut r) = ([0.0f32; 32], [0.0f32; 32]);
            if n == 0 {
                (l[0], r[3]) = (1.0, -1.0);
            }
            let rang = room.rings();
            room.run(&mut l, &mut r);
            if l.iter().chain(&r).any(|x| *x != 0.0) {
                heard = n;
                assert!(rang || n == 0, "{kind} {n}");
            }
        }
        assert!(!room.rings());
        let seconds = heard as f32 * 32.0 / 48_000.0;
        assert!(
            seconds > ROOMS[kind].ring_low() && seconds < 4.0,
            "{seconds}"
        );
    }
}

#[test]
fn a_room_at_any_rate_and_setting_and_a_block_of_any_length() {
    let mut hiss = crate::strings::touch::Hiss(11);
    for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0, 400_000.0] {
        let mut room = Room::new(rate);
        for round in 0..40 {
            let ends = |x: f32| [0.0, 1.0, x][round % 3];
            room.set(Shape {
                kind: round % (ROOMS.len() + 1),
                amount: ends(0.5 + 0.5 * hiss.draw()),
                ring: [0.3, 3.0, 1.0, 0.0, 100.0][round % 5],
                far: ends(0.5 + 0.5 * hiss.draw()),
            });
            let n = [1, 2, 31, 32, 33, 480, 4096][round % 7];
            let mut l: Vec<f32> = (0..n).map(|_| hiss.draw()).collect();
            let mut r: Vec<f32> = (0..n).map(|_| hiss.draw()).collect();
            room.run(&mut l, &mut r);
            let top = peak(&l).max(peak(&r));
            assert!(top.is_finite() && top < 30.0, "{rate} {round}: {top}");
        }
    }
}

#[test]
fn a_short_note_in_a_hall_is_heard_after_it_and_then_nothing_is() {
    let play = |room: f32| {
        Song::plain("Ukulele", &[(p::ROOM, room), (p::ROOM_AMOUNT, 50.0)])
            .marked(0.0, 67, 0.9, 0.05, "dead")
            .play(9.0)
    };
    let (dry, hall) = (play(0.0), play(4.0));
    let at = |x: &[Vec<f32>; 2], from: f64, to: f64| {
        rms(&x[0][(from * RATE) as usize..(to * RATE) as usize])
    };
    // A dead note is over in a quarter of a second, and the hall is not.
    assert!(at(&dry, 0.7, 1.2) < 1e-4 * at(&dry, 0.0, 0.1));
    assert!(at(&hall, 0.7, 1.2) > 3e-3 * at(&hall, 0.0, 0.1));
    assert!(hall[0][(8.0 * RATE) as usize..].iter().all(|x| *x == 0.0));
    assert!(hall[1][(8.0 * RATE) as usize..].iter().all(|x| *x == 0.0));
}

/// `cargo test -p applause-dsp --lib what_a_room_costs -- --ignored --nocapture`:
/// 0.17 % of a core at 48 kHz, whichever room, and nothing when it is off or
/// has finished.
#[test]
#[ignore = "a measurement"]
fn what_a_room_costs() {
    let mut hiss = crate::strings::touch::Hiss(3);
    let noise: Vec<f32> = (0..48_000).map(|_| 0.1 * hiss.draw()).collect();
    for kind in 0..ROOMS.len() {
        let mut room = Room::new(48_000.0);
        room.set(shape(kind));
        let mut best = f64::MAX;
        for _ in 0..30 {
            let (mut l, mut r) = (noise.clone(), noise.clone());
            let began = std::time::Instant::now();
            for (l, r) in l.chunks_mut(32).zip(r.chunks_mut(32)) {
                room.run(l, r);
            }
            best = best.min(began.elapsed().as_secs_f64());
            std::hint::black_box((&l, &r));
        }
        println!("{}: {:.3} % of a core", ROOMS[kind].name, 100.0 * best);
    }
}

/// How far the pitches a room is still ringing on, half a second after a click,
/// stand out of all there are from 100 to 500 Hz: the loudest twentieth against
/// the mean, in dB. Where so many share each pitch that how they add up is
/// chance, it is 1 + ln 20 times the mean: 6.0 dB.
fn picks(kind: usize) -> f64 {
    let [l, _] = clap(kind, [1.0, 0.6], 2.0, 48_000.0);
    let tail = &l[24_000..];
    let power = |hz: f64| {
        let w = std::f64::consts::TAU * hz / 48_000.0;
        let (mut a, mut b) = (0.0, 0.0);
        for (n, y) in tail.iter().enumerate() {
            let at = n as f64 / tail.len() as f64;
            let y = f64::from(*y) * (std::f64::consts::PI * at).sin();
            a += y * (w * n as f64).cos();
            b += y * (w * n as f64).sin();
        }
        a * a + b * b
    };
    let mut all: Vec<f64> = (0..400).map(|k| power(100.0 + f64::from(k))).collect();
    all.sort_by(|a, b| b.total_cmp(a));
    let mean = all.iter().sum::<f64>() / 400.0;
    10.0 * (all[..20].iter().sum::<f64>() / 20.0 / mean).log10()
}

#[test]
fn the_large_rooms_have_no_pitches_of_their_own() {
    let was = picks(4);
    for kind in [5, 6] {
        let now = picks(kind);
        println!("{}: {now:.1} dB, and the hall {was:.1}", ROOMS[kind].name);
        assert!(now < 8.5 && now < was - 2.0, "{now:.1} against {was:.1}");
    }
}

#[test]
fn the_large_rooms_ring_as_long_as_they_say_and_are_quiet_afterwards() {
    // Of all of a click, whose highs are gone sooner, and there are more of them
    // at a higher rate: so less than the lows are said to take.
    for (kind, (least, most)) in [(5, (0.7, 1.4)), (6, (1.1, 2.3))] {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let [l, _] = clap(kind, [1.0, 1.0], 5.0, rate);
            let t = rings(&l[1..], f64::from(rate));
            println!("{} at {rate}: {t:.2} s", ROOMS[kind].name);
            assert!((least..most).contains(&t), "{t:.2} s");
            assert!(l[(4.5 * rate) as usize..].iter().all(|x| x.abs() < 1e-3));
        }
    }
}
