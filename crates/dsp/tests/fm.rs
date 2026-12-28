//! **What the FM synthesiser does**, measured: that a note is at its pitch, that
//! the operators do to one another what the formulas say, how much whistles,
//! that a sound does not depend on how the blocks are cut or on which path is
//! taken, and that nothing it does clicks, sticks or runs away.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::fm::params::{self, cell, env, knob, op, OPS};
use applause_dsp::fm::{board, dest, source, FmSynth};
use applause_dsp::parts::tables;
use applause_dsp::parts::wide::Path;
use applause_plugin::{NoteEvent, NoteExpr, Plugin, SongPosition};
use measure::{db, peak, rms};

const RATE: f32 = 48_000.0;

fn synth(rate: f32, sets: &[(u32, f32)]) -> FmSynth {
    let mut p = FmSynth::new();
    for &(id, v) in sets {
        p.set_param(id, v);
    }
    p.prepare(rate, 512);
    p
}

fn on(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame,
        pitch,
        velocity: 1.0,
    }
}

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch }
}

fn cc(frame: u32, controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame,
        controller,
        value,
    }
}

/// `n` samples of `events`, counted from the beginning, in blocks of `sizes`.
fn play(p: &mut dyn Plugin, n: usize, events: &[NoteEvent], sizes: &[usize]) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let (mut from, mut next) = (0, 0);
    for size in sizes.iter().cycle() {
        let to = (from + size).min(n);
        let mut here = Vec::new();
        while let Some(e) = events.get(next).filter(|e| (e.frame() as usize) < to) {
            here.push(e.on_frame(e.frame() - from as u32));
            next += 1;
        }
        p.process(&mut l[from..to], &mut r[from..to], &here);
        from = to;
        if from == n {
            break;
        }
    }
    [l, r]
}

/// The first operator alone: a steady sine at full level, and nothing said by
/// how hard a key is hit.
fn plain() -> Vec<(u32, f32)> {
    let mut sets = vec![(cell(0, 1), 0.0), (op(0, knob::OUTPUT), 1.0)];
    for n in 0..OPS {
        sets.extend(steady_op(n));
    }
    sets
}

/// Operator `n` with an envelope that is all the way up and stays there.
fn steady_op(n: usize) -> [(u32, f32); 4] {
    let envelope = op(n, knob::ENVELOPE);
    [
        (op(n, knob::VELOCITY), 0.0),
        (envelope + env::MIDDLE, 1.0),
        (envelope + env::SUSTAIN, 1.0),
        (envelope + env::RELEASE, 0.05),
    ]
}

fn with(more: &[(u32, f32)]) -> Vec<(u32, f32)> {
    [&plain()[..], more].concat()
}

fn hz(pitch: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(pitch) - 69.0) / 12.0)
}

/// The amplitude of what there is in `x` at `hz`, under a window that lets
/// nothing in from ten bins away.
fn at(x: &[f32], hz: f64, rate: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im, mut all) = (0.0, 0.0, 0.0);
    for (k, x) in x.iter().enumerate() {
        let t = std::f64::consts::TAU * k as f64;
        let w = window(k as f64 / n);
        let turn = t * hz / rate;
        re += f64::from(*x) * w * turn.cos();
        im += f64::from(*x) * w * turn.sin();
        all += w;
    }
    2.0 * (re * re + im * im).sqrt() / all
}

/// Blackman–Harris: 92 dB down four bins away.
fn window(part: f64) -> f64 {
    let t = std::f64::consts::TAU * part;
    0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos()
}

/// The power in each bin of `x`.
fn spectrum(x: &[f32]) -> Vec<f64> {
    let n = x.len();
    let mut fft = applause_dsp::fft::Fft::new(n);
    let windowed = x.iter().enumerate();
    let windowed = windowed.map(|(k, x)| (f64::from(*x) * window(k as f64 / n as f64)) as f32);
    let mut re: Vec<f32> = windowed.collect();
    let mut im = vec![0.0; n];
    fft.forward(&mut re, &mut im);
    let power = |k: usize| f64::from(re[k]).powi(2) + f64::from(im[k]).powi(2);
    (0..n / 2).map(power).collect()
}

/// All that is under `top` and not at a multiple of `hz`, in dB under
/// everything there is.
fn strangers(x: &[f32], hz: f64, rate: f64, top: f64) -> f64 {
    let power = spectrum(x);
    let bin = rate / x.len() as f64;
    let all: f64 = power.iter().sum();
    let off = power.iter().enumerate().take((top / bin) as usize).skip(8);
    let off = off.filter(|(k, _)| {
        let at = *k as f64 * bin;
        let nearest = (at / hz).round().max(1.0) * hz;
        (at - nearest).abs() > 6.0 * bin
    });
    10.0 * (off.map(|(_, p)| p).sum::<f64>() / all).max(1e-30).log10()
}

/// The last 2¹⁵ of enough samples of a held note.
fn held(rate: f32, sets: &[(u32, f32)], pitch: u8) -> Vec<f32> {
    let [l, _] = play(&mut synth(rate, sets), 48_000, &[on(0, pitch)], &[512]);
    l[48_000 - 32_768..].to_vec()
}

#[test]
fn a_note_is_at_its_pitch_at_every_rate_and_quality() {
    for rate in [44_100.0f32, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        for quality in 0..3 {
            for (coarse, fine, pitch) in [(1.0, 0.0, 69), (0.0, 0.0, 60), (3.0, 0.41, 57)] {
                let sets = with(&[
                    (params::QUALITY, quality as f32),
                    (op(0, knob::COARSE), coarse),
                    (op(0, knob::FINE), fine),
                ]);
                let x = held(rate, &sets, pitch);
                let to_be = hz(pitch) * f64::from(params::ratio(coarse, fine));
                // Which way the loudest leans, a tenth of a bin either way.
                let bin = f64::from(rate) / x.len() as f64;
                let step = 0.01 * bin;
                let best = (-40..=40)
                    .map(|k| to_be + f64::from(k) * step)
                    .map(|f| (at(&x, f, f64::from(rate)), f))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .unwrap();
                let cents = 1_200.0 * (best.1 / to_be).log2();
                assert!(cents.abs() < 0.35, "{rate} {quality} {to_be}: {cents} ct");
                assert!(
                    (db(best.0 as f32) + 12.04).abs() < 0.1,
                    "{rate}: {}",
                    best.0
                );
            }
        }
    }
}

/// The Bessel functions of the first kind, by the sum they are.
fn bessel(n: i32, x: f64) -> f64 {
    let steps = 20_000;
    let sum: f64 = (0..steps)
        .map(|k| {
            let t = std::f64::consts::PI * (f64::from(k) + 0.5) / f64::from(steps);
            (f64::from(n) * t - x * t.sin()).cos()
        })
        .sum();
    sum / f64::from(steps)
}

/// A sine that pushes the phase of another by so many radians makes sidebands
/// that are Bessel functions of that: the one formula there is for FM.
#[test]
fn a_sine_pushed_by_a_sine_has_the_spectrum_it_is_to_have() {
    for amount in [0.2f32, 0.4, 0.7, -0.5] {
        // Seven times the note and four times: no two sidebands together.
        let sets = with(&[
            (cell(0, 1), amount),
            (op(0, knob::COARSE), 7.0),
            (op(1, knob::COARSE), 4.0),
        ]);
        let x = held(RATE, &sets, 45);
        let index = std::f64::consts::TAU * f64::from(params::index(amount).abs());
        for n in -6..=6i32 {
            let side = f64::from(7 + 4 * n) * hz(45);
            if side < 0.0 {
                continue;
            }
            // Those that go below nothing come back up with the others.
            let below = -(7 + (side / hz(45)) as i32);
            let mut to_be = bessel(n, index);
            if below % 4 == 0 && below / 4 != n {
                to_be -= bessel(below / 4, index);
            }
            let is = at(&x, side, f64::from(RATE)) * 4.0;
            let off = (is - to_be.abs()).abs();
            assert!(off < 2e-3, "{amount} {n}: {is:.4} and {:.4}", to_be.abs());
        }
    }
}

/// The other three ways, by what each is known for.
#[test]
fn each_way_of_modulating_makes_the_tones_it_is_to_make() {
    let base = |mode: f32, amount: f32| {
        with(&[
            (op(0, knob::MODE), mode),
            (cell(0, 1), amount),
            (op(0, knob::COARSE), 10.0),
            (op(1, knob::COARSE), 3.0),
        ])
    };
    let tones = |sets: &[(u32, f32)]| {
        let x = held(RATE, sets, 45);
        [4.0, 7.0, 10.0, 13.0, 16.0].map(|n| 4.0 * at(&x, n * hz(45), f64::from(RATE)))
    };
    let near = |is: [f64; 5], to_be: [f64; 5]| {
        let off = is.iter().zip(to_be).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0.0, f64::max) < 3e-3, "{is:.3?} and {to_be:.3?}");
    };
    // Turned up and down: half as much on either side of what it was.
    near(tones(&base(2.0, 1.0)), [0.0, 0.5, 1.0, 0.5, 0.0]);
    // Multiplied: those and not itself.
    near(tones(&base(3.0, 1.0)), [0.0, 0.5, 0.0, 0.5, 0.0]);
    // Its frequency pushed is its phase pushed by as much less as the one
    // that pushes is quicker than it.
    let amount = 0.4;
    let index = std::f64::consts::TAU * f64::from(params::index(amount)) * 10.0 / 3.0;
    let j = |n: i32| bessel(n, index).abs();
    near(tones(&base(1.0, amount)), [j(2), j(1), j(0), j(1), j(2)]);
}

/// How much there is that has no business there, by quality, up to 15 kHz.
#[test]
fn how_much_whistles() {
    let saw = tables::names().iter().position(|n| *n == "Soft saw");
    let saw = saw.unwrap() as f32;
    let vowels = tables::names().iter().position(|n| *n == "Vowels");
    let vowels = vowels.unwrap() as f32;
    let cases: [(&str, u8, Vec<(u32, f32)>, [f64; 3]); 9] = [
        ("a sine at C8", 108, with(&[]), [-85.0, -85.0, -85.0]),
        (
            "a pair, index 2, at C5",
            72,
            with(&[(cell(0, 1), 0.4)]),
            [-85.0, -85.0, -85.0],
        ),
        (
            "a pair, index 6.2, at C6",
            84,
            with(&[(cell(0, 1), 0.7)]),
            [-85.0, -85.0, -85.0],
        ),
        (
            "14 on 1, index 2, at C6",
            84,
            with(&[(cell(0, 1), 0.4), (op(1, knob::COARSE), 14.0)]),
            [-23.0, -73.0, -85.0],
        ),
        (
            "three in a row, index 3 each, at C5",
            72,
            with(&[(cell(0, 1), 0.5), (cell(1, 2), 0.5)]),
            [-85.0, -85.0, -85.0],
        ),
        (
            "feedback at half, at C5",
            72,
            with(&[(cell(0, 0), 0.4)]),
            [-69.0, -85.0, -85.0],
        ),
        (
            "a saw from a table, at C7",
            96,
            with(&[(op(0, knob::WAVE), saw), (op(0, knob::PLACE), 1.0)]),
            [-80.0, -80.0, -80.0],
        ),
        (
            "a saw pushed by a sine, index 2, at C5",
            72,
            with(&[
                (op(0, knob::WAVE), saw),
                (op(0, knob::PLACE), 1.0),
                (cell(0, 1), 0.4),
            ]),
            [-32.0, -39.0, -47.0],
        ),
        (
            "vowels pushed by a sine, index 1, at C4",
            60,
            with(&[
                (op(0, knob::WAVE), vowels),
                (op(0, knob::PLACE), 0.5),
                (cell(0, 1), 0.28),
            ]),
            [-80.0, -80.0, -80.0],
        ),
    ];
    println!("whistling under 15 kHz, dB: eco, good, best");
    let mut wrong = Vec::new();
    for (name, pitch, sets, most) in cases {
        let is = [0.0, 1.0, 2.0].map(|quality| {
            let sets = [&sets[..], &[(params::QUALITY, quality)]].concat();
            strangers(
                &held(RATE, &sets, pitch),
                hz(pitch),
                f64::from(RATE),
                15_000.0,
            )
        });
        println!("{name:44}{:8.1}{:8.1}{:8.1}", is[0], is[1], is[2]);
        if is.iter().zip(most).any(|(is, most)| *is > most) {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// Feedback turned all the way up is noise, and not a tone at half the rate it
/// works at or at half the song's.
#[test]
fn feedback_turned_right_up_does_not_hunt() {
    for quality in [0.0, 1.0, 2.0] {
        for pitch in [36, 60, 84] {
            let sets = with(&[(cell(0, 0), 1.0), (params::QUALITY, quality)]);
            let power = spectrum(&held(RATE, &sets, pitch));
            let all: f64 = power.iter().sum();
            let top: f64 = power[power.len() * 31 / 32..].iter().sum();
            let loudest = power.iter().fold(0.0f64, |m, p| m.max(*p));
            assert!(top < 0.05 * all, "{quality} {pitch}: {}", top / all);
            assert!(loudest < 0.5 * all, "{quality} {pitch}: one tone");
        }
    }
}

/// A patch with a bit of everything.
fn rich() -> Vec<(u32, f32)> {
    let mut sets = vec![
        (cell(0, 1), 0.4),
        (cell(1, 1), 0.3),
        (cell(2, 3), -0.5),
        (cell(3, 2), 0.2),
        (cell(4, 5), 0.3),
        (cell(6, 7), 0.6),
        (op(4, knob::MODE), 1.0),
        (op(6, knob::MODE), 2.0),
        (params::COPIES, 3.0),
        (params::FILTER, 3.0),
        (params::CUTOFF, 2_000.0),
        (params::FILTER_ENV, 3.0),
        (params::DRIVE, 0.3),
        (params::VIBRATO, 0.3),
        (params::GLIDE, 0.05),
        (params::lfo(1) + params::lfo::SHAPE, 5.0),
    ];
    for n in 0..OPS {
        sets.push((op(n, knob::OUTPUT), if n % 2 == 0 { 0.7 } else { 0.0 }));
        sets.push((op(n, knob::COARSE), (1 + n % 4) as f32));
        sets.push((op(n, knob::WAVE), (n * 3 % tables::LIST.len()) as f32));
        sets.push((op(n, knob::PLACE_ENV), 0.8));
        sets.push((op(n, knob::PAN), if n % 4 == 0 { -0.5 } else { 0.5 }));
    }
    for (n, (from, to, amount)) in [
        (source::LFO + 1, dest::CUTOFF, 0.2),
        (source::VELOCITY, dest::DEPTH, 0.3),
        (source::WHEEL, dest::CELLS + 1, 0.3),
        (source::PRESSURE, dest::op(dest::PLACE, 2), 0.5),
        (source::CHANCE, dest::op(dest::OP_PAN, 4), 0.5),
        (source::NOTE_BEND, dest::TIMES, 0.5),
    ]
    .into_iter()
    .enumerate()
    {
        sets.extend(slot(n as u32, from, to, amount));
    }
    sets
}

fn slot(n: u32, from: usize, to: usize, amount: f32) -> [(u32, f32); 3] {
    let b = board();
    [
        (b.source(n), from as f32),
        (b.dest(n), to as f32),
        (b.amount(n), amount),
    ]
}

/// A part with everything in it that can be sent.
fn part() -> Vec<NoteEvent> {
    let mut out = Vec::new();
    for k in 0..24u32 {
        let pitch = 40 + (k * 7 % 36) as u8;
        out.push(on(k * 3_001, pitch));
        out.push(off(k * 3_001 + 9_000, pitch));
        out.push(NoteEvent::PitchBend {
            frame: k * 2_777,
            value: (k as i16 * 600) - 7_000,
        });
        let pedal = if k % 5 == 0 { 64 } else { 1 };
        out.push(cc(k * 1_999, pedal, (k * 37 % 128) as u8));
        out.push(NoteEvent::ChannelPressure {
            frame: k * 2_111,
            value: (k * 5) as u8,
        });
        out.push(NoteEvent::Expression {
            frame: k * 3_001 + 500,
            pitch,
            which: [NoteExpr::Tuning, NoteExpr::Modulation][k as usize % 2],
            value: 0.7,
        });
    }
    out.sort_by_key(NoteEvent::frame);
    out
}

#[test]
fn it_does_not_matter_how_the_blocks_are_cut_or_which_path_is_taken() {
    let part = part();
    let ways = [&[512][..], &[64], &[1, 333, 7, 480, 16, 15]];
    for (play_as, quality) in [(0.0, 1.0), (1.0, 2.0), (2.0, 0.0)] {
        let sets = [
            &rich()[..],
            &[(params::PLAY, play_as), (params::QUALITY, quality)],
        ]
        .concat();
        let first = play(&mut synth(RATE, &sets), 96_000, &part, ways[0]);
        assert!(peak(&first[0]) > 0.05 && first[0] != first[1]);
        for sizes in ways {
            let again = play(&mut synth(RATE, &sets), 96_000, &part, sizes);
            assert!(first == again, "playing as {play_as}, blocks of {sizes:?}");
        }
        for path in Path::all() {
            let mut p = synth(RATE, &sets).on(path);
            let again = play(&mut p, 96_000, &part, &[512]);
            assert!(first == again, "playing as {play_as}, by {path:?}");
        }
    }
}

#[test]
fn a_song_played_again_is_the_same_again() {
    let part = part();
    let mut p = synth(RATE, &rich());
    let still = [
        NoteEvent::PitchBend { frame: 0, value: 0 },
        cc(0, 1, 0),
        cc(0, 64, 0),
        NoteEvent::ChannelPressure { frame: 0, value: 0 },
    ];
    let mut twice = || {
        p.all_notes_off();
        // As many ticks as it takes.
        play(&mut p, 144_000, &still, &[512]);
        play(&mut p, 96_000, &part, &[512])
    };
    let (first, again) = (twice(), twice());
    assert!(peak(&first[0]) > 0.05);
    assert!(first == again);
}

/// What a click is made of: the sharpest four samples in a row.
fn crackle(x: &[f32]) -> f32 {
    let sharp: Vec<f32> = x
        .windows(5)
        .map(|w| w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4])
        .collect();
    peak(&sharp)
}

/// A dull pair with everything in it that a knob could have something to move.
fn dull() -> Vec<(u32, f32)> {
    let mut sets = with(&[
        (cell(0, 1), 0.2),
        (cell(1, 1), 0.1),
        (op(0, knob::ENVELOPE) + env::ATTACK, 0.02),
        (params::COPIES, 1.0),
        (params::FILTER, 1.0),
        (params::CUTOFF, 4_000.0),
        (op(0, knob::PLACE_ENV), 0.1),
    ]);
    sets.extend(slot(0, source::MACROS, dest::CUTOFF, 0.3));
    sets.extend(slot(1, source::MACROS + 1, dest::CELLS + 1, 0.3));
    sets
}

/// There is nothing sharp in it, so a step anywhere would stand out.
#[test]
fn nothing_a_hand_turns_clicks() {
    let mut loud = Vec::new();
    // These make tones that are sharp by nature.
    let sharp = |id: u32| {
        (0..OPS).any(|n| id == op(n, knob::HZ)) || (500..564).contains(&id) || id == params::DRIVE
    };
    let smooth = |i: &&applause_plugin::ParamInfo| !i.stepped && !sharp(i.id);
    for info in params::all().iter().filter(smooth) {
        let mut p = synth(RATE, &dull());
        play(&mut p, 12_000, &[on(0, 57)], &[256]);
        // A hand, from one end to the other and back.
        let mut x = Vec::new();
        for k in 0..40 {
            p.turn(info.id, info.at([0.2, 0.7][(k / 10) % 2]));
            x.extend(play(&mut p, 256, &[], &[256])[0].iter());
        }
        let c = crackle(&x);
        if c > 0.003 {
            loud.push((info.name.clone(), c));
        }
    }
    assert!(loud.is_empty(), "{loud:?}");
}

#[test]
fn stolen_voices_the_filter_and_an_operator_switched_off_do_not_click() {
    let still = crackle(&play(&mut synth(RATE, &dull()), 24_000, &[on(0, 57)], &[256])[0]);
    let notes: Vec<_> = (0..12).map(|k| on(k * 2_003, 50 + k as u8 * 2)).collect();
    for more in [
        &[(params::MOST_VOICES, 2.0)][..],
        &[(params::MOST_VOICES, 2.0), (params::FILTER, 0.0)],
        &[(params::PLAY, 1.0)],
        &[(params::PLAY, 2.0), (params::GLIDE, 0.1)],
    ] {
        let mut p = synth(RATE, &[&dull()[..], more].concat());
        let stolen = crackle(&play(&mut p, 24_000, &notes, &[256])[0]);
        println!("still {still}, {more:?} {stolen}");
        assert!(stolen < 0.012, "{more:?}: {stolen}");
    }
    let mut p = synth(RATE, &dull());
    play(&mut p, 24_000, &[on(0, 57), on(0, 64)], &[256]);
    let mut x = Vec::new();
    for on in [0.0, 1.0] {
        p.turn(op(1, knob::ON), on);
        x.extend(play(&mut p, 4_800, &[], &[256])[0].iter());
        p.turn(op(0, knob::ON), on);
        x.extend(play(&mut p, 4_800, &[], &[256])[0].iter());
    }
    assert!(crackle(&x) < 0.012, "{}", crackle(&x));
}

/// Everything at once at both ends of its range, and at random: it stays a
/// number, stays within reason, and dies away when it is let go.
#[test]
fn whatever_the_knobs_it_stays_in_bounds_and_stops() {
    for round in 0..120u32 {
        let mut seed = round.wrapping_mul(0x9e37_79b9) | 1;
        let mut dice = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let mut p = synth([44_100.0, 48_000.0, 96_000.0][round as usize % 3], &[]);
        let mut turn = |p: &mut dyn Plugin| {
            for info in params::all() {
                let x = dice();
                let x = if round % 4 == 0 { x.round() } else { x };
                p.set_param(info.id, info.at(x));
            }
        };
        turn(&mut p);
        let notes: Vec<_> = (0..12).map(|k| on(k * 100, (k * 11) as u8)).collect();
        for again in 0..3 {
            let notes = if again == 0 { &notes[..] } else { &[] };
            let [l, r] = play(&mut p, 4_000, notes, &[512]);
            let most = peak(&l).max(peak(&r));
            assert!(most.is_finite() && most < 300.0, "round {round}: {most}");
            turn(&mut p);
        }
        // No longer than a second to let go of anything, or it takes all day.
        for n in 0..OPS {
            p.set_param(op(n, knob::ENVELOPE) + env::RELEASE, 0.5);
        }
        for n in 0..params::SLOTS as u32 {
            p.set_param(board().amount(n), 0.0);
        }
        play(&mut p, 512, &[], &[512]);
        p.all_notes_off();
        let [l, _] = play(&mut p, 200_000, &[], &[512]);
        assert!(peak(&l[199_000..]) == 0.0, "round {round} goes on");
    }
}

#[test]
fn a_number_that_is_none_and_a_knob_there_is_not_are_let_pass() {
    let mut p = synth(RATE, &[]);
    let before: Vec<f32> = p.params().iter().map(|i| i.value).collect();
    for id in 0..params::COUNT as u32 + 50 {
        p.set_param(id, f32::NAN);
        p.turn(id, f32::INFINITY);
    }
    p.set_param(u32::MAX, 1.0);
    let after: Vec<f32> = p.params().iter().map(|i| i.value).collect();
    assert_eq!(before, after);
    p.set_param(params::CUTOFF, 1e30);
    p.set_param(params::BEND, 7.4);
    let value = |id: u32| p.params().iter().find(|i| i.id == id).unwrap().value;
    assert_eq!(
        (value(params::CUTOFF), value(params::BEND)),
        (20_000.0, 7.0)
    );
}

/// How high the loudest partial of `x` is.
fn pitch_of(x: &[f32]) -> f32 {
    let up = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    up as f32 * RATE / x.len() as f32
}

#[test]
fn one_at_a_time_goes_back_to_the_key_that_is_still_down() {
    for how in [1.0, 2.0] {
        let mut p = synth(RATE, &with(&[(params::PLAY, how)]));
        let notes = [on(0, 57), on(24_000, 69), off(48_000, 69), off(72_000, 57)];
        let [l, _] = play(&mut p, 96_000, &notes, &[256]);
        for (from, hz) in [(8_000, 220.0), (32_000, 440.0), (56_000, 220.0)] {
            let heard = pitch_of(&l[from..from + 12_000]);
            assert!((heard - hz).abs() < 6.0, "{how}: {heard} for {hz}");
        }
        assert!(peak(&l[90_000..]) < 1e-5);
    }
}

#[test]
fn a_slide_takes_as_long_as_it_says_and_a_bend_goes_as_far() {
    let mut p = synth(RATE, &with(&[(params::GLIDE, 0.5), (params::PLAY, 1.0)]));
    let [l, _] = play(&mut p, 60_000, &[on(0, 57), on(12_000, 69)], &[256]);
    let half = pitch_of(&l[23_000..25_000]);
    assert!((half - 311.0).abs() < 25.0, "half way: {half}");
    assert!((pitch_of(&l[40_000..]) - 440.0).abs() < 4.0);

    let mut p = synth(RATE, &with(&[(params::BEND, 12.0)]));
    let bend = NoteEvent::PitchBend {
        frame: 0,
        value: 8_191,
    };
    let own = NoteEvent::Expression {
        frame: 24_000,
        pitch: 57,
        which: NoteExpr::Tuning,
        value: -24.0,
    };
    let [l, _] = play(&mut p, 48_000, &[bend, on(0, 57), own], &[256]);
    assert!((pitch_of(&l[6_000..24_000]) - 440.0).abs() < 4.0);
    assert!((pitch_of(&l[30_000..]) - 110.0).abs() < 4.0);
}

#[test]
fn a_slot_moves_what_it_says_by_what_it_says() {
    let heard = |more: &[(u32, f32)], notes: &[NoteEvent]| {
        play(&mut synth(RATE, &with(more)), 48_000, notes, &[256])
    };
    let reach = |to: usize, by: f32| board().dests[to].amount(by);
    // An octave up for a full wheel.
    let up = slot(3, source::WHEEL, dest::PITCH, reach(dest::PITCH, 12.0));
    let [l, _] = heard(&up, &[cc(0, 1, 127), on(0, 57)]);
    assert!((pitch_of(&l[12_000..]) - 440.0).abs() < 4.0);
    // An operator by itself, a macro all the way up.
    let own = dest::op(dest::OP_PITCH, 0);
    let mut up = slot(3, source::MACROS + 2, own, reach(own, 7.0)).to_vec();
    up.push((params::macro_at(2), 1.0));
    let [l, _] = heard(&up, &[on(0, 57)]);
    assert!((pitch_of(&l[12_000..]) - 329.6).abs() < 4.0);
    // Pressure takes the level to nothing.
    let soft = slot(3, source::PRESSURE, dest::op(dest::LEVEL, 0), -1.0);
    let press = NoteEvent::ChannelPressure {
        frame: 0,
        value: 127,
    };
    assert!(peak(&heard(&soft, &[press, on(0, 57)])[0][24_000..]) < 1e-4);
    // Key to pan: high on the right, and the middle in the middle.
    let pan = slot(3, source::KEY, dest::PAN, 1.0);
    let [l, r] = heard(&pan, &[on(0, 96)]);
    assert!(rms(&r) > 1.5 * rms(&l));
    let [l, r] = heard(&pan, &[on(0, 60)]);
    assert_eq!(l, r);
    // A cell of the matrix that is nothing until somebody moves it.
    let push = slot(3, source::WHEEL, dest::CELLS + 1, 0.2);
    let second = |notes: &[NoteEvent]| {
        let [l, _] = heard(&push, notes);
        at(&l[8_000..40_768], 440.0, f64::from(RATE))
    };
    assert!(second(&[on(0, 57)]) < 1e-5);
    assert!(second(&[cc(0, 1, 127), on(0, 57)]) > 0.02);
}

#[test]
fn velocity_and_key_do_what_they_say() {
    let level = |sets: &[(u32, f32)], pitch: u8, velocity: f32| {
        let mut p = synth(RATE, &with(sets));
        let on = NoteEvent::On {
            frame: 0,
            pitch,
            velocity,
        };
        db(rms(&play(&mut p, 24_000, &[on], &[256])[0][8_000..]))
    };
    let near = |a: f32, b: f32| assert!((a - b).abs() < 0.2, "{a} and not {b}");
    let whole = level(&[], 60, 1.0);
    near(level(&[], 60, 0.1), whole);
    let soft = [(op(0, knob::VELOCITY), 0.5)];
    near(level(&soft, 60, 0.5), whole - 10.0);
    near(level(&soft, 60, 1.0), whole);
    let hard = [(op(0, knob::VELOCITY), -0.5)];
    near(level(&hard, 60, 0.5), whole - 10.0);
    let keys = [
        (op(0, knob::KEY_BELOW), -6.0),
        (op(0, knob::KEY_ABOVE), -3.0),
    ];
    near(level(&keys, 60, 1.0), whole);
    near(level(&keys, 48, 1.0), whole - 6.0);
    near(level(&keys, 84, 1.0), whole - 6.0);
    // Twice as quick an octave up.
    let falls = [
        (op(0, knob::KEY_TIME), 1.0),
        (op(0, knob::ENVELOPE) + env::MIDDLE, 0.0),
        (op(0, knob::ENVELOPE) + env::SUSTAIN, 0.0),
        (op(0, knob::ENVELOPE) + env::DECAY, 0.4),
        (op(0, knob::ENVELOPE) + env::FALLS, 0.0),
        (op(0, knob::ENVELOPE) + env::ATTACK, 0.0001),
    ];
    for (pitch, half) in [(60, 0.2), (72, 0.1), (48, 0.4)] {
        let mut p = synth(RATE, &with(&falls));
        let [l, _] = play(&mut p, 72_000, &[on(0, pitch)], &[256]);
        let at = (half * RATE) as usize;
        near(db(peak(&l[at - 92..at + 92])), -18.0);
        assert_eq!(peak(&l[(at as f32 * 2.2) as usize + 12_000..]), 0.0);
    }
}

#[test]
fn in_time_with_the_song_it_is_where_the_song_is() {
    let lfo = params::lfo(1);
    let mut sets = with(&[
        (lfo + params::lfo::SYNC, 1.0),
        (lfo + params::lfo::DIVISION, 5.0),
        (lfo + params::lfo::TOGETHER, 1.0),
        (lfo + params::lfo::SHAPE, 4.0),
    ]);
    sets.extend(slot(0, source::LFO + 1, dest::op(dest::LEVEL, 0), 1.0));
    sets.push((op(0, knob::LEVEL), 0.5));
    // A square, a beat long: loud for half a beat and silent for the other,
    // wherever in the song it starts to be played.
    for start in [0.0, 3.75] {
        let mut p = synth(RATE, &sets);
        assert!(p.follows_song());
        let (mut out, mut on_now) = (Vec::new(), vec![on(0, 57)]);
        for k in 0..200 {
            let sample = k * 256;
            p.set_song(&[SongPosition {
                frame: 0,
                playing: true,
                recording: false,
                sample,
                beat: start + sample as f64 / 24_000.0,
                tempo: 120.0,
                meter: (4, 4),
                bar: 0,
                bar_start: 0.0,
                looping: None,
            }]);
            let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
            p.process(&mut l, &mut r, &std::mem::take(&mut on_now));
            out.extend(l);
        }
        for half in 1..4 {
            // The middle of the half beat.
            let beat = (f64::from(half) + 0.5) * 0.5;
            let whole = (start * 2.0f64).ceil() / 2.0;
            let at = ((beat + whole - start) * 24_000.0) as usize;
            let loud = peak(&out[at - 1_000..at + 1_000]) > 0.05;
            let even = (beat + whole).fract() < 0.5;
            assert_eq!(loud, even, "from {start}, {beat} beats in");
        }
    }
}

#[test]
fn a_keyboards_panic_button_lets_every_note_go() {
    for panic in [120, 123] {
        let events = [on(0, 60), on(0, 64), on(0, 67), cc(12_000, panic, 0)];
        let [l, _] = play(&mut synth(RATE, &[]), 96_000, &events, &[256]);
        assert!(peak(&l[6_000..12_000]) > 0.05);
        assert_eq!(peak(&l[60_000..]), 0.0);
    }
}

#[test]
fn it_is_not_late_and_says_so() {
    for quality in [0.0, 1.0, 2.0] {
        let sets = with(&[
            (params::QUALITY, quality),
            (op(0, knob::PHASE), 0.25),
            (op(0, knob::ENVELOPE) + env::ATTACK, 0.0001),
        ]);
        let mut p = synth(RATE, &sets);
        assert_eq!(p.latency(), 0);
        let [l, _] = play(&mut p, 1_024, &[on(700, 57)], &[512]);
        assert_eq!(peak(&l[..700]), 0.0);
        let first = l.iter().position(|x| x.abs() > 0.1).unwrap();
        assert!((700..706).contains(&first), "{quality}: {first}");
    }
}
