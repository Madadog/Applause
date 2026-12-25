//! **The few seconds kept with a project, made small**: Opus in an Ogg file,
//! which anything that plays music plays.
//!
//! Nobody works with a preview, it is heard once in passing, so it need not be
//! what was rendered to the last bit: five seconds of stereo are some 60 KB
//! instead of a megabyte. Projects from before have a WAV, which is read as
//! well.
//!
//! What is in a package may have come from anybody, so no more is ever
//! unpacked than was asked for, whatever the file says it holds.

use std::io::{self, Cursor};

use applause_audio_file::{resample_whole, WavReader};
use ruopus::ogg::OggOpusStreamDecoder;

/// The one rate Opus has.
const RATE: u32 = 48_000;
/// Bits a second, for one channel and for two: where a mix stops being told
/// from what it was made from by somebody who is not trying to.
const BITS: [u32; 2] = [64_000, 96_000];

/// `None` if it could not be done, which leaves a project without a preview.
pub fn pack(l: &[f32], r: &[f32], rate: u32) -> Option<Vec<u8>> {
    let l = resample_whole(l, rate, RATE);
    let (pcm, channels) = match r {
        [] => (l, 1),
        r => {
            let r = resample_whole(r, rate, RATE);
            (l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]).collect(), 2)
        }
    };
    ruopus::try_encode_ogg_opus(&pcm, channels, BITS[channels - 1]).ok()
}

/// The channels of at most the first `seconds` of it, and their rate.
pub fn unpack(bytes: &[u8], seconds: f64) -> io::Result<(Vec<Vec<f32>>, u32)> {
    if !bytes.starts_with(b"OggS") {
        let mut wav = WavReader::new(Cursor::new(bytes))?;
        let info = wav.info();
        let most = (seconds * f64::from(info.sample_rate)) as u64;
        let all = wav.read(0, info.frames.min(most) as usize)?;
        return Ok((all, info.sample_rate));
    }
    let mut from = open(bytes)?;
    let mut all = vec![Vec::new(); from.channels().max(1)];
    let mut left = (seconds * f64::from(RATE)) as usize;
    let mut piece = vec![0.0; 4096 * all.len()];
    while left > 0 {
        let n = from.read_frames(&mut piece).map_err(damaged)?.min(left);
        if n == 0 {
            break;
        }
        left -= n;
        for frame in piece.chunks_exact(all.len()).take(n) {
            all.iter_mut().zip(frame).for_each(|(c, s)| c.push(*s));
        }
    }
    Ok((all, RATE))
}

/// How long it plays for, in seconds.
pub fn seconds(bytes: &[u8]) -> Option<f64> {
    if !bytes.starts_with(b"OggS") {
        return Some(WavReader::new(Cursor::new(bytes)).ok()?.info().seconds());
    }
    let frames = open(bytes).ok()?.duration().ok()??;
    Some(frames as f64 / f64::from(RATE))
}

fn open(bytes: &[u8]) -> io::Result<OggOpusStreamDecoder<Cursor<&[u8]>>> {
    OggOpusStreamDecoder::new(Cursor::new(bytes)).map_err(damaged)
}

fn damaged(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: u32, seconds: f32) -> Vec<f32> {
        let n = (seconds * rate as f32) as usize;
        let step = std::f32::consts::TAU * hz / rate as f32;
        (0..n).map(|i| 0.4 * (i as f32 * step).sin()).collect()
    }

    /// How much of `hz` is in the middle of `s`, where the tone put in is 0.4.
    fn level(s: &[f32], hz: f32) -> f32 {
        let s = &s[s.len() / 4..s.len() * 3 / 4];
        let step = std::f32::consts::TAU * hz / RATE as f32;
        let at = |f: fn(f32) -> f32| -> f32 {
            let parts = s.iter().enumerate().map(|(i, s)| s * f(i as f32 * step));
            2.0 * parts.sum::<f32>() / s.len() as f32
        };
        at(f32::sin).hypot(at(f32::cos))
    }

    #[test]
    fn it_comes_back_as_long_as_loud_and_on_its_own_side() {
        for rate in [44_100, 48_000, 96_000] {
            let (l, r) = (tone(440.0, rate, 1.0), tone(3000.0, rate, 1.0));
            let packed = pack(&l, &r, rate).unwrap();
            assert!(packed.len() < 20_000, "{}", packed.len());
            assert!((seconds(&packed).unwrap() - 1.0).abs() < 1e-3);
            let (got, at) = unpack(&packed, 60.0).unwrap();
            assert_eq!((got.len(), at), (2, RATE));
            assert!(got[0].len().abs_diff(RATE as usize) < 2);
            for (side, (mine, other)) in [(440.0, 3000.0), (3000.0, 440.0)].iter().enumerate() {
                let (loud, quiet) = (level(&got[side], *mine), level(&got[side], *other));
                assert!((loud - 0.4).abs() < 0.04, "{rate}: {loud}");
                assert!(quiet < 0.01, "{rate}: {quiet}");
            }
        }
    }

    #[test]
    fn one_channel_is_one_channel() {
        let packed = pack(&tone(440.0, RATE, 0.5), &[], RATE).unwrap();
        assert_eq!(unpack(&packed, 60.0).unwrap().0.len(), 1);
    }

    #[test]
    fn no_more_is_unpacked_than_asked_for() {
        let packed = pack(&tone(440.0, RATE, 3.0), &[], RATE).unwrap();
        assert_eq!(unpack(&packed, 1.0).unwrap().0[0].len(), RATE as usize);
    }

    #[test]
    fn a_damaged_one_is_refused_or_played_but_nothing_worse() {
        let packed = pack(&tone(440.0, RATE, 0.5), &tone(220.0, RATE, 0.5), RATE).unwrap();
        let mut x = 1u32;
        for _ in 0..200 {
            let mut bytes = packed.clone();
            for _ in 0..4 {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (x >> 8) as usize % bytes.len();
                bytes[at] ^= 1 << (x % 8);
            }
            bytes.truncate((x >> 4) as usize % bytes.len() + 4);
            let _ = (unpack(&bytes, 60.0), seconds(&bytes));
        }
        assert!(unpack(b"", 1.0).is_err() && unpack(b"OggS", 1.0).is_err());
    }
}
