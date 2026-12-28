//! **The granular effect**, listened to with instruments: where its grains come
//! from, when, at what pitch, and that however they are fed back they stay
//! bounded.

use applause_dsp_shared as _;

mod measure;
#[path = "measure/song.rs"]
mod song;

use applause_dsp::effects::granular::params::param as p;
use applause_dsp::effects::granular::{told, Seen, GRAINS};
use applause_plugin::{BuiltinId, Plugin};
use measure::{at, bend, db, noise, peak, rms, tone, RATE};
use song::Song;

fn ready(sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut g = applause_dsp::make(BuiltinId::Granular);
    g.prepare(RATE, 512);
    for &(id, v) in sets {
        g.set_param(id, v);
    }
    g
}

fn run(g: &mut dyn Plugin, x: &[f32], sizes: &[usize]) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    Song::at(48_000.0, 120.0).play(g, 0, &mut l, &mut r, sizes);
    (l, r)
}

/// One grain after another from one place, each as long as the next is far:
/// nothing left to chance.
const PLAIN: [(u32, f32); 7] = [
    (p::MIX, 1.0),
    (p::SPRAY, 0.0),
    (p::JITTER, 0.0),
    (p::WIDTH, 0.0),
    (p::FEEDBACK, 0.0),
    (p::SIZE, 100.0),
    (p::DENSITY, 20.0),
];

/// Something of everything up to 9 kHz, no stretch of which is like another. The
/// grains are read within a few hundredths of a decibel of what they were up
/// there, and a little further off over 15 kHz: `parts::line`.
fn chord(n: usize) -> Vec<f32> {
    let tones = [97.3f64, 411.7, 1_503.1, 4_211.9, 8_992.3];
    let at = |k: usize| {
        let turn = |hz: f64| (std::f64::consts::TAU * hz * k as f64 / 48_000.0).sin();
        0.06 * tones.map(turn).iter().sum::<f64>()
    };
    (0..n).map(|k| at(k) as f32).collect()
}

#[test]
fn grains_from_one_place_are_the_sound_that_was_there() {
    let mut sets = PLAIN.to_vec();
    sets.push((p::POSITION, 0.5));
    let mut g = ready(&sets);
    let x = chord(48_000 * 4);
    let (l, _) = run(&mut *g, &x, &[256]);
    // Two windows that rise and fall by turns always add up to one.
    let off: Vec<f32> = (96_000..150_000).map(|k| l[k] - x[k - 24_000]).collect();
    assert!(peak(&off) < 2e-3, "{}", peak(&off));
}

#[test]
fn a_grain_begins_on_the_beat() {
    let song = Song::at(44_100.0, 133.7);
    let sets = [
        (p::MIX, 1.0),
        (p::SPRAY, 0.0),
        (p::JITTER, 0.0),
        (p::WIDTH, 0.0),
        (p::FEEDBACK, 0.0),
        (p::SIZE, 20.0),
        (p::EVERY_SYNC, 1.0),
        (p::EVERY, 8.0),
        (p::POSITION, 0.05),
        // All at once.
        (p::WINDOW, 2.0),
    ];
    let mut g = applause_dsp::make(BuiltinId::Granular);
    g.prepare(44_100.0, 512);
    sets.iter().for_each(|&(id, v)| g.set_param(id, v));
    let n = 44_100 * 8;
    let (mut l, mut r) = (vec![0.5; n], vec![0.5; n]);
    song.play(&mut *g, 0, &mut l, &mut r, &[333]);
    let starts: Vec<i64> = (1..n)
        .filter(|k| l[*k] != 0.0 && l[k - 1] == 0.0)
        .map(|k| k as i64)
        .collect();
    for k in 2..30 {
        // It is nothing on its first sample.
        let want = song.sample_of(f64::from(k) * 0.5) + 1;
        assert!(starts.contains(&want), "{want} is not in {starts:?}");
    }
}

/// Everything at once.
fn busy() -> Vec<(u32, f32)> {
    vec![
        (p::POSITION, 0.4),
        (p::SPRAY, 0.5),
        (p::SIZE, 180.0),
        (p::DENSITY, 90.0),
        (p::JITTER, 1.0),
        (p::PITCH, 5.0),
        (p::SPREAD, 19.0),
        (p::SCALE, 4.0),
        (p::REVERSE, 0.4),
        (p::WIDTH, 1.0),
        (p::LEVELS, 0.5),
        (p::FEEDBACK, 0.6),
        (p::LOW_CUT, 120.0),
        (p::HIGH_CUT, 6_000.0),
        (p::SMEAR, 0.6),
        (p::TO_POSITION, 0.5),
        (p::TO_PITCH, 0.3),
        (p::TO_SIZE, -0.4),
        (p::TO_DENSITY, 0.4),
        (p::MIX, 0.7),
    ]
}

#[test]
fn it_is_the_same_whatever_the_size_of_a_block() {
    let mut song = Song::at(48_000.0, 120.0);
    song.tempos = vec![(0.0, 127.0), (5.0, 101.0)];
    song.loops = Some((3.0, 9.25));
    let n = 48_000 * 8;
    let x = noise(n, 0.3);
    for sync in [0.0, 1.0] {
        let mut sets = busy();
        sets.extend([(p::SYNC, sync), (p::EVERY_SYNC, sync), (p::EVERY, 12.0)]);
        let run = |sizes: &[usize]| {
            let mut g = ready(&sets);
            let (mut l, mut r) = (x.clone(), x.clone());
            song.play_with(&mut *g, 0, &mut l, &mut r, sizes, &mut |g, at| {
                // On the same sample whatever the blocks are.
                if at % 48_000 == 0 {
                    g.turn(p::FREEZE, ((at / 48_000) % 3 == 2) as u8 as f32);
                }
            });
            (l, r)
        };
        let whole = run(&[480]);
        for sizes in [&[1usize][..], &[7, 233, 240], &[96]] {
            let other = run(sizes);
            let first = whole.0.iter().zip(&other.0).position(|(a, b)| a != b);
            assert_eq!(first, None, "in blocks of {sizes:?}, sync {sync}");
            assert!(whole.1 == other.1);
        }
    }
}

#[test]
fn a_render_from_the_middle_is_the_song_from_there() {
    let song = Song::at(48_000.0, 120.0);
    let mut sets = busy();
    // What comes round, or rings, is a memory of the whole song; and so is a
    // number of grains that an LFO has been moving.
    sets.extend([(p::FEEDBACK, 0.0), (p::SMEAR, 0.0), (p::TO_DENSITY, 0.0)]);
    let n = 48_000 * 12;
    let x = noise(n, 0.3);
    let play = |from: usize| {
        let mut g = ready(&sets);
        let (mut l, mut r) = (x[from..].to_vec(), x[from..].to_vec());
        song.play(&mut *g, from as i64, &mut l, &mut r, &[512]);
        l
    };
    let whole = play(0);
    for from in [96_000, 101_777] {
        let part = play(from);
        // Three seconds on, all that is cut from has been played.
        let after = 48_000 * 3;
        let off: Vec<f32> = (after..part.len())
            .map(|k| part[k] - whole[from + k])
            .collect();
        assert!(peak(&off) < 1e-4, "from {from}: {} dB", db(peak(&off)));
    }
}

#[test]
fn an_octave_up_is_an_octave_up_and_what_was_too_high_does_not_come_back() {
    let through = |hz: f32, semitones: f32, listen: f32| {
        let mut sets = PLAIN.to_vec();
        sets.extend([(p::PITCH, semitones), (p::SIZE, 200.0), (p::DENSITY, 10.0)]);
        let mut g = ready(&sets);
        let (l, _) = run(&mut *g, &tone(hz, 0.5, 48_000 * 4), &[256]);
        (at(&l[96_000..], listen), rms(&l[96_000..]))
    };
    // Grains have sides to their notes: how much there is on the note itself is
    // not all there is.
    assert!(through(440.0, 12.0, 880.0).0 > 0.15);
    assert!(through(440.0, -12.0, 220.0).0 > 0.15);
    assert!(through(300.0, 24.0, 1_200.0).0 > 0.15);
    // What would be above everything is gone before it is played that fast.
    for (hz, semitones) in [(16_500.0, 12.0), (9_000.0, 24.0), (20_000.0, 12.0)] {
        let (_, high) = through(hz, semitones, 1_000.0);
        assert!(db(high) < -60.0, "{hz} came back: {} dB", db(high));
    }
}

#[test]
fn reversed_grains_are_reversed() {
    let mut sets = PLAIN.to_vec();
    // One flat grain at a time, a quarter of a second long.
    sets.extend([
        (p::REVERSE, 1.0),
        (p::SIZE, 250.0),
        (p::DENSITY, 4.0),
        (p::WINDOW, 1.0),
        (p::POSITION, 0.5),
    ]);
    let mut g = ready(&sets);
    let x = chord(48_000 * 4);
    let (l, _) = run(&mut *g, &x, &[256]);
    // Between the grain's own ends, and as loud as it is made for a crowd.
    let grain = 48_000 * 2;
    for u in 3_000..9_000 {
        let want = x[grain - 24_000 + 12_000 - u];
        assert!((l[grain + u] - want).abs() < 2e-3, "{u}");
    }
}

#[test]
fn whatever_is_fed_back_stays_bounded() {
    for (size, density) in [(500.0, 400.0), (30.0, 100.0), (120.0, 8.0)] {
        for smear in [0.0, 1.0] {
            let mut g = ready(&[
                (p::FEEDBACK, 1.0),
                (p::SIZE, size),
                (p::DENSITY, density),
                (p::SPRAY, 0.4),
                (p::PITCH, 7.0),
                (p::SPREAD, 12.0),
                (p::SMEAR, smear),
                (p::MIX, 1.0),
            ]);
            let n = 48_000 * 60;
            let mut x = noise(n, 0.5);
            let (l, r) = run(&mut *g, &x, &[512]);
            let end = peak(&l[n - 96_000..]).max(peak(&r[n - 96_000..]));
            println!(
                "{size} ms, {density} a second, smear {smear}: {:.1} dB",
                db(end)
            );
            assert!(end < 6.0, "{end}");
            // And it does not grow with nothing coming in.
            x.fill(0.0);
            let (l, _) = run(&mut *g, &x, &[512]);
            assert!(peak(&l[n - 96_000..]) <= end * 1.2);
        }
    }
}

#[test]
fn a_frozen_moment_lasts_and_gives_way_without_a_click() {
    let mut sets = PLAIN.to_vec();
    sets.extend([(p::SPRAY, 0.3), (p::DENSITY, 60.0), (p::JITTER, 1.0)]);
    let mut g = ready(&sets);
    let x = tone(200.0, 0.4, 48_000 * 20);
    let (mut l, mut r) = (x.clone(), x.clone());
    // Then something else is played, and then it is let go.
    let hiss = noise(48_000 * 20, 0.2);
    for k in 48_000 * 3..48_000 * 20 {
        (l[k], r[k]) = (hiss[k], hiss[k]);
    }
    Song::at(48_000.0, 120.0).play_with(&mut *g, 0, &mut l, &mut r, &[480], &mut |g, at| {
        if at == 48_000 * 2 {
            g.turn(p::FREEZE, 1.0);
        }
        if at == 48_000 * 18 {
            g.turn(p::FREEZE, 0.0);
        }
    });
    // For a quarter of a minute there is the tone and no hiss.
    for second in [4, 10, 17] {
        let part = &l[48_000 * second..48_000 * (second + 1)];
        assert!(rms(part) > 0.02, "{second}: {}", rms(part));
        assert!(bend(part) < 0.003, "{second}: {}", bend(part));
    }
    // Nor is there a click when it is taken hold of.
    let taken = bend(&l[48_000 + 24_000..48_000 * 3]);
    assert!(taken < 0.003, "{taken}");
    assert!(bend(&l[48_000 * 19..]) > 0.01, "the hiss is back");
}

#[test]
fn it_comes_to_rest() {
    let mut sets = busy();
    sets.push((p::FEEDBACK, 0.7));
    let mut g = ready(&sets);
    let mut x = noise(48_000 * 60, 0.4);
    x[96_000..].fill(0.0);
    let (l, r) = run(&mut *g, &x, &[256]);
    let end = 48_000 * 58;
    assert!(l[end..].iter().chain(&r[end..]).all(|x| *x == 0.0));
}

#[test]
fn there_are_never_more_grains_than_there_is_room_for_and_they_are_told() {
    let mut g = ready(&[
        (p::SIZE, 500.0),
        (p::DENSITY, 400.0),
        (p::JITTER, 1.0),
        (p::SPRAY, 1.0),
        (p::PITCH, 12.0),
        (p::REVERSE, 1.0),
    ]);
    let watch = g.watch().unwrap();
    watch.look(true, 0);
    let x = noise(48_000 * 4, 0.3);
    run(&mut *g, &x, &[256]);
    let mut from = 0;
    let mut rows = Vec::new();
    watch.read(&mut from, |row| rows.push(row.to_vec()));
    let last = rows.last().unwrap();
    assert!(
        (40.0..=GRAINS as f32).contains(&last[told::COUNT]),
        "{}",
        last[told::COUNT]
    );
    let seen: Vec<Seen> = last[told::GRAINS..]
        .chunks(2)
        .filter_map(Seen::unpack)
        .collect();
    assert_eq!(seen.len(), told::SHOWN);
    for s in seen {
        assert!(s.reversed && (s.pitch - 12.0).abs() < 0.6, "{s:?}");
        assert!((0.0..2.5).contains(&s.lag), "{s:?}");
    }
}

/// Set from the shelf.
fn from_the_shelf(preset: &applause_dsp::shelf::Preset) -> Box<dyn Plugin> {
    let mut g = ready(&[]);
    for &(id, v) in &preset.sets {
        g.set_param(id, v);
    }
    g
}

#[test]
fn what_is_on_the_shelf_is_as_loud_as_what_goes_in() {
    let (x, y) = song::music(48_000 * 16, RATE, 120.0);
    let was = 0.5 * (rms(&x).powi(2) + rms(&y).powi(2));
    let mut off = Vec::new();
    for preset in applause_dsp::shelf::presets(BuiltinId::Granular) {
        let mut g = from_the_shelf(preset);
        let (mut l, mut r) = (x.clone(), y.clone());
        Song::at(48_000.0, 120.0).play(&mut *g, 0, &mut l, &mut r, &[512]);
        let from = 48_000 * 4;
        let now = 0.5 * (rms(&l[from..]).powi(2) + rms(&r[from..]).powi(2));
        let (louder, top) = (10.0 * (now / was).log10(), peak(&l).max(peak(&r)));
        println!("{:24} {louder:+5.1} dB, peak {top:.2}", preset.name);
        if louder.abs() > 2.0 || top > 1.0 {
            off.push((preset.name, louder, top));
        }
    }
    assert!(off.is_empty(), "{off:?}");
}

#[test]
fn a_smear_that_was_off_has_nothing_in_it_of_what_was_before() {
    let mut sets = PLAIN.to_vec();
    sets.push((p::SMEAR, 1.0));
    let mut g = ready(&sets);
    let mut l = tone(300.0, 0.4, 48_000 * 4);
    l[72_000..].fill(0.0);
    let mut r = l.clone();
    Song::at(48_000.0, 120.0).play_with(&mut *g, 0, &mut l, &mut r, &[480], &mut |g, at| {
        if at == 48_000 {
            g.turn(p::SMEAR, 0.0);
        }
        if at == 48_000 * 3 {
            g.turn(p::SMEAR, 1.0);
        }
    });
    assert!(peak(&l[48_000 * 5 / 2..48_000 * 3]) < 1e-4, "all is quiet before");
    let old = peak(&l[48_000 * 3..]);
    assert!(old < 1e-4, "two seconds after it was switched off: {old}");
}
