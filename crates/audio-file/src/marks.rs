//! **What a file says of itself besides its samples**: the note it was recorded
//! at, where it goes round, and where somebody put marks in it.
//!
//! In a WAV three pieces hold these. `smpl` is what samplers write, with a note,
//! a fraction of a semitone and any number of loops; `inst` is an older and
//! smaller one with a note only; `cue ` is a list of places. An AIFF has the
//! note and two loops in `INST`, and the places those go by in `MARK`. A FLAC
//! made of either can have kept its pieces, each in a block for programs that
//! know what to do with it. None of them has to be there, and all of them are
//! read only as far as the file goes.

use std::fs::File;
use std::io;
use std::path::Path;

use crate::source::{be16, be32, bytes, length, some, Src};
use crate::{aiff, reader, riff};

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

/// The longest piece that is read.
const LONGEST: u64 = 36 + MOST as u64 * 24;

/// Read them. Only a file that cannot be read at all is an error; one that says
/// nothing says nothing.
pub fn marks(path: &Path) -> io::Result<Marks> {
    read(Box::new(File::open(path)?))
}

fn read(mut src: Src) -> io::Result<Marks> {
    let end = length(&mut src)?;
    let start = reader::tags(&mut src, end)?;
    let head = some(&mut src, start, 16)?;
    let mut found = Found::default();
    if let Some(shape) = riff::shape(&head) {
        let mut pieces = riff::Pieces::new(shape, end);
        while let Some(piece) = pieces.next(&mut src)? {
            if matches!(&piece.name, b"smpl" | b"inst" | b"cue ") {
                let body = some(&mut src, piece.at, piece.long.min(LONGEST) as usize)?;
                found.wav(&piece.name, &body);
            }
        }
    } else if aiff::is(&head) {
        let mut pieces = aiff::Pieces::new(end);
        while let Some(piece) = pieces.next(&mut src)? {
            if matches!(&piece.name, b"INST" | b"MARK") {
                let body = some(&mut src, piece.at, piece.long.min(LONGEST) as usize)?;
                found.aiff(&piece.name, &body);
            }
        }
    } else if head.starts_with(b"fLaC") {
        flac(&mut src, start + 4, end, &mut found)?;
    }
    Ok(found.marks())
}

/// The blocks before the sound in a FLAC, of which some are for one program
/// each, and hold what was in the file it was made from.
fn flac(src: &mut Src, mut at: u64, end: u64, found: &mut Found) -> io::Result<()> {
    while at + 4 <= end {
        let [kind, a, b, c] = bytes::<4>(src, at)?;
        let long = u64::from(u32::from_be_bytes([0, a, b, c]));
        at += 4;
        if kind & 127 == 2 && long >= 12 {
            // Whose it is, then the piece with its name and length before it.
            let body = some(src, at, long.min(LONGEST) as usize)?;
            if let (Some(name), Some(rest)) = (body.get(4..8), body.get(12..)) {
                match &body[..4] {
                    b"riff" => found.wav(name, rest),
                    b"aiff" => found.aiff(name, rest),
                    _ => {}
                }
            }
        }
        if kind & 128 != 0 {
            break;
        }
        at += long;
    }
    Ok(())
}

/// What there is of it so far.
#[derive(Default)]
struct Found {
    marks: Marks,
    /// An AIFF's instrument, and its places by their numbers.
    instrument: Vec<u8>,
    places: Vec<(u16, u32)>,
}

impl Found {
    fn wav(&mut self, name: &[u8], body: &[u8]) {
        match name {
            b"smpl" => sampler(body, &mut self.marks),
            b"inst" => instrument(body, &mut self.marks),
            b"cue " => cues(body, &mut self.marks),
            _ => {}
        }
    }

    fn aiff(&mut self, name: &[u8], body: &[u8]) {
        match name {
            b"INST" => self.instrument = body.to_vec(),
            b"MARK" => self.places = places(body),
            _ => {}
        }
    }

    fn marks(mut self) -> Marks {
        instrument(&self.instrument, &mut self.marks);
        let mut of_loops = Vec::new();
        for at in [8, 14] {
            let word = |n: usize| be16(&self.instrument, at + 2 * n);
            let (Some(how), Some(from), Some(to)) = (word(0), word(1), word(2)) else {
                continue;
            };
            of_loops.extend([from, to]);
            let place = |id| self.places.iter().find(|(n, _)| *n == id).map(|(_, at)| *at);
            let (Some(from), Some(to)) = (place(from), place(to)) else {
                continue;
            };
            // Its places are between samples, so the second is after the last.
            if matches!(how, 1 | 2) && from < to {
                self.marks.loops.push(Loop {
                    from: from.into(),
                    to: to.into(),
                    both: how == 2,
                });
            }
        }
        let others = self.places.iter().filter(|(id, _)| !of_loops.contains(id));
        self.marks.cues.extend(others.map(|(_, at)| u64::from(*at)));
        self.marks.cues.sort_unstable();
        self.marks.cues.dedup();
        self.marks
    }
}

/// An AIFF's places: a number, where it is, and a name of any length.
fn places(b: &[u8]) -> Vec<(u16, u32)> {
    let mut all = Vec::new();
    let mut at = 2;
    for _ in 0..be16(b, 0).unwrap_or(0).min(MOST as u16) {
        let (Some(id), Some(place), Some(name)) = (be16(b, at), be32(b, at + 2), b.get(at + 6))
        else {
            break;
        };
        all.push((id, place));
        at += 6 + ((usize::from(*name) + 2) & !1);
    }
    all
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn of(bytes: Vec<u8>) -> io::Result<Marks> {
        read(Box::new(Cursor::new(bytes)))
    }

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
        let m = of(whole()).unwrap();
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
        assert_eq!(of(small).unwrap().root, Some((72, -10.0)));
    }

    #[test]
    fn one_cut_short_or_scrambled_is_read_as_far_as_it_goes() {
        let whole = whole();
        for n in 12..whole.len() {
            let _ = of(whole[..n].to_vec()).unwrap();
        }
        let mut seed = 1u32;
        for _ in 0..5_000 {
            let mut b = whole.clone();
            for _ in 0..4 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = 12 + (seed >> 8) as usize % (b.len() - 12);
                b[at] = (seed >> 24) as u8;
            }
            let _ = of(b);
        }
        for nothing in [b"RIFF".to_vec(), vec![0u8; 400], Vec::new()] {
            assert_eq!(of(nothing).unwrap(), Marks::default());
        }
    }

    /// An AIFF that goes round between its first two places, and has two more.
    fn apple() -> Vec<Vec<u8>> {
        let piece = |id: &[u8; 4], body: &[u8]| {
            let mut b = chunk(id, body);
            b[4..8].copy_from_slice(&(body.len() as u32).to_be_bytes());
            b
        };
        let mut places = vec![0, 4];
        for (id, at, name) in [(1, 100, "beg loop"), (2, 900, "end"), (3, 700, ""), (7, 40, "hi")] {
            places.extend((id as u16).to_be_bytes());
            places.extend((at as u32).to_be_bytes());
            places.push(name.len() as u8);
            places.extend(name.bytes());
            places.resize(places.len() + (name.len() + 1) % 2, 0);
        }
        let instrument = [57, 246, 0, 127, 1, 127, 0, 0, 0, 2, 0, 1, 0, 2, 0, 0, 0, 0, 0, 0];
        vec![piece(b"MARK", &places), piece(b"INST", &instrument)]
    }

    fn check_apple(m: &Marks) {
        let round = Loop {
            from: 100,
            to: 900,
            both: true,
        };
        assert_eq!(m.root, Some((57, -10.0)));
        assert_eq!(m.loops, [round]);
        assert_eq!(m.cues, [40, 700], "and not the ends of the loop");
    }

    #[test]
    fn an_aiff_says_the_same_in_its_own_way() {
        let mut b = b"FORM\0\0\0\0AIFF".to_vec();
        apple().iter().for_each(|p| b.extend(p));
        check_apple(&of(b.clone()).unwrap());
        for n in 0..b.len() {
            let _ = of(b[..n].to_vec()).unwrap();
        }
    }

    #[test]
    fn a_flac_has_kept_what_the_file_it_was_made_from_said() {
        let flac = |of: &[u8; 4], pieces: &[Vec<u8>]| {
            let mut b = b"fLaC\0\0\0\x22".to_vec();
            b.extend([0; 34]);
            for (n, piece) in pieces.iter().enumerate() {
                let last = if n + 1 == pieces.len() { 128 } else { 0 };
                b.extend((piece.len() as u32 + 4).to_be_bytes());
                let at = b.len() - 4;
                b[at] = 2 | last;
                b.extend(of);
                b.extend(piece);
            }
            // The sound, which is not to be taken for more of them.
            b.extend([0xff; 64]);
            b
        };
        check_apple(&of(flac(b"aiff", &apple())).unwrap());
        let inst = chunk(b"inst", &[72, 246, 0, 0, 127, 1, 127]);
        let cue = chunk(b"cue ", &words(&[1, 1, 0, 0, 0, 0, 900]));
        let m = of(flac(b"riff", &[inst, cue])).unwrap();
        assert_eq!((m.root, &m.cues[..]), (Some((72, -10.0)), &[900][..]));
    }
}
