//! What is written is what is read again, in every form there is.

use std::path::Path;

use applause_audio_file::{Format, SoundWriter, WavReader};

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
