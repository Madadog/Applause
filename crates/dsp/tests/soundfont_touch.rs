//! **What a bank says a key and its velocity do is done in the SoundFont
//! player**: for each note, over what every player is to do unasked.

use applause_dsp_shared as _;

#[allow(dead_code)]
#[path = "measure/mod.rs"]
mod measure;

use applause_audio_file::soundfont::testing::{Bank, Sample, Zone};
use applause_dsp::soundfont::{param, SoundFontPlayer};
use applause_plugin::{NoteEvent, Plugin};
use applause_rt::alloc::{count_allocs, CountingAllocator};
use measure::{db, rms};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const RATE: f32 = 48_000.0;

const CUTOFF: u16 = 8;
const PAN: u16 = 17;
const ATTACK: u16 = 34;
const SOFTER: u16 = 48;
const FINE: u16 = 52;
const ROUND: u16 = 54;

/// How hard a key is struck: the soft end up, along the usual curve and
/// straight; and the hard end up. Which key it is. The wheel.
const LOUDNESS: u16 = 0x502;
const SOFTNESS: u16 = 0x102;
const HARDNESS: u16 = 0x002;
const KEY: u16 = 0x003;
const WHEEL: u16 = 0x081;

/// A sine that goes round, by an instrument that says `mods` of `settings`, and
/// by a preset that says `over`.
fn player(settings: &[(u16, i16)], mods: &[[u16; 4]], over: &[[u16; 4]]) -> SoundFontPlayer {
    let mut all = Zone::all(&[(ROUND, 1)]);
    all.settings.extend(settings);
    all.mods = mods.to_vec();
    let mut preset = Zone::of(0, &[]);
    preset.mods = over.to_vec();
    let bank = Bank {
        name: "Touch",
        samples: vec![Sample {
            turn: (2_000, 8_000),
            ..Sample::sine("Sine", 8_000, 80.0)
        }],
        instruments: vec![("Sine", vec![all, Zone::of(0, &[])])],
        presets: vec![(0, 0, "Sine", vec![preset])],
        ..Bank::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.sf2");
    bank.write(&path).unwrap();
    let mut player = SoundFontPlayer::open(&path).unwrap();
    player.prepare(RATE, 512);
    player
}

fn play(p: &mut SoundFontPlayer, key: u8, velocity: u8) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; 24_000], vec![0.0; 24_000]);
    let on = NoteEvent::On {
        frame: 0,
        pitch: key,
        velocity: f32::from(velocity) / 127.0,
    };
    for (n, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
        p.process(
            l,
            r,
            if n == 0 {
                std::slice::from_ref(&on)
            } else {
                &[]
            },
        );
    }
    p.all_notes_off();
    let (mut rest, mut too) = (vec![0.0; 48_000], vec![0.0; 48_000]);
    p.process(&mut rest, &mut too, &[]);
    [l, r]
}

/// How loud the left of a note is once it is going, in dB.
fn loud(p: &mut SoundFontPlayer, key: u8, velocity: u8) -> f32 {
    db(rms(&play(p, key, velocity)[0][12_000..]))
}

fn near(a: f32, b: f32, by: f32) {
    assert!((a - b).abs() < by, "{a} and not {b}");
}

#[test]
fn a_bank_that_says_nothing_or_what_is_usual_plays_as_it_did() {
    let mut plain = player(&[], &[], &[]);
    let mut usual = player(&[], &[[LOUDNESS, SOFTER, 960, 0]], &[]);
    // What only a wheel moves is not a note's.
    let mut wheel = player(&[], &[[WHEEL, CUTOFF, 2_400, 0]], &[]);
    let full = loud(&mut plain, 60, 127);
    for velocity in [1, 30, 64, 100, 127] {
        let said = 40.0 * (f32::from(velocity) / 127.0).log10();
        near(loud(&mut plain, 60, velocity) - full, said, 0.05);
        near(loud(&mut usual, 60, velocity) - full, said, 0.05);
        assert_eq!(
            play(&mut wheel, 60, velocity),
            play(&mut plain, 60, velocity)
        );
    }
}

#[test]
fn a_filter_is_opened_by_how_hard_a_key_is_struck() {
    // At 300 Hz, five octaves up for the hardest; and the note is at 600.
    let mut p = player(&[(CUTOFF, 6_237)], &[[HARDNESS, CUTOFF, 6_000, 0]], &[]);
    let mut open = player(&[], &[], &[]);
    let lost = |p: &mut _, open: &mut _, v| loud(p, 60, v) - loud(open, 60, v);
    near(lost(&mut p, &mut open, 127), 0.0, 0.5);
    assert!(lost(&mut p, &mut open, 1) < -9.0);
    // It is the bank's own, and goes with that.
    p.set_param(param::BANK_MOD, 0.0);
    near(lost(&mut p, &mut open, 1), 0.0, 0.05);
    // And one that is open can be closed.
    let mut p = player(&[], &[[SOFTNESS, CUTOFF, (-9_600i16) as u16, 0]], &[]);
    near(lost(&mut p, &mut open, 127), 0.0, 0.1);
    assert!(lost(&mut p, &mut open, 1) < -12.0);
}

#[test]
fn a_velocity_curve_of_its_own_takes_the_place_of_the_usual() {
    let mut half = player(&[], &[[LOUDNESS, SOFTER, 480, 0]], &[]);
    let full = loud(&mut half, 60, 127);
    near(
        loud(&mut half, 60, 64) - full,
        20.0 * (64f32 / 127.0).log10(),
        0.05,
    );
    // As much of it as is asked for.
    half.set_param(param::VEL_SENS, 0.5);
    near(
        loud(&mut half, 60, 64) - full,
        10.0 * (64f32 / 127.0).log10(),
        0.05,
    );
    half.set_param(param::VEL_SENS, 0.0);
    near(loud(&mut half, 60, 1) - full, 0.0, 0.05);
    // One of nothing is that velocity does nothing.
    let mut none = player(&[], &[[LOUDNESS, SOFTER, 0, 0]], &[]);
    near(loud(&mut none, 60, 1) - full, 0.0, 0.05);
    // And a preset's is added to it: here to what is usual.
    let mut less = player(&[], &[], &[[LOUDNESS, SOFTER, (-480i16) as u16, 0]]);
    near(
        loud(&mut less, 60, 64) - full,
        20.0 * (64f32 / 127.0).log10(),
        0.05,
    );
}

#[test]
fn a_velocity_and_a_key_move_what_else_a_bank_says_they_do() {
    // Up to eight times as long to begin, of an eighth of a second.
    let mut slow = player(&[(ATTACK, -3_600)], &[[SOFTNESS, ATTACK, 3_600, 0]], &[]);
    let begun = |x: &[f32]| rms(&x[4_800..6_000]) / rms(&x[..].rchunks(1_200).next().unwrap());
    near(begun(&play(&mut slow, 60, 127)[0]), 0.9, 0.12);
    assert!(begun(&play(&mut slow, 60, 1)[0]) < 0.35);
    // From the left to the right along the keys: 1000 from end to end.
    let mut wide = player(&[(PAN, -500)], &[[KEY, PAN, 1_000, 0]], &[]);
    let [l, r] = play(&mut wide, 12, 127);
    assert!(rms(&l) > 4.0 * rms(&r));
    let [l, r] = play(&mut wide, 115, 127);
    assert!(rms(&r) > 4.0 * rms(&l));
    // An octave down when hardly struck.
    let mut low = player(&[], &[[SOFTNESS, FINE, (-1_200i16) as u16, 0]], &[]);
    let turns = |x: &[f32]| x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
    let (hard, soft) = (play(&mut low, 60, 127), play(&mut low, 60, 1));
    near(turns(&hard[0]) / turns(&soft[0]), 2.0, 0.05);
}

#[test]
fn whatever_a_bank_asks_for_is_played_and_nothing_is_allocated() {
    for to in 0..70 {
        for amount in [i16::MIN, -1, 1, i16::MAX] {
            // Many a time over: each from another curve is one of its own.
            let codes = [
                0x002, 0x102, 0x202, 0x302, 0x402, 0x502, 0x802, 0xc02, 0x003,
            ];
            let mods = codes.map(|code| [code, to, amount as u16, 0]);
            let mut p = player(&[(CUTOFF, 9_000)], &mods, &mods);
            let (mut l, mut r) = (vec![0.0; 2_048], vec![0.0; 2_048]);
            for velocity in [0.01, 0.6, 1.0] {
                let on = NoteEvent::On {
                    frame: 0,
                    pitch: 70,
                    velocity,
                };
                let ((), report) = count_allocs(|| p.process(&mut l, &mut r, &[on]));
                assert_eq!(report.count, 0, "{to} by {amount}: {report}");
                let most = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
                // A filter that rings at 96 dB is as loud as it says.
                assert!(most.is_finite(), "{to} by {amount}");
            }
        }
    }
}
