//! **The struck drums**: that they behave like drums, whatever the numbers in
//! `specs.rs` happen to be. How near they are to recorded ones is another
//! question, and `tools/drum_score.py` answers it.

use applause_dsp_shared as _;

use applause_dsp::drums::{acoustic, kits::KITS, param, DrumMachine, Slot, INFO};
use applause_music::Piece;
use applause_plugin::{NoteEvent, Plugin};

const SR: f32 = 48_000.0;
const KICK: u8 = 36;
const SNARE: u8 = 38;
const CLOSED: u8 = 42;
const PEDAL: u8 = 44;
const OPEN: u8 = 46;
const CRASH: u8 = 49;

/// The kits made of struck drums.
fn struck_kits() -> impl Iterator<Item = &'static applause_dsp::drums::kits::Kit> + Clone {
    KITS.iter().filter(|k| k.mics.is_some())
}

fn kit(id: u32, sr: f32) -> DrumMachine {
    let mut d = DrumMachine::new();
    d.prepare(sr, 512);
    d.set_param(param::KIT, id as f32);
    d.set_param(param::HUMANISE, 0.0);
    d
}

/// `hits` are `(second, note, velocity)`.
fn play(
    d: &mut DrumMachine,
    sr: f32,
    secs: f32,
    hits: &[(f32, u8, f32)],
    block: usize,
) -> (Vec<f32>, Vec<f32>) {
    let len = (secs * sr) as usize;
    let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
    let mut at = 0;
    while at < len {
        let to = (at + block).min(len);
        let events: Vec<_> = hits
            .iter()
            .map(|&(t, pitch, velocity)| ((t * sr) as usize, pitch, velocity))
            .filter(|(t, ..)| (at..to).contains(t))
            .map(|(t, pitch, velocity)| NoteEvent::On {
                frame: (t - at) as u32,
                pitch,
                velocity,
                channel: 0,
            })
            .collect();
        d.process(&mut l[at..to], &mut r[at..to], &events);
        at = to;
    }
    (l, r)
}

fn one(id: u32, note: u8, velocity: f32, secs: f32) -> Vec<f32> {
    let (l, r) = play(&mut kit(id, SR), SR, secs, &[(0.0, note, velocity)], 256);
    l.iter().zip(&r).map(|(l, r)| l + r).collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}
fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

/// The power within a third of an octave of `hz`, in dB, by turning it down to
/// nothing and averaging what is left.
fn power_at(x: &[f32], hz: f32, sr: f32) -> f32 {
    let wide = hz * 0.12;
    let k = (-std::f32::consts::TAU * wide / sr).exp();
    let (mut re, mut im) = ([0.0f32; 4], [0.0f32; 4]);
    let mut sum = 0.0f64;
    for (i, v) in x.iter().enumerate() {
        let w = std::f64::consts::TAU * (hz as f64 * i as f64 / sr as f64).fract();
        let (s, c) = w.sin_cos();
        let mut z = [v * c as f32, v * s as f32];
        for stage in 0..4 {
            re[stage] = z[0] + (re[stage] - z[0]) * k;
            im[stage] = z[1] + (im[stage] - z[1]) * k;
            z = [re[stage], im[stage]];
        }
        sum += (z[0] * z[0] + z[1] * z[1]) as f64;
    }
    10.0 * (sum / x.len() as f64).max(1e-18).log10() as f32
}

// --- what a player hears -----------------------------------------------------

/// A harder hit is more of the top as well as more of everything: a kick and a
/// tom by a lot, the others at least not the other way round.
#[test]
fn a_harder_hit_is_brighter_as_well_as_louder() {
    for (id, note, high, least) in [
        (20, KICK, 2_500.0, 5.0),
        (21, KICK, 2_500.0, 4.0),
        (24, KICK, 2_500.0, 5.0),
        (20, 47, 2_500.0, 5.0),
        (22, 41, 2_000.0, 5.0),
        (20, SNARE, 2_500.0, 0.0),
        (20, CRASH, 6_000.0, 1.0),
    ] {
        let (soft, hard) = (one(id, note, 0.35, 0.4), one(id, note, 1.0, 0.4));
        assert!(rms(&hard) > 2.0 * rms(&soft), "kit {id} note {note}");
        let tilt = |x: &[f32]| power_at(x, high, SR) - db(rms(x));
        let by = tilt(&hard) - tilt(&soft);
        assert!(by > least, "kit {id} note {note} is brighter by {by:.1} dB");
    }
}

/// The foot and the stick both close an open pair of hats, and how fast is the
/// choke knob's to say.
#[test]
fn a_closed_hat_stops_an_open_one() {
    for k in struck_kits() {
        for stop in [CLOSED, PEDAL] {
            let tail = |hits: &[(f32, u8, f32)]| {
                let mut d = kit(k.id, SR);
                let (l, _) = play(&mut d, SR, 1.0, hits, 256);
                rms(&l[(0.7 * SR) as usize..])
            };
            let open = tail(&[(0.0, OPEN, 1.0)]);
            let stopped = tail(&[(0.0, OPEN, 1.0), (0.2, stop, 0.4)]);
            assert!(
                db(stopped) < db(open) - 15.0,
                "{}: {:.1} dB after note {stop}, {:.1} left alone",
                k.name,
                db(stopped),
                db(open)
            );
        }
    }
}

/// A ride hit in eighths builds up, because the second hit lands on a cymbal
/// that is still ringing; it is one cymbal and one voice, not a heap of them.
#[test]
fn a_cymbal_hit_again_goes_on_ringing() {
    let second = |hits: &[(f32, u8, f32)]| {
        let (l, r) = play(&mut kit(20, SR), SR, 1.6, hits, 256);
        let at = (1.4 * SR) as usize;
        rms(&l[at..]) + rms(&r[at..])
    };
    let often: Vec<_> = (0..8).map(|i| (i as f32 * 0.14, 51, 0.8)).collect();
    let once = second(&often[7..]);
    let built = second(&often);
    assert!(
        db(built) > db(once) + 1.0,
        "{} over {}",
        db(built),
        db(once)
    );
    assert!(db(built) < db(once) + 12.0, "it does not run away");
}

/// No step in the sound when a drum is hit while it rings, or when a voice has
/// to be taken from something else: what changes between two samples of a fast
/// roll is no more than in one hit.
#[test]
fn a_roll_has_no_clicks_in_it() {
    for (note, gap) in [(KICK, 0.061), (41, 0.047), (CRASH, 0.083), (51, 0.031)] {
        let step = |x: &[f32]| {
            x.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0, f32::max)
        };
        let alone = step(&one(20, note, 1.0, 0.5));
        let hits: Vec<_> = (0..24).map(|i| (i as f32 * gap, note, 0.4)).collect();
        let (l, r) = play(&mut kit(20, SR), SR, 1.6, &hits, 256);
        let roll: Vec<f32> = l.iter().zip(&r).map(|(l, r)| l + r).collect();
        assert!(
            step(&roll) < 1.2 * alone,
            "note {note}: {} against {alone}",
            step(&roll)
        );
    }
}

/// Every drum of every struck kit dies away, and in the end to nothing at all.
#[test]
fn every_tail_ends() {
    for k in struck_kits() {
        for info in &INFO {
            let note = (35..=82)
                .find(|n| Piece::from_gm(*n).map(Slot::of) == Some(info.slot))
                .expect("a note for every slot");
            let x = one(k.id, note, 1.0, 14.0);
            assert!(x.iter().all(|v| v.is_finite()));
            let at = |t: f32| (t * SR) as usize;
            let (start, late) = (rms(&x[..at(0.3)]), rms(&x[at(9.0)..at(10.0)]));
            assert!(
                db(late) < db(start) - 50.0,
                "{} {}: {:.0} dB after nine seconds",
                k.name,
                info.name,
                db(late) - db(start)
            );
            assert!(
                x[at(13.5)..].iter().all(|v| *v == 0.0),
                "{} {} is not silent yet",
                k.name,
                info.name
            );
        }
    }
}

/// One and the same beat is about as loud on every struck kit, and about as
/// loud as on the kits that were there before.
#[test]
fn the_kits_are_as_loud_as_each_other() {
    let beat = [
        (0.0, KICK, 0.9),
        (0.0, CLOSED, 0.7),
        (0.25, CLOSED, 0.5),
        (0.5, SNARE, 0.9),
        (0.5, CLOSED, 0.7),
        (0.75, CLOSED, 0.5),
        (1.0, KICK, 0.9),
        (1.0, OPEN, 0.6),
        (1.5, SNARE, 0.9),
        (1.5, CLOSED, 0.7),
    ];
    let loud = |id: u32| {
        let (l, r) = play(&mut kit(id, SR), SR, 2.0, &beat, 256);
        db((rms(&l).powi(2) + rms(&r).powi(2)).sqrt())
    };
    let was = loud(16);
    for k in struck_kits().filter(|k| k.name != "Brushes") {
        let by = loud(k.id) - was;
        assert!(by.abs() < 4.0, "{} is {by:.1} dB from the old one", k.name);
    }
}

// --- what a host needs -------------------------------------------------------

fn busy() -> Vec<(f32, u8, f32)> {
    let mut hits = Vec::new();
    for i in 0..16 {
        let t = i as f32 * 0.11;
        hits.push((t, [CLOSED, 51, OPEN, PEDAL][i % 4], 0.5 + 0.03 * i as f32));
        if i % 2 == 0 {
            hits.push((t + 0.013, [KICK, SNARE, 41, 47][i / 2 % 4], 0.9));
        }
        if i % 5 == 0 {
            hits.push((t, [CRASH, 52, 55, 63][i / 5], 0.8));
        }
    }
    hits
}

#[test]
fn a_render_does_not_depend_on_the_block() {
    for k in struck_kits() {
        let at = |block: usize| play(&mut kit(k.id, SR), SR, 2.5, &busy(), block);
        let want = at(512);
        for block in [1, 16, 37, 480] {
            assert!(at(block) == want, "{} in blocks of {block}", k.name);
        }
    }
}

/// After everything has died away it is as it was when it was made.
#[test]
fn two_renders_are_the_same_render() {
    let mut d = kit(21, SR);
    let first = play(&mut d, SR, 2.0, &busy(), 256);
    d.all_notes_off();
    play(&mut d, SR, 4.0, &[], 256);
    assert!(play(&mut d, SR, 2.0, &busy(), 256) == first);
}

/// But two hits of one drum are not the same hit.
#[test]
fn no_two_hits_are_alike() {
    for note in [KICK, SNARE, CLOSED, 51, 47] {
        let (l, _) = play(
            &mut kit(20, SR),
            SR,
            8.0,
            &[(0.0, note, 0.8), (4.0, note, 0.8)],
            256,
        );
        let (a, b) = (&l[..4_800], &l[192_000..196_800]);
        let off: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
        assert!(db(rms(&off)) > db(rms(a)) - 40.0, "note {note}");
    }
}

/// The same drum at any sample rate: as loud in every octave there is room for.
#[test]
fn it_is_the_same_drum_at_any_rate() {
    for note in [KICK, SNARE, 41, CLOSED, OPEN, 51, CRASH] {
        let at = |sr: f32, hz: f32| {
            // Several, because a narrow band of noise is never twice the same.
            let hits: Vec<_> = (0..8).map(|i| (i as f32 * 0.6, note, 1.0)).collect();
            let (l, _) = play(&mut kit(20, sr), sr, 4.8, &hits, 256);
            power_at(&l, hz, sr)
        };
        let octaves = [80.0, 400.0, 1_600.0, 6_000.0, 12_000.0];
        let want = octaves.map(|hz| at(48_000.0, hz));
        let most = want.into_iter().fold(f32::MIN, f32::max);
        for sr in [44_100.0, 96_000.0] {
            for (hz, want) in octaves.into_iter().zip(want) {
                // The top of a kick is whatever the filters near the end of the
                // band let past.
                if want < most - 45.0 {
                    continue;
                }
                let off = at(sr, hz) - want;
                assert!(
                    off.abs() < 4.0,
                    "note {note} at {sr}: {hz} Hz is off by {off:.1} dB"
                );
            }
        }
    }
}

/// Modes over the top of the band are left out, not folded back: at 96 kHz
/// there is nothing above 22 kHz to fold, and at 44.1 nothing has come down
/// that is not there at 96.
#[test]
fn nothing_folds_back() {
    // Tuned up two octaves, every mode of a cymbal that can be too high is.
    for (slot, note) in [
        (Slot::Crash, CRASH),
        (Slot::Ride, 51),
        (Slot::OpenHat, OPEN),
    ] {
        let at = |sr: f32, hz: f32| {
            let mut d = kit(20, sr);
            d.set_param(param::of(slot, param::SLOT_TUNE), 24.0);
            let (l, _) = play(&mut d, sr, 0.5, &[(0.0, note, 1.0)], 256);
            power_at(&l, hz, sr)
        };
        // Under the lowest mode there should be as little at any rate.
        for hz in [120.0, 250.0, 500.0] {
            let (clean, want) = (at(44_100.0, hz), at(96_000.0, hz));
            assert!(
                clean < want.max(-80.0) + 3.0,
                "note {note}: {clean:.1} dB at {hz} Hz, {want:.1} at 96 kHz"
            );
        }
    }
}

/// Knobs anywhere, drums hit on top of each other, more of them than there are
/// voices: numbers come out, and not enormous ones.
#[test]
fn no_setting_breaks_it() {
    let mut dice = 0x2545_f491u32;
    let mut roll = move || {
        dice ^= dice << 13;
        dice ^= dice >> 17;
        dice ^= dice << 5;
        dice as f32 / u32::MAX as f32
    };
    for (turn, k) in struck_kits().cycle().take(60).enumerate() {
        let sr = [44_100.0, 48_000.0, 96_000.0][turn % 3];
        let mut d = kit(k.id, sr);
        for info in d.params() {
            let named = ["model", "level", "kit", "volume", "mute", "solo"];
            if roll() < 0.35 && !named.iter().any(|n| info.name.ends_with(n)) {
                d.set_param(info.id, info.at((roll() * 1.6 - 0.3).clamp(0.0, 1.0)));
            }
        }
        let hits: Vec<_> = (0..90)
            .map(|_| (roll(), 35 + (roll() * 47.9) as u8, roll()))
            .collect();
        let (l, r) = play(&mut d, sr, 1.5, &hits, 256);
        let most = l.iter().chain(&r).fold(0.0f32, |m, x| {
            assert!(x.is_finite(), "{} at {sr}, turn {turn}", k.name);
            m.max(x.abs())
        });
        assert!((0.05..12.0).contains(&most), "{}: {most}", k.name);
    }
}

/// A struck model in a kit of machines, and a machine in a struck kit.
#[test]
fn the_two_kinds_may_be_mixed() {
    for (id, model) in [(0, 11), (20, 1)] {
        let mut d = kit(id, SR);
        let was = play(&mut d, SR, 0.3, &[(0.0, KICK, 1.0)], 256);
        let mut d = kit(id, SR);
        d.set_param(param::of(Slot::Kick, param::MODEL), model as f32);
        let x = play(&mut d, SR, 0.3, &[(0.0, KICK, 1.0)], 256);
        assert!(rms(&x.0) > 0.01 && x != was, "kit {id}");
    }
    assert!(INFO
        .iter()
        .all(|i| acoustic::machines(i.slot) < i.models.len() as u8));
}

/// The wires under the snare are shaken by everything else on the floor.
#[test]
fn the_snare_buzzes_when_the_kick_is_hit() {
    let wires = |by: f32| {
        let mut d = kit(20, SR);
        d.set_param(param::BUZZ, by);
        let (l, _) = play(&mut d, SR, 0.4, &[(0.0, KICK, 1.0)], 256);
        power_at(&l[2_400..], 4_000.0, SR)
    };
    assert!(wires(60.0) > wires(-100.0) + 3.0);
}

/// Numbers too small to be written the usual way take a processor a hundred
/// times as long, and everything that dies away gets to them in the end. The
/// processor keeps a note of having met one.
#[cfg(target_arch = "x86_64")]
#[test]
fn nothing_fades_into_denormals() {
    fn met(clear: bool) -> bool {
        let mut flags = 0u32;
        // Safety: reads and writes this thread's floating-point flags, and
        // leaves the rounding and the masks as they were.
        unsafe {
            std::arch::asm!("stmxcsr [{}]", in(reg) &mut flags);
            let seen = flags & 0b10 != 0;
            if clear {
                flags &= !0b11_1111;
                std::arch::asm!("ldmxcsr [{}]", in(reg) &flags);
            }
            seen
        }
    }
    let mut slow = Vec::new();
    for k in struck_kits() {
        for info in &INFO {
            let note = (35..=82)
                .find(|n| Piece::from_gm(*n).map(Slot::of) == Some(info.slot))
                .expect("a note for every slot");
            let mut d = kit(k.id, SR);
            let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
            let hit = NoteEvent::On {
                frame: 0,
                pitch: note,
                velocity: 0.9,
                channel: 0,
            };
            d.process(&mut l, &mut r, &[hit]);
            met(true);
            let mut blocks = 0;
            for _ in 0..1_500 {
                d.process(&mut l, &mut r, &[]);
                blocks += met(true) as u32;
            }
            // Once or twice on the way past is nothing.
            if blocks > 8 {
                slow.push(format!("{} {}: {blocks} blocks", k.name, info.name));
            }
        }
    }
    assert!(slow.is_empty(), "{slow:#?}");
}
