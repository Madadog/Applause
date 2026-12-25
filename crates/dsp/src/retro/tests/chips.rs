//! What the chips' documents say, held against what is heard.

use super::super::chips::{Chip, CHIPS, NOISES};
use super::super::draw::{Drawing, Lane, Sequence};
use super::super::noise::{Gate, Heard, Register, Shift};
use super::super::params::{param as p, wave as w};
use super::super::presets::{Sound, SOUNDS};
use super::rate::played;

const SR: usize = 48_000;

/// Cycles a second, from where it goes up through the middle.
fn pitch(y: &[f32]) -> f64 {
    let y = &y[y.len() / 4..];
    let mean = y.iter().sum::<f32>() / y.len() as f32;
    let mut ups = Vec::new();
    for (i, w) in y.windows(2).enumerate() {
        let (a, b) = (w[0] - mean, w[1] - mean);
        if a < 0.0 && b >= 0.0 {
            ups.push(i as f64 + f64::from(a / (a - b)));
        }
    }
    (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * SR as f64
}

/// A chip and whatever is on top of it.
fn with(chip: &str, sets: &[(u32, f32)]) -> Vec<(u32, f32)> {
    let mut all = Chip::named(chip).unwrap().sets.to_vec();
    all.extend_from_slice(sets);
    all
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

#[test]
fn every_chip_plays_the_note_its_register_makes() {
    // C7, where they differ: 2093 Hz is asked of all of them. The number in
    // the register, and what it comes to, worked out by hand.
    let drawn = [(p::OSC_A + p::WAVE, f32::from(w::DRAWN))];
    for (chip, sets, hz) in [
        ("2A03", &[][..], 1_789_773.0 / (16.0 * 53.0)),
        ("2A07", &[], 1_662_607.0 / (16.0 * 50.0)),
        ("Game Boy", &[], 4_194_304.0 / (32.0 * 63.0)),
        ("SID", &[], 35_641.0 * 985_248.0 / 16_777_216.0),
        ("AY-3-8910", &[], 1_773_400.0 / (16.0 * 53.0)),
        ("YM2149", &[], 2_000_000.0 / (16.0 * 60.0)),
        ("SN76489", &[], 3_579_545.0 / (32.0 * 53.0)),
        ("HuC6280", &drawn, 3_579_545.0 / (32.0 * 53.0)),
        ("SCC", &drawn, 3_579_545.0 / (32.0 * 53.0)),
        ("Paula", &drawn, 3_546_895.0 / (32.0 * 53.0)),
        // 1.79 MHz by 28, and by two, and by 15: half a semitone out.
        ("POKEY", &[], 1_789_773.0 / (56.0 * 15.0)),
        // 31400 by two, and by 8: that is all there is up here.
        ("TIA", &[], 31_399.5 / (2.0 * 8.0)),
        ("No chip", &[], 2_093.004_5),
    ] {
        let y = played(
            SR,
            &with(chip, sets),
            &Drawing::default(),
            &[(0.0, 1.0, 96)],
            0.8,
        );
        let got = pitch(&y);
        assert!(cents(got, hz).abs() < 0.1, "{chip}: {got} for {hz}");
    }
}

#[test]
fn registers_repeat_when_the_documents_say() {
    let length = |bits: u32, taps: u32, gate: Gate| {
        let r = Register {
            bits,
            taps,
            gate,
            ..Register::default()
        };
        r.repeats(1 << 24).unwrap()
    };
    let open = Gate::Open;
    assert_eq!(length(15, 0b11, open), 32_767);
    assert_eq!(length(15, 0b100_0001, open), 93);
    assert_eq!(length(7, 0b11, open), 127);
    assert_eq!(length(17, 0b1001, open), 131_071);
    assert_eq!(length(16, 0b1001, open), 57_337);
    assert_eq!((length(16, 1, open), length(15, 1, open)), (16, 15));
    assert_eq!(length(18, 137_219, open), 131_071);
    assert_eq!(length(23, 0b10_0001, open), 8_388_607);
    assert_eq!((length(4, 0b11, open), length(5, 0b101, open)), (15, 31));
    assert_eq!(
        (length(9, 0b1_0001, open), length(17, 0b10_0001, open)),
        (511, 131_071)
    );
    // Sixteen clocks of every 31 get through the 5-bit register, and two
    // through the divider.
    assert_eq!(length(4, 0b11, Gate::Five), 465);
    assert_eq!(length(4, 0b11, Gate::Thirty), 465);
    assert_eq!(length(2, 1, Gate::Thirty), 31);
    // The other cycle of the short 2A03, which a register can be caught in.
    let r = Register {
        taps: 0b100_0001,
        ..Register::default()
    };
    let shortest = (1..r.mask())
        .map(|from| {
            let mut s = r.moved(from);
            let mut n = 1;
            while s != from {
                s = r.moved(s);
                n += 1;
            }
            n
        })
        .min();
    assert_eq!(shortest, Some(31));
    for (name, bits, taps, ..) in NOISES {
        assert!((2..=24).contains(bits) && *taps < 1 << bits, "{name}");
    }
}

#[test]
fn a_register_that_runs_free_is_the_same_one_looked_at_less_often() {
    // Only every nth bit of the whole sequence, whatever n is.
    for (bits, taps) in [(4, 0b11), (9, 0b1_0001), (17, 0b10_0001)] {
        let one = Register {
            bits,
            taps,
            ..Register::default()
        };
        for stride in [2, 15, 56, 1234, 99_999] {
            let r = Register { stride, ..one };
            let leap = super::super::noise::Leap::new(&r);
            let (mut a, mut b) = (Shift::new(&one), Shift::new(&r));
            for _ in 0..20 {
                (0..stride).for_each(|_| a.clock(&one, None));
                b.clock(&r, Some(&leap));
                assert_eq!(a.level(&one), b.level(&r));
            }
        }
    }
    // So a POKEY's 4-bit noise divided by a multiple of 15 is no noise at all,
    // and that is why its basses are only good on some notes.
    let r = Register {
        bits: 4,
        taps: 0b11,
        stride: 15 * 28,
        ..Register::default()
    };
    let leap = super::super::noise::Leap::new(&r);
    let mut s = Shift::new(&r);
    let first = s.level(&r);
    for _ in 0..50 {
        s.clock(&r, Some(&leap));
        assert_eq!(s.level(&r), first);
    }
}

#[test]
fn short_noise_is_in_tune_with_everything_else() {
    // One loop of the register to each cycle of the note.
    for (bits, taps) in [(15, 0b100_0001u32), (7, 0b11), (16, 1), (4, 0b11)] {
        let sets = [
            (p::COUNTER, 0.0),
            (p::OSC_A + p::WAVE, 0.0),
            (p::NOISE, 1.0),
            (p::NOISE_BITS, bits as f32),
            (p::NOISE_TAPS, taps as f32),
            (p::NOISE_FOLLOW, 2.0),
        ];
        let y = played(SR, &sets, &Drawing::default(), &[(0.0, 2.0, 57)], 1.0);
        // Eleven cycles of 220 Hz are 2400 samples, and it is the same again.
        let eleven = 2400;
        let y = &y[SR / 4..];
        let same = |by: usize| {
            let n = 8192;
            let (a, b) = (&y[..n], &y[by..by + n]);
            let dot: f32 = a.iter().zip(b).map(|(a, b)| a * b).sum();
            let size: f32 = a.iter().map(|a| a * a).sum();
            dot / size
        };
        assert!(same(eleven) > 0.9, "{bits} bits: {}", same(eleven));
        assert!(
            same(eleven + 97) < 0.8,
            "{bits} bits: {}",
            same(eleven + 97)
        );
    }
}

#[test]
fn a_volume_register_has_its_levels_and_no_others() {
    // Two decibels a step on the SN76489: hold a note at each volume of a
    // sequence and measure it.
    let mut drawing = Drawing::default();
    let steps: Vec<i8> = (1..=15).rev().map(|v| ((v * 64 + 7) / 15) as i8).collect();
    *drawing.lane_mut(Lane::Volume) = Sequence::of(&steps).speed(6);
    let y = played(SR, &with("SN76489", &[]), &drawing, &[(0.0, 2.0, 69)], 1.5);
    let size = |n: usize| {
        let y = &y[n * 4800 + 1200..n * 4800 + 4400];
        (y.iter().map(|y| y * y).sum::<f32>() / y.len() as f32).sqrt()
    };
    for n in 0..14 {
        let db = 20.0 * (size(n + 1) / size(n)).log10();
        assert!((db + 2.0).abs() < 0.12, "step {n}: {db}");
    }
}

#[test]
fn envelopes_take_as_long_as_the_counters_do() {
    // A Game Boy envelope of pace 2 from 15: thirty 64ths of a second.
    let sets = [
        (p::DECAY, 16.0 / 32.0),
        (p::SUSTAIN, 0.0),
        (p::VELOCITY, 0.0),
    ];
    let y = played(
        SR,
        &with("Game Boy", &sets),
        &Drawing::default(),
        &[(0.0, 2.0, 69)],
        1.0,
    );
    let loud = |t: f64| {
        let at = (t * SR as f64) as usize;
        y[at..at + 220].iter().fold(0.0f32, |m, y| m.max(y.abs()))
    };
    let full = loud(0.02);
    assert!(
        loud(0.43) > full * 0.03,
        "still there before 15/32 of a second"
    );
    assert!(loud(0.52) < full * 0.02, "and gone after");
    // Half way down half way through, to a step of it.
    assert!((loud(0.25) / full - 0.5).abs() < 0.07);
}

#[test]
fn a_sweep_moves_the_register_by_a_fraction_of_itself() {
    // The 2A03's, down by an eighth sixty times a second.
    let sets = [(p::SWEEP, -3.0), (p::SWEEP_RATE, 60.0)];
    let y = played(
        SR,
        &with("2A03", &sets),
        &Drawing::default(),
        &[(0.0, 1.0, 93)],
        0.7,
    );
    // After three sweeps 1760 Hz has been divided by 9/8 three times.
    let at = |from: f64, to: f64| pitch(&y[(from * SR as f64) as usize..(to * SR as f64) as usize]);
    let third = at(3.0 / 60.0 + 0.002, 4.0 / 60.0 - 0.001);
    assert!(
        cents(third, 1760.0 / 1.125f64.powi(3)).abs() < 15.0,
        "{third}"
    );
    // And it stops when it runs off the end of the register.
    assert!(y[(0.6 * SR as f64) as usize..]
        .iter()
        .all(|y| y.abs() < 0.03));
}

#[test]
fn every_sound_is_heard_at_about_the_same_level() {
    for s in SOUNDS {
        assert!(Chip::named(s.chip).is_some(), "{}", s.name);
        let notes = [(0.0, 0.4, 48), (0.5, 0.4, 60)];
        let y = played(SR, &s.params(), &s.drawing(), &notes, 1.0);
        // `played` puts both sides together; this is one of them.
        let y: Vec<f32> = y.iter().map(|y| y / 1.7).collect();
        let peak = y.iter().fold(0.0f32, |m, y| m.max(y.abs()));
        let rms = |y: &[f32]| (y.iter().map(|y| y * y).sum::<f32>() / y.len() as f32).sqrt();
        let loud = y.chunks(2400).map(rms).fold(0.0, f32::max);
        println!("{:28}{peak:7.2}{:7.1} dB", s.name, 20.0 * loud.log10());
        assert!((0.1..0.95).contains(&peak), "{}: {peak}", s.name);
    }
    for chip in CHIPS {
        assert!(SOUNDS.iter().any(|s| s.chip == chip.name), "{}", chip.name);
    }
    let mut names: Vec<_> = SOUNDS.iter().map(|s| s.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), SOUNDS.len());
    assert!(Sound::named("SID arpeggio").is_some());
}

#[test]
fn what_is_heard_of_the_register_is_balanced() {
    for heard in [Heard::Bit, Heard::Eight, Heard::Levels] {
        let r = Register {
            bits: 23,
            taps: 0b10_0001,
            heard,
            ..Register::default()
        };
        let mut s = Shift::new(&r);
        let n = 200_000;
        let sum: f32 = (0..n)
            .map(|_| {
                s.clock(&r, None);
                s.level(&r)
            })
            .sum();
        assert!((sum / n as f32).abs() < 0.01, "{heard:?}");
    }
}
