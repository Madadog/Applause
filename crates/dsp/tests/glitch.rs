//! **The glitch effect**, listened to with instruments: where its slices are,
//! what is in them, and what is at the borders between them.

use applause_dsp_shared as _;

mod measure;
#[path = "measure/song.rs"]
mod song;

use applause_dsp::effects::glitch::params::param as p;
use applause_dsp::effects::glitch::pattern::Pattern;
use applause_dsp::effects::glitch::treat::Kind;
use applause_plugin::{BuiltinId, Plugin};
use measure::{bend, db, noise, peak, rms, tone, RATE};
use song::Song;

/// Only `kind`, on every slice, all of it.
fn only(kind: Kind, amount: f32) -> Vec<(u32, f32)> {
    let mut sets: Vec<(u32, f32)> = (Kind::ALL.iter().skip(1))
        .map(|k| (p::weight(*k), (*k == kind) as u8 as f32))
        .collect();
    let by = match kind.both_ways() {
        true => (2.0 * amount - 1.0).abs(),
        false => amount,
    };
    sets.extend([(p::DENSITY, 1.0), (p::AMOUNT, by), (p::VARY, 0.0)]);
    sets
}

fn ready(rate: f32, sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut g = applause_dsp::make(BuiltinId::Glitch);
    g.prepare(rate, 512);
    for &(id, v) in sets {
        g.set_param(id, v);
    }
    g
}

fn drawn(steps: &[(usize, Kind, f32)]) -> Vec<u8> {
    let mut pattern = Pattern::empty();
    for &(n, kind, amount) in steps {
        pattern.set(n, kind, amount);
    }
    pattern.to_bytes()
}

/// Where `x` goes from sound to silence or back.
fn edges(x: &[f32]) -> Vec<usize> {
    (1..x.len())
        .filter(|k| (x[*k] == 0.0) != (x[k - 1] == 0.0))
        .collect()
}

#[test]
fn slices_are_on_the_beat_to_the_sample_at_any_tempo() {
    for (rate, tempo) in [
        (44_100.0, 120.0),
        (44_100.0, 133.7),
        (48_000.0, 97.0),
        (48_000.0, 174.0),
        (96_000.0, 60.0),
    ] {
        let song = Song::at(rate, tempo);
        // Every other sixteenth silent, and nothing smoothed.
        let steps: Vec<_> = (0..8).map(|k| (2 * k + 1, Kind::Silence, 1.0)).collect();
        let sets = [(p::MODE, 1.0), (p::CHOP, 0.0), (p::SMOOTH, 0.0)];
        let mut g = ready(rate as f32, &sets);
        g.takes_state().unwrap().put_state(Some(&drawn(&steps)));
        let n = song.sample_of(8.0) as usize;
        let (mut l, mut r) = (vec![0.5; n], vec![0.5; n]);
        song.play(&mut *g, 0, &mut l, &mut r, &[256]);
        let want: Vec<usize> = (1..32)
            .map(|k| song.sample_of(f64::from(k) * 0.25) as usize)
            .collect();
        assert_eq!(edges(&l), want, "at {tempo} and {rate}");
    }
}

#[test]
fn they_stay_on_it_through_changes_of_tempo_and_jumps() {
    let mut song = Song::at(48_000.0, 120.0);
    song.tempos = vec![(0.0, 120.0), (2.0, 91.3), (4.5, 180.0), (6.0, 77.0)];
    song.loops = Some((1.25, 7.5));
    let steps: Vec<_> = (0..8).map(|k| (2 * k + 1, Kind::Silence, 1.0)).collect();
    for (tells, sizes) in [(true, &[512usize][..]), (false, &[37, 211, 5])] {
        song.tells = tells;
        let mut g = ready(
            48_000.0,
            &[(p::MODE, 1.0), (p::CHOP, 0.0), (p::SMOOTH, 0.0)],
        );
        g.takes_state().unwrap().put_state(Some(&drawn(&steps)));
        let n = 48_000 * 9;
        let (mut l, mut r) = (vec![0.5; n], vec![0.5; n]);
        song.play(&mut *g, 0, &mut l, &mut r, sizes);
        // Where the song is on each sample says whether it is silent there.
        let marks: Vec<i64> = (0..=32)
            .map(|k| song.sample_of(f64::from(k) * 0.25))
            .collect();
        for (k, at) in song.samples(0, n).into_iter().enumerate() {
            let step = marks.partition_point(|m| *m <= at) - 1;
            assert_eq!(l[k] == 0.0, step % 2 == 1, "sample {k}, at {at}");
        }
    }
}

#[test]
fn a_loop_between_two_samples_is_no_later_each_time_round() {
    // No beat of it but the first is on a sample.
    let mut song = Song::at(44_100.0, 133.7);
    song.loops = Some((2.0, 3.0));
    let steps: Vec<_> = (0..8).map(|k| (2 * k + 1, Kind::Silence, 1.0)).collect();
    let mut g = ready(
        44_100.0,
        &[(p::MODE, 1.0), (p::CHOP, 0.0), (p::SMOOTH, 0.0)],
    );
    g.takes_state().unwrap().put_state(Some(&drawn(&steps)));
    let n = 44_100 * 20;
    let (mut l, mut r) = (vec![0.5; n], vec![0.5; n]);
    song.play(&mut *g, 0, &mut l, &mut r, &[256]);
    let marks: Vec<i64> = (0..=16)
        .map(|k| song.sample_of(f64::from(k) * 0.25))
        .collect();
    for (k, at) in song.samples(0, n).into_iter().enumerate() {
        let step = marks.partition_point(|m| *m <= at) - 1;
        assert_eq!(l[k] == 0.0, step % 2 == 1, "sample {k}, at {at}");
    }
}

/// Sets that use nearly everything.
fn busy() -> Vec<(u32, f32)> {
    let mut sets: Vec<(u32, f32)> = (Kind::ALL.iter().skip(1))
        .map(|k| (p::weight(*k), 1.0))
        .collect();
    sets.extend([
        (p::DENSITY, 0.9),
        (p::VARY, 1.0),
        (p::CHOP, 3.5),
        (p::FEEL, 3.0),
        (p::SWING, 0.4),
        (p::REPEAT_PITCH, 1.0),
        (p::PACE, 0.3),
        (p::FADE_OUT, 0.3),
        (p::LFO_SHAPE, 1.0),
        (p::source(0), 1.0),
        (p::dest(0), 0.0),
        (p::amount(0), 0.4),
        (p::source(1), 3.0),
        (p::dest(1), 5.0),
        (p::amount(1), -0.5),
        (p::source(2), 4.0),
        (p::dest(2), 4.0),
        (p::amount(2), 0.5),
        (p::source(3), 2.0),
        (p::dest(3), 10.0),
        (p::amount(3), -0.3),
    ]);
    sets
}

/// Something with a beat in it.
fn drums(song: &Song, from: i64, n: usize) -> Vec<f32> {
    let every = song.rate * 60.0 / song.tempos[0].1 / 4.0;
    let hiss = noise(n + from as usize, 0.3);
    (from as usize..from as usize + n)
        .map(|k| {
            let since = (k as f64 % every) / song.rate;
            let body = (k as f64 * 110.0 * std::f64::consts::TAU / song.rate).sin();
            ((-since * 40.0).exp() * f64::from(hiss[k]) + 0.3 * body) as f32
        })
        .collect()
}

#[test]
fn it_is_the_same_whatever_the_size_of_a_block() {
    let mut song = Song::at(48_000.0, 120.0);
    song.tempos = vec![(0.0, 127.0), (5.0, 101.0)];
    song.loops = Some((3.0, 9.25));
    for sets in [busy(), {
        let mut s = busy();
        s.extend([(p::BEGINS, 2.0), (p::HIT, -20.0), (p::REVERSE_ALL, 1.0)]);
        s
    }] {
        let n = 48_000 * 10;
        let x = drums(&song, 0, n);
        let run = |sizes: &[usize]| {
            let mut g = ready(RATE, &sets);
            let (mut l, mut r) = (x.clone(), x.clone());
            song.play(&mut *g, 0, &mut l, &mut r, sizes);
            (l, r)
        };
        let whole = run(&[512]);
        assert!(whole.0 != x);
        for sizes in [&[1usize][..], &[64], &[7, 300, 33, 512, 1]] {
            let other = run(sizes);
            let first = whole.0.iter().zip(&other.0).position(|(a, b)| a != b);
            if let Some(k) = first {
                println!(
                    "{k}: {:?} {:?} {:?}",
                    &whole.0[k..k + 8],
                    &other.0[k..k + 8],
                    &x[k..k + 8]
                );
            }
            assert_eq!(first, None, "in blocks of {sizes:?}");
            assert!(whole.1 == other.1);
        }
    }
}

#[test]
fn a_render_from_the_middle_is_the_song_from_there() {
    let song = Song::at(48_000.0, 120.0);
    let mut sets = busy();
    // Of what is followed there is a memory, and of a slice from further back.
    sets.extend([(p::source(1), 0.0), (p::REACH, 2.0)]);
    let bar = 96_000;
    let n = 8 * bar;
    let x = drums(&song, 0, n);
    let play = |from: usize, sizes: &[usize]| {
        let mut g = ready(RATE, &sets);
        let (mut l, mut r) = (x[from..].to_vec(), x[from..].to_vec());
        song.play(&mut *g, from as i64, &mut l, &mut r, sizes);
        l
    };
    let whole = play(0, &[256]);
    for from in [2 * bar, 2 * bar + 13_777] {
        let part = play(from, &[512]);
        // Two bars on, every slice that was cut by the beginning is over, and
        // all that is read back to has been played.
        let same = &whole[from + 2 * bar..];
        let off: Vec<f32> = same
            .iter()
            .zip(&part[2 * bar..])
            .map(|(a, b)| a - b)
            .collect();
        assert!(peak(&off) < 1e-4, "from {from}: {} dB", db(peak(&off)));
    }
}

#[test]
fn a_reverse_is_the_slice_before_turned_round() {
    let song = Song::at(48_000.0, 120.0);
    let mut sets = only(Kind::Reverse, 1.0);
    sets.push((p::CHOP, 3.0));
    let n = 48_000 * 4;
    let x = noise(n, 0.5);
    let mut g = ready(RATE, &sets);
    let (mut l, mut r) = (x.clone(), x.clone());
    song.play(&mut *g, 0, &mut l, &mut r, &[256]);
    // From where the head turned, which it takes three milliseconds over.
    let (slice, turned) = (12_000, 144);
    for k in 1..15 {
        let at = k * slice;
        // Until the next is faded in.
        for u in 0..slice - 150 {
            let want = x[at - 1 - turned - u];
            assert!((l[at + u] - want).abs() < 1e-6, "slice {k}, sample {u}");
        }
    }
}

#[test]
fn a_repeat_is_its_first_part_again_and_again() {
    let song = Song::at(48_000.0, 120.0);
    let mut sets = only(Kind::Repeat, 1.0);
    sets.extend([(p::CHOP, 2.0), (p::REPEATS, 4.0)]);
    let n = 48_000 * 3;
    let x = noise(n, 0.5);
    let mut g = ready(RATE, &sets);
    let (mut l, mut r) = (x.clone(), x.clone());
    song.play(&mut *g, 0, &mut l, &mut r, &[256]);
    for k in 0..5 {
        let at = k * 24_000;
        for u in 0..24_000 {
            let into = u % 6_000;
            if into < 6_000 - 150 {
                assert!((l[at + u] - x[at + into]).abs() < 1e-6, "{k}: {u}");
            }
        }
    }
}

#[test]
fn nothing_clicks_where_slices_meet() {
    let song = Song::at(48_000.0, 120.0);
    let n = 48_000 * 8;
    let x = tone(200.0, 0.5, n);
    let sharp = bend(&x);
    for kind in Kind::ALL {
        if matches!(kind, Kind::Crush | Kind::Comb) {
            // What they do is make corners.
            continue;
        }
        for amount in [0.0, 0.3, 1.0] {
            let mut sets = only(kind, amount);
            sets.extend([(p::DENSITY, 0.7), (p::SMOOTH, 5.0), (p::CHOP, 3.0)]);
            let mut g = ready(RATE, &sets);
            let (mut l, mut r) = (x.clone(), x.clone());
            song.play(&mut *g, 0, &mut l, &mut r, &[256]);
            let got = bend(&l[96_000..]);
            // Twice as fast is four times as sharp by itself, and a tape that is
            // spun goes by four times as fast.
            let most = if kind == Kind::SpinBack { 18.0 } else { 5.0 };
            assert!(
                got < most * sharp,
                "{kind:?} at {amount}: {got} for {sharp}"
            );
        }
    }
}

#[test]
fn what_is_held_goes_round_for_as_long_as_it_is_held() {
    let song = Song::at(48_000.0, 120.0);
    let mut g = ready(RATE, &[(p::DENSITY, 0.0), (p::CHOP, 3.0)]);
    // Longer than the tape is.
    let n = 48_000 * 30;
    let x = noise(n, 0.5);
    let (mut l, mut r) = (x.clone(), x.clone());
    song.play_with(&mut *g, 0, &mut l, &mut r, &[256], &mut |g, at| {
        // Within a slice, and let go within another.
        if at == 256 * 400 {
            g.turn(p::HOLD, 1.0);
        }
        if at == 256 * 4_700 {
            g.turn(p::HOLD, 0.0);
        }
    });
    let slice = 12_000;
    let (held, free) = (256 * 400 / slice, 256 * 4_700 / slice + 1);
    for k in 0..n / slice {
        let from = if (held..free).contains(&k) { held } else { k };
        // Until the next is faded in.
        for u in 0..slice - 150 {
            let want = x[from * slice + u];
            assert!((l[k * slice + u] - want).abs() < 1e-6, "slice {k}, {u}");
        }
    }
}

#[test]
fn a_hand_or_a_curve_that_is_a_little_late_is_in_time() {
    let song = Song::at(48_000.0, 120.0);
    let mut g = ready(RATE, &[(p::DENSITY, 0.0), (p::CHOP, 2.0)]);
    let n = 48_000 * 4;
    let x = noise(n, 0.5);
    let (mut l, mut r) = (x.clone(), x.clone());
    // The slice at the second second is to be turned round, and that is said
    // four milliseconds after it began.
    song.play_with(&mut *g, 0, &mut l, &mut r, &[64], &mut |g, at| {
        if at == 48_000 + 192 {
            g.turn(p::REVERSE_ALL, 1.0);
        }
        if at == 72_000 + 192 {
            g.turn(p::REVERSE_ALL, 0.0);
        }
    });
    for u in 600..24_000 - 150 {
        let turned = x[48_000 - 1 - 144 - u];
        assert!((l[48_000 + u] - turned).abs() < 1e-6, "{u}");
        assert!((l[72_000 + u] - x[72_000 + u]).abs() < 1e-6, "{u}");
    }
}

#[test]
fn a_hit_begins_a_slice_of_its_own() {
    let song = Song::at(48_000.0, 120.0);
    let mut sets = only(Kind::Silence, 1.0);
    sets.extend([(p::BEGINS, 1.0), (p::HIT, -20.0), (p::CHOP, 4.0)]);
    let mut g = ready(RATE, &sets);
    let n = 48_000 * 3;
    let mut x = tone(300.0, 0.02, n);
    for at in [30_011, 71_003, 100_000] {
        for k in 0..2_000 {
            x[at + k] += 0.5 * (-(k as f32) / 400.0).exp();
        }
    }
    let (mut l, mut r) = (x.clone(), x.clone());
    song.play(&mut *g, 0, &mut l, &mut r, &[256]);
    // As it is until the hit, silent soon after it and for a sixteenth, and
    // then as it was.
    for at in [30_011, 71_003, 100_000] {
        assert!(l[at - 3_000..at] == x[at - 3_000..at]);
        assert!(peak(&l[at + 260..at + 5_700]) == 0.0, "after {at}");
        assert!(l[at + 6_100..at + 9_000] == x[at + 6_100..at + 9_000]);
    }
}

#[test]
fn turning_things_while_it_plays_does_not_click() {
    let song = Song::at(48_000.0, 120.0);
    let x = tone(200.0, 0.5, 48_000 * 6);
    let sharp = bend(&x);
    for (id, to) in [
        (p::MIX, 0.0),
        (p::OUTPUT, -12.0),
        (p::TONE, -0.6),
        (p::TONE, 0.6),
        (p::HOLD, 1.0),
        (p::REVERSE_ALL, 1.0),
        (p::CHOP, 6.0),
        (p::DENSITY, 0.0),
        (p::MODE, 1.0),
    ] {
        let mut sets = only(Kind::Reverse, 1.0);
        sets.extend([(p::SMOOTH, 5.0), (p::DENSITY, 1.0)]);
        let mut g = ready(RATE, &sets);
        // What is drawn is another cut of the same, and nothing that crackles
        // by itself.
        let mut pattern = Pattern::empty();
        (0..32)
            .step_by(3)
            .for_each(|n| pattern.set(n, Kind::Reverse, 1.0));
        let bytes = pattern.to_bytes();
        g.takes_state().unwrap().put_state(Some(&bytes));
        let (mut l, mut r) = (x.clone(), x.clone());
        song.play_with(&mut *g, 0, &mut l, &mut r, &[64], &mut |g, at| {
            if at == 64 * 2_300 {
                g.turn(id, to);
            }
            if at == 64 * 3_100 {
                let was = sets.iter().rev().find(|s| s.0 == id).map_or(0.0, |s| s.1);
                g.turn(id, if id == p::MIX { 1.0 } else { was });
            }
        });
        let got = bend(&l[96_000..]);
        assert!(got < 8.0 * sharp, "{id} to {to}: {got} for {sharp}");
    }
}

#[test]
fn it_costs_nothing_with_nothing_to_do_and_ends_when_the_sound_does() {
    let song = Song::at(48_000.0, 120.0);
    let mut sets = busy();
    sets.push((p::HOLD, 0.0));
    let mut g = ready(RATE, &sets);
    let mut x = drums(&song, 0, 48_000 * 30);
    x[96_000..].fill(0.0);
    let (mut l, mut r) = (x.clone(), x.clone());
    song.play(&mut *g, 0, &mut l, &mut r, &[256]);
    // What is on the tape can come up for as long as it is.
    let end = 96_000 + 48_000 * 12;
    assert!(l[end..].iter().chain(&r[end..]).all(|x| *x == 0.0));
}

#[test]
fn what_is_on_the_shelf_is_as_loud_as_what_goes_in() {
    let (x, y) = song::music(48_000 * 24, RATE, 120.0);
    let was = 0.5 * (rms(&x).powi(2) + rms(&y).powi(2));
    let mut off = Vec::new();
    for preset in applause_dsp::shelf::presets(BuiltinId::Glitch) {
        let mut g = ready(RATE, &preset.sets);
        g.takes_state().unwrap().put_state(preset.state.as_deref());
        let (mut l, mut r) = (x.clone(), y.clone());
        Song::at(48_000.0, 120.0).play(&mut *g, 0, &mut l, &mut r, &[512]);
        let now = 0.5 * (rms(&l).powi(2) + rms(&r).powi(2));
        let (louder, top) = (10.0 * (now / was).log10(), peak(&l).max(peak(&r)));
        println!("{:24} {louder:+5.1} dB, peak {top:.2}", preset.name);
        if louder.abs() > 2.0 || top > 1.0 {
            off.push((preset.name, louder, top));
        }
    }
    assert!(off.is_empty(), "{off:?}");
}

#[test]
fn a_side_chain_nobody_asked_it_to_follow_changes_nothing() {
    let song = Song::at(48_000.0, 120.0);
    let mut sets = only(Kind::Silence, 1.0);
    // It follows the sound, which is how it comes.
    sets.extend([(p::BEGINS, 1.0), (p::HIT, -20.0), (p::CHOP, 4.0)]);
    let mut x = tone(300.0, 0.02, 48_000 * 2);
    for k in 0..2_000 {
        x[30_011 + k] += 0.5 * (-(k as f32) / 400.0).exp();
    }
    let run = |side: bool| {
        let mut g = ready(RATE, &sets);
        let (mut l, mut r) = (x.clone(), x.clone());
        song.play_with(&mut *g, 0, &mut l, &mut r, &[256], &mut |g, _| {
            if side {
                g.set_sidechain(&[0.0; 256]);
            }
        });
        l
    };
    let alone = run(false);
    assert!(peak(&alone[30_011 + 260..30_011 + 5_700]) == 0.0);
    assert!(run(true) == alone, "the hit was not heard");
}
