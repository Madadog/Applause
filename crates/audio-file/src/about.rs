//! **What a file says of itself**: the song, who it is by and the record it is on, as
//! whatever plays it shows.
//!
//! Every kind of file has its own way: an ID3 tag before an MP3, words in the head of a FLAC
//! and an Opus, and a list after the sound of a WAV, which fewer look at.

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

/// What is not said is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub year: String,
    /// Which song of the record it is, from 1, and of how many.
    pub number: Option<(u32, u32)>,
    /// What is on the cover. A WAV has no place for it.
    pub cover: Option<Arc<Cover>>,
    /// The parts of it, for a player to list and jump to. A WAV has no place for them either.
    pub chapters: Vec<Chapter>,
}

/// From when to when, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Chapter {
    pub name: String,
    pub from: f64,
    pub to: f64,
}

impl Eq for Chapter {}

/// A picture, as it is in its own file.
#[derive(Clone, PartialEq, Eq)]
pub struct Cover {
    kind: &'static str,
    bytes: Vec<u8>,
}

impl std::fmt::Debug for Cover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} of {} bytes", self.kind, self.bytes.len())
    }
}

/// A song with a cover larger than this is mostly cover, and some players do not show it.
const LARGEST: usize = 8 << 20;

impl Cover {
    /// A JPEG or a PNG, which are what players read, or why it is not to be had.
    pub fn read(path: &Path) -> Result<Cover, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("the cover could not be read: {e}"))?;
        Self::of(bytes)
    }

    pub fn of(bytes: Vec<u8>) -> Result<Cover, String> {
        let kind = match &bytes[..] {
            [0xff, 0xd8, 0xff, ..] => "image/jpeg",
            [0x89, b'P', b'N', b'G', ..] => "image/png",
            _ => return Err("a cover has to be a JPEG or a PNG".into()),
        };
        match bytes.len() > LARGEST {
            true => Err(format!("the cover is {} MB: 8 at most", bytes.len() >> 20)),
            false => Ok(Cover { kind, bytes }),
        }
    }

    /// As a block of a FLAC, which is how an Opus has it too. How large it is in points can
    /// be left unsaid.
    fn block(&self) -> Vec<u8> {
        let long = |n: usize| (n as u32).to_be_bytes();
        let mut b = Vec::with_capacity(self.bytes.len() + 64);
        b.extend(3u32.to_be_bytes()); // the front
        b.extend(long(self.kind.len()));
        b.extend(self.kind.as_bytes());
        b.extend([0; 4 + 4 * 4]); // no words to it, and no size
        b.extend(long(self.bytes.len()));
        b.extend(&self.bytes);
        b
    }
}

/// One thing that an ID3 tag says.
fn frame(name: &str, what: &[u8]) -> Vec<u8> {
    let mut out = name.as_bytes().to_vec();
    out.extend((what.len() as u32).to_be_bytes());
    out.extend([0, 0]);
    out.extend(what);
    out
}

/// The same in words: as UTF-16, with its order said first, since this kind knows no UTF-8.
fn words(name: &str, what: &str) -> Vec<u8> {
    let words = std::iter::once(0xfeff).chain(what.encode_utf16());
    let words: Vec<u8> = std::iter::once(1).chain(words.flat_map(u16::to_le_bytes)).collect();
    frame(name, &words)
}

/// Three bytes as four letters, for where only words can be written.
fn letters(bytes: &[u8]) -> String {
    const ALL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = (0..3).fold(0, |n, i| n << 8 | u32::from(three.get(i).copied().unwrap_or(0)));
        for i in 0..4 {
            out.push(match i <= three.len() {
                true => ALL[(n >> (18 - 6 * i) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    out
}

impl About {
    /// What is said, by its name in an ID3 tag, in the words of a FLAC and in a WAV.
    fn said(&self) -> impl Iterator<Item = ([&'static str; 3], Cow<'_, str>)> {
        let all = [
            (["TIT2", "TITLE", "INAM"], self.title.trim()),
            (["TPE1", "ARTIST", "IART"], self.artist.trim()),
            (["TALB", "ALBUM", "IPRD"], self.album.trim()),
            (["TYER", "DATE", "ICRD"], self.year.trim()),
        ];
        let all = all.into_iter().filter(|(_, what)| !what.is_empty());
        let number = self.number.map(|(n, _)| (["", "TRACKNUMBER", "ITRK"], n.to_string().into()));
        // An ID3 tag has both in one.
        let of = self.number.map(|(n, of)| (["TRCK", "", ""], format!("{n}/{of}").into()));
        let total = self.number.map(|(_, of)| (["", "TRACKTOTAL", ""], of.to_string().into()));
        all.map(|(names, what)| (names, what.into())).chain(number).chain(of).chain(total)
    }

    /// An ID3 tag, of the kind that everything reads, or nothing.
    pub(crate) fn id3(&self) -> Vec<u8> {
        let mut frames = Vec::new();
        for ([name, ..], what) in self.said().filter(|(names, _)| !names[0].is_empty()) {
            frames.extend(words(name, &what));
        }
        // The list of the chapters, and each of them. There can be no more in a list.
        let chapters = &self.chapters[..self.chapters.len().min(255)];
        if !chapters.is_empty() {
            let name = |n: usize| format!("ch{n}\0").into_bytes();
            let mut list = b"toc\0\x03".to_vec();
            list.push(chapters.len() as u8);
            list.extend((0..chapters.len()).flat_map(name));
            frames.extend(frame("CTOC", &list));
            for (n, c) in chapters.iter().enumerate() {
                let mut one = name(n);
                one.extend([c.from, c.to].into_iter().flat_map(|s| ((s * 1000.0).round() as u32).to_be_bytes()));
                one.extend([0xff; 8]); // where that is in the file is not said
                one.extend(words("TIT2", &c.name));
                frames.extend(frame("CHAP", &one));
            }
        }
        if let Some(cover) = &self.cover {
            let mut picture = vec![0];
            picture.extend(cover.kind.as_bytes());
            picture.extend([0, 3, 0]); // the front, and no words to it
            picture.extend(&cover.bytes);
            frames.extend(frame("APIC", &picture));
        }
        if frames.is_empty() {
            return frames;
        }
        let mut tag = b"ID3\x03\0\0".to_vec();
        // Seven bits to a byte, so that it is never taken for sound.
        tag.extend([21, 14, 7, 0].map(|by| (frames.len() >> by & 127) as u8));
        tag.extend(frames);
        tag
    }

    /// As the words of a FLAC and an Opus.
    pub(crate) fn words(&self) -> Vec<(String, String)> {
        let named = self.said().filter(|(names, _)| !names[1].is_empty());
        let named = named.map(|([_, name, _], what)| (name.to_string(), what.into_owned()));
        let chapters = (1..).zip(&self.chapters).flat_map(|(n, c)| {
            let ms = (c.from * 1000.0).round() as u64;
            let (s, m) = (ms / 1000, ms / 60_000);
            let at = format!("{:02}:{:02}:{:02}.{:03}", m / 60, m % 60, s % 60, ms % 1000);
            [(format!("CHAPTER{n:03}"), at), (format!("CHAPTER{n:03}NAME"), c.name.clone())]
        });
        named.chain(chapters).collect()
    }

    /// The cover as a block of a FLAC.
    pub(crate) fn picture(&self) -> Option<Vec<u8>> {
        self.cover.as_ref().map(|c| c.block())
    }

    /// The same among the words of an Opus.
    pub(crate) fn picture_word(&self) -> Option<(String, String)> {
        Some(("METADATA_BLOCK_PICTURE".into(), letters(&self.picture()?)))
    }

    /// As the list of a WAV, or nothing.
    pub(crate) fn list(&self) -> Vec<u8> {
        let mut items = Vec::new();
        for ([_, _, name], what) in self.said().filter(|(names, _)| !names[2].is_empty()) {
            items.extend(name.as_bytes());
            items.extend((what.len() as u32 + 1).to_le_bytes());
            items.extend(what.as_bytes());
            items.push(0);
            if items.len() % 2 == 1 {
                items.push(0);
            }
        }
        if items.is_empty() {
            return items;
        }
        let mut list = b"LIST".to_vec();
        list.extend((items.len() as u32 + 4).to_le_bytes());
        list.extend(b"INFO");
        list.extend(items);
        list
    }
}

#[cfg(test)]
mod tests {
    use super::letters;

    #[test]
    fn bytes_as_letters() {
        let all = ["", "f", "fo", "foo", "foob", "fooba", "foobar"].map(|s| letters(s.as_bytes()));
        assert_eq!(all, ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg==", "Zm9vYmE=", "Zm9vYmFy"]);
    }
}
