//! **The organ, measured**: its wheels where the gears put them, folded back
//! where there are no more, its percussion struck once, its vibrato as deep as
//! the line is long, and the same from wherever the song is started.
//!
//! What is measured is printed: `--nocapture` shows the tables. The rotary
//! speaker has its own tests, beside it.

use applause_dsp_shared as _;

mod played;

use applause_dsp::keys::organ::manuals::wheel;
use applause_dsp::keys::organ::params::param as p;
use applause_dsp::keys::organ::wheels::hertz;
use applause_dsp::keys::organ::{presets, Organ};
use played::*;

/// The upper drawbars so far out, and nothing on them but the wheels.
fn bare(bars: [u8; 9]) -> Vec<(u32, f32)> {
    let mut sets: Vec<(u32, f32)> = bars
        .into_iter()
        .enumerate()
        .map(|(k, out)| (p::UPPER + k as u32, f32::from(out)))
        .collect();
    sets.extend([
        (p::ROTARY, 0.0),
        (p::DRIVE, 0.0),
        (p::LEAK, 0.0),
        (p::DIRT, 0.0),
        (p::CLICK, 0.0),
        (p::SHARE, 0.0),
    ]);
    sets
}

fn with(bars: [u8; 9], more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let mut sets = bare(bars);
    sets.extend_from_slice(more);
    sets
}

fn heard(sets: &[(u32, f32)], what: &[(f32, Do)], seconds: f32) -> [Vec<f32>; 2] {
    play(&mut Organ::new(), sets, what, seconds, How::default())
}

const ONLY_8: [u8; 9] = [0, 0, 8, 0, 0, 0, 0, 0, 0];

#[test]
fn every_key_sounds_the_wheel_its_gears_turn() {
    println!("key  wheel  by the gears    heard   cents from a piano");
    for key in 36..=96 {
        let [x, _] = heard(&bare(ONLY_8), &[(0.0, On(key, 1.0))], 0.6);
        let w = wheel(i32::from(key), 2);
        let hz = pitch(cut(&x, 0.1, 0.6, RATE), hertz(w), RATE);
        println!(
            "{key:3}  {:3}  {:9.3} Hz  {hz:9.3} Hz  {:+.2}",
            w + 1,
            hertz(w),
            cents(hz, key_hz(key))
        );
        assert!(cents(hz, hertz(w)).abs() < 0.05);
        assert!(cents(hz, key_hz(key)).abs() < 1.4);
    }
}

#[test]
fn the_top_drawbar_folds_back_where_the_wheels_run_out() {
    let top = [0, 0, 0, 0, 0, 0, 0, 0, 8];
    for (key, down) in [(60, 0), (78, 0), (79, 1), (90, 1), (91, 2), (96, 2)] {
        let [x, _] = heard(&bare(top), &[(0.0, On(key, 1.0))], 0.6);
        let want = 8.0 * key_hz(key) / f64::from(1 << down);
        let hz = pitch(cut(&x, 0.1, 0.6, RATE), want, RATE);
        println!("1′ at key {key}: {hz:.1} Hz, {down} octaves down");
        assert!(cents(hz, want).abs() < 2.0);
        assert!(db(part(cut(&x, 0.1, 0.6, RATE), hz, RATE).0) > -50.0);
    }
}

/// How loud what is at `hz` is every hundredth of a second.
fn follow(x: &[f32], hz: f64) -> Vec<f64> {
    x.as_chunks::<480>()
        .0
        .iter()
        .map(|x| part(x, hz, RATE).0)
        .collect()
}

#[test]
fn the_percussion_is_struck_once_and_again_only_when_every_key_is_up() {
    let struck = |fast: f32, soft: f32| {
        with(
            ONLY_8,
            &[
                (p::PERCUSSION, 1.0),
                (p::FAST, fast),
                (p::SOFT, soft),
                (p::TAKES, 1.0),
            ],
        )
    };
    // The third harmonic of middle C, and of the G over it.
    let (c, g) = (hertz(wheel(60, 4)), hertz(wheel(67, 4)));
    // Held: it dies as fast as it says.
    for (fast, want) in [(0.0, 4.0), (1.0, 1.1)] {
        let [x, _] = heard(&struck(fast, 0.0), &[(0.0, On(60, 1.0))], 1.0);
        let all = follow(&x, c);
        let long = 60.0 * 0.5 / (db(all[10]) - db(all[60]));
        println!("percussion, decay {fast}: down by 60 dB in {long:.2} s");
        assert!((long / want - 1.0).abs() < 0.05);
    }
    // While one is down another is not struck; with all up, it is.
    let legato = [(0.0, On(60, 1.0)), (0.6, On(67, 1.0)), (0.7, Off(60))];
    let apart = [(0.0, On(60, 1.0)), (0.5, Off(60)), (0.6, On(67, 1.0))];
    let at = |what: &[(f32, Do)]| {
        let [x, _] = heard(&struck(1.0, 0.0), what, 1.0);
        db(follow(&x, g)[62])
    };
    let (tied, struck_again) = (at(&legato), at(&apart));
    println!("the second key: {tied:.0} dB tied to the first, {struck_again:.0} dB after a rest");
    assert!(struck_again - tied > 25.0);
    // Soft is under normal, and normal puts the drawbars back.
    let level = |sets: &[(u32, f32)], hz: f64| {
        let [x, _] = heard(sets, &[(0.0, On(60, 1.0))], 0.5);
        db(follow(&x, hz)[4])
    };
    let eight = hertz(wheel(60, 2));
    let (normal, soft) = (struck(1.0, 0.0), struck(1.0, 1.0));
    assert!(level(&normal, c) - level(&soft, c) > 4.0);
    let back = level(&soft, eight) - level(&normal, eight);
    println!("normal percussion turns the drawbars down by {back:.1} dB");
    assert!((back - 3.0).abs() < 0.4);
}

#[test]
fn the_percussion_takes_the_last_drawbar_for_itself() {
    let last = [0, 0, 8, 0, 0, 0, 0, 0, 8];
    let hz = hertz(wheel(60, 8));
    let level = |more: &[(u32, f32)]| {
        let [x, _] = heard(&with(last, more), &[(0.0, On(60, 1.0))], 0.4);
        db(follow(&x, hz)[30])
    };
    let on = (p::PERCUSSION, 1.0);
    assert!(level(&[]) > -50.0);
    assert!(level(&[on]) < -90.0);
    assert!(level(&[on, (p::TAKES, 0.0)]) > -55.0);
}

#[test]
fn the_vibrato_is_as_deep_as_the_line_is_long() {
    let hz = hertz(wheel(69, 2));
    println!("440 Hz through the scanner: cents either way, turns a second");
    let mut was = 0.0;
    for (kind, name, sections) in [(0, "V1", 6.0), (2, "V2", 12.0), (4, "V3", 18.0)] {
        let sets = with(
            ONLY_8,
            &[(p::VIBRATO, kind as f32), (p::VIBRATO_UPPER, 1.0)],
        );
        let [x, _] = heard(&sets, &[(0.0, On(69, 1.0))], 3.0);
        let x = cut(&x, 0.3, 3.0, RATE);
        // Turns are counted from where it crosses nothing on its way up.
        let ups: Vec<f64> = (1..x.len())
            .filter(|&n| x[n - 1] < 0.0 && x[n] >= 0.0)
            .map(|n| n as f64 - f64::from(x[n] / (x[n] - x[n - 1])))
            .collect();
        let all: Vec<f64> = ups
            .windows(9)
            .map(|w| cents(8.0 * f64::from(RATE) / (w[8] - w[0]), hz))
            .collect();
        let most = all.iter().fold(0.0f64, |m, c| m.max(*c));
        let least = all.iter().fold(0.0f64, |m, c| m.min(*c));
        // How often it goes from under to over.
        let mut over = false;
        let mut times = Vec::new();
        for (c, at) in all.iter().zip(&ups) {
            if !over && *c > 0.3 * most {
                times.push(*at);
            }
            over = if over {
                *c > 0.3 * least
            } else {
                *c > 0.3 * most
            };
        }
        let rate = (times.len() - 1) as f64 * f64::from(RATE) / (times[times.len() - 1] - times[0]);
        // Out and back in a turn, at one speed.
        let late = sections * (0.5f64 * 0.004e-6).sqrt();
        let want = 1200.0 * (1.0 + late * 2.0 * 6.86).log2();
        println!("{name}: {most:+.1} {least:+.1}, {rate:.2} a second; the line says {want:.1}");
        assert!((rate - 6.86).abs() < 0.1);
        assert!(most > 0.8 * want && most < 1.9 * want && most > was);
        was = most;
    }
    // The chorus is half of it and half of what has not been there.
    let sets = with(ONLY_8, &[(p::VIBRATO, 5.0), (p::VIBRATO_UPPER, 1.0)]);
    let [x, _] = heard(&sets, &[(0.0, On(96, 1.0))], 1.5);
    let all = follow(cut(&x, 0.3, 1.5, RATE), hertz(wheel(96, 2)));
    let (least, most) = all
        .iter()
        .fold((1e9f64, 0.0f64), |(a, b), x| (a.min(*x), b.max(*x)));
    println!(
        "C3 at 2093 Hz: {:.0} dB between its loudest and its softest",
        db(most / least)
    );
    assert!(db(most / least) > 6.0);
}

#[test]
fn a_key_clicks_as_much_as_it_is_let() {
    let click = |much: f32| {
        let [x, _] = heard(
            &with(ONLY_8, &[(p::CLICK, much)]),
            &[(0.1, On(60, 0.8))],
            0.3,
        );
        // What is over 3 kHz, where the note itself has nothing.
        let x = cut(&x, 0.09, 0.115, RATE);
        let high: f64 = (30..100)
            .map(|k| part(x, 100.0 * f64::from(k), RATE).0.powi(2))
            .sum();
        db(high.sqrt())
    };
    let (none, some, all) = (click(0.0), click(45.0), click(100.0));
    println!("over 3 kHz as a key goes down: {none:.0}, {some:.0} and {all:.0} dB");
    assert!(all > some + 4.0 && some > none + 4.0);
}

#[test]
fn two_keys_on_one_wheel_do_not_get_it_twice() {
    // 4′ of a key and 8′ of the one an octave over it are one wheel.
    let bars = [0, 0, 8, 8, 0, 0, 0, 0, 0];
    let hz = hertz(wheel(72, 2));
    let level = |share: f32, keys: &[u8]| {
        let what: Vec<(f32, Do)> = keys.iter().map(|k| (0.0, On(*k, 1.0))).collect();
        let [x, _] = heard(&with(bars, &[(p::SHARE, share)]), &what, 0.4);
        db(part(cut(&x, 0.1, 0.4, RATE), hz, RATE).0)
    };
    let more = |share: f32| level(share, &[60, 72]) - level(share, &[72]);
    let (free, shared) = (more(0.0), more(100.0));
    println!("the second key adds {free:.1} dB, or {shared:.1} with the wheel shared");
    assert!(free > 5.0 && shared < free - 2.0 && shared > 0.5);
}

#[test]
fn the_keyboard_is_split_where_it_is_told_to_be() {
    let mut sets = bare(ONLY_8);
    sets.extend([
        (p::LOWER_BELOW, 60.0),
        (p::PEDALS_BELOW, 40.0),
        (p::LOWER + 2, 0.0),
        (p::LOWER + 3, 8.0),
        (p::PEDALS, 8.0),
        (p::PEDALS + 1, 0.0),
    ]);
    // Each manual has another drawbar out, so each says which it is.
    // The pedals' 16′ has some of what is over it, as it was wired.
    for (key, times, least) in [(60, 1.0, 40.0), (59, 2.0, 40.0), (39, 0.5, 15.0)] {
        let [x, _] = heard(&sets, &[(0.0, On(key, 1.0))], 0.5);
        let x = cut(&x, 0.1, 0.5, RATE);
        let mine = part(x, times * key_hz(key), RATE).0;
        for other in [0.5, 1.0, 2.0] {
            if other != times {
                let over = db(mine / part(x, other * key_hz(key), RATE).0);
                assert!(over > least, "{key}: {over:.0} dB over {other}");
            }
        }
    }
}

#[test]
fn a_key_let_go_is_over_and_the_pedal_holds_it() {
    let run = |pedal: u8, does: f32| {
        let sets = with(ONLY_8, &[(p::PEDAL, does)]);
        let what = [
            (0.0, Cc(64, pedal)),
            (0.0, On(60, 1.0)),
            (0.3, Off(60)),
            (0.8, Cc(64, 0)),
        ];
        let [x, _] = heard(&sets, &what, 1.4);
        (
            db(rms(cut(&x, 0.4, 0.7, RATE))),
            peak(cut(&x, 1.2, 1.4, RATE)),
        )
    };
    let (off, on, turns) = (run(0, 0.0), run(127, 0.0), run(127, 1.0));
    println!(
        "{:.0} dB a tenth of a second after, {:.0} with the pedal down",
        off.0, on.0
    );
    assert!(off.0 < -80.0 && on.0 > -40.0 && turns.0 < -80.0);
    assert!(off.1 == 0.0 && on.1 == 0.0);
}

/// Everything at once, on all three manuals.
fn busy(from: f32) -> Vec<(f32, Do)> {
    let mut what = vec![
        (from + 0.10, Cc(1, 127)),
        (from + 0.15, Cc(11, 70)),
        (from + 0.2, Bend(4000)),
        (from + 0.3, Bend(0)),
    ];
    for (k, key) in [36, 43, 52, 55, 60, 64, 67, 72, 84, 96]
        .into_iter()
        .enumerate()
    {
        what.push((from + 0.011 * k as f32, On(key, 0.1 * k as f32 + 0.1)));
        what.push((from + 0.35 + 0.007 * k as f32, Off(key)));
    }
    what
}

fn everything() -> Vec<(u32, f32)> {
    vec![
        (p::LOWER_BELOW, 60.0),
        (p::PEDALS_BELOW, 45.0),
        (p::PERCUSSION, 1.0),
        (p::VIBRATO_UPPER, 1.0),
        (p::DRIVE, 60.0),
        (p::CLICK, 100.0),
    ]
}

#[test]
fn the_size_of_the_blocks_does_not_change_a_bit_of_it() {
    let run = |blocks: &'static [usize]| {
        let how = How {
            blocks,
            ..How::default()
        };
        play(&mut Organ::new(), &everything(), &busy(0.013), 0.8, how)
    };
    let whole = run(&[512]);
    assert!(peak(&whole[0]) > 0.05);
    for blocks in [&[1][..], &[7, 64, 3], &[256], &[13]] {
        assert_eq!(whole, run(blocks), "{blocks:?}");
    }
}

#[test]
fn eight_at_a_time_is_four_at_a_time_to_the_bit() {
    let run = |plain: bool| {
        let mut organ = Organ::new();
        if plain {
            organ.plainly();
        }
        play(&mut organ, &everything(), &busy(0.0), 0.6, How::default())
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn a_passage_is_the_same_from_wherever_the_song_is_started() {
    // From the song's beginning, with something before it and a rest; and from
    // half a second before it.
    let play_from = |from: f32, before: bool| {
        let mut what = busy(5.0 - from);
        if before {
            what.extend([(0.5, On(50, 1.0)), (1.0, Off(50))]);
        }
        let how = How {
            song: Some((from * RATE) as i64),
            ..How::default()
        };
        let [l, _] = play(&mut Organ::new(), &everything(), &what, 5.8 - from, how);
        l
    };
    let (whole, part) = (play_from(0.0, true), play_from(4.5, false));
    let from = (4.9 * RATE) as usize;
    let there = (0.4 * RATE) as usize;
    let n = (0.8 * RATE) as usize;
    let (a, b) = (&whole[from..from + n], &part[there..there + n]);
    assert!(peak(a) > 0.05);
    let off = a
        .iter()
        .zip(b)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    println!("{off:.1e} apart");
    assert_eq!(a, b);
}

#[test]
fn the_wheels_and_the_rotors_do_not_stop_between_notes() {
    // With no song: the second of two keys is not where the first was.
    let what = [(0.0, On(60, 1.0)), (0.1, Off(60)), (1.0007, On(60, 1.0))];
    let [x, _] = heard(&with(ONLY_8, &[]), &what, 1.2);
    let from = (1.0007 * RATE) as usize;
    let off: f32 = x[..4000]
        .iter()
        .zip(&x[from..])
        .map(|(a, b)| (a - b).abs())
        .sum();
    assert!(off > 1.0, "{off}");
}

#[test]
fn it_is_in_tune_at_every_rate_and_bends() {
    for rate in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for (bend, semis) in [(0, 0.0), (8191, 2.0), (-8192, -2.0)] {
            let how = How {
                rate,
                ..How::default()
            };
            let what = [(0.0, On(69, 1.0)), (0.0, Bend(bend))];
            let [x, _] = play(&mut Organ::new(), &bare(ONLY_8), &what, 0.6, how);
            let want = 440.0 * f64::exp2(semis / 12.0);
            let off = cents(pitch(cut(&x, 0.1, 0.6, rate), want, rate), want);
            assert!(off.abs() < 0.1, "{rate}, {bend}: {off:+.3}");
        }
    }
}

#[test]
fn every_sound_is_as_loud_as_the_next_and_none_is_over_the_top() {
    let mut wrong = String::new();
    for preset in presets() {
        let (is, top) = chord(&mut Organ::new(), preset);
        println!("{:34} {is:6.1} LUFS  {top:5.1} dB at most", preset.name);
        if (is - CHORD).abs() > 1.0 || top > -0.1 {
            let at = preset.sets.iter().find(|s| s.0 == p::VOLUME).unwrap().1;
            wrong += &format!("{}: volume {:.1}\n", preset.name, at + CHORD - is);
        }
    }
    assert!(wrong.is_empty(), "to be as loud:\n{wrong}");
}

#[test]
fn every_sound_swings_as_far_up_as_down() {
    for preset in presets() {
        let what: Vec<(f32, Do)> = [40, 52, 59, 64].map(|k| (0.0, On(k, 0.8))).to_vec();
        let sides = play(&mut Organ::new(), &preset.sets, &what, 2.0, How::default());
        for y in sides {
            let mean = y.iter().sum::<f32>() / y.len() as f32;
            assert!(mean.abs() < 1e-3, "{}: {mean:.5}", preset.name);
        }
    }
}
