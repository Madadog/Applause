//! **The reverb, measured**: how long it rings in each band, how smooth the
//! tail is, and that nothing it does is heard to happen.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::effects::reverb::{Mode, Settings};
use applause_dsp::Reverb as R;
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

/// Only the reverb.
const WET: (u32, f32) = (R::MIX, 1.0);
const NEW: [Mode; 6] = [
    Mode::Room,
    Mode::Hall,
    Mode::Plate,
    Mode::Smooth,
    Mode::Rooms,
    Mode::Box,
];

/// What a reverb is set to with nothing said.
const PLAIN: Settings = Settings {
    mode: Mode::Classic,
    room: 0.7,
    damp: 0.4,
    decay: 2.0,
    bass: 1.0,
    beyond: 6.0,
    door: 0.4,
    shape: 0.3,
    far: 0.4,
};

fn reverb(settings: &[(u32, f32)]) -> Box<dyn Plugin> {
    ready(BuiltinId::Reverb, &[&[WET], settings].concat())
}

fn of(mode: Mode) -> (u32, f32) {
    (R::MODE, mode as u8 as f32)
}

fn click(p: &mut dyn Plugin, seconds: f32) -> [Vec<f32>; 2] {
    let n = (seconds * RATE) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    (l[0], r[0]) = (1.0, 1.0);
    play(p, &mut l, &mut r);
    [l, r]
}

/// Everything from here on, in dB, at each of so many places: what is left to
/// come of a decay (Schroeder's integral).
fn left(x: &[f32]) -> Vec<f32> {
    let mut sum = 0.0f64;
    let mut out: Vec<f32> = x
        .iter()
        .rev()
        .map(|x| {
            sum += f64::from(x * x);
            10.0 * sum.max(1e-30).log10() as f32
        })
        .collect();
    out.reverse();
    out
}

/// Seconds to fall 60 dB, from how long −5 to −35 takes, with only what is
/// about `hz` listened to.
fn rings(x: &[f32], hz: f32) -> f32 {
    let mut x = x.to_vec();
    // Two band passes in a row, by hand.
    let w = std::f32::consts::TAU * hz / RATE;
    let alpha = w.sin() / (2.0 * 1.4);
    let a0 = 1.0 + alpha;
    let (b0, a1, a2) = (alpha / a0, -2.0 * w.cos() / a0, (1.0 - alpha) / a0);
    for _ in 0..2 {
        let mut m = [0.0f32; 4];
        for x in &mut x {
            let y = b0 * (*x - m[1]) - a1 * m[2] - a2 * m[3];
            m = [*x, m[0], y, m[2]];
            *x = y;
        }
    }
    let left = left(&x);
    let top = left[0];
    let at = |db: f32| left.iter().position(|x| *x < top + db).unwrap_or(x.len());
    (at(-35.0) - at(-5.0)) as f32 / RATE * 2.0
}

#[test]
fn it_dies_away_in_the_time_it_says() {
    for mode in NEW {
        for decay in [0.6, 2.0, 5.0] {
            let set = [
                of(mode),
                (R::DECAY, decay),
                (R::EARLY, 0.0),
                (R::BASS, 1.5),
                (R::DAMP, 0.6),
                (R::DOOR, 0.0),
            ];
            let mut p = reverb(&set);
            let [l, _] = click(&mut *p, decay * 2.2);
            let got = [70.0, 1_000.0, 11_000.0].map(|hz| rings(&l, hz));
            let said = Settings {
                mode,
                room: 0.7,
                damp: 0.6,
                decay,
                bass: 1.5,
                ..PLAIN
            }
            .decays();
            for (got, said) in got.iter().zip(said) {
                // Nothing is over before what smears it is.
                let off = (got / said, got - said);
                assert!(
                    (0.72..1.35).contains(&off.0) || (0.0..0.15).contains(&off.1),
                    "{mode:?}, {decay} s: {got:?} of {said:?}"
                );
            }
            assert!(got[0] > got[1] * 1.2 && got[1] > got[2] * 1.3, "{got:?}");
        }
    }
}

#[test]
fn the_classic_ones_drawing_is_what_it_does_too() {
    for (room, damp) in [(0.3, 0.2), (0.7, 0.4), (0.9, 0.0)] {
        let mut p = reverb(&[(R::ROOM, room), (R::DAMP, damp)]);
        let [l, _] = click(&mut *p, 8.0);
        let set = Settings {
            mode: Mode::Classic,
            room,
            damp,
            decay: 2.0,
            bass: 1.0,
            ..PLAIN
        };
        let (got, said) = (rings(&l, 1_000.0), set.decays()[1]);
        assert!(
            (0.75..1.3).contains(&(got / said)),
            "{room}: {got} s of {said}"
        );
        assert!((Settings::room_for(said) - room).abs() < 0.05);
    }
}

/// How much a stretch of tail is made of a few echoes: the fourth moment
/// against the second, which is 3 for noise and far more for separate clicks.
fn peaky(x: &[f32]) -> f32 {
    let n = x.len() as f64;
    let m2 = x.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / n;
    let m4 = x.iter().map(|x| f64::from(*x).powi(4)).sum::<f64>() / n;
    (m4 / (m2 * m2)) as f32
}

/// How far the strongest pitches of a tail stand over the rest, in dB: what
/// is metallic about one.
fn ringing(x: &[f32]) -> f32 {
    let mut levels: Vec<f32> = (0..800)
        .map(|k| db(at(x, 300.0 + k as f32 * 2.1)))
        .collect();
    levels.sort_by(f32::total_cmp);
    levels[795] - levels[400]
}

#[test]
fn the_new_tails_are_smoother_than_the_old() {
    let set = [
        (R::DECAY, 3.0),
        (R::EARLY, 0.0),
        (R::SWAY, 0.5),
        (R::DAMP, 0.2),
    ];
    let tail = |mode: Mode| {
        let mut p = reverb(&[&set[..], &[of(mode), (R::ROOM, 0.8)]].concat());
        click(&mut *p, 2.0)[0].clone()
    };
    let soon = |x: &[f32]| peaky(&x[(0.12 * RATE) as usize..(0.17 * RATE) as usize]);
    let late = |x: &[f32]| ringing(&x[RATE as usize / 2..RATE as usize / 2 + 48_000]);
    let old = tail(Mode::Classic);
    for mode in NEW {
        let new = tail(mode);
        assert!(soon(&new) < 4.5, "{mode:?}: clicks in it, {}", soon(&new));
        println!(
            "{mode:?}: {:.1} for a tail of noise's 3, the old one {:.1}; pitches {:.1} dB over it, the old one's {:.1}",
            soon(&new), soon(&old), late(&new), late(&old)
        );
        assert!(late(&new) < late(&old) + 1.0, "{mode:?}");
    }
}

#[test]
fn every_mode_is_about_as_loud() {
    let loud = |mode: Mode, decay: f32| {
        let mut p = reverb(&[of(mode), (R::DECAY, decay)]);
        let (mut l, mut r) = (noise(240_000, 0.3), noise(240_000, 0.3));
        r.rotate_left(7_777);
        play(&mut *p, &mut l, &mut r);
        db(rms(&l[144_000..]))
    };
    let old = loud(Mode::Classic, 2.0);
    for mode in NEW {
        for decay in [0.5, 2.0, 8.0] {
            let new = loud(mode, decay);
            println!("{mode:?} at {decay} s: {new:.1} dB, classic {old:.1}");
            assert!(
                (new - old).abs() < 4.0,
                "{mode:?} at {decay}: {new} and {old}"
            );
        }
    }
}

#[test]
fn both_sides_are_told_apart() {
    for mode in NEW {
        let mut p = reverb(&[of(mode)]);
        let [l, r] = click(&mut *p, 1.5);
        let (l, r) = (&l[9_600..], &r[9_600..]);
        let both: f32 = l.iter().zip(r).map(|(l, r)| l * r).sum();
        let alike = both / (rms(l) * rms(r) * l.len() as f32);
        assert!(alike.abs() < 0.25, "{mode:?}: {alike}");
        assert!((db(rms(l)) - db(rms(r))).abs() < 2.0);
    }
}

#[test]
fn it_waits_and_then_the_walls_answer_first() {
    for mode in NEW {
        let mut p = reverb(&[of(mode), (R::PRE_DELAY, 40.0), (R::EARLY, 1.0)]);
        let [l, _] = click(&mut *p, 0.5);
        let first = l.iter().position(|x| x.abs() > 1e-4).unwrap();
        let set = Settings {
            mode,
            room: 0.7,
            damp: 0.4,
            decay: 2.0,
            bass: 1.0,
            ..PLAIN
        };
        let want = ((0.04 + set.early()[0].0) * RATE) as usize;
        assert!(
            first.abs_diff(want) <= 2,
            "{mode:?}: {first} and not {want}"
        );
    }
    // The old one can wait too.
    let first = |pre: f32| {
        let mut p = reverb(&[(R::PRE_DELAY, pre)]);
        let [l, _] = click(&mut *p, 0.5);
        l.iter().position(|x| x.abs() > 1e-5).unwrap()
    };
    assert_eq!(first(50.0) - first(0.0), 2_400);
}

#[test]
fn frozen_it_neither_grows_nor_fades() {
    for mode in Mode::ALL {
        let mut p = reverb(&[of(mode), (R::SWAY, 1.0), (R::DAMP, 0.7)]);
        let (mut l, mut r) = (noise(48_000, 0.3), noise(48_000, 0.3));
        play(&mut *p, &mut l, &mut r);
        p.set_param(R::FREEZE, 1.0);
        let mut second = || {
            let (mut l, mut r) = (noise(48_000, 0.3), noise(48_000, 0.3));
            play(&mut *p, &mut l, &mut r);
            db(rms(&l))
        };
        second();
        let first = second();
        let last = (0..30).map(|_| second()).last().unwrap();
        assert!(first > -50.0, "{mode:?}: {first}");
        assert!(
            (last - first).abs() < 0.7,
            "{mode:?}: {first} became {last}"
        );
    }
}

#[test]
fn nothing_that_is_turned_clicks() {
    let start = |mode: Mode| {
        let mut p = reverb(&[of(mode), (R::DECAY, 1.0), (R::SWAY, 0.0)]);
        let (mut l, mut r) = (tone(200.0, 0.3, 96_000), tone(200.0, 0.3, 96_000));
        play(&mut *p, &mut l[..48_128], &mut r[..48_128]);
        (p, l, r)
    };
    for mode in Mode::ALL {
        for (id, v) in [
            (R::ROOM, 0.2),
            (R::DAMP, 1.0),
            (R::WIDTH, 0.0),
            (R::MIX, 0.4),
            (R::MODE, ((mode as usize + 1) % Mode::ALL.len()) as f32),
            (R::PRE_DELAY, 60.0),
            (R::DECAY, 6.0),
            (R::BASS, 2.0),
            (R::EARLY, 1.0),
            (R::SWAY, 1.0),
            (R::FREEZE, 1.0),
            (R::LOW_CUT, 500.0),
            (R::HIGH_CUT, 600.0),
            (R::DOOR, 1.0),
            (R::BEYOND, 0.5),
            (R::SHAPE, 1.0),
            (R::FAR, 1.0),
            (R::ROUGH, 0.0),
        ] {
            let (mut p, mut l, mut r) = start(mode);
            let still = bend(&l[40_000..48_000]).max(bend(&tone(200.0, 0.3, 4_800)));
            p.turn(id, v);
            play(&mut *p, &mut l[48_128..], &mut r[48_128..]);
            let now = bend(&l[40_000..]);
            assert!(
                now < still * 6.0 + 1e-3,
                "{mode:?}, {id} to {v}: {now} after {still}"
            );
        }
    }
}

#[test]
fn it_is_silent_when_it_is_over() {
    for mode in Mode::ALL {
        let mut p = reverb(&[of(mode), (R::DECAY, 0.4), (R::BEYOND, 0.4), (R::ROOM, 0.2)]);
        let [l, _] = click(&mut *p, 6.0);
        assert!(peak(&l[5 * 48_000..]) < 1e-9, "{mode:?}");
    }
}

/// `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp --test reverb --
/// --nocapture cost`.
#[test]
fn what_it_costs() {
    let x = noise(48_000, 0.3);
    for mode in Mode::ALL {
        let mut p = reverb(&[of(mode), (R::SWAY, 0.4)]);
        let ns = cost(&mut *p, &x);
        let still = cost(&mut *reverb(&[of(mode), (R::SWAY, 0.0)]), &x);
        let late = cost(&mut *reverb(&[of(mode), (R::EARLY, 0.0)]), &x);
        println!("cost: reverb, {mode:?}: {ns:.1} ns a sample, {still:.1} with no sway, {late:.1} with no walls");
        assert!(ns < 8_000.0, "{mode:?}: {ns} ns a sample");
    }
}

/// How loud a tail is about `t` seconds on, in dB, a sixteenth of a second of it.
fn about(x: &[f32], t: f32) -> f32 {
    let from = (t * RATE) as usize;
    db(rms(&x[from - 1_500..from + 1_500]))
}

#[test]
fn a_door_lets_the_second_room_be_heard_and_the_drawing_says_when() {
    for door in [0.2, 0.4, 0.7, 1.0] {
        let set = [
            of(Mode::Rooms),
            (R::DECAY, 0.8),
            (R::DAMP, 0.0),
            (R::EARLY, 0.0),
            (R::DOOR, door),
        ];
        let [l, _] = click(&mut *reverb(&set), 4.0);
        let said = Settings {
            mode: Mode::Rooms,
            decay: 0.8,
            damp: 0.0,
            door,
            ..PLAIN
        };
        let fall = said.fall().expect("two rooms");
        let from = 0.15;
        for t in [0.4, 0.8, 1.6, 3.2] {
            let got = about(&l, t) - about(&l, from);
            let said = fall.at(t) - fall.at(from);
            println!("door {door}, {t} s: {got:.1} dB, said {said:.1}");
            assert!((got - said).abs() < 7.0, "{door}, {t} s: {got} of {said}");
        }
        // Quickly and then slowly, unless the two are as good as one.
        let speed = |a: f32, b: f32| (about(&l, a) - about(&l, b)) / (b - a);
        let (soon, late) = (speed(0.1, 0.35), speed(2.0, 3.5));
        assert!(door > 0.5 || soon > 3.0 * late, "{door}: {soon} and {late}");
    }
    // Shut, there is only the one.
    let shut = [of(Mode::Rooms), (R::DECAY, 0.8), (R::DOOR, 0.0)];
    let [l, _] = click(&mut *reverb(&shut), 2.0);
    assert!(about(&l, 1.6) < -90.0);
}

/// Of a tail of a note at `hz`, the width in cents that holds nine tenths of it.
fn spread(mode: Mode, hz: f32) -> f32 {
    let mut p = reverb(&[of(mode), (R::DECAY, 3.0), (R::DAMP, 0.0), (R::SWAY, 0.5)]);
    let n = 96_000;
    let mut l = tone(hz, 0.3, 2 * n);
    for (i, x) in l.iter_mut().enumerate() {
        // In and out softly, or its ends are every pitch at once.
        let t = i as f32 / n as f32;
        *x *= (t.min(1.0) * std::f32::consts::PI).sin().powi(2);
    }
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    let tail = &l[n + 9_600..n + 9_600 + 72_000];
    let cents: Vec<f32> = (-60..=60).map(|c| c as f32).collect();
    let powers: Vec<f32> = cents
        .iter()
        .map(|c| at(tail, hz * 2f32.powf(c / 1_200.0)).powi(2))
        .collect();
    let all: f32 = powers.iter().sum();
    let mut sum = 0.0;
    let (mut low, mut high) = (f32::NAN, f32::NAN);
    for (c, p) in cents.iter().zip(&powers) {
        sum += p;
        if low.is_nan() && sum > 0.05 * all {
            low = *c;
        }
        if high.is_nan() && sum > 0.95 * all {
            high = *c;
        }
    }
    high - low
}

#[test]
fn a_held_note_stays_in_tune_in_the_smooth_one() {
    for hz in [880.0, 3_520.0] {
        let (hall, smooth) = (spread(Mode::Hall, hz), spread(Mode::Smooth, hz));
        println!("{hz} Hz is {smooth} cents wide in the smooth one and {hall} in the hall");
        assert!(smooth * 2.0 < hall, "{hz} Hz: {smooth} and {hall}");
    }
}

#[test]
fn what_sways_by_its_matrix_loses_nothing_by_it() {
    // A line read between two samples is duller for it, each time round.
    let top = |mode: Mode, sway: f32| {
        let set = [
            of(mode),
            (R::DECAY, 3.0),
            (R::BEYOND, 3.0),
            (R::DAMP, 0.0),
            (R::SWAY, sway),
        ];
        rings(&click(&mut *reverb(&set), 5.0)[0], 14_000.0)
    };
    for mode in [Mode::Smooth, Mode::Rooms, Mode::Box] {
        let (still, sways) = (top(mode, 0.0), top(mode, 1.0));
        println!("{mode:?}: 14 kHz rings {still:.2} s, swaying {sways:.2} s");
        assert!(
            (sways / still - 1.0).abs() < 0.12,
            "{mode:?}: {still}, {sways}"
        );
    }
}

#[test]
fn a_boxs_first_echoes_come_from_where_its_walls_are() {
    let set = [of(Mode::Box), (R::EARLY, 1.0), (R::ROOM, 0.8)];
    let [l, r] = click(&mut *reverb(&set), 0.4);
    let cell = Settings {
        mode: Mode::Box,
        room: 0.8,
        ..PLAIN
    }
    .cell();
    let mut sides = [0; 2];
    for (late, _, pan) in cell.first() {
        let k = (late * RATE) as usize;
        assert!(
            l[k] > 0.01 && r[k] > 0.0 || r[k] > 0.01,
            "nothing at {late} s"
        );
        if pan.abs() > 0.5 {
            sides[(pan > 0.0) as usize] += 1;
            assert_eq!(pan > 0.0, r[k] > l[k], "{late} s, from {pan}");
        }
    }
    assert_eq!(sides, [1, 1], "one wall on the left and one on the right");
}

#[test]
fn rough_walls_scatter_and_bare_ones_flutter() {
    let tail = |rough: f32| {
        let set = [
            of(Mode::Box),
            (R::EARLY, 0.0),
            (R::SWAY, 0.0),
            (R::ROUGH, rough),
        ];
        let [l, _] = click(&mut *reverb(&set), 1.0);
        peaky(&l[(0.12 * RATE) as usize..(0.17 * RATE) as usize])
    };
    let (rough, bare) = (tail(1.0), tail(0.0));
    println!("rough {rough:.1}, bare {bare:.1}, where noise is 3");
    assert!(rough < 4.5 && bare > 3.0 * rough);
}
