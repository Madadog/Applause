//! **A finished file in the form it was asked for in**: a WAV of 16, 24 or 32
//! bits, a FLAC or an Opus, written as the sound arrives.

use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

use crate::flac_write::Flac;
use crate::{Form, Fresh, Quantizer};

/// What a file is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Wav16,
    Wav24,
    /// Every sample as it was rendered, over full scale too.
    WavFloat,
    Flac16,
    Flac24,
    /// So many thousand bits a second. Of 48 kHz and nothing else.
    Opus(u32),
}

impl Format {
    /// The ending of its name.
    pub fn ending(self) -> &'static str {
        match self {
            Format::Wav16 | Format::Wav24 | Format::WavFloat => "wav",
            Format::Flac16 | Format::Flac24 => "flac",
            Format::Opus(_) => "opus",
        }
    }

    /// Bits a second for two channels at `rate`, near enough to tell somebody
    /// how large the file will be: a FLAC is as large as what is in it makes it.
    pub fn bits_a_second(self, rate: u32) -> f64 {
        let of = |bits: f64| bits * 2.0 * f64::from(rate);
        match self {
            Format::Wav16 => of(16.0),
            Format::Wav24 => of(24.0),
            Format::WavFloat => of(32.0),
            Format::Flac16 => of(16.0 * 0.6),
            Format::Flac24 => of(24.0 * 0.7),
            Format::Opus(k) => f64::from(k) * 1000.0,
        }
    }
}

/// The one rate Opus has.
pub const OPUS_RATE: u32 = 48_000;

enum How {
    Pcm(u32, Quantizer),
    Float,
    Flac(Box<Flac>, Quantizer),
    /// All of it, since it is packed in one go.
    Opus(u32, Vec<f32>),
}

/// A file being written. There is none of its name until it is
/// [finished](Self::finish); one that was there is as it was, and one never
/// finished leaves nothing.
pub struct SoundWriter {
    file: Fresh,
    form: Form,
    how: How,
    frames: u64,
}

impl SoundWriter {
    /// Begin `path` for frames of `channels` channels at `rate`. An Opus has to
    /// be given [`OPUS_RATE`], and at most two channels.
    pub fn create(path: &Path, channels: u16, rate: u32, format: Format) -> io::Result<Self> {
        let channels = channels.max(1);
        let opus = matches!(format, Format::Opus(_));
        if opus && (rate != OPUS_RATE || channels > 2) {
            return Err(io::Error::other(
                "Opus is of 48 kHz and at most two channels",
            ));
        }
        let file = Fresh::create(path)?;
        let (bits, how) = match format {
            Format::Wav16 => (16, How::Pcm(16, Quantizer::new())),
            Format::Wav24 => (24, How::Pcm(24, Quantizer::new())),
            Format::WavFloat => (32, How::Float),
            Format::Flac16 | Format::Flac24 => {
                let bits = if format == Format::Flac24 { 24 } else { 16 };
                let flac = Box::new(Flac::new(channels, rate, bits));
                (bits as u16, How::Flac(flac, Quantizer::new()))
            }
            Format::Opus(k) => (16, How::Opus(k * 1000, Vec::new())),
        };
        let form = Form {
            channels,
            sample_rate: rate,
            bits,
        };
        let mut w = Self {
            file,
            form,
            how,
            frames: 0,
        };
        let head = w.head();
        w.file.file.write_all(&head)?;
        Ok(w)
    }

    fn head(&mut self) -> Vec<u8> {
        match &mut self.how {
            How::Flac(f, _) => f.head(),
            How::Opus(..) => Vec::new(),
            _ => self
                .form
                .head(self.frames * u64::from(self.form.frame()), true),
        }
    }

    /// Append frames, one slice per channel. The shortest slice bounds the
    /// write; a missing channel is written as silence.
    pub fn write(&mut self, channels: &[&[f32]]) -> io::Result<()> {
        let frames = channels.iter().map(|c| c.len()).min().unwrap_or(0);
        let to = &mut self.file.file;
        for i in 0..frames {
            for c in 0..usize::from(self.form.channels) {
                let s = channels.get(c).map_or(0.0, |ch| ch[i]);
                match &mut self.how {
                    How::Pcm(16, q) => to.write_all(&q.quantize(s).to_le_bytes())?,
                    How::Pcm(_, q) => to.write_all(&q.to(s, 24).to_le_bytes()[..3])?,
                    How::Float => to.write_all(&s.to_le_bytes())?,
                    How::Flac(f, q) => f.push(c, q.to(s, u32::from(self.form.bits))),
                    How::Opus(_, all) => all.push(s),
                }
            }
        }
        if let How::Flac(f, _) = &mut self.how {
            f.flush(to, false)?;
        }
        self.frames += frames as u64;
        Ok(())
    }

    /// Say how long it is and give it its name. Returns the frame count.
    pub fn finish(mut self) -> io::Result<u64> {
        match &mut self.how {
            How::Opus(bits, all) => {
                let channels = usize::from(self.form.channels);
                let packed = ruopus::try_encode_ogg_opus(all, channels, *bits)
                    .map_err(|e| io::Error::other(format!("{e:?}")))?;
                self.file.file.write_all(&packed)?;
            }
            How::Flac(f, _) => f.flush(&mut self.file.file, true)?,
            _ => {}
        }
        if !matches!(self.how, How::Opus(..)) {
            let head = self.head();
            self.file.file.seek(SeekFrom::Start(0))?;
            self.file.file.write_all(&head)?;
        }
        self.file.done()?;
        Ok(self.frames)
    }
}
