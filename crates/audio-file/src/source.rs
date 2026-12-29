//! What a sound is read from: a file, bytes in memory, or a part of either.

use std::io::{self, Read, Seek, SeekFrom};

/// Anything that can be read from any place in it.
pub trait Source: Read + Seek + Send + Sync {}
impl<T: Read + Seek + Send + Sync> Source for T {}

pub(crate) type Src<'a> = Box<dyn Source + 'a>;

/// Something wrong with what is in a file.
pub(crate) fn bad(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

/// How long it is, in bytes.
pub(crate) fn length(src: &mut Src) -> io::Result<u64> {
    src.seek(SeekFrom::End(0))
}

/// `N` bytes from `at`.
pub(crate) fn bytes<const N: usize>(src: &mut Src, at: u64) -> io::Result<[u8; N]> {
    let mut all = [0; N];
    src.seek(SeekFrom::Start(at))?;
    src.read_exact(&mut all)?;
    Ok(all)
}

/// As many of `most` bytes from `at` as there are.
pub(crate) fn some(src: &mut Src, at: u64, most: usize) -> io::Result<Vec<u8>> {
    let mut all = Vec::new();
    src.seek(SeekFrom::Start(at))?;
    src.take(most as u64).read_to_end(&mut all)?;
    Ok(all)
}

/// A few bytes here and a few there, read more at a time than each of them is.
pub(crate) struct Window<'a> {
    src: Src<'a>,
    /// Where it stops being of interest.
    pub end: u64,
    at: u64,
    held: Vec<u8>,
    /// How much is read at once: little until more is wanted from further on.
    piece: usize,
}

/// The least and the most of a file that is read at once.
const PIECES: (usize, usize) = (8_192, 131_072);

impl<'a> Window<'a> {
    pub fn new(src: Src<'a>, end: u64) -> Self {
        Self {
            src,
            end,
            at: 0,
            held: Vec::new(),
            piece: PIECES.0,
        }
    }

    /// The `n` bytes from `at`, if there are as many.
    pub fn get(&mut self, at: u64, n: usize) -> io::Result<Option<&[u8]>> {
        let past = match at.checked_add(n as u64) {
            Some(past) if past <= self.end => past,
            _ => return Ok(None),
        };
        let held = self.at + self.held.len() as u64;
        if at < self.at || past > held {
            self.piece = (self.piece * 2).min(PIECES.1);
            let most = (self.end - at).min(n.max(self.piece) as u64);
            self.held.clear();
            self.at = at;
            self.src.seek(SeekFrom::Start(at))?;
            (&mut self.src).take(most).read_to_end(&mut self.held)?;
        }
        let from = (at - self.at) as usize;
        Ok(self.held.get(from..from + n))
    }

    /// All of it again, from the beginning.
    pub fn whole(mut self) -> io::Result<Src<'a>> {
        self.src.seek(SeekFrom::Start(0))?;
        Ok(self.src)
    }

    /// As many of `most` bytes from `at` as there are.
    pub fn some(&mut self, at: u64, most: usize) -> io::Result<&[u8]> {
        let n = self.end.saturating_sub(at).min(most as u64) as usize;
        Ok(self.get(at, n)?.unwrap_or(&[]))
    }
}

pub(crate) fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

pub(crate) fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

pub(crate) fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn le64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}
