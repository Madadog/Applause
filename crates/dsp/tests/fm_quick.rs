//! **What moves something at the speed of sound in the FM synthesiser**: an
//! operator, the filter or a quick LFO in a slot makes the tones it is to make,
//! wherever it goes; it is there whether it is heard or not; it agrees with what
//! the matrix does and with what a slow LFO does; and nothing of it clicks or
//! depends on how the blocks are cut.

mod measure;
mod operators;

use applause_dsp_shared as _;

use applause_dsp::fm::params::{self, cell, env, knob, lfo, op};
use applause_dsp::fm::{board, dest, source};
use applause_dsp::parts::pace;
use applause_dsp::parts::wide::Path;
use applause_plugin::Plugin;
use measure::{db, peak, rms};
use operators::*;

/// The second and the third operator, which are neither heard nor in the matrix.
const SECOND: usize = source::OP + 1;
const THIRD: usize = source::OP + 2;
const TONE: u8 = 45;

/// A tenth of what it is played at, and three times the note for the second, both
/// steady; and `n` more slots after that.
fn pair(more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let sets = [
        (op(0, knob::COARSE), 10.0),
        (op(1, knob::COARSE), 3.0),
        (op(2, knob::COARSE), 1.0),
    ];
    with(&[&sets[..], more].concat())
}

/// How far `a` is from `b`, in dB under `b`.
fn apart(a: &[f32], b: &[f32]) -> f32 {
    let off: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
    db(rms(&off).max(1e-9)) - db(rms(b).max(1e-9))
}

/// The first `n` samples of a note.
fn begun(sets: &[(u32, f32)], n: usize) -> Vec<f32> {
    let [l, _] = play(&mut synth(RATE, sets), n, &[on(0, TONE)], &[512]);
    l
}

/// How much there is of the tenth of the note's partials and of those three and six
/// away from it, on either side, as a share of an operator that is all the way up.
fn tones(sets: &[(u32, f32)]) -> [f64; 5] {
    let x = held(RATE, sets, TONE);
    [4.0, 7.0, 10.0, 13.0, 16.0].map(|n| 4.0 * at(&x, n * hz(TONE), RATE.into()))
}

fn near(what: &str, is: [f64; 5], to_be: [f64; 5], by: f64) {
    let off = is.iter().zip(to_be).map(|(a, b)| (a - b).abs());
    let off = off.fold(0.0, f64::max);
    println!("{what:10} {is:.4?}, to be {to_be:.4?}");
    assert!(off < by, "{what}: {is:.4?} and {to_be:.4?}");
}

/// The Bessel functions of an imaginary number, by the sum they are: what a tone
/// is whose loudness goes up and down by so many e-fold.
fn swell(n: i32, x: f64) -> f64 {
    let steps = 2_000;
    let sum: f64 = (0..steps)
        .map(|k| {
            let t = std::f64::consts::PI * (f64::from(k) + 0.5) / f64::from(steps);
            (x * t.cos()).exp() * (f64::from(n) * t).cos()
        })
        .sum();
    sum / f64::from(steps)
}

#[test]
fn an_operator_in_a_slot_makes_the_tones_it_is_to_make() {
    let own = |what: usize| dest::op(what, 0);
    let by = |to: usize, amount: f32, more: &[(u32, f32)]| {
        tones(&pair(&[&slot(0, SECOND, to, amount), more].concat()))
    };
    // A phase, by a quarter of a turn: the formula for FM.
    let j = |n: i32, x: f64| bessel(n, x).abs();
    let side = |x: f64| [j(2, x), j(1, x), j(0, x), j(1, x), j(2, x)];
    let turn = std::f64::consts::TAU * 0.25;
    near(
        "phase",
        by(own(dest::OP_PHASE), 0.25, &[]),
        side(turn),
        3e-3,
    );
    // A pitch, by a tenth of a semitone.
    let reach = |to: usize, by: f32| board().dests[to].amount(by);
    let far = 0.1 / 12.0 * std::f64::consts::LN_2 * 10.0 / 3.0;
    let tenth = reach(own(dest::OP_PITCH), 0.1);
    near(
        "pitch",
        by(own(dest::OP_PITCH), tenth, &[]),
        side(far),
        2e-3,
    );
    near("all", by(dest::PITCH, tenth, &[]), side(far), 2e-3);
    // A knob that is squared, at a half and moved by a fifth either way.
    let (a, x) = (0.5, 0.2);
    let square = [x * x / 4.0, a * x, a * a + x * x / 2.0, a * x, x * x / 4.0];
    let half = |what: u32| [(op(0, what), 0.5)];
    near(
        "level",
        by(own(dest::LEVEL), 0.2, &half(knob::LEVEL)),
        square,
        1e-3,
    );
    near(
        "output",
        by(own(dest::OUTPUT), 0.2, &half(knob::OUTPUT)),
        square,
        1e-3,
    );
    // The volume, by six decibels either way.
    let up = (6.0f32 / 60.0, 6.0 / 20.0 * std::f64::consts::LN_10);
    let i = |n: i32| swell(n, up.1);
    near(
        "volume",
        by(dest::VOLUME, up.0, &[]),
        [i(2), i(1), i(0), i(1), i(2)],
        5e-3,
    );
}

/// As a slot, and as a knob of the matrix that says the same.
#[test]
fn in_a_slot_or_in_the_matrix_it_is_the_same() {
    let amount = 0.4;
    let turns = params::index(amount);
    let own = dest::op(dest::OP_PHASE, 0);
    let matrix = pair(&[(cell(0, 1), amount)]);
    let as_slot = pair(&slot(0, SECOND, own, turns));
    let (a, b) = (begun(&matrix, 24_000), begun(&as_slot, 24_000));
    println!("a slot and the matrix: {:.1} dB", apart(&b, &a));
    assert!(apart(&b, &a) < -90.0);
}

/// Everything that can follow a source sample by sample, and how far to move it.
fn follows() -> Vec<(usize, f32)> {
    let own = [
        (dest::OP_PITCH, 0.3),
        (dest::LEVEL, 0.3),
        (dest::OUTPUT, 0.3),
        (dest::PLACE, 0.4),
        (dest::OP_PHASE, 0.15),
    ];
    let mut all: Vec<_> = own.map(|(what, by)| (dest::op(what, 0), by)).to_vec();
    all.extend([
        (dest::PITCH, 0.3),
        (dest::VOLUME, 0.1),
        (dest::DEPTH, 0.3),
        (dest::CUTOFF, 0.2),
        (dest::RESONANCE, 0.3),
        (dest::DRIVE, 0.3),
        (dest::FILTER_ENV, 0.1),
        (dest::CELLS + 3, 0.1),
        (dest::CELLS, 0.1),
    ]);
    all
}

/// A sound in which every one of those does something: a table, pushed by itself
/// and by the fourth operator, through a filter.
fn whole(more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let sets = [
        (op(0, knob::COARSE), 2.0),
        (op(0, knob::WAVE), 3.0),
        (op(0, knob::PLACE), 0.5),
        (op(0, knob::LEVEL), 0.7),
        (op(0, knob::OUTPUT), 0.7),
        (cell(0, 3), 0.3),
        (cell(0, 0), 0.1),
        (params::FILTER, 2.0),
        (params::CUTOFF, 1_500.0),
        (params::RESONANCE, 2.0),
        (params::DRIVE, 0.3),
        (params::FILTER_ENV, 0.1),
    ];
    let held = [(params::FILTER_ENVELOPE + env::SUSTAIN, 1.0)];
    with(&[&sets[..], &held, more].concat())
}

/// The LFO at just under the speed from which it is followed sample by sample and
/// at just over it: that is the same LFO.
#[test]
fn slow_and_quick_are_the_same_lfo() {
    let rate = params::lfo(1) + lfo::RATE;
    let mut wrong = Vec::new();
    // The two that do not jump: a jump is one where it is quick, and a short way
    // where it is slow.
    for shape in [0.0, 1.0] {
        for (to, by) in follows() {
            let name = &board().dests[to].name;
            let at = |hz: f32| {
                let lfo = [(rate, hz), (params::lfo(1) + lfo::SHAPE, shape)];
                begun(
                    &whole(&[&slot(0, source::LFO + 1, to, by), &lfo[..]].concat()),
                    3_600,
                )
            };
            let (slow, quick) = (at(pace::QUICK), at(pace::QUICK + 0.01));
            let still = begun(&whole(&[]), 3_600);
            let (off, moved) = (apart(&quick, &slow), apart(&still, &slow));
            println!("{shape} {name:28} {off:6.1} dB, and without it {moved:6.1}");
            assert!(slow != quick, "{name}");
            if off > -30.0 || off > moved - 20.0 {
                wrong.push((name, shape, off));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// An LFO that is so many times the note is what an operator is that does that, to
/// within a sample.
#[test]
fn an_lfo_at_the_notes_frequency_is_an_operator() {
    let first = params::lfo(1);
    let mut wrong = Vec::new();
    for (to, by) in follows() {
        let name = &board().dests[to].name;
        let of = |from: usize| {
            let sets = [
                (first + lfo::SYNC, pace::NOTE),
                (first + lfo::RATIO, pace::ONCE + 2.0),
                (op(1, knob::COARSE), 3.0),
                (op(1, knob::ENVELOPE) + env::ATTACK, 0.0),
            ];
            begun(&whole(&[&slot(0, from, to, by), &sets[..]].concat()), 9_600)
        };
        let (operator, tuned) = (of(SECOND), of(source::LFO + 1));
        let off = apart(&tuned[2_400..], &operator[2_400..]);
        println!("{name:28} {off:6.1} dB");
        if off > -25.0 {
            wrong.push((name, off));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Whether it is switched on says whether it is heard and goes into the matrix, and
/// nothing about the slots.
#[test]
fn a_source_runs_whether_it_is_switched_on_or_not() {
    let pushed = pair(&slot(0, SECOND, dest::op(dest::OP_PHASE, 0), 0.2));
    let to_be = begun(&pushed, 9_600);
    assert!(apart(&begun(&pair(&[]), 9_600), &to_be) > -10.0);
    let more = |more: &[(u32, f32)]| begun(&[&pushed[..], more].concat(), 9_600);
    let off = (op(1, knob::ON), 0.0);
    assert!(more(&[off]) == to_be);
    // Off, it is not heard though its output is up, nor does the matrix have it.
    let up = [(op(1, knob::OUTPUT), 0.8), (cell(0, 1), 0.5)];
    assert!(more(&[&up[..], &[off]].concat()) == to_be);
    assert!(apart(&more(&up), &to_be) > -10.0);
    // And one that pushes it is there too, as far as that is on.
    let third = (cell(1, 2), 0.5);
    let both = more(&[third]);
    assert!(apart(&both, &to_be) > -20.0);
    assert!(more(&[third, off]) == both);
    assert!(more(&[third, off, (op(2, knob::ON), 0.0)]) == to_be);
}

/// The second source of slot `n`.
fn second(n: u32, by: usize) -> (u32, f32) {
    (board().via(n).unwrap(), by as f32)
}

/// A slot with a second source: one of them quick, or both.
#[test]
fn the_second_source_says_how_far() {
    let to = dest::op(dest::OP_PHASE, 0);
    let via = |by: usize| second(0, by);
    let wheel = |at: f32| {
        // A macro, which stays where it is put.
        let sets = [
            &slot(0, SECOND, to, 0.25)[..],
            &[via(source::MACROS), (params::macro_at(0), at)],
        ];
        tones(&pair(&sets.concat()))
    };
    let turn = |part: f64| std::f64::consts::TAU * 0.25 * part;
    let j = |n: i32, x: f64| bessel(n, x).abs();
    let side = |x: f64| [j(2, x), j(1, x), j(0, x), j(1, x), j(2, x)];
    near("half", wheel(0.5), side(turn(0.5)), 3e-3);
    near("none", wheel(0.0), side(0.0), 3e-3);
    // The other way about it is the same.
    let turned = [
        &slot(0, source::MACROS, to, 0.25)[..],
        &[via(SECOND), (params::macro_at(0), 0.5)],
    ];
    near(
        "turned",
        tones(&pair(&turned.concat())),
        side(turn(0.5)),
        3e-3,
    );
    // Three times the note and once the note, and squared: what is two and four
    // times the note away on either side.
    let two = [
        &slot(0, SECOND, dest::op(dest::OUTPUT, 0), 0.2)[..],
        &[via(THIRD), (op(0, knob::OUTPUT), 0.5)],
    ];
    let x = held(RATE, &pair(&two.concat()), TONE);
    let is = [6.0, 7.0, 8.0, 12.0, 13.0, 14.0].map(|n| 4.0 * at(&x, n * hz(TONE), RATE.into()));
    println!("both {is:.4?}");
    for (is, to_be) in is.iter().zip([0.0475, 0.0, 0.045, 0.045, 0.0, 0.0475]) {
        assert!((is - to_be).abs() < 2e-3, "{is:.4?}");
    }
}

/// The matrix makes sums and differences of the two, all of them whole numbers of
/// times the note. Whatever is elsewhere has come back from over the top.
#[test]
fn it_whistles_no_more_than_the_matrix_does() {
    let mut wrong = Vec::new();
    for pitch in [60, 84] {
        for table in [0.0, 3.0] {
            let sets = |more: &[(u32, f32)]| {
                let own = [(op(0, knob::WAVE), table), (params::FILTER_ENV, 0.0)];
                whole(&[&own[..], more].concat())
            };
            let off = |more: &[(u32, f32)]| {
                let x = held(RATE, &sets(more), pitch);
                strangers(&x, hz(pitch), RATE.into(), 20_000.0)
            };
            let matrix = off(&[(cell(0, 1), 0.4)]);
            println!("{pitch} {table} the matrix: {matrix:.1} dB");
            for (to, by) in follows() {
                let name = &board().dests[to].name;
                let pitched = [dest::PITCH, dest::op(dest::OP_PITCH, 0)].contains(&to);
                let is = match to {
                    _ if to == dest::op(dest::OP_PHASE, 0) => {
                        off(&slot(0, SECOND, to, params::index(0.4)))
                    }
                    // That goes by octaves, and so its middle goes up and nothing is
                    // at whole numbers: what is there at twice the rate is right.
                    _ if pitched => {
                        let of = |quality: f32| {
                            let more =
                                [&slot(0, SECOND, to, by)[..], &[(params::QUALITY, quality)]];
                            spectrum(&held(RATE, &sets(&more.concat()), pitch))
                        };
                        let (good, best) = (of(1.0), of(2.0));
                        let all: f64 = best.iter().sum();
                        let top = (20_000.0 / f64::from(RATE) * 2.0 * best.len() as f64) as usize;
                        let near = |k: usize| best[k.saturating_sub(6)..k + 7].iter().sum::<f64>();
                        let more = (0..top).map(|k| good[k] - near(k)).filter(|x| *x > 0.0);
                        10.0 * (more.sum::<f64>() / all).max(1e-30).log10()
                    }
                    _ => off(&slot(0, SECOND, to, by)),
                };
                println!("{pitch} {table} {name}: {is:.1} dB");
                if is > (matrix + 3.0).max(-60.0) {
                    wrong.push((pitch, table, name, is));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// What comes out of the filter moves what goes into it.
#[test]
fn the_filter_is_a_source_too() {
    let sets = |more: &[(u32, f32)]| {
        let filter = [(params::FILTER, 2.0), (params::CUTOFF, 900.0)];
        with(&[&filter[..], &[(op(0, knob::COARSE), 2.0)], more].concat())
    };
    let still = begun(&sets(&[]), 24_000);
    for (to, by) in [
        (dest::op(dest::OP_PHASE, 0), 0.2),
        (dest::CUTOFF, 0.2),
        (dest::VOLUME, 0.05),
    ] {
        let x = begun(&sets(&slot(0, source::FILTER, to, by)), 24_000);
        let name = &board().dests[to].name;
        println!("{name}: {:.1} dB", apart(&x, &still));
        assert!(apart(&x, &still) > -30.0 && peak(&x) < 1.0, "{name}");
        // One note's filter is all it has to do with, so it is as steady as that.
        let off = strangers(&x[24_000 - 16_384..], hz(TONE) * 2.0, RATE.into(), 20_000.0);
        assert!(off < -60.0, "{name}: {off}");
    }
    // With no filter it is what would have gone into one: as with one that is wide
    // open, but for what that turns the highest tones by.
    let of = |more: &[(u32, f32)]| {
        let own = [
            &slot(0, source::FILTER, dest::VOLUME, 0.05)[..],
            &[(params::RESONANCE, 0.5)],
        ];
        begun(&sets(&[&own.concat()[..], more].concat()), 9_600)
    };
    let none = of(&[(params::FILTER, 0.0)]);
    let open = of(&[(params::FILTER, 1.0), (params::CUTOFF, 20_000.0)]);
    let still = begun(&sets(&[(params::FILTER, 0.0)]), 9_600);
    println!(
        "off and open: {:.1} dB, {:.1}",
        apart(&none, &open),
        apart(&still, &open)
    );
    assert!(apart(&none, &open) < apart(&still, &open) - 6.0);
}

/// What cannot go as fast is moved by what the source is on average: here a
/// quarter of the time there and the rest nowhere near.
#[test]
fn what_is_slow_goes_by_the_mean() {
    // A note so low that a tick is a small part of a turn.
    let sets = [
        (op(1, knob::FIXED), 1.0),
        (op(1, knob::HZ), 2.0),
        (op(0, knob::COARSE), 4.0),
    ];
    let pan = [&sets[..], &slot(0, SECOND, dest::PAN, 1.0)].concat();
    let [l, r] = play(&mut synth(RATE, &with(&pan)), 24_000, &[on(0, 69)], &[512]);
    let side = |from: usize| {
        let of = |x: &[f32]| rms(&x[from..from + 1_200]);
        (of(&r) - of(&l)) / (of(&r) + of(&l))
    };
    // An eighth of a second is a quarter of a turn.
    assert!(
        side(5_400) > 0.9 && side(17_400) < -0.9,
        "{} {}",
        side(5_400),
        side(17_400)
    );
}

/// Twelve slots of it on every kind of place, with a filter, copies and loops.
fn busy() -> Vec<(u32, f32)> {
    let mut sets = whole(&[
        (params::COPIES, 3.0),
        (params::GLIDE, 0.05),
        (params::VIBRATO, 0.2),
        (params::lfo(0) + lfo::RATE, 90.0),
        (params::lfo(1) + lfo::SYNC, pace::NOTE),
        (params::lfo(1) + lfo::RATIO, pace::ONCE + 1.0),
        (params::lfo(1) + lfo::SHAPE, 2.0),
        (params::lfo(2) + lfo::RATE, 300.0),
        (params::lfo(2) + lfo::SHAPE, 5.0),
        (op(3, knob::WAVE), 2.0),
        (op(4, knob::OUTPUT), 0.4),
        (op(1, knob::ON), 0.0),
        (cell(4, 1), 0.3),
        (cell(3, 0), 0.1),
    ]);
    let from = [
        SECOND,
        source::LFO + 1,
        source::FILTER,
        source::LFO + 2,
        source::OP + 5,
        source::LFO,
    ];
    for (n, (to, by)) in follows().into_iter().enumerate() {
        sets.extend(slot(n as u32, from[n % from.len()], to, 0.5 * by));
    }
    sets.extend([second(2, source::PRESSURE), second(4, source::OP + 3)]);
    sets.extend(slot(14, source::OP + 6, dest::PAN, 0.4));
    sets
}

#[test]
fn it_does_not_matter_how_the_blocks_are_cut_or_which_path_is_taken() {
    let part = [
        on(3, 40),
        on(1_000, 52),
        on(1_007, 59),
        applause_plugin::NoteEvent::ChannelPressure {
            frame: 5_000,
            value: 90,
            channel: 0,
        },
        off(9_001, 52),
        on(12_345, 64),
        applause_plugin::NoteEvent::PitchBend {
            frame: 14_000,
            value: 3_000,
            channel: 0,
        },
        off(20_000, 40),
        off(20_000, 59),
        off(22_222, 64),
    ];
    for (play_as, quality) in [(0.0, 1.0), (1.0, 2.0), (2.0, 0.0)] {
        let sets = [
            &busy()[..],
            &[(params::PLAY, play_as), (params::QUALITY, quality)],
        ]
        .concat();
        let first = play(&mut synth(RATE, &sets), 30_000, &part, &[512]);
        assert!(peak(&first[0]) > 0.05 && peak(&first[0]) < 8.0);
        for sizes in [&[64][..], &[1, 333, 7, 480, 16, 15]] {
            let again = play(&mut synth(RATE, &sets), 30_000, &part, sizes);
            assert!(first == again, "playing as {play_as}, blocks of {sizes:?}");
        }
        for path in Path::all() {
            let again = play(&mut synth(RATE, &sets).on(path), 30_000, &part, &[512]);
            assert!(first == again, "playing as {play_as}, by {path:?}");
        }
    }
}

/// How hard a key is struck, which key it is, or chance: whatever stands still for as
/// long as the note does says where an operator begins, as its own knob would.
#[test]
fn what_stands_still_says_where_an_operator_begins() {
    let own = dest::op(dest::OP_PHASE, 0);
    let by = |phase: f32| begun(&pair(&[(cell(0, 1), 0.3), (op(0, knob::PHASE), phase)]), 4_800);
    let struck = [&[(cell(0, 1), 0.3)], &slot(0, source::VELOCITY, own, 0.25)[..]].concat();
    let is = begun(&pair(&struck), 4_800);
    let off = apart(&is, &by(0.25));
    assert!(off < -90.0, "{off:.1} dB from the same by hand");
    let off = apart(&is, &by(0.0));
    assert!(off > -6.0, "{off:.1} dB from as if there were nothing in the slot");
}

/// Two low sines, the second of which moves something of the first; what is turned
/// while they sound is no sharper than the sharpest there is with it or without.
#[test]
fn a_slot_that_comes_and_goes_does_not_click() {
    let dull = |more: &[(u32, f32)]| {
        let low = [
            (op(0, knob::COARSE), 1.0),
            (op(1, knob::COARSE), 1.0),
            (op(0, knob::OUTPUT), 0.7),
            (op(0, knob::LEVEL), 0.8),
            (cell(0, 3), 0.1),
            (params::FILTER, 2.0),
            (params::CUTOFF, 800.0),
        ];
        with(&[&low[..], more].concat())
    };
    let first = params::lfo(1);
    let b = board();
    let mut wrong = Vec::new();
    for (to, by) in follows()
        .into_iter()
        .filter(|(to, _)| *to != dest::op(dest::PLACE, 0))
    {
        let name = &b.dests[to].name;
        let own = slot(0, SECOND, to, 0.5 * by);
        let wave = slot(0, source::LFO + 1, to, 0.5 * by);
        // What is so to begin with, and what is turned and how.
        let turns: [(&str, Vec<(u32, f32)>, u32, [f32; 2]); 5] = [
            ("its amount", own.to_vec(), b.amount(0), [0.0, 0.5 * by]),
            (
                "its source",
                own.to_vec(),
                b.source(0),
                [0.0, SECOND as f32],
            ),
            ("its place", own.to_vec(), b.dest(0), [0.0, to as f32]),
            ("a switch", own.to_vec(), op(1, knob::ON), [0.0, 1.0]),
            ("an LFO", wave.to_vec(), first + lfo::RATE, [20.0, 60.0]),
        ];
        for (what, sets, id, ends) in turns {
            let still = ends.map(|v| {
                let sets = dull(&[&sets[..], &[(id, v)]].concat());
                let [l, _] = play(&mut synth(RATE, &sets), 24_000, &[on(0, 45)], &[512]);
                crackle(&l[4_800..])
            });
            let mut p = synth(RATE, &dull(&sets));
            p.set_param(id, ends[0]);
            let mut all = play(&mut p, 4_800, &[on(0, 45)], &[512])[0].clone();
            for turn in 0..16 {
                p.turn(id, ends[(turn + 1) % 2]);
                all.extend(&play(&mut p, 1_111, &[], &[512])[0]);
            }
            let (is, most) = (crackle(&all[4_800..]), still[0].max(still[1]));
            if is > 2.0 * most + 1e-4 {
                wrong.push(format!("{name}, {what}: {is:.6} and {most:.6}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
