//! **A sound a piece at a time**: what it is from its header alone, and any
//! stretch of it without reading the rest.
//!
//! [`read_channels`](crate::read_channels) reads a file whole, which is what
//! putting it in a project needs. A browser needs neither: how long ten
//! thousand files are, the first minute of one, a few hundred peeks spread
//! across another. Nothing here costs more than what is asked for.
//!
//! What is packed is read the same way, and costs a little more. What it is
//! comes from its header (an MP3 that says nothing of itself is looked at in a
//! few places along it, or gone through once if it is uneven), and a stretch
//! costs the unpacking of that stretch: a place further on is jumped to, except
//! in a FLAC, which has to be unpacked up to there.
//!
//! Which reader a file gets is decided by how it begins, whatever it is called.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

use crate::packed::Packed;
use crate::source::{bad, bytes, length, some, Source, Src};
use crate::stored::Shelf;
use crate::{aiff, caf, flac, mp4, mpeg, ogg, riff, Kind, Quantizer};

/// How the samples in a file are written down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    /// One after another, as whole numbers or as fractions.
    Plain,
    ALaw,
    MuLaw,
    Adpcm,
    Flac,
    Alac,
    Mp3,
    Vorbis,
    Opus,
    Aac,
}

/// What a file's header says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WavInfo {
    /// By what is in it, and not by its name.
    pub kind: Kind,
    pub codec: Codec,
    pub sample_rate: u32,
    pub channels: u16,
    /// To a sample. None where only what can be heard is kept, which has no
    /// such number.
    pub bits: u16,
    pub float: bool,
    pub frames: u64,
    /// Thousands of bits to a second, where that is what it is measured by, and
    /// nothing where it is not.
    pub kbits: u32,
}

/// Bytes for so many frames, as [`WavInfo::kbits`].
pub(crate) fn kbits(bytes: u64, frames: u64, rate: u32) -> u32 {
    let seconds = frames.max(1) as f64 / f64::from(rate.max(1));
    (bytes as f64 * 8.0 / 1000.0 / seconds).round() as u32
}

impl WavInfo {
    /// How long it plays for, in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / f64::from(self.sample_rate.max(1))
    }

    /// How well it is kept, in as few words as say so: "24-bit", "32-bit
    /// float", "192 kbit/s".
    pub fn quality(&self) -> String {
        match (self.codec, self.float) {
            (Codec::Plain, true) => format!("{}-bit float", self.bits),
            (Codec::Plain | Codec::Flac | Codec::Alac, _) => format!("{}-bit", self.bits),
            (Codec::ALaw, _) => "A-law".into(),
            (Codec::MuLaw, _) => "\u{b5}-law".into(),
            (Codec::Adpcm, _) => "ADPCM".into(),
            _ => format!("{} kbit/s", self.kbits),
        }
    }

    /// What it is, for somebody deciding whether to use it: "MP3, 192 kbit/s,
    /// 44.1 kHz, stereo".
    pub fn about(&self) -> String {
        let kind = match (self.kind, self.codec) {
            (Kind::Opus, _) => "Opus".into(),
            (Kind::M4a | Kind::Caf, Codec::Aac) => format!("{}, AAC", self.kind.label()),
            (Kind::M4a | Kind::Caf, Codec::Alac) => format!("{}, ALAC", self.kind.label()),
            (Kind::Wav, Codec::Mp3) => "WAV, MP3".into(),
            _ => self.kind.label().to_string(),
        };
        let rate = f64::from(self.sample_rate) / 1000.0;
        let channels = match self.channels {
            1 => "mono".into(),
            2 => "stereo".into(),
            n => format!("{n} channels"),
        };
        format!("{kind}, {}, {rate} kHz, {channels}", self.quality())
    }
}

/// An open sound, at some place in it.
pub struct WavReader<'a> {
    info: WavInfo,
    body: Body<'a>,
}

/// Where the samples are.
pub(crate) enum Body<'a> {
    Stored(Shelf<'a>),
    Packed(Packed<'a>),
}

/// What each kind of file is opened as.
pub(crate) struct Opened<'a> {
    pub info: WavInfo,
    pub body: Body<'a>,
}

/// The rates that are believed. A damaged file can say one sample a second,
/// and would be a day long at any rate that can be played.
const RATES: std::ops::RangeInclusive<u32> = 100..=50_000_000;

impl WavReader<'static> {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::new(File::open(path)?)
    }
}

impl<'a> WavReader<'a> {
    /// Read the header. What claims to be longer than the file, as in a
    /// recording cut short or one streamed with no length written, is taken to
    /// be what is there.
    pub fn new(src: impl Source + 'a) -> io::Result<Self> {
        let Opened { info, body } = guarded(|| open(Box::new(src)))?;
        if info.channels == 0 || !RATES.contains(&info.sample_rate) {
            return Err(bad("not a sound this can read"));
        }
        Ok(Self { info, body })
    }

    pub fn info(&self) -> WavInfo {
        self.info
    }

    /// `frames` frames from `from`, one `Vec` per channel, and fewer where the
    /// file ends first.
    pub fn read(&mut self, from: u64, frames: usize) -> io::Result<Vec<Vec<f32>>> {
        // A few bytes can claim to be any length at all, so what is packed is
        // given no more room at first than a minute or two take.
        let there = self.info.frames.saturating_sub(from).min(frames as u64);
        let channels = usize::from(self.info.channels);
        let room = match self.body {
            Body::Stored(_) => there,
            Body::Packed(_) => there.min((1 << 23) / channels as u64),
        };
        let mut out = vec![Vec::with_capacity(room as usize); channels];
        self.each(from, frames, &mut |samples| deal(samples, &mut out))?;
        Ok(out)
    }

    /// The lowest and highest sample in those frames, on any channel.
    pub fn extremes(&mut self, from: u64, frames: usize) -> io::Result<(f32, f32)> {
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        self.each(from, frames, &mut |samples| reach(samples, &mut lo, &mut hi))?;
        Ok(if lo > hi { (0.0, 0.0) } else { (lo, hi) })
    }

    /// The frames asked for that there are, some at a time, so that a long
    /// read is not a long buffer as well.
    fn each(&mut self, from: u64, frames: usize, f: &mut dyn FnMut(&[f32])) -> io::Result<()> {
        guarded(|| match &mut self.body {
            Body::Stored(shelf) => shelf.each(from, frames as u64, f),
            Body::Packed(packed) => packed.each(from, frames as u64, f),
        })
    }
}

/// Do something with a file that may have been made to do harm. What unpacks
/// sounds is other people's and gives up on some damage by panicking, which is
/// one more way of saying that the file cannot be read.
fn guarded<T>(run: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let run = std::panic::AssertUnwindSafe(run);
    std::panic::catch_unwind(run).unwrap_or_else(|_| Err(bad("it is damaged")))
}

/// Look at how it begins and have it opened by who knows it.
fn open(mut src: Src) -> io::Result<Opened> {
    let end = length(&mut src)?;
    if end == 0 {
        return Err(bad("it is empty"));
    }
    let start = tags(&mut src, end)?;
    let head = some(&mut src, start, 16)?;
    if let Some(shape) = riff::shape(&head).filter(|_| start == 0) {
        return riff::open(src, shape, end);
    }
    if aiff::is(&head) && start == 0 {
        return aiff::open(src, end);
    }
    match (head.get(..4), head.get(4..8)) {
        (Some(b"fLaC"), _) => flac::open(src, start),
        (Some(b"OggS"), _) => ogg::open(src, end),
        (Some(b"caff"), _) => caf::open(src, end),
        (_, Some(b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip")) => mp4::open(src, end),
        _ => mpeg::open(src, start, end),
    }
}

/// Where the sound begins after the tags some programs put before it, with the
/// name of the song and a picture of the cover.
pub(crate) fn tags(src: &mut Src, end: u64) -> io::Result<u64> {
    let mut at = 0;
    while at + 10 <= end {
        let b = bytes::<10>(src, at)?;
        if &b[..3] != b"ID3" || b[6..].iter().any(|b| *b > 127) {
            break;
        }
        let long = b[6..].iter().fold(0, |n, b| n << 7 | u64::from(*b));
        at += 10 + long + if b[5] & 0x10 != 0 { 10 } else { 0 };
    }
    Ok(at.min(end))
}

/// Deal samples that lie beside one another out to their channels.
fn deal(samples: &[f32], out: &mut [Vec<f32>]) {
    let count = out.len().max(1);
    match out {
        [one] => one.extend_from_slice(samples),
        all => {
            for (c, channel) in all.iter_mut().enumerate() {
                channel.extend(samples.chunks_exact(count).map(|frame| frame[c]));
            }
        }
    }
}

/// Widen `lo..hi` to take in every sample.
fn reach(samples: &[f32], lo: &mut f32, hi: &mut f32) {
    let (mut l, mut h) = (*lo, *hi);
    for s in samples {
        l = l.min(*s);
        h = h.max(*s);
    }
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
    use std::io::Cursor;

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
