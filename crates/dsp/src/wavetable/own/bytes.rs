//! **What somebody made, as bytes**, which is how a project keeps it.
//!
//! First come four letters that say what it is, and then parts: what a part is,
//! how long it is, a sum of what is in it, and what is in it. Only what is not
//! as it was to begin with is written. A part whose sum is wrong is left out
//! when it is read, as if it had never been made, and so is one of a sort that
//! is not known here: a table that came to harm does not take the others with
//! it, and an older version opens what a newer one saved.
//!
//! # A wave
//!
//! 2048 numbers of sixteen bits are 4 KB, and 256 of them a megabyte, which is
//! too much to keep for every step that can be undone and to write as text. But
//! a wave is mostly smooth, and like the one before it. So what is written is
//! how far each sample is from where the ones before it point: one that does
//! not move, one in a straight line, or a curve through two or three; or the
//! same for how far it is from the wave before. Whichever of the eight leaves the
//! least is taken. What is left is mostly small, and a small number
//! is written with few bits (R. F. Rice's code: how many times it holds a power
//! of two as so many ones, and then the rest as it is), the power being chosen
//! for every 64 samples. Nothing is lost.

use std::sync::Arc;

use super::{Between, Key, Own, Table, Wave, FRAMES, LONG};
use crate::wavetable::lfo::{Drawn, Point, POINTS};
use crate::wavetable::params::{LFOS, OSCS};

const MAGIC: &[u8; 4] = b"WTB1";
/// Which part is which: the tables, the LFOs and the curve for the keys.
const TABLES: u8 = 1;
const DRAWN: u8 = 16;
const KEY: u8 = 32;

/// How many samples share a power of two.
const BLOCK: usize = 64;
/// What stands for a block where there is nothing left at all.
const NOTHING: u32 = 31;
/// More ones than this are not written: the number follows as it is.
const ONES: u32 = 24;
/// How many bits that has.
const WHOLE: u32 = 21;

pub fn write(own: &Own) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let mut part = |what: u8, inside: Vec<u8>| {
        out.push(what);
        out.extend((inside.len() as u32).to_le_bytes());
        out.extend(sum(&inside).to_le_bytes());
        out.extend(inside);
    };
    for (n, t) in own.tables.iter().enumerate() {
        if let Some(t) = t {
            part(TABLES + n as u8, table(t));
        }
    }
    let plain = Own::default();
    for (n, d) in own.lfos.iter().enumerate() {
        if *d != plain.lfos[n] {
            part(DRAWN + n as u8, drawn(d));
        }
    }
    if own.key != plain.key {
        part(KEY, drawn(&own.key));
    }
    out
}

pub fn read(bytes: &[u8]) -> Own {
    let mut own = Own::default();
    let mut r = Reader(bytes);
    if r.take(4) != Some(MAGIC) {
        return own;
    }
    while let Some((what, inside)) = part(&mut r) {
        let Some(inside) = inside else { continue };
        let n = |from: u8, most: usize| {
            let n = what.checked_sub(from).map(usize::from);
            n.filter(|n| *n < most)
        };
        if let Some(n) = n(TABLES, OSCS) {
            own.tables[n] = read_table(inside).map(Arc::new);
        } else if let Some(n) = n(DRAWN, LFOS) {
            own.lfos[n] = read_drawn(inside).unwrap_or_else(|| own.lfos[n].clone());
        } else if what == KEY {
            own.key = read_drawn(inside).unwrap_or_else(|| own.key.clone());
        }
    }
    own
}

/// The next part: which it is, and what is in it if that is as it was.
fn part<'a>(r: &mut Reader<'a>) -> Option<(u8, Option<&'a [u8]>)> {
    let what = r.byte()?;
    let long = r.u32()? as usize;
    let should = r.u32()?;
    let inside = r.take(long)?;
    Some((what, (sum(inside) == should).then_some(inside)))
}

/// Fowler, Noll and Vo's sum of some bytes.
fn sum(of: &[u8]) -> u32 {
    let mix = |sum: u32, b: &u8| (sum ^ u32::from(*b)).wrapping_mul(0x0100_0193);
    of.iter().fold(0x811c_9dc5, mix)
}

fn drawn(d: &Drawn) -> Vec<u8> {
    let mut out = vec![d.points.len().min(POINTS) as u8];
    for p in d.points.iter().take(POINTS) {
        let part = |x: f32| ((x.clamp(0.0, 1.0) * 65_535.0).round() as u16).to_le_bytes();
        out.extend(part(p.x));
        out.extend(part(p.y));
        out.push((p.bend.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8);
        out.push(u8::from(p.step));
    }
    out
}

fn read_drawn(inside: &[u8]) -> Option<Drawn> {
    let mut r = Reader(inside);
    let many = usize::from(r.byte()?);
    let mut points = Vec::with_capacity(many.min(POINTS));
    for _ in 0..many.min(POINTS) {
        let mut part = || Some(f32::from(r.u16()?) / 65_535.0);
        let (x, y) = (part()?, part()?);
        let bend = f32::from(r.byte()? as i8) / 127.0;
        let step = r.byte()? & 1 == 1;
        points.push(Point { x, y, bend, step });
    }
    Some(Drawn::of(&points))
}

fn table(t: &Table) -> Vec<u8> {
    let mut out = Vec::new();
    // As much of the name as there is room for, in whole letters.
    let ends = t.name.char_indices().map(|(at, c)| at + c.len_utf8());
    let long = ends.take_while(|end| *end < 256).last().unwrap_or(0);
    out.push(long as u8);
    out.extend(&t.name.as_bytes()[..long]);
    out.push((t.long.clamp(1, FRAMES) - 1) as u8);
    out.push(t.between as u8);
    out.push((t.keys.len().clamp(1, FRAMES) - 1) as u8);
    let mut bits = Bits::default();
    let mut before: Option<&Wave> = None;
    for k in t.keys.iter().take(FRAMES) {
        bits.put(k.at as u32, 8);
        pack(&mut bits, &k.wave, before);
        before = Some(&k.wave);
    }
    out.extend(bits.done());
    out
}

fn read_table(inside: &[u8]) -> Option<Table> {
    let mut r = Reader(inside);
    let long = usize::from(r.byte()?);
    let name = String::from_utf8_lossy(r.take(long)?).into_owned();
    let long = usize::from(r.byte()?) + 1;
    let between = *Between::ALL.get(usize::from(r.byte()?))?;
    let many = usize::from(r.byte()?) + 1;
    let mut bits = Unbits::new(r.0);
    let mut keys: Vec<Key> = Vec::with_capacity(many);
    for _ in 0..many {
        let at = bits.take(8)? as usize;
        let wave = unpack(&mut bits, keys.last().map(|k| &k.wave))?;
        keys.push(Key { at, wave });
    }
    let mut new = Table {
        name,
        keys,
        long,
        between,
    };
    new.mend();
    Some(new)
}

/// Where the last three samples point, in one of four ways. A cycle has no
/// beginning, but what is read has: before it there is nothing.
#[inline(always)]
fn guess(how: u32, [a, b, c]: [i32; 3]) -> i32 {
    match how {
        0 => 0,
        1 => a,
        2 => 2 * a - b,
        _ => 3 * a - 3 * b + c,
    }
}

/// What is left of the samples of `x` after guessing, small ones of either sign
/// as small numbers.
fn left(x: &[i32], how: u32) -> Vec<u32> {
    let mut last = [0; 3];
    let one = |x: &i32| {
        let off = x - guess(how, last);
        last = [*x, last[0], last[1]];
        ((off << 1) ^ (off >> 31)) as u32
    };
    x.iter().map(one).collect()
}

/// The power of two that writes a block shortest, and how many bits that is.
fn power(block: &[u32]) -> (u32, usize) {
    if block.iter().all(|x| *x == 0) {
        return (NOTHING, 0);
    }
    let long = |k: u32| {
        let one = |x: &u32| match x >> k {
            ones if ones < ONES => (ones + 1 + k) as usize,
            _ => (ONES + WHOLE) as usize,
        };
        block.iter().map(one).sum::<usize>()
    };
    // The one that is about as big as they are, or one of those beside it.
    let mean = block.iter().map(|x| u64::from(*x)).sum::<u64>() / block.len() as u64;
    let near = 63 - (mean.max(1)).leading_zeros();
    let (from, to) = (near.saturating_sub(1), (near + 1).min(20));
    let all = (from..=to).map(|k| (k, long(k)));
    all.min_by_key(|(_, bits)| *bits).unwrap_or((0, long(0)))
}

/// Write a wave, `before` being the one that comes before it.
fn pack(bits: &mut Bits, wave: &Wave, before: Option<&Wave>) {
    let own: Vec<i32> = wave.samples.iter().map(|x| i32::from(*x)).collect();
    let off: Option<Vec<i32>> = before.map(|b| {
        let both = own.iter().zip(b.samples.iter());
        both.map(|(x, b)| x - i32::from(*b)).collect()
    });
    // The one that leaves the least, which is as good as always the shortest.
    let mut best: Option<(u64, u32, Vec<u32>)> = None;
    for how in 0..8 {
        let from = if how < 4 { Some(&own) } else { off.as_ref() };
        let Some(from) = from else { continue };
        let left = left(from, how & 3);
        let all = left.iter().map(|x| u64::from(*x)).sum();
        if best.as_ref().is_none_or(|(least, ..)| all < *least) {
            best = Some((all, how, left));
        }
    }
    let Some((_, how, left)) = best else { return };
    bits.put(how, 3);
    for block in left.chunks(BLOCK) {
        let (k, _) = power(block);
        bits.put(k, 5);
        if k == NOTHING {
            continue;
        }
        for x in block {
            let ones = x >> k;
            if ones < ONES {
                bits.put((1 << ones) - 1, ones + 1);
                bits.put(x & ((1 << k) - 1), k);
            } else {
                bits.put((1 << ONES) - 1, ONES);
                bits.put(*x, WHOLE);
            }
        }
    }
}

fn unpack(bits: &mut Unbits<'_>, before: Option<&Wave>) -> Option<Wave> {
    let how = bits.take(3)?;
    let off = if how < 4 { None } else { Some(before?) };
    let mut last = [0; 3];
    let mut samples = Vec::with_capacity(LONG);
    while samples.len() < LONG {
        let k = bits.take(5)?;
        for _ in 0..BLOCK {
            let left = match k {
                NOTHING => 0,
                21.. => return None,
                _ => match bits.ones(ONES)? {
                    ONES => bits.take(WHOLE)?,
                    ones => (ones << k) | bits.take(k)?,
                },
            };
            let left = (left >> 1) as i32 ^ -((left & 1) as i32);
            // What is damaged may be anything, but it is never much.
            let x = guess(how & 3, last)
                .wrapping_add(left)
                .clamp(-(1 << 17), 1 << 17);
            last = [x, last[0], last[1]];
            let before = off.map_or(0, |b| i32::from(b.samples[samples.len()]));
            samples.push((x + before).clamp(-32_768, 32_767) as i16);
        }
    }
    Some(Wave::whole(samples))
}

/// Bits one after another, the lowest of each byte first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u64,
    many: u32,
}

impl Bits {
    /// The lowest `many` of `x`, up to 32.
    fn put(&mut self, x: u32, many: u32) {
        self.held |= u64::from(x) << self.many;
        self.many += many;
        while self.many >= 8 {
            self.out.push(self.held as u8);
            self.held >>= 8;
            self.many -= 8;
        }
    }

    fn done(mut self) -> Vec<u8> {
        if self.many > 0 {
            self.out.push(self.held as u8);
        }
        self.out
    }
}

struct Unbits<'a> {
    from: &'a [u8],
    held: u64,
    many: u32,
}

impl<'a> Unbits<'a> {
    fn new(from: &'a [u8]) -> Self {
        Self {
            from,
            held: 0,
            many: 0,
        }
    }

    fn fill(&mut self) {
        while self.many <= 56 {
            let Some((first, rest)) = self.from.split_first() else {
                return;
            };
            self.held |= u64::from(*first) << self.many;
            self.many += 8;
            self.from = rest;
        }
    }

    fn take(&mut self, many: u32) -> Option<u32> {
        if self.many < many {
            self.fill();
        }
        if self.many < many {
            return None;
        }
        let x = (self.held & ((1 << many) - 1)) as u32;
        self.held >>= many;
        self.many -= many;
        Some(x)
    }

    /// How many ones there are before a nought, which is taken too; or `most`,
    /// after which there is none.
    fn ones(&mut self, most: u32) -> Option<u32> {
        if self.many < most + 1 {
            self.fill();
        }
        let ones = self.held.trailing_ones().min(most);
        let long = if ones == most { most } else { ones + 1 };
        self.take(long)?;
        Some(ones)
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
}
