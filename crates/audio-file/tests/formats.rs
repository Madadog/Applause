//! Every kind of file that is read, by the sound in it: one loop, packed by
//! other people's encoders, that begins on its loudest sample. The files are in
//! `sounds/`, made from a tone of a hundred samples and its third harmonic.

use std::io::Cursor;
use std::path::PathBuf;

use applause_audio_file::{read_channels, Codec, Kind, WavInfo, WavReader};

fn sound(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/sounds")
        .join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    std::fs::read(sound(name)).expect("a file of this test's own")
}

/// What was packed.
fn tone(n: usize) -> f32 {
    let turn = std::f32::consts::TAU * n as f32 / 100.0;
    0.5 * turn.cos() + 0.1 * (3.0 * turn).sin()
}

/// How far from it a stretch of what came out is, on average.
fn off(got: &[f32], from: usize) -> f32 {
    let far = got.iter().enumerate().map(|(n, x)| x - tone(from + n));
    (far.map(|d| d * d).sum::<f32>() / got.len() as f32).sqrt()
}

fn read(bytes: Vec<u8>) -> (WavInfo, Vec<Vec<f32>>) {
    let mut file = WavReader::new(Cursor::new(bytes)).expect("it is read");
    let info = file.info();
    (info, file.read(0, usize::MAX).unwrap())
}

/// How many samples late it is: where it is nearest to what was packed.
fn late(got: &[f32]) -> i32 {
    let far = |by: &i32| off(got, (1_000 + by) as usize);
    let nearest = (-49..=50).min_by(|a, b| far(a).total_cmp(&far(b)));
    nearest.map_or(0, |by| -by)
}

/// The files that say where the sound begins and ends, and how close what comes
/// out has to be.
const LOOPS: [(&str, Kind, Codec, f32); 11] = [
    ("loop.mp3", Kind::Mp3, Codec::Mp3, 0.05),
    ("loop.ogg", Kind::Ogg, Codec::Vorbis, 0.05),
    ("loop.opus", Kind::Opus, Codec::Opus, 0.05),
    ("loop.m4a", Kind::M4a, Codec::Aac, 0.05),
    ("alac.m4a", Kind::M4a, Codec::Alac, 1e-4),
    ("alac.caf", Kind::Caf, Codec::Alac, 1e-4),
    ("loop.flac", Kind::Flac, Codec::Flac, 1e-4),
    ("ms.wav", Kind::Wav, Codec::Adpcm, 0.01),
    ("ima.wav", Kind::Wav, Codec::Adpcm, 0.01),
    ("ima4.caf", Kind::Caf, Codec::Adpcm, 0.01),
    ("itunes", Kind::M4a, Codec::Aac, 0.05),
];

fn a_loop(name: &str) -> Vec<u8> {
    match name {
        "itunes" => by_itunes(bytes("loop.m4a")),
        name => bytes(name),
    }
}

/// Where it is first like what was packed: that one's encoder starts from
/// silence, and takes a while to climb out of it.
fn first(name: &str) -> usize {
    if name == "ima4.caf" {
        100
    } else {
        0
    }
}

/// How long it is there.
fn long(name: &str) -> usize {
    match name {
        // Opus has one rate, so the loop was made at that.
        "loop.opus" => 9_600,
        // Whole packets, and nowhere to say that the last is not full.
        "ima4.caf" => 8_832,
        _ => 8_800,
    }
}

#[test]
fn a_loop_is_still_a_loop_when_it_has_been_packed() {
    for (name, kind, codec, near) in LOOPS {
        let (info, got) = read(a_loop(name));
        assert_eq!((info.kind, info.codec), (kind, codec), "{name}");
        assert_eq!(info.channels, 1, "{name}");
        assert_eq!(info.frames as usize, long(name), "{name} says so");
        assert_eq!(got[0].len(), long(name), "{name}");
        let (from, to) = (first(name), 8_800.min(long(name)));
        for (from, to) in [(from, from + 100), (to - 100, to), (from, to)] {
            let part = &got[0][from..to];
            let off = off(part, from);
            assert!(off < near, "{name}, from {from}: {off}");
        }
        assert_eq!(late(&got[0][1_000..5_000]), 0, "{name}");
    }
}

/// The same with its edit list taken out and what iTunes writes put in, which
/// ends sooner than the last packet does.
fn by_itunes(mut b: Vec<u8>) -> Vec<u8> {
    let place = |b: &[u8], name: &[u8]| b.windows(4).position(|w| w == name).unwrap();
    let edit = place(&b, b"edts");
    b[edit..edit + 4].copy_from_slice(b"free");
    let put = |name: &[u8; 4], inside: &[u8]| {
        let mut all = (inside.len() as u32 + 8).to_be_bytes().to_vec();
        all.extend(name);
        all.extend(inside);
        all
    };
    let mut said = vec![0, 0, 0, 1, 0, 0, 0, 0];
    said.extend(b" 00000000 00000400 00000220 0000000000002260 00000000");
    let remark = [
        put(b"mean", b"\0\0\0\0com.apple.iTunes"),
        put(b"name", b"\0\0\0\0iTunSMPB"),
        put(b"data", &said),
    ];
    let list = put(b"ilst", &put(b"----", &remark.concat()));
    let remark = put(b"udta", &put(b"meta", &[vec![0; 4], list].concat()));
    let moov = place(&b, b"moov") - 4;
    let size = u32::from_be_bytes(b[moov..moov + 4].try_into().unwrap());
    assert_eq!(moov + size as usize, b.len(), "it is the last one");
    b[moov..moov + 4].copy_from_slice(&(size + remark.len() as u32).to_be_bytes());
    b.extend(remark);
    b
}

#[test]
fn a_stretch_is_the_same_as_in_the_whole_from_any_place_in_any_order() {
    let names = LOOPS.map(|l| l.0).into_iter();
    for name in names.chain(["bare.mp3", "uneven.mp3", "parts.m4a"]) {
        let (_, whole) = read(a_loop(name));
        let mut file = WavReader::new(Cursor::new(a_loop(name))).unwrap();
        for (from, n) in [
            (5_000, 10),
            (5_010, 900),
            (8_700, 99),
            (300, 4_000),
            (0, 5),
            (7_000, 1),
        ] {
            let got = file.read(from as u64, n).unwrap();
            // What these say depends a little on all they said before.
            let near = match name {
                "loop.opus" | "ima4.caf" => 1e-2,
                _ => 1e-6,
            };
            let same = got[0].iter().zip(&whole[0][from..]);
            assert_eq!(got[0].len(), n, "{name}");
            for (a, b) in same {
                assert!((a - b).abs() < near, "{name} from {from}: {a} and {b}");
            }
            let (low, high) = file.extremes(from as u64, n).unwrap();
            let most = got[0].iter().fold(f32::MIN, |a, b| a.max(*b));
            assert!((high - most).abs() < near && low <= high, "{name}");
        }
        assert!(file.read(1_000_000, 10).unwrap()[0].is_empty());
    }
}

#[test]
fn an_mp3_that_says_nothing_of_itself_is_measured() {
    for (name, kbits) in [("bare.mp3", 64), ("uneven.mp3", 0)] {
        let (info, got) = read(bytes(name));
        assert_eq!(info.frames % 1_152, 0, "whole packets");
        assert_eq!(info.frames as usize, got[0].len());
        assert!(info.frames >= 8_800 + 1_105);
        if kbits > 0 {
            assert_eq!(info.kbits, kbits);
        }
        // Nothing says that the first 1105 samples are not the sound.
        assert!(off(&got[0][1_105..1_105 + 8_800], 0) < 0.03, "{name}");
    }
    // Tags before it and after it are not packets.
    let mut b = b"ID3\x04\0\0\0\0\x02\0".to_vec();
    b.resize(10 + 256, 0xff);
    b.extend(bytes("bare.mp3"));
    b.extend(b"TAG");
    b.resize(b.len() + 125, b' ');
    assert_eq!(read(b), read(bytes("bare.mp3")));
}

#[test]
fn an_mp3_in_a_wav_is_read_too() {
    let mp3 = bytes("bare.mp3");
    let mut b = b"RIFF\0\0\0\0WAVEfmt \x1e\0\0\0\x55\0\x01\0\x44\xac\0\0".to_vec();
    b.resize(20 + 30, 0);
    b.extend(b"data");
    b.extend((mp3.len() as u32).to_le_bytes());
    b.extend(mp3);
    b.extend(b"LIST\x04\0\0\0abcd");
    let (info, got) = read(b);
    assert_eq!((info.kind, info.codec), (Kind::Wav, Codec::Mp3));
    assert_eq!(got, read(bytes("bare.mp3")).1);
}

#[test]
fn an_m4a_in_parts_is_put_together() {
    let (info, got) = read(bytes("parts.m4a"));
    let whole = read(bytes("loop.m4a")).1;
    assert_eq!(got[0].len() as u64, info.frames);
    // It has the same packets, and nothing that says where the sound begins.
    let same = got[0][1_024..].iter().zip(&whole[0]);
    assert!(same.clone().count() > 8_000);
    same.for_each(|(a, b)| assert!((a - b).abs() < 1e-6));
}

/// Samples as they lie in a file, and what they are.
fn piece(name: &[u8; 4], inside: &[u8], big: bool) -> Vec<u8> {
    let long = inside.len() as u32;
    let long = if big {
        long.to_be_bytes()
    } else {
        long.to_le_bytes()
    };
    let mut b = [&name[..], &long, inside].concat();
    b.resize(b.len() + b.len() % 2, 0);
    b
}

fn aiff(kind: &[u8; 4], channels: u8, bits: u8, name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut about = vec![0, channels, 0, 0, 0, 0, 0, bits];
    // 44100 as ten bytes.
    about.extend([0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    about.extend(name);
    let mut b = [b"FORM\0\0\0\0", &kind[..]].concat();
    b.extend(piece(b"COMM", &about, true));
    b.extend(piece(b"NAME", b"odd", true));
    // Two bytes to be skipped before the samples.
    let data = [&[0, 0, 0, 2, 0, 0, 0, 0, 9, 9], data].concat();
    b.extend(piece(b"SSND", &data, true));
    b
}

fn caf(name: &[u8; 4], flags: u8, bits: u8, data: &[u8]) -> Vec<u8> {
    let mut b = b"caff\0\x01\0\0desc\0\0\0\0\0\0\0\x20".to_vec();
    b.extend(44_100f64.to_be_bytes());
    b.extend(name);
    b.extend([0, 0, 0, flags, 0, 0, 0, bits / 8, 0, 0, 0, 1, 0, 0, 0, 1]);
    b.extend([0, 0, 0, bits]);
    b.extend(b"free\0\0\0\0\0\0\0\x01x");
    // To the end of the file, however long that is.
    b.extend(b"data\xff\xff\xff\xff\xff\xff\xff\xff\0\0\0\0");
    b.extend(data);
    b
}

fn w64(data: &[u8]) -> Vec<u8> {
    let rest = b"\xf3\xac\xd3\x11\x8c\xd1\x00\xc0\x4f\x8e\xdb\x8a";
    let part = |name: &[u8; 4], inside: &[u8]| {
        let mut b = [&name[..], rest].concat();
        b.extend((inside.len() as u64 + 24).to_le_bytes());
        b.extend(inside);
        b.resize(b.len().next_multiple_of(8), 0);
        b
    };
    let mut b = b"riff\x2e\x91\xcf\x11\xa5\xd6\x28\xdb\x04\xc1\x00\x00\0\0\0\0\0\0\0\0".to_vec();
    b.extend([b"wave", &rest[..]].concat());
    b.extend(part(b"junk", b"abc"));
    b.extend(part(b"fmt ", &format(1, 1, 16)));
    b.extend(part(b"data", data));
    b
}

fn format(tag: u8, channels: u8, bits: u8) -> Vec<u8> {
    let mut b = vec![tag, 0, channels, 0, 0x44, 0xac, 0, 0, 0, 0, 0, 0];
    b.extend([channels * bits.div_ceil(8), 0, bits, 0]);
    b
}

fn rf64(data: &[u8]) -> Vec<u8> {
    let mut sizes = vec![0; 28];
    sizes[8..16].copy_from_slice(&(data.len() as u64).to_le_bytes());
    let mut b = b"RF64\xff\xff\xff\xffWAVE".to_vec();
    b.extend(piece(b"ds64", &sizes, false));
    b.extend(piece(b"fmt ", &format(1, 1, 16), false));
    b.extend(b"data\xff\xff\xff\xff");
    b.extend(data);
    // What comes after the samples is not some of them.
    b.extend(piece(b"cue ", &[0; 28], false));
    b
}

#[test]
fn plain_samples_are_the_same_in_every_kind_of_file() {
    // Three samples: a half, a quarter down, and all the way down.
    let big = [0x40, 0, 0xe0, 0, 0x80, 0];
    let small = [0, 0x40, 0, 0xe0, 0, 0x80];
    let float: Vec<u8> = [0.5f32, -0.25, -1.0]
        .iter()
        .flat_map(|x| x.to_be_bytes())
        .collect();
    let small_float: Vec<u8> = float
        .chunks(4)
        .flat_map(|b| b.iter().rev().copied())
        .collect();
    for (what, kind, bits, b) in [
        ("AIFF", Kind::Aiff, 16, aiff(b"AIFF", 1, 16, b"", &big)),
        (
            "AIFF of 12 bits",
            Kind::Aiff,
            12,
            aiff(b"AIFF", 1, 12, b"", &big),
        ),
        (
            "AIFC",
            Kind::Aiff,
            16,
            aiff(b"AIFC", 1, 16, b"NONE\0\0", &big),
        ),
        (
            "AIFC, small",
            Kind::Aiff,
            16,
            aiff(b"AIFC", 1, 16, b"sowt\0\0", &small),
        ),
        (
            "AIFC, float",
            Kind::Aiff,
            32,
            aiff(b"AIFC", 1, 32, b"FL32\0\0", &float),
        ),
        ("CAF", Kind::Caf, 16, caf(b"lpcm", 0, 16, &big)),
        ("CAF, small", Kind::Caf, 16, caf(b"lpcm", 2, 16, &small)),
        ("CAF, float", Kind::Caf, 32, caf(b"lpcm", 1, 32, &float)),
        (
            "CAF, small float",
            Kind::Caf,
            32,
            caf(b"lpcm", 3, 32, &small_float),
        ),
        ("W64", Kind::Wav, 16, w64(&small)),
        ("RF64", Kind::Wav, 16, rf64(&small)),
    ] {
        let (info, got) = read(b);
        assert_eq!((info.kind, info.bits), (kind, bits), "{what}");
        assert_eq!((info.sample_rate, info.channels), (44_100, 1), "{what}");
        assert_eq!(got, [[0.5, -0.25, -1.0]], "{what}");
    }
    // The two sides of a stereo one are kept apart.
    let two = read(aiff(
        b"AIFF",
        2,
        16,
        b"",
        &[0x40, 0, 0xe0, 0, 0x20, 0, 0x80, 0],
    ))
    .1;
    assert_eq!(two, [[0.5, 0.25], [-0.25, -1.0]]);
}

#[test]
fn a_file_is_opened_as_what_it_is_and_not_as_what_it_is_called() {
    let dir = tempfile::tempdir().unwrap();
    for (name, called) in [
        ("loop.mp3", "a.wav"),
        ("ms.wav", "a.mp3"),
        ("loop.opus", "a.ogg"),
    ] {
        let path = dir.path().join(called);
        std::fs::copy(sound(name), &path).unwrap();
        let kind = WavReader::open(&path).unwrap().info().kind;
        assert_eq!(Some(kind), Kind::of(std::path::Path::new(name)));
        assert_eq!(read_channels(&path).unwrap().0[0].len(), long(name));
    }
}

#[test]
fn it_says_what_it_is_in_a_few_words() {
    for (name, about) in [
        ("loop.mp3", "MP3, 64 kbit/s, 44.1 kHz, mono"),
        ("loop.flac", "FLAC, 16-bit, 44.1 kHz, mono"),
        ("alac.m4a", "M4A, ALAC, 16-bit, 44.1 kHz, mono"),
        ("ms.wav", "WAV, ADPCM, 44.1 kHz, mono"),
    ] {
        assert_eq!(read(bytes(name)).0.about(), about);
    }
    let float = read(aiff(b"AIFC", 2, 32, b"fl32\0\0", &[0; 16])).0;
    assert_eq!(float.about(), "AIFF, 32-bit float, 44.1 kHz, stereo");
}

#[test]
fn what_is_cut_short_is_read_as_far_as_it_goes() {
    for (name, _, _, near) in LOOPS {
        if name == "itunes" {
            continue;
        }
        let whole = bytes(name);
        let mut most = 0;
        for part in 1..=16 {
            let cut = whole[..whole.len() * part / 16].to_vec();
            let Ok(mut file) = WavReader::new(Cursor::new(cut)) else {
                continue;
            };
            let got = file.read(0, usize::MAX).unwrap_or_default();
            let got = got.first().map_or(&[][..], |c| c);
            assert!(got.len() <= long(name), "{name}");
            if got.len() > 2_000 && part < 16 {
                // Without its end some of it may be taken for filling.
                let sound = &got[first(name)..got.len() - 1_000];
                assert!(
                    off(sound, first(name)) < near * 1.5,
                    "{name}, {part} parts of 16"
                );
                most = most.max(got.len());
            }
        }
        // An M4A has its tables at the end, so there is nothing without that.
        let table = matches!(name, "loop.m4a" | "alac.m4a" | "alac.caf");
        assert!(table || most > 4_000, "{name}: {most}");
    }
}

#[test]
fn what_is_damaged_or_no_sound_is_refused_or_read_and_nothing_worse() {
    for nothing in [
        vec![],
        vec![0; 10_000],
        b"RIFF".to_vec(),
        b"Hello there".to_vec(),
    ] {
        assert!(WavReader::new(Cursor::new(nothing)).is_err());
    }
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let mut any = move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as usize
    };
    let noise: Vec<u8> = (0..50_000).map(|_| any() as u8).collect();
    assert!(WavReader::new(Cursor::new(noise)).is_err());
    for (name, ..) in LOOPS {
        let whole = a_loop(name);
        for _ in 0..150 {
            let mut b = whole.clone();
            let near = if any() % 2 == 0 {
                b.len()
            } else {
                b.len().min(400)
            };
            for _ in 0..any() % 5 + 1 {
                b[any() % near] = any() as u8;
            }
            if any() % 3 == 0 {
                b.truncate(any() % b.len());
            }
            let Ok(mut file) = WavReader::new(Cursor::new(b)) else {
                continue;
            };
            let channels = usize::from(file.info().channels);
            let _ = file.extremes(file.info().frames / 2, 100);
            if let Ok(got) = file.read(0, (1 << 24) / channels) {
                assert!(got[0].len() < 1 << 20, "{name} became {}", got[0].len());
            }
        }
    }
}
