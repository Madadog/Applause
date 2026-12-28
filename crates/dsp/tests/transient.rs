//! **The transient shaper**, measured: that it goes by how a sound moves and not
//! by how loud it is, that it is on time, and that what does not move is let be.

use applause_dsp_shared as _;

mod measure;

use applause_dsp::effects::transient::{Transient as T, WIDTH};
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

const TAU: f32 = std::f32::consts::TAU;

fn shaper(sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Transient, sets)
}

/// `x` on both sides through it, and the left of what comes out.
fn through(sets: &[(u32, f32)], x: &[f32]) -> Vec<f32> {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    play(&mut *shaper(sets), &mut l, &mut r);
    l
}

/// Hits of `hz`, one every half a second, that are gone 60 dB in `long` seconds.
fn hits(hz: f32, long: f32, level: f32, n: usize) -> Vec<f32> {
    let one = |k: usize| {
        let t = (k % 24_000) as f32 / RATE;
        level * (TAU * hz * t).cos() * 10f32.powf(-3.0 * t / long) * (t * 2_000.0).min(1.0)
    };
    (0..n).map(one).collect()
}

/// The loudest of `x` in a stretch of 5 ms, `ms` after sample `from`.
fn level(x: &[f32], from: usize, ms: usize) -> f32 {
    db(peak(&x[from + ms * 48..from + ms * 48 + 240]))
}

#[test]
fn with_its_knobs_in_the_middle_it_is_not_there_to_the_bit() {
    let x = hits(120.0, 0.3, 0.7, 48_000);
    let (mut l, mut r) = (x.clone(), noise(48_000, 0.4));
    let y = r.clone();
    let mut p = shaper(&[]);
    assert_eq!(p.latency(), 0);
    play(&mut *p, &mut l, &mut r);
    assert!(l == x && r == y);
    // In two it is as loud everywhere, and only its phase is turned.
    let hz: Vec<f32> = (0..50).map(|k| 25.0 * 1.14f32.powi(k)).collect();
    let is = response(&mut *shaper(&[(T::WORKS_ON, 1.0), (T::MIX, 50.0)]), &hz);
    let worst = is.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(worst < 0.01, "{worst}");
}

#[test]
fn a_beginning_and_a_dying_away_are_turned_each_by_its_own_knob() {
    let x = hits(400.0, 0.4, 0.3, 96_000);
    let of = |sets: &[(u32, f32)]| {
        let y = through(sets, &x);
        [1, 150, 250].map(|ms| level(&y, 72_000, ms) - level(&x, 72_000, ms))
    };
    for much in [-12.0, 12.0] {
        let (attack, sustain) = (of(&[(T::ATTACK, much)]), of(&[(T::SUSTAIN, much)]));
        println!("{much:+} dB: attack {attack:+.1?}, sustain {sustain:+.1?} at 1, 150, 250 ms");
        let near = |is: f32, want: f32| (is - want).abs() < 1.5;
        assert!(near(attack[0], much) && near(attack[1], 0.0) && near(attack[2], 0.0));
        assert!(sustain[0].abs() < 2.0 && near(sustain[2], much));
    }
}

#[test]
fn a_soft_hit_is_shaped_like_a_hard_one() {
    let sets = [(T::ATTACK, 9.0), (T::SUSTAIN, -14.0), (T::QUIET, -90.0)];
    let hard = through(&sets, &hits(200.0, 0.2, 0.9, 48_000));
    for down in [6.0, 23.0, 41.0] {
        let part = 10f32.powf(-down / 20.0);
        let soft = through(&sets, &hits(200.0, 0.2, 0.9 * part, 48_000));
        let off = hard.iter().zip(&soft);
        let off = off.fold(0.0f32, |m, (a, b)| m.max((a * part - b).abs()));
        println!(
            "{down} dB softer: the same to {:.0} dB",
            db(off / (0.9 * part))
        );
        // Under a tenth of a decibel, although the last of them gets down to
        // where it is let be.
        assert!(off < 1e-2 * part, "{down}: {off}");
    }
}

#[test]
fn a_steady_note_is_not_touched() {
    for hz in [45.0, 50.0, 1_000.0] {
        let x = tone(hz, 0.5, 96_000);
        for apart in [0.0, 1.0] {
            let sets = [
                (T::ATTACK, 18.0),
                (T::SUSTAIN, 18.0),
                (T::HIGH_ATTACK, -18.0),
                (T::HIGH_SUSTAIN, 18.0),
                (T::SENSITIVITY, 100.0),
                (T::WORKS_ON, apart),
            ];
            let y = &through(&sets, &x)[48_000..];
            let over: f32 = (2..9).map(|k| at(y, hz * k as f32).powi(2)).sum();
            let (gain, bent) = (db(at(y, hz) / 0.5), over.sqrt() / at(y, hz));
            println!(
                "{hz} Hz, {apart}: {gain:+.3} dB, {:.5} % bent",
                bent * 100.0
            );
            assert!(gain.abs() < 0.05 && bent < 1e-4, "{hz}: {gain}, {bent}");
        }
    }
}

#[test]
fn low_and_high_are_turned_apart_and_it_can_listen_to_one_of_them() {
    let low = hits(60.0, 0.3, 0.4, 96_000);
    let high: Vec<f32> = hits(5_000.0, 0.3, 0.2, 108_000)[12_000..].to_vec();
    let x: Vec<f32> = low.iter().zip(&high).map(|(a, b)| a + b).collect();
    let turned = |sets: &[(u32, f32)]| {
        let y = through(sets, &x);
        // Of the high ones, which begin between the low ones, and the low.
        [60_000, 72_000].map(|k| level(&y, k, 1) - level(&x, k, 1))
    };
    let apart = turned(&[(T::WORKS_ON, 1.0), (T::HIGH_ATTACK, 12.0)]);
    println!("high attack in two: {apart:+.1?}");
    assert!(apart[0] > 8.0 && apart[1].abs() < 3.0);
    let ears = turned(&[(T::ATTACK, 12.0), (T::LISTENS_TO, 200.0)]);
    println!("listening to what is low: {ears:+.1?}");
    assert!(ears[0].abs() < 1.5 && ears[1] > 8.0);
}

#[test]
fn both_sides_are_turned_together() {
    let x = hits(300.0, 0.3, 0.5, 48_000);
    let (mut l, mut r) = (x.clone(), noise(48_000, 0.05));
    let y = r.clone();
    let mut p = shaper(&[(T::ATTACK, 12.0), (T::SUSTAIN, -12.0)]);
    play(&mut *p, &mut l, &mut r);
    for k in (0..48_000).filter(|k| x[*k].abs() > 1e-3 && y[*k].abs() > 1e-3) {
        let off = db(l[k] / x[k]) - db(r[k] / y[k]);
        assert!(off.abs() < 1e-2, "{k}: {off}");
    }
}

#[test]
fn what_it_makes_too_loud_can_be_clipped() {
    let x = hits(200.0, 0.3, 0.9, 48_000);
    let sets = [(T::ATTACK, 18.0), (T::CLIP, 1.0), (T::CLIP_AT, -3.0)];
    let y = through(&sets, &x);
    assert!(peak(&y) <= 10f32.powf(-3.0 / 20.0) + 1e-6, "{}", peak(&y));
    assert!(peak(&through(&sets[..1], &x)) > 2.0);
    // And what is not near it is let be.
    let soft = hits(200.0, 0.3, 0.3, 48_000);
    assert!(through(&sets[1..], &soft) == soft);
}

#[test]
fn a_clean_clip_is_four_samples_late_and_a_little_over() {
    let x = hits(200.0, 0.3, 0.9, 48_000);
    let sets = [
        (T::CLIP, 1.0),
        (T::CLIP_AT, -3.0),
        (T::CLEAN, 1.0),
        (T::ATTACK, 18.0),
    ];
    // Only the one that is clean is late, and whether it clips is not asked.
    for (sets, late) in [(&sets[..2], 0), (&sets[..3], 4), (&sets[2..3], 4)] {
        let p = shaper(sets);
        assert_eq!((p.latency(), p.settled()), (late, Some(T::CLEAN)));
    }
    // Without what would fold back a flat top is not quite flat.
    let top = db(peak(&through(&sets, &x)));
    println!("clipped at -3 dB: {top:.2} dB");
    assert!(top < -3.0 + 0.2, "{top}");
    // And what is not near it is only late.
    let soft = hits(200.0, 0.3, 0.3, 48_000);
    assert!(through(&sets[..3], &soft)[4..] == soft[..47_996]);
}

#[test]
fn what_is_clipped_clean_folds_nothing_back() {
    for (hz, folds) in [
        (5_000.0, [13_000.0, 3_000.0]),
        (7_000.0, [13_000.0, 1_000.0]),
        (10_000.0, [2_000.0, 8_000.0]),
    ] {
        // 6 dB over.
        let x = tone(hz, 1.0, 96_000);
        let back = |y: &[f32]| {
            let y = &y[48_000..];
            let worst = folds.iter().fold(0.0f32, |m, f| m.max(at(y, *f)));
            db(worst) - db(at(y, hz))
        };
        let sets = [(T::CLIP, 1.0), (T::CLIP_AT, -6.0), (T::CLEAN, 1.0)];
        let (rough, clean) = (back(&through(&sets[..2], &x)), back(&through(&sets, &x)));
        println!("{hz} Hz, 6 dB over: {rough:.0} dB, clean {clean:.0} dB");
        assert!(rough > -40.0 && clean < -75.0, "{hz}: {rough}, {clean}");
    }
}

#[test]
fn how_late_it_is_does_not_change_while_it_plays() {
    let x = hits(200.0, 0.3, 0.9, 48_000);
    let of = |clean: f32, turned: Option<f32>| {
        let mut p = shaper(&[(T::CLIP, 1.0), (T::CLIP_AT, -6.0), (T::CLEAN, clean)]);
        let (mut l, mut r) = (x.clone(), x.clone());
        play(&mut *p, &mut l[..256], &mut r[..256]);
        let was = p.latency();
        if let Some(to) = turned {
            p.turn(T::CLEAN, to);
        }
        play(&mut *p, &mut l[256..], &mut r[256..]);
        assert_eq!(p.latency(), was);
        l
    };
    // It is made anew when this one moves, and until then it goes on as it was.
    for clean in [0.0, 1.0] {
        assert!(of(clean, Some(1.0 - clean)) == of(clean, None));
    }
    // Clipping is turned on and off like anything else.
    let soft = hits(200.0, 0.3, 0.3, 48_000);
    let mut p = shaper(&[(T::CLIP, 1.0), (T::CLEAN, 1.0)]);
    let (mut l, mut r) = (soft.clone(), soft.clone());
    play(&mut *p, &mut l[..256], &mut r[..256]);
    p.turn(T::CLIP, 0.0);
    play(&mut *p, &mut l[256..], &mut r[256..]);
    assert_eq!(p.latency(), 4);
    assert!(l[4..] == soft[..47_996]);
}

#[test]
fn a_block_of_any_size_is_the_same_sound() {
    let mut x = hits(90.0, 0.2, 0.8, 72_000);
    x[40_100..60_000].fill(0.0);
    let y: Vec<f32> = x
        .iter()
        .zip(noise(72_000, 0.2))
        .map(|(x, n)| x * (0.5 + n))
        .collect();
    let run = |clip: [f32; 2], sizes: &[usize]| {
        let mut p = shaper(&[
            (T::ATTACK, 9.0),
            (T::SUSTAIN, 8.0),
            (T::LINK, 30.0),
            (T::SUSTAIN_MS, 40.0),
            (T::CLIP, clip[0]),
            (T::CLEAN, clip[1]),
        ]);
        let (mut l, mut r) = (x.clone(), y.clone());
        let (mut from, mut k) = (0, 0);
        while from < l.len() {
            for (at, id, v) in [
                (12_288, T::WORKS_ON, 1.0),
                (12_288, T::HIGH_ATTACK, -9.0),
                (19_968, T::SPLIT, 3_000.0),
                (24_064, T::CLIP, 1.0),
                (30_720, T::WORKS_ON, 0.0),
                (35_840, T::ATTACK, -9.0),
                (58_112, T::SPLIT, 200.0),
                (61_440, T::WORKS_ON, 1.0),
            ] {
                if from == at {
                    p.turn(id, v);
                }
            }
            let to = (from + sizes[k % sizes.len()]).min(l.len());
            let to = to.min((from / 256 + 1) * 256);
            p.process(&mut l[from..to], &mut r[from..to], &[]);
            (from, k) = (to, k + 1);
        }
        [l, r].concat()
    };
    for clip in [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]] {
        let whole = run(clip, &[256]);
        for sizes in [&[1][..], &[7, 64, 1, 100], &[37]] {
            assert!(whole == run(clip, sizes), "{clip:?}, {sizes:?}");
        }
    }
}

#[test]
fn a_knob_that_is_turned_does_not_click() {
    let x: Vec<f32> = (0..48_000)
        .map(|k| {
            0.4 * (TAU * 200.0 * k as f32 / RATE).sin()
                * (1.0 + 0.5 * (TAU * 3.0 * k as f32 / RATE).sin())
        })
        .collect();
    let base = [(T::ATTACK, 9.0), (T::SUSTAIN, 9.0), (T::HIGH_SUSTAIN, -9.0)];
    for (id, v) in [
        (T::ATTACK, -18.0),
        (T::SUSTAIN, -18.0),
        (T::WORKS_ON, 1.0),
        (T::OUTPUT, 12.0),
        (T::MIX, 0.0),
        (T::CLIP, 1.0),
        (T::SENSITIVITY, 100.0),
        (T::SUSTAIN_MS, 20.0),
        (T::LINK, 0.0),
        (T::LISTENS_FROM, 2_000.0),
    ] {
        let mut p = shaper(&base);
        let (mut l, mut r) = (x.clone(), x.clone());
        play(&mut *p, &mut l[..24_064], &mut r[..24_064]);
        p.turn(id, v);
        play(&mut *p, &mut l[24_064..], &mut r[24_064..]);
        let still = bend(&l[4_800..24_000]).max(bend(&l[30_000..]));
        let most = bend(&l[24_000..30_000]);
        assert!(most < 1.5 * still + 2e-3, "{id} to {v}: {most}, {still}");
    }
}

#[test]
fn silence_stays_silence_and_what_it_tells_is_so() {
    let mut p = shaper(&[(T::ATTACK, 12.0), (T::SUSTAIN, 12.0), (T::WORKS_ON, 1.0)]);
    let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
    play(&mut *p, &mut l, &mut r);
    assert_eq!(peak(&l), 0.0);
    let watch = p.watch().unwrap();
    watch.look(true, 0);
    let x = hits(200.0, 0.2, 0.5, 48_000);
    let (mut l, mut r) = (x.clone(), x.clone());
    let (mut seen, mut rows) = (0, Vec::new());
    for k in (0..l.len()).step_by(480) {
        p.process(&mut l[k..k + 480], &mut r[k..k + 480], &[]);
        watch.read(&mut seen, |row| {
            rows.push(<[f32; WIDTH]>::try_from(row).unwrap())
        });
    }
    let most = |k: usize| rows.iter().fold(-99.0f32, |m, r| m.max(r[k]));
    println!(
        "{} readings, at most {:.1?}",
        rows.len(),
        [0, 1, 2, 3].map(most)
    );
    assert_eq!(rows.len(), 500);
    assert!((most(0) - db(peak(&x))).abs() < 0.1 && (most(1) - db(peak(&l))).abs() < 0.1);
    assert!((11.0..24.1).contains(&most(2)));
    let (mut l, mut r) = (vec![0.0; 480_000], vec![0.0; 480_000]);
    play(&mut *p, &mut l, &mut r);
    assert_eq!(peak(&l[240_000..]), 0.0);
}

#[test]
fn what_it_costs() {
    let x = hits(200.0, 0.3, 0.7, 96_000);
    let much = [(T::ATTACK, 9.0), (T::SUSTAIN, 6.0)];
    for (name, sets, x) in [
        ("all of it", much.to_vec(), &x),
        (
            "low and high",
            [&much[..], &[(T::WORKS_ON, 1.0), (T::CLIP, 1.0)]].concat(),
            &x,
        ),
        ("silence", much.to_vec(), &vec![0.0; 48_000]),
    ] {
        let (took, slow) = paced(&mut *shaper(&sets), x);
        println!(
            "{name}: {took:.1} ns a sample, {:.2} % of a core ({slow:.2})",
            took * 48e-4
        );
        assert!(took < 150.0 * slow, "{name}: {took}");
    }
}
