//! **Lines into bits**: how coarse the steps of each band are for the noise to be what it can
//! be, and the codes of what comes of it.

use std::sync::OnceLock;

use super::split::{Cut, LINES};
use super::tables::{CODES, FOURS, LIFT, LONG, MORE, SHORT, STEPS};

/// The most bits that half a packet of one channel can have.
pub const MOST_BITS: usize = 4_095;
/// The largest value there is a code for.
const LARGEST: f32 = 8_191.0 + 14.0;

/// Bits in a row.
#[derive(Default)]
pub struct Bits {
    pub bytes: Vec<u8>,
    /// How many of the last byte are still free.
    free: u32,
}

impl Bits {
    pub fn put(&mut self, value: u32, many: u32) {
        let mut left = many;
        while left > 0 {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            let now = left.min(self.free);
            let some = value >> (left - now) & ((1 << now) - 1);
            *self.bytes.last_mut().expect("a byte") |= (some << (self.free - now)) as u8;
            self.free -= now;
            left -= now;
        }
    }

    pub fn len(&self) -> usize {
        self.bytes.len() * 8 - self.free as usize
    }
}

/// Of each table, the length of a code with its signs, and the code.
struct Lookup {
    /// By the number of the table; 16 stands for 16 to 23, and 24 for the rest.
    tables: Vec<Option<(usize, &'static [u32])>>,
    /// What a value stands for: to the power of four thirds.
    worth: Vec<f32>,
}

fn lookup() -> &'static Lookup {
    static LOOKUP: OnceLock<Lookup> = OnceLock::new();
    LOOKUP.get_or_init(|| {
        let mut tables = vec![None; 25];
        for (k, codes) in &CODES {
            tables[*k] = Some((codes.to, codes.codes));
        }
        let worth = (0..8_210).map(|q| (q as f32).powf(4.0 / 3.0)).collect();
        Lookup { tables, worth }
    })
}

/// A band of lines with one step for all of them.
#[derive(Clone, Copy)]
struct Band {
    from: usize,
    to: usize,
    /// How fine the step of it can be told to be: in the lower half, in the upper, or not.
    half: Option<usize>,
}

fn bands(cut: Cut, rate: usize) -> Vec<Band> {
    if cut == Cut::Short {
        let edges = &SHORT[rate];
        let of = |k: usize| (k < 12).then_some(usize::from(k >= 6));
        let each = (0..13).flat_map(|k| {
            let (from, wide) = (3 * edges[k], edges[k + 1] - edges[k]);
            (0..3).map(move |w| Band { from: from + w * wide, to: from + (w + 1) * wide, half: of(k) })
        });
        each.collect()
    } else {
        let of = |k: usize| (k < 21).then_some(usize::from(k >= 11));
        LONG[rate].windows(2).enumerate().map(|(k, e)| Band { from: e[0], to: e[1], half: of(k) }).collect()
    }
}

/// Which line of the sound each of those of a short half packet is, in the order they are
/// written: a band at a time, and in it one of the three after the other.
pub fn order(rate: usize) -> [usize; LINES] {
    let mut out = [0; LINES];
    let mut to = out.iter_mut();
    for edges in SHORT[rate].windows(2) {
        for w in 0..3 {
            for line in edges[0]..edges[1] {
                *to.next().expect("as many") = line / 6 * 18 + line % 6 * 3 + w;
            }
        }
    }
    out
}

/// Half a packet of one channel, to be written with more or less noise.
pub struct Half {
    pub cut: Cut,
    lines: [f32; LINES],
    /// To the power of three quarters, as it is rounded.
    bent: [f32; LINES],
    bands: Vec<Band>,
    pub loud: Vec<f32>,
    /// What noise each band can have.
    pub can: Vec<f32>,
    /// What noise there is at each step, where it has been tried.
    tried: Vec<[f32; 256]>,
    rate: usize,
}

/// How one is written.
#[derive(Clone)]
pub struct Written {
    values: [i32; LINES],
    /// How coarse all of it is, in quarters of a doubling, and each band finer by so much.
    coarse: i32,
    finer: Vec<u8>,
    /// Which pair of lengths those are told in.
    told: usize,
    lift: bool,
    double: bool,
    pairs: usize,
    fours: usize,
    flat: bool,
    /// Which table each stretch has, and how many bands the first two are.
    tables: [usize; 3],
    stretch: [usize; 2],
    pub bits: usize,
}

impl Half {
    /// `lines` in the order they are written in.
    pub fn new(cut: Cut, rate: usize, lines: [f32; LINES]) -> Self {
        let bands = bands(cut, rate);
        let bent = lines.map(|x| {
            let root = x.abs().sqrt();
            root * root.sqrt()
        });
        let loud = bands.iter().map(|b| lines[b.from..b.to].iter().map(|x| x * x).sum()).collect();
        let tried = vec![[-1.0; 256]; bands.len()];
        Self { cut, lines, bent, loud, can: vec![0.0; bands.len()], tried, rate, bands }
    }

    /// What can be in each band, of what can be at each line and what is there.
    pub fn allow(&mut self, beside: &[(f32, f32); LINES], least: &[f32; LINES]) {
        for ((can, b), loud) in self.can.iter_mut().zip(&self.bands).zip(&self.loud) {
            let some = &beside[b.from..b.to];
            let (noise, sound) = some.iter().fold((0.0, 0.0), |(n, s), x| (n + x.0, s + x.1));
            let least: f32 = least[b.from..b.to].iter().sum();
            *can = (loud * noise / f32::max(sound, 1e-20)).max(least);
        }
    }

    /// About how many bits it needs, to choose between two ways of writing the same.
    pub fn need(&self) -> f32 {
        let each = self.bands.iter().zip(self.loud.iter().zip(&self.can));
        each.map(|(b, (loud, can))| (b.to - b.from) as f32 * (1.0 + loud / can.max(1e-20)).log2()).sum()
    }

    fn rounded(x: f32, by: f32) -> i32 {
        (x * by + 0.4054) as i32
    }

    fn by(step: i32) -> f32 {
        ((step - 210) as f32 * -3.0 / 16.0).exp2()
    }

    /// The noise of a band at a step.
    fn noise(&mut self, k: usize, step: i32) -> f32 {
        let was = self.tried[k][step as usize];
        if was >= 0.0 {
            return was;
        }
        let Band { from, to, .. } = self.bands[k];
        let (by, size) = (Self::by(step), ((step - 210) as f32 / 4.0).exp2());
        let worth = &lookup().worth;
        let each = self.lines[from..to].iter().zip(&self.bent[from..to]);
        let noise = each.map(|(x, bent)| {
            let off = x.abs() - worth[(Self::rounded(*bent, by) as usize).min(8_207)] * size;
            off * off
        });
        let noise = noise.sum();
        self.tried[k][step as usize] = noise;
        noise
    }

    /// The largest line of a band, bent, and the finest step there are codes for it at.
    fn finest(&self, k: usize) -> (f32, i32) {
        let Band { from, to, .. } = self.bands[k];
        let most = self.bent[from..to].iter().fold(0.0f32, |m, x| m.max(*x));
        let least = 210.0 + 16.0 / 3.0 * (most / LARGEST).log2();
        (most, least.ceil().clamp(0.0, 255.0) as i32)
    }

    /// The coarsest step with no more noise in the band than this. `None` if it can be left
    /// out altogether.
    fn coarsest(&mut self, k: usize, can: f32) -> Option<i32> {
        if self.loud[k] <= can {
            return None;
        }
        let (most, least) = self.finest(k);
        // Everything is rounded to nothing beyond this.
        let whole = 210.0 + 16.0 / 3.0 * (most / 0.5946).log2();
        let (mut low, mut high) = (least, (whole.floor().clamp(0.0, 255.0) as i32).max(least));
        while low < high {
            let middle = (low + high + 1) / 2;
            match self.noise(k, middle) <= can {
                true => low = middle,
                false => high = middle - 1,
            }
        }
        // The noise does not grow evenly, and a step further on is often no worse.
        while low < 255 && f64::from(low) < f64::from(whole.floor()) && self.noise(k, low + 1) <= can {
            low += 1;
        }
        Some(low)
    }

    /// Written with so many times the noise that it can have.
    pub fn write(&mut self, more: f32) -> Written {
        let steps: Vec<Option<i32>> = (0..self.bands.len())
            .map(|k| {
                let mut can = self.can[k] * more;
                // A band that is heard is not left out until there is no other way.
                if self.can[k] < self.loud[k] {
                    can = can.min(0.5 * self.loud[k] * more.max(1.0).powf(0.25));
                }
                self.coarsest(k, can)
            })
            .collect();
        let mut w = Written {
            values: [0; LINES],
            coarse: 210,
            finer: vec![0; self.bands.len()],
            told: 0,
            lift: false,
            double: false,
            pairs: 0,
            fours: 0,
            flat: false,
            tables: [0; 3],
            stretch: [0; 2],
            bits: 0,
        };
        let Some(coarse) = steps.iter().flatten().max().copied() else {
            return w;
        };
        // As fine as the finest need it to be, as far as it can be told.
        let room = |double: bool, half: Option<usize>| match (half, double) {
            (None, _) => 3,
            (Some(0), false) => 30,
            (Some(0), true) => 60,
            (Some(_), false) => 14,
            (Some(_), true) => 28,
        };
        let finest: Vec<i32> = (0..self.bands.len()).map(|k| self.finest(k).1).collect();
        let loudest = finest.iter().max().copied().unwrap_or(0);
        let reach = |double: bool| {
            let each = self.bands.iter().zip(&steps);
            let least = each.filter_map(|(b, s)| s.map(|s| s + room(double, b.half))).min();
            coarse.min(least.unwrap_or(coarse).max(loudest))
        };
        w.double = reach(false) < coarse;
        w.coarse = reach(w.double);
        let unit = if w.double { 4 } else { 2 };
        let each = w.finer.iter_mut().zip(&self.bands).zip(steps.iter().zip(&finest));
        for ((finer, b), (step, finest)) in each {
            if let (Some(step), Some(half)) = (step, b.half) {
                let finer_by = ((w.coarse - step).max(0) as u32).div_ceil(unit);
                // No finer than there are codes for, nor, beside one that is very loud, than
                // it can be told.
                let most = (w.coarse - finest).max(0) as u32 / unit;
                *finer = finer_by.min([15, 7][half]).min(most) as u8;
            }
        }
        for (k, step) in steps.iter().enumerate().filter(|(_, s)| s.is_some()) {
            debug_assert!(step.is_some());
            let by = Self::by(w.coarse - (unit as i32) * i32::from(w.finer[k]));
            let Band { from, to, .. } = self.bands[k];
            for i in from..to {
                let q = Self::rounded(self.bent[i], by).min(8_206);
                w.values[i] = if self.lines[i] < 0.0 { -q } else { q };
            }
        }
        if self.cut != Cut::Short {
            let lifted = || w.finer.iter().zip(LIFT).filter(|(_, l)| *l > 0);
            if lifted().all(|(f, l)| *f >= l) {
                w.lift = true;
                w.finer.iter_mut().zip(LIFT).for_each(|(f, l)| *f -= l);
            }
        }
        let mut most = [0u8; 2];
        let mut many = [0usize; 2];
        for (finer, b) in w.finer.iter().zip(&self.bands) {
            if let Some(half) = b.half {
                most[half] = most[half].max(*finer);
                many[half] += 1;
            }
        }
        let fits = |bits: u32, most: u8| u32::from(most) < 1 << bits;
        let cost = |(a, b): (u32, u32)| a as usize * many[0] + b as usize * many[1];
        let told = (0..16).filter(|k| fits(STEPS[*k].0, most[0]) && fits(STEPS[*k].1, most[1]));
        w.told = told.min_by_key(|k| cost(STEPS[*k])).expect("they fit in the longest");
        w.bits = cost(STEPS[w.told]) + self.count(&mut w);
        w
    }

    /// Choose the codes, and say how many bits they are.
    fn count(&self, w: &mut Written) -> usize {
        let end = w.values.iter().rposition(|q| *q != 0).map_or(0, |k| (k + 2) / 2 * 2);
        let mut big = end;
        while big >= 4 && w.values[big - 4..big].iter().all(|q| q.abs() <= 1) {
            big -= 4;
        }
        (w.pairs, w.fours) = (big / 2, (end - big) / 4);
        let (mut by_table, mut flat) = (0, 0);
        for four in w.values[big..end].chunks_exact(4) {
            let signs = four.iter().filter(|q| **q != 0).count();
            by_table += FOURS[four_of(four)].0 as usize + signs;
            flat += 4 + signs;
        }
        w.flat = flat < by_table;
        let mut bits = flat.min(by_table);

        let stretch = |from: usize, to: usize| best(&w.values[from.min(big)..to.min(big)]);
        if self.cut != Cut::Long {
            // Where there are only two, and where the second begins is laid down.
            let (a, b) = (stretch(0, 36), stretch(36, LINES));
            w.tables = [a.0, b.0, 0];
            return bits + a.1 + b.1;
        }
        let edges = &LONG[self.rate];
        // Every stretch of bands there can be first, and then every one from there.
        let ends = edges.iter().position(|e| *e >= big).unwrap_or(22);
        let mut least = (usize::MAX, [0; 3], [0; 2]);
        let firsts: Vec<(usize, usize)> =
            (1..=16.min(ends.max(1))).map(|n| stretch(0, edges[n])).collect();
        let lasts: Vec<(usize, usize)> =
            (2..=ends.max(2)).map(|n| stretch(edges[n], LINES)).collect();
        for (a, first) in firsts.iter().enumerate() {
            for b in 0..8 {
                let (second, third) = (a + 1, (a + b + 2).min(22));
                if b > 0 && third > ends.max(a + 2) {
                    break;
                }
                let last = lasts.get(third - 2).copied().unwrap_or((0, 0));
                if first.1 + last.1 >= least.0 {
                    continue;
                }
                let middle = stretch(edges[second], edges[third]);
                let all = first.1 + middle.1 + last.1;
                if all < least.0 {
                    least = (all, [first.0, middle.0, last.0], [a, b]);
                }
            }
        }
        bits += least.0;
        (w.tables, w.stretch) = (least.1, least.2);
        bits
    }
}

fn four_of(four: &[i32]) -> usize {
    four.iter().fold(0, |k, q| 2 * k + usize::from(*q != 0))
}

/// The table with the fewest bits for these, and how many.
fn best(values: &[i32]) -> (usize, usize) {
    let most = values.iter().fold(0, |m, q| m.max(q.abs())) as usize;
    if most == 0 {
        return (0, 0);
    }
    let tables = &lookup().tables;
    let count = |table: usize, more: usize| {
        let (to, codes) = tables[table].expect("there is one");
        let pair = |p: &[i32]| {
            let (a, b) = (p[0].unsigned_abs() as usize, p[1].unsigned_abs() as usize);
            let long = if table >= 16 { more * (usize::from(a > 14) + usize::from(b > 14)) } else { 0 };
            let code = codes[a.min(to - 1) * to + b.min(to - 1)] >> 12;
            code as usize + usize::from(a > 0) + usize::from(b > 0) + long
        };
        values.chunks_exact(2).map(pair).sum::<usize>()
    };
    let of = |tables: &[usize]| {
        tables.iter().map(|t| (*t, count(*t, 0))).min_by_key(|x| x.1).expect("some")
    };
    match most {
        1 => of(&[1]),
        2 => of(&[2, 3]),
        3 => of(&[5, 6]),
        4 | 5 => of(&[7, 8, 9]),
        6 | 7 => of(&[10, 11, 12]),
        8..=15 => {
            let small = of(&[13, 15]);
            // One of the two goes on past 15 as well, and costs less where that is rare.
            let more = MORE[8] as usize;
            let large = (24, count(24, more));
            if large.1 < small.1 { large } else { small }
        }
        _ => {
            let fits = |k: &usize| most - 15 < 1 << MORE[*k];
            let (a, b) = ((0..8).find(fits).expect("13 bits"), (8..16).find(fits).expect("13 bits"));
            let (x, y) = (count(16, MORE[a] as usize), count(24, MORE[b] as usize));
            if x <= y { (16 + a, x) } else { (16 + b, y) }
        }
    }
}

impl Written {
    /// What is said of it at the head of the packet.
    pub fn said(&self, cut: Cut, to: &mut Bits) {
        to.put(self.bits as u32, 12);
        to.put(self.pairs as u32, 9);
        to.put(self.coarse as u32, 8);
        to.put(self.told as u32, 4);
        to.put(u32::from(cut != Cut::Long), 1);
        if cut == Cut::Long {
            self.tables.iter().for_each(|t| to.put(*t as u32, 5));
            to.put(self.stretch[0] as u32, 4);
            to.put(self.stretch[1] as u32, 3);
        } else {
            to.put(cut as u32, 2);
            to.put(0, 1);
            self.tables[..2].iter().for_each(|t| to.put(*t as u32, 5));
            to.put(0, 9);
        }
        to.put(u32::from(self.lift), 1);
        to.put(u32::from(self.double), 1);
        to.put(u32::from(self.flat), 1);
    }

    /// The thing itself.
    pub fn put(&self, half: &Half, to: &mut Bits) {
        let from = to.len();
        for (finer, b) in self.finer.iter().zip(&half.bands) {
            if let Some(which) = b.half {
                let bits = [STEPS[self.told].0, STEPS[self.told].1][which];
                to.put(u32::from(*finer), bits);
            }
        }
        let big = 2 * self.pairs;
        let edges = match half.cut {
            Cut::Long => {
                let edges = &LONG[half.rate];
                let first = self.stretch[0] + 1;
                [edges[first], edges[(first + self.stretch[1] + 1).min(22)], LINES]
            }
            _ => [36, LINES, LINES],
        };
        let mut at = 0;
        for (table, end) in self.tables.iter().zip(edges) {
            let end = end.min(big).max(at);
            if *table > 0 {
                pairs(&self.values[at..end], *table, to);
            }
            at = end;
        }
        for four in self.values[big..big + 4 * self.fours].chunks_exact(4) {
            let k = four_of(four);
            let (long, code) = if self.flat { (4, 15 - k as u32) } else { FOURS[k] };
            to.put(code, long);
            four.iter().filter(|q| **q != 0).for_each(|q| to.put(u32::from(*q < 0), 1));
        }
        debug_assert_eq!(to.len() - from, self.bits);
    }
}

fn pairs(values: &[i32], table: usize, to: &mut Bits) {
    let (which, more) = match table {
        0..16 => (table, 0),
        16..24 => (16, MORE[table - 16]),
        _ => (24, MORE[table - 16]),
    };
    let (many, codes) = lookup().tables[which].expect("there is one");
    for p in values.chunks_exact(2) {
        let [a, b] = [p[0].unsigned_abs(), p[1].unsigned_abs()];
        let code = codes[(a as usize).min(many - 1) * many + (b as usize).min(many - 1)];
        to.put(code & 4_095, code >> 12);
        for (q, size) in [(p[0], a), (p[1], b)] {
            if more > 0 && size > 14 {
                to.put(size - 15, more);
            }
            if size > 0 {
                to.put(u32::from(q < 0), 1);
            }
        }
    }
}
