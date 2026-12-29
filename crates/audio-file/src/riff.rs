//! **WAV**, and the two ways there are of making one longer than four
//! gigabytes: RF64 (or BW64), which says the true lengths in a piece of its
//! own, and W64, which has room for them everywhere.

use std::io::{self};

use crate::adpcm::{Block, Blocks};
use crate::packed::Packed;
use crate::reader::{Body, Codec, Opened, WavInfo};
use crate::source::{bad, bytes, le16, le32, le64, some, Src};
use crate::stored::{As, Shelf, Stored};
use crate::{mpeg, Kind};

/// What the pieces of a W64 are called: four letters, and twelve bytes that are
/// the same for all but the first.
const W64_HEAD: [u8; 16] = *b"riff\x2e\x91\xcf\x11\xa5\xd6\x28\xdb\x04\xc1\x00\x00";
const W64_REST: [u8; 12] = *b"\xf3\xac\xd3\x11\x8c\xd1\x00\xc0\x4f\x8e\xdb\x8a";

/// How the pieces of one are written.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Lengths of four bytes. In an RF64 they may be too short to be true.
    Riff {
        long: bool,
    },
    W64,
}

/// Which of them begins with these bytes, if any does.
pub(crate) fn shape(head: &[u8]) -> Option<Shape> {
    let wave = head.get(8..12) == Some(b"WAVE");
    match head.get(..4)? {
        b"RIFF" if wave => Some(Shape::Riff { long: false }),
        b"RF64" | b"BW64" if wave => Some(Shape::Riff { long: true }),
        _ if head.starts_with(&W64_HEAD) => Some(Shape::W64),
        _ => None,
    }
}

/// One piece of a file: what it is called, and where what is in it lies.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub name: [u8; 4],
    pub at: u64,
    pub long: u64,
}

/// The pieces of a file, one after another.
pub(crate) struct Pieces {
    shape: Shape,
    at: u64,
    end: u64,
    /// The true length of the samples, where that is said apart.
    data: Option<u64>,
}

impl Pieces {
    pub fn new(shape: Shape, end: u64) -> Self {
        let at = match shape {
            Shape::Riff { .. } => 12,
            Shape::W64 => 40,
        };
        Self {
            shape,
            at,
            end,
            data: None,
        }
    }

    /// The next one, as far as the file goes.
    pub fn next(&mut self, src: &mut Src) -> io::Result<Option<Piece>> {
        let head = match self.shape {
            Shape::Riff { .. } => 8,
            Shape::W64 => 24,
        };
        if self.at.saturating_add(head) > self.end {
            return Ok(None);
        }
        let mut name = [0; 4];
        let (claims, step);
        match self.shape {
            Shape::Riff { long } => {
                let b = bytes::<8>(src, self.at)?;
                name.copy_from_slice(&b[..4]);
                let size = u64::from(le32(&b, 4).unwrap_or(0));
                claims = match (&name, self.data) {
                    (b"data", Some(true_size)) if size == u64::from(u32::MAX) => true_size,
                    _ => size,
                };
                if long && &name == b"ds64" {
                    self.data = le64(&bytes::<16>(src, self.at + 8)?, 8);
                }
                step = claims.saturating_add(claims & 1);
            }
            Shape::W64 => {
                let b = bytes::<24>(src, self.at)?;
                if b[4..16] == W64_REST {
                    name.copy_from_slice(&b[..4]);
                }
                // The length counts the name and itself, and the next one
                // begins at a multiple of eight.
                claims = le64(&b, 16).unwrap_or(0).saturating_sub(head);
                step = claims.saturating_add(7) & !7;
            }
        }
        let at = self.at + head;
        let long = claims.min(self.end - at);
        self.at = at.saturating_add(step);
        Ok(Some(Piece { name, at, long }))
    }
}

/// What the first piece says of the samples.
struct Form {
    tag: u16,
    channels: u16,
    rate: u32,
    /// Bytes that belong together.
    block: u16,
    bits: u16,
}

fn form(src: &mut Src, piece: Piece) -> io::Result<Option<Form>> {
    let b = some(src, piece.at, piece.long.min(40) as usize)?;
    if b.len() < 16 {
        return Ok(None);
    }
    let word = |at| le16(&b, at).unwrap_or(0);
    Ok(Some(Form {
        // "Extensible" says what it really is in the first two bytes of a GUID
        // further on.
        tag: match word(0) {
            0xfffe if b.len() >= 26 => word(24),
            tag => tag,
        },
        channels: word(2),
        rate: le32(&b, 4).unwrap_or(0),
        block: word(12),
        bits: word(14),
    }))
}

/// Read what comes before the samples. Samples that claim to be more than the
/// file holds, as in a recording cut short or one streamed with no length
/// written, are taken to be what is there.
pub(crate) fn open<'a>(mut src: Src<'a>, shape: Shape, end: u64) -> io::Result<Opened<'a>> {
    let mut pieces = Pieces::new(shape, end);
    let (mut about, mut data, mut says) = (None, None, None);
    while about.is_none() || data.is_none() {
        let Some(piece) = pieces.next(&mut src)? else {
            break;
        };
        match &piece.name {
            b"fmt " => about = form(&mut src, piece)?,
            b"fact" => says = le32(&some(&mut src, piece.at, 4)?, 0).map(u64::from),
            b"data" => data = Some(piece),
            _ => {}
        }
    }
    let about = about.ok_or_else(|| bad("WAV missing fmt chunk"))?;
    let data = data.ok_or_else(|| bad("WAV missing data chunk"))?;
    if about.channels == 0 || about.rate == 0 {
        return Err(bad("a kind of WAV this cannot read"));
    }
    let info = WavInfo {
        kind: Kind::Wav,
        codec: Codec::Plain,
        sample_rate: about.rate,
        channels: about.channels,
        bits: about.bits,
        float: false,
        frames: 0,
        kbits: 0,
    };
    match about.tag {
        2 | 0x11 => blocks(src, info, &about, data, says),
        // An MP3 with a WAV around it.
        0x55 => {
            let mut inside = mpeg::open(src, data.at, data.at + data.long)?;
            inside.info.kind = Kind::Wav;
            Ok(inside)
        }
        _ => plain(src, info, &about, data),
    }
}

fn plain<'a>(src: Src<'a>, info: WavInfo, about: &Form, data: Piece) -> io::Result<Opened<'a>> {
    let how = match (about.tag, about.bits) {
        (3, 32) => As::Float32,
        (3, 64) => As::Float64,
        (6, _) => As::ALaw,
        (7, _) => As::MuLaw,
        // Whole numbers, also for what says it is fractions of a size there is
        // none of, or that more is said where nothing is.
        (1 | 3 | 0xfffe, 1..=8) => As::Unsigned8,
        (1 | 3 | 0xfffe, bits) => {
            As::whole(bits).ok_or_else(|| bad("a kind of WAV this cannot read"))?
        }
        _ => return Err(bad("a kind of WAV this cannot read")),
    };
    let mut is = Stored {
        how,
        big: false,
        channels: info.channels,
        at: data.at,
        frames: 0,
    };
    is.frames = data.long / is.frame_bytes();
    Ok(Opened::stored(src, info, is))
}

fn blocks<'a>(
    src: Src<'a>,
    mut info: WavInfo,
    about: &Form,
    data: Piece,
    says: Option<u64>,
) -> io::Result<Opened<'a>> {
    let how = match about.tag {
        2 => Block::Microsoft,
        _ => Block::Ima,
    };
    let place = (data.at, data.at + data.long);
    let blocks = Blocks::new(src, how, about.channels, about.block.into(), place)
        .ok_or_else(|| bad("a kind of WAV this cannot read"))?;
    let there = blocks.frames();
    // The last block is filled up, and only this says by how much.
    info.frames = says.filter(|n| (1..=there).contains(n)).unwrap_or(there);
    info.codec = Codec::Adpcm;
    info.bits = 4;
    let packed = Packed::new(Box::new(blocks), about.channels, 0, info.frames);
    Ok(Opened {
        info,
        body: Body::Packed(packed),
    })
}

impl<'a> Opened<'a> {
    /// Samples that are kept as they are.
    pub(crate) fn stored(src: Src<'a>, mut info: WavInfo, is: Stored) -> Self {
        info.frames = is.frames;
        info.float = matches!(is.how, As::Float32 | As::Float64);
        info.codec = match is.how {
            As::ALaw => Codec::ALaw,
            As::MuLaw => Codec::MuLaw,
            _ => Codec::Plain,
        };
        Self {
            info,
            body: Body::Stored(Shelf::new(src, is)),
        }
    }
}
