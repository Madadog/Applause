//! **CAF**, Apple's: a list of pieces, as an AIFF is, with room for any length
//! and any way of packing a sound. Plain samples, a telephone line's, ADPCM,
//! AAC and ALAC are read.

use std::io;

use crate::adpcm::{Block, Blocks};
use crate::mp4::{config, opened, spoken, About};
use crate::packed::Packed;
use crate::reader::{Body, Codec, Opened, WavInfo};
use crate::source::{bad, be32, be64, bytes, some, Src, Window};
use crate::stored::{As, Stored};
use crate::table::{aac, alac, Packet, LONGEST};
use crate::Kind;

/// What the first piece says.
struct Form {
    rate: f64,
    name: [u8; 4],
    flags: u32,
    /// Bytes and frames in a packet, where all are the same.
    bytes: u32,
    frames: u32,
    channels: u32,
    bits: u32,
}

/// The list of packets, and what is not sound of the first and the last.
struct List {
    count: u64,
    frames: u64,
    before: u64,
    sizes: Vec<u8>,
}

/// The most of a list that is read: the packets of a day of sound.
const MOST: u64 = 1 << 25;

pub(crate) fn open(mut src: Src, end: u64) -> io::Result<Opened> {
    let cannot = || bad("a kind of CAF this cannot read");
    let (mut form, mut list, mut told, mut data) = (None, None, Vec::new(), None);
    let mut at = 8;
    while at + 12 <= end {
        let head = bytes::<12>(&mut src, at)?;
        let inside = at + 12;
        // The samples may go on to the end of the file, and then say -1.
        let long = be64(&head, 4).unwrap_or(0).min(end - inside);
        match &head[..4] {
            b"desc" => {
                let b = some(&mut src, inside, 32)?;
                let word = |at| be32(&b, at).unwrap_or(0);
                form = Some(Form {
                    rate: f64::from_bits(be64(&b, 0).unwrap_or(0)),
                    name: word(8).to_be_bytes(),
                    flags: word(12),
                    bytes: word(16),
                    frames: word(20),
                    channels: word(24),
                    bits: word(28),
                });
            }
            b"pakt" => {
                let b = some(&mut src, inside, long.min(MOST) as usize)?;
                list = Some(List {
                    count: be64(&b, 0).unwrap_or(0),
                    frames: be64(&b, 8).unwrap_or(0),
                    before: be32(&b, 16).unwrap_or(0).into(),
                    sizes: b.get(24..).unwrap_or(&[]).to_vec(),
                });
            }
            b"kuki" => told = some(&mut src, inside, long.min(4_096) as usize)?,
            // Four bytes count how often it was edited.
            b"data" => data = Some((inside + 4, inside + long)),
            _ => {}
        }
        at = inside + long;
    }
    let form = form.ok_or_else(cannot)?;
    let (from, to) = data.filter(|(from, to)| from <= to).ok_or_else(cannot)?;
    let channels = u16::try_from(form.channels).map_err(|_| cannot())?;
    if channels == 0 || !(1.0..1e9).contains(&form.rate) {
        return Err(cannot());
    }
    let info = WavInfo {
        kind: Kind::Caf,
        codec: Codec::Plain,
        sample_rate: form.rate.round() as u32,
        channels,
        bits: form.bits.min(64) as u16,
        float: false,
        frames: 0,
        kbits: 0,
    };
    let how = match &form.name {
        b"lpcm" => match (form.flags & 1 != 0, form.bits) {
            (true, 32) => As::Float32,
            (true, 64) => As::Float64,
            (true, _) => return Err(cannot()),
            // As many bytes as a packet has for each channel, however few of
            // the bits are used.
            _ => As::whole(((form.bytes / form.channels).min(8) * 8) as u16).ok_or_else(cannot)?,
        },
        b"alaw" => As::ALaw,
        b"ulaw" => As::MuLaw,
        b"ima4" => return ima4(src, info, list, (from, to)),
        b"aac " | b"alac" => return packets(src, info, &form, list, &told, (from, to)),
        _ => return Err(cannot()),
    };
    let mut is = Stored {
        how,
        big: form.flags & 2 == 0,
        channels,
        at: from,
        frames: 0,
    };
    is.frames = (to - from) / is.frame_bytes();
    Ok(Opened::stored(src, info, is))
}

fn ima4<'a>(
    src: Src<'a>,
    mut info: WavInfo,
    list: Option<List>,
    place: (u64, u64),
) -> io::Result<Opened<'a>> {
    let size = 34 * u64::from(info.channels);
    let blocks = Blocks::new(src, Block::Ima4, info.channels, size, place)
        .ok_or_else(|| bad("a kind of CAF this cannot read"))?;
    let there = blocks.frames();
    let said = list.map(|l| (l.before, l.frames));
    let said = said.filter(|(before, n)| *n > 0 && before.saturating_add(*n) <= there);
    let (before, frames) = said.unwrap_or((0, there));
    (info.codec, info.bits, info.frames) = (Codec::Adpcm, 4, frames);
    let packed = Packed::new(Box::new(blocks), info.channels, before, frames);
    Ok(Opened {
        info,
        body: Body::Packed(packed),
    })
}

fn packets<'a>(
    src: Src<'a>,
    info: WavInfo,
    form: &Form,
    list: Option<List>,
    told: &[u8],
    (from, to): (u64, u64),
) -> io::Result<Opened<'a>> {
    let cannot = || bad("a kind of CAF this cannot read");
    let list = list.ok_or_else(cannot)?;
    let mut src = Window::new(src, to);
    let mut packets = Vec::new();
    let (mut at, mut byte) = (from, 0);
    while (packets.len() as u64) < list.count {
        // Seven bits to a byte, of which the highest says that more follow.
        let mut size = u64::from(form.bytes);
        if form.bytes == 0 {
            let more = list.sizes[byte.min(list.sizes.len())..].iter();
            let long = more.take(5).take_while(|b| **b >= 128).count() + 1;
            let Some(all) = list.sizes.get(byte..byte + long) else {
                break;
            };
            size = all.iter().fold(0, |n, b| n << 7 | u64::from(b & 127));
            byte += long;
        }
        if size == 0 || size > LONGEST.into() || at + size > to {
            break;
        }
        packets.push(Packet {
            at,
            size: size as u32,
        });
        at += size;
    }
    let mut about = About {
        kind: Kind::Caf,
        codec: Codec::Alac,
        rate: info.sample_rate,
        channels: info.channels,
        bits: 0,
        each: form.frames,
        before: list.before,
        frames: 0,
    };
    let decoder = if &form.name == b"aac " {
        // It is told what a track in an M4A is, or only the last of that.
        let config = match told.first() {
            Some(3) => config(told).ok_or_else(cannot)?,
            _ => told.to_vec(),
        };
        (about.rate, about.channels) = spoken(&config)?;
        about.codec = Codec::Aac;
        aac(&config)?
    } else {
        // Older ones have the boxes of a QuickTime file around it.
        let inside = if told.get(4..8) == Some(b"frma") {
            24
        } else {
            0
        };
        let told = told
            .get(inside..)
            .filter(|t| t.len() >= 24)
            .ok_or_else(cannot)?;
        about.bits = told[5].into();
        about.channels = told[9].into();
        about.each = be32(told, 0).unwrap_or(0);
        alac(told)?
    };
    if about.each == 0 || packets.is_empty() || about.channels == 0 {
        return Err(cannot());
    }
    let mut there = packets.len() as u64 * u64::from(about.each);
    if about.codec == Codec::Alac {
        // The list may leave out that the last packet is a short one.
        let last = packets[packets.len() - 1];
        let short = short(src.some(last.at, last.size.min(7) as usize)?);
        there -= u64::from(about.each - short.unwrap_or(about.each).min(about.each));
    }
    let there = there.saturating_sub(about.before);
    about.frames = match list.frames {
        0 => there,
        said => said.min(there),
    };
    Ok(opened(src, packets, decoder, about))
}

/// How many frames an ALAC packet says it has, if they are fewer than usual:
/// one bit of its twentieth place, and after three more the number.
fn short(packet: &[u8]) -> Option<u32> {
    let bits = packet
        .get(..7)?
        .iter()
        .fold(0u64, |a, b| a << 8 | u64::from(*b));
    (bits >> 36 & 1 == 1).then_some((bits >> 1) as u32)
}
