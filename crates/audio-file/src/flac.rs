//! **FLAC**, unpacked whole.
//!
//! The unpacking is `claxon`'s, which reads FLAC and does nothing else. What is
//! here is the shape the rest of the crate wants it in.

use std::io::{self, Read};

use claxon::FlacReader;

use crate::WavInfo;

/// The most samples, over all channels, that are unpacked: three hours of
/// stereo. A few bytes can claim to be any length at all.
const MOST: usize = 1 << 30;

fn said(e: claxon::Error) -> io::Error {
    match e {
        claxon::Error::IoError(e) => e,
        e => io::Error::new(io::ErrorKind::InvalidData, format!("FLAC: {e}")),
    }
}

/// What it is, from its header. No frames is one that does not say.
pub fn info(src: impl Read) -> io::Result<WavInfo> {
    let info = FlacReader::new(src).map_err(said)?.streaminfo();
    Ok(WavInfo {
        sample_rate: info.sample_rate,
        channels: info.channels as u16,
        bits: info.bits_per_sample as u16,
        float: false,
        frames: info.samples.unwrap_or(0),
    })
}

/// Every sample there is, given to `put` as they come, one of each channel in
/// turn. A file cut short is read as far as it goes.
fn each(src: impl Read, mut put: impl FnMut(f32)) -> io::Result<WavInfo> {
    let mut flac = FlacReader::new(src).map_err(said)?;
    let info = flac.streaminfo();
    let scale = 1.0 / (1u64 << (info.bits_per_sample.clamp(1, 32) - 1)) as f32;
    let channels = info.channels;
    let mut blocks = flac.blocks();
    let mut buffer = Vec::new();
    let mut frames = 0u64;
    loop {
        match blocks.read_next_or_eof(buffer) {
            Ok(Some(block)) => {
                for i in 0..block.duration() {
                    for c in 0..channels.min(block.channels()) {
                        put(block.sample(c, i) as f32 * scale);
                    }
                }
                frames += u64::from(block.duration());
                if frames * u64::from(channels) > MOST as u64 {
                    break;
                }
                buffer = block.into_buffer();
            }
            Ok(None) => break,
            Err(e) if frames == 0 => return Err(said(e)),
            Err(_) => break,
        }
    }
    Ok(WavInfo {
        sample_rate: info.sample_rate,
        channels: channels as u16,
        bits: info.bits_per_sample as u16,
        float: false,
        frames,
    })
}

/// Every sample, a channel at a time, and the rate.
pub fn channels(src: impl Read) -> io::Result<(Vec<Vec<f32>>, u32)> {
    let mut all = Vec::new();
    let info = each(src, |x| all.push(x))?;
    let count = usize::from(info.channels.max(1));
    let frames = all.len() / count;
    let channel = |c: usize| {
        all.iter()
            .skip(c)
            .step_by(count)
            .take(frames)
            .copied()
            .collect()
    };
    Ok(((0..count).map(channel).collect(), info.sample_rate))
}

/// Every sample as the bytes of a 32-bit float WAV.
pub fn interleaved(src: impl Read) -> io::Result<Vec<u8>> {
    let mut all = Vec::new();
    each(src, |x| all.extend(x.to_le_bytes()))?;
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WavReader;
    use std::io::Cursor;

    /// Bits, highest first.
    #[derive(Default)]
    struct Bits {
        bytes: Vec<u8>,
        used: usize,
    }

    impl Bits {
        fn put(&mut self, value: u64, bits: usize) {
            for k in (0..bits).rev() {
                if self.used % 8 == 0 {
                    self.bytes.push(0);
                }
                let last = self.bytes.last_mut().unwrap();
                *last |= ((value >> k & 1) as u8) << (7 - self.used % 8);
                self.used += 1;
            }
        }
    }

    fn crc(bytes: &[u8], poly: u32, bits: u32) -> u32 {
        let top = 1u32 << (bits - 1);
        bytes.iter().fold(0u32, |mut crc, b| {
            crc ^= u32::from(*b) << (bits - 8);
            for _ in 0..8 {
                crc = if crc & top != 0 {
                    crc << 1 ^ poly
                } else {
                    crc << 1
                };
            }
            crc & ((top << 1).wrapping_sub(1))
        })
    }

    /// The plainest FLAC there is: every sample written out as it is.
    fn plain(channels: &[&[i16]], rate: u32, says_how_long: bool) -> Vec<u8> {
        let frames = channels[0].len();
        const BLOCK: usize = 1_000;
        let mut b = Bits::default();
        b.put(0x664c_6143, 32);
        b.put(1, 1);
        b.put(0, 7);
        b.put(34, 24);
        b.put(BLOCK as u64, 16);
        b.put(BLOCK as u64, 16);
        b.put(0, 48);
        b.put(rate.into(), 20);
        b.put(channels.len() as u64 - 1, 3);
        b.put(15, 5);
        b.put(if says_how_long { frames as u64 } else { 0 }, 36);
        b.put(0, 64);
        b.put(0, 64);
        let mut out = b.bytes;
        for (n, from) in (0..frames).step_by(BLOCK).enumerate() {
            let long = BLOCK.min(frames - from);
            let mut b = Bits::default();
            b.put(0b11_1111_1111_1110, 14);
            b.put(0, 2);
            b.put(7, 4);
            b.put(0, 4);
            b.put(channels.len() as u64 - 1, 4);
            b.put(4, 3);
            b.put(0, 1);
            b.put(n as u64, 8);
            b.put(long as u64 - 1, 16);
            let head = crc(&b.bytes, 0x07, 8);
            b.put(head.into(), 8);
            for c in channels {
                b.put(0b0000_0010, 8);
                for x in &c[from..from + long] {
                    b.put(*x as u16 as u64, 16);
                }
            }
            let foot = crc(&b.bytes, 0x8005, 16);
            b.put(foot.into(), 16);
            out.extend(b.bytes);
        }
        out
    }

    fn two() -> (Vec<i16>, Vec<i16>) {
        let l: Vec<i16> = (0..5_300)
            .map(|i| ((i * 37) % 60_000 - 30_000) as i16)
            .collect();
        let r = l.iter().map(|x| -x / 2).collect();
        (l, r)
    }

    #[test]
    fn a_flac_is_read_wherever_a_wav_is() {
        let (l, r) = two();
        for says in [true, false] {
            let bytes = plain(&[&l, &r], 44_100, says);
            let (whole, rate) = channels(&bytes[..]).unwrap();
            assert_eq!((rate, whole.len(), whole[0].len()), (44_100, 2, 5_300));
            assert_eq!(whole[1][77], f32::from(r[77]) / 32_768.0);
            let mut some = WavReader::new(Cursor::new(bytes)).unwrap();
            let info = some.info();
            assert_eq!(
                (info.frames, info.bits, info.sample_rate),
                (5_300, 16, 44_100)
            );
            let part = some.read(5_000, 1_000).unwrap();
            assert_eq!(
                (&part[0][..], &part[1][..]),
                (&whole[0][5_000..], &whole[1][5_000..])
            );
            let (low, high) = some.extremes(0, 9_999).unwrap();
            assert!(low < -0.9 && high > 0.9);
        }
    }

    #[test]
    fn one_cut_short_is_read_as_far_as_it_goes_and_nonsense_is_refused() {
        let (l, r) = two();
        let bytes = plain(&[&l, &r], 48_000, true);
        let (some, _) = channels(&bytes[..bytes.len() * 2 / 3]).unwrap();
        assert!((1_000..5_300).contains(&some[0].len()), "{}", some[0].len());
        assert!(channels(&bytes[..30]).is_err());
        let mut seed = 1u32;
        for _ in 0..300 {
            let mut b = bytes.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % b.len().min(400);
                b[at] = (seed >> 24) as u8;
            }
            let _ = channels(&b[..]);
        }
    }
}
