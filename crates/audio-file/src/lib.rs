//! Sound files: written as WAV, of 16 or 24 bits (dithered) or 32-bit float, as FLAC
//! or as MP3 or Opus ([`SoundWriter`]), read from those and from most others there are
//! ([`Kind`]), and resampled.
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
use std::sync::atomic::{AtomicU64, Ordering};

mod about;
mod adpcm;
mod aiff;
mod caf;
mod exact;
mod flac;
mod flac_write;
mod kind;
mod marks;
mod mp4;
mod mp3_write;
mod mpeg;
mod ogg;
mod packed;
pub mod rate;
mod reader;
mod riff;
pub mod soundfont;
mod source;
mod stored;
mod table;
mod write;
pub use about::{About, Chapter, Cover};
pub use kind::{is_sound, Kind, ENDINGS, KINDS};
pub use marks::{marks, Loop, Marks};
pub use reader::{encode, Codec, WavInfo, WavReader};
pub use source::Source;
pub use write::{Format, SoundWriter, OPUS_RATE};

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
    /// The same for `bits` of them, 16 or 24.
    fn to(&mut self, s: f32, bits: u32) -> i32 {
        if bits == 16 {
            return i32::from(self.quantize(s));
        }
        let tpdf = f64::from(self.uniform() + self.uniform());
        let full = f64::from((1i32 << (bits - 1)) - 1);
        let v = (f64::from(s.clamp(-1.0, 1.0)) * full + tpdf).round();
        v.clamp(-full - 1.0, full) as i32
    }
    fn quantize(&mut self, s: f32) -> i16 {
        let tpdf = self.uniform() + self.uniform(); // [-1, 1) triangular = 1 LSB
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32 + tpdf).round();
        v.clamp(i16::MIN as f32, i16::MAX as f32) as i16
    }
}

/// A file being written under another name, beside the one that it is for. That
/// one is as it was until all of it is there, and if it never is, stays so.
struct Fresh {
    file: BufWriter<File>,
    /// `None` where there is something that is not a file, like a pipe: written
    /// to as it is.
    under: Option<PathBuf>,
    path: PathBuf,
}

impl Fresh {
    fn create(path: &Path) -> io::Result<Self> {
        // Recordings go to a folder that is there from the first take on.
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Of a link, what it leads to.
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let plain = std::fs::metadata(&path).map_or(true, |m| m.is_file());
        let under = plain.then(|| {
            static COUNT: AtomicU64 = AtomicU64::new(0);
            let mut name = path.clone().into_os_string();
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            name.push(format!(".writing-{}-{n}", std::process::id()));
            PathBuf::from(name)
        });
        Ok(Self {
            file: BufWriter::new(File::create(under.as_ref().unwrap_or(&path))?),
            under,
            path,
        })
    }

    fn done(mut self) -> io::Result<()> {
        self.file.flush()?;
        match &self.under {
            Some(under) => std::fs::rename(under, &self.path)?,
            None => return Ok(()),
        }
        self.under = None;
        Ok(())
    }
}

impl Drop for Fresh {
    fn drop(&mut self) {
        if let Some(under) = &self.under {
            let _ = std::fs::remove_file(under);
        }
    }
}

/// How the samples of a WAV are written.
#[derive(Clone, Copy)]
struct Form {
    channels: u16,
    sample_rate: u32,
    /// 16 or 24 for whole numbers, 32 for float.
    bits: u16,
}

/// As long as the piece an RF64 has its true lengths in, and passed over by
/// whatever reads the file until it is one.
const LENGTHS: usize = 28;

impl Form {
    fn frame(self) -> u32 {
        u32::from(self.channels) * u32::from(self.bits / 8)
    }

    /// What comes before `data` bytes of samples. Past the four gigabytes that a
    /// WAV can say it holds, or if there is to be `room` to say so later, there
    /// is a piece for the true lengths: then it is an RF64, which is read by
    /// most of what is made to read files that long.
    fn head(self, data: u64, room: bool) -> Vec<u8> {
        self.head_and(data, room, 0)
    }

    /// And with so many bytes of something else after the sound.
    fn head_and(self, data: u64, room: bool, after: u64) -> Vec<u8> {
        let size = |room: bool| {
            36 + data + after + if room { 8 + LENGTHS as u64 } else { 0 }
        };
        let long = u32::try_from(size(room)).is_err();
        let room = room || long;
        let short = |n: u64| match long {
            true => u32::MAX,
            false => n as u32,
        };
        let mut h = Vec::new();
        h.extend(if long { b"RF64" } else { b"RIFF" });
        h.extend(short(size(room)).to_le_bytes());
        h.extend(b"WAVE");
        if room {
            h.extend(if long { b"ds64" } else { b"JUNK" });
            h.extend((LENGTHS as u32).to_le_bytes());
            let frames = data / u64::from(self.frame());
            for n in [size(room), data, frames] {
                h.extend(if long { n } else { 0 }.to_le_bytes());
            }
            h.extend(0u32.to_le_bytes()); // of no other pieces
        }
        h.extend(b"fmt ");
        h.extend(16u32.to_le_bytes()); // how long this piece is
        h.extend(if self.bits == 32 { 3u16 } else { 1 }.to_le_bytes());
        h.extend(self.channels.to_le_bytes());
        h.extend(self.sample_rate.to_le_bytes());
        let second = self.sample_rate.saturating_mul(self.frame());
        h.extend(second.to_le_bytes());
        h.extend((self.frame() as u16).to_le_bytes());
        h.extend(self.bits.to_le_bytes());
        h.extend(b"data");
        h.extend(short(data).to_le_bytes());
        h
    }
}

pub fn write(path: &Path, samples: &[f32], sample_rate: u32) -> io::Result<()> {
    let form = Form {
        channels: 1,
        sample_rate,
        bits: 16,
    };
    let mut f = Fresh::create(path)?;
    let data = samples.len() as u64 * u64::from(form.frame());
    f.file.write_all(&form.head(data, false))?;
    let mut q = Quantizer::new();
    for &s in samples {
        f.file.write_all(&q.quantize(s).to_le_bytes())?;
    }
    f.done()
}

/// Write an interleaved 16-bit **stereo** PCM WAV from separate L/R channels.
///
/// `l` and `r` should be the same length; the shorter bounds the write (extra
/// samples in the longer channel are dropped) so a caller needn't pre-pad. This
/// is the offline-mixdown sink.
pub fn write_stereo(path: &Path, l: &[f32], r: &[f32], sample_rate: u32) -> io::Result<()> {
    let form = Form {
        channels: 2,
        sample_rate,
        bits: 16,
    };
    let mut f = Fresh::create(path)?;
    let data = l.len().min(r.len()) as u64 * u64::from(form.frame());
    f.file.write_all(&form.head(data, false))?;
    let mut q = Quantizer::new();
    for (l, r) in l.iter().zip(r) {
        f.file.write_all(&q.quantize(*l).to_le_bytes())?;
        f.file.write_all(&q.quantize(*r).to_le_bytes())?;
    }
    f.done()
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
    let form = Form {
        channels: 2,
        sample_rate,
        bits: 32,
    };
    let mut f = Fresh::create(path)?;
    let data = l.len().min(r.len()) as u64 * u64::from(form.frame());
    f.file.write_all(&form.head(data, false))?;
    for (l, r) in l.iter().zip(r) {
        f.file.write_all(&l.to_le_bytes())?;
        f.file.write_all(&r.to_le_bytes())?;
    }
    f.done()
}

/// A **32-bit float** WAV of any channel count, written as it arrives.
///
/// There is no file of its name until it is [finished](Self::finish); one that
/// was there is as it was, and one never finished leaves nothing.
pub struct WavWriter {
    file: Fresh,
    form: Form,
    frames: u64,
}

impl WavWriter {
    /// Begin `path` (and make its directory), ready for frames of `channels`
    /// channels at `sample_rate`.
    pub fn create(path: &Path, channels: u16, sample_rate: u32) -> io::Result<Self> {
        let form = Form {
            channels: channels.max(1),
            sample_rate,
            bits: 32,
        };
        let mut file = Fresh::create(path)?;
        // Written again by `finish`, which knows how long it is.
        file.file.write_all(&form.head(0, true))?;
        Ok(Self {
            file,
            form,
            frames: 0,
        })
    }

    /// Append frames, one slice per channel. The shortest slice bounds the
    /// write; a missing channel is written as silence.
    pub fn write(&mut self, channels: &[&[f32]]) -> io::Result<()> {
        let frames = channels.iter().map(|c| c.len()).min().unwrap_or(0);
        for i in 0..frames {
            for c in 0..usize::from(self.form.channels) {
                let s = channels.get(c).map_or(0.0, |ch| ch[i]);
                self.file.file.write_all(&s.to_le_bytes())?;
            }
        }
        self.frames += frames as u64;
        Ok(())
    }

    /// Say how long it is and give it its name. Returns the frame count.
    pub fn finish(mut self) -> io::Result<u64> {
        let data = self.frames * u64::from(self.form.frame());
        self.file.file.seek(SeekFrom::Start(0))?;
        self.file.file.write_all(&self.form.head(data, true))?;
        self.file.done()?;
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

/// The most samples, over all channels, that are read of one file: three hours
/// of stereo. A few packed bytes can come to any number of them.
const MOST: u64 = 1 << 30;

/// Read a sound of any [`Kind`] as `f32` **per channel**, with its native
/// sample rate.
///
/// Channels come back deinterleaved, one `Vec` each, all the same length, which
/// is the shape a channel-counted source wants and the shape that makes a
/// stereo file stay stereo. Use [`read_mono`] for the down-mix, and
/// [`resample`] to reach the engine's rate.
pub fn read_channels(path: &Path) -> io::Result<(Vec<Vec<f32>>, u32)> {
    let mut file = WavReader::open(path)?;
    let info = file.info();
    let most = match info.codec {
        // The file is as long as they are.
        Codec::Plain | Codec::ALaw | Codec::MuLaw => u64::MAX,
        _ => MOST / u64::from(info.channels),
    };
    let channels = file.read(0, info.frames.min(most) as usize)?;
    Ok((channels, info.sample_rate))
}

/// Read a sound **down-mixed to mono**, averaging its channels.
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

/// Mono `samples` from `from_sr` as they would have been at `to_sr`: as loud up
/// to nine tenths of what the lower rate has room for, and nothing folded back
/// ([`rate`]). A no-op when the rates match.
pub fn resample(samples: &[f32], from_sr: u32, to_sr: u32) -> Vec<f32> {
    rate::to_rate(samples, from_sr, to_sr)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_file_is_as_it_was_until_the_new_one_is_whole() {
        let path = temp("over/kept.wav");
        write(&path, &[0.5; 10], 48_000).unwrap();
        let had = std::fs::read(&path).unwrap();
        let mut w = WavWriter::create(&path, 1, 48_000).unwrap();
        w.write(&[&[0.1; 9]]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), had);
        drop(w);
        assert_eq!(std::fs::read(&path).unwrap(), had);
        let folder = std::fs::read_dir(path.parent().unwrap()).unwrap();
        assert_eq!(folder.count(), 1, "nothing is left beside it");
    }

    #[test]
    fn one_past_four_gigabytes_says_how_long_it_is() {
        let form = Form {
            channels: 2,
            sample_rate: 48_000,
            bits: 32,
        };
        let frames = 700_000_000u64; // four hours
        let data = frames * 8;
        assert_eq!(form.head(0, true).len(), form.head(data, true).len());
        let path = temp("long.wav");
        let mut f = File::create(&path).unwrap();
        f.write_all(&form.head(data, true)).unwrap();
        // A hole, which takes no room on the disk, and a last frame.
        let head = form.head(data, true).len() as u64;
        f.seek(SeekFrom::Start(head + data - 8)).unwrap();
        f.write_all(&0.25f32.to_le_bytes()).unwrap();
        f.write_all(&(-0.5f32).to_le_bytes()).unwrap();
        drop(f);
        let mut r = WavReader::open(&path).unwrap();
        assert_eq!(r.info().frames, frames);
        let last = r.read(frames - 1, 1).unwrap();
        assert_eq!(last, [[0.25], [-0.5]]);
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
