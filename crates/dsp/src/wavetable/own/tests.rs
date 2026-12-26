use super::recording::{frame_in, How};
use super::*;
use crate::wavetable::tables;

fn noise(seed: u32) -> Wave {
    let one = |k: usize| crate::synth::fast::chance(k as u32 * 7 + seed);
    Wave::of(&(0..LONG).map(one).collect::<Vec<_>>())
}

fn harmonic(n: usize) -> Wave {
    let turn = std::f32::consts::TAU * n as f32 / LONG as f32;
    Wave::of(
        &(0..LONG)
            .map(|k| 0.7 * (turn * k as f32).sin())
            .collect::<Vec<_>>(),
    )
}

fn some() -> Own {
    let mut own = Own::default();
    let mut first = Table::new("A näme", vec![Wave::sine(), noise(3), harmonic(7)]);
    first.spread(9);
    first.between = Between::Harmonics;
    own.tables[0] = Some(Arc::new(first));
    own.tables[2] = Table::from_built_in(tables::FIRST + 4).map(Arc::new);
    own.lfos[1] = Drawn::of(&[
        Point::stay(0.0, 1.0),
        Point::bent(0.25, 0.2, -0.5),
        Point::new(1.0, 0.0),
    ]);
    own.key = Drawn::of(&[Point::new(0.0, 1.0), Point::new(1.0, 0.0)]);
    own
}

/// Nothing is lost between a table and its bytes, and what is drawn comes back
/// as nearly as anybody can see.
#[test]
fn it_all_comes_back_from_its_bytes() {
    let own = some();
    let back = Own::from_bytes(&own.to_bytes());
    assert_eq!(back.tables, own.tables);
    for (a, b) in own
        .lfos
        .iter()
        .chain([&own.key])
        .zip(back.lfos.iter().chain([&back.key]))
    {
        assert_eq!(a.points.len(), b.points.len());
        for (a, b) in a.points.iter().zip(&b.points) {
            let near = |a: f32, b: f32| (a - b).abs() < 0.005;
            assert!(near(a.x, b.x) && near(a.y, b.y) && near(a.bend, b.bend) && a.step == b.step);
        }
    }
    assert_eq!(back.to_bytes(), own.to_bytes());
    assert_eq!(Own::of(None), Own::default());
    assert_eq!(Own::default().to_bytes().len(), 4);
}

/// The worst there is comes back too: the furthest jumps there are.
#[test]
fn no_wave_is_too_wild() {
    let edge = |k: usize| if k % 2 == 0 { 1.0 } else { -1.0 };
    let wild: Vec<f32> = (0..LONG).map(edge).collect();
    let low: Vec<f32> = wild.iter().map(|x| -x).collect();
    let waves = vec![
        Wave::of(&wild),
        Wave::of(&low),
        noise(1),
        noise(2),
        Wave::of(&[]),
    ];
    let mut own = Own::default();
    own.tables[1] = Some(Arc::new(Table::new("Wild", waves)));
    assert_eq!(Own::from_bytes(&own.to_bytes()), own);
}

#[test]
fn a_table_is_kept_small() {
    let raw = |t: &Table| 2 * LONG * t.keys.len();
    let mut worst = 0.0f64;
    let mut all = (0, 0);
    for n in 1..tables::LIST.len() {
        let table = Table::from_built_in(n).unwrap();
        let mut own = Own::default();
        let was = raw(&table);
        own.tables[0] = Some(Arc::new(table));
        let is = own.to_bytes().len();
        all = (all.0 + is, all.1 + was);
        worst = worst.max(is as f64 / was as f64);
    }
    println!("{} of {} bytes, at worst {worst:.2}", all.0, all.1);
    assert!(all.0 * 5 < all.1 * 2, "{all:?}");
    // One that is made of two waves is no bigger than two waves.
    let mut two = Table::new("Two", vec![Wave::sine(), harmonic(3)]);
    two.spread(256);
    let mut own = Own::default();
    own.tables[0] = Some(Arc::new(two));
    println!("two waves: {} bytes", own.to_bytes().len());
    assert!(own.to_bytes().len() < 3_000);
}

/// Whatever is done to the bytes, something is read, and it is sound.
#[test]
fn bytes_that_came_to_harm_are_read_as_far_as_they_go() {
    let own = some();
    let bytes = own.to_bytes();
    let mut chance = 1u32;
    let mut next = || {
        chance = chance.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (chance >> 8) as usize
    };
    for round in 0..600 {
        let mut hurt = bytes.clone();
        match round % 3 {
            0 => hurt.truncate(next() % bytes.len()),
            _ => {
                for _ in 0..1 + next() % 4 {
                    let at = next() % hurt.len();
                    hurt[at] = next() as u8;
                }
            }
        }
        let read = Own::from_bytes(&hurt);
        for t in read.tables.iter().flatten() {
            assert!(!t.keys.is_empty() && t.keys.iter().all(|k| k.at < t.long && t.long <= FRAMES));
        }
    }
    // One part that is hurt does not take the others with it.
    let mut hurt = bytes.clone();
    hurt[60] ^= 0x55;
    let read = Own::from_bytes(&hurt);
    assert_eq!(read.tables[0], None);
    assert_eq!(read.tables[2], own.tables[2]);
    // And where the sums are right but what they are of is not.
    for round in 0..400 {
        let long = next() % 300;
        let inside: Vec<u8> = (0..long).map(|_| next() as u8).collect();
        let mut made = bytes[..4].to_vec();
        made.push([1, 16, 32][round % 3]);
        made.extend((long as u32).to_le_bytes());
        let mix = |s: u32, b: &u8| (s ^ u32::from(*b)).wrapping_mul(0x0100_0193);
        made.extend(inside.iter().fold(0x811c_9dc5, mix).to_le_bytes());
        made.extend(inside);
        let read = Own::from_bytes(&made);
        assert!(read.lfos.iter().all(|l| l.points.len() >= 2));
    }
}

#[test]
fn a_wave_and_its_harmonics_are_the_same_thing() {
    let wave = noise(5).samples();
    let mean = wave.iter().sum::<f32>() / LONG as f32;
    let back = waves::from_harmonics(&waves::harmonics(&wave));
    // But for what goes up and down with every sample.
    let last: f32 = (0..LONG)
        .map(|k| if k % 2 == 0 { wave[k] } else { -wave[k] })
        .sum();
    let last = last / LONG as f32;
    for k in 0..LONG {
        let last = if k % 2 == 0 { last } else { -last };
        assert!((back[k] + mean + last - wave[k]).abs() < 1e-4, "{k}");
    }
    let (level, phase) = waves::polar(waves::harmonics(&harmonic(5).samples())[4]);
    assert!(
        (level - 0.7).abs() < 1e-4 && phase.abs() < 1e-3,
        "{level} {phase}"
    );
}

#[test]
fn what_is_done_to_a_wave_does_what_it_says() {
    let mut wave = noise(8).samples();
    waves::smooth(&mut wave, 0.05);
    let high = |w: &[f32]| {
        waves::harmonics(w)[100..]
            .iter()
            .flatten()
            .map(|x| x * x)
            .sum::<f32>()
    };
    assert!(high(&wave) < 1e-4 * high(&noise(8).samples()));
    waves::as_loud_as_can_be(&mut wave);
    assert!((waves::highest(&wave) - 1.0).abs() < 1e-6);
    waves::fewer_bits(&mut wave, 2);
    let mut heights: Vec<i32> = wave.iter().map(|x| (x * 1000.0).round() as i32).collect();
    heights.sort_unstable();
    heights.dedup();
    assert_eq!(heights, [-1000, -333, 333, 1000]);
    let mut wave = harmonic(1).samples();
    let mut late: Vec<f32> = (0..LONG).map(|k| wave[(k + 300) % LONG]).collect();
    waves::align(&mut late);
    for (a, b) in wave.iter().zip(&late) {
        assert!((a - b).abs() < 1e-3);
    }
    waves::line(&mut wave, (0.5, 1.0), (0.25, -1.0));
    assert!((wave[LONG / 4] + 1.0).abs() < 1e-6 && (wave[LONG * 3 / 8]).abs() < 1e-2);
    assert_eq!(wave[LONG / 4 - 1], harmonic(1).samples()[LONG / 4 - 1]);
    for k in 0..waves::PLAIN.len() {
        let wave = waves::plain(k);
        assert!(waves::highest(&wave) > 0.95 && waves::highest(&wave) <= 1.0);
    }
}

/// A frame half way between two waves: the middle of them, or each harmonic on
/// its way, which keeps two that are opposite from putting each other out.
#[test]
fn what_nobody_made_is_between_what_somebody_did() {
    let up = harmonic(1);
    let down = Wave::of(&up.samples().iter().map(|x| -x).collect::<Vec<_>>());
    let mut t = Table::new("Two", vec![up.clone(), down]);
    t.spread(5);
    assert_eq!((t.long, t.keys[1].at), (5, 4));
    assert!(waves::highest(&t.wave(2)) < 1e-3, "they put each other out");
    t.between = Between::Harmonics;
    assert!((waves::highest(&t.wave(2)) - 0.7).abs() < 1e-3);
    t.between = Between::Step;
    assert_eq!(Wave::of(&t.wave(2)), Wave::of(&t.wave(0)));
    // And what is played is what is seen.
    for between in Between::ALL {
        t.between = between;
        let bank = bank(&t);
        assert_eq!(bank.frames(), 5);
        for at in 0..5 {
            let wave = t.wave(at);
            for k in (0..LONG).step_by(37) {
                let is = bank.drawn(at as f32 / 4.0, k as f32 / LONG as f32);
                assert!(
                    (is - wave[k]).abs() < 2e-3,
                    "{between:?} {at} {k}: {is} {}",
                    wave[k]
                );
            }
        }
    }
}

#[test]
fn frames_are_put_in_taken_out_and_moved() {
    let waves: Vec<Wave> = (1..=4).map(harmonic).collect();
    let mut t = Table::new("Four", waves.clone());
    let order = |t: &Table| -> Vec<usize> {
        let which = |w: &Wave| waves.iter().position(|v| v == w).map_or(9, |k| k + 1);
        t.keys.iter().map(|k| which(&k.wave)).collect()
    };
    assert!(t.shift(0, 2));
    assert_eq!(order(&t), [2, 3, 1, 4]);
    assert!(t.shift(3, 0));
    assert_eq!(order(&t), [4, 2, 3, 1]);
    assert!(t.insert(1, None));
    assert_eq!((order(&t), t.long), (vec![4, 2, 2, 3, 1], 5));
    assert!(t.remove(0));
    assert_eq!((order(&t), t.long), (vec![2, 2, 3, 1], 4));
    assert!(t.free(1) && t.key_at(1).is_none() && t.long == 4);
    t.fix();
    assert_eq!(t.keys.len(), 4);
    t.turn_round();
    assert_eq!(order(&t)[..2], [1, 3]);
    while t.remove(0) {}
    assert_eq!((t.long, t.keys.len()), (1, 1));
    while t.insert(0, None) {}
    assert_eq!(t.long, FRAMES);
}

#[test]
fn a_table_written_as_a_file_is_read_back_the_same() {
    let table = Table::from_built_in(tables::FIRST + 2).unwrap();
    let file = recording::wav(&table);
    assert_eq!(frame_in(&file), Some(LONG));
    // What a reader of such files makes of it, without one.
    let data = file.windows(4).position(|w| w == b"data").unwrap() + 8;
    let sound: Vec<f32> = file[data..]
        .chunks_exact(2)
        .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_767.0)
        .collect();
    assert_eq!(sound.len(), LONG * table.long);
    let back = recording::table("Back", &sound, 44_100.0, frame_in(&file), How::Best).unwrap();
    let waves = |t: &Table| t.keys.iter().map(|k| k.wave.clone()).collect::<Vec<_>>();
    assert!(waves(&back) == waves(&table));
    assert_eq!(frame_in(b"RIFF\0\0\0\0WAVEclm \xff\xff\xff\xff<!>"), None);
    assert_eq!(frame_in(b""), None);
}

/// A frame of another length is the same wave.
#[test]
fn frames_of_any_length_are_read() {
    for size in [256, 600, 1024, 4096] {
        let turn = |k: usize| std::f32::consts::TAU * (k % size) as f32 / size as f32;
        let wave = |x: f32| 0.5 * x.sin() + 0.3 * (3.0 * x).cos();
        let sound: Vec<f32> = (0..size * 3).map(|k| wave(turn(k))).collect();
        let t = recording::table("T", &sound, 48_000.0, None, How::Fixed(size)).unwrap();
        assert_eq!(t.long, 3);
        for (k, x) in t.keys[1].wave.samples().iter().enumerate() {
            let to_be = wave(std::f32::consts::TAU * k as f32 / LONG as f32);
            assert!((x - to_be).abs() < 2e-3, "{size} {k}: {x} and {to_be}");
        }
    }
}

/// A sound with a pitch comes apart into its cycles, however long those are,
/// even where it slides; and what each is made of is what the sound was.
#[test]
fn a_recording_is_cut_by_its_pitch() {
    let rate = 44_100.0;
    for (hz, slide) in [(110.0f64, 0.0), (233.1, 0.0), (440.0, 0.02), (61.0, 0.0)] {
        let n = 44_100;
        let mut turn = 0.0f64;
        let sound: Vec<f32> = (0..n)
            .map(|k| {
                let part = k as f64 / f64::from(n);
                turn += hz * (1.0 + slide * part) / f64::from(rate);
                let of = |h: f64, a: f64| a * (std::f64::consts::TAU * h * turn).sin();
                // The second harmonic comes in as it goes.
                (of(1.0, 0.5) + of(2.0, 0.4 * part) + of(5.0, 0.1)) as f32
            })
            .collect();
        let t = recording::table("T", &sound, rate, None, How::Pitch(16)).unwrap();
        assert_eq!(t.long, 16);
        for (k, key) in t.keys.iter().enumerate() {
            let all = waves::harmonics(&key.wave.samples());
            let level = |h: usize| waves::polar(all[h - 1]).0;
            let part = k as f32 / 15.0;
            let second = level(2) / level(1);
            assert!((second - 0.8 * part).abs() < 0.05, "{hz} {k}: {second}");
            assert!((level(5) / level(1) - 0.2).abs() < 0.03, "{hz} {k}");
            // And nothing that was not there.
            let rest: f32 = all.iter().map(|p| p[0].powi(2) + p[1].powi(2)).sum::<f32>()
                - [1, 2, 5].map(|h| level(h).powi(2)).iter().sum::<f32>();
            let rest = 10.0 * (rest / level(1).powi(2)).max(1e-9).log10();
            assert!(rest < -38.0, "{hz} {k}: {rest}");
        }
    }
    let quiet = vec![0.0; 9_000];
    assert!(recording::table("T", &quiet, rate, None, How::Best).is_none());
    assert!(recording::table("T", &[], rate, None, How::Pitch(9)).is_none());
    let broken = [f32::NAN, 1.0, f32::INFINITY, -1.0].repeat(900);
    assert!(recording::table("T", &broken, rate, None, How::Pitch(9)).is_some());
}

#[test]
fn a_formula_is_worked_out_or_says_what_is_wrong_with_it() {
    use formula::*;
    let at = |text: &str, x: f32, t: f32| Formula::new(text).unwrap().at(x, t);
    for (text, to_be) in [
        ("1 + 2 * 3", 7.0),
        ("-(2 - 5) ^ 2", -9.0),
        ("2 ^ -1", 0.5),
        ("2 ^ 3 ^ 2", 512.0),
        ("10 / 4 % 2", 0.5),
        ("sin(0.25) + cos(0)", 2.0),
        ("(x < 0.5) + t", 1.75),
        ("clamp(9, 0, 2) + max(1, min(4, 3))", 5.0),
        ("1 / 0", 0.0),
        ("log(-1) + 1", 1.0),
        ("tri(0.25) + saw(0.5) + square(0.7)", 0.0),
    ] {
        let is = at(text, 0.25, 0.75);
        assert!((is - to_be).abs() < 1e-4, "{text}: {is}");
    }
    for (text, place) in [
        ("", 0),
        ("1 +", 3),
        ("sin(x", 5),
        ("2 * foo", 4),
        ("x x", 2),
        ("1..2", 0),
    ] {
        let trouble = Formula::new(text).unwrap_err();
        assert_eq!(trouble.at, place, "{text}: {trouble:?}");
    }
    assert!(Formula::new(&"(".repeat(200)).is_err());
    assert!(Formula::new(&"-".repeat(239)).is_err());
    assert!(Formula::new(&format!("{}1", "2^".repeat(100))).is_err());
    assert!(Formula::new(&"x".repeat(300)).is_err());
    for (_, text) in EXAMPLES {
        let f = Formula::new(text).unwrap();
        for t in [0.0, 0.5, 1.0] {
            let wave = f.wave(LONG, t);
            let top = waves::highest(&wave);
            assert!((0.5..=1.0).contains(&top), "{text} at {t}: {top}");
        }
    }
}

/// How long it takes to hand over a table of 256 waves, all of it and one more
/// stroke; it is said, and only what is absurd fails.
#[test]
fn a_big_table_is_soon_ready() {
    use crate::wavetable::WavetableSynth;
    use applause_plugin::Plugin;
    let mut own = Own::default();
    let mut big = Table::new("Big", (0..256).map(|k| noise(k * 5_000)).collect());
    own.tables[0] = Some(Arc::new(big.clone()));
    let synth = WavetableSynth::new();
    let desk = synth.takes_state().unwrap();
    let time = |own: &Own| {
        let from = std::time::Instant::now();
        let bytes = own.to_bytes();
        let written = from.elapsed();
        desk.put_state(Some(&bytes));
        (bytes.len(), written, from.elapsed() - written)
    };
    println!("all of it: {:?}", time(&own));
    big.set(100, Wave::sine());
    own.tables[0] = Some(Arc::new(big));
    let (_, _, last) = time(&own);
    println!("one stroke: {:?}", time(&own));
    assert!(last.as_millis() < 500);
}
