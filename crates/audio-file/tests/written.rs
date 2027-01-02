//! What is written is what is read again, in every form there is.

use std::path::Path;

use applause_audio_file::{About, Chapter, Cover, Format, SoundWriter, WavReader};

const RATE: u32 = 48_000;

/// A few things that are hard to foretell in their own ways, one after another:
/// a chord, noise, silence, full scale, and one side only.
fn sound(n: usize) -> (Vec<f32>, Vec<f32>) {
    let mut x = 7u32;
    let mut noise = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as f32 / u32::MAX as f32 * 2.0 - 1.0
    };
    let tone = |i: usize, hz: f32| (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin();
    (0..n)
        .map(|i| match i / 6000 % 5 {
            0 => (
                0.4 * tone(i, 220.0) + 0.2 * tone(i, 331.0),
                0.5 * tone(i, 220.0),
            ),
            1 => (noise(), noise()),
            2 => (0.0, 0.0),
            3 => match i / 50 % 2 {
                0 => (1.0, -1.0),
                _ => (-1.0, 1.0),
            },
            _ => (0.0, 0.3 * tone(i, 1000.0) + 0.01 * noise()),
        })
        .unzip()
}

fn write(path: &Path, l: &[f32], r: &[f32], format: Format) {
    let mut w = SoundWriter::create(path, 2, RATE, format).unwrap();
    // In pieces of no particular size.
    for (l, r) in l.chunks(3001).zip(r.chunks(3001)) {
        w.write(&[l, r]).unwrap();
    }
    assert_eq!(w.finish().unwrap(), l.len() as u64);
}

#[test]
fn every_form_comes_back_as_it_went_in() {
    let dir = tempfile::tempdir().unwrap();
    for n in [0, 1, 7, 4096, 4099, 61_234] {
        let (l, r) = sound(n);
        for (format, close) in [
            (Format::Wav16, 3.0 / 32768.0),
            (Format::Wav24, 3.0 / 8_388_608.0),
            (Format::WavFloat, 0.0),
            (Format::Flac16, 3.0 / 32768.0),
            (Format::Flac24, 3.0 / 8_388_608.0),
        ] {
            let path = dir.path().join(format!("a.{}", format.ending()));
            write(&path, &l, &r, format);
            let mut file = WavReader::new(std::fs::File::open(&path).unwrap()).unwrap();
            assert_eq!(file.info().frames, n as u64, "{format:?}");
            if n == 0 {
                continue;
            }
            let got = file.read(0, usize::MAX).unwrap();
            for (got, want) in got.iter().zip([&l, &r]) {
                assert_eq!(got.len(), n);
                for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
                    assert!(
                        (g - w).abs() <= close + 1e-7,
                        "{format:?} {n} at {i}: {g} {w}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_flac_holds_what_a_wav_does_in_less_room() {
    let dir = tempfile::tempdir().unwrap();
    let (l, r) = sound(6000);
    let size = |format: Format| {
        let path = dir.path().join(format!("b.{}", format.ending()));
        write(&path, &l, &r, format);
        let bytes = std::fs::metadata(&path).unwrap().len();
        (bytes, applause_audio_file::read_channels(&path).unwrap().0)
    };
    let (wav, flac) = (size(Format::Wav16), size(Format::Flac16));
    // The same rounding, so the same samples.
    assert_eq!(wav.1, flac.1);
    assert!(flac.0 * 3 < wav.0, "{} of {}", flac.0, wav.0);
}

#[test]
fn an_opus_is_small_and_sounds_as_long() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c.opus");
    let (l, r) = sound(48_000);
    write(&path, &l, &r, Format::Opus(128));
    assert!(std::fs::metadata(&path).unwrap().len() < 25_000);
    let (got, rate) = applause_audio_file::read_channels(&path).unwrap();
    assert_eq!((got.len(), rate), (2, RATE));
    assert!(got[0].len().abs_diff(48_000) < 2);
}

#[test]
fn one_never_finished_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("d.flac");
    let mut w = SoundWriter::create(&path, 2, RATE, Format::Flac24).unwrap();
    w.write(&[&[0.5; 9000], &[0.1; 9000]]).unwrap();
    drop(w);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// How far under what went in what is not it is, in dB, over some of it.
fn off(got: &[Vec<f32>], want: [&[f32]; 2], over: std::ops::Range<usize>) -> f32 {
    let (mut noise, mut sound) = (0.0, 1e-20);
    for (got, want) in got.iter().zip(want) {
        for (g, w) in got[over.clone()].iter().zip(&want[over.clone()]) {
            noise += (g - w) * (g - w);
            sound += w * w;
        }
    }
    10.0 * f32::log10(noise / sound)
}

/// To the sample as long as what went in and where it was, so that a loop is one still; as
/// large as was said; and nearer to it the larger it is.
#[test]
fn an_mp3_is_as_long_as_what_went_in_and_near_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("e.mp3");
    let tone = |i: usize, hz: f32| (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin();
    let chord = |i: usize, by: f32| {
        let loud = 0.5 + 0.5 * tone(i, 2.0);
        by * loud * (tone(i, 220.0) + tone(i, 277.2) + 0.3 * tone(i, 3001.0))
    };
    let (l, r): (Vec<f32>, Vec<f32>) =
        (0..60_001).map(|i| (chord(i, 0.3), 0.5 * chord(i, 0.3) + 0.1 * tone(i, 523.0))).unzip();
    let mut last = 0.0;
    for k in [128, 192, 320] {
        write(&path, &l, &r, Format::Mp3(k));
        let (got, rate) = applause_audio_file::read_channels(&path).unwrap();
        assert_eq!((got.len(), got[0].len(), rate), (2, l.len(), RATE));
        let bytes = std::fs::metadata(&path).unwrap().len() as f32;
        let (said, over) = (k as f32 * 125.0 * l.len() as f32 / RATE as f32, 4.0 * k as f32 * 3.0);
        assert!(bytes >= said && bytes < said + over, "{bytes} of {said}");
        let now = off(&got, [&l, &r], 2_000..58_000);
        assert!(now < -20.0 && now < last, "{k}: {now} after {last}");
        last = now;
    }
}

/// What is hard: noise, silence, full scale and over it, a click out of nothing, next to
/// nothing at all, and lengths of every kind.
#[test]
fn an_mp3_of_anything_can_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f.mp3");
    for n in [0, 1, 575, 1_152, 1_153, 61_234] {
        let (mut l, r) = sound(n);
        l.iter_mut().skip(13_000).step_by(1_999).for_each(|x| *x *= 3.0);
        for k in [64, 128, 320] {
            write(&path, &l, &r, Format::Mp3(k));
            let (got, _) = applause_audio_file::read_channels(&path).unwrap();
            assert_eq!(got[0].len(), n, "{k}");
            // The silence between two things is silent, but for where they end.
            assert!(got.iter().flatten().all(|x| x.abs() < 4.0));
            if n > 20_000 {
                assert!(got[0][14_500..16_500].iter().all(|x| x.abs() < 1e-3));
            }
        }
    }
    let create = |rate, channels| {
        SoundWriter::create(&path, channels, rate, Format::Mp3(128)).err().is_some()
    };
    assert!(create(96_000, 2) && create(48_000, 1) && !create(44_100, 2));
    assert_eq!([88_200, 96_000, 44_100, 32_000].map(|r| Format::Mp3(128).rate(r)), [44_100, 48_000, 44_100, 48_000]);
}

/// What is said of a song is in the file, and the sound is what it was without.
#[test]
fn a_file_says_what_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let (l, r) = sound(9_001);
    let about = About {
        title: "Größer 音".into(),
        artist: "  ".into(),
        album: "One of two".into(),
        year: "2027".into(),
        number: Some((3, 11)),
        // Longer than a page of an Opus holds.
        cover: Some(Cover::of([&[0xff, 0xd8, 0xff][..], &[7; 200_000]].concat()).unwrap().into()),
        chapters: vec![
            Chapter { name: "Hello".into(), from: 0.0, to: 0.1 },
            Chapter { name: "Ärger".into(), from: 0.1, to: 0.2 },
        ],
    };
    let utf16 = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    for format in [Format::Wav24, Format::WavFloat, Format::Flac16, Format::Mp3(192), Format::Opus(96)] {
        let path = dir.path().join(format!("a.{}", format.ending()));
        write(&path, &l, &r, format);
        let plain = applause_audio_file::read_channels(&path).unwrap();
        let mut w = SoundWriter::create_about(&path, 2, RATE, format, about.clone()).unwrap();
        w.write(&[&l, &r]).unwrap();
        w.finish().unwrap();
        assert!(applause_audio_file::read_channels(&path).unwrap() == plain, "{format:?}");
        let bytes = std::fs::read(&path).unwrap();
        let has = |what: &[u8]| bytes.windows(what.len()).any(|w| w == what);
        let (names, title) = match format {
            Format::Mp3(_) => (["TIT2", "TPE1"], utf16(&about.title)),
            Format::Wav24 | Format::WavFloat => (["INAM", "IART"], about.title.clone().into_bytes()),
            _ => (["TITLE=", "ARTIST="], about.title.clone().into_bytes()),
        };
        assert!(has(names[0].as_bytes()) && has(&title), "{format:?}");
        assert!(!has(names[1].as_bytes()), "{format:?} says nothing of what was not said");
        let (numbered, covered) = match format.ending() {
            "mp3" => (utf16("3/11"), b"image/jpeg\0\x03\0\xff\xd8\xff\x07".to_vec()),
            "wav" => (b"ITRK\x02\0\0\x003\0".to_vec(), b"ICRD\x05\0\0\x002027\0".to_vec()),
            "flac" => (b"TRACKTOTAL=11".to_vec(), vec![7; 200_000]),
            _ => (b"TRACKNUMBER=3".to_vec(), b"METADATA_BLOCK_PICTURE=AAAAAwAAAAppbWFnZS9qcGVn".to_vec()),
        };
        assert!(has(&numbered) && has(&covered), "{format:?}");
        match format.ending() {
            "mp3" => assert!(has(b"CTOC") && has(b"CHAP") && has(b"ch1\0\0\0\0\x64\0\0\0\xc8") && has(&utf16("Ärger"))),
            "wav" => assert!(!has("Ärger".as_bytes())),
            _ => assert!(has(b"CHAPTER002=00:00:00.100") && has("CHAPTER002NAME=Ärger".as_bytes())),
        }
        if format.ending() == "wav" {
            assert_eq!(bytes[4..8], (bytes.len() as u32 - 8).to_le_bytes());
        }
        if let Ok(keep) = std::env::var("KEEP_SOUNDS") {
            std::fs::copy(&path, Path::new(&keep).join(path.file_name().unwrap())).unwrap();
        }
    }
}
