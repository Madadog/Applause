//! WAV files: written as 16-bit PCM (dithered) or 32-bit float, read from any
//! PCM or float WAV, and resampled. A FLAC is read wherever a WAV is.
//!
//! The writers either take a whole buffer, or — [`WavWriter`] — take one a
//! piece at a time, for a render too long to hold in memory before it is
//! written. The other way round, [`WavReader`] reads a header or a stretch of a
//! file without reading the rest.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

mod flac;
mod marks;
mod reader;
pub use marks::{marks, Loop, Marks};
pub use reader::{encode, WavInfo, WavReader};

/// Deterministic TPDF (triangular) dither + rounding quantizer for 16-bit output.
/// Adds ±1 LSB of triangular noise before rounding so quantization error is
/// decorrelated from the signal — the standard treatment for a 16-bit mixdown.
/// Deterministic (seeded xorshift) so renders are reproducible.
struct Quantizer {
    state: u32,
}
impl Quantizer {
    fn new() -> Self {
        Self { state: 0x1234_5678 }
    }
    fn uniform(&mut self) -> f32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x as f32 / u32::MAX as f32 - 0.5 // [-0.5, 0.5)
    }
    fn quantize(&mut self, s: f32) -> i16 {
        let tpdf = self.uniform() + self.uniform(); // [-1, 1) triangular = 1 LSB
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32 + tpdf).round();
        v.clamp(i16::MIN as f32, i16::MAX as f32) as i16
    }
}

pub fn write(path: &Path, samples: &[f32], sample_rate: u32) -> io::Result<()> {
    let block_align = 2u32; // mono, 16-bit
    let data_len = samples.len() as u32 * block_align;
    // Ensure the destination dir exists — recordings target a per-session scratch dir that is
    // created lazily on the first take (so a session that never records leaves nothing behind).
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut f = BufWriter::new(File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    f.write_all(&1u16.to_le_bytes())?; // format = PCM
    f.write_all(&1u16.to_le_bytes())?; // channels = mono
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&(sample_rate * block_align).to_le_bytes())?; // byte rate
    f.write_all(&(block_align as u16).to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    let mut q = Quantizer::new();
    for &s in samples {
        f.write_all(&q.quantize(s).to_le_bytes())?;
    }
    f.flush()
}

/// Write an interleaved 16-bit **stereo** PCM WAV from separate L/R channels.
///
/// `l` and `r` should be the same length; the shorter bounds the write (extra
/// samples in the longer channel are dropped) so a caller needn't pre-pad. This
/// is the offline-mixdown sink.
pub fn write_stereo(path: &Path, l: &[f32], r: &[f32], sample_rate: u32) -> io::Result<()> {
    let frames = l.len().min(r.len()) as u32;
    let block_align = 4u32; // stereo, 16-bit (2 ch * 2 bytes)
    let data_len = frames * block_align;
    let mut f = BufWriter::new(File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    f.write_all(&1u16.to_le_bytes())?; // format = PCM
    f.write_all(&2u16.to_le_bytes())?; // channels = stereo
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&(sample_rate * block_align).to_le_bytes())?; // byte rate
    f.write_all(&(block_align as u16).to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    let mut q = Quantizer::new();
    for i in 0..frames as usize {
        f.write_all(&q.quantize(l[i]).to_le_bytes())?;
        f.write_all(&q.quantize(r[i]).to_le_bytes())?;
    }
    f.flush()
}

/// Write an interleaved **32-bit float** stereo WAV — a mixdown at the
/// precision it was rendered at.
///
/// The counterpart to [`write_stereo`], and the one to reach for when the file
/// is going somewhere else to be worked on rather than listened to: no dither,
/// no quantization, no clipping at ±1 (a float file may legitimately hold a mix
/// that peaks above unity, and squashing that here would silently destroy
/// headroom the next stage was going to use).
pub fn write_stereo_f32(path: &Path, l: &[f32], r: &[f32], sample_rate: u32) -> io::Result<()> {
    let frames = l.len().min(r.len()) as u32;
    let block_align = 8u32; // stereo, 32-bit float (2 ch * 4 bytes)
    let data_len = frames * block_align;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut f = BufWriter::new(File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    f.write_all(&3u16.to_le_bytes())?; // format = IEEE float
    f.write_all(&2u16.to_le_bytes())?; // channels = stereo
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&(sample_rate * block_align).to_le_bytes())?; // byte rate
    f.write_all(&(block_align as u16).to_le_bytes())?;
    f.write_all(&32u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for i in 0..frames as usize {
        f.write_all(&l[i].to_le_bytes())?;
        f.write_all(&r[i].to_le_bytes())?;
    }
    f.flush()
}

/// A **32-bit float** WAV of any channel count, written as it arrives.
///
/// The header is written with placeholder sizes and corrected by
/// [`finish`](Self::finish), so a writer dropped without finishing leaves a
/// file whose header says it is empty rather than one that lies about its
/// length.
pub struct WavWriter {
    file: BufWriter<File>,
    path: PathBuf,
    channels: u16,
    frames: u64,
}

impl WavWriter {
    /// Create `path` (and its directory), ready for frames of `channels`
    /// channels at `sample_rate`.
    pub fn create(path: &Path, channels: u16, sample_rate: u32) -> io::Result<Self> {
        let channels = channels.max(1);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let block_align = u32::from(channels) * 4;
        let mut f = BufWriter::new(File::create(path)?);
        f.write_all(b"RIFF")?;
        f.write_all(&36u32.to_le_bytes())?; // patched by `finish`
        f.write_all(b"WAVE")?;
        f.write_all(b"fmt ")?;
        f.write_all(&16u32.to_le_bytes())?;
        f.write_all(&3u16.to_le_bytes())?; // format = IEEE float
        f.write_all(&channels.to_le_bytes())?;
        f.write_all(&sample_rate.to_le_bytes())?;
        f.write_all(&(sample_rate * block_align).to_le_bytes())?;
        f.write_all(&(block_align as u16).to_le_bytes())?;
        f.write_all(&32u16.to_le_bytes())?;
        f.write_all(b"data")?;
        f.write_all(&0u32.to_le_bytes())?; // patched by `finish`
        Ok(Self {
            file: f,
            path: path.to_path_buf(),
            channels,
            frames: 0,
        })
    }

    /// Append frames, one slice per channel. The shortest slice bounds the
    /// write; a missing channel is written as silence.
    pub fn write(&mut self, channels: &[&[f32]]) -> io::Result<()> {
        let frames = channels.iter().map(|c| c.len()).min().unwrap_or(0);
        for i in 0..frames {
            for c in 0..usize::from(self.channels) {
                let s = channels.get(c).map_or(0.0, |ch| ch[i]);
                self.file.write_all(&s.to_le_bytes())?;
            }
        }
        self.frames += frames as u64;
        Ok(())
    }

    /// Correct the header's sizes and close the file. Returns the frame count.
    pub fn finish(mut self) -> io::Result<u64> {
        let data = self.frames * u64::from(self.channels) * 4;
        let data = u32::try_from(data).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is past the 4 GB a WAV can hold", self.path.display()),
            )
        })?;
        self.file.seek(SeekFrom::Start(4))?;
        self.file.write_all(&(36 + data).to_le_bytes())?;
        self.file.seek(SeekFrom::Start(40))?;
        self.file.write_all(&data.to_le_bytes())?;
        self.file.flush()?;
        Ok(self.frames)
    }
}

/// Write a whole buffer as a **32-bit float** WAV of any channel count, one
/// slice per channel.
pub fn write_f32(path: &Path, channels: &[&[f32]], sample_rate: u32) -> io::Result<()> {
    let mut w = WavWriter::create(path, channels.len() as u16, sample_rate)?;
    w.write(channels)?;
    w.finish().map(|_| ())
}

/// Read an arbitrary PCM/float WAV as `f32` **per channel**, with its native
/// sample rate.
///
/// Walks the RIFF chunk list (not just our canonical 44-byte header) and handles
/// 16/24/32-bit integer and 32/64-bit IEEE-float `data` at any channel count.
/// Channels come back deinterleaved — one `Vec` each, all the same length — which
/// is the shape a channel-counted source wants and the shape that makes a stereo
/// file stay stereo. A FLAC is read too. Use [`read_mono`] for the down-mix, and [`resample`] to
/// reach the engine's rate.
pub fn read_channels(path: &Path) -> io::Result<(Vec<Vec<f32>>, u32)> {
    let buf = std::fs::read(path)?;
    let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
    if buf.starts_with(b"fLaC") {
        return flac::channels(&buf[..]);
    }
    if buf.len() < 12 || &buf[0..4] != b"RIFF" || &buf[8..12] != b"WAVE" {
        return Err(bad("not a WAV file"));
    }
    let u16le = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32le = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);

    // Walk chunks (id[4] + size[4] + payload, payload padded to even length).
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<(usize, usize)> = None;
    let mut i = 12;
    while i + 8 <= buf.len() {
        let id = &buf[i..i + 4];
        let size = u32le(&buf, i + 4) as usize;
        let body = i + 8;
        let end = (body + size).min(buf.len());
        // `size`/the file can lie or be truncated — bound the fmt reads (up to
        // body+16) against the actual buffer so a malformed file errors, not panics.
        if id == b"fmt " && size >= 16 && body + 16 <= buf.len() {
            // format, channels, sample_rate, bits_per_sample; and where the
            // format is "extensible", what it is comes further on.
            let extended = size >= 26 && body + 26 <= buf.len();
            fmt = Some((
                match u16le(&buf, body) {
                    0xfffe if extended => u16le(&buf, body + 24),
                    tag => tag,
                },
                u16le(&buf, body + 2),
                u32le(&buf, body + 4),
                u16le(&buf, body + 14),
            ));
        } else if id == b"data" {
            data = Some((body, end));
        }
        i = body + size + (size & 1); // pad byte for odd sizes
    }
    let (format, channels, sample_rate, bits) = fmt.ok_or_else(|| bad("WAV missing fmt chunk"))?;
    let (ds, de) = data.ok_or_else(|| bad("WAV missing data chunk"))?;
    let ch = (channels as usize).max(1);
    let bytes = (bits as usize / 8).max(1);
    let frame = bytes * ch;
    if frame == 0 {
        return Err(bad("WAV has zero-width frames"));
    }
    let n_frames = (de - ds) / frame;

    // Decode one sample to f32 by format+bit-depth.
    let decode = |o: usize| -> f32 {
        match (format, bits) {
            (3, 32) => f32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]),
            (3, 64) => f64::from_le_bytes([
                buf[o],
                buf[o + 1],
                buf[o + 2],
                buf[o + 3],
                buf[o + 4],
                buf[o + 5],
                buf[o + 6],
                buf[o + 7],
            ]) as f32,
            (_, 8) => (f32::from(buf[o]) - 128.0) / 128.0,
            (_, 16) => i16::from_le_bytes([buf[o], buf[o + 1]]) as f32 / 32768.0,
            (_, 24) => {
                let v = (buf[o] as i32) | ((buf[o + 1] as i32) << 8) | ((buf[o + 2] as i32) << 16);
                let v = (v << 8) >> 8; // sign-extend 24→32
                v as f32 / 8_388_608.0
            }
            (_, 32) => {
                i32::from_le_bytes([buf[o], buf[o + 1], buf[o + 2], buf[o + 3]]) as f32
                    / 2_147_483_648.0
            }
            _ => 0.0,
        }
    };

    let mut out = vec![Vec::with_capacity(n_frames); ch];
    for f in 0..n_frames {
        let base = ds + f * frame;
        for (c, channel) in out.iter_mut().enumerate() {
            channel.push(decode(base + c * bytes));
        }
    }
    Ok((out, sample_rate))
}

/// Read a WAV **down-mixed to mono**, averaging its channels.
///
/// For callers that genuinely want one channel — a waveform overview, a
/// metronome click, an import into a mono take. Anything that should keep a
/// stereo file's sides reads it with [`read_channels`].
pub fn read_mono(path: &Path) -> io::Result<(Vec<f32>, u32)> {
    let (channels, sample_rate) = read_channels(path)?;
    let frames = channels.first().map_or(0, Vec::len);
    let n = channels.len().max(1) as f32;
    let mono = (0..frames)
        .map(|f| channels.iter().map(|c| c[f]).sum::<f32>() / n)
        .collect();
    Ok((mono, sample_rate))
}

/// Linearly resample mono `samples` from `from_sr` to `to_sr`. Cheap (good enough
/// for importing assets recorded at a different rate); a no-op when the rates match.
pub fn resample(samples: &[f32], from_sr: u32, to_sr: u32) -> Vec<f32> {
    if from_sr == to_sr || from_sr == 0 || to_sr == 0 || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = to_sr as f64 / from_sr as f64;
    let out_len = ((samples.len() as f64) * ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f64 / ratio;
        let i0 = src.floor() as usize;
        let frac = (src - i0 as f64) as f32;
        let a = samples[i0.min(samples.len() - 1)];
        let b = samples[(i0 + 1).min(samples.len() - 1)];
        out.push(a + (b - a) * frac);
    }
    out
}

/// [`resample`] with the top octave left as loud as it was and nothing folded
/// back: some fifty multiplications a sample rather than two.
pub fn resample_whole(samples: &[f32], from_sr: u32, to_sr: u32) -> Vec<f32> {
    if from_sr == to_sr || from_sr == 0 || to_sr == 0 || samples.is_empty() {
        return samples.to_vec();
    }
    let shared = {
        let (mut a, mut b) = (from_sr, to_sr);
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    // Every sample out falls on one of `phases` places between two samples in.
    let (step, phases) = (u64::from(from_sr / shared), u64::from(to_sr / shared));
    // The octave is cut just under the lower of the two limits.
    let cut = 0.92 * (f64::from(to_sr) / f64::from(from_sr)).min(1.0);
    let reach = (24.0 / cut).ceil() as i64;
    let width = 2 * reach as usize;
    let mut taps = Vec::with_capacity(phases as usize * width);
    for p in 0..phases {
        let between = p as f64 / phases as f64;
        let at = taps.len();
        for k in 0..width as i64 {
            let x = (k - reach + 1) as f64 - between;
            let (turn, w) = (std::f64::consts::PI * x * cut, x / reach as f64);
            let sinc = if turn.abs() < 1e-9 {
                1.0
            } else {
                turn.sin() / turn
            };
            // Blackman's, over the whole width.
            let w = std::f64::consts::PI * w.clamp(-1.0, 1.0);
            taps.push(sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos()));
        }
        // As loud as it was at every place, not only on the whole.
        let sum: f64 = taps[at..].iter().sum();
        taps[at..].iter_mut().for_each(|t| *t /= sum);
    }
    let taps: Vec<f32> = taps.into_iter().map(|t| t as f32).collect();
    let out = (samples.len() as u64 * phases).div_ceil(step);
    (0..out)
        .map(|i| {
            let (whole, p) = (i * step / phases, (i * step % phases) as usize);
            let first = whole as i64 - reach + 1;
            let taps = &taps[p * width..(p + 1) * width];
            let skip = (-first).clamp(0, width as i64) as usize;
            let from = (first + skip as i64) as usize;
            let there = samples.get(from..).unwrap_or(&[]);
            taps[skip..].iter().zip(there).map(|(t, s)| t * s).sum()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a tone of `hz` at `from` is at `to`, at `heard` hertz.
    fn through(hz: f64, from: u32, to: u32, heard: f64) -> f64 {
        let tone = |i: usize| (std::f64::consts::TAU * hz * i as f64 / f64::from(from)).sin();
        let s: Vec<f32> = (0..from as usize).map(|i| tone(i) as f32).collect();
        let out = resample_whole(&s, from, to);
        assert!(out.len().abs_diff(to as usize) < 2);
        let mid = &out[out.len() / 4..out.len() * 3 / 4];
        let turn = |i: usize| std::f64::consts::TAU * heard * i as f64 / f64::from(to);
        let part = |f: fn(f64) -> f64| -> f64 {
            let each = mid.iter().enumerate();
            each.map(|(i, s)| f64::from(*s) * f(turn(i))).sum::<f64>() * 2.0 / mid.len() as f64
        };
        part(f64::sin).hypot(part(f64::cos))
    }

    #[test]
    fn the_whole_of_it_is_resampled_and_nothing_else() {
        for (from, to) in [(44_100, 48_000), (48_000, 44_100), (96_000, 48_000)] {
            for hz in [100.0, 5_000.0, 16_000.0] {
                let got = through(hz, from, to, hz);
                assert!((got - 1.0).abs() < 0.02, "{hz} Hz, {from} to {to}: {got}");
            }
        }
        // What has no place at the new rate is gone, not folded back.
        let got = through(30_000.0, 96_000, 48_000, 18_000.0);
        assert!(got < 1e-3, "{got}");
        assert_eq!(resample_whole(&[1.0; 4], 48_000, 48_000), [1.0; 4]);
        assert!(resample_whole(&[], 44_100, 48_000).is_empty());
    }

    /// `name` in a folder of this test's own, removed as its thread ends.
    fn temp(name: &str) -> std::path::PathBuf {
        thread_local! {
            static ROOT: tempfile::TempDir = tempfile::Builder::new()
                .prefix("applause-audio-file-")
                .tempdir()
                .expect("a scratch folder");
        }
        ROOT.with(|root| root.path().join(name))
    }

    #[test]
    fn a_streamed_float_wav_reads_back_exactly() {
        // Three channels, written in two pieces: what comes back is the samples,
        // bit for bit, and the header agrees with the data that followed it.
        let path = temp("streamed.wav");
        let (a, b, c) = (
            vec![0.5f32, -1.5, 0.25],
            vec![0.0f32, 1.0, -0.125],
            vec![2.0f32; 3],
        );
        let mut w = WavWriter::create(&path, 3, 44_100).unwrap();
        w.write(&[&a[..1], &b[..1], &c[..1]]).unwrap();
        w.write(&[&a[1..], &b[1..], &c[1..]]).unwrap();
        assert_eq!(w.finish().unwrap(), 3);

        let (channels, rate) = read_channels(&path).unwrap();
        assert_eq!(rate, 44_100);
        assert_eq!(channels, vec![a, b, c], "float is lossless, past unity too");
    }

    #[test]
    fn a_whole_buffer_writes_the_same_file() {
        let path = temp("whole.wav");
        write_f32(&path, &[&[0.1, 0.2], &[0.3, 0.4]], 48_000).unwrap();
        let (channels, _) = read_channels(&path).unwrap();
        assert_eq!(channels, vec![vec![0.1, 0.2], vec![0.3, 0.4]]);
    }

    #[test]
    fn write_creates_a_missing_parent_dir() {
        // Recordings target a per-session scratch dir created lazily on the first take, so
        // write() must make the parent (File::create alone would ENOENT on a missing dir).
        let dir = temp("mkparent").join("nested");
        let path = dir.join("rec0001.wav");
        assert!(!dir.exists(), "parent does not exist yet");
        write(&path, &[0.0f32, 0.5, -0.5], 48_000).expect("write creates the dir + file");
        assert!(
            path.exists(),
            "the WAV was written into the freshly-created dir"
        );
    }

    #[test]
    fn write_stereo_emits_a_valid_interleaved_header() {
        let l = vec![1.0f32, 0.5, -1.0, 0.0];
        let r = vec![-1.0f32, -0.5, 1.0, 0.25];
        let path = temp("stereo-test.wav");
        let _ = std::fs::remove_file(&path);
        write_stereo(&path, &l, &r, 44_100).expect("write");

        let bytes = std::fs::read(&path).expect("read back");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        // channels (offset 22) == 2, sample rate (24) == 44100, bits (34) == 16.
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), 2, "stereo");
        assert_eq!(
            u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            44_100
        );
        assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 16, "16-bit");
        // data chunk size = 4 frames * 4 bytes/frame = 16.
        assert_eq!(
            u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]),
            16
        );
        assert_eq!(bytes.len(), 44 + 16);

        // first interleaved frame: L=+full, R=-full.
        let l0 = i16::from_le_bytes([bytes[44], bytes[45]]);
        let r0 = i16::from_le_bytes([bytes[46], bytes[47]]);
        assert!(
            l0 > 32_000 && r0 < -32_000,
            "L/R interleaved correctly: {l0} {r0}"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_downmixes_a_stereo_file_to_mono() {
        // write a stereo file, read it back down-mixed to mono.
        let l = vec![0.6f32, -0.4, 0.2, 0.0];
        let r = vec![0.2f32, -0.8, 0.6, 0.5];
        let path = temp("read-stereo.wav");
        let _ = std::fs::remove_file(&path);
        write_stereo(&path, &l, &r, 44_100).expect("write");
        let (mono, sr) = read_mono(&path).expect("read");
        assert_eq!(sr, 44_100);
        assert_eq!(mono.len(), 4, "one mono frame per stereo frame");
        // frame 0 averaged: (0.6 + 0.2)/2 = 0.4 (within 16-bit dither tolerance).
        assert!(
            (mono[0] - 0.4).abs() < 0.01,
            "down-mix averages channels, got {}",
            mono[0]
        );
        let _ = std::fs::remove_file(&path);
    }

    /// The read that a channel-counted engine wants: a stereo file stays stereo.
    /// Averaging is now something a caller *asks for* rather than the only thing
    /// on offer — which is what stops a stereo take arriving in mono because
    /// nobody noticed the loader did that.
    #[test]
    fn read_channels_keeps_the_sides_apart() {
        let l = vec![0.6f32, -0.4, 0.2, 0.0];
        let r = vec![-0.6f32, 0.4, -0.2, 0.0];
        let path = temp("read-channels.wav");
        let _ = std::fs::remove_file(&path);
        write_stereo(&path, &l, &r, 48_000).expect("write");

        let (channels, sr) = read_channels(&path).expect("read");
        assert_eq!(sr, 48_000);
        assert_eq!(channels.len(), 2, "two channels in, two channels out");
        assert_eq!(channels[0].len(), 4);
        assert!(
            (channels[0][0] - 0.6).abs() < 0.01,
            "left: {}",
            channels[0][0]
        );
        assert!(
            (channels[1][0] + 0.6).abs() < 0.01,
            "right: {}",
            channels[1][0]
        );
        // The down-mix of this pair is silence, which is exactly what would have
        // been read before and exactly the audio that would have gone missing.
        let (mono, _) = read_mono(&path).expect("read mono");
        assert!(
            mono[0].abs() < 0.01,
            "the mono read cancels it: {}",
            mono[0]
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_handles_32bit_float_data() {
        // hand-build a minimal IEEE-float mono WAV and read it.
        let samples = [0.25f32, -0.5, 0.75, -1.0];
        let mut b = Vec::new();
        let data_len = (samples.len() * 4) as u32;
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data_len).to_le_bytes());
        b.extend_from_slice(b"WAVE");
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
        b.extend_from_slice(&1u16.to_le_bytes()); // mono
        b.extend_from_slice(&48_000u32.to_le_bytes());
        b.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
        b.extend_from_slice(&4u16.to_le_bytes());
        b.extend_from_slice(&32u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            b.extend_from_slice(&s.to_le_bytes());
        }
        let path = temp("float.wav");
        std::fs::write(&path, &b).unwrap();
        let (got, sr) = read_mono(&path).expect("read float wav");
        assert_eq!(sr, 48_000);
        assert_eq!(got.len(), 4);
        assert!(
            (got[2] - 0.75).abs() < 1e-6,
            "float samples read exactly, got {}",
            got[2]
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn read_errors_not_panics_on_a_truncated_fmt_chunk() {
        // RIFF/WAVE + a `fmt ` header claiming size 16 but with NO payload (EOF).
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(b"WAVE");
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&16u32.to_le_bytes()); // lies: claims 16 bytes follow
        let path = temp("trunc.wav");
        std::fs::write(&path, &b).unwrap();
        assert!(
            read_mono(&path).is_err(),
            "a truncated fmt chunk is a clean error, not a panic"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn resample_changes_length_by_the_rate_ratio() {
        let s = vec![0.0f32; 1000];
        let up = resample(&s, 44_100, 48_000);
        assert!(
            (up.len() as i64 - 1088).abs() <= 1,
            "upsample ~ ratio, got {}",
            up.len()
        );
        let same = resample(&s, 48_000, 48_000);
        assert_eq!(same.len(), 1000, "matching rates are a no-op");
    }

    #[test]
    fn write_stereo_truncates_to_the_shorter_channel() {
        let l = vec![0.1f32; 10];
        let r = vec![0.1f32; 3];
        let path = temp("stereo-trunc.wav");
        let _ = std::fs::remove_file(&path);
        write_stereo(&path, &l, &r, 48_000).expect("write");
        let meta = std::fs::metadata(&path).expect("exists");
        assert_eq!(
            meta.len(),
            44 + 3 * 4,
            "bounded by the shorter (3-frame) channel"
        );
        let _ = std::fs::remove_file(&path);
    }
}
