//! **A finished file in the form it was asked for in**: a WAV of 16, 24 or 32
//! bits, a FLAC, an MP3 or an Opus, written as the sound arrives.

use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

use crate::flac_write::Flac;
use crate::mp3_write::{self, Mp3};
use crate::{About, Form, Fresh, Quantizer};

/// What a file is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Wav16,
    Wav24,
    /// Every sample as it was rendered, over full scale too.
    WavFloat,
    Flac16,
    Flac24,
    /// So many thousand bits a second. Of 44.1 or 48 kHz and two channels.
    Mp3(u32),
    /// So many thousand bits a second. Of 48 kHz and nothing else.
    Opus(u32),
}

impl Format {
    /// The ending of its name.
    pub fn ending(self) -> &'static str {
        match self {
            Format::Wav16 | Format::Wav24 | Format::WavFloat => "wav",
            Format::Flac16 | Format::Flac24 => "flac",
            Format::Mp3(_) => "mp3",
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
            Format::Mp3(k) | Format::Opus(k) => f64::from(k) * 1000.0,
        }
    }
}

impl Format {
    /// The rate a file of this kind has where `rate` was wanted: an Opus and an MP3 are not
    /// to be had at every one.
    pub fn rate(self, rate: u32) -> u32 {
        match self {
            Format::Opus(_) => OPUS_RATE,
            // The one that goes into it evenly, for what is twice or four times that.
            Format::Mp3(_) if rate % 11_025 == 0 => 44_100,
            Format::Mp3(_) => 48_000,
            _ => rate,
        }
    }
}

/// The one rate Opus has.
pub const OPUS_RATE: u32 = 48_000;

enum How {
    Pcm(u32, Quantizer),
    Float,
    Flac(Box<Flac>, Quantizer),
    Mp3(Box<Mp3>),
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
    about: About,
}

impl SoundWriter {
    /// Begin `path` for frames of `channels` channels at `rate`. An Opus has to
    /// be given [`OPUS_RATE`], and at most two channels; an MP3 one of its two rates
    /// ([`Format::rate`]), and two.
    pub fn create(path: &Path, channels: u16, rate: u32, format: Format) -> io::Result<Self> {
        Self::create_about(path, channels, rate, format, About::default())
    }

    /// The same, saying what it is.
    pub fn create_about(
        path: &Path,
        channels: u16,
        rate: u32,
        format: Format,
        about: About,
    ) -> io::Result<Self> {
        let channels = channels.max(1);
        let opus = matches!(format, Format::Opus(_));
        if opus && (rate != OPUS_RATE || channels > 2) {
            return Err(io::Error::other(
                "Opus is of 48 kHz and at most two channels",
            ));
        }
        if matches!(format, Format::Mp3(_)) && (!mp3_write::is_rate(rate) || channels != 2) {
            return Err(io::Error::other(
                "MP3 is of 44.1 or 48 kHz and two channels",
            ));
        }
        let file = Fresh::create(path)?;
        let (bits, how) = match format {
            Format::Wav16 => (16, How::Pcm(16, Quantizer::new())),
            Format::Wav24 => (24, How::Pcm(24, Quantizer::new())),
            Format::WavFloat => (32, How::Float),
            Format::Flac16 | Format::Flac24 => {
                let bits = if format == Format::Flac24 { 24 } else { 16 };
                let mut flac = Box::new(Flac::new(channels, rate, bits));
                let words = about.words().into_iter();
                flac.words = words.map(|(name, what)| format!("{name}={what}")).collect();
                flac.picture = about.picture();
                (bits as u16, How::Flac(flac, Quantizer::new()))
            }
            Format::Mp3(k) => (16, How::Mp3(Box::new(Mp3::new(rate, k)))),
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
            about,
        };
        let head = w.head();
        w.file.file.write_all(&head)?;
        Ok(w)
    }

    fn head(&mut self) -> Vec<u8> {
        match &mut self.how {
            How::Flac(f, _) => f.head(),
            How::Mp3(m) => {
                let mut head = self.about.id3();
                head.extend(m.first());
                head
            }
            How::Opus(..) => Vec::new(),
            _ => {
                let data = self.frames * u64::from(self.form.frame());
                // What comes after the sound begins at an even place.
                let after = match self.about.list().len() as u64 {
                    0 => 0,
                    list => data % 2 + list,
                };
                self.form.head_and(data, true, after)
            }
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
                    How::Mp3(m) => m.push(c, s),
                    How::Opus(_, all) => all.push(s),
                }
            }
        }
        match &mut self.how {
            How::Flac(f, _) => f.flush(to, false)?,
            How::Mp3(m) => m.flush(to, false)?,
            _ => {}
        }
        self.frames += frames as u64;
        Ok(())
    }

    /// Say how long it is and give it its name. Returns the frame count.
    pub fn finish(mut self) -> io::Result<u64> {
        match &mut self.how {
            How::Opus(bits, all) => {
                let channels = usize::from(self.form.channels);
                let mut options = ruopus::ogg::OggOpusEncodeOptions {
                    bitrate: *bits,
                    ..Default::default()
                };
                for (name, what) in self.about.words().into_iter().chain(self.about.picture_word()) {
                    options.tags.push(&name, &what);
                }
                let packed = ruopus::ogg::OggOpusStreamEncoder::new(Vec::new(), channels, &options)
                    .and_then(|mut to| {
                        to.write(all)?;
                        to.finish()
                    })
                    .map_err(|e| io::Error::other(format!("{e:?}")))?;
                self.file.file.write_all(&packed)?;
            }
            How::Flac(f, _) => f.flush(&mut self.file.file, true)?,
            How::Mp3(m) => m.flush(&mut self.file.file, true)?,
            How::Pcm(..) | How::Float => {
                let list = self.about.list();
                let odd = self.frames * u64::from(self.form.frame()) % 2 == 1;
                if odd && !list.is_empty() {
                    self.file.file.write_all(&[0])?;
                }
                self.file.file.write_all(&list)?;
            }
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
