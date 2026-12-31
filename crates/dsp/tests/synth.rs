//! **What the synth has learned**, measured: that its waves hold no tones that
//! are not theirs, that a sound does not depend on how the blocks are cut, that
//! nothing it does clicks, sticks or runs away, and what it costs.

mod measure;

use applause_dsp_shared as _;

use applause_dsp::synth::matrix::{Dest, Source};
use applause_dsp::synth::param;
use applause_plugin::{BuiltinId, NoteEvent, NoteExpr, Plugin, SongPosition};
use measure::{db, peak, rms};

fn synth(rate: f32, sets: &[(u32, f32)]) -> Box<dyn Plugin> {
    let mut p = applause_dsp::make(BuiltinId::PolySynth);
    p.prepare(rate, 512);
    for &(id, v) in sets {
        p.set_param(id, v);
    }
    p
}

fn on(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame,
        pitch,
        velocity: 1.0,
        channel: 0,
    }
}

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch, channel: 0 }
}

fn at_frame(e: NoteEvent, frame: u32) -> NoteEvent {
    e.on_frame(frame)
}

/// `n` samples of `events`, counted from the beginning, in blocks of `sizes`.
fn play(p: &mut dyn Plugin, n: usize, events: &[NoteEvent], sizes: &[usize]) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let (mut from, mut next) = (0, 0);
    for size in sizes.iter().cycle() {
        let to = (from + size).min(n);
        let mut here = Vec::new();
        while let Some(e) = events.get(next).filter(|e| (e.frame() as usize) < to) {
            here.push(at_frame(*e, e.frame() - from as u32));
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

/// One wave with nothing done to it: the filter out of the way.
const OPEN: [(u32, f32); 6] = [
    (param::CUTOFF, 20_000.0),
    (param::RESONANCE, 0.707),
    (param::SUSTAIN, 1.0),
    (param::LEVEL, 1.0),
    // Not at rest, so that it is the new engine, and not to be heard.
    (param::MENV_DECAY, 1.0),
    (param::DETUNE, 0.0),
];

/// The loudest tone in `x` that is not a multiple of `hz`, up to `top`, in dB
/// under everything there is; and where.
fn stranger(x: &[f32], hz: f64, rate: f64, top: f64) -> (f32, f64) {
    let n = x.len();
    assert!(n.is_power_of_two());
    // Blackman–Harris: 92 dB down four bins away.
    let mut re: Vec<f64> = (0..n)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / n as f64;
            let w =
                0.35875 - 0.48829 * t.cos() + 0.14128 * (2.0 * t).cos() - 0.01168 * (3.0 * t).cos();
            f64::from(x[k]) * w
        })
        .collect();
    let mut im = vec![0.0f64; n];
    fft(&mut re, &mut im);
    let power: Vec<f64> = (0..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect();
    let loudest = power.iter().fold(0.0f64, |m, p| m.max(*p));
    let bin = rate / n as f64;
    let mut worst = (0.0f64, 0.0);
    for (k, p) in power.iter().enumerate().take((top / bin) as usize).skip(8) {
        let at = k as f64 * bin;
        let nearest = (at / hz).round().max(1.0) * hz;
        if (at - nearest).abs() > 6.0 * bin && *p > worst.0 {
            worst = (*p, at);
        }
    }
    (
        (10.0 * (worst.0 / loudest).max(1e-30).log10()) as f32,
        worst.1,
    )
}

fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let w = -std::f64::consts::TAU / len as f64;
        for i in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (w * k as f64).sin_cos();
                let (a, b) = (i + k, i + k + len / 2);
                let (x, y) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - x, im[a] - y);
                (re[a], im[a]) = (re[a] + x, im[a] + y);
            }
        }
        len <<= 1;
    }
}

fn hz(pitch: u8) -> f64 {
    440.0 * 2f64.powf((f64::from(pitch) - 69.0) / 12.0)
}

/// A steady note, past its beginning.
fn steady(rate: f32, sets: &[(u32, f32)], pitch: u8) -> Vec<f32> {
    let sets = [&OPEN[..], sets].concat();
    let mut p = synth(rate, &sets);
    let [l, _] = play(&mut *p, 40_000, &[on(0, pitch)], &[512]);
    l[40_000 - 32_768..].to_vec()
}

/// Every wave at every fourth key of a piano: what comes back from over half
/// the sample rate, up to 10 kHz and up to 5 kHz, where the ear is sharpest.
#[test]
fn no_wave_holds_a_tone_that_is_not_its_own() {
    use param::*;
    // What is set, and the most there may be up to 10 kHz and up to 5.
    type Wave = (&'static str, &'static [(u32, f32)], f32, f32);
    let waves: [Wave; 7] = [
        ("saw", &[(WAVE, 1.0)], -60.0, -75.0),
        ("square", &[(WAVE, 2.0)], -60.0, -75.0),
        ("thin pulse", &[(WAVE, 4.0), (PWM, 0.1)], -60.0, -75.0),
        ("triangle", &[(WAVE, 3.0)], -75.0, -85.0),
        ("half a saw", &[(WAVE, 3.0), (MORPH, 0.5)], -60.0, -75.0),
        (
            "synced saw",
            &[
                (OSC_LEVEL, 0.0),
                (OSC_LEVEL_2, 1.0),
                (SYNC, 1.0),
                (SEMI_2, 7.0),
            ],
            -50.0,
            -60.0,
        ),
        (
            "synced pulse",
            &[
                (OSC_LEVEL, 0.0),
                (OSC_LEVEL_2, 1.0),
                (SYNC, 1.0),
                (SEMI_2, 5.0),
                (OCTAVE_2, 1.0),
                (WAVE_2, 4.0),
                (PWM_2, 0.3),
            ],
            -50.0,
            -60.0,
        ),
    ];
    for rate in [44_100.0f32, 48_000.0] {
        for (name, sets, least, low) in waves {
            let (mut worst, mut worst_low) = ((-200.0f32, 0.0, 0), (-200.0f32, 0.0, 0));
            for pitch in (24..=108).step_by(4) {
                let x = steady(rate, sets, pitch);
                for (worst, top) in [(&mut worst, 10_000.0), (&mut worst_low, 5_000.0)] {
                    let (db, at) = stranger(&x, hz(pitch), rate.into(), top);
                    if db > worst.0 {
                        *worst = (db, at, pitch);
                    }
                }
            }
            println!(
                "{name} at {rate}: {:.1} dB under 10 kHz (key {}, {:.0} Hz), {:.1} under 5 (key {}, {:.0} Hz)",
                worst.0, worst.2, worst.1, worst_low.0, worst_low.2, worst_low.1
            );
            assert!(
                worst.0 < least && worst_low.0 < low,
                "{name} at {rate}: {worst:?} {worst_low:?}"
            );
        }
    }
}

/// The same question of the waves that two oscillators make together, which
/// have tones between the keys by nature: here the two are in step, so that
/// what is right is a multiple of the note.
#[test]
fn pushed_about_it_stays_where_there_is_room() {
    use param::*;
    for amount in [0.3, 0.7, 1.0] {
        for pitch in (36..=96).step_by(6) {
            let sets = [(WAVE, 0.0), (WAVE_2, 0.0), (OCTAVE_2, 1.0), (CROSS, amount)];
            let x = steady(48_000.0, &sets, pitch);
            let (db, at) = stranger(&x, hz(pitch), 48_000.0, 10_000.0);
            assert!(db < -55.0, "cross {amount}, key {pitch}: {db} at {at}");
        }
    }
}

/// With every new knob at rest but one that cannot be heard, the new engine is
/// the old one to within half a decibel where music is.
#[test]
fn the_new_engine_sounds_like_the_old_one() {
    let bands = [200.0, 400.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0];
    for wave in 0..5 {
        let sets = [
            (param::WAVE, wave as f32),
            (param::PWM, 0.3),
            (param::SUSTAIN, 1.0),
            (param::CUTOFF, 3_000.0),
            (param::RESONANCE, 2.0),
        ];
        let heard = [&[][..], &[(param::MENV_DECAY, 1.0)]].map(|more| {
            let mut p = synth(48_000.0, &[&sets[..], more].concat());
            let [l, _] = play(&mut *p, 48_000, &[on(0, 43)], &[512]);
            bands.map(|hz| {
                let near = (hz / 97.9989f32).round() * 97.9989;
                db(measure::at(&l[8_000..], near))
            })
        });
        for (k, hz) in bands.iter().enumerate() {
            let (old, new) = (heard[0][k], heard[1][k]);
            let off = (old - new).abs();
            // Where there is a partial at all.
            assert!(
                off < 0.6 || old < -70.0,
                "wave {wave} at {hz}: {old} and {new}"
            );
        }
    }
}

const RICH: [(u32, f32); 24] = [
    (param::WAVE_2, 4.0),
    (param::OSC_LEVEL_2, 0.7),
    (param::FINE_2, 7.0),
    (param::SUB_LEVEL, 0.4),
    (param::NOISE, 0.1),
    (param::UNISON, 5.0),
    (param::SPREAD, 0.8),
    (param::FILTER, 2.0),
    (param::CUTOFF, 900.0),
    (param::RESONANCE, 3.0),
    (param::DRIVE, 0.3),
    (param::ENV_AMOUNT, 2.0),
    (param::KEY_TRACK, 0.5),
    (param::CURVE, 0.5),
    (param::LFO_TOGETHER, 1.0),
    (param::LFO_CUTOFF, 0.3),
    (param::DRIFT, 0.5),
    (param::CHORUS, 0.5),
    (param::GLIDE, 0.05),
    (param::source(0), Source::Lfo2 as u8 as f32),
    (param::dest(0), Dest::Width2 as u8 as f32),
    (param::amount(0), 0.6),
    (param::source(1), Source::Velocity as u8 as f32),
    (param::amount(1), 0.0),
];

/// What it has learned since.
const LATER: [(u32, f32); 6] = [
    (param::UNISON_2, 3.0),
    (param::DETUNE_2, 30.0),
    (param::LOW_CUT, 150.0),
    (param::FILTER_FM, 0.4),
    (param::WIDTH, 0.7),
    (param::ARP_RATE, 0.0),
];

/// A part with everything in it that can be sent.
fn part() -> Vec<NoteEvent> {
    let mut out = Vec::new();
    for k in 0..24u32 {
        out.push(on(k * 3_001, 40 + (k * 7 % 36) as u8));
        out.push(off(k * 3_001 + 9_000, 40 + (k * 7 % 36) as u8));
        out.push(NoteEvent::PitchBend {
            frame: k * 2_777,
            value: (k as i16 * 600) - 7_000,
            channel: 0,
        });
        out.push(NoteEvent::Cc {
            frame: k * 1_999,
            controller: if k % 5 == 0 { 64 } else { 1 },
            value: (k * 37 % 128) as u8,
            channel: 0,
        });
        out.push(NoteEvent::ChannelPressure {
            frame: k * 2_111,
            value: (k * 5) as u8,
            channel: 0,
        });
        out.push(NoteEvent::Expression {
            frame: k * 3_001 + 500,
            pitch: 40 + (k * 7 % 36) as u8,
            which: [NoteExpr::Tuning, NoteExpr::Modulation][k as usize % 2],
            value: 0.7,
        });
    }
    out.sort_by_key(NoteEvent::frame);
    out
}

#[test]
fn it_does_not_matter_how_the_blocks_are_cut_and_again_is_the_same_again() {
    let part = part();
    let ways = [&[512][..], &[64], &[1, 333, 7, 480, 16, 15]];
    for play_as in 0..4 {
        let sets = [&RICH[..], &LATER, &[(param::PLAY, play_as as f32)]].concat();
        let heard = ways.map(|sizes| play(&mut *synth(48_000.0, &sets), 96_000, &part, sizes));
        assert!(peak(&heard[0][0]) > 0.05);
        assert!(
            heard[0] == heard[1] && heard[0] == heard[2],
            "playing as {play_as}"
        );
    }
    // And after the transport has stopped and gone back.
    let mut p = synth(48_000.0, &RICH);
    let quiet = |p: &mut dyn Plugin| {
        p.all_notes_off();
        let still = [
            NoteEvent::PitchBend { frame: 0, value: 0, channel: 0 },
            NoteEvent::Cc {
                frame: 0,
                controller: 1,
                value: 0,
                channel: 0,
            },
            NoteEvent::ChannelPressure { frame: 0, value: 0, channel: 0 },
        ];
        // As many sixteens as it takes.
        play(p, 144_000, &still, &[512])
    };
    let mut twice = || {
        quiet(&mut *p);
        play(&mut *p, 96_000, &part, &[512])
    };
    let (first, again) = (twice(), twice());
    let off = first[0].iter().zip(&again[0]);
    let off = off.fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(off < 1e-3 * peak(&first[0]), "{off}");
}

/// What a click is made of: the sharpest four samples in a row.
fn crackle(x: &[f32]) -> f32 {
    let sharp: Vec<f32> = x
        .windows(5)
        .map(|w| w[0] - 4.0 * w[1] + 6.0 * w[2] - 4.0 * w[3] + w[4])
        .collect();
    peak(&sharp)
}

const DULL: [(u32, f32); 5] = [
    (param::WAVE, 0.0),
    (param::CUTOFF, 2_000.0),
    (param::SUSTAIN, 1.0),
    (param::ATTACK, 0.02),
    (param::RELEASE, 0.05),
];

/// A sine has nothing sharp in it, so a step anywhere would stand out.
#[test]
fn nothing_a_hand_does_clicks() {
    let quiet = {
        let mut p = synth(48_000.0, &[&DULL[..], &[(param::MENV_DECAY, 1.0)]].concat());
        crackle(&play(&mut *p, 24_000, &[on(0, 57)], &[256])[0])
    };
    let infos = synth(48_000.0, &[]).params();
    let mut loud = Vec::new();
    // What is sharp by nature when there is any of it is not looked at.
    let sharp = [param::OSC_LEVEL_2, param::CROSS, param::NOISE];
    let smooth = |i: &&applause_plugin::ParamInfo| !i.stepped && !sharp.contains(&i.id);
    for info in infos.iter().filter(smooth) {
        for base in [
            &DULL[..],
            &[&DULL[..], &[(param::MENV_DECAY, 1.0)]].concat(),
        ] {
            let mut p = synth(48_000.0, base);
            play(&mut *p, 12_000, &[on(0, 57)], &[256]);
            // A hand, from one end to the other and back.
            let mut x = Vec::new();
            for k in 0..40 {
                let at = [0.2, 0.8][(k / 10) % 2];
                p.turn(info.id, info.at(at));
                x.extend(play(&mut *p, 256, &[], &[256])[0].iter());
            }
            let c = crackle(&x);
            if c > 0.003 {
                loud.push((info.name.clone(), base.len(), c));
            }
        }
    }
    assert!(
        loud.is_empty(),
        "{quiet} while it stands still, and {loud:?}"
    );
}

#[test]
fn a_stolen_voice_and_the_first_touch_of_a_new_knob_do_not_click() {
    let still = {
        let mut p = synth(48_000.0, &[&DULL[..], &[(param::MENV_DECAY, 1.0)]].concat());
        crackle(&play(&mut *p, 24_000, &[on(0, 57)], &[256])[0])
    };
    let mut p = synth(48_000.0, &[&DULL[..], &[(param::VOICES, 2.0)]].concat());
    let notes: Vec<_> = (0..12).map(|k| on(k * 2_003, 50 + k as u8 * 2)).collect();
    let stolen = crackle(&play(&mut *p, 24_000, &notes, &[256])[0]);

    let mut p = synth(48_000.0, &DULL);
    play(&mut *p, 24_000, &[on(0, 57), on(0, 64)], &[256]);
    p.turn(param::CHORUS, 0.01);
    let mut x = play(&mut *p, 4_800, &[], &[256])[0].clone();
    p.turn(param::CHORUS, 0.0);
    x.extend(&play(&mut *p, 4_800, &[], &[256])[0]);
    let touched = crackle(&x);
    println!("still {still}, stolen {stolen}, touched {touched}");
    assert!(stolen < 0.01, "{stolen}");
    assert!(touched < 0.01, "{touched}");
}

/// Everything at once at both ends of its range, and at random: it stays a
/// number, stays within reason, and dies away when it is let go.
#[test]
fn whatever_the_knobs_it_stays_in_bounds_and_stops() {
    let infos = synth(48_000.0, &[]).params();
    for round in 0..200u32 {
        let mut seed = round.wrapping_mul(0x9e37_79b9) | 1;
        let mut dice = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32
        };
        let rate = [44_100.0, 48_000.0, 96_000.0][round as usize % 3];
        let mut p = synth(rate, &[]);
        let mut turn = |p: &mut dyn Plugin| {
            for info in &infos {
                let x = dice();
                let x = if round % 4 == 0 { x.round() } else { x };
                p.set_param(info.id, info.at(x));
            }
        };
        turn(&mut *p);
        let notes: Vec<_> = (0..12).map(|k| on(k * 100, (k * 11) as u8)).collect();
        for again in 0..3 {
            let [l, r] = play(
                &mut *p,
                8_000,
                if again == 0 { &notes } else { &[] },
                &[512],
            );
            let most = peak(&l).max(peak(&r));
            assert!(most.is_finite() && most < 60.0, "round {round}: {most}");
            turn(&mut *p);
        }
        // The longest release there is, and then some.
        p.all_notes_off();
        let long = (rate * 21.0) as usize;
        let [l, _] = play(&mut *p, long, &[], &[512]);
        assert!(peak(&l[long - 512..]) < 1e-6, "round {round} goes on");
    }
}

/// How high the loudest partial of `x` is.
fn pitch_of(x: &[f32]) -> f32 {
    let up = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    up as f32 * 48_000.0 / x.len() as f32
}

#[test]
fn one_at_a_time_goes_back_to_the_key_that_is_still_down() {
    for legato in [1.0, 2.0] {
        let sets = [&DULL[..], &[(param::PLAY, legato)]].concat();
        let mut p = synth(48_000.0, &sets);
        let notes = [on(0, 57), on(24_000, 69), off(48_000, 69), off(72_000, 57)];
        let [l, _] = play(&mut *p, 96_000, &notes, &[256]);
        for (from, hz) in [(8_000, 220.0), (32_000, 440.0), (56_000, 220.0)] {
            let heard = pitch_of(&l[from..from + 12_000]);
            assert!((heard - hz).abs() < 6.0, "{legato}: {heard} for {hz}");
        }
        assert!(peak(&l[90_000..]) < 1e-5);
    }
}

#[test]
fn a_slide_takes_as_long_as_it_says() {
    let sets = [&DULL[..], &[(param::GLIDE, 0.5), (param::PLAY, 1.0)]].concat();
    let mut p = synth(48_000.0, &sets);
    let [l, _] = play(&mut *p, 60_000, &[on(0, 57), on(12_000, 69)], &[256]);
    let half = pitch_of(&l[23_000..25_000]);
    assert!((half - 311.0).abs() < 25.0, "half way: {half}");
    assert!((pitch_of(&l[40_000..]) - 440.0).abs() < 4.0);
}

#[test]
fn a_slot_moves_what_it_says_by_what_it_says() {
    let slot = |from: Source, to: Dest, amount: f32| {
        [
            (param::source(3), from as u8 as f32),
            (param::dest(3), to as u8 as f32),
            (param::amount(3), amount),
        ]
    };
    let heard = |more: &[(u32, f32)], notes: &[NoteEvent]| {
        let mut p = synth(48_000.0, &[&DULL[..], more].concat());
        play(&mut *p, 48_000, notes, &[256])
    };
    // An octave up for a full wheel, and half of one for half.
    let up = slot(Source::Wheel, Dest::Pitch, Dest::Pitch.amount(12.0));
    let wheel = |value| NoteEvent::Cc {
        frame: 0,
        controller: 1,
        value,
        channel: 0,
    };
    let [l, _] = heard(&up, &[wheel(127), on(0, 57)]);
    assert!((pitch_of(&l[12_000..]) - 440.0).abs() < 4.0);
    // Pressure opens the volume from nothing.
    let soft = slot(Source::Pressure, Dest::Volume, -1.0);
    let press = NoteEvent::ChannelPressure {
        frame: 0,
        value: 127,
        channel: 0,
    };
    assert!(peak(&heard(&soft, &[press, on(0, 57)])[0][24_000..]) < 1e-3);
    // Key to pan: high on the right.
    let pan = slot(Source::Key, Dest::Pan, 1.0);
    let [l, r] = heard(&pan, &[on(0, 96)]);
    assert!(rms(&r) > 1.5 * rms(&l));
    let [l, r] = heard(&pan, &[on(0, 60)]);
    assert_eq!(l, r);
    // A note's own bend is a source, for that note alone.
    let own = slot(Source::NoteBend, Dest::Volume, 1.0);
    let bend = NoteEvent::Expression {
        frame: 1,
        pitch: 57,
        which: NoteExpr::Tuning,
        value: -12.0,
    };
    assert!(peak(&heard(&own, &[on(0, 57), bend])[0][24_000..]) < 1e-3);
}

/// The second oscillator by itself, with `more`.
fn second(more: &[(u32, f32)]) -> [Vec<f32>; 2] {
    let alone = [(param::OSC_LEVEL, 0.0), (param::OSC_LEVEL_2, 1.0)];
    let mut p = synth(48_000.0, &[&OPEN[..], &alone, more].concat());
    play(&mut *p, 24_000, &[on(0, 45)], &[256])
}

#[test]
fn each_oscillator_has_copies_of_its_own() {
    use param::*;
    let first = [(UNISON, 5.0), (DETUNE, 40.0), (SPREAD, 0.9)];
    // Left alone it has the first one's, and told to have as many it has the
    // same.
    let same = [
        &first[..],
        &[(UNISON_2, 5.0), (DETUNE_2, 40.0), (SPREAD_2, 0.9)],
    ]
    .concat();
    assert_eq!(second(&first), second(&same));
    // One of it is one of it, whatever the first has.
    let one = [&first[..], &[(UNISON_2, 1.0)]].concat();
    let [l, r] = second(&one);
    let bare = second(&[])[0].clone();
    assert_eq!(l, r);
    let off = l
        .iter()
        .zip(&bare)
        .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
    assert!(off < 1e-5, "{off}");
    // And its detune is its own: the first one's is nothing to it, and what
    // moves it moves only it.
    let mine = [
        (UNISON, 1.0),
        (DETUNE, 0.0),
        (UNISON_2, 4.0),
        (DETUNE_2, 25.0),
    ];
    let still = second(&mine);
    assert_eq!(still, second(&[&mine[..], &[(DETUNE, 90.0)]].concat()));
    let slot = |to: Dest| {
        let from = Source::Velocity as u8 as f32;
        [
            (source(9), from),
            (dest(9), to as u8 as f32),
            (amount(9), 0.5),
        ]
    };
    assert_eq!(still, second(&[&mine[..], &slot(Dest::Detune)].concat()));
    assert_ne!(still, second(&[&mine[..], &slot(Dest::Detune2)].concat()));
}

#[test]
fn synced_and_pushed_there_can_be_more_of_one_than_of_the_other() {
    use param::*;
    for (first, own) in [(1.0, 8.0), (8.0, 1.0), (3.0, 7.0)] {
        for way in [(SYNC, 1.0), (CROSS, 0.7), (FILTER_FM, 0.6)] {
            let sets = [
                &OPEN[..],
                &[(UNISON, first), (UNISON_2, own), (OSC_LEVEL_2, 0.7), way],
                &[(SEMI_2, 7.0), (DETUNE_2, 60.0)],
            ];
            let mut p = synth(48_000.0, &sets.concat());
            let [l, r] = play(&mut *p, 24_000, &[on(0, 40)], &[256]);
            for x in [&l, &r] {
                let most = peak(x);
                assert!(rms(x) > 0.02 && most < 2.0, "{first} {own} {way:?}: {most}");
            }
        }
    }
}

#[test]
fn a_low_cut_takes_out_what_is_under_it_and_nothing_else() {
    // A sine two octaves under it, and one three octaves over.
    let heard = |cut: f32, pitch: u8| {
        let sets = [
            &DULL[..],
            &[(param::CUTOFF, 18_000.0), (param::LOW_CUT, cut)],
            // The new engine for both.
            &[(param::MENV_DECAY, 1.0)],
        ]
        .concat();
        let mut p = synth(48_000.0, &sets);
        let [l, _] = play(&mut *p, 40_000, &[on(0, pitch)], &[256]);
        20.0 * rms(&l[20_000..]).log10()
    };
    let under = heard(440.0, 45) - heard(20.0, 45);
    let over = heard(440.0, 105) - heard(20.0, 105);
    assert!((under + 24.1).abs() < 0.5, "{under}");
    assert!(over.abs() < 0.1, "{over}");
    for hz in [110.0, 440.0, 3_520.0] {
        let drawn = applause_dsp::synth::filter::low_cut_response(440.0, 48_000.0, hz);
        let is = [-24.1, -3.0, 0.0][(hz.log2() - 110f32.log2()) as usize / 2];
        assert!((drawn - is).abs() < 0.2, "{hz}: {drawn}");
    }
}

#[test]
fn an_oscillator_moves_the_filter_as_fast_as_it_goes_itself() {
    // Through a filter that lets nothing of the wave through but its lowest,
    // moved at a pitch of its own, there are tones that neither has.
    let heard = |fm: f32| {
        let sets = [
            (param::SEMI_2, 7.0),
            (param::WAVE_2, 0.0),
            (param::CUTOFF, 700.0),
            (param::FILTER_FM, fm),
        ];
        let x = steady(48_000.0, &sets, 45);
        // Between the first and the second partial of the note.
        let at = 1.5 * hz(45);
        let turn = std::f64::consts::TAU * at / 48_000.0;
        let (mut re, mut im) = (0.0, 0.0);
        for (k, x) in x.iter().enumerate() {
            let shut = 0.5 - 0.5 * (std::f64::consts::TAU * k as f64 / 32_768.0).cos();
            re += shut * f64::from(*x) * (turn * k as f64).cos();
            im += shut * f64::from(*x) * (turn * k as f64).sin();
        }
        20.0 * (re.hypot(im) / 8_192.0).log10()
    };
    let (still, moved) = (heard(0.0), heard(0.7));
    assert!(still < -80.0 && moved > -50.0, "{still} and {moved}");
}

#[test]
fn notes_stand_from_left_to_right_and_one_at_a_time_in_the_middle() {
    let sides = |play_as: f32| -> Vec<f32> {
        let sets = [&DULL[..], &[(param::WIDTH, 1.0), (param::PLAY, play_as)]].concat();
        let mut p = synth(48_000.0, &sets);
        let one = |p: &mut dyn Plugin| {
            let [l, r] = play(p, 12_000, &[on(0, 60), off(6_000, 60)], &[256]);
            (rms(&r) - rms(&l)) / (rms(&r) + rms(&l))
        };
        (0..12).map(|_| one(&mut *p)).collect()
    };
    let poly = sides(0.0);
    let (least, most) = poly
        .iter()
        .fold((0.0f32, 0.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
    assert!(least < -0.4 && most > 0.4, "{poly:?}");
    assert!(
        poly.iter().sum::<f32>().abs() < 1.0,
        "on neither side: {poly:?}"
    );
    for mono in [1.0, 2.0] {
        assert!(sides(mono).iter().all(|x| x.abs() < 1e-6));
    }
}

/// The song from beat `start`, a block at a time, with `events` counted from
/// where it starts.
fn in_a_song(p: &mut dyn Plugin, start: f64, n: usize, events: &[NoteEvent]) -> Vec<f32> {
    let mut out = Vec::new();
    for k in 0..n.div_ceil(256) {
        let sample = k as i64 * 256;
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
        let here = events
            .iter()
            .filter(|e| e.frame() as i64 / 256 == sample / 256);
        let here: Vec<_> = here.map(|e| at_frame(*e, e.frame() % 256)).collect();
        let (mut l, mut r) = ([0.0; 256], [0.0; 256]);
        p.process(&mut l, &mut r, &here);
        out.extend(l);
    }
    out
}

#[test]
fn an_arpeggio_plays_the_keys_in_turn_on_the_songs_own_steps() {
    let arp = [
        (param::PLAY, 3.0),
        (param::ARP_RATE, 4.0),
        (param::ARP_OCTAVES, 2.0),
        (param::ARP_LENGTH, 0.9),
        (param::ATTACK, 0.001),
        (param::RELEASE, 0.001),
    ];
    let mut p = synth(48_000.0, &[&DULL[..], &arp].concat());
    // Half way through an eighth: silent until the next, a sixteenth away.
    let keys = [on(0, 69), on(0, 57)];
    let x = in_a_song(
        &mut *p,
        4.25,
        96_000,
        &[&keys[..], &[off(60_000, 57)]].concat(),
    );
    assert!(peak(&x[..5_990]) < 1e-6);
    for (k, hz) in [220.0, 440.0, 440.0, 880.0].into_iter().enumerate() {
        let from = 6_000 + 12_000 * k;
        let heard = pitch_of(&x[from + 1_000..from + 9_000]);
        assert!((heard - hz).abs() < 8.0, "step {k}: {heard} for {hz}");
        // And there is a gap before the next.
        assert!(peak(&x[from + 11_300..from + 11_990]) < 0.01, "step {k}");
    }
    // One key left, and then none: its octaves, and silence.
    let left = [66_000, 78_000].map(|from| pitch_of(&x[from + 1_000..from + 9_000]));
    let octaves = |hz: f32| (hz - 440.0).abs() < 8.0 || (hz - 880.0).abs() < 8.0;
    assert!(left.into_iter().all(octaves), "{left:?}");
    let x = in_a_song(&mut *p, 8.0, 48_000, &[off(0, 69)]);
    assert!(peak(&x[24_000..]) < 1e-6);
    // The same song is the same song.
    let twice = [0, 1].map(|_| {
        p.all_notes_off();
        in_a_song(&mut *p, 2.0, 48_000, &[]);
        p.prepare(48_000.0, 256);
        in_a_song(&mut *p, 0.0, 48_000, &keys)
    });
    assert!(peak(&twice[0]) > 0.05 && twice[0] == twice[1]);
}

#[test]
fn changing_who_plays_lets_go_of_what_was_being_played() {
    let mut p = synth(48_000.0, &DULL);
    let going = play(&mut *p, 12_000, &[on(0, 45), on(0, 57)], &[256]);
    assert!(peak(&going[0]) > 0.05);
    // To the arpeggio, which has the keys that are down already.
    p.set_param(param::PLAY, 3.0);
    let [l, _] = play(&mut *p, 24_000, &[], &[256]);
    assert!(peak(&l[12_000..]) > 0.05);
    // And away from it again: they have to be struck to be heard.
    p.set_param(param::PLAY, 0.0);
    let [l, _] = play(&mut *p, 24_000, &[], &[256]);
    assert!(peak(&l[12_000..]) < 1e-5);
    let [l, _] = play(&mut *p, 24_000, &[on(0, 57)], &[256]);
    assert!(peak(&l) > 0.05);
}

#[test]
fn in_time_with_the_song_it_is_where_the_song_is() {
    let sets = [
        &DULL[..],
        &[
            (param::LFO_2_SYNC, 1.0),
            (param::LFO_2_DIVISION, 5.0),
            (param::LFO_2_TOGETHER, 1.0),
            (param::LFO_2_SHAPE, 4.0),
            (param::source(0), Source::Lfo2 as u8 as f32),
            (param::dest(0), Dest::Volume as u8 as f32),
            (param::amount(0), 1.0),
        ],
    ]
    .concat();
    // A square, a beat long: loud for half a beat and silent for the other,
    // wherever in the song it starts to be played.
    for start in [0.0, 3.75] {
        let mut p = synth(48_000.0, &sets);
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
            let at = ((beat + (start * 2.0f64).ceil() / 2.0 - start) * 24_000.0) as usize;
            let loud = peak(&out[at - 1_000..at + 1_000]) > 0.05;
            let even = (beat + (start * 2.0f64).ceil() / 2.0).fract() < 0.5;
            assert_eq!(loud, even, "from {start}, {beat} beats in");
        }
    }
}

/// Nanoseconds a sample with `voices` notes held, the best of a few, in the
/// time this thread was given; and how slow the machine was meanwhile
/// (`measure::clock`).
fn cost(sets: &[(u32, f32)], voices: u8) -> (f64, f64) {
    let mut p = synth(48_000.0, sets);
    let notes: Vec<_> = (0..voices).map(|k| on(0, 36 + 4 * k)).collect();
    let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
    p.process(&mut l, &mut r, &notes);
    measure::clock::least(20, || {
        let began = measure::clock::now();
        for _ in 0..10 {
            p.process(&mut l, &mut r, &[]);
        }
        std::hint::black_box((&l, &r));
        began.elapsed().as_nanos() as f64 / (10.0 * 512.0)
    })
}

/// Read it from `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp
/// --test synth -- --nocapture cost`.
#[test]
fn what_it_costs() {
    use param::*;
    let sustain = (SUSTAIN, 1.0);
    let two: &[(u32, f32)] = &[
        sustain,
        (OSC_LEVEL_2, 0.8),
        (FINE_2, 6.0),
        (SUB_LEVEL, 0.3),
        (ENV_AMOUNT, 2.0),
        (FENV_SUSTAIN, 0.5),
        (LFO_CUTOFF, 0.4),
    ];
    let rich = [&RICH[..], &[sustain, (UNISON, 7.0), (LFO_CUTOFF, 0.5)]].concat();
    let own = [&rich[..], &LATER, &[(UNISON, 5.0)]].concat();
    let sync: &[(u32, f32)] = &[sustain, (OSC_LEVEL_2, 1.0), (SYNC, 1.0), (SEMI_2, 7.0)];
    for (name, sets) in [
        ("the old sound", &[sustain][..]),
        (
            "the old sound on the new engine",
            &[sustain, (MENV_DECAY, 1.0)],
        ),
        ("two oscillators, a sub and a moving filter", two),
        ("sync", sync),
        ("seven copies of two, a driven ladder, chorus", &rich),
        (
            "copies of their own, one moving the filter, a low cut",
            &own,
        ),
    ] {
        let [(none, _), (one, _), (all, slow)] = [0, 1, 16].map(|v| cost(sets, v));
        println!(
            "cost: {name}: {none:.1} ns a sample idle, {one:.1} for one, {all:.1} for 16: \
             {:.1} each, {:.2} % of a core at 48 kHz",
            (all - none) / 16.0,
            all * 48_000.0 / 1e7,
        );
        // A tenth of a core on the machine this was written on, with nothing
        // else to do: sixteen voices of the dearest of these are 1100 ns
        // there. As much more as this machine is slower just now.
        assert!(
            all < 2_000.0 * slow,
            "{name}: {all} ns, the machine {slow:.2} times slow"
        );
    }
}

#[test]
fn a_keyboards_panic_button_lets_every_note_go() {
    for panic in [120, 123] {
        for rich in [false, true] {
            // The plain engine, and the one a moved knob wakes.
            let sets: &[(u32, f32)] = if rich { &OPEN } else { &[] };
            let mut p = synth(48_000.0, sets);
            let mut events = vec![on(0, 60), on(0, 64), on(0, 67)];
            events.push(NoteEvent::Cc {
                frame: 12_000,
                controller: panic,
                value: 0,
                channel: 0,
            });
            let [l, _] = play(p.as_mut(), 96_000, &events, &[256]);
            assert!(peak(&l[6_000..12_000]) > 0.05);
            assert!(
                peak(&l[60_000..]) < 1e-4,
                "{panic} {rich}: {}",
                peak(&l[60_000..])
            );
        }
    }
}
