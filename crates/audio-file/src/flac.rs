//! **FLAC**, unpacked a block at a time.
//!
//! The unpacking is `claxon`'s, which reads FLAC and does nothing else. What is
//! here is the shape the rest of the crate wants it in.

use std::io::{self, Seek, SeekFrom};

use claxon::FlacReader;

use crate::packed::{Packed, Unpack};
use crate::reader::{Body, Codec, Opened, WavInfo};
use crate::source::Src;
use crate::Kind;

fn said(e: claxon::Error) -> io::Error {
    match e {
        claxon::Error::IoError(e) => e,
        e => io::Error::new(io::ErrorKind::InvalidData, format!("FLAC: {e}")),
    }
}

/// An open one. It can only be read from the beginning on.
struct Flac<'a> {
    /// `None` only while it is being opened again.
    from: Option<FlacReader<Src<'a>>>,
    /// Where in the file it begins.
    start: u64,
    scale: f32,
    next: u64,
    buffer: Vec<i32>,
}

impl Unpack for Flac<'_> {
    /// One cut short is read as far as it goes.
    fn more(&mut self, out: &mut Vec<f32>) -> io::Result<Option<u64>> {
        let Some(flac) = &mut self.from else {
            return Ok(None);
        };
        let channels = flac.streaminfo().channels;
        let block = match flac.blocks().read_next_or_eof(std::mem::take(&mut self.buffer)) {
            Ok(Some(block)) => block,
            Ok(None) => return Ok(None),
            Err(e) if self.next == 0 => return Err(said(e)),
            Err(_) => return Ok(None),
        };
        if block.channels() != channels {
            return Ok(None);
        }
        let from = out.len();
        out.resize(from + (block.duration() * channels) as usize, 0.0);
        for c in 0..channels {
            let side = out[from + c as usize..].iter_mut().step_by(channels as usize);
            for (out, x) in side.zip(block.channel(c)) {
                *out = *x as f32 * self.scale;
            }
        }
        let at = self.next;
        self.next += u64::from(block.duration());
        self.buffer = block.into_buffer();
        Ok(Some(at))
    }

    fn go(&mut self, frame: u64) -> io::Result<()> {
        if frame >= self.next {
            return Ok(());
        }
        if let Some(flac) = self.from.take() {
            let mut src = flac.into_inner();
            src.seek(SeekFrom::Start(self.start))?;
            self.from = Some(FlacReader::new(src).map_err(said)?);
        }
        self.next = 0;
        Ok(())
    }
}

/// The one that begins at `start`. What it is comes from its header, and where
/// that does not say how long it is, from all of it.
pub(crate) fn open(mut src: Src, start: u64) -> io::Result<Opened> {
    src.seek(SeekFrom::Start(start))?;
    let flac = FlacReader::new(src).map_err(said)?;
    let is = flac.streaminfo();
    let mut info = WavInfo {
        kind: Kind::Flac,
        codec: Codec::Flac,
        sample_rate: is.sample_rate,
        channels: is.channels as u16,
        bits: is.bits_per_sample as u16,
        float: false,
        frames: is.samples.unwrap_or(0),
        kbits: 0,
    };
    let from = Flac {
        from: Some(flac),
        start,
        scale: 1.0 / (1u64 << (is.bits_per_sample.clamp(1, 32) - 1)) as f32,
        next: 0,
        buffer: Vec::new(),
    };
    let mut packed = Packed::new(Box::new(from), info.channels, 0, info.frames);
    if info.frames == 0 {
        packed.count()?;
        info.frames = packed.frames;
    }
    Ok(Opened {
        info,
        body: Body::Packed(packed),
    })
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

    fn channels(bytes: &[u8]) -> io::Result<(Vec<Vec<f32>>, u32)> {
        let mut file = WavReader::new(Cursor::new(bytes))?;
        let all = file.read(0, usize::MAX)?;
        Ok((all, file.info().sample_rate))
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
