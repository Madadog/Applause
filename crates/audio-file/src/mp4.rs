//! **M4A and MP4**: boxes in boxes, among which are the packets of a sound and
//! several tables that together say where each of them is.
//!
//! Only the first track that is a sound is looked at, and of the rest no more
//! than how long it is, so that the sound of a film costs what the sound does.
//! A file may also be written in fragments, each with a table of its own.
//!
//! An AAC encoder begins with a packet or two of nothing. How much of it, an
//! edit list says in some files, and a remark by iTunes in others.

use std::io;

use crate::packed::Packed;
use crate::reader::{kbits, Body, Codec, Opened, WavInfo};
use crate::source::{bad, be16, be32, be64, Src, Window};
use crate::table::{aac, alac, Decoder, Lead, Packet, Table, LONGEST};
use crate::Kind;

/// One box: what it is called, and where what is in it begins and ends.
#[derive(Clone, Copy, Debug)]
struct Inside {
    name: [u8; 4],
    /// Where the box itself begins.
    from: u64,
    at: u64,
    end: u64,
}

/// The boxes from `at` to `end`.
fn boxes(src: &mut Window, mut at: u64, end: u64) -> io::Result<Vec<Inside>> {
    let mut all = Vec::new();
    // No file worth reading has as many in one.
    while at + 8 <= end && all.len() < 65_536 {
        let Some(head) = src.get(at, 8)?.map(<[u8]>::to_vec) else {
            break;
        };
        let (short, mut inside) = (be32(&head, 0).unwrap_or(0), at + 8);
        let size = match short {
            // To the end of the file.
            0 => end - at,
            1 => {
                inside += 8;
                src.get(at + 8, 8)?.and_then(|b| be64(b, 0)).unwrap_or(0)
            }
            n => n.into(),
        };
        if size < inside - at {
            break;
        }
        let past = at.saturating_add(size);
        all.push(Inside {
            name: [head[4], head[5], head[6], head[7]],
            from: at,
            at: inside,
            end: past.min(end),
        });
        at = past;
    }
    Ok(all)
}

/// The box that `path` leads to from what is between `at` and `end`.
fn find(src: &mut Window, inside: Inside, path: &[&[u8; 4]]) -> io::Result<Option<Inside>> {
    let mut now = inside;
    for name in path {
        let all = boxes(src, now.at, now.end)?;
        match all.into_iter().find(|b| b.name == **name) {
            Some(b) => now = b,
            None => return Ok(None),
        }
    }
    Ok(Some(now))
}

/// The most of one box that is held at once: the tables of a day of sound.
const MOST: usize = 1 << 25;

/// All that is in one.
fn all(src: &mut Window, b: Inside) -> io::Result<Vec<u8>> {
    Ok(src
        .some(b.at, (b.end - b.at).min(MOST as u64) as usize)?
        .to_vec())
}

fn leaf(src: &mut Window, inside: Inside, path: &[&[u8; 4]]) -> io::Result<Vec<u8>> {
    match find(src, inside, path)? {
        Some(b) => all(src, b),
        None => Ok(Vec::new()),
    }
}

/// A sound in the file, before it is known where its packets are.
struct Track {
    id: u32,
    /// What its times are counted in, a second.
    scale: u32,
    table: Inside,
    codec: Codec,
    /// What the decoder needs to know.
    config: Vec<u8>,
    rate: u32,
    channels: u16,
    bits: u16,
    /// Frames in a packet.
    each: u32,
    /// From where, in the times above, and for how long in those of the film.
    edit: Option<(u64, u64)>,
}

/// Look at one track. `None` if it is no sound.
fn track(src: &mut Window, trak: Inside) -> io::Result<Option<Track>> {
    let handler = leaf(src, trak, &[b"mdia", b"hdlr"])?;
    if handler.get(8..12) != Some(b"soun") {
        return Ok(None);
    }
    let Some(table) = find(src, trak, &[b"mdia", b"minf", b"stbl"])? else {
        return Ok(None);
    };
    let head = leaf(src, trak, &[b"tkhd"])?;
    let long = head.first() == Some(&1);
    let times = leaf(src, trak, &[b"mdia", b"mdhd"])?;
    let scale = be32(&times, if times.first() == Some(&1) { 20 } else { 12 });
    let edits = leaf(src, trak, &[b"edts", b"elst"])?;
    let (codec, about) = entry(src, table)?;
    let mut track = Track {
        id: be32(&head, if long { 20 } else { 12 }).unwrap_or(0),
        scale: scale.unwrap_or(0),
        table,
        codec,
        config: about,
        rate: 0,
        channels: 0,
        bits: 0,
        each: 1_024,
        edit: edit(&edits),
    };
    match codec {
        Codec::Alac => {
            let c = &track.config;
            let known = c.len() >= 24;
            let known = known.then(|| (be32(c, 0), c[5], c[9], be32(c, 20)));
            let Some((Some(each), bits, channels, Some(rate))) = known else {
                return Err(bad("M4A: it does not say how it was packed"));
            };
            (track.each, track.rate) = (each, rate);
            (track.bits, track.channels) = (bits.into(), channels.into());
        }
        _ => {
            (track.rate, track.channels) = spoken(&track.config)?;
            // Some do not say so except by lasting twice as long.
            if track.scale == 2 * track.rate {
                return Err(bad(HALF));
            }
        }
    }
    if track.rate == 0 || track.channels == 0 || track.each == 0 {
        return Err(bad("M4A: it does not say how it was packed"));
    }
    Ok(Some(track))
}

/// How a track was packed, and what there is to know about that.
fn entry(src: &mut Window, table: Inside) -> io::Result<(Codec, Vec<u8>)> {
    let Some(list) = find(src, table, &[b"stsd"])? else {
        return Err(bad("M4A: it does not say how it was packed"));
    };
    let of = boxes(src, list.at + 8, list.end)?;
    let Some(entry) = of.first().copied() else {
        return Err(bad("M4A: it does not say how it was packed"));
    };
    let head = src.some(entry.at, 28)?;
    // QuickTime has more to say before the boxes begin.
    let past = 28
        + match be16(head, 8) {
            Some(1) => 16,
            Some(2) => 36,
            _ => 0,
        };
    let inside = Inside {
        at: (entry.at + past).min(entry.end),
        ..entry
    };
    match &entry.name {
        b"mp4a" => {
            let mut es = leaf(src, inside, &[b"esds"])?;
            if es.is_empty() {
                es = leaf(src, inside, &[b"wave", b"esds"])?;
            }
            let config = config(es.get(4..).unwrap_or(&[]));
            let config = config.ok_or_else(|| bad("a kind of M4A this cannot read"))?;
            Ok((Codec::Aac, config))
        }
        b"alac" => {
            let mut cookie = leaf(src, inside, &[b"alac"])?;
            if cookie.is_empty() {
                cookie = leaf(src, inside, &[b"wave", b"alac"])?;
            }
            Ok((Codec::Alac, cookie.get(4..).unwrap_or(&[]).to_vec()))
        }
        b"enca" | b"drms" => Err(bad("it is locked by who sold it")),
        _ => Err(bad("a kind of M4A this cannot read")),
    }
}

/// What the decoder needs, out of the boxes in a box that are written another
/// way.
pub(crate) fn config(es: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let mut next = |want: u8| -> Option<usize> {
        if *es.get(at)? != want {
            return None;
        }
        at += 1;
        let mut long = 0usize;
        for _ in 0..4 {
            let b = *es.get(at)?;
            at += 1;
            long = long << 7 | usize::from(b & 127);
            if b < 128 {
                break;
            }
        }
        let inside = at;
        // What comes before the next one inside.
        at += match want {
            3 => {
                3 + match *es.get(at + 2)? {
                    flags => {
                        let (other, url) = (flags >> 7 & 1, flags >> 6 & 1);
                        let url = if url == 1 {
                            1 + usize::from(*es.get(at + 3)?)
                        } else {
                            0
                        };
                        usize::from(other) * 2 + url + usize::from(flags >> 5 & 1) * 2
                    }
                }
            }
            4 => 13,
            _ => 0,
        };
        Some(if want == 5 { long } else { inside })
    };
    next(3)?;
    let about = next(4)?;
    // MPEG-4 and MPEG-2 AAC. Others are packed this way too, and not read.
    if !matches!(es.get(about)?, 0x40 | 0x66..=0x68) {
        return None;
    }
    let long = next(5)?;
    es.get(at..at + long).map(<[u8]>::to_vec)
}

/// The upper half of the sound is only described in these. What is left without
/// it is dull, which is worse than being told.
const HALF: &str = "HE-AAC cannot be read, only plain AAC";

/// The rate and the channels in what an AAC decoder is told.
pub(crate) fn spoken(config: &[u8]) -> io::Result<(u32, u16)> {
    let eight = config.iter().copied().chain([0; 8]).take(8);
    let bits = eight.fold(0u64, |a, b| a << 8 | u64::from(b));
    let mut at = 0;
    let mut take = |n: u32| {
        at += n;
        (bits >> (64 - at) & ((1 << n) - 1)) as u32
    };
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let kind = take(5);
    let rate = match take(4) {
        15 => take(24),
        n => RATES.get(n as usize).copied().unwrap_or(0),
    };
    let channels = take(4) as u16;
    take(3);
    // Where a plain one ends, one that has more to it goes on.
    let more = take(11) == 0x2b7 && take(5) == 5 && take(1) == 1;
    match (kind, channels) {
        (5 | 29, _) => Err(bad(HALF)),
        (2, _) if more => Err(bad(HALF)),
        (2, 1 | 2) => Ok((rate, channels)),
        (2, _) => Err(bad("AAC of more than two channels cannot be read")),
        _ => Err(bad("a kind of AAC this cannot read")),
    }
}

/// From where in the track, and for how long, the first edit that is one plays.
fn edit(b: &[u8]) -> Option<(u64, u64)> {
    let long = *b.first()? == 1;
    let count = be32(b, 4)?.min(16) as usize;
    (0..count).find_map(|n| match long {
        true => {
            let at = 8 + n * 20;
            let from = be64(b, at + 8)?;
            (from >> 63 == 0).then_some((from, be64(b, at)?))
        }
        false => {
            let at = 8 + n * 12;
            let from = be32(b, at + 4)?;
            (from >> 31 == 0).then_some((from.into(), be32(b, at)?.into()))
        }
    })
}

/// What iTunes says of the sound in a remark: how many frames come before it,
/// and how many it has.
fn remark(src: &mut Window, moov: Inside) -> io::Result<Option<(u64, u64)>> {
    // More than one program may have written remarks, each its own.
    for b in boxes(src, moov.at, moov.end)? {
        if &b.name != b"udta" {
            continue;
        }
        if let Some(meta) = find(src, b, &[b"meta"])? {
            let at = meta.at + 4;
            if let Some(list) = find(src, Inside { at, ..meta }, &[b"ilst"])? {
                if let Some(said) = remarked(src, list)? {
                    return Ok(Some(said));
                }
            }
        }
    }
    Ok(None)
}

fn remarked(src: &mut Window, list: Inside) -> io::Result<Option<(u64, u64)>> {
    for b in boxes(src, list.at, list.end)? {
        if &b.name != b"----" || !leaf(src, b, &[b"name"])?.ends_with(b"iTunSMPB") {
            continue;
        }
        let said = leaf(src, b, &[b"data"])?;
        let said = String::from_utf8_lossy(said.get(8..).unwrap_or(&[])).into_owned();
        let mut words = said.split_whitespace().skip(1);
        let mut word = || u64::from_str_radix(words.next()?, 16).ok();
        let (before, _, long) = (word(), word(), word());
        return Ok(before.zip(long).filter(|(_, long)| *long > 0));
    }
    Ok(None)
}

/// The packets a table lists, and how long all of them are in the track's time.
fn listed(src: &mut Window, table: Inside) -> io::Result<(Vec<Packet>, u64)> {
    let sizes = leaf(src, table, &[b"stsz"])?;
    let places = leaf(src, table, &[b"stco"])?;
    let far = leaf(src, table, &[b"co64"])?;
    let groups = leaf(src, table, &[b"stsc"])?;
    let times = leaf(src, table, &[b"stts"])?;

    let same = be32(&sizes, 4).unwrap_or(0);
    let count = be32(&sizes, 8).unwrap_or(0) as usize;
    let size = |n: usize| match same {
        0 => be32(&sizes, 12 + 4 * n),
        _ => Some(same),
    };
    let place = |n: usize| match far.is_empty() {
        true => be32(&places, 8 + 4 * n).map(u64::from),
        false => be64(&far, 8 + 8 * n),
    };
    let mut packets = Vec::new();
    let mut group = 0;
    let mut chunk = 0;
    'all: while let Some(mut at) = place(chunk) {
        // Each line holds from a chunk on, until the next one's.
        while be32(&groups, 8 + 12 * (group + 1)).is_some_and(|n| n as usize <= chunk + 1) {
            group += 1;
        }
        let Some(in_it) = be32(&groups, 12 + 12 * group) else {
            break;
        };
        for _ in 0..in_it {
            let Some(size) = size(packets.len()).filter(|_| packets.len() < count) else {
                break 'all;
            };
            // What is cut off is not there, nor is what comes after it.
            if size > LONGEST || size == 0 || at.saturating_add(size.into()) > src.end {
                break 'all;
            }
            packets.push(Packet { at, size });
            at += u64::from(size);
        }
        chunk += 1;
    }
    let mut time = 0u64;
    let mut left = packets.len() as u64;
    for line in times.get(8..).unwrap_or(&[]).chunks_exact(8) {
        let n = u64::from(be32(line, 0).unwrap_or(0)).min(left);
        time = time.saturating_add(n * u64::from(be32(line, 4).unwrap_or(0)));
        left -= n;
    }
    Ok((packets, time))
}

/// The packets of a file in fragments.
fn fragments(src: &mut Window, moov: Inside, id: u32) -> io::Result<(Vec<Packet>, u64)> {
    let mut packets = Vec::new();
    let mut time = 0u64;
    // What holds for every packet of a track that says nothing else.
    let mut usual = (0, 0);
    if let Some(more) = find(src, moov, &[b"mvex"])? {
        for b in boxes(src, more.at, more.end)? {
            let t = all(src, b)?;
            if &b.name == b"trex" && be32(&t, 4) == Some(id) {
                usual = (be32(&t, 12).unwrap_or(0), be32(&t, 16).unwrap_or(0));
            }
        }
    }
    for moof in boxes(src, 0, src.end)? {
        if &moof.name != b"moof" {
            continue;
        }
        for traf in boxes(src, moof.at, moof.end)? {
            let head = leaf(src, traf, &[b"tfhd"])?;
            if &traf.name != b"traf" || be32(&head, 4) != Some(id) {
                continue;
            }
            let flags = be32(&head, 0).unwrap_or(0);
            let mut at = 8;
            let mut word = |flag: u32, size: usize| {
                let from = at;
                let there = flags & flag != 0;
                at += if there { size } else { 0 };
                there.then_some(from)
            };
            let base = word(1, 8).and_then(|at| be64(&head, at));
            word(2, 4);
            let long = word(8, 4).and_then(|at| be32(&head, at)).unwrap_or(usual.0);
            let size = word(16, 4)
                .and_then(|at| be32(&head, at))
                .unwrap_or(usual.1);
            let base = base.unwrap_or(moof.from);
            let mut next = base;
            for b in boxes(src, traf.at, traf.end)? {
                if &b.name != b"trun" {
                    continue;
                }
                let run = all(src, b)?;
                time = time.saturating_add(run_of(
                    &run,
                    base,
                    (long, size),
                    &mut next,
                    src.end,
                    &mut packets,
                ));
            }
        }
    }
    Ok((packets, time))
}

/// The packets of one run, and how long they are.
fn run_of(
    run: &[u8],
    base: u64,
    usual: (u32, u32),
    next: &mut u64,
    end: u64,
    packets: &mut Vec<Packet>,
) -> u64 {
    let flags = be32(run, 0).unwrap_or(0);
    let count = be32(run, 4).unwrap_or(0);
    let mut at = 8;
    if flags & 1 != 0 {
        let by = be32(run, at).unwrap_or(0) as i32;
        *next = base.saturating_add_signed(by.into());
        at += 4;
    }
    at += if flags & 4 != 0 { 4 } else { 0 };
    let mut time = 0u64;
    for _ in 0..count {
        let mut word = |flag: u32| {
            let from = at;
            let there = flags & flag != 0;
            at += if there { 4 } else { 0 };
            there.then(|| be32(run, from))
        };
        let long = word(0x100).unwrap_or(Some(usual.0));
        let size = word(0x200).unwrap_or(Some(usual.1));
        let _ = (word(0x400), word(0x800));
        let (Some(long), Some(size)) = (long, size) else {
            break;
        };
        if size == 0 || size > LONGEST || next.saturating_add(size.into()) > end {
            break;
        }
        packets.push(Packet { at: *next, size });
        *next += u64::from(size);
        time = time.saturating_add(long.into());
    }
    time
}

pub(crate) fn open(src: Src, end: u64) -> io::Result<Opened> {
    let mut src = Window::new(src, end);
    let top = boxes(&mut src, 0, end)?;
    let Some(moov) = top.iter().copied().find(|b| &b.name == b"moov") else {
        return Err(bad("M4A: it is cut short, or not one"));
    };
    let (mut found, mut why) = (None, None);
    for trak in boxes(&mut src, moov.at, moov.end)? {
        if &trak.name != b"trak" {
            continue;
        }
        match track(&mut src, trak) {
            Ok(Some(track)) => {
                found = Some(track);
                break;
            }
            Ok(None) => {}
            Err(e) => why = Some(e),
        }
    }
    let track = found.ok_or_else(|| why.unwrap_or_else(|| bad("there is no sound in it")))?;
    let (mut packets, mut time) = listed(&mut src, track.table)?;
    if packets.is_empty() {
        (packets, time) = fragments(&mut src, moov, track.id)?;
    }
    if packets.is_empty() {
        return Err(bad("there is no sound in it"));
    }

    let film = leaf(&mut src, moov, &[b"mvhd"])?;
    let film = be32(&film, if film.first() == Some(&1) { 20 } else { 12 });
    let remark = remark(&mut src, moov)?;
    let (before, frames) = around(
        &track,
        packets.len() as u64,
        time,
        film.unwrap_or(0),
        remark,
    );
    let decoder: Decoder = match track.codec {
        Codec::Alac => alac(&track.config)?,
        _ => aac(&track.config)?,
    };
    Ok(opened(
        src,
        packets,
        decoder,
        About {
            kind: Kind::M4a,
            codec: track.codec,
            rate: track.rate,
            channels: track.channels,
            bits: track.bits,
            each: track.each,
            before,
            frames,
        },
    ))
}

/// How many frames come before the sound, and how many it has.
fn around(
    track: &Track,
    packets: u64,
    time: u64,
    film: u32,
    remark: Option<(u64, u64)>,
) -> (u64, u64) {
    let whole = packets * u64::from(track.each);
    // In frames, from what a second is cut into elsewhere.
    let frames = |time: u64, scale: u32| match scale {
        0 => 0,
        _ => (u128::from(time) * u128::from(track.rate) / u128::from(scale)) as u64,
    };
    let there = match frames(time, track.scale) {
        0 => whole,
        // Times cut finer than frames are, or it cannot say how the last ends.
        there if track.scale >= track.rate => there.min(whole),
        _ => whole,
    };
    if let Some((before, long)) = remark {
        if before.saturating_add(long) <= whole {
            return (before, long);
        }
    }
    let Some((from, long)) = track.edit else {
        return (0, there);
    };
    let before = frames(from, track.scale).min(there);
    let mut left = there - before;
    if long > 0 && film > 0 {
        // Counted in something coarser it is rounded, and may be one short.
        let one = u64::from(film < track.rate);
        left = left.min(frames(long.saturating_add(one), film));
    }
    (before, left)
}

/// What there is to know of a list of packets.
pub(crate) struct About {
    pub kind: Kind,
    pub codec: Codec,
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub each: u32,
    pub before: u64,
    pub frames: u64,
}

pub(crate) fn opened<'a>(
    src: Window<'a>,
    packets: Vec<Packet>,
    decoder: Decoder,
    about: About,
) -> Opened<'a> {
    let bytes: u64 = packets.iter().map(|p| u64::from(p.size)).sum();
    let all = packets.len() as u64 * u64::from(about.each);
    let lossy = about.codec == Codec::Aac;
    let info = WavInfo {
        kind: about.kind,
        codec: about.codec,
        sample_rate: about.rate,
        channels: about.channels,
        bits: about.bits,
        float: false,
        frames: about.frames,
        kbits: if lossy {
            kbits(bytes, all, about.rate)
        } else {
            0
        },
    };
    let lead = if lossy { Lead::One } else { Lead::Nothing };
    let table = Table::new(
        src,
        packets,
        None,
        decoder,
        about.channels,
        about.each,
        lead,
    );
    Opened {
        info,
        body: Body::Packed(Packed::new(
            Box::new(table),
            about.channels,
            about.before,
            about.frames,
        )),
    }
}
