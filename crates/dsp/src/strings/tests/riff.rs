//! Riffs and leads: that a chug is short and low and no two are the same, that a
//! hand does what its word says, and that a loudspeaker takes a note over.

use super::measure::{cents, db, level, pitch, rms};
use super::play::{hertz, named, Song, RATE};
use crate::strings::params::param as p;
use applause_plugin::NoteEvent;

const GUITAR: &str = "Electric, Driven";

/// The string by itself: no amplifier, nobody uneven.
fn string(sets: &[(u32, f32)]) -> Song {
    Song::plain(
        GUITAR,
        &[&[(p::AMP, 0.0), (p::CABINET, 0.0)], sets].concat(),
    )
}

/// Written down, so that how long it is is known before it is struck.
fn written(s: &mut Song, at: f64, key: u8, velocity: f32, seconds: f64, mark: &str) {
    let samples = (seconds * s.rate) as u32;
    s.event(
        at,
        NoteEvent::Length {
            frame: 0,
            pitch: key,
            samples,
        },
    );
    s.marked(at, key, velocity, seconds, mark);
}

/// Seconds until it is 20 dB under its loudest, every 5 ms.
fn falls(x: &[f32]) -> f64 {
    let n = (0.005 * RATE) as usize;
    let e: Vec<f64> = x.chunks_exact(n).map(|x| db(rms(x))).collect();
    let (top, most) = e
        .iter()
        .enumerate()
        .fold((0, -200.0), |a, (k, e)| if *e > a.1 { (k, *e) } else { a });
    let k = e[top..]
        .iter()
        .position(|e| *e < most - 20.0)
        .unwrap_or(e.len() - top);
    (top + k) as f64 * 0.005
}

#[test]
fn a_chug_is_over_in_a_seventh_of_a_second_and_an_open_string_is_not() {
    let loud = [
        (p::DRIVE, 60.0),
        (p::AMP, 5.0),
        (p::CABINET, 4.0),
        (p::GATE, 50.0),
        (p::PALM, 80.0),
    ];
    let heard = |mark: &str| {
        let mut s = Song::of(named(GUITAR), &loud);
        written(&mut s, 0.0, 40, 0.9, 1.5, mark);
        s.heard(1.5)
    };
    let (chug, open) = (heard("chug"), heard(""));
    assert!(falls(&chug) < 0.15, "a chug: {} s", falls(&chug));
    assert!(falls(&open) > 1.0, "an open string: {} s", falls(&open));
    // Where it is heard is low, and as loud there as the open one.
    let low = |x: &[f32]| {
        db((1..=2)
            .map(|k| level(&x[..9_600], RATE, 82.4 * f64::from(k)).powi(2))
            .sum::<f64>()
            .sqrt())
    };
    assert!(
        low(&chug) > low(&open) - 6.0,
        "{} dB and {}",
        low(&chug),
        low(&open)
    );
}

#[test]
fn no_two_strokes_of_a_fast_riff_are_the_same_and_there_is_room_between_them() {
    let mut s = string(&[(p::PALM, 90.0), (p::THUMP, 50.0), (p::HUMAN, 20.0)]);
    // Sixteenths at 200 to the minute.
    for k in 0..16 {
        written(&mut s, 0.075 * f64::from(k), 40, 0.85, 0.07, "chug");
    }
    let x = s.heard(1.3);
    let at = |k: usize| &x[(0.075 * RATE) as usize * k..][..(0.07 * RATE) as usize];
    let unlike: Vec<f64> = (4..15)
        .map(|k| {
            let (a, b) = (at(k), at(k + 1));
            let off: f64 = a.iter().zip(b).map(|(a, b)| f64::from(a - b).powi(2)).sum();
            off / a.iter().map(|a| f64::from(*a).powi(2)).sum::<f64>()
        })
        .collect();
    let mean = unlike.iter().sum::<f64>() / unlike.len() as f64;
    assert!(
        mean > 0.1 && unlike.iter().all(|x| *x > 0.005),
        "some are the same: {unlike:.3?}"
    );
    // Two thirds of the way to the next it has gone down, one more than another.
    let left: Vec<f64> = (2..15)
        .map(|k| rms(&at(k)[2_300..3_300]) / rms(&at(k)[..960]))
        .collect();
    let mean = left.iter().sum::<f64>() / left.len() as f64;
    assert!(
        mean < 0.4 && left.iter().all(|x| *x < 0.6),
        "they run together: {left:.2?}"
    );
}

#[test]
fn a_short_low_note_is_muted_by_itself_and_one_that_is_held_rings() {
    let how = |chug: f32, key: u8, seconds: f64| {
        let mut s = string(&[(p::CHUG, chug), (p::CHUG_SHORT, 200.0), (p::PALM, 80.0)]);
        written(&mut s, 0.0, key, 0.8, seconds, "");
        s.heard(1.0)
    };
    let ring = |x: &[f32]| db(rms(&x[4_800..7_200]) / rms(&x[..2_400]));
    // Written down: short is muted, long is not, and neither is a high one.
    assert!(ring(&how(1.0, 40, 0.15)) < ring(&how(0.0, 40, 0.15)) - 10.0);
    assert!((ring(&how(1.0, 40, 0.6)) - ring(&how(0.0, 40, 0.6))).abs() < 1.0);
    assert!((ring(&how(1.0, 64, 0.15)) - ring(&how(0.0, 64, 0.15))).abs() < 1.0);
    // From a keyboard nobody knows how long: it opens when it is held.
    let mut s = string(&[(p::CHUG, 2.0), (p::CHUG_SHORT, 200.0), (p::PALM, 80.0)]);
    s.marked(0.0, 40, 0.8, 1.4, "");
    let x = s.heard(1.4);
    let late = db(rms(&x[24_000..28_800]) / rms(&x[9_600..14_400]));
    assert!(late > -6.0, "it does not ring on: {late} dB");
}

#[test]
fn one_key_is_a_chord_on_the_low_strings_and_a_note_on_the_high_ones() {
    let parts = |sets: &[(u32, f32)], key: u8, mark: &str| {
        let mut s = string(sets);
        written(&mut s, 0.0, key, 0.8, 1.0, mark);
        let x = s.heard(0.9);
        let note = hertz(f64::from(key));
        [7.0, 12.0].map(|up| {
            db(level(&x[9_600..38_400], RATE, hertz(f64::from(key) + up))
                / level(&x[9_600..38_400], RATE, note))
        })
    };
    let chord = [(p::ONE_KEY, 2.0)];
    for (x, up) in parts(&chord, 40, "").iter().zip([7, 12]) {
        assert!(*x > -20.0, "{up} over it: {x} dB");
    }
    // Its octave is its own second partial.
    let lead = parts(&chord, 70, "")[0];
    assert!(lead < -40.0, "a lead has its fifth: {lead} dB");
    // Written on a note, whatever the parameter says, and taken back.
    assert!(parts(&[], 40, "power")[0] > -20.0);
    assert!(parts(&chord, 40, "single")[0] < -40.0);
}

#[test]
fn two_guitars_are_a_third_apart_in_the_key_and_one_on_either_side() {
    // A minor: over A it is C, three semitones, and over C it is E, four.
    for (key, third) in [(57, 3), (60, 4), (62, 3), (64, 3)] {
        let mut s = string(&[(p::ONE_KEY, 5.0), (p::IN_KEY, 19.0)]);
        written(&mut s, 0.0, key, 0.8, 1.0, "");
        let [l, r] = s.play(0.9);
        let at = |x: &[f32], up: i32| {
            level(
                &x[9_600..38_400],
                RATE,
                hertz(f64::from(i32::from(key) + up)),
            )
        };
        assert!(
            at(&l, 0) > 8.0 * at(&l, third),
            "{key}: the left has the third"
        );
        assert!(
            at(&r, third) > 8.0 * at(&r, 0),
            "{key}: the right has the note"
        );
        assert!(
            at(&r, third) > 8.0 * at(&r, 7 - third),
            "{key}: it is the other third"
        );
    }
}

/// How many cents the string is off `key` at `at` seconds, over a twentieth.
fn off(x: &[f32], at: f64, key: f64) -> f64 {
    let from = (at * RATE) as usize;
    cents(pitch(&x[from..from + 2_400], RATE, hertz(key)), hertz(key))
}

#[test]
fn the_bar_goes_down_and_comes_back() {
    let heard = |sets: &[(u32, f32)], mark: &str| {
        let mut s = string(sets);
        written(&mut s, 0.0, 57, 0.8, 1.5, mark);
        s.heard(1.5)
    };
    let bar = [(p::BAR, 12.0)];
    let x = heard(&bar, "dive");
    assert!(off(&x, 0.05, 57.0).abs() < 20.0);
    assert!(
        off(&x, 1.3, 47.0).abs() < 250.0,
        "a dive ends {} cents off ten down",
        off(&x, 1.3, 47.0)
    );
    let x = heard(&bar, "dip");
    assert!(off(&x, 0.12, 55.0) < 0.0, "a dip: {}", off(&x, 0.12, 55.0));
    assert!(off(&x, 0.5, 57.0).abs() < 15.0);
    let x = heard(&bar, "scoop");
    assert!(
        off(&x, 0.0, 56.0) < -50.0,
        "a scoop begins at {}",
        off(&x, 0.0, 56.0)
    );
    assert!(off(&x, 0.5, 57.0).abs() < 15.0);
    // The wheel down is the bar, if there is one.
    let mut s = string(&bar);
    written(&mut s, 0.0, 57, 0.8, 1.5, "");
    s.event(
        0.0,
        NoteEvent::PitchBend {
            frame: 0,
            value: -8192,
            channel: 0,
        },
    );
    let x = s.heard(1.2);
    assert!(
        off(&x, 0.8, 45.0).abs() < 25.0,
        "a wheel all the way down: {}",
        off(&x, 0.8, 45.0)
    );
}

#[test]
fn a_finger_bends_up_to_the_note_and_a_little_past_it_or_lets_it_down() {
    let heard = |sets: &[(u32, f32)], mark: &str| {
        let mut s = string(sets);
        written(&mut s, 0.0, 69, 0.8, 1.6, mark);
        s.heard(1.5)
    };
    let sets = [(p::HUMAN, 100.0), (p::BEND_BY, 3.0), (p::BEND_TIME, 0.2)];
    let x = heard(&sets, "bend");
    assert!(
        off(&x, 0.0, 67.5) < 0.0,
        "it begins at {}",
        off(&x, 0.0, 67.5)
    );
    let most = (0..12)
        .map(|k| off(&x, 0.2 + 0.025 * f64::from(k), 69.0))
        .fold(-200.0, f64::max);
    assert!((5.0..60.0).contains(&most), "it goes {most} cents past it");
    assert!(off(&x, 1.0, 69.0).abs() < 15.0);
    let x = heard(&sets, "release");
    assert!(
        off(&x, 0.05, 72.0).abs() < 40.0,
        "it begins {} from where it is bent to",
        off(&x, 0.05, 72.0)
    );
    assert!(off(&x, 1.3, 69.0).abs() < 15.0);
}

#[test]
fn a_loudspeaker_takes_a_long_note_over_at_the_partial_it_is_asked_for() {
    for (at, partial) in [(2.0, 2.0), (3.0, 3.0), (4.0, 4.0)] {
        let mut s = string(&[
            (p::FEEDBACK, 80.0),
            (p::FEEDBACK_AT, at),
            (p::FEEDBACK_AFTER, 0.5),
        ]);
        written(&mut s, 0.0, 52, 0.8, 6.0, "");
        let x = s.heard(5.0);
        let of = |from: f64, k: f64| {
            level(
                &x[(from * RATE) as usize..][..24_000],
                RATE,
                hertz(52.0) * k,
            )
        };
        let before = db(of(0.1, partial) / of(0.1, 1.0));
        let after = db(of(4.4, partial) / of(4.4, 1.0));
        assert!(
            before < 10.0 && after > before + 10.0,
            "partial {partial}: {before} dB and then {after}"
        );
        assert!(
            db(of(4.4, partial) / of(0.1, partial)) > -12.0,
            "partial {partial} dies away"
        );
        assert!(
            rms(&x[230_000..]) < 4.0 * rms(&x[..24_000]),
            "it grows without end"
        );
    }
}

#[test]
fn a_pinched_note_squeals_at_the_partial_it_is_asked_for() {
    for partial in [4.0, 5.0, 7.0] {
        let mut s = string(&[(p::SQUEAL, partial), (p::PLACE, 11.0)]);
        written(&mut s, 0.0, 55, 0.9, 1.0, "pinch");
        let x = s.heard(0.9);
        let of = |k: f64| level(&x[4_800..24_000], RATE, hertz(55.0) * k);
        assert!(
            of(f64::from(partial)) > 3.0 * of(1.0),
            "{partial}: {} and {}",
            of(f64::from(partial)),
            of(1.0)
        );
    }
}

#[test]
fn a_sweep_is_one_string_after_the_other() {
    let keys = [45u8, 52, 57, 60, 64, 69];
    let mut s = string(&[(p::SWEEP, 60.0)]);
    for k in keys {
        written(&mut s, 0.0, k, 0.8, 1.0, "sweep");
    }
    let x = s.heard(0.8);
    let of = |from: f64, key: u8| {
        level(
            &x[(from * RATE) as usize..][..4_800],
            RATE,
            hertz(f64::from(key)),
        )
    };
    // A third of a second later only the highest is left.
    let last = of(0.5, 69);
    for k in &keys[..5] {
        assert!(
            of(0.5, *k) < 0.1 * last,
            "{k} still rings: {} and {last}",
            of(0.5, *k)
        );
    }
    // At 0.18 there is none of it in what sounds.
    assert!(of(0.18, 69) < 0.1 * last, "the highest is struck too soon");
}

#[test]
fn a_rake_comes_before_its_note_and_a_fall_after_it() {
    let start = |mark: &str| {
        let mut s = string(&[]);
        written(&mut s, 0.0, 64, 0.8, 0.5, mark);
        let x = s.heard(1.2);
        (
            level(&x[..1_440], RATE, hertz(64.0)),
            level(&x[9_600..19_200], RATE, hertz(64.0)),
            x,
        )
    };
    let (plain, _, _) = start("");
    let (raked, then, _) = start("rake");
    assert!(
        raked < 0.4 * plain,
        "the note is there at once: {raked} and {plain}"
    );
    assert!(
        then > 0.5 * plain * 0.3,
        "there is no note after it: {then}"
    );
    let (_, _, x) = start("fall");
    let down = pitch(&x[(0.7 * RATE) as usize..][..4_800], RATE, hertz(58.0));
    assert!(down < hertz(62.0), "it has gone down to {down} Hz");
}

#[test]
fn a_scrape_stops_with_its_key_and_howls_down() {
    let mut s = Song::of(named(GUITAR), &[(p::AMP, 0.0), (p::CABINET, 0.0)]);
    s.marked(0.0, 40, 0.9, 0.8, "scrape");
    let x = s.heard(1.2);
    let loud = rms(&x[4_800..33_600]);
    assert!(
        db(rms(&x[43_200..]) / loud) < -60.0,
        "it goes on after its key"
    );
    // What is left of the string between the pick and the bridge is heard from
    // high up, and lower as it gets longer.
    let centre = |x: &[f32]| {
        let (mut a, mut b) = (0.0, 0.0);
        for k in 1..60 {
            let f = 60.0 * f64::from(k);
            let y = level(&x[..4_800], RATE, f);
            a += y * f;
            b += y;
        }
        a / b
    };
    let (first, last) = (centre(&x[2_400..]), centre(&x[26_400..]));
    assert!(last < first, "it goes up: {first} Hz and then {last}");
}

#[test]
fn every_heavy_rhythm_chugs() {
    let heavy = crate::strings::instruments::INSTRUMENTS
        .iter()
        .filter(|i| i.family == "Heavy Guitars");
    let mut many = 0;
    for i in heavy {
        let v = super::play::values(i);
        if v.get(p::CHUG) < 1.0 {
            continue;
        }
        many += 1;
        let heard = |seconds: f64| {
            let mut s = Song::of(i, &[]);
            written(&mut s, 0.0, v.lowest(), 0.85, seconds, "");
            s.heard(1.4)
        };
        // Nobody has to write it on the note.
        let (short, long) = (heard(0.12), heard(1.3));
        // A pedal that clips everything holds on to the end of it.
        let most = if v.get(p::DIRT) > 0.0 { 0.23 } else { 0.17 };
        // The last of several takes begins after the first.
        let most = if v.get(p::PLAYERS) > 1.0 {
            most + 0.03
        } else {
            most
        };
        assert!(falls(&short) < most, "{}: {} s", i.name, falls(&short));
        assert!(falls(&long) > 0.6, "{}: {} s", i.name, falls(&long));
    }
    assert!(many >= 8);
}

#[test]
fn strings_that_suit_a_low_tuning_are_thicker_and_still_slacker() {
    use crate::strings::params::{Settings, Values};
    let at = |low: f32, gauge: f32| {
        let mut v = Values::default();
        for (id, x) in named("Metalcore, Drop C").params() {
            v.set(id, x);
        }
        for (k, open) in [0.0, 7.0, 12.0, 17.0, 21.0, 26.0].iter().enumerate() {
            v.set(p::STRING + k as u32, low + open);
        }
        v.set(p::GAUGE, gauge);
        let s = Settings::read(&v);
        (s.stiff, s.give)
    };
    let (usual, suits) = (at(40.0, 0.0), at(34.0, 6.0));
    assert!(suits.0 > 1.1 * usual.0, "stiffer: {usual:?} and {suits:?}");
    assert!(suits.1 > 1.1 * usual.1, "slacker: {usual:?} and {suits:?}");
    // Tuned as it is meant to be they are the ones it came with.
    let same = at(40.0, 6.0);
    assert!((same.0 / usual.0 - 1.0).abs() < 1e-3 && (same.1 / usual.1 - 1.0).abs() < 1e-3);
    // The same strings let down are slacker than thicker ones.
    assert!(at(34.0, 2.0).1 > suits.1);
}

#[test]
fn the_wheel_is_the_palm_a_little_at_a_time() {
    // "mute" is the fifth thing a wheel can do.
    let left = [0u8, 40, 80, 127].map(|at| {
        let mut s = string(&[(p::WHEEL, 4.0), (p::PALM, 90.0)]);
        s.cc(0.0, 1, at);
        written(&mut s, 0.05, 40, 0.8, 1.0, "");
        let x = s.heard(1.0);
        db(rms(&x[14_400..19_200]) / rms(&x[2_400..7_200]))
    });
    assert!(left.windows(2).all(|w| w[1] < w[0] - 2.0), "{left:.1?}");
}

#[test]
fn the_wheel_is_the_foot_on_a_wah() {
    let centre = |at: u8| {
        let mut s = Song::of(named("Wah Lead"), &[]);
        s.cc(0.0, 1, at);
        written(&mut s, 0.05, 57, 0.8, 1.0, "");
        let x = s.heard(0.8);
        // In pieces so short that it does not matter whether a partial is a few
        // cents from where it is looked for.
        let of = |from: usize, to: usize| {
            let pieces = x[9_600..33_600].as_chunks::<1_200>().0.iter();
            let all = pieces.flat_map(|x| (from..to).map(move |k| (x, hertz(57.0) * k as f64)));
            all.map(|(x, f)| level(x, RATE, f).powi(2)).sum::<f64>()
        };
        // Over a thousand against under seven hundred.
        db((of(5, 14) / of(1, 4)).sqrt())
    };
    let (back, down) = (centre(0), centre(127));
    assert!(down > back + 6.0, "{back} dB and then {down}");
}

#[test]
fn two_takes_of_a_riff_are_tight_and_not_the_same_hand() {
    const STROKES: usize = 12;
    let mut s = Song::of(named("Thrash, Two Takes"), &[]);
    for k in 0..STROKES {
        written(&mut s, 0.1 + 0.2 * k as f64, 40, 0.85, 0.12, "");
    }
    let [l, r] = s.play(0.1 + 0.2 * STROKES as f64);
    let n = (0.002 * RATE) as usize;
    let (mut apart, mut unlike) = (Vec::new(), Vec::new());
    for k in 0..STROKES {
        let from = ((0.1 + 0.2 * k as f64) * RATE) as usize;
        let of = |x: &[f32]| -> Vec<f64> {
            let x = &x[from..from + (0.19 * RATE) as usize];
            x.chunks_exact(n).map(|x| db(rms(x))).collect()
        };
        let (a, b) = (of(&l), of(&r));
        // When it is as loud as 12 dB under its loudest.
        let begins = |x: &[f64]| {
            let most = x.iter().fold(-200.0, |a: f64, b| a.max(*b));
            x.iter().position(|e| *e > most - 12.0).unwrap_or(0) as f64 * 2.0
        };
        apart.push((begins(&a) - begins(&b)).abs());
        let off = a.iter().zip(&b).take(50).map(|(a, b)| (a - b).abs());
        unlike.push(off.sum::<f64>() / 50.0);
    }
    let most = |x: &[f64]| x.iter().fold(0.0, |a: f64, b| a.max(*b));
    // Milliseconds.
    assert!(most(&apart) < 25.0 && most(&apart) > 2.0, "{apart:.1?}");
    assert!(unlike.iter().all(|x| *x > 0.5), "{unlike:.1?}");
}
