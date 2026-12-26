//! **A WAV a piece at a time**: what it is from its header alone, and any
//! stretch of it without reading the rest.
//!
//! [`read_channels`](crate::read_channels) reads a file whole, which is what
//! putting it in a project needs. A browser needs neither: how long ten
//! thousand files are, the first minute of one, a few hundred peeks spread
//! across another. Nothing here costs more than what is asked for.
//!
//! A FLAC is read the same way, but for one thing: what it is comes from its
//! header, and the first stretch of it that is asked for costs the whole.

use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::Quantizer;

/// What a WAV's header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub float: bool,
    pub frames: u64,
}

impl WavInfo {
    /// How long it plays for, in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate.max(1))
    }

    fn frame_bytes(&self) -> u64 {
        u64::from(self.bits / 8) * u64::from(self.channels)
    }
}

/// An open WAV, at some place in it.
pub struct WavReader<R = BufReader<File>> {
    src: Body<R>,
    info: WavInfo,
    /// How the samples are kept where they are read from.
    kept: WavInfo,
    /// Where the samples start.
    data: u64,
    buf: Vec<u8>,
}

/// Where the samples are.
enum Body<R> {
    Wav(R),
    /// Not unpacked yet.
    Flac(Option<R>),
    Unpacked(Cursor<Vec<u8>>),
}

impl WavReader {
    pub fn open(path: &Path) -> io::Result<Self> {
        WavReader::new(BufReader::new(File::open(path)?))
    }
}

impl<R: Read + Seek> WavReader<R> {
    /// Read the header. A `data` chunk that claims more than the file holds —
    /// a recording cut short, or one streamed with no length written — is
    /// taken to be what is there.
    pub fn new(mut src: R) -> io::Result<Self> {
        let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
        let end = src.seek(SeekFrom::End(0))?;
        src.seek(SeekFrom::Start(0))?;
        let mut head = [0u8; 12];
        src.read_exact(&mut head)
            .map_err(|_| bad("not a WAV file"))?;
        if &head[..4] == b"fLaC" {
            return Self::flac(src);
        }
        if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
            return Err(bad("not a WAV file"));
        }
        let u16le = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let u32le = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);

        let mut fmt = None;
        let mut at = 12u64;
        loop {
            if at + 8 > end {
                return Err(bad("WAV missing data chunk"));
            }
            src.seek(SeekFrom::Start(at))?;
            let mut head = [0u8; 8];
            src.read_exact(&mut head)?;
            let size = u64::from(u32le(&head, 4));
            let body = at + 8;
            match &head[..4] {
                b"fmt " if size >= 16 => {
                    let mut f = [0u8; 40];
                    let n = size.min(40).min(end - body) as usize;
                    if n < 16 {
                        return Err(bad("WAV missing fmt chunk"));
                    }
                    src.read_exact(&mut f[..n])?;
                    // "Extensible" says what it really is in the first two
                    // bytes of a GUID further on.
                    let tag = match u16le(&f, 0) {
                        0xfffe if n >= 26 => u16le(&f, 24),
                        tag => tag,
                    };
                    fmt = Some((tag, u16le(&f, 2), u32le(&f, 4), u16le(&f, 14)));
                }
                b"data" => {
                    let (tag, channels, sample_rate, bits) =
                        fmt.ok_or_else(|| bad("WAV missing fmt chunk"))?;
                    let float = tag == 3;
                    let known = match float {
                        true => matches!(bits, 32 | 64),
                        false => tag == 1 && matches!(bits, 8 | 16 | 24 | 32),
                    };
                    if !known || channels == 0 || sample_rate == 0 {
                        return Err(bad("a kind of WAV this cannot read"));
                    }
                    let mut info = WavInfo {
                        sample_rate,
                        channels,
                        bits,
                        float,
                        frames: 0,
                    };
                    info.frames = size.min(end - body) / info.frame_bytes();
                    return Ok(Self {
                        src: Body::Wav(src),
                        info,
                        kept: info,
                        data: body,
                        buf: Vec::new(),
                    });
                }
                _ => {}
            }
            at = body + size + (size & 1);
        }
    }

    fn flac(mut src: R) -> io::Result<Self> {
        src.seek(SeekFrom::Start(0))?;
        let mut info = crate::flac::info(&mut src)?;
        let mut body = Body::Flac(Some(src));
        if info.frames == 0 {
            // It does not say how long it is, so there is nothing for it.
            let bytes = body.unpack()?;
            info.frames = bytes as u64 / (4 * u64::from(info.channels.max(1)));
        }
        Ok(Self {
            src: body,
            info,
            kept: WavInfo {
                bits: 32,
                float: true,
                ..info
            },
            data: 0,
            buf: Vec::new(),
        })
    }

    pub fn info(&self) -> WavInfo {
        self.info
    }

    /// `frames` frames from `from`, one `Vec` per channel — fewer where the
    /// file ends first.
    pub fn read(&mut self, from: u64, frames: usize) -> io::Result<Vec<Vec<f32>>> {
        let mut out = vec![Vec::with_capacity(frames); usize::from(self.info.channels)];
        self.each(from, frames, |info, bytes| deal(info, bytes, &mut out))?;
        Ok(out)
    }

    /// The lowest and highest sample in those frames, on any channel.
    pub fn extremes(&mut self, from: u64, frames: usize) -> io::Result<(f32, f32)> {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        self.each(from, frames, |info, bytes| {
            reach(info, bytes, &mut lo, &mut hi)
        })?;
        Ok(if lo > hi { (0.0, 0.0) } else { (lo, hi) })
    }

    /// The frames asked for that there are, as they are in the file, a chunk
    /// at a time — so that a long read is not a long buffer as well.
    fn each(
        &mut self,
        from: u64,
        frames: usize,
        mut f: impl FnMut(&WavInfo, &[u8]),
    ) -> io::Result<()> {
        self.src.unpack()?;
        match &mut self.src {
            Body::Wav(src) => each(src, &self.kept, self.data, &mut self.buf, from, frames, &mut f),
            Body::Unpacked(src) => each(src, &self.kept, 0, &mut self.buf, from, frames, &mut f),
            Body::Flac(_) => Ok(()),
        }
    }
}

impl<R: Read + Seek> Body<R> {
    /// Unpack it, if it is to be and has not been. How many bytes that came to.
    fn unpack(&mut self) -> io::Result<usize> {
        let Body::Flac(src) = self else { return Ok(0) };
        let Some(mut src) = src.take() else { return Ok(0) };
        src.seek(SeekFrom::Start(0))?;
        let bytes = crate::flac::interleaved(src)?;
        let count = bytes.len();
        *self = Body::Unpacked(Cursor::new(bytes));
        Ok(count)
    }
}

/// See [`WavReader::each`].
fn each(
    src: &mut (impl Read + Seek),
    info: &WavInfo,
    data: u64,
    buf: &mut Vec<u8>,
    from: u64,
    frames: usize,
    f: &mut impl FnMut(&WavInfo, &[u8]),
) -> io::Result<()> {
    let mut left = info.frames.saturating_sub(from).min(frames as u64);
    let size = info.frame_bytes();
    src.seek(SeekFrom::Start(data + from * size))?;
    let chunk = (65_536 / size).max(1);
    while left > 0 {
        let n = left.min(chunk);
        buf.resize((n * size) as usize, 0);
        src.read_exact(buf)?;
        f(info, buf);
        left -= n;
    }
    Ok(())
}

// The loops over the samples are outside the reader, which is generic over
// what it reads: a generic function is built in the crate that uses it, as
// slowly as that crate is, and these are the ones worth building well.

/// Do something with every sample in some bytes of a file, and its index.
macro_rules! decode {
    ($info:expr, $bytes:expr, $f:expr) => {{
        let mut f = $f;
        // Matched once, outside the loop.
        macro_rules! every {
            ($b:ident => $value:expr) => {
                for (i, $b) in $bytes
                    .chunks_exact(usize::from($info.bits / 8))
                    .enumerate()
                {
                    f(i, $value);
                }
            };
        }
        match ($info.float, $info.bits) {
            (true, 64) => every!(b => f64::from_le_bytes(b.try_into().expect("8")) as f32),
            (true, _) => every!(b => f32::from_le_bytes(b.try_into().expect("4"))),
            (_, 8) => every!(b => (f32::from(b[0]) - 128.0) / 128.0),
            (_, 16) => every!(b => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0),
            (_, 24) => {
                every!(b => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0)
            }
            _ => every!(b => i32::from_le_bytes(b.try_into().expect("4")) as f32 / 2_147_483_648.0),
        }
    }};
}

/// Deal interleaved samples out to their channels.
fn deal(info: &WavInfo, bytes: &[u8], out: &mut [Vec<f32>]) {
    let channels = out.len().max(1);
    decode!(info, bytes, |i: usize, s: f32| out[i % channels].push(s));
}

/// Widen `lo..hi` to take in every sample.
fn reach(info: &WavInfo, bytes: &[u8], lo: &mut f32, hi: &mut f32) {
    let (mut l, mut h) = (*lo, *hi);
    decode!(info, bytes, |_: usize, s: f32| {
        l = l.min(s);
        h = h.max(s);
    });
    (*lo, *hi) = (l, h);
}

/// A 16-bit WAV in memory, dithered as [`write_stereo`](crate::write_stereo)
/// dithers a file: one slice per channel, as long as the shortest.
pub fn encode(channels: &[&[f32]], sample_rate: u32) -> Vec<u8> {
    let frames = channels.iter().map(|c| c.len()).min().unwrap_or(0);
    let count = channels.len().max(1) as u16;
    let align = u32::from(count) * 2;
    let data = frames as u32 * align;
    let mut out = Vec::with_capacity(44 + data as usize);
    let mut put = |b: &[u8]| out.write_all(b).expect("a Vec takes everything");
    put(b"RIFF");
    put(&(36 + data).to_le_bytes());
    put(b"WAVEfmt ");
    put(&16u32.to_le_bytes());
    put(&1u16.to_le_bytes());
    put(&count.to_le_bytes());
    put(&sample_rate.to_le_bytes());
    put(&(sample_rate * align).to_le_bytes());
    put(&(align as u16).to_le_bytes());
    put(&16u16.to_le_bytes());
    put(b"data");
    put(&data.to_le_bytes());
    let mut q = Quantizer::new();
    for i in 0..frames {
        for c in channels {
            put(&q.quantize(c[i]).to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(tag: u16, channels: u16, bits: u16, data: &[u8], claims: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend(b"RIFF\0\0\0\0WAVE");
        // A chunk of no interest, of odd length, to be stepped over.
        b.extend(b"LIST\x03\0\0\0abc\0");
        b.extend(b"fmt ");
        b.extend(40u32.to_le_bytes());
        b.extend(0xfffeu16.to_le_bytes());
        b.extend(channels.to_le_bytes());
        b.extend(44_100u32.to_le_bytes());
        b.extend([0; 6]);
        b.extend(bits.to_le_bytes());
        b.extend([0; 8]);
        b.extend(tag.to_le_bytes());
        b.extend([0; 14]);
        b.extend(b"data");
        b.extend(claims.to_le_bytes());
        b.extend(data);
        b
    }

    #[test]
    fn a_stretch_is_the_same_samples_the_whole_file_has() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let l: Vec<f32> = (0..50_000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
        let r: Vec<f32> = l.iter().map(|s| -s * 0.5).collect();
        for float in [true, false] {
            match float {
                true => crate::write_f32(&path, &[&l, &r], 44_100).unwrap(),
                false => crate::write_stereo(&path, &l, &r, 44_100).unwrap(),
            }
            let (whole, rate) = crate::read_channels(&path).unwrap();
            let mut w = WavReader::open(&path).unwrap();
            assert_eq!(w.info().frames, 50_000);
            assert_eq!((w.info().sample_rate, w.info().channels), (rate, 2));
            let part = w.read(49_000, 5000).unwrap();
            assert_eq!(part[0], whole[0][49_000..], "and stops at the end");
            assert_eq!(part[1], whole[1][49_000..]);
            assert_eq!(w.read(0, 30_000).unwrap()[0], whole[0][..30_000]);
            let (lo, hi) = w.extremes(100, 20_000).unwrap();
            assert!((hi - 0.5).abs() < 1e-3 && (lo + 0.5).abs() < 1e-3);
        }
    }

    #[test]
    fn extensible_headers_every_depth_and_a_length_that_lies() {
        for (tag, bits, data, want) in [
            (1, 8, vec![0u8, 192], vec![-1.0, 0.5]),
            (1, 24, vec![0, 0, 0x40, 0, 0, 0x80], vec![0.5, -1.0]),
            (1, 32, vec![0, 0, 0, 0x40], vec![0.5]),
            (3, 32, 0.25f32.to_le_bytes().to_vec(), vec![0.25]),
            (3, 64, 0.25f64.to_le_bytes().to_vec(), vec![0.25]),
        ] {
            let bytes = wav(tag, 1, bits, &data, u32::MAX);
            let mut w = WavReader::new(Cursor::new(bytes)).unwrap();
            assert_eq!(w.info().frames as usize, want.len(), "{bits} bits");
            assert_eq!(w.read(0, 99).unwrap()[0], want);
        }
        assert!(WavReader::new(Cursor::new(b"RIFF".to_vec())).is_err());
        assert!(WavReader::new(Cursor::new(wav(1, 0, 16, &[], 0))).is_err());
        assert!(WavReader::new(Cursor::new(wav(85, 1, 0, &[], 0))).is_err());
    }

    #[test]
    fn what_is_encoded_reads_back() {
        let l: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.1).sin()).collect();
        let mut w = WavReader::new(Cursor::new(encode(&[&l], 24_000))).unwrap();
        assert_eq!(w.info().sample_rate, 24_000);
        let back = w.read(0, 1000).unwrap();
        assert_eq!(back.len(), 1);
        for (a, b) in l.iter().zip(&back[0]) {
            assert!((a - b).abs() < 1e-3);
        }
    }
}
