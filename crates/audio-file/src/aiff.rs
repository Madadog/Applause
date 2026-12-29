//! **AIFF and AIFC**: a list of pieces, the highest byte of everything first.

use std::io;

use crate::adpcm::{Block, Blocks};
use crate::packed::Packed;
use crate::reader::{Body, Codec, Opened, WavInfo};
use crate::riff::Piece;
use crate::source::{bad, be16, be32, bytes, some, Src};
use crate::stored::{As, Stored};
use crate::Kind;

/// Whether these bytes begin one.
pub(crate) fn is(head: &[u8]) -> bool {
    head.starts_with(b"FORM") && matches!(head.get(8..12), Some(b"AIFF" | b"AIFC"))
}

/// The pieces, one after another.
pub(crate) struct Pieces {
    at: u64,
    end: u64,
}

impl Pieces {
    pub fn new(end: u64) -> Self {
        Self { at: 12, end }
    }

    /// The next one, as far as the file goes.
    pub fn next(&mut self, src: &mut Src) -> io::Result<Option<Piece>> {
        if self.at + 8 > self.end {
            return Ok(None);
        }
        let b = bytes::<8>(src, self.at)?;
        let claims = u64::from(be32(&b, 4).unwrap_or(0));
        let at = self.at + 8;
        self.at = at + claims + (claims & 1);
        Ok(Some(Piece {
            name: [b[0], b[1], b[2], b[3]],
            at,
            long: claims.min(self.end - at),
        }))
    }
}

/// A rate as it is written there: ten bytes, of which two say how far to move
/// the point in the rest.
fn rate(b: &[u8]) -> Option<u32> {
    let far = i32::from(be16(b, 0)? & 0x7fff) - 16_383;
    let number = f64::from(be32(b, 2)?) / f64::from(1u32 << 31);
    let rate = number * 2f64.powi(far);
    (1.0..4e9).contains(&rate).then(|| rate.round() as u32)
}

/// Read what comes before the samples.
pub(crate) fn open(mut src: Src, end: u64) -> io::Result<Opened> {
    let mut pieces = Pieces::new(end);
    let (mut about, mut data) = (None, None);
    while about.is_none() || data.is_none() {
        let Some(piece) = pieces.next(&mut src)? else {
            break;
        };
        match &piece.name {
            b"COMM" => about = Some(some(&mut src, piece.at, piece.long.min(22) as usize)?),
            b"SSND" => data = Some(piece),
            _ => {}
        }
    }
    let cannot = || bad("a kind of AIFF this cannot read");
    let about = about.ok_or_else(|| bad("AIFF: it does not say what is in it"))?;
    let data = data.ok_or_else(|| bad("AIFF: there is no sound in it"))?;
    let word = |at| be16(&about, at).unwrap_or(0);
    let (channels, bits) = (word(0), word(6));
    let sample_rate = about.get(8..18).and_then(rate).ok_or_else(cannot)?;
    if channels == 0 {
        return Err(cannot());
    }
    // The samples begin so many bytes into the piece.
    let skip = be32(&some(&mut src, data.at, 4)?, 0).unwrap_or(0);
    let from = (data.at + 8 + u64::from(skip)).min(data.at + data.long);
    let info = WavInfo {
        kind: Kind::Aiff,
        codec: Codec::Plain,
        sample_rate,
        channels,
        bits,
        float: false,
        frames: 0,
        kbits: 0,
    };
    let whole = || As::whole(bits).ok_or_else(cannot);
    let name = about.get(18..22).unwrap_or(b"NONE").to_ascii_lowercase();
    let (how, big) = match &name[..] {
        b"none" | b"twos" | b"in24" | b"in32" => (whole()?, true),
        b"sowt" | b"42ni" | b"23ni" => (whole()?, false),
        b"raw " => (As::Unsigned8, true),
        b"fl32" => (As::Float32, true),
        b"fl64" => (As::Float64, true),
        b"alaw" => (As::ALaw, true),
        b"ulaw" => (As::MuLaw, true),
        b"ima4" => return ima4(src, info, (from, data.at + data.long)),
        _ => return Err(cannot()),
    };
    let mut is = Stored {
        how,
        big,
        channels,
        at: from,
        frames: 0,
    };
    is.frames = (data.at + data.long - from) / is.frame_bytes();
    Ok(Opened::stored(src, info, is))
}

fn ima4<'a>(src: Src<'a>, mut info: WavInfo, place: (u64, u64)) -> io::Result<Opened<'a>> {
    let size = 34 * u64::from(info.channels);
    let blocks = Blocks::new(src, Block::Ima4, info.channels, size, place)
        .ok_or_else(|| bad("a kind of AIFF this cannot read"))?;
    (info.codec, info.bits, info.frames) = (Codec::Adpcm, 4, blocks.frames());
    let packed = Packed::new(Box::new(blocks), info.channels, 0, info.frames);
    Ok(Opened {
        info,
        body: Body::Packed(packed),
    })
}
