use std::path::PathBuf;

use super::layers::{Layer, Round};
use super::testing::{two, Bank, Sample as Written, Zone};
use super::{Side, Sound, SoundFont};
use crate::Loop;

const KEYS: u16 = 43;
const VELOCITIES: u16 = 44;
const ROOT: u16 = 58;
const ROUND: u16 = 54;
const PAN: u16 = 17;

fn put(bank: &Bank) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bank.sf2");
    bank.write(&path).unwrap();
    (dir, path)
}

fn open(bank: &Bank) -> (tempfile::TempDir, SoundFont) {
    let (dir, path) = put(bank);
    let font = SoundFont::open(&path).unwrap();
    (dir, font)
}

/// A piano in stereo that goes round, and a kit of two drums.
fn bank() -> Bank {
    let side = |name, kind, other| Written {
        turn: (100, 900),
        kind,
        other,
        ..Written::sine(name, 1_000, 100.0)
    };
    Bank {
        name: "A Test",
        samples: vec![
            side("Piano A4(L)", 4, 1),
            side("Piano A4(R)", 2, 0),
            Written::sine("Kick", 500, 50.0),
            Written {
                cents: -20,
                ..Written::sine("BELL", 400, 40.0)
            },
        ],
        instruments: vec![
            (
                "Piano",
                vec![
                    Zone::all(&[(ROUND, 1), (38, 1_200), (52, 3)]),
                    Zone::of(0, &[(ROOT, 69), (PAN, -500)]),
                    Zone::of(1, &[(ROOT, 69), (PAN, 500), (38, 0)]),
                ],
            ),
            (
                "Kit",
                vec![
                    Zone::of(2, &[(KEYS, two(36, 36)), (57, 3)]),
                    Zone::of(3, &[(KEYS, two(40, 50)), (VELOCITIES, two(64, 127))]),
                ],
            ),
        ],
        presets: vec![
            (
                128,
                0,
                "Drums",
                vec![Zone::of(1, &[(KEYS, two(0, 44)), (48, 100)])],
            ),
            (
                0,
                5,
                "Piano",
                vec![Zone::all(&[(38, 1_200)]), Zone::of(0, &[(51, 12)])],
            ),
            (0, 5, "The same number", vec![Zone::of(1, &[])]),
            (0, 7, "Nothing", vec![]),
        ],
        is_24: false,
        packed: None,
    }
}

fn only(layers: &[Layer], sample: usize) -> &Layer {
    layers.iter().find(|l| l.sample == sample).unwrap()
}

#[test]
fn its_presets_are_listed_in_order_and_those_that_play_nothing_are_not() {
    let (_dir, font) = open(&bank());
    assert_eq!(font.name, "A Test");
    let names: Vec<_> = font
        .presets
        .iter()
        .map(|p| (p.number(), p.name.as_str()))
        .collect();
    assert_eq!(names, [(5, "Piano"), (128 * 128, "Drums")]);
    assert_eq!(font.numbered(5), Some(0));
    assert_eq!(font.numbered(6), None);
}

#[test]
fn a_layer_is_what_its_zone_says_over_the_first_with_the_presets_added() {
    let (_dir, font) = open(&bank());
    let piano = font.layers(0);
    assert_eq!(piano.len(), 2);
    let (left, right) = (only(&piano, 0), only(&piano, 1));
    assert_eq!((left.pan, right.pan), (-1.0, 1.0));
    assert_eq!((left.root, left.cents), (69, 1_203.0));
    // Two seconds and two times that; and one, twice.
    assert_eq!((left.amp.release, right.amp.release), (4.0, 2.0));
    assert_eq!((left.round, left.turn), (Round::Always, (100, 900)));
    let kit = font.layers(1);
    assert_eq!(kit.len(), 2);
    assert_eq!((only(&kit, 2).keys, only(&kit, 2).class), ([36, 36], 3));
    let bell = only(&kit, 3);
    assert_eq!((bell.keys, bell.velocities), ([40, 44], [64, 127]));
    assert_eq!(
        (bell.softer, bell.cents, bell.round),
        (10.0, -20.0, Round::Never)
    );
}

#[test]
fn a_sample_has_the_note_and_the_loop_its_instruments_give_it() {
    let (_dir, font) = open(&bank());
    let s = &font.samples;
    assert_eq!(
        (s[0].root, s[0].cents, s[0].looped),
        (69, 3.0, Some((100, 900)))
    );
    // Not of itself: nothing plays it going round.
    assert_eq!((s[2].root, s[2].cents, s[2].looped), (60, 0.0, None));
    assert_eq!((s[3].root, s[3].cents), (60, -20.0));
}

#[test]
fn two_sides_are_one_recording_whether_they_are_joined_or_only_named_so() {
    let mut bank = bank();
    let names = |font: &SoundFont| -> Vec<String> {
        font.sounds().iter().map(|s| font.called(*s)).collect()
    };
    let (_dir, font) = open(&bank);
    assert_eq!(
        font.sounds(),
        [Sound::Pair(0, 1), Sound::One(2), Sound::One(3)]
    );
    assert_eq!(names(&font), ["Piano A4", "Kick", "BELL"]);
    // The right one first, and nothing but the names to go by.
    bank.samples.swap(0, 1);
    for s in &mut bank.samples[..2] {
        (s.kind, s.other) = (1, 0);
    }
    bank.instruments[0].1[1].of = Some(1);
    bank.instruments[0].1[2].of = Some(0);
    let (_dir, font) = open(&bank);
    assert_eq!(font.sounds()[0], Sound::Pair(1, 0));
    // Of other lengths they are two.
    bank.samples[1].samples.pop();
    let (_dir, font) = open(&bank);
    assert_eq!(font.sounds().len(), 4);
    assert_eq!(names(&font)[0], "Piano A4(R)");
}

#[test]
fn a_side_is_told_from_a_word_that_ends_in_its_letter() {
    let split = super::sounds::split;
    for (name, bare, side) in [
        ("Piano C4 L", "Piano C4", Some(Side::Left)),
        ("Piano C4(R)", "Piano C4", Some(Side::Right)),
        ("Strings_left", "Strings", Some(Side::Left)),
        ("HARP F#3R", "HARP F#3", Some(Side::Right)),
        ("BELL", "BELL", None),
        ("Snare Bright", "Snare Bright", None),
        ("L", "L", None),
        ("Čello – L", "Čello –", Some(Side::Left)),
        ("", "", None),
    ] {
        assert_eq!(split(name), (bare, side), "{name}");
    }
}

#[test]
fn a_recording_is_written_to_the_bit_with_its_note_and_its_loop() {
    for is_24 in [false, true] {
        let mut bank = bank();
        bank.is_24 = is_24;
        // Not a sample of the one to be mistaken for the other's.
        bank.samples[1]
            .samples
            .iter_mut()
            .for_each(|x| *x = -*x / 2 + 77);
        let (dir, font) = open(&bank);
        let path = dir.path().join("a.wav");
        std::fs::write(&path, font.wav(Sound::Pair(0, 1)).unwrap()).unwrap();
        let (read, rate) = crate::read_channels(&path).unwrap();
        assert_eq!((read.len(), rate), (2, 44_100));
        for (channel, sample) in read.iter().zip(&bank.samples) {
            let of = |x: &i32| match is_24 {
                true => *x as f32 / 8_388_608.0,
                false => (*x >> 8) as f32 / 32_768.0,
            };
            let want: Vec<f32> = sample.samples.iter().map(of).collect();
            assert_eq!(*channel, want);
        }
        let marks = crate::marks(&path).unwrap();
        let (key, cents) = marks.root.unwrap();
        assert_eq!((key, cents.round()), (69, 3.0));
        let round = Loop {
            from: 100,
            to: 900,
            both: false,
        };
        assert_eq!(marks.loops, [round]);
        std::fs::write(&path, font.wav(Sound::One(3)).unwrap()).unwrap();
        assert_eq!(crate::marks(&path).unwrap().root.map(|r| r.0), Some(60));
        assert_eq!(crate::read_channels(&path).unwrap().0[0].len(), 400);
    }
}

#[test]
fn a_bank_whose_odd_list_is_not_made_even_is_read() {
    let mut bytes = bank().bytes();
    let at = bytes.windows(4).position(|w| w == b"INAM").unwrap();
    // Six letters are now said to be five, and one of them is gone.
    bytes[at + 4] = 5;
    bytes.remove(at + 13);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.sf2");
    std::fs::write(&path, &bytes).unwrap();
    // The list it is in is one longer than it says, and ends where it did.
    let list = bytes.windows(4).position(|w| w == b"INFO").unwrap() - 4;
    bytes[list] -= 1;
    std::fs::write(&path, bytes).unwrap();
    let font = SoundFont::open(&path).unwrap();
    assert_eq!((font.name.as_str(), font.presets.len()), ("A Tes", 2));
}

#[test]
fn one_cut_short_or_scrambled_is_an_error_or_what_can_be_read() {
    let whole = bank().bytes();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.sf2");
    let look = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        let Ok(font) = SoundFont::open(&path) else {
            return;
        };
        for n in 0..font.presets.len() {
            for l in font.layers(n) {
                let long = font.samples[l.sample].frames;
                assert!(l.start < l.end && l.end <= long && l.turn.1 <= l.end);
                assert!(l.keys[0] <= l.keys[1] && l.keys[1] < 128);
                let times = [l.amp.attack, l.amp.release, l.second.decay, l.vibrato.hertz];
                assert!(times.iter().all(|t| t.is_finite() && *t < 1e6));
            }
        }
        for sound in font.sounds() {
            assert!(font
                .wav(*sound)
                .is_ok_and(|w| w.len() <= bytes.len() * 2 + 200));
        }
    };
    for n in (0..whole.len()).step_by(37) {
        look(&whole[..n]);
    }
    // The lists are at the end, and are what there is to be wrong.
    let lists = whole.windows(4).position(|w| w == b"pdta").unwrap();
    let mut seed = 3u32;
    for _ in 0..800 {
        let mut bytes = whole.clone();
        for _ in 0..4 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = lists + (seed >> 8) as usize % (bytes.len() - lists);
            bytes[at] = (seed >> 24) as u8;
        }
        look(&bytes);
    }
    for bytes in [&b""[..], b"RIFF", b"RIFF\0\0\0\0WAVEfmt ", &[0; 400]] {
        std::fs::write(&path, bytes).unwrap();
        assert!(SoundFont::open(&path).is_err());
    }
}

#[test]
fn one_made_to_be_endless_is_soon_done_with() {
    // Every preset's zones play an instrument that has as many as there can be.
    let zones: Vec<Zone> = (0..9_000)
        .map(|n| Zone::of(n % 2, &[(PAN, 1); 5]))
        .collect();
    let bank = Bank {
        name: "Too much",
        samples: vec![Written::sine("a", 100, 10.0), Written::sine("b", 100, 10.0)],
        instruments: vec![("a", zones.clone()), ("b", zones.clone())],
        presets: (0..60)
            .map(|n| (0, n, "a", zones[..900].to_vec()))
            .collect(),
        is_24: false,
        packed: None,
    };
    let began = std::time::Instant::now();
    let (_dir, font) = open(&bank);
    assert!(font.layers(0).len() < 20_000);
    assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
}

/// The same with every sample packed, and what that is unpacked.
fn packed() -> (Bank, Vec<f32>) {
    let ogg = include_bytes!("../../tests/sounds/loop.ogg");
    let mut reader = crate::WavReader::new(std::io::Cursor::new(&ogg[..])).unwrap();
    let frames = reader.info().frames as usize;
    let samples = reader.read(0, frames).unwrap().swap_remove(0);
    let packed = Some(ogg.to_vec());
    (Bank { packed, ..bank() }, samples)
}

/// Samples that are whole ones of 16 bits are within half a one.
fn are_alike(a: &[f32], b: &[f32]) {
    assert_eq!(a.len(), b.len());
    let most = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    let most = most.fold(0.0, f32::max);
    assert!(most <= 0.51 / 32_768.0, "{}", most * 32_768.0);
}

#[test]
fn packed_samples_are_listed_with_their_length_and_unpacked_when_asked_for() {
    let (bank, samples) = packed();
    let (dir, font) = open(&bank);
    assert!(font.is_packed() && !open(&self::bank()).1.is_packed());
    let first = &font.samples[0];
    assert_eq!((first.frames, first.bits), (samples.len() as u64, 16));
    // Their loops are counted from where they begin.
    assert_eq!(first.looped, Some((100, 900)));
    assert_eq!(font.sounds()[0], Sound::Pair(0, 1));
    let path = dir.path().join("a.wav");
    std::fs::write(&path, font.wav(Sound::Pair(0, 1)).unwrap()).unwrap();
    let (read, _) = crate::read_channels(&path).unwrap();
    assert_eq!(read.len(), 2);
    are_alike(&read[0], &samples);
    assert_eq!(crate::marks(&path).unwrap().loops[0].to, 900);
}

#[test]
fn a_packed_bank_can_be_had_as_one_that_is_not() {
    let (bank, _) = packed();
    let (dir, font) = open(&bank);
    let path = dir.path().join("plain.sf2");
    std::fs::write(&path, font.unpacked().unwrap()).unwrap();
    let plain = SoundFont::open(&path).unwrap();
    assert!(!plain.is_packed());
    assert_eq!(plain.presets, font.presets);
    assert_eq!(plain.sounds(), font.sounds());
    for n in 0..font.presets.len() {
        assert_eq!(plain.layers(n), font.layers(n));
    }
    for sound in font.sounds() {
        assert_eq!(plain.wav(*sound).unwrap(), font.wav(*sound).unwrap());
    }
}

#[test]
fn packed_samples_that_are_damaged_are_an_error_or_what_can_be_read() {
    let (bank, samples) = packed();
    let whole = bank.bytes();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.sf3");
    let audio = whole.windows(4).position(|w| w == b"smpl").unwrap() + 8;
    let long = bank.packed.unwrap().len();
    let look = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        let Ok(font) = SoundFont::open(&path) else {
            return;
        };
        for sound in font.sounds() {
            let _ = font.wav(*sound);
        }
        let _ = font.unpacked();
    };
    let mut seed = 5u32;
    for _ in 0..150 {
        let mut bytes = whole.clone();
        for _ in 0..6 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = audio + (seed >> 8) as usize % (4 * long);
            bytes[at] = (seed >> 24) as u8;
        }
        look(&bytes);
    }
    // One that says it is a year long is not made room for.
    let mut bytes = whole.clone();
    let page = audio + long - 14;
    let page = (audio..page)
        .rev()
        .find(|n| bytes[*n..].starts_with(b"OggS"));
    let count = page.unwrap() + 6;
    assert_eq!(
        bytes[count..count + 8],
        (samples.len() as u64).to_le_bytes()
    );
    bytes[count..count + 8].copy_from_slice(&(1u64 << 40).to_le_bytes());
    look(&bytes);
    let font = SoundFont::open(&path).unwrap();
    assert!(font.samples[0].frames < 1 << 26);
}
