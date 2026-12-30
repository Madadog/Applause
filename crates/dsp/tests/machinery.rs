//! **The machinery, measured**: in tune when the key turns it, in time when the
//! song does, over by itself when it goes round once, and as loud as everything
//! else.
//!
//! What is measured is printed: `--nocapture` shows the tables.

use applause_dsp_shared as _;

mod played;

use applause_dsp::machinery::params::{beats, param as p, BY_ITSELF, BY_KEY, BY_SONG, ONCE, TABLE};
use applause_dsp::machinery::works::Kind;
use applause_dsp::machinery::{presets, Machinery, N_VOICES};
use applause_plugin::{NoteEvent, Plugin};
use played::*;

/// One works and nothing else: no housing, no wear, at full speed at once.
fn bare(kind: Kind, by: usize) -> Vec<(u32, f32)> {
    vec![
        (p::TURNS, by as f32),
        (p::FIRST + p::KIND, kind as u8 as f32),
        (p::SECOND + p::KIND, 0.0),
        (p::HOUSING, 0.0),
        (p::MIX, 0.0),
        (p::WEAR, 0.0),
        (p::RUN_UP, 0.001),
        (p::FLYWHEEL, 0.0),
        (p::DRIVE, 0.0),
    ]
}

fn with(mut sets: Vec<(u32, f32)>, more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    sets.extend_from_slice(more);
    sets
}

fn heard(sets: &[(u32, f32)], what: &[(f32, Do)], seconds: f32) -> [Vec<f32>; 2] {
    play(&mut Machinery::new(), sets, what, seconds, How::default())
}

fn kinds() -> impl Iterator<Item = Kind> {
    Kind::ALL.into_iter().filter(|k| *k != Kind::None)
}

#[test]
fn what_the_key_turns_is_in_tune() {
    println!("               key 36   key 48   key 60   key 72   (cents)");
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        println!("{rate} Hz");
        for kind in kinds() {
            let mut line = format!("{:12}", kind.name());
            for key in [36, 48, 60, 72] {
                // Nothing loose on it, which pulls it about.
                let still = [1, 2, 3].map(|k| (p::FIRST + p::KNOB + k, 0.0));
                let sets = match kind {
                    Kind::Squeal | Kind::Current => with(bare(kind, BY_KEY), &still),
                    _ => bare(kind, BY_KEY),
                };
                let how = How {
                    rate,
                    ..How::default()
                };
                let what = [(0.0, On(key, 0.8))];
                let [x, _] = play(&mut Machinery::new(), &sets, &what, 1.6, how);
                let mut x = cut(&x, 0.5, 1.6, rate).to_vec();
                if kind == Kind::Steam {
                    // Only breath: how often it comes is in how loud it is.
                    x.iter_mut().for_each(|x| *x = x.abs());
                }
                let x = &x[..];
                let hz = pitch(x, key_hz(key), rate);
                let off = cents(hz, key_hz(key));
                line += &format!(" {off:+8.2}");
                line += &format!(" at{:4.0}", db(part(x, hz, rate).0));
                let most = match kind {
                    // What is pulled by how hard it is held.
                    Kind::Squeal => 4.0,
                    // Mostly noise, of which a second and a half is not much.
                    Kind::Steam => 15.0,
                    Kind::Pump | Kind::Ratchet => 4.0,
                    _ => 1.0,
                };
                assert!(off.abs() < most, "{line}");
            }
            println!("{line}");
        }
    }
}

#[test]
fn a_gear_the_tune_and_the_bender_do_what_they_say() {
    let at = |more: &[(u32, f32)], bend: i16, hz: f64| {
        let sets = with(bare(Kind::Motor, BY_KEY), more);
        let [x, _] = heard(&sets, &[(0.0, On(48, 0.8)), (0.1, Bend(bend))], 1.6);
        cents(pitch(cut(&x, 0.5, 1.6, RATE), hz, RATE), hz)
    };
    let c = key_hz(48);
    let geared = at(&[(p::FIRST + p::GEAR, 3.0)], 0, 3.0 * c);
    let tuned = at(&[(p::TUNE, 50.0)], 0, c * (0.5f64 / 12.0).exp2());
    let bent = at(&[(p::BEND, 7.0)], 4096, c * (3.5f64 / 12.0).exp2());
    println!("off by {geared:.2}, {tuned:.2} and {bent:.2} cents");
    assert!(geared.abs() < 1.0 && tuned.abs() < 1.0 && bent.abs() < 1.0);
}

/// Every setting that is played in the tests of whether it is the same.
fn played_all() -> Vec<(String, Vec<(u32, f32)>)> {
    let from = |p: &applause_dsp::shelf::Preset| (p.name.to_string(), p.sets.clone());
    presets().iter().map(from).collect()
}

const TUNE: [(f32, Do); 9] = [
    (0.0, On(48, 0.8)),
    (0.103, On(55, 0.4)),
    (0.21, Cc(1, 80)),
    (0.3, Bend(3_000)),
    (0.35, On(64, 1.0)),
    (0.41, Off(48)),
    (0.5, Cc(1, 0)),
    (0.55, Off(55)),
    (0.6, Off(64)),
];

#[test]
fn neither_the_blocks_nor_the_song_nor_the_processor_change_a_bit_of_it() {
    for (name, sets) in played_all() {
        let one = heard(&sets, &TUNE, 0.8);
        let blocks: &[usize] = &[1, 31, 32, 33, 500, 7, 128];
        let small = How {
            blocks,
            ..How::default()
        };
        let other = play(&mut Machinery::new(), &sets, &TUNE, 0.8, small);
        assert!(one == other, "{name}: other blocks");
        let mut plain = Machinery::new();
        plain.plainly();
        let other = play(&mut plain, &sets, &TUNE, 0.8, How::default());
        assert!(one == other, "{name}: without what some processors have");
        let from = |at| How {
            song: Some(at),
            ..How::default()
        };
        let [a, b] =
            [0, 1_234_567].map(|at| play(&mut Machinery::new(), &sets, &TUNE, 0.8, from(at)));
        assert!(a == b, "{name}: elsewhere in the song");
    }
}

/// When it struck, in seconds: where it goes over half its peak having been far
/// under it for a while.
fn strikes(x: &[f32]) -> Vec<f32> {
    let half = 0.5 * peak(x);
    let (mut out, mut last) = (Vec::new(), -1.0);
    for (k, x) in x.iter().enumerate() {
        let at = k as f32 / RATE;
        if x.abs() > half {
            if at - last > 0.12 {
                out.push(at);
                last = at;
            }
        }
    }
    out
}

#[test]
fn what_the_song_turns_keeps_its_time() {
    // At 120 quarter notes a minute.
    for (name, every) in [("1/4", 0.5), ("1/8", 0.25), ("1/8T", 1.0 / 6.0)] {
        let sets = with(bare(Kind::Press, BY_SONG), &[(p::BEATS, beats(name))]);
        let song = How {
            song: Some(0),
            ..How::default()
        };
        let what = [(0.0, On(60, 0.8))];
        let [x, _] = play(&mut Machinery::new(), &sets, &what, 8.0, song);
        let at = strikes(&x);
        println!("{name}: {at:.3?}");
        let from = at[0];
        assert_eq!(at.len(), (8.0f32 / every).round() as usize, "{name}");
        for (k, at) in at.iter().enumerate() {
            let off = at - from - every * k as f32;
            assert!(off.abs() < 0.004, "{name}: the {k}th is {off} s off");
        }
    }
}

#[test]
fn its_own_speed_is_so_many_turns_a_second_whatever_the_key() {
    for key in [36, 60, 84] {
        let sets = with(bare(Kind::Press, BY_ITSELF), &[(p::SPEED, 4.0)]);
        let [x, _] = heard(&sets, &[(0.0, On(key, 0.8))], 4.0);
        assert_eq!(strikes(&x).len(), 16, "key {key}");
    }
}

#[test]
fn once_a_note_it_is_over_by_itself() {
    for kind in kinds() {
        let sets = with(bare(kind, ONCE), &[(p::SPEED, 6.0), (p::HOUSING, 3.0)]);
        let mut m = Machinery::new();
        let [x, _] = play(&mut m, &sets, &[(0.0, On(60, 0.8))], 9.0, How::default());
        assert!(rms(cut(&x, 0.0, 0.3, RATE)) > 1e-3, "{kind:?} is silent");
        assert_eq!(m.sounding(), 0, "{kind:?} goes on with the key down");
        assert_eq!(peak(cut(&x, 8.9, 9.0, RATE)), 0.0, "{kind:?}");
    }
}

#[test]
fn it_runs_up_to_its_pitch_and_down_from_it() {
    let sets = with(
        bare(Kind::Siren, BY_KEY),
        &[
            (p::FIRST + p::KNOB + 1, 0.0),
            (p::RUN_UP, 2.0),
            (p::RUN_DOWN, 3.0),
            (p::FLYWHEEL, 100.0),
        ],
    );
    let [x, _] = heard(&sets, &[(0.0, On(72, 0.8)), (3.0, Off(72))], 5.0);
    let hz = |from: f32| middle_of(cut(&x, from, from + 0.1, RATE));
    let all = [0.2, 0.5, 1.0, 2.8, 3.4, 3.8].map(hz);
    println!("{all:.0?}");
    assert!(all[0] < all[1] && all[1] < all[2] && all[2] < all[3]);
    assert!(all[3] > all[4] && all[4] > all[5]);
    assert!((all[3] / key_hz(72) - 1.0).abs() < 0.02);
}

/// How often it goes up through nothing in a second, rounded off first.
fn middle_of(x: &[f32]) -> f64 {
    let mut y = [0.0f32; 2];
    let mut ups = Vec::new();
    for (k, x) in x.iter().enumerate() {
        let was = y[1];
        y[0] += 0.05 * (x - y[0]);
        y[1] += 0.05 * (y[0] - y[1]);
        if was < 0.0 && y[1] >= 0.0 {
            ups.push(k as f64 - f64::from(y[1] / (y[1] - was)));
        }
    }
    (ups.len() - 1) as f64 * f64::from(RATE) / (ups.last().unwrap() - ups[0])
}

#[test]
fn one_machine_goes_over_to_the_next_key_and_back() {
    let sets = with(
        bare(Kind::Motor, BY_KEY),
        &[(p::KEYS, 1.0), (p::CHANGE, 0.05)],
    );
    let mut m = Machinery::new();
    let what = [
        (0.0, On(48, 0.8)),
        (0.8, On(55, 0.8)),
        (1.6, Off(55)),
        (2.4, Off(48)),
    ];
    let [x, _] = play(&mut m, &sets, &what, 2.4, How::default());
    for (from, key) in [(0.2, 48), (1.0, 55), (1.8, 48)] {
        let x = cut(&x, from, from + 0.55, RATE);
        let off = cents(pitch(x, key_hz(key), RATE), key_hz(key));
        println!("from {from} s it is {off:+.2} cents off key {key}");
        assert!(off.abs() < 2.0);
    }
    assert_eq!(m.sounding(), 1);
}

#[test]
fn no_more_run_than_there_are_and_none_when_all_are_let_go() {
    let mut m = Machinery::new();
    m.prepare(RATE, 256);
    let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
    let on = |pitch| NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.8,
        channel: 0,
    };
    m.process(&mut l, &mut r, &(20..100).map(on).collect::<Vec<_>>());
    assert_eq!(m.sounding(), N_VOICES);
    m.all_notes_off();
    for _ in 0..(6.0 * RATE) as usize / 256 {
        m.process(&mut l, &mut r, &[]);
    }
    assert_eq!(m.sounding(), 0);
    assert!(l.iter().all(|x| *x == 0.0));
}

#[test]
fn every_knob_of_every_kind_is_heard() {
    for kind in kinds() {
        for by in [BY_KEY, BY_ITSELF] {
            // With wear: how many there are is only heard of the one that is off.
            let sets = with(bare(kind, by), &[(p::WEAR, 30.0)]);
            let what = [(0.0, On(50, 0.8))];
            for (k, name) in kind.knobs().into_iter().enumerate() {
                let turned = |to: f32| {
                    let sets = with(sets.clone(), &[(p::FIRST + p::KNOB + k as u32, to)]);
                    heard(&sets, &what, 0.6)
                };
                let [low, high] = [10.0, 90.0].map(turned);
                assert!(low != high, "{kind:?}: {name} does nothing");
            }
        }
    }
}

#[test]
fn every_parameter_from_end_to_end_is_finite_and_not_too_loud() {
    let what = [(0.0, On(40, 1.0)), (0.0, On(76, 1.0)), (0.3, Off(40))];
    for kind in kinds() {
        for spec in &TABLE.specs {
            for v in [spec.min, spec.max] {
                if spec.id == p::VOLUME && v > 0.0 {
                    continue;
                }
                let sets = [(p::FIRST + p::KIND, kind as u8 as f32), (spec.id, v)];
                let [l, r] = heard(&sets, &what, 0.4);
                let most = peak(&l).max(peak(&r));
                assert!(l.iter().chain(&r).all(|x| x.is_finite()));
                assert!(most < 3.5, "{kind:?}, {} at {v}: {most}", spec.name);
            }
        }
    }
}

#[test]
fn every_sound_is_as_loud_as_the_others_and_stands_still_in_the_middle() {
    for preset in presets() {
        let (lufs, most) = chord(&mut Machinery::new(), preset);
        println!("{:28} {lufs:6.1} LUFS, peak {most:5.1} dB", preset.name);
        assert!((lufs - CHORD).abs() < 1.0, "{}: {lufs}", preset.name);
        assert!(most < -0.1, "{}: {most}", preset.name);
        let [x, _] = heard(&preset.sets, &[(0.0, On(60, 0.8))], 2.0);
        let mean = x.iter().sum::<f32>() / x.len() as f32;
        assert!(mean.abs() < 2e-3, "{}: {mean} off nothing", preset.name);
    }
}
