//! **Writing FLAC**: what went in comes out to the last bit, in about half the
//! room a WAV takes.
//!
//! A block at a time, each channel is foretold from what came just before it,
//! by the best of the four plain rules the format has or by weights worked out
//! for that block, and what was foretold wrongly is written in as few bits as
//! it takes. The two sides are kept as their middle and their difference where
//! that is less. Nothing is looked for that would take long: a file is some two
//! or three parts in a hundred larger than the slowest encoders make it.

use std::io::{self, Write};

/// How many samples there are in a block.
pub(crate) const BLOCK: usize = 4096;
/// The most samples before it that a sample is foretold from.
const ORDER: usize = 8;
/// How many bits the weights of that have.
const PRECISION: u32 = 14;

/// Bits, the highest first.
#[derive(Default)]
struct Bits {
    out: Vec<u8>,
    held: u64,
    n: u32,
}

impl Bits {
    /// The lowest `n` bits of `v`, of which there may be 32.
    fn put(&mut self, v: u64, n: u32) {
        debug_assert!(n <= 32);
        self.held = (self.held << n) | (v & ((1 << n) - 1));
        self.n += n;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.held >> self.n) as u8);
        }
    }

    fn signed(&mut self, v: i64, n: u32) {
        self.put(v as u64, n);
    }

    /// `n` as so many noughts, and a one.
    fn unary(&mut self, mut n: u64) {
        while n >= 32 {
            self.put(0, 32);
            n -= 32;
        }
        self.put(1, n as u32 + 1);
    }

    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }

    /// A number as UTF-8 would have it, as far as 36 bits.
    fn utf8(&mut self, v: u64) {
        if v < 0x80 {
            return self.put(v, 8);
        }
        let more = (1..=6).find(|m| v < 1 << (5 * m + 6)).unwrap_or(6);
        let lead = (0xff00u64 >> (more + 1)) & 0xff;
        self.put(lead | (v >> (6 * more)), 8);
        for i in (0..more).rev() {
            self.put(0x80 | ((v >> (6 * i)) & 0x3f), 8);
        }
    }
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |crc, b| {
        (0..8).fold(crc ^ b, |c, _| {
            (c << 1) ^ if c & 0x80 != 0 { 0x07 } else { 0 }
        })
    })
}

fn crc16(bytes: &[u8]) -> u16 {
    static TABLE: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            (0..8).fold((i as u16) << 8, |c, _| {
                (c << 1) ^ if c & 0x8000 != 0 { 0x8005 } else { 0 }
            })
        })
    });
    bytes.iter().fold(0u16, |crc, b| {
        (crc << 8) ^ table[usize::from((crc >> 8) as u8 ^ b)]
    })
}

/// What a sample is taken to be, from those before it.
enum Rule {
    /// All of them the same.
    Same,
    /// Nothing is foretold, and nothing saved.
    Plain,
    /// One of the format's own, by how many samples it looks back.
    Fixed(usize),
    Weights {
        by: Vec<i32>,
        shift: u32,
    },
}

/// A channel of a block as it will be written.
struct Sub {
    rule: Rule,
    /// What was foretold wrongly, after the first few.
    wrong: Vec<i64>,
    /// How that is cut into parts, and how many low bits are written plainly in
    /// each.
    parts: u32,
    low: Vec<u32>,
    bits: u64,
}

fn zigzag(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}

/// How `wrong` is best cut up, after `order` samples that stand by themselves.
fn rice(wrong: &[i64], order: usize, n: usize) -> (u32, Vec<u32>, u64) {
    // As deep as the block goes, and the first part has to hold the first few.
    let most = (0..=5u32)
        .take_while(|p| n.is_multiple_of(1 << p) && (n >> p) > order)
        .last()
        .unwrap_or(0);
    // The sums of the finest parts, and of the coarser ones out of those.
    let size = n >> most;
    let mut sums: Vec<(u64, u64)> = (0..1usize << most)
        .map(|i| {
            let from = (i * size).max(order) - order;
            let part = &wrong[from..(i + 1) * size - order];
            (part.iter().map(|v| zigzag(*v)).sum(), part.len() as u64)
        })
        .collect();
    let mut best: Option<(u32, Vec<u32>, u64)> = None;
    for p in (0..=most).rev() {
        let (mut low, mut bits) = (Vec::with_capacity(sums.len()), 6);
        for (sum, count) in &sums {
            // What it comes to with `k` low bits, near enough: a one for each,
            // the low bits, and as many noughts as the rest says.
            let cost = |k: u32| count * u64::from(k + 1) + (sum >> k);
            let k = (0..=30).min_by_key(|k| cost(*k)).unwrap_or(0);
            bits += cost(k) + 5;
            low.push(k);
        }
        if best.as_ref().is_none_or(|(_, _, b)| bits < *b) {
            best = Some((p, low, bits));
        }
        sums = sums
            .chunks(2)
            .map(|c| c.iter().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)))
            .collect();
    }
    best.expect("there is always one part")
}

/// The differences of the differences, `order` deep.
fn fixed(s: &[i64], order: usize) -> Vec<i64> {
    let mut d = s.to_vec();
    for _ in 0..order {
        d = d.windows(2).map(|w| w[1] - w[0]).collect();
    }
    d
}

/// Weights for this block, of so many samples back as it can be foretold best
/// from, or none if there is nothing in it.
fn weights(s: &[i64], window: &[f64], bits: u32) -> Option<(Vec<i32>, u32)> {
    let x: Vec<f64> = s.iter().zip(window).map(|(s, w)| *s as f64 * w).collect();
    let auto: Vec<f64> = (0..=ORDER)
        .map(|lag| x[lag..].iter().zip(&x).map(|(a, b)| a * b).sum())
        .collect();
    if auto[0] <= 0.0 {
        return None;
    }
    // Levinson and Durbin's way, keeping the weights for every length.
    let (mut a, mut err) = ([0.0f64; ORDER], auto[0]);
    let mut best: Option<(f64, Vec<f64>)> = None;
    for i in 0..ORDER {
        let back: f64 = (0..i).map(|j| a[j] * auto[i - j]).sum();
        let k = (auto[i + 1] - back) / err;
        let was = a;
        a[i] = k;
        for j in 0..i {
            a[j] = was[j] - k * was[i - 1 - j];
        }
        err *= 1.0 - k * k;
        if !err.is_finite() || err <= 0.0 {
            break;
        }
        // Bits a sample, times samples, and what the weights themselves take.
        let each = 0.5 * (err / auto[0]).log2();
        let whole = each * s.len() as f64 + (i as f64 + 1.0) * f64::from(PRECISION + bits);
        if best.as_ref().is_none_or(|(b, _)| whole < *b) {
            best = Some((whole, a[..=i].to_vec()));
        }
    }
    let by = best?.1;
    let most = by.iter().fold(0.0f64, |m, w| m.max(w.abs()));
    if most <= 0.0 {
        return None;
    }
    let whole = most.log2().floor() as i32 + 1;
    let shift = (PRECISION as i32 - 1 - whole).clamp(0, 15);
    let limit = (1i32 << (PRECISION - 1)) - 1;
    // What is rounded away from one is given to the next.
    let mut left = 0.0;
    let by = by
        .iter()
        .map(|w| {
            let want = w * f64::from(1 << shift) + left;
            let got = (want.round() as i32).clamp(-limit - 1, limit);
            left = want - f64::from(got);
            got
        })
        .collect();
    Some((by, shift as u32))
}

fn sub(s: &[i64], window: &[f64], bits: u32) -> Sub {
    let n = s.len();
    let bare = |rule, bits| Sub {
        rule,
        wrong: Vec::new(),
        parts: 0,
        low: Vec::new(),
        bits,
    };
    if s.iter().all(|v| *v == s[0]) {
        return bare(Rule::Same, u64::from(8 + bits));
    }
    let mut best = bare(Rule::Plain, 8 + n as u64 * u64::from(bits));
    let mut try_it = |rule, order: usize, wrong: Vec<i64>, more: u64| {
        // More than a residual may be, which only full-scale noise comes near.
        if wrong.iter().any(|v| v.unsigned_abs() >= 1 << 30) {
            return;
        }
        let (parts, low, cost) = rice(&wrong, order, n);
        let bits = 8 + order as u64 * u64::from(bits) + more + cost;
        if bits < best.bits {
            best = Sub {
                rule,
                wrong,
                parts,
                low,
                bits,
            };
        }
    };
    if n > ORDER {
        let sums = |o: usize| {
            fixed(s, o)[4 - o..]
                .iter()
                .map(|v| v.unsigned_abs())
                .sum::<u64>()
        };
        let order = (0..=4).min_by_key(|o| sums(*o)).unwrap_or(0);
        try_it(Rule::Fixed(order), order, fixed(s, order), 0);
        if let Some((by, shift)) = weights(s, window, bits) {
            let order = by.len();
            let wrong = (order..n)
                .map(|i| {
                    let told = by.iter().zip(s[..i].iter().rev());
                    let told: i64 = told.map(|(w, s)| i64::from(*w) * s).sum();
                    s[i] - (told >> shift)
                })
                .collect();
            let more = 9 + order as u64 * u64::from(PRECISION);
            try_it(Rule::Weights { by, shift }, order, wrong, more);
        }
    }
    best
}

fn write_sub(out: &mut Bits, s: &[i64], sub: &Sub, bits: u32) {
    let (kind, order) = match &sub.rule {
        Rule::Same => (0, 0),
        Rule::Plain => (1, 0),
        Rule::Fixed(order) => (8 + *order as u64, *order),
        Rule::Weights { by, .. } => (31 + by.len() as u64, by.len()),
    };
    out.put(kind << 1, 8);
    match &sub.rule {
        Rule::Same => return out.signed(s[0], bits),
        Rule::Plain => return s.iter().for_each(|v| out.signed(*v, bits)),
        _ => {}
    }
    s[..order].iter().for_each(|v| out.signed(*v, bits));
    if let Rule::Weights { by, shift } = &sub.rule {
        out.put(u64::from(PRECISION - 1), 4);
        out.put(u64::from(*shift), 5);
        by.iter().for_each(|w| out.signed(i64::from(*w), PRECISION));
    }
    // The kind with five bits for how many low ones there are.
    out.put(1, 2);
    out.put(u64::from(sub.parts), 4);
    let size = s.len() >> sub.parts;
    for (i, k) in sub.low.iter().enumerate() {
        out.put(u64::from(*k), 5);
        let from = (i * size).max(order) - order;
        for v in &sub.wrong[from..(i + 1) * size - order] {
            let v = zigzag(*v);
            out.unary(v >> k);
            out.put(v, *k);
        }
    }
}

/// A stream being written, a block at a time.
pub(crate) struct Flac {
    channels: usize,
    rate: u32,
    bits: u32,
    /// What is waiting for a block to be full, a channel each.
    held: Vec<Vec<i64>>,
    window: Vec<f64>,
    blocks: u64,
    frames: u64,
    sizes: (u32, u32),
    /// What is said of the song, each with its name and a `=` before it.
    pub words: Vec<String>,
    /// The cover, as it is in a block of its own.
    pub picture: Option<Vec<u8>>,
    sum: Md5,
}

impl Flac {
    pub fn new(channels: u16, rate: u32, bits: u32) -> Self {
        Self {
            channels: usize::from(channels.clamp(1, 8)),
            rate,
            bits,
            held: vec![Vec::with_capacity(BLOCK); usize::from(channels.clamp(1, 8))],
            window: hann(BLOCK),
            blocks: 0,
            frames: 0,
            sizes: (u32::MAX, 0),
            words: Vec::new(),
            picture: None,
            sum: Md5::new(),
        }
    }

    /// What is before the sound. Written at first for the room, and again at the
    /// end, when it is known.
    pub fn head(&mut self) -> Vec<u8> {
        let mut b = Bits::default();
        b.put(u64::from(u32::from_be_bytes(*b"fLaC")), 32);
        b.put(0, 8); // what is said of the stream; words come after it
        b.put(34, 24);
        b.put(BLOCK as u64, 16);
        b.put(BLOCK as u64, 16);
        b.put(u64::from(self.sizes.0.min(self.sizes.1)), 24);
        b.put(u64::from(self.sizes.1), 24);
        b.put(u64::from(self.rate), 20);
        b.put(self.channels as u64 - 1, 3);
        b.put(u64::from(self.bits - 1), 5);
        b.put(self.frames >> 32, 4);
        b.put(self.frames, 32);
        b.out.extend(self.sum.clone().finish());
        // Whose hand it is, and what is said of the song.
        let by = b"Applause";
        let said: u32 = self.words.iter().map(|w| 4 + w.len() as u32).sum();
        // The last block says that it is.
        let last = |kind: u8, is: bool| if is { kind | 0x80 } else { kind };
        b.out.push(last(4, self.picture.is_none()));
        b.out
            .extend((8 + by.len() as u32 + said).to_be_bytes().into_iter().skip(1));
        b.out.extend((by.len() as u32).to_le_bytes());
        b.out.extend(by);
        b.out.extend((self.words.len() as u32).to_le_bytes());
        for word in &self.words {
            b.out.extend((word.len() as u32).to_le_bytes());
            b.out.extend(word.as_bytes());
        }
        if let Some(picture) = &self.picture {
            b.out.push(last(6, true));
            b.out.extend((picture.len() as u32).to_be_bytes().into_iter().skip(1));
            b.out.extend(picture);
        }
        b.out
    }

    /// One sample of one channel; whole frames at a time, please.
    pub fn push(&mut self, channel: usize, v: i32) {
        self.held[channel].push(i64::from(v));
    }

    /// Write the blocks that are full, or with `all` what there is.
    pub fn flush(&mut self, to: &mut impl Write, all: bool) -> io::Result<()> {
        while self.held[0].len() >= BLOCK || (all && !self.held[0].is_empty()) {
            let n = self.held[0].len().min(BLOCK);
            let block: Vec<Vec<i64>> = self
                .held
                .iter_mut()
                .map(|c| c.drain(..n).collect())
                .collect();
            let bytes = self.block(&block);
            self.sizes.0 = self.sizes.0.min(bytes.len() as u32);
            self.sizes.1 = self.sizes.1.max(bytes.len() as u32);
            self.blocks += 1;
            self.frames += n as u64;
            to.write_all(&bytes)?;
        }
        Ok(())
    }

    fn block(&mut self, block: &[Vec<i64>]) -> Vec<u8> {
        let n = block[0].len();
        let wide = self.bits as usize / 8;
        let mut raw = Vec::with_capacity(n * block.len() * wide);
        for i in 0..n {
            for c in block {
                raw.extend_from_slice(&c[i].to_le_bytes()[..wide]);
            }
        }
        self.sum.add(&raw);

        let own;
        let window = match n == BLOCK {
            true => &self.window,
            false => {
                own = hann(n);
                &own
            }
        };
        let plain: Vec<Sub> = block.iter().map(|c| sub(c, window, self.bits)).collect();
        // Which two of left, right, middle and difference say it in least.
        let (mut how, mut chosen) = (block.len() as u64 - 1, plain);
        let (mid, side): (Vec<i64>, Vec<i64>);
        let mut of: Vec<(&[i64], u32)> = block.iter().map(|c| (&c[..], self.bits)).collect();
        if let [l, r] = block {
            mid = l.iter().zip(r).map(|(l, r)| (l + r) >> 1).collect();
            side = l.iter().zip(r).map(|(l, r)| l - r).collect();
            let (m, s) = (
                sub(&mid, window, self.bits),
                sub(&side, window, self.bits + 1),
            );
            let (lb, rb) = (chosen[0].bits, chosen[1].bits);
            let ways = [
                (1, lb + rb),
                (8, lb + s.bits),
                (9, s.bits + rb),
                (10, m.bits + s.bits),
            ];
            how = ways.iter().min_by_key(|w| w.1).map_or(1, |w| w.0);
            let more = self.bits + 1;
            match how {
                8 => (chosen[1], of[1]) = (s, (&side[..], more)),
                9 => (chosen[0], of[0]) = (s, (&side[..], more)),
                10 => {
                    chosen = vec![m, s];
                    of = vec![(&mid, self.bits), (&side, more)];
                }
                _ => {}
            }
        }

        let mut b = Bits::default();
        b.put(0b1111_1111_1111_1000, 16);
        b.put(0b0111, 4); // how many there are is said below, in 16 bits
        b.put(0, 4); // the rate is the stream's
        b.put(how, 4);
        b.put(if self.bits == 24 { 0b110 } else { 0b100 } << 1, 4);
        b.utf8(self.blocks);
        b.put(n as u64 - 1, 16);
        let crc = crc8(&b.out);
        b.put(u64::from(crc), 8);
        for (sub, (s, bits)) in chosen.iter().zip(of) {
            write_sub(&mut b, s, sub, bits);
        }
        b.align();
        let crc = crc16(&b.out);
        b.put(u64::from(crc), 16);
        b.out
    }
}

fn hann(n: usize) -> Vec<f64> {
    let step = std::f64::consts::TAU / n.max(2) as f64;
    (0..n)
        .map(|i| 0.5 - 0.5 * ((i as f64 + 0.5) * step).cos())
        .collect()
}

/// The sum by which a FLAC says what was in it, so that what reads it can tell
/// whether it still is.
#[derive(Clone)]
struct Md5 {
    state: [u32; 4],
    held: Vec<u8>,
    len: u64,
}

impl Md5 {
    fn new() -> Self {
        Self {
            state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476],
            held: Vec::new(),
            len: 0,
        }
    }

    fn add(&mut self, bytes: &[u8]) {
        self.len += bytes.len() as u64;
        self.held.extend_from_slice(bytes);
        let whole = self.held.len() / 64 * 64;
        let rest = self.held.split_off(whole);
        let blocks = std::mem::replace(&mut self.held, rest);
        blocks.chunks_exact(64).for_each(|b| self.round(b));
    }

    fn round(&mut self, block: &[u8]) {
        const TURNS: [[u32; 4]; 4] = [
            [7, 12, 17, 22],
            [5, 9, 14, 20],
            [4, 11, 16, 23],
            [6, 10, 15, 21],
        ];
        static SINES: std::sync::OnceLock<[u32; 64]> = std::sync::OnceLock::new();
        let sines = SINES.get_or_init(|| {
            std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32)
        });
        let word = |i: usize| {
            let b = &block[4 * i..4 * i + 4];
            u32::from_le_bytes([b[0], b[1], b[2], b[3]])
        };
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let sum = a
                .wrapping_add(f)
                .wrapping_add(sines[i])
                .wrapping_add(word(g));
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(TURNS[i / 16][i % 4]));
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }

    fn finish(mut self) -> [u8; 16] {
        let bits = self.len * 8;
        let pad = 64 - (self.len as usize + 8) % 64;
        let mut end = vec![0u8; pad];
        end[0] = 0x80;
        end.extend(bits.to_le_bytes());
        self.add(&end);
        let mut out = [0; 16];
        for (o, s) in out.chunks_exact_mut(4).zip(self.state) {
            o.copy_from_slice(&s.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_is_the_one_everybody_has() {
        let of = |s: &str| {
            let mut m = Md5::new();
            m.add(s.as_bytes());
            m.finish()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        assert_eq!(of(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(of("message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
        let long =
            "12345678901234567890123456789012345678901234567890123456789012345678901234567890";
        assert_eq!(of(long), "57edf4a22be3c955ac49da2e2107b67a");
    }

    #[test]
    fn a_number_is_as_utf8_has_it() {
        for c in ['a', 'é', '€', '𝄞'] {
            let mut b = Bits::default();
            b.utf8(u64::from(u32::from(c)));
            assert_eq!(b.out, c.to_string().as_bytes());
        }
    }
}
