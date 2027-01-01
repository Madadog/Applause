//! **MP3**, written: the kind of file that everything there is can play.
//!
//! Packets of 1152 samples, two halves each, all of one size. What a packet does not need is
//! left for those after it, up to 511 bytes of it, so that an attack can have more than its
//! share. What is given up is chosen by what is heard ([`hear`]): every band of every half
//! packet has as much more noise than it ought to, or as much less, as the next, and how
//! much that is comes of the room there is.

mod hear;
mod split;
mod steps;
mod tables;

use std::io::{self, Write};

use hear::Ear;
use split::{Cut, Split, LINES};
use steps::{Bits, Half, Written, MOST_BITS};

/// Samples in a packet.
const PACKET: usize = 2 * LINES;
/// The head of a packet and what is said beside it.
const HEAD: usize = 4 + 32;
/// How far back a packet can begin.
const BACK: usize = 511;
/// How late the sound comes out of a reader, in samples, of which 529 are the reader's.
const LATE: usize = 528 + 1 + 528 + AHEAD;
/// How far ahead an attack is listened for, so that none is at the very edge of the short
/// lines that are there for it.
const AHEAD: usize = 96;

/// The sizes there are, in thousand bits a second.
const SIZES: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
/// The first that what is said of the whole file has room in.
const SMALLEST: usize = 4;

/// Whether there is MP3 of this rate, as it is written here.
pub fn is_rate(rate: u32) -> bool {
    matches!(rate, 44_100 | 48_000)
}

struct Side {
    split: Split,
    ear: Ear,
    /// What has been listened to for attacks, and not been taken apart.
    ahead: Vec<f32>,
}

pub struct Mp3 {
    rate: u32,
    /// Which of the sizes.
    size: usize,
    /// The highest line that is kept.
    top: usize,
    sides: [Side; 2],
    /// What nobody hears in each line.
    least: [f32; LINES],
    /// Two channels, waiting to be a packet.
    waiting: [Vec<f32>; 2],
    frames: u64,
    cut: Cut,
    /// How much more noise there was than there should be, the packet before, in dB.
    more: i32,
    /// What is left over of a size that is no whole number of bytes.
    over: u32,
    packets: u32,
    bytes: u64,
    /// Heads, and how many bytes go after each, that are not written yet.
    heads: std::collections::VecDeque<([u8; HEAD], usize)>,
    /// What goes after them.
    main: Vec<u8>,
}

impl Mp3 {
    /// For two channels at a rate there [is](is_rate), at the nearest size there is.
    pub fn new(rate: u32, kbps: u32) -> Self {
        let size = (SMALLEST..SIZES.len()).min_by_key(|k| SIZES[*k].abs_diff(kbps)).expect("some");
        // What is over this would take from what everybody hears.
        let top = match SIZES[size] {
            ..=96 => 14_000.0,
            ..=128 => 16_000.0,
            ..=160 => 17_500.0,
            ..=192 => 19_000.0,
            _ => 20_500.0,
        };
        let side = || Side { split: Split::new(), ear: Ear::new(rate), ahead: vec![0.0; AHEAD] };
        Self {
            rate,
            size,
            top: ((top / (rate as f32 / 2.0) * LINES as f32) as usize).min(LINES),
            sides: [side(), side()],
            least: Ear::least(rate),
            waiting: [Vec::new(), Vec::new()],
            frames: 0,
            cut: Cut::Long,
            more: 0,
            over: 0,
            packets: 0,
            bytes: 0,
            heads: Default::default(),
            main: Vec::new(),
        }
    }

    pub fn push(&mut self, channel: usize, x: f32) {
        self.waiting[channel].push(if x.is_finite() { x } else { 0.0 });
        self.frames += u64::from(channel == 1);
    }

    /// Write the packets that are full, after the [first](Self::first). At the end, all
    /// there is.
    pub fn flush(&mut self, to: &mut impl Write, end: bool) -> io::Result<()> {
        if end {
            // Until the last of it has come out of a reader.
            let all = (self.frames as usize + LATE).next_multiple_of(PACKET) + PACKET;
            let (gone, many) = (self.packets as usize * PACKET, self.waiting[0].len());
            debug_assert_eq!(gone + many, self.frames as usize);
            self.waiting.iter_mut().for_each(|w| w.resize(all - gone, 0.0));
        }
        while self.waiting[0].len() >= PACKET {
            self.packet();
            self.pass_on(to)?;
        }
        if end {
            let all: usize = self.heads.iter().map(|h| h.1).sum();
            self.main.resize(all, 0);
            self.pass_on(to)?;
        }
        Ok(())
    }

    /// Write the heads that all that goes after them is there for.
    fn pass_on(&mut self, to: &mut impl Write) -> io::Result<()> {
        while self.heads.front().is_some_and(|h| h.1 <= self.main.len()) {
            let (head, room) = self.heads.pop_front().expect("there is one");
            to.write_all(&head)?;
            to.write_all(&self.main[..room])?;
            self.main.drain(..room);
            self.bytes += (HEAD + room) as u64;
        }
        Ok(())
    }

    fn head(&self, padded: bool, sides: bool) -> [u8; 4] {
        let rate = u8::from(self.rate == 48_000);
        let size = (self.size as u8 + 1) << 4;
        [0xff, 0xfb, size | rate << 2 | u8::from(padded) << 1, if sides { 0x64 } else { 0x44 }]
    }

    fn first_size(&self) -> usize {
        (144_000 * SIZES[self.size] / self.rate) as usize
    }

    /// One packet of what is waiting.
    fn packet(&mut self) {
        let mut sound = [Vec::new(), Vec::new()];
        for (sound, waiting) in sound.iter_mut().zip(&mut self.waiting) {
            sound.extend(waiting.drain(..PACKET));
        }
        // Left and right, and middle and sides, of each half.
        let (mut plain, mut sides) = (Vec::new(), Vec::new());
        for half in 0..2 {
            let now = [0, 1].map(|c| &sound[c][half * LINES..][..LINES]);
            let began = [0, 1].map(|c| self.sides[c].ear.begins(now[c]));
            let begins = began[0] || began[1];
            self.cut = match (self.cut, begins) {
                (Cut::Start, _) | (Cut::Short, true) => Cut::Short,
                (Cut::Short, false) => Cut::Stop,
                (_, true) => Cut::Start,
                (_, false) => Cut::Long,
            };
            let (a, b) = self.half(now);
            plain.push(a);
            sides.push(b);
        }
        let need = |halves: &[[Half; 2]]| halves.iter().flatten().map(Half::need).sum::<f32>();
        let apart = need(&sides) < need(&plain);
        let mut halves = if apart { sides } else { plain };

        // Its size, one byte more now and then to keep to the rate.
        let bits = 144_000 * SIZES[self.size];
        self.over += bits % self.rate;
        let padded = self.over >= self.rate;
        self.over -= if padded { self.rate } else { 0 };
        let room = (bits / self.rate) as usize + usize::from(padded) - HEAD;
        // Where it can begin and where it has to end, from the end of the last.
        let waits: usize = self.heads.iter().map(|h| h.1).sum();
        let back = waits - self.main.len();
        let most = 8 * (room + back);
        // A reader keeps 7680 bits of a packet, and does not have to do with more.
        let keeps = BACK.min((7_680 / 8usize).saturating_sub(room + HEAD));
        let least = most.saturating_sub(8 * keeps);
        // Not all that is left over at once.
        let most = 8 * room + 8 * back * 9 / 10;

        let written = self.written(&mut halves, most, least.min(most));
        let mut to = Bits::default();
        for (half, w) in halves.iter().flatten().zip(&written) {
            w.put(half, &mut to);
        }
        let mut body = to.bytes;
        body.resize(body.len().max(least.div_ceil(8)), 0);

        let mut said = Bits::default();
        self.head(padded, apart).iter().for_each(|b| said.put(u32::from(*b), 8));
        said.put(back as u32, 9);
        said.put(0, 3 + 8);
        for (half, w) in halves.iter().flatten().zip(&written) {
            w.said(half.cut, &mut said);
        }
        let head = said.bytes.try_into().expect("as long as it always is");
        self.heads.push_back((head, room));
        self.main.extend(body);
        self.packets += 1;
    }

    /// Half a packet, as left and right and as middle and sides.
    fn half(&mut self, now: [&[f32]; 2]) -> ([Half; 2], [Half; 2]) {
        let (cut, which) = (self.cut, usize::from(self.rate == 48_000));
        let order = steps::order(which);
        let mut lines = [[0.0f32; LINES]; 2];
        let mut beside = [[(0.0f32, 0.0f32); LINES]; 2];
        for (c, side) in self.sides.iter_mut().enumerate() {
            side.ahead.extend_from_slice(now[c]);
            let sound = &side.ahead[..LINES];
            lines[c] = side.split.push(sound, cut);
            beside[c] = side.ear.hear(sound);
            side.ahead.drain(..LINES);
            lines[c][self.top..].fill(0.0);
            if cut == Cut::Short {
                let all = lines[c];
                lines[c] = order.map(|k| all[k]);
            }
        }
        let half = |lines| Half::new(cut, which, lines);
        let (l, r) = (lines[0], lines[1]);
        let by = std::f32::consts::FRAC_1_SQRT_2;
        let mut plain = lines.map(half);
        let mut sides = [half(std::array::from_fn(|i| (l[i] + r[i]) * by)), half(std::array::from_fn(|i| (l[i] - r[i]) * by))];
        for (half, beside) in plain.iter_mut().zip(&beside) {
            match cut {
                Cut::Short => half.can = hear::short(&half.loud),
                _ => half.allow(beside, &self.least),
            }
        }
        // Noise in either of these is in both of those.
        let can: Vec<f32> = plain[0].can.iter().zip(&plain[1].can).map(|(a, b)| a.min(*b)).collect();
        sides.iter_mut().for_each(|h| h.can.copy_from_slice(&can));
        (plain, sides)
    }

    /// The four halves with the same share of noise, whatever fills the room.
    fn written(&mut self, halves: &mut [[Half; 2]], most: usize, least: usize) -> Vec<Written> {
        let mut at = |more: i32| {
            let each = halves.iter_mut().flatten().map(|half| {
                let mut w = half.write(10f32.powf(more as f32 / 10.0));
                // One by itself can be too much for what it has to be said in.
                let mut more = more;
                while w.bits > MOST_BITS {
                    more += 2;
                    w = half.write(10f32.powf(more as f32 / 10.0));
                }
                w
            });
            let each: Vec<Written> = each.collect();
            let bits = each.iter().map(|w| w.bits).sum::<usize>();
            (each, bits)
        };
        // With less noise than it can have by this much, more bits are only kept for later
        // where there is room to keep them.
        const WELL: i32 = -1;
        const ENDS: (i32, i32) = (-50, 90);
        let (mut more, mut step) = (self.more.clamp(WELL, 60), 4);
        let mut now = at(more);
        let fits = |bits: usize| bits <= most;
        if fits(now.1) {
            // Finer, until it does not fit or is as fine as is of any use.
            while more > ENDS.0 && (more > WELL || now.1 < least) {
                let next = at(more - step);
                if !fits(next.1) {
                    break;
                }
                (now, more) = (next, more - step);
            }
        } else {
            while !fits(now.1) && more < ENDS.1 {
                step = (step * 2).min(16);
                more += step;
                now = at(more);
            }
        }
        // And then as near as it gets.
        while step > 1 {
            step /= 2;
            if more <= WELL && now.1 >= least {
                break;
            }
            let next = at(more - step);
            if fits(next.1) {
                (now, more) = (next, more - step);
            }
        }
        self.more = more;
        now.0
    }

    /// The first packet, which is silent and says how many there are and what is around the
    /// sound in them. Written at first for the room, and again once all is known.
    pub fn first(&self) -> Vec<u8> {
        let size = self.first_size();
        let mut b = vec![0u8; size];
        b[..4].copy_from_slice(&self.head(false, false));
        let all = self.bytes + size as u64;
        let mut at = HEAD;
        let mut put = |bytes: &[u8]| {
            let to = (at + bytes.len()).min(size);
            if at < to {
                b[at..to].copy_from_slice(&bytes[..to - at]);
            }
            at += bytes.len();
        };
        put(b"Info");
        put(&7u32.to_be_bytes());
        put(&self.packets.to_be_bytes());
        put(&(all as u32).to_be_bytes());
        // Where each hundredth of it begins, in 256ths.
        put(&std::array::from_fn::<u8, 100, _>(|k| (k * 256 / 100) as u8));
        // Readers look at what is around the sound only where they know who says so.
        put(b"LAME3.100");
        put(&[0x01, 0]);
        put(&[0; 8]);
        put(&[0, SIZES[self.size].min(255) as u8]);
        let before = LATE - 529;
        let sound = u64::from(self.packets) * PACKET as u64;
        let after = sound.saturating_sub(self.frames + before as u64) as usize;
        let three = (before << 12 | after) as u32;
        put(&three.to_be_bytes()[1..]);
        put(&[0; 4]);
        put(&(all as u32).to_be_bytes());
        b
    }
}
