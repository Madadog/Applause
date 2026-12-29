//! **Ogg**, with Vorbis or Opus in it: pages of up to 64 KB, each of which says
//! how many samples there have been when it ends.
//!
//! That is where the length comes from (the last page has it), and what takes
//! off the samples that only fill up the last packet, and those before the
//! sound begins. It is also how a place is found again, without unpacking what
//! comes before it.

use std::collections::VecDeque;
use std::io;

use ruopus::ogg::OggOpusStreamDecoder;
use symphonia_core::codecs::audio::well_known::CODEC_ID_VORBIS;
use symphonia_core::codecs::audio::{AudioCodecParameters, AudioDecoderOptions};
use symphonia_core::packet::PacketRef;
use symphonia_core::units::{Duration, Timestamp};

use crate::packed::{Packed, Unpack};
use crate::reader::{kbits, Body, Codec, Opened, WavInfo};
use crate::source::{bad, le32, le64, Src, Window};
use crate::table::{said, Decoder};
use crate::Kind;

/// What stands for no number on a page that no packet ends in.
const NONE: u64 = u64::MAX;

/// The longest packet that is put together, which is far more than any has.
const LONGEST: usize = 1 << 20;

/// One page.
struct Page {
    /// The packets that end in it, the first of which may have begun before.
    packets: Vec<Vec<u8>>,
    /// Samples there have been by its end.
    past: u64,
    last: bool,
}

/// What is in front of a page's packets.
struct Front {
    flags: u8,
    past: u64,
    serial: u32,
    /// How long each part of it is. Parts of 255 bytes go on in the next.
    parts: Vec<u8>,
    /// Where the parts begin, and where the page ends.
    inside: u64,
    end: u64,
}

fn front(src: &mut Window, at: u64) -> io::Result<Option<Front>> {
    let Some(head) = src.get(at, 27)?.filter(|b| b.starts_with(b"OggS\0")) else {
        return Ok(None);
    };
    let (flags, count) = (head[5], usize::from(head[26]));
    let (past, serial) = (le64(head, 6), le32(head, 14));
    let Some(parts) = src.get(at + 27, count)?.map(<[u8]>::to_vec) else {
        return Ok(None);
    };
    let inside = at + 27 + count as u64;
    let long: u64 = parts.iter().map(|n| u64::from(*n)).sum();
    Ok(Some(Front {
        flags,
        past: past.unwrap_or(NONE),
        serial: serial.unwrap_or(0),
        parts,
        inside,
        end: inside + long,
    }))
}

/// The next page of `serial` from `at` on, over whatever is damaged.
fn find(src: &mut Window, mut at: u64, serial: Option<u32>) -> io::Result<Option<(u64, Front)>> {
    loop {
        if let Some(front) = front(src, at)? {
            if serial.is_none_or(|s| s == front.serial) {
                return Ok(Some((at, front)));
            }
            at = front.end;
            continue;
        }
        at += 1;
        loop {
            let bytes = src.some(at, 4_096)?;
            if bytes.len() < 4 {
                return Ok(None);
            }
            if let Some(n) = bytes.windows(4).position(|b| b == b"OggS") {
                at += n as u64;
                break;
            }
            at += bytes.len() as u64 - 3;
        }
    }
}

/// The packets of one stream in the file, a page at a time.
struct Pages<'a> {
    src: Window<'a>,
    serial: u32,
    at: u64,
    /// What there is of a packet that goes on in the next page.
    part: Option<Vec<u8>>,
}

impl Pages<'_> {
    fn next(&mut self) -> io::Result<Option<Page>> {
        let Some((_, front)) = find(&mut self.src, self.at, Some(self.serial))? else {
            return Ok(None);
        };
        self.at = front.end;
        let goes_on = front.flags & 1 != 0;
        let mut page = Page {
            packets: Vec::new(),
            past: front.past,
            last: front.flags & 4 != 0,
        };
        // One that has lost its beginning is left out.
        let mut now = match (goes_on, self.part.take()) {
            (true, part) => part,
            (false, _) => Some(Vec::new()),
        };
        let mut at = front.inside;
        let Some(bytes) = self.src.get(at, (front.end - at) as usize)? else {
            return Ok(None);
        };
        for n in &front.parts {
            let n = usize::from(*n);
            let from = (at - front.inside) as usize;
            at += n as u64;
            if let Some(packet) = &mut now {
                packet.extend(&bytes[from..from + n]);
            }
            if n < 255 {
                page.packets.extend(now.replace(Vec::new()));
            }
        }
        let open = front.parts.last() == Some(&255);
        self.part = now.filter(|p| open && p.len() < LONGEST);
        Ok(Some(page))
    }
}

/// How many samples there have been at the end of the last page, which is
/// looked for from the end backwards.
fn last(src: &mut Window, from: u64, serial: u32) -> io::Result<Option<u64>> {
    let mut end = src.end;
    while end > from {
        let start = end.saturating_sub(65_536).max(from);
        let (mut at, mut found) = (start, None);
        while let Some((_, front)) = find(src, at, Some(serial))? {
            // A page that is cut short has not all it counts.
            if front.past != NONE && front.end <= src.end {
                found = Some(front.past);
            }
            at = front.end;
            if at >= end {
                break;
            }
        }
        if found.is_some() {
            return Ok(found);
        }
        end = start;
    }
    Ok(None)
}

pub(crate) fn open(src: Src, end: u64) -> io::Result<Opened> {
    let mut src = Window::new(src, end);
    let mut at = 0;
    // The first page of every stream in it comes before anything else.
    while let Some((place, front)) = find(&mut src, at, None)? {
        if front.flags & 2 == 0 {
            break;
        }
        let head = src.some(front.inside, 8)?;
        if head.starts_with(b"\x01vorbis") {
            return vorbis(src, place, front.serial);
        }
        if head.starts_with(b"OpusHead") {
            return opus(src);
        }
        at = front.end;
    }
    Err(bad("a kind of OGG this cannot read"))
}

/// The two packets a Vorbis decoder is told, one after the other.
fn told(pages: &mut Pages) -> io::Result<(Vec<u8>, VecDeque<Page>)> {
    let mut heads: Vec<Vec<u8>> = Vec::new();
    while let Some(mut page) = pages.next()? {
        let more = 3 - heads.len();
        let rest = page.packets.split_off(more.min(page.packets.len()));
        heads.append(&mut page.packets);
        if heads.len() == 3 {
            let mut left = VecDeque::new();
            if !rest.is_empty() {
                page.packets = rest;
                left.push_back(page);
            }
            // The one between them is remarks.
            let setup = heads.pop().unwrap_or_default();
            let mut told = heads.swap_remove(0);
            told.extend(setup);
            return Ok((told, left));
        }
    }
    Err(bad("OGG: it is cut short"))
}

fn vorbis(src: Window, at: u64, serial: u32) -> io::Result<Opened> {
    let mut pages = Pages {
        src,
        serial,
        at,
        part: None,
    };
    let (told, mut ready) = told(&mut pages)?;
    let (channels, rate, sizes) = match (told.get(11), le32(&told, 12), told.get(28)) {
        (Some(channels), Some(rate), Some(sizes)) => (*channels, rate, *sizes),
        _ => return Err(bad("OGG: it is damaged")),
    };
    let mut about = AudioCodecParameters::new();
    about
        .for_codec(CODEC_ID_VORBIS)
        .with_extra_data(told.into());
    let how = AudioDecoderOptions::default();
    let decoder = symphonia_codec_vorbis::VorbisDecoder::try_new(&about, &how).map_err(said)?;

    let sound = pages.at;
    if ready.is_empty() {
        ready.extend(pages.next()?);
    }
    let end = last(&mut pages.src, sound, serial)?;
    let long = pages.src.end - at;
    // Most files begin at nothing. One cut out of a longer one, or out of a
    // broadcast, has counted more by its first page than can be in it.
    let first = ready.front();
    let most = first.map_or(0, |p| p.packets.len() as u64) << (sizes >> 4) >> 1;
    let late = first.is_some_and(|p| p.past != NONE && p.past > most);
    let channels = u16::from(channels);
    let mut from = Vorbis {
        pages,
        start: sound,
        ready,
        decoder: Box::new(decoder),
        channels: channels.into(),
        past: 0,
        begun: false,
    };
    let mut before = 0;
    if late {
        before = from.more(&mut Vec::new())?.unwrap_or(0);
        from.go(0)?;
    }
    let frames = end.map_or(0, |end| end.saturating_sub(before));
    let mut packed = Packed::new(Box::new(from), channels, before, frames);
    if end.is_none() {
        packed.count()?;
    }
    Ok(Opened {
        info: WavInfo {
            kind: Kind::Ogg,
            codec: Codec::Vorbis,
            sample_rate: rate,
            channels,
            bits: 0,
            float: false,
            frames: packed.frames,
            kbits: kbits(long, packed.frames, rate),
        },
        body: Body::Packed(packed),
    })
}

struct Vorbis<'a> {
    pages: Pages<'a>,
    /// Where the page after the heads is.
    start: u64,
    /// Pages that were read and are not unpacked.
    ready: VecDeque<Page>,
    decoder: Decoder,
    channels: usize,
    /// Samples there have been, as the pages count them.
    past: u64,
    /// Whether anything was unpacked since it was last gone to a place.
    begun: bool,
}

impl Vorbis<'_> {
    fn page(&mut self) -> io::Result<Option<Page>> {
        match self.ready.pop_front() {
            Some(page) => Ok(Some(page)),
            None => self.pages.next(),
        }
    }
}

impl Unpack for Vorbis<'_> {
    /// All of one page, since only its end is numbered.
    fn more(&mut self, out: &mut Vec<f32>) -> io::Result<Option<u64>> {
        loop {
            let Some(page) = self.page()? else {
                return Ok(None);
            };
            for packet in &page.packets {
                let packet = PacketRef::new(0, Timestamp::ZERO, Duration::ZERO, packet);
                // One that is damaged gives nothing, and the page's number says
                // where the rest belongs.
                let Ok(got) = self.decoder.decode_ref(&packet) else {
                    continue;
                };
                if got.num_planes() != self.channels {
                    continue;
                }
                let from = out.len();
                out.resize(from + got.samples_interleaved(), 0.0);
                got.copy_to_slice_interleaved(&mut out[from..]);
            }
            let long = (out.len() / self.channels) as u64;
            let from = match page.past {
                NONE => self.past,
                // The last is filled up with what is not the sound.
                past if page.last && self.begun => {
                    out.truncate(past.saturating_sub(self.past).min(long) as usize * self.channels);
                    self.past
                }
                past if page.last && past < long => {
                    out.truncate(past as usize * self.channels);
                    0
                }
                // And the first may begin before the sound does.
                past => {
                    let over = long.saturating_sub(past) as usize;
                    out.drain(..over * self.channels);
                    past.saturating_sub(long)
                }
            };
            self.begun = true;
            self.past = from + (out.len() / self.channels) as u64;
            if !out.is_empty() {
                return Ok(Some(from));
            }
        }
    }

    fn go(&mut self, frame: u64) -> io::Result<()> {
        self.decoder.reset();
        self.begun = false;
        if frame < self.past || !self.ready.is_empty() {
            self.ready.clear();
            self.pages.at = self.start;
            self.past = 0;
        }
        self.pages.part = None;
        // The first packet unpacked gives nothing, so it has to be in a page
        // that ends well before. It is not to be the last one either, since how
        // much of that is sound is only known from the one before it.
        let (mut at, mut past) = (self.pages.at, self.past);
        let mut before = (at, past);
        while let Some((_, front)) = find(&mut self.pages.src, at, Some(self.pages.serial))? {
            if front.past != NONE && front.past.saturating_add(NEAR) > frame {
                if front.flags & 4 != 0 {
                    (at, past) = before;
                }
                break;
            }
            before = (at, past);
            at = front.end;
            if front.past != NONE {
                past = front.past;
            }
        }
        (self.pages.at, self.past) = (at, past);
        Ok(())
    }
}

/// How long before a place unpacking begins, in samples: the longest packet.
const NEAR: u64 = 8_192;

struct Opus<'a> {
    from: OggOpusStreamDecoder<Src<'a>>,
    channels: usize,
    long: u64,
    damaged: usize,
}

fn wrong(e: ruopus::ogg::OggStreamError) -> io::Error {
    match e {
        ruopus::ogg::OggStreamError::Io(e) => e,
        e => bad(e.to_string()),
    }
}

fn opus(src: Window) -> io::Result<Opened> {
    let bytes = src.end;
    let mut from = OggOpusStreamDecoder::new(src.whole()?).map_err(wrong)?;
    let channels = from.channels() as u16;
    let said = from.duration().map_err(wrong)?;
    let long = said.unwrap_or(u64::MAX);
    let from = Opus {
        from,
        channels: channels.into(),
        long,
        damaged: 0,
    };
    let mut packed = Packed::new(Box::new(from), channels, 0, said.unwrap_or(0));
    if said.is_none() {
        packed.count()?;
    }
    Ok(Opened {
        info: WavInfo {
            kind: Kind::Opus,
            codec: Codec::Opus,
            sample_rate: 48_000,
            channels,
            bits: 0,
            float: false,
            frames: packed.frames,
            kbits: kbits(bytes, packed.frames, 48_000),
        },
        body: Body::Packed(packed),
    })
}

impl Unpack for Opus<'_> {
    fn more(&mut self, out: &mut Vec<f32>) -> io::Result<Option<u64>> {
        use ruopus::ogg::OggStreamError::Packet;
        out.resize(4_096 * self.channels, 0.0);
        loop {
            let at = self.from.position();
            match self.from.read_frames(out) {
                Ok(0) => return Ok(None),
                Ok(n) => {
                    out.truncate(n * self.channels);
                    return Ok(Some(at));
                }
                // One packet that is damaged is not the end of it, and many are.
                Err(Packet(_)) if self.damaged < 1_000 => self.damaged += 1,
                Err(Packet(e)) => return Err(bad(e.to_string())),
                Err(ruopus::ogg::OggStreamError::Io(e)) => return Err(e),
                Err(_) => return Ok(None),
            }
        }
    }

    fn go(&mut self, frame: u64) -> io::Result<()> {
        self.from.seek(frame.min(self.long)).map_err(wrong)
    }
}
