//! **MP3**: where the packets are, how many there are, and how much of what
//! comes out of them is not the sound.
//!
//! A file of them is nothing but packets, each with four bytes in front that
//! say how long it is. The first may be silent and hold what the encoder had to
//! say: the number of them, and how many samples it put before the sound and
//! after it to fill them up. A loop that is to stay a loop has to have those
//! taken off.
//!
//! Where nothing says how many there are, they are of one size in most files,
//! and then a few looked at along the way are enough to know. Only a file of
//! packets of many sizes that does not say so is gone through from end to end.

use std::io;

use crate::packed::Packed;
use crate::reader::{Body, Codec, Opened, WavInfo};
use crate::source::{bad, be32, Src, Window};
use crate::table::{mp3, Lead, Packet, Table};
use crate::Kind;

/// What the four bytes say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Head {
    /// MPEG 1, rather than 2 or 2.5, which have half the frames at half the
    /// rate or less.
    first: bool,
    rate: u32,
    /// Bits a second.
    bits: u32,
    padded: bool,
    channels: u16,
    /// Whether a sum over it follows.
    checked: bool,
}

impl Head {
    fn read(b: &[u8]) -> Option<Self> {
        let b = be32(b, 0)?;
        let (version, layer) = (b >> 19 & 3, b >> 17 & 3);
        if b >> 21 != 0x7ff || version == 1 || layer != 1 {
            return None;
        }
        let first = version == 3;
        const FIRST: [u32; 14] = [
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ];
        const REST: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        let bits = (b >> 12 & 15).checked_sub(1)? as usize;
        let bits = *if first { &FIRST } else { &REST }.get(bits)? * 1_000;
        let rate = *[44_100, 48_000, 32_000].get((b >> 10 & 3) as usize)?;
        let rate = rate >> [2, 0, 1, 0][version as usize];
        Some(Self {
            first,
            rate,
            bits,
            padded: b >> 9 & 1 == 1,
            channels: if b >> 6 & 3 == 3 { 1 } else { 2 },
            checked: b >> 16 & 1 == 0,
        })
    }

    fn frames(&self) -> u32 {
        if self.first {
            1_152
        } else {
            576
        }
    }

    /// Bytes in one like it, times `rate`.
    fn weight(&self) -> u64 {
        u64::from(self.frames() / 8) * u64::from(self.bits)
    }

    /// Bytes in it, with the four.
    fn size(&self) -> u64 {
        self.weight() / u64::from(self.rate) + u64::from(self.padded)
    }

    /// Whether both can be of one recording.
    fn like(&self, other: &Self) -> bool {
        (self.first, self.rate) == (other.first, other.rate)
    }
}

/// Goes from one packet to the next.
pub(crate) struct Scan {
    at: u64,
    first: Head,
}

impl Scan {
    fn head(&self, src: &mut Window, at: u64) -> io::Result<Option<Head>> {
        let head = src.get(at, 4)?.and_then(Head::read);
        Ok(head.filter(|h| h.like(&self.first)))
    }

    pub fn next(&mut self, src: &mut Window) -> io::Result<Option<Packet>> {
        let head = match self.head(src, self.at)? {
            Some(head) => head,
            None => match self.search(src)? {
                Some(head) => head,
                None => return Ok(None),
            },
        };
        let packet = Packet {
            at: self.at,
            size: head.size() as u32,
        };
        self.at += head.size();
        // One that the file ends in the middle of is no use.
        Ok((self.at <= src.end).then_some(packet))
    }

    /// Go over what is no packet to the next that is, if there is one: one that
    /// another follows, since four bytes alone are often found by chance.
    fn search(&mut self, src: &mut Window) -> io::Result<Option<Head>> {
        const PIECE: usize = 4_096;
        loop {
            let bytes = src.some(self.at, PIECE)?;
            if bytes.len() < 4 {
                return Ok(None);
            }
            let step = bytes.len() - 3;
            let found = (0..step).find_map(|n| {
                let head = Head::read(&bytes[n..]);
                head.filter(|h| h.like(&self.first)).map(|h| (n, h))
            });
            let Some((n, head)) = found else {
                self.at += step as u64;
                continue;
            };
            self.at += n as u64;
            let after = self.at + head.size();
            if after == src.end || self.head(src, after)?.is_some() {
                return Ok(Some(head));
            }
            self.at += 1;
        }
    }
}

/// How far into a file the first packet is looked for.
const NEAR: u64 = 1 << 18;

/// Where the first packet is: one that two more like it follow, or as many as
/// there is room for.
fn find(src: &mut Window, from: u64) -> io::Result<Option<(u64, Head)>> {
    let mut at = from;
    while at < from.saturating_add(NEAR) {
        let bytes = src.some(at, 4_096)?;
        if bytes.len() < 4 {
            return Ok(None);
        }
        let step = bytes.len() - 3;
        let found = (0..step).find_map(|n| Some((n, Head::read(&bytes[n..])?)));
        let Some((n, first)) = found else {
            at += step as u64;
            continue;
        };
        at += n as u64;
        let scan = Scan { at, first };
        let mut next = at + first.size();
        let mut more = 0;
        while more < 2 {
            match scan.head(src, next)? {
                Some(head) => next += head.size(),
                None => break,
            }
            more += 1;
        }
        // At the very beginning of a file one alone is no accident.
        let ends = next + 4 > src.end;
        if more == 2 || ends && (more > 0 || at == from) {
            return Ok(Some((at, first)));
        }
        at += 1;
    }
    Ok(None)
}

/// What the encoder had to say.
#[derive(Debug, Default, PartialEq, Eq)]
struct Says {
    packets: Option<u32>,
    bytes: Option<u32>,
    /// Samples before the sound and after it, where they are said.
    around: Option<(u32, u32)>,
}

impl Says {
    /// Read it from a packet, if that is what it holds.
    fn read(head: &Head, packet: &[u8]) -> Option<Self> {
        let aside = match (head.first, head.channels) {
            (true, 1) | (false, 2) => 17,
            (true, _) => 32,
            (false, _) => 9,
        };
        let sum = if head.checked { 2 } else { 0 };
        for at in [4 + aside, 4 + aside + sum] {
            if matches!(packet.get(at..at + 4), Some(b"Xing" | b"Info")) {
                return Some(Self::xing(&packet[at..]));
            }
        }
        (packet.get(36..40)? == b"VBRI").then(|| Self {
            packets: be32(packet, 50),
            bytes: be32(packet, 46),
            around: None,
        })
    }

    fn xing(b: &[u8]) -> Self {
        let flags = be32(b, 4).unwrap_or(0);
        let mut at = 8;
        let mut word = |flag: u32, size: usize| {
            let there = flags & flag != 0;
            let word = be32(b, at).filter(|_| there);
            at += if there { size } else { 0 };
            word
        };
        let (packets, bytes) = (word(1, 4), word(2, 4));
        let _ = (word(4, 100), word(8, 4));
        // LAME's own, which others have taken up: a name, and twelve bits each.
        let name = b.get(at..at + 4);
        let known = matches!(name, Some(b"LAME" | b"Lavf" | b"Lavc" | b"L3.9"));
        let around = b.get(at + 21..at + 24).filter(|_| known).map(|b| {
            let both = u32::from_be_bytes([0, b[0], b[1], b[2]]);
            (both >> 12, both & 0xfff)
        });
        Self {
            packets,
            bytes,
            around,
        }
    }
}

/// Where the packets end, before what other programs put behind them.
fn end(src: &mut Window) -> io::Result<u64> {
    let mut end = src.end;
    if end >= 128 && src.get(end - 128, 3)? == Some(b"TAG") {
        end -= 128;
    }
    if end >= 32 {
        if let Some(b) = src.get(end - 32, 32)? {
            if b.starts_with(b"APETAGEX") {
                let long = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
                let head = if b[23] & 0x80 != 0 { 32 } else { 0 };
                end = end.saturating_sub(u64::from(long) + head);
            }
        }
    }
    Ok(end)
}

/// How many packets there are from `at` on, if all are of one size, and `None`
/// if they are not.
fn even(src: &mut Window, at: u64, first: &Head) -> io::Result<Option<u64>> {
    let (weight, rate) = (first.weight(), u64::from(first.rate));
    let count = (src.end.saturating_sub(at) * rate + weight / 2) / weight;
    let mut looked = [0; 12];
    for (n, k) in looked.iter_mut().enumerate() {
        *k = match n {
            0..=7 => n as u64 + 1,
            _ => count.saturating_sub(1) * (n as u64 - 7) / 4,
        };
    }
    for k in looked.into_iter().filter(|k| *k < count) {
        // Which of them have a byte more is the encoder's to choose.
        let near = at + k * weight / rate;
        let mut found = false;
        for place in [near, near + 1, near - 1] {
            let head = src.get(place, 4)?.and_then(Head::read);
            found |= head.is_some_and(|h| h.like(first) && h.bits == first.bits);
        }
        if !found {
            return Ok(None);
        }
    }
    Ok(Some(count))
}

/// Samples it takes a decoder to say anything.
const SLOW: u64 = 529;

/// The packets from `from` to `end` of a file.
pub(crate) fn open(src: Src, from: u64, end_of_file: u64) -> io::Result<Opened> {
    let mut src = Window::new(src, end_of_file);
    let (mut at, first) = find(&mut src, from)?.ok_or_else(|| bad("not a sound this can read"))?;
    src.end = end(&mut src)?.max(at);

    let says = src.some(at, first.size() as usize)?;
    let says = Says::read(&first, says);
    if says.is_some() {
        at += first.size();
    }
    let says = says.unwrap_or_default();
    let there = src.end.saturating_sub(at);
    // A file that was cut since says more than is true.
    let cut = says
        .bytes
        .is_some_and(|b| u64::from(b) > there + 2 * first.size());
    let said = says.packets.map(u64::from);
    let said = said.filter(|n| !cut && *n > 0 && *n <= there / 24 + 1);
    // Where the first packet is not sound, the next one says what size they are.
    let next = src.get(at, 4)?.and_then(Head::read).unwrap_or(first);
    let count = match said {
        Some(count) => count,
        None => match even(&mut src, at, &next)? {
            Some(count) => count,
            None => {
                let mut scan = Scan { at, first };
                let mut count = 0;
                while scan.next(&mut src)?.is_some() {
                    count += 1;
                }
                count
            }
        },
    };
    if count == 0 {
        return Err(bad("there is no sound in it"));
    }

    let all = count * u64::from(first.frames());
    let (before, after) = match says.around {
        Some((before, after)) if said.is_some() => {
            let (before, after) = (u64::from(before) + SLOW, u64::from(after));
            (before, after.saturating_sub(SLOW))
        }
        Some((before, _)) => (u64::from(before) + SLOW, 0),
        None => (0, 0),
    };
    let info = WavInfo {
        kind: Kind::Mp3,
        codec: Codec::Mp3,
        sample_rate: first.rate,
        channels: first.channels,
        bits: 0,
        float: false,
        frames: all.saturating_sub(before + after),
        kbits: crate::reader::kbits(there, all, first.rate),
    };
    let scan = Scan { at, first };
    let table = Table::new(
        src,
        Vec::new(),
        Some(scan),
        mp3(first.rate)?,
        first.channels,
        first.frames(),
        // A packet may begin in the ones before it, up to 511 bytes back.
        Lead::Bytes(511),
    );
    Ok(Opened {
        info,
        body: Body::Packed(Packed::new(
            Box::new(table),
            first.channels,
            before,
            info.frames,
        )),
    })
}
