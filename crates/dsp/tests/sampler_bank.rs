//! **A SoundFont's instrument in the sampler**: that the map says what the bank
//! does, and that it sounds as it does in the SoundFont player, which reads the
//! same file by itself.
//!
//! `cargo test -p applause-dsp --test sampler_bank -- --nocapture` prints how
//! far apart the two are.

use applause_dsp_shared as _;

#[allow(dead_code)]
#[path = "measure/mod.rs"]
mod measure;

use std::f64::consts::{PI, TAU};
use std::io::Cursor;
use std::sync::Arc;

use applause_audio_file::soundfont::testing::{two, Bank, Sample, Zone as Written};
use applause_audio_file::soundfont::{Sound, SoundFont};
use applause_audio_file::WavReader;
use applause_dsp::sampler::bank::{instrument, Import};
use applause_dsp::sampler::levels::Owned;
use applause_dsp::sampler::map::Looped;
use applause_dsp::sampler::params::param as p;
use applause_dsp::sampler::synth::Sampler;
use applause_dsp::soundfont::SoundFontPlayer;
use applause_plugin::{NoteEvent, Plugin, Recording};
use measure::{db, rms};

const RATE: f32 = 48_000.0;
/// How long a note is held, and how long it is listened to.
const HELD: usize = 48_000;
const HEARD: usize = 72_000;

const PAN: u16 = 17;
const KEYS: u16 = 43;
const VELOCITIES: u16 = 44;
const SOFTER: u16 = 48;
const ROUND: u16 = 54;
const CLASS: u16 = 57;
const ROOT: u16 = 58;
/// How hard a key is struck, the soft end up; and nothing.
const SOFTNESS: u16 = 0x102;

/// A sine of `turns` in all of it, that goes round from a quarter of the way.
fn round(name: &'static str, turns: f64, root: u8) -> Sample {
    const LONG: usize = 8_000;
    Sample {
        turn: (2_000, 8_000),
        root,
        ..Sample::sine(name, LONG, LONG as f64 / turns)
    }
}

fn bank() -> Bank {
    let side = |name, kind, other| Sample {
        kind,
        other,
        ..round(name, 48.0, 60)
    };
    let mut right = side("Pad R", 2, 0);
    // Not as loud, so that it is told from the other.
    right.samples.iter_mut().for_each(|x| *x /= 2);
    Bank {
        name: "Listening",
        samples: vec![
            side("Pad L", 4, 1),
            right,
            round("Low", 24.0, 48),
            round("High", 96.0, 72),
            Sample::sine("Hat", 6_000, 9.0),
        ],
        instruments: vec![
            (
                "Pad",
                vec![
                    Written::all(&[(ROUND, 1), (34, -2_400), (38, -1_200)]),
                    Written::of(0, &[(PAN, -500)]),
                    Written::of(1, &[(PAN, 500)]),
                ],
            ),
            (
                "Keys",
                vec![
                    // Dies in two seconds to 40 dB down, through a filter that
                    // closes.
                    Written::all(&[
                        (ROUND, 1),
                        (36, 1_200),
                        (37, 400),
                        (38, -1_200),
                        (8, 9_000),
                        (9, 60),
                        (11, 2_400),
                        (28, 0),
                        (29, 1_000),
                    ]),
                    Written::of(2, &[(KEYS, two(0, 59)), (SOFTER, 100), (PAN, -200)]),
                    Written::of(3, &[(KEYS, two(60, 127)), (52, 7)]),
                ],
            ),
            (
                "Hats",
                vec![
                    Written::of(4, &[(KEYS, two(42, 42)), (CLASS, 1), (ROOT, 42)]),
                    Written::of(4, &[(KEYS, two(46, 46)), (CLASS, 1), (ROOT, 46)]),
                    Written::of(4, &[(KEYS, two(49, 49)), (ROOT, 49), (16, 200)]),
                ],
            ),
        ],
        presets: vec![
            (0, 0, "Pad", vec![Written::of(0, &[])]),
            (0, 1, "Keys", vec![Written::of(1, &[(SOFTER, 50)])]),
            (128, 0, "Hats", vec![Written::of(2, &[])]),
        ],
        is_24: false,
        packed: None,
    }
}

fn write(bank: &Bank) -> (tempfile::TempDir, SoundFont) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.sf2");
    bank.write(&path).unwrap();
    let font = SoundFont::open(&path).unwrap();
    (dir, font)
}

fn recording(font: &SoundFont, sound: Sound) -> Option<Arc<dyn Recording>> {
    let mut wav = WavReader::new(Cursor::new(font.wav(sound).unwrap())).unwrap();
    let info = wav.info();
    Some(Arc::new(Owned {
        channels: wav.read(0, info.frames as usize).unwrap(),
        rate: info.sample_rate as f32,
    }))
}

/// The sampler as an instrument of a bank has it, as loud as the player.
fn sampler(font: &SoundFont, import: &Import) -> Sampler {
    let mut s = Sampler::new();
    s.prepare(RATE, 512);
    for (id, value) in &import.sets {
        s.set_param(*id, *value);
    }
    let sounds: Vec<_> = import.sounds.iter().map(|s| recording(font, *s)).collect();
    let desk = s.takes_state().unwrap();
    desk.put_sounds(&sounds);
    desk.put_state(Some(&import.map.to_bytes()));
    s
}

fn play(s: &mut dyn Plugin, key: u8, velocity: u8) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0.0; HEARD], vec![0.0; HEARD]);
    let mut at = 0;
    for (l, r) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
        let event = match at {
            0 => Some(NoteEvent::On {
                frame: 0,
                pitch: key,
                velocity: f32::from(velocity) / 127.0,
                channel: 0,
            }),
            HELD => Some(NoteEvent::Off {
                frame: 0,
                pitch: key,
                channel: 0,
            }),
            _ => None,
        };
        s.process(l, r, event.as_slice());
        at += 480;
    }
    [l, r]
}

/// How many cents a tone is off from `hertz`: how far its two halves have
/// turned against each other.
fn off(x: &[f32], hertz: f64) -> f64 {
    let half = x.len() / 2;
    let turned = |from: usize| {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, x) in x[from..from + half].iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * n as f64 / half as f64).cos();
            let (sin, cos) = (TAU * hertz * (from + n) as f64 / f64::from(RATE)).sin_cos();
            re += f64::from(*x) * window * cos;
            im -= f64::from(*x) * window * sin;
        }
        im.atan2(re)
    };
    let more = (turned(half) - turned(0) + PI).rem_euclid(TAU) - PI;
    let found = hertz + more / TAU * f64::from(RATE) / half as f64;
    1_200.0 * (found / hertz).log2()
}

/// Both of them, the player first.
fn both(font: &SoundFont, preset: usize, key: u8, velocity: u8) -> [[Vec<f32>; 2]; 2] {
    let mut player = SoundFontPlayer::open(font.path()).unwrap();
    player.set_param(0, font.presets[preset].number() as f32);
    player.prepare(RATE, 512);
    let mut sampler = sampler(font, &instrument(font, preset));
    [
        play(&mut player, key, velocity),
        play(&mut sampler, key, velocity),
    ]
}

#[test]
fn a_note_is_as_loud_and_in_tune_as_in_the_soundfont_player() {
    let (_dir, font) = write(&bank());
    for (preset, keys) in [(0, 36..=84), (1, 36..=84), (2, 42..=49)] {
        for key in keys.step_by(if preset == 2 { 1 } else { 12 }) {
            for velocity in [40, 100, 127] {
                let [player, sampler] = both(&font, preset, key, velocity);
                for side in 0..2 {
                    let (a, b) = (&player[side], &sampler[side]);
                    let name = &font.presets[preset].name;
                    let what = format!("{name}, key {key} at {velocity}, side {side}");
                    if db(rms(a)) < -90.0 {
                        assert!(db(rms(b)) < -90.0, "{what} is only in the sampler");
                        continue;
                    }
                    let over =
                        |from: usize, to: usize| db(rms(&b[from..to])) - db(rms(&a[from..to]));
                    let (all, held) = (over(0, HEARD), over(4_800, HELD));
                    println!("{what}: {all:+.2} dB in all, {held:+.2} dB held");
                    assert!(all.abs() < 0.5, "{what}: {all} dB");
                    if preset < 2 {
                        let middle = 9_600..38_400;
                        // A sample of 48 turns in 8,000 is a little over its key.
                        let hertz = 264.6 * ((f64::from(key) - 60.0) / 12.0).exp2();
                        let bent = |x: &[f32]| off(&x[middle.clone()], hertz);
                        let cents = bent(b) - bent(a);
                        assert!(cents.abs() < 0.2, "{what}: {cents} cents apart");
                    }
                }
            }
        }
    }
}

/// The recording that every sample of a packed bank is made of here.
const PACKED: &[u8] = include_bytes!("../../audio-file/tests/sounds/loop.ogg");

#[test]
fn a_packed_bank_is_played_as_it_is_unpacked() {
    let packed = Some(PACKED.to_vec());
    let (dir, font) = write(&Bank { packed, ..bank() });
    let plain = dir.path().join("plain.sf2");
    std::fs::write(&plain, font.unpacked().unwrap()).unwrap();
    let plain = SoundFont::open(&plain).unwrap();
    for preset in 0..font.presets.len() {
        let key = [60, 60, 42][preset];
        let [player, sampler] = both(&font, preset, key, 100);
        assert!(db(rms(&player[0])) > -60.0, "it is heard");
        let [same, too] = both(&plain, preset, key, 100);
        assert!(player == same && sampler == too, "preset {preset}");
    }
}

#[test]
fn two_sides_panned_apart_are_one_recording_in_stereo() {
    let (_dir, font) = write(&bank());
    let pad = instrument(&font, 0);
    assert_eq!(pad.sounds, [Sound::Pair(0, 1)]);
    assert_eq!(pad.map.zones.len(), 1);
    let zone = &pad.map.zones[0];
    assert_eq!((zone.pan, zone.looped), (0.0, Looped::Forward));
    assert_eq!((zone.loop_start, zone.loop_end), (2_000, 8_000));
    // The left is louder, and is on the left.
    let [_, heard] = both(&font, 0, 60, 100);
    let apart = db(rms(&heard[0])) - db(rms(&heard[1]));
    assert!((apart - 6.0).abs() < 0.1, "{apart}");
}

#[test]
fn a_zone_has_its_keys_its_note_its_place_and_its_gain() {
    let (_dir, font) = write(&bank());
    let keys = instrument(&font, 1);
    let [low, high] = &keys.map.zones[..] else {
        panic!("{:?}", keys.map.zones);
    };
    assert_eq!((low.low, low.high, low.root), (0, 59, 48));
    assert_eq!((high.low, high.high, high.root), (60, 127, 72));
    assert_eq!((low.tune, high.tune), (0.0, 7.0));
    // Fifteen and five of a bank's decibels, of which there are four in ten.
    assert!((low.gain + 6.0).abs() < 1e-4 && (high.gain + 2.0).abs() < 1e-4);
    assert!((low.pan + 0.4).abs() < 1e-4);
    assert!(keys.left_out.is_empty(), "{:?}", keys.left_out);
}

#[test]
fn what_stops_what_in_a_kit_does_so_in_the_sampler() {
    let (_dir, font) = write(&bank());
    let hats = instrument(&font, 2);
    let group = |key: u8| {
        let zone = hats.map.zones.iter().find(|z| z.low == key).unwrap();
        hats.map.group(zone.group)
    };
    assert!(group(42).choke > 0 && group(42).choke == group(46).choked_by);
    assert_eq!(group(49).choke, 0);
    // And of the last one's reverb there is only a word.
    assert_eq!(hats.left_out, ["its reverb and chorus"]);
}

/// Where a knob is put.
fn knob(import: &Import, id: u32) -> f32 {
    let set = import.sets.iter().find(|(set, _)| *set == id);
    set.unwrap_or_else(|| panic!("knob {id} is left alone")).1
}

#[test]
fn how_hard_a_key_is_struck_does_what_the_bank_says_of_it() {
    let mut bank = bank();
    // Down 48 dB along the usual curve, and not 96; and four octaves duller.
    bank.instruments[0].1[0].mods = vec![
        [0x502, SOFTER, 480, 0],
        [SOFTNESS, 8, (-4_800i16) as u16, 0],
        // The wheel moves the filter, which is said.
        [0x81, 8, 2_400, 0],
    ];
    let (_dir, font) = write(&bank);
    let pad = instrument(&font, 0);
    let touch = knob(&pad, p::TOUCH);
    // Half as hard is 6 dB down, and not 12.
    let half = db(1.0 - touch * (1.0 - 0.25));
    assert!((half + 6.0).abs() < 0.2, "{half}");
    let duller = knob(&pad, p::TOUCH_CUTOFF);
    assert!((duller - 4.0).abs() < 0.05, "{duller}");
    assert_eq!(pad.left_out, ["wheel to filter"]);
}

#[test]
fn a_setting_moved_by_velocity_that_has_no_knob_is_as_it_is_for_a_usual_note() {
    let mut bank = bank();
    // A soft note takes up to eight times as long to begin.
    bank.instruments[0].1[0].mods = vec![[SOFTNESS, 34, 3_600, 0]];
    let zones = &mut bank.instruments[0].1;
    for zone in &mut zones[1..] {
        zone.settings.insert(0, (VELOCITIES, two(1, 127)));
    }
    let (_dir, font) = write(&bank);
    let pad = instrument(&font, 0);
    let attack = knob(&pad, p::ATTACK);
    // A quarter of a second, and at 100 a little more than half an octave.
    let want = 0.25 * (3.0f32 * 27.0 / 127.0).exp2();
    assert!((attack - want).abs() < 0.01, "{attack} and not {want}");
}
