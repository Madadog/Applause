//! **Samples kept as they are**: one after another, each as many bytes as the
//! last, so that any of them can be read without those before it. That is what
//! most WAV, AIFF and CAF files are.

use std::io::{self, Read, Seek, SeekFrom};

use crate::source::Src;

/// How one sample is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum As {
    /// Eight bits with silence in the middle.
    Unsigned8,
    Signed8,
    Int16,
    Int24,
    Int32,
    Float32,
    Float64,
    /// Eight bits of a telephone line, as Europe and as America have them.
    ALaw,
    MuLaw,
}

impl As {
    pub fn bytes(self) -> u64 {
        match self {
            As::Unsigned8 | As::Signed8 | As::ALaw | As::MuLaw => 1,
            As::Int16 => 2,
            As::Int24 => 3,
            As::Int32 | As::Float32 => 4,
            As::Float64 => 8,
        }
    }

    /// The whole numbers that `bits` fit in, with the first bit first: twelve
    /// are kept in sixteen, and twenty in twenty-four.
    pub fn whole(bits: u16) -> Option<Self> {
        Some(match bits {
            1..=8 => As::Signed8,
            9..=16 => As::Int16,
            17..=24 => As::Int24,
            25..=32 => As::Int32,
            _ => return None,
        })
    }
}

/// Where samples are, and how they are written.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stored {
    pub how: As,
    /// The highest byte of each comes first.
    pub big: bool,
    pub channels: u16,
    /// Where the first one is.
    pub at: u64,
    pub frames: u64,
}

impl Stored {
    pub fn frame_bytes(&self) -> u64 {
        self.how.bytes() * u64::from(self.channels)
    }
}

/// How many bytes are read at a time.
const PIECE: u64 = 65_536;

/// An open file of them.
pub(crate) struct Shelf<'a> {
    pub src: Src<'a>,
    pub is: Stored,
    bytes: Vec<u8>,
    samples: Vec<f32>,
}

impl<'a> Shelf<'a> {
    pub fn new(src: Src<'a>, is: Stored) -> Self {
        Self {
            src,
            is,
            bytes: Vec::new(),
            samples: Vec::new(),
        }
    }

    /// Give `f` the frames asked for that there are, some at a time, the
    /// channels of each beside one another.
    pub fn each(&mut self, from: u64, frames: u64, f: &mut dyn FnMut(&[f32])) -> io::Result<()> {
        let size = self.is.frame_bytes();
        let mut left = self.is.frames.saturating_sub(from).min(frames);
        self.src.seek(SeekFrom::Start(self.is.at + from * size))?;
        while left > 0 {
            let n = left.min((PIECE / size).max(1));
            self.bytes.resize((n * size) as usize, 0);
            self.src.read_exact(&mut self.bytes)?;
            self.samples.clear();
            numbers(self.is.how, self.is.big, &self.bytes, &mut self.samples);
            f(&self.samples);
            left -= n;
        }
        Ok(())
    }
}

/// The samples in some bytes, added to `out`.
pub(crate) fn numbers(how: As, big: bool, bytes: &[u8], out: &mut Vec<f32>) {
    /// Every sample of so many bytes, lowest byte first whatever it was.
    fn every<const N: usize>(
        bytes: &[u8],
        big: bool,
        out: &mut Vec<f32>,
        value: impl Fn([u8; N]) -> f32,
    ) {
        let all = bytes.chunks_exact(N);
        let one = |b: &[u8]| -> [u8; N] { b.try_into().expect("as many as asked for") };
        match big {
            false => out.extend(all.map(|b| value(one(b)))),
            true => out.extend(all.map(|b| {
                let mut b = one(b);
                b.reverse();
                value(b)
            })),
        }
    }
    match how {
        As::Unsigned8 => every(bytes, false, out, |[b]| (f32::from(b) - 128.0) / 128.0),
        As::Signed8 => every(bytes, false, out, |[b]| f32::from(b as i8) / 128.0),
        As::Int16 => every(bytes, big, out, |b| {
            f32::from(i16::from_le_bytes(b)) / 32_768.0
        }),
        As::Int24 => every(bytes, big, out, |[a, b, c]| {
            (i32::from_le_bytes([0, a, b, c]) >> 8) as f32 / 8_388_608.0
        }),
        As::Int32 => every(bytes, big, out, |b| {
            i32::from_le_bytes(b) as f32 / 2_147_483_648.0
        }),
        As::Float32 => every(bytes, big, out, f32::from_le_bytes),
        As::Float64 => every(bytes, big, out, |b| f64::from_le_bytes(b) as f32),
        As::ALaw => every(bytes, false, out, |[b]| a_law(b)),
        As::MuLaw => every(bytes, false, out, |[b]| mu_law(b)),
    }
}

/// G.711: a sign, a power of two and four bits of what is between that and the
/// next.
fn a_law(byte: u8) -> f32 {
    let b = byte ^ 0x55;
    let (power, part) = (i32::from(b >> 4 & 7), i32::from(b & 15));
    let size = match power {
        0 => (part << 4) + 8,
        _ => ((part << 4) + 0x108) << (power - 1),
    };
    (if b & 0x80 != 0 { size } else { -size }) as f32 / 32_768.0
}

fn mu_law(byte: u8) -> f32 {
    let b = !byte;
    let (power, part) = (i32::from(b >> 4 & 7), i32::from(b & 15));
    let size = (((part << 3) + 0x84) << power) - 0x84;
    (if b & 0x80 != 0 { -size } else { size }) as f32 / 32_768.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(how: As, big: bool, bytes: &[u8]) -> Vec<f32> {
        let mut out = Vec::new();
        numbers(how, big, bytes, &mut out);
        out
    }

    #[test]
    fn a_half_is_a_half_however_it_is_written() {
        for (how, small) in [
            (As::Unsigned8, vec![192]),
            (As::Signed8, vec![64]),
            (As::Int16, vec![0, 64]),
            (As::Int24, vec![0, 0, 64]),
            (As::Int32, vec![0, 0, 0, 64]),
            (As::Float32, 0.5f32.to_le_bytes().to_vec()),
            (As::Float64, 0.5f64.to_le_bytes().to_vec()),
        ] {
            assert_eq!(small.len() as u64, how.bytes());
            assert_eq!(of(how, false, &small), [0.5], "{how:?}");
            let big: Vec<u8> = small.into_iter().rev().collect();
            assert_eq!(of(how, true, &big), [0.5], "{how:?}");
        }
    }

    #[test]
    fn a_telephone_line_has_its_silence_its_loudest_and_two_equal_sides() {
        let a = of(As::ALaw, false, &(0..=255).collect::<Vec<u8>>());
        let mu = of(As::MuLaw, false, &(0..=255).collect::<Vec<u8>>());
        assert_eq!((mu[0xff], mu[0x7f]), (0.0, 0.0));
        assert_eq!(
            (mu[0x80], mu[0x00]),
            (32_124.0 / 32_768.0, -32_124.0 / 32_768.0)
        );
        assert_eq!((a[0xd5], a[0x55]), (8.0 / 32_768.0, -8.0 / 32_768.0));
        assert_eq!(
            (a[0xaa], a[0x2a]),
            (32_256.0 / 32_768.0, -32_256.0 / 32_768.0)
        );
        for n in 0..128 {
            assert_eq!(a[n], -a[n + 128]);
            assert_eq!(mu[n], -mu[n + 128]);
        }
    }
}
