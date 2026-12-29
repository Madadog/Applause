//! **Samples that are packed**, as they are in an `.sf3`: each is a file of Ogg
//! Vorbis by itself, lying where the plain samples of another bank would.
//!
//! How long one is stands on its last page, so that they can be listed without
//! unpacking any. For a player that knows no packed ones the bank can be had as
//! a file in which none is ([`SoundFont::unpacked`]).

use std::fs::File;
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::chunks::{chunks, Chunk};
use super::{bad, Sample, SoundFont};
use crate::WavReader;

/// The longest page there can be. The last of a short sample is much shorter,
/// and is looked for in as much as `NEAR` first.
const PAGE: u64 = 65_307;
const NEAR: u64 = 4_096;

/// The longest sample that is unpacked, over ten minutes of it, and the most of
/// them all together. A few bytes can be packed that claim to be any length.
const LONGEST: u64 = 1 << 25;
const MOST: u64 = 1 << 29;

/// The nothing that is to be after each sample.
const APART: usize = 46;

/// Said of a sample's kind when it is packed.
const PACKED: u16 = 0x10;

/// Find how long each packed one of `samples` is. Any number of them may say
/// that they are in the same place, so there is an end to how much is read.
pub(super) fn measure(
    src: &mut (impl Read + Seek),
    audio: &Chunk,
    samples: &mut [Sample],
) -> io::Result<()> {
    let mut left = audio.size.saturating_mul(4);
    for sample in samples {
        let Some(to) = sample.packed else { continue };
        let whole = to - sample.at;
        sample.frames = 0;
        for most in [NEAR, PAGE] {
            let size = whole.min(most);
            left = match left.checked_sub(size) {
                Some(left) => left,
                None => return Ok(()),
            };
            let mut end = vec![0; size as usize];
            src.seek(SeekFrom::Start(audio.at + to - size))?;
            src.read_exact(&mut end)?;
            if let Some(frames) = past(&end) {
                sample.frames = frames.min(LONGEST);
                break;
            }
            if size == whole {
                break;
            }
        }
    }
    Ok(())
}

/// How many samples there have been by the end of the last page in `bytes`.
fn past(bytes: &[u8]) -> Option<u64> {
    let mut pages = bytes.windows(14).rev().filter(|b| b.starts_with(b"OggS\0"));
    let count = pages.next()?[6..].first_chunk::<8>()?;
    Some(u64::from_le_bytes(*count)).filter(|n| *n < u64::MAX)
}

/// One of them as samples of 16 bits, `frames` at the most.
pub(super) fn unpack(bytes: Vec<u8>, frames: u64) -> io::Result<Vec<u8>> {
    let mut reader = WavReader::new(Cursor::new(bytes))?;
    let channels = reader.read(0, frames.min(LONGEST) as usize)?;
    let samples = channels.first().ok_or(bad("there is nothing in it"))?;
    let whole = |x: &f32| (x * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
    let mut out: Vec<u8> = samples
        .iter()
        .flat_map(|x| whole(x).to_le_bytes())
        .collect();
    // As long as it was said to be, which is how long its other side is.
    out.resize(2 * frames as usize, 0);
    Ok(out)
}

impl SoundFont {
    /// Whether any of its samples is packed.
    pub fn is_packed(&self) -> bool {
        self.samples.iter().any(Sample::is_packed)
    }

    /// The bank as a file whose samples are all plain ones of 16 bits. One that
    /// cannot be unpacked is nothing in it, and the others are there.
    pub fn unpacked(&self) -> io::Result<Vec<u8>> {
        let most = self.samples.iter().map(|s| s.frames).sum::<u64>();
        if most > MOST {
            return Err(bad("there is too much in it to unpack"));
        }
        let plain = self.all();
        if plain.iter().all(|s| s.is_empty()) {
            return Err(bad("none of its samples can be unpacked"));
        }
        let mut src = BufReader::new(File::open(&self.path)?);
        let end = src.seek(SeekFrom::End(0))?;
        let mut out = b"RIFF\0\0\0\0sfbk".to_vec();
        for list in chunks(&mut src, 12, end)? {
            if &list.id != b"LIST" || list.size < 4 {
                continue;
            }
            let kind = Chunk { size: 4, ..list }.read(&mut src, 4)?;
            let within = chunks(&mut src, list.at + 4, list.end())?;
            put(&mut out, b"LIST", |out| {
                out.extend(kind);
                within
                    .iter()
                    .try_for_each(|c| self.copy(&mut src, c, &plain, out))
            })?;
        }
        let size = u32::try_from(out.len() - 8).map_err(|_| bad("it is past 4 GB unpacked"))?;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        Ok(out)
    }

    /// One part of the file, with what is said of packed samples put right.
    fn copy(
        &self,
        src: &mut (impl Read + Seek),
        chunk: &Chunk,
        plain: &[Vec<u8>],
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        if chunk.at == self.audio.at {
            return put(out, &chunk.id, |out| {
                for sample in plain {
                    out.extend(sample);
                    out.resize(out.len() + 2 * APART, 0);
                }
                Ok(())
            });
        }
        // The lower eight bits of plain ones, which are not where they were.
        if &chunk.id == b"sm24" {
            return Ok(());
        }
        let mut bytes = chunk.read(src, chunk.size)?;
        if &chunk.id == b"shdr" {
            self.place(&mut bytes, plain);
        }
        put(out, &chunk.id, |out| {
            out.extend(bytes);
            Ok(())
        })
    }

    /// Write where each sample is now into the list of them.
    fn place(&self, rows: &mut [u8], plain: &[Vec<u8>]) {
        let mut at = 0;
        let (rows, _) = rows.as_chunks_mut::<46>();
        for ((row, sample), plain) in rows.iter_mut().zip(&self.samples).zip(plain) {
            let long = plain.len() / 2;
            let turn = [sample.said.turn.0, sample.said.turn.1];
            let turn = turn.map(|n| at + n.clamp(0, long as i64) as usize);
            for (n, place) in [at, at + long, turn[0], turn[1]].into_iter().enumerate() {
                row[20 + 4 * n..24 + 4 * n].copy_from_slice(&(place as u32).to_le_bytes());
            }
            let kind = u16::from_le_bytes([row[44], row[45]]) & !PACKED;
            row[44..].copy_from_slice(&kind.to_le_bytes());
            at += long + APART;
        }
    }

    /// Every sample as plain ones of 16 bits, by as many hands as there are.
    fn all(&self) -> Vec<Vec<u8>> {
        let hands = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let next = AtomicUsize::new(0);
        let work = || {
            let mut done = Vec::new();
            loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                if n >= self.samples.len() {
                    return done;
                }
                done.push((n, self.high(n).unwrap_or_default()));
            }
        };
        let mut out = vec![Vec::new(); self.samples.len()];
        std::thread::scope(|scope| {
            let all: Vec<_> = (0..hands).map(|_| scope.spawn(work)).collect();
            for (n, bytes) in all.into_iter().filter_map(|h| h.join().ok()).flatten() {
                out[n] = bytes;
            }
        });
        out
    }
}

/// Write a chunk, and how long it was when it is there.
fn put(
    out: &mut Vec<u8>,
    id: &[u8; 4],
    body: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
) -> io::Result<()> {
    out.extend(id);
    let at = out.len();
    out.extend([0; 4]);
    body(out)?;
    let size = u32::try_from(out.len() - at - 4).map_err(|_| bad("it is past 4 GB unpacked"))?;
    out[at..at + 4].copy_from_slice(&size.to_le_bytes());
    out.resize(out.len() + out.len() % 2, 0);
    Ok(())
}
