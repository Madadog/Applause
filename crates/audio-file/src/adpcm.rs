//! **ADPCM**: every sample as four bits, which say how far it is from where
//! the ones before it were heading.
//!
//! The samples come in blocks, each of which begins with where it starts from,
//! so any block can be unpacked without the others. Three ways of doing it are
//! met in WAV, AIFF and CAF files: Microsoft's, and the IMA's as Microsoft and
//! as Apple wrote it down.

use std::io::{self, Read, Seek, SeekFrom};

use crate::packed::Unpack;
use crate::source::Src;

/// How the blocks are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    Ima,
    /// Apple's: 34 bytes for 64 samples of one channel.
    Ima4,
    Microsoft,
}

pub(crate) struct Blocks<'a> {
    src: Src<'a>,
    how: Block,
    channels: usize,
    /// Where they are, and where they end.
    at: u64,
    end: u64,
    /// Bytes in one, for all channels.
    size: u64,
    next: u64,
    bytes: Vec<u8>,
    /// Where each channel is, which Apple's goes on from.
    now: [Ima; 2],
}

impl<'a> Blocks<'a> {
    /// `None` if there can be no blocks of that size.
    pub fn new(
        src: Src<'a>,
        how: Block,
        channels: u16,
        size: u64,
        (at, end): (u64, u64),
    ) -> Option<Self> {
        let channels = usize::from(channels);
        let new = Self {
            src,
            how,
            channels,
            at,
            end,
            size,
            next: 0,
            bytes: Vec::new(),
            now: [Ima::default(); 2],
        };
        let fits = (1..=2).contains(&channels) && size <= 65_536 && new.frames_in(size) > 0;
        fits.then_some(new)
    }

    /// How many frames there are in a block of so many bytes.
    fn frames_in(&self, bytes: u64) -> u64 {
        let one = bytes / self.channels as u64;
        match self.how {
            // Eight samples of one channel, then eight of the other.
            Block::Ima if one >= 4 => (one - 4) / 4 * 8 + 1,
            Block::Ima4 if one >= 34 => 64,
            Block::Microsoft if one >= 7 => {
                (bytes - 7 * self.channels as u64) * 2 / self.channels as u64 + 2
            }
            _ => 0,
        }
    }

    pub fn frames(&self) -> u64 {
        let bytes = self.end - self.at;
        bytes / self.size * self.frames_in(self.size) + self.frames_in(bytes % self.size)
    }
}

impl Unpack for Blocks<'_> {
    fn more(&mut self, out: &mut Vec<f32>) -> io::Result<Option<u64>> {
        let at = self.at + self.next * self.size;
        let long = self.size.min(self.end.saturating_sub(at));
        if self.frames_in(long) == 0 {
            return Ok(None);
        }
        self.bytes.resize(long as usize, 0);
        self.src.seek(SeekFrom::Start(at))?;
        self.src.read_exact(&mut self.bytes)?;
        match self.how {
            Block::Ima => ima(&self.bytes, self.channels, out),
            Block::Ima4 => ima4(&self.bytes, self.channels, &mut self.now, out),
            Block::Microsoft => microsoft(&self.bytes, self.channels, out),
        }
        self.next += 1;
        Ok(Some((self.next - 1) * self.frames_in(self.size)))
    }

    fn go(&mut self, frame: u64) -> io::Result<()> {
        self.next = frame / self.frames_in(self.size);
        self.now = [Ima::default(); 2];
        Ok(())
    }
}

fn sample(x: i32) -> f32 {
    x as f32 / 32_768.0
}

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

/// One channel: where it is, and how large its steps have become.
#[derive(Clone, Copy, Debug, Default)]
struct Ima {
    at: i32,
    step: i32,
}

impl Ima {
    fn new(at: i32, step: i32) -> Self {
        let step = step.clamp(0, 88);
        Self { at, step }
    }

    fn next(&mut self, four: u8) -> f32 {
        let step = STEPS[self.step as usize];
        let four = i32::from(four & 15);
        let mut by = step >> 3;
        for (bit, part) in [(4, step), (2, step >> 1), (1, step >> 2)] {
            if four & bit != 0 {
                by += part;
            }
        }
        let by = if four & 8 != 0 { -by } else { by };
        self.at = (self.at + by).clamp(-32_768, 32_767);
        let grow = [-1, -1, -1, -1, 2, 4, 6, 8][(four & 7) as usize];
        self.step = (self.step + grow).clamp(0, 88);
        sample(self.at)
    }
}

fn ima(block: &[u8], channels: usize, out: &mut Vec<f32>) {
    let (heads, body) = block.split_at(4 * channels);
    let mut now = [Ima::default(); 2];
    for (one, head) in now.iter_mut().zip(heads.chunks_exact(4)) {
        let at = i16::from_le_bytes([head[0], head[1]]);
        *one = Ima::new(at.into(), head[2].into());
        out.push(sample(at.into()));
    }
    for eight in body.chunks_exact(4 * channels) {
        let start = out.len();
        out.resize(start + 8 * channels, 0.0);
        for (c, bytes) in eight.chunks_exact(4).enumerate() {
            for (n, byte) in bytes.iter().enumerate() {
                out[start + 2 * n * channels + c] = now[c].next(byte & 15);
                out[start + (2 * n + 1) * channels + c] = now[c].next(byte >> 4);
            }
        }
    }
}

fn ima4(block: &[u8], channels: usize, now: &mut [Ima; 2], out: &mut Vec<f32>) {
    let start = out.len();
    out.resize(start + 64 * channels, 0.0);
    for (c, one) in block.chunks_exact(34).take(channels).enumerate() {
        let head = i16::from_be_bytes([one[0], one[1]]);
        let new = Ima::new((head & !127).into(), (head & 127).into());
        // The lowest seven bits of where it is are not written down. They are
        // known if what was unpacked last was the packet before.
        let same = new.step == now[c].step && (new.at - now[c].at).abs() <= 127;
        if !same {
            now[c] = new;
        }
        for (n, byte) in one[2..].iter().enumerate() {
            out[start + 2 * n * channels + c] = now[c].next(byte & 15);
            out[start + (2 * n + 1) * channels + c] = now[c].next(byte >> 4);
        }
    }
}

/// Where a sample is taken to be heading, from the two before it: seven ways,
/// in parts of 256.
const WAYS: [(i32, i32); 7] = [
    (256, 0),
    (512, -256),
    (0, 0),
    (192, 64),
    (240, 0),
    (460, -208),
    (392, -232),
];

fn microsoft(block: &[u8], channels: usize, out: &mut Vec<f32>) {
    let word = |n: usize| i32::from(i16::from_le_bytes([block[n], block[n + 1]]));
    // One of each for the first channel, then for the second.
    let words = |n: usize, c: usize| word(channels + 2 * (n * channels + c));
    let mut now = [(0, 0, 0, 0, 0); 2];
    for (c, now) in now.iter_mut().enumerate().take(channels) {
        let (a, b) = WAYS[usize::from(block[c]).min(6)];
        *now = (a, b, words(0, c), words(1, c), words(2, c));
    }
    for before in [true, false] {
        let first = |c: &(i32, i32, i32, i32, i32)| sample(if before { c.4 } else { c.3 });
        out.extend(now[..channels].iter().map(first));
    }
    let fours = block[7 * channels..].iter().flat_map(|b| [b >> 4, b & 15]);
    for (n, four) in fours.enumerate() {
        let (a, b, step, last, before) = &mut now[n % channels];
        let signed = i32::from(four as i8) - if four >= 8 { 16 } else { 0 };
        let x = ((*last * *a + *before * *b) >> 8) + signed * *step;
        let x = x.clamp(-32_768, 32_767);
        (*before, *last) = (*last, x);
        const GROW: [i32; 16] = [
            230, 230, 230, 230, 307, 409, 512, 614, 768, 614, 512, 409, 307, 230, 230, 230,
        ];
        *step = (GROW[usize::from(four)] * *step >> 8).clamp(16, i32::MAX / 768);
        out.push(sample(x));
    }
    // A block of an odd number of halves is cut to whole frames.
    out.truncate(out.len() / channels * channels);
}
