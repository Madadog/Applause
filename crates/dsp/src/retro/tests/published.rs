//! **The Atari chips' and the PC Engine's noise, held to what is published**:
//! figures copied from documents, not worked out from the code.
//!
//! * *Altirra*: Avery Lee, "Altirra Hardware Reference Manual", sections 5.3
//!   and 5.5 and appendix A.
//! * *Stolberg*: Eckhard Stolberg, "Atari 2600 VCS Sound Frequency and Waveform
//!   Guide", whose tables were compared with recordings.
//! * The PC Engine's taps and clocks are the ones two emulators have, Mednafen
//!   and MAME. No document of Hudson's was found to hold them to.

use super::super::chips::{Chip, CHIPS, NOISES};
use super::super::noise::{Gate, Leap, Register, Shift};
use super::super::params::{param as p, Settings, Values};
use super::super::tuning::Rates;

fn wired(name: &str) -> Register {
    let n = NOISES.iter().find(|n| n.0 == name).expect(name);
    let gate = [Gate::Open, Gate::Five, Gate::Thirty][n.4 as usize];
    Register {
        bits: n.1,
        taps: n.2,
        gate,
        ..Register::default()
    }
}

/// What is heard of the next `n` clocks.
fn heard(r: &Register, n: usize) -> String {
    let leap = Leap::new(r);
    let mut s = Shift::new(r);
    let bit = |s: &Shift| if s.level(r) > 0.0 { '1' } else { '0' };
    (0..n)
        .map(|_| {
            let b = bit(&s);
            s.clock(r, Some(&leap));
            b
        })
        .collect()
}

fn upside_down(s: &str) -> String {
    let other = |c| if c == '1' { '0' } else { '1' };
    s.chars().map(other).collect()
}

/// Whether `r` goes round as `published` does, from wherever either begins. A
/// register made the other way up is the same sound.
fn goes_round_as(r: &Register, published: &str) -> bool {
    let n = published.len();
    let ours = heard(r, 2 * n);
    // And then again: that is all there is of it.
    ours[..n] == ours[n..] && (ours.contains(published) || ours.contains(&upside_down(published)))
}

#[test]
fn the_pokeys_short_registers_put_out_the_patterns_in_the_manual() {
    // Altirra 5.5, "4-bit and 5-bit noise generators".
    assert!(goes_round_as(&wired("Atari 4-bit"), "000011101100101"));
    let five = "0000011100100010101111011010011";
    assert!(goes_round_as(&wired("Atari 5-bit"), five));
    // Backwards would be another register, and is not mistaken for it.
    let back: String = five.chars().rev().collect();
    assert!(!goes_round_as(&wired("Atari 5-bit"), &back));
}

/// The low byte of a register that the POKEY has to be read at `RANDOM`.
fn random(state: u32) -> u32 {
    state & 0xff
}

#[test]
fn the_pokeys_nine_bits_read_once_a_line_are_the_bytes_in_the_manual() {
    // Altirra 5.5: "If the main LFSR is in 9-bit mode and samples are taken from
    // RANDOM every scan line ..., part of the sequence is as follows: 00 DF EE
    // 16 B9." A line is 114 clocks.
    let published = [0x00, 0xdf, 0xee, 0x16, 0xb9];
    let found = |r: &Register| {
        let mut at = r.start();
        (0..511).any(|_| {
            at = r.moved(at);
            let mut s = at;
            published.iter().all(|want| {
                let is = random(s) == *want;
                (0..114).for_each(|_| s = r.moved(s));
                is
            })
        })
    };
    assert!(found(&wired("POKEY 9-bit")));
    // The TIA's nine bits have their wire in another place.
    assert!(!found(&wired("TIA 9-bit")));

    // And four clocks after all ones it is 1F.
    let r = wired("POKEY 9-bit");
    let after = (0..4).fold(0x1ff, |s, _| r.moved(s));
    assert_eq!(random(after), 0x1f);
}

#[test]
fn the_pokeys_seventeen_bits_are_where_the_manuals_arithmetic_puts_them() {
    // Altirra, appendix A: the value of RANDOM at any clock, by arithmetic on
    // polynomials modulo x^17 + x^12 + 1. Worked out apart from this program.
    let r = wired("POKEY 17-bit");
    let mut s = 0xffff;
    let published = [(0, 0xff), (114, 0x31), (1_000, 0x63), (50_000, 0x99)];
    let mut clock = 0;
    for (at, want) in published {
        (clock..at).for_each(|_| s = r.moved(s));
        clock = at;
        assert_eq!(random(s), want, "at {at}");
    }
    assert_eq!(r.repeats(200_000), Some(131_071));
}

#[test]
fn a_pokey_note_hears_what_the_manual_says_it_does() {
    // Altirra 5.3, "Noise sampling artifacts". On the 64 kHz clock, AUDF $CC is
    // 5740 clocks, which is ten places of the 4-bit register's fifteen: three of
    // its bits over and over, and one time in five those are all alike.
    let four = Register {
        stride: 0xcd * 28,
        ..wired("Atari 4-bit")
    };
    assert_eq!(four.stride, 5_740);
    let three = heard(&four, 60);
    assert!(three
        .as_bytes()
        .chunks(3)
        .all(|c| c == &three.as_bytes()[..3]));
    // $48 is 2044 clocks, and four times round the nine bits: silence.
    let nine = Register {
        stride: 0x49 * 28,
        ..wired("POKEY 9-bit")
    };
    assert_eq!(nine.stride, 511 * 4);
    let one = heard(&nine, 100);
    assert!(!(one.contains('0') && one.contains('1')), "{one}");
}

#[test]
fn a_pokey_tunes_as_the_manual_has_it() {
    // Altirra 5.3: the nearest to 440 Hz on the 64 kHz clock is AUDF 72, which is
    // 437.8.
    let chip = chip("POKEY");
    let got = chip.0.pitch(440.0, chip.1);
    assert!((got - 437.8).abs() < 0.05, "{got}");
}

/// A chip's clock and how long its first oscillator takes to go round.
fn chip(name: &str) -> (super::super::tuning::Chip, f64) {
    let mut values = Values::default();
    for &(id, v) in Chip::named(name).unwrap().sets {
        values.set(id, v);
    }
    let s = Settings::read(&values, 120.0, None);
    (s.chip, s.osc[0].clocks)
}

#[test]
fn the_tias_waveforms_are_the_ones_in_the_guide() {
    // Stolberg, by the number that goes into AUDC.
    for (audc, name, published) in [
        ("1", "Atari 4-bit", "001010000111011"),
        (
            "6 and 10",
            "TIA 31 into a square",
            "1111111111111000000000000000000",
        ),
        (
            "7",
            "Atari 5 into a square",
            "0010110011111000110111010100001",
        ),
        ("9", "Atari 5-bit", "0010110011111000110111010100001"),
    ] {
        assert!(goes_round_as(&wired(name), published), "AUDC {audc}");
    }
    // 8: "511 bits long (white noise)".
    assert_eq!(wired("TIA 9-bit").repeats(10_000), Some(511));
    // 2: one register through the other, "465 bits long". The bits that are let
    // through are the 4-bit register's, at the clocks the guide marks.
    let let_through = "0100000000000000000100000000000";
    let r = wired("TIA 31 into 4");
    assert_eq!(r.repeats(1_000), Some(465));
    let ours = heard(&r, 2 * 465);
    let alone = heard(&wired("Atari 4-bit"), 15);
    let fits = |from: usize| {
        let mut source = 0;
        (0..465).all(|k| {
            source += usize::from(let_through.as_bytes()[(k + from) % 31] == b'1');
            ours.as_bytes()[k + 1] == alone.as_bytes()[source % 15]
        })
    };
    assert!((0..31).any(fits));
    // 3: the 5-bit register for a gate, which lets sixteen of 31 through.
    assert_eq!(wired("Atari 5 into 4").repeats(1_000), Some(465));
}

#[test]
fn the_tias_pitches_are_the_ones_in_the_guide() {
    // Stolberg, for a machine of exactly 262 lines and 60 frames, 31440 Hz, with
    // nothing in AUDF. A real one is 31399.5, one part in 776 lower.
    let real = chip("TIA").0.clock;
    let guide = 31_440.0;
    assert!((real / guide - 1.0).abs() < 0.0014, "{real}");
    for (loops, published) in [
        (15.0, 2_096.0),
        (31.0, 1_014.2),
        (511.0, 61.5),
        (465.0, 67.6),
    ] {
        assert!((guide / loops - published).abs() < 0.05, "{published}");
    }
    let clocks = |osc: usize| {
        let sets = Chip::named("TIA").unwrap().sets;
        let id = [p::OSC_A, p::OSC_B][osc] + p::CLOCKS;
        f64::from(sets.iter().find(|s| s.0 == id).unwrap().1)
    };
    assert_eq!(guide / clocks(0), 15_720.0, "AUDC 4");
    assert_eq!(guide / clocks(1), 5_240.0, "AUDC 12");
}

#[test]
fn the_pc_engines_noise_is_as_two_emulators_have_it() {
    // Eighteen bits, 0, 1, 11, 12 and 17 of them added together, from 1.
    let r = wired("PC Engine 18-bit");
    let taps = [0, 1, 11, 12, 17].iter().map(|t| 1 << t).sum::<u32>();
    assert_eq!((r.bits, r.taps), (18, taps));
    // 64 clocks of 3.58 MHz for each step the register is under 31, and 32 at
    // 31 itself.
    let clock = chip("HuC6280").0.clock;
    assert_eq!(clock, 3_579_545.0);
    let every: Vec<u32> = (0..32).map(|n| Rates::Engine.clocks(n)).collect();
    let published = |register: u32| match 31 - register {
        0 => 32,
        n => 64 * n,
    };
    let want: Vec<u32> = (0..32).rev().map(published).collect();
    assert_eq!(every, want);
    assert_eq!(Rates::Engine.count(), Some(32));
    // And that is said where the chip is picked.
    let unsure: Vec<&str> = CHIPS
        .iter()
        .filter(|c| c.doubt().is_some())
        .map(|c| c.name)
        .collect();
    assert_eq!(unsure, ["HuC6280"]);
}
