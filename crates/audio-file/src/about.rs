//! **What a file says of itself**: the song, who it is by and the record it is on, as
//! whatever plays it shows.
//!
//! Every kind of file has its own way: an ID3 tag before an MP3, words in the head of a FLAC
//! and an Opus, and a list after the sound of a WAV, which fewer look at.

/// What is not said is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub title: String,
    pub artist: String,
    pub album: String,
}

impl About {
    /// What is said, by its name in an ID3 tag, in the words of a FLAC and in a WAV.
    fn said(&self) -> impl Iterator<Item = ([&'static str; 3], &str)> {
        let all = [
            (["TIT2", "TITLE", "INAM"], self.title.trim()),
            (["TPE1", "ARTIST", "IART"], self.artist.trim()),
            (["TALB", "ALBUM", "IPRD"], self.album.trim()),
        ];
        all.into_iter().filter(|(_, what)| !what.is_empty())
    }

    /// An ID3 tag, of the kind that everything reads, or nothing.
    pub(crate) fn id3(&self) -> Vec<u8> {
        let mut frames = Vec::new();
        for ([name, ..], what) in self.said() {
            // As UTF-16, with its order said first: this kind knows no UTF-8.
            let words = std::iter::once(0xfeff).chain(what.encode_utf16());
            let words: Vec<u8> = words.flat_map(u16::to_le_bytes).collect();
            frames.extend(name.as_bytes());
            frames.extend((words.len() as u32 + 1).to_be_bytes());
            frames.extend([0, 0, 1]);
            frames.extend(words);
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
    pub(crate) fn words(&self) -> Vec<(&'static str, &str)> {
        self.said().map(|([_, name, _], what)| (name, what)).collect()
    }

    /// As the list of a WAV, or nothing.
    pub(crate) fn list(&self) -> Vec<u8> {
        let mut items = Vec::new();
        for ([_, _, name], what) in self.said() {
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
