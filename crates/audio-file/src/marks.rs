//! **What a WAV says of itself besides its samples**: the note it was recorded
//! at, where it goes round, and where somebody put marks in it.
//!
//! Three chunks hold these. `smpl` is what samplers write, with a note, a
//! fraction of a semitone and any number of loops; `inst` is an older and
//! smaller one with a note only; `cue ` is a list of places. None of them has
//! to be there, and all of them are read only as far as the file goes.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// A stretch that is played over and over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loop {
    pub from: u64,
    /// The first sample after it.
    pub to: u64,
    /// There and back, rather than there and there again.
    pub both: bool,
}

/// What a file says of itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    /// The key it was recorded at, and how many cents have to be added to play
    /// that key in tune.
    pub root: Option<(u8, f32)>,
    pub loops: Vec<Loop>,
    /// In order, in samples.
    pub cues: Vec<u64>,
}

/// No more of either than this are read.
const MOST: usize = 4_096;

/// Read them. Only a file that cannot be opened or is not a WAV is an error; one
/// that says nothing says nothing.
pub fn marks(path: &Path) -> io::Result<Marks> {
    read(BufReader::new(File::open(path)?))
}

fn read(mut src: impl Read + Seek) -> io::Result<Marks> {
    let mut head = [0u8; 12];
    src.read_exact(&mut head)?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not a WAV file"));
    }
    let end = src.seek(SeekFrom::End(0))?;
    let mut marks = Marks::default();
    let mut at = 12u64;
    while at + 8 <= end {
        src.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 8];
        src.read_exact(&mut head)?;
        let size = u64::from(u32::from_le_bytes([head[4], head[5], head[6], head[7]]));
        let there = size.min(end - at - 8) as usize;
        let mut body = |most: usize| -> io::Result<Vec<u8>> {
            let mut b = vec![0; there.min(most)];
            src.read_exact(&mut b)?;
            Ok(b)
        };
        match &head[..4] {
            b"smpl" => sampler(&body(36 + MOST * 24)?, &mut marks),
            b"inst" => instrument(&body(7)?, &mut marks),
            b"cue " => cues(&body(4 + MOST * 24)?, &mut marks),
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    Ok(marks)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn sampler(b: &[u8], marks: &mut Marks) {
    let (Some(note), Some(part)) = (u32_at(b, 12), u32_at(b, 16)) else {
        return;
    };
    if note < 128 {
        // How far over the note it was recorded, so it has to come down; or,
        // when it is nearly the next one, up to that.
        let over = f64::from(part) / f64::from(u32::MAX) * 100.0;
        marks.root = Some(match over > 50.0 && note < 127 {
            true => (note as u8 + 1, (100.0 - over) as f32),
            false => (note as u8, -over as f32),
        });
    }
    for l in b.get(36..).unwrap_or(&[]).chunks_exact(24) {
        let (Some(kind), Some(from), Some(last)) = (u32_at(l, 4), u32_at(l, 8), u32_at(l, 12))
        else {
            break;
        };
        let to = u64::from(last) + 1;
        if u64::from(from) + 1 < to {
            marks.loops.push(Loop {
                from: from.into(),
                to,
                both: kind == 1,
            });
        }
    }
    // Some count more loops than they write, and some write other things after
    // those they count.
    let count = u32_at(b, 28).unwrap_or(0) as usize;
    marks.loops.truncate(count);
}

fn instrument(b: &[u8], marks: &mut Marks) {
    if let (Some(&note), None) = (b.first().filter(|n| **n < 128), marks.root) {
        let fine = b.get(1).map_or(0.0, |f| f32::from(*f as i8));
        marks.root = Some((note, fine.clamp(-50.0, 50.0)));
    }
}

fn cues(b: &[u8], marks: &mut Marks) {
    let count = u32_at(b, 0).unwrap_or(0) as usize;
    let all = b.get(4..).unwrap_or(&[]).chunks_exact(24).take(count);
    marks
        .cues
        .extend(all.filter_map(|c| u32_at(c, 20)).map(u64::from));
    marks.cues.sort_unstable();
    marks.cues.dedup();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut b = id.to_vec();
        b.extend((body.len() as u32).to_le_bytes());
        b.extend(body);
        b.resize(b.len() + body.len() % 2, 0);
        b
    }

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn wav(chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut b = b"RIFF\0\0\0\0WAVE".to_vec();
        chunks.iter().for_each(|c| b.extend(c));
        b
    }

    fn whole() -> Vec<u8> {
        let smpl = words(&[
            0,
            0,
            20_833,
            62,
            0x4000_0000,
            0,
            0,
            2,
            0, // and two loops
            0,
            0,
            1_000,
            1_999,
            0,
            0, //
            1,
            1,
            5,
            8,
            0,
            0,
        ]);
        let cue = words(&[2, 1, 0, 0, 0, 0, 900, 2, 0, 0, 0, 0, 300]);
        wav(&[
            chunk(b"fmt ", &[0; 16]),
            chunk(b"inst", &[60, 10, 0, 0, 127, 1, 127]),
            chunk(b"data", &[0; 33]),
            chunk(b"smpl", &smpl),
            chunk(b"cue ", &cue),
        ])
    }

    #[test]
    fn the_note_the_loops_and_the_marks_are_read() {
        let m = read(Cursor::new(whole())).unwrap();
        let (note, cents) = m.root.unwrap();
        assert_eq!(note, 62);
        assert!((cents + 25.0).abs() < 0.01, "{cents}");
        let forth = Loop {
            from: 1_000,
            to: 2_000,
            both: false,
        };
        let back = Loop {
            from: 5,
            to: 9,
            both: true,
        };
        assert_eq!(m.loops, [forth, back]);
        assert_eq!(m.cues, [300, 900]);
        let small = wav(&[chunk(b"inst", &[72, 246, 0, 0, 127, 1, 127])]);
        assert_eq!(read(Cursor::new(small)).unwrap().root, Some((72, -10.0)));
    }

    #[test]
    fn one_cut_short_or_scrambled_is_read_as_far_as_it_goes() {
        let whole = whole();
        for n in 12..whole.len() {
            let _ = read(Cursor::new(&whole[..n])).unwrap();
        }
        let mut seed = 1u32;
        for _ in 0..5_000 {
            let mut b = whole.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = 12 + (seed >> 8) as usize % (b.len() - 12);
                b[at] = (seed >> 24) as u8;
            }
            let _ = read(Cursor::new(b));
        }
        assert!(read(Cursor::new(b"RIFF".to_vec())).is_err());
        assert!(read(Cursor::new(vec![0u8; 400])).is_err());
    }
}
