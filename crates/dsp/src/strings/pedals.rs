//! **What lies on the floor** between the guitar and the amplifier.
//!
//! In the order a player would put them in: a [`Gate`] that shuts between two
//! strokes of a riff, an octave below ([`Under`]), a [`Wah`], a boost that
//! tightens, and something that distorts by itself ([`DIRT`]). The last two
//! bend, so they are worked out with the amplifier at its rate ([`finer`]
//! (super::finer)).
//!
//! What they are made of is read off what is printed about the kinds: the boost
//! keeps the lows out of what it bends and adds it to what it was given
//! (Yeh, Abel and Smith 2007); the fuzz is two transistors that clip and a tone
//! control that is hollow in the middle; the chainsaw is one that clips more on
//! one side and one that does not, and after them two bands turned all the way
//! up, at 90 Hz and around 1 kHz, which are the sound of it.

use super::finer::{
    filter, settle, share, under, Abreast, Bend, Either, Pair, Passed, Poles, Shape,
};
use crate::effects::common::db2lin;
use crate::parts::wide::Eight;

/// What distorts. **Permanent order.**
pub const DIRT: &[&str] = &[
    "None",
    "Distortion",
    "Fuzz",
    "Fuzz, an octave up",
    "Chainsaw",
];

/// **Permanent order.**
pub const WAHS: &[&str] = &["off", "where it is set", "how hard it is played"];

/// Where they all stand, each from 0 to 1 unless it says what it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pedals {
    /// 0 for none.
    pub gate: f32,
    /// Seconds it takes to shut.
    pub shuts: f32,
    pub boost: f32,
    pub tight: f32,
    /// Which of [`DIRT`].
    pub dirt: usize,
    pub much: f32,
    pub tone: f32,
    pub under: f32,
    /// Which of [`WAHS`], and where its treadle is.
    pub wah: usize,
    pub treadle: f32,
}

impl Pedals {
    /// Whether any of it bends.
    pub fn bend(&self) -> bool {
        self.boost > 0.0 || self.dirt > 0
    }
}

/// **The gate.** It listens to the string itself and not to what the amplifier
/// makes of it, and shuts before the amplifier and behind it at once, so that
/// nothing is left to die away.
///
/// The loudest there has been within the last hundredth of a second or two
/// decides. That is a period of the lowest string, so it never shuts inside a
/// note, and there is no tail for it to wait for. It counts from the first it
/// hears after nothing, whenever anybody began to ask it.
pub struct Gate {
    rate: f32,
    open: f32,
    /// The level it opens at.
    over: f32,
    shut: f32,
    parts: [Pair; 2],
    count: u32,
    each: u32,
    gain: Pair,
    is_open: [bool; 2],
}

impl Gate {
    pub fn new(rate: f32) -> Self {
        Gate {
            rate,
            open: share(700.0, rate),
            over: 0.0,
            shut: 0.1,
            parts: [[0.0; 2]; 2],
            count: 0,
            each: (0.0065 * rate) as u32,
            gain: [0.0; 2],
            is_open: [false; 2],
        }
    }

    pub fn set(&mut self, p: &Pedals) {
        // From 75 to 25 dB under a firm stroke.
        self.over = match p.gate > 0.0 {
            true => db2lin(-75.0 + 50.0 * p.gate),
            false => 0.0,
        };
        // Down by 60 dB in the time it says.
        self.shut = 1.0 - (-6.9 / (p.shuts.max(0.0005) * self.rate)).exp();
    }

    pub fn clear(&mut self) {
        self.parts = [[0.0; 2]; 2];
        (self.gain, self.is_open) = ([0.0; 2], [false; 2]);
    }

    pub fn on(&self) -> bool {
        self.over > 0.0
    }

    /// How far it is open for each sample of `l` and `r`.
    pub fn hear(&mut self, l: &[f32], r: &[f32], gains: &mut [Pair]) {
        for (g, (l, r)) in gains.iter_mut().zip(l.iter().zip(r)) {
            let x = [l.abs(), r.abs()];
            if self.parts == [[0.0; 2]; 2] {
                self.count = 0;
            }
            self.count += 1;
            if self.count >= self.each {
                self.count = 0;
                self.parts = [[0.0; 2], self.parts[0]];
            }
            for k in 0..2 {
                self.parts[0][k] = self.parts[0][k].max(x[k]);
                let most = self.parts[0][k].max(self.parts[1][k]);
                let edge = if self.is_open[k] { 0.5 } else { 1.0 };
                self.is_open[k] = most > self.over * edge;
                let (to, by) = match self.is_open[k] {
                    true => (1.0, self.open),
                    false => (0.0, self.shut),
                };
                self.gain[k] += by * (to - self.gain[k]);
                if self.gain[k] < 1e-6 {
                    self.gain[k] = 0.0;
                }
            }
            *g = self.gain;
        }
    }
}

/// **An octave below**, as it is done with a divider: what is under the note's
/// second partial is turned over every other time it comes up through nothing.
/// One string at a time; a chord makes it stumble, as it does a real one.
pub struct Under {
    share: f32,
    low: [Pair; 3],
    way: Pair,
    armed: [bool; 2],
    out: [Pair; 2],
    smooth: f32,
}

impl Under {
    pub fn new(rate: f32) -> Self {
        Under {
            share: share(150.0, rate),
            low: Default::default(),
            way: [1.0; 2],
            armed: [false; 2],
            out: Default::default(),
            smooth: share(260.0, rate),
        }
    }

    pub fn clear(&mut self) {
        (self.low, self.out) = Default::default();
    }

    pub fn run(&mut self, much: f32, l: &mut [f32], r: &mut [f32]) {
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let mut x = [*l, *r];
            for k in 0..2 {
                let mut v = x[k];
                for low in &mut self.low {
                    low[k] += self.share * (v - low[k]);
                    v = low[k];
                }
                // How far it has to fall before it counts as having been down.
                let size = self.low[0][k].abs();
                if v < -0.1 * size {
                    self.armed[k] = true;
                } else if v > 0.0 && self.armed[k] {
                    self.armed[k] = false;
                    self.way[k] = -self.way[k];
                }
                let mut y = v * self.way[k];
                for out in &mut self.out {
                    out[k] += self.smooth * (y - out[k]);
                    y = out[k];
                }
                x[k] += 5.0 * much * y;
            }
            [*l, *r] = x;
        }
        self.low.iter_mut().for_each(|x| settle(x));
        self.out.iter_mut().for_each(|x| settle(x));
    }
}

/// **A wah**: one sharp hump that a foot moves from 400 Hz to 2.2 kHz, with the
/// lows let through under it.
pub struct Wah {
    rate: f32,
    at: Pair,
    loud: Pair,
    memory: [Pair; 2],
}

impl Wah {
    pub fn new(rate: f32) -> Self {
        Wah {
            rate,
            at: [0.0; 2],
            loud: [0.0; 2],
            memory: [[0.0; 2]; 2],
        }
    }

    pub fn clear(&mut self) {
        self.memory = [[0.0; 2]; 2];
        self.loud = [0.0; 2];
    }

    /// `treadle` is from 0, up, to 1, pushed down.
    pub fn run(&mut self, by_itself: bool, treadle: f32, l: &mut [f32], r: &mut [f32]) {
        let n = l.len() as f32;
        let glide = 1.0 - (-n / (0.012 * self.rate)).exp();
        let fall = 1.0 - (-n / (0.09 * self.rate)).exp();
        for (k, x) in [l, r].into_iter().enumerate() {
            let most = x.iter().fold(0.0f32, |a, b| a.max(b.abs()));
            let near = if most > self.loud[k] {
                0.6 * glide.max(0.05)
            } else {
                fall
            };
            self.loud[k] += near * (most - self.loud[k]);
            let to = match by_itself {
                true => (treadle * 2.2 * self.loud[k].sqrt()).min(1.0),
                false => treadle,
            };
            self.at[k] += glide * (to - self.at[k]);
            let hz = 400.0 * 5.5f32.powf(self.at[k]);
            let g = (std::f32::consts::PI * (hz / self.rate).min(0.45)).tan();
            // Narrower pushed down.
            let damp = 0.30 - 0.12 * self.at[k];
            let a1 = 1.0 / (1.0 + g * (g + damp));
            let (a2, a3) = (g * a1, g * g * a1);
            let [mut s1, mut s2] = [self.memory[0][k], self.memory[1][k]];
            for x in x.iter_mut() {
                let v3 = *x - s2;
                let band = a1 * s1 + a2 * v3;
                let low = s2 + a2 * s1 + a3 * v3;
                s1 = 2.0 * band - s1;
                s2 = 2.0 * low - s2;
                *x = 0.9 * band + 0.35 * low;
            }
            (self.memory[0][k], self.memory[1][k]) = (s1, s2);
        }
        self.memory.iter_mut().for_each(|x| settle(x));
        if self.loud[0].max(self.loud[1]) < 1e-9 {
            self.loud = [0.0; 2];
        }
    }
}

/// One curve with what it is fed and gives out.
#[derive(Clone, Copy, Default)]
struct Clip {
    gain: f32,
    lean: f32,
    rest: f32,
    under: f32,
    over: f32,
    low: Pair,
    high: Pair,
    bend: Bend,
}

impl Clip {
    fn set(&mut self, db: f32, lean: f32, under: f32, over: f32, rate: f32) {
        self.gain = db2lin(db);
        if self.lean != lean {
            self.lean = lean;
            self.bend = Bend::at(lean);
        }
        self.rest = lean / (1.0 + lean * lean).sqrt();
        self.under = share(under, rate);
        self.over = share(over, rate);
    }

    fn clear(&mut self) {
        (self.low, self.high) = Default::default();
        self.bend = Bend::at(self.lean);
    }

    #[inline(always)]
    fn run(&mut self, x: &mut [Pair]) {
        for x in x.iter_mut() {
            for k in 0..2 {
                self.low[k] += self.under * (x[k] - self.low[k]);
                x[k] = self.gain * (x[k] - self.low[k]) + self.lean;
            }
        }
        self.bend.run(x);
        for x in x.as_flattened_mut() {
            *x -= self.rest;
        }
        under(x, &mut self.high, self.over);
        settle(&mut self.low);
    }
}

/// Two of them, side by side: see [`Abreast`].
struct Clips<E> {
    gain: E,
    lean: E,
    rest: E,
    under: E,
    over: E,
    now: Held<E>,
}

/// What they remember.
#[derive(Clone, Copy)]
struct Held<E> {
    low: E,
    high: E,
    x: E,
    root: E,
}

impl<E: Eight> Clips<E> {
    #[inline(always)]
    fn of(two: &[Clip; 2]) -> Self {
        let each = |f: &dyn Fn(&Clip, usize) -> f32| {
            E::of(&std::array::from_fn(|n| f(&two[n / 2 % 2], n % 2)))
        };
        Clips {
            gain: each(&|c, _| c.gain),
            lean: each(&|c, _| c.lean),
            rest: each(&|c, _| c.rest),
            under: each(&|c, _| c.under),
            over: each(&|c, _| c.over),
            now: Held {
                low: each(&|c, k| c.low[k]),
                high: each(&|c, k| c.high[k]),
                x: each(&|c, k| c.bend.x[k]),
                root: each(&|c, k| c.bend.root[k]),
            },
        }
    }

    #[inline(always)]
    fn put(self, two: &mut [Clip; 2]) {
        let Held { low, high, x, root } = self.now;
        let [low, high, x, root] = [low, high, x, root].map(E::each);
        for (n, c) in two.iter_mut().enumerate() {
            let of = |all: &[f32; 8]| [all[2 * n], all[2 * n + 1]];
            (c.low, c.high) = (of(&low), of(&high));
            c.bend.put(of(&x), of(&root));
            settle(&mut c.low);
            settle(&mut c.high);
        }
    }
}

impl<E: Eight> Abreast<E> for Clips<E> {
    type Held = Held<E>;

    #[inline(always)]
    fn held(&mut self) -> &mut Held<E> {
        &mut self.now
    }

    #[inline(always)]
    fn step(&mut self, passed: &mut [Passed]) {
        let one = E::all(1.0);
        let keeps = one - self.over;
        let mut now = self.now;
        for row in passed {
            let x = E::of(row.first_chunk().unwrap_or(&[0.0; 8]));
            now.low = now.low + self.under * (x - now.low);
            let x = self.gain * (x - now.low) + self.lean;
            // As a [`Bend`] does it.
            let root = (one + x * x).sqrt();
            let y = (now.x + x) / (now.root + root) - self.rest;
            (now.x, now.root) = (x, root);
            now.high = keeps * now.high + self.over * y;
            if let Some(row) = row.last_chunk_mut() {
                now.high.put(row);
            }
        }
        self.now = now;
    }
}

impl<E: Eight> Either<E> for Held<E> {
    #[inline(always)]
    fn or(self, o: &Self, some: E) -> Self {
        let of = |a: E, b: E| a.or(b, E::all(0.0), some);
        Held {
            low: of(self.low, o.low),
            high: of(self.high, o.high),
            x: of(self.x, o.x),
            root: of(self.root, o.root),
        }
    }
}

/// How many of them go through the boost at once.
const CHUNK: usize = 64;

/// The ones that bend.
pub struct Dirt {
    rate: f32,
    set: Option<Pedals>,
    boost: Clip,
    loud: f32,
    round: Pair,
    two: [Clip; 2],
    tones: [Poles; 4],
    many: usize,
    level: f32,
}

impl Dirt {
    /// `rate` is the high one.
    pub fn new(rate: f32) -> Self {
        Dirt {
            rate,
            set: None,
            boost: Clip::default(),
            loud: 1.0,
            round: [0.0; 2],
            two: Default::default(),
            tones: Default::default(),
            many: 0,
            level: 1.0,
        }
    }

    pub fn clear(&mut self) {
        self.boost.clear();
        self.round = [0.0; 2];
        self.two.iter_mut().for_each(Clip::clear);
        self.tones.iter_mut().for_each(Poles::clear);
    }

    pub fn set(&mut self, p: &Pedals) {
        if self.set == Some(*p) {
            return;
        }
        let other = self.set.is_none_or(|was| was.dirt != p.dirt);
        self.set = Some(*p);
        let rate = self.rate;
        // Lows out of what it bends, the more the tighter.
        let under = 60.0 * 13f32.powf(p.tight);
        self.boost
            .set(4.0 + 18.0 * p.boost, 0.08, under, 5200.0, rate);
        self.loud = db2lin(14.0 * p.boost);
        let m = p.much;
        let tone = |hz: f32, octaves: f32| hz * 2f32.powf((p.tone - 0.5) * octaves);
        let [a, b] = &mut self.two;
        let mut n = 0;
        let mut add = |list: &mut [Poles; 4], shape, hz, q, db| {
            list[n].set(shape, hz, q, db, rate);
            n += 1;
        };
        let t = &mut self.tones;
        self.level = match p.dirt {
            1 => {
                a.set(14.0 + 34.0 * m, 0.1, 110.0, 12_000.0, rate);
                b.set(10.0, 0.0, 20.0, 9_000.0, rate);
                add(t, Shape::LowPass, tone(3800.0, 4.0), 0.6, 0.0);
                db2lin(-9.0)
            }
            2 | 3 => {
                a.set(16.0 + 30.0 * m, 0.5, 45.0, 7_000.0, rate);
                b.set(22.0 + 8.0 * m, -0.2, 45.0, 5_000.0, rate);
                // A lot of both ends and a hollow between them.
                add(t, Shape::Bell, tone(850.0, 1.0), 0.7, -8.0);
                add(t, Shape::LowShelf, 180.0, 0.7, 10.0 * (0.6 - p.tone));
                add(t, Shape::HighShelf, 1800.0, 0.6, 24.0 * (p.tone - 0.55));
                add(t, Shape::LowPass, tone(5200.0, 2.0), 0.7, 0.0);
                db2lin(-9.0)
            }
            4 => {
                a.set(18.0 + 24.0 * m, 0.9, 95.0, 10_000.0, rate);
                b.set(20.0 + 8.0 * m, 0.0, 70.0, 9_000.0, rate);
                add(t, Shape::Bell, 90.0, 1.1, 13.0);
                add(t, Shape::Bell, 960.0, 1.3, 6.0 + 14.0 * p.tone);
                add(t, Shape::Bell, 1300.0, 1.5, 3.0 + 8.0 * p.tone);
                add(t, Shape::LowPass, 6800.0, 0.8, 0.0);
                db2lin(-21.0)
            }
            _ => 1.0,
        };
        self.many = n;
        if other {
            self.clear();
        }
    }

    /// (By whichever way a [`Chain`](super::rig::Chain) goes.)
    #[inline(always)]
    pub(super) fn run<E: Eight>(&mut self, x: &mut [Pair]) {
        let Some(p) = self.set else { return };
        if p.boost > 0.0 {
            let round = share(4200.0, self.rate);
            for x in x.chunks_mut(CHUNK) {
                let mut beside = [[0.0f32; 2]; CHUNK];
                let mut low = self.boost.low;
                for (b, x) in beside.iter_mut().zip(x.iter()) {
                    for k in 0..2 {
                        low[k] += self.boost.under * (x[k] - low[k]);
                        b[k] = x[k] - low[k];
                    }
                }
                self.boost.run(x);
                for (b, x) in beside.iter().zip(x.iter_mut()) {
                    for k in 0..2 {
                        // What it bends, and what it was given without its lows.
                        self.round[k] += round * (0.5 * x[k] + b[k] - self.round[k]);
                        x[k] = self.loud * self.round[k];
                    }
                }
            }
            settle(&mut self.round);
        }
        if p.dirt == 0 {
            return;
        }
        if p.dirt == 3 {
            // Turned over instead of going down, it comes round twice as often.
            for x in x.iter_mut() {
                *x = x.map(|x| 1.6 * ((x * x + 1e-5).sqrt() - 0.003_162));
            }
        }
        let mut two = Clips::<E>::of(&self.two);
        two.run(2, x);
        two.put(&mut self.two);
        for x in x.iter_mut() {
            *x = x.map(|x| x * self.level);
        }
        filter(&mut self.tones[..self.many], x);
    }
}

#[cfg(test)]
mod tests {
    use super::super::touch::Hiss;
    use super::*;
    use crate::parts::wide::{on_path, Path};

    #[inline(always)]
    fn both<E: Eight>(two: &mut [Clip; 2], x: &mut [Pair]) {
        let mut clips = Clips::<E>::of(two);
        clips.run(2, x);
        clips.put(two);
    }

    /// However the time is cut up.
    #[test]
    fn two_clips_side_by_side_are_one_after_the_other_on_every_path() {
        let mut dice = Hiss(0x0D1E_5EED);
        for path in Path::all() {
            let mut is = [Clip::default(); 2];
            is[0].set(40.0, 0.5, 45.0, 7_000.0, 384_000.0);
            is[1].set(25.0, -0.2, 70.0, 5_000.0, 384_000.0);
            let mut was = is;
            for n in [512, 31, 1, 64, 100, 33] {
                let mut x: Vec<Pair> = (0..n)
                    .map(|_| [0.3 * dice.draw(), 0.3 * dice.draw()])
                    .collect();
                let mut y = x.clone();
                let (two, to) = (&mut is, &mut x[..]);
                on_path!(path, both(two: &mut [Clip; 2], to: &mut [Pair]));
                for clip in &mut was {
                    clip.run(&mut y);
                }
                let bits = |x: &[Pair]| {
                    let x = x.as_flattened().iter();
                    x.map(|x| x.to_bits()).collect::<Vec<_>>()
                };
                assert_eq!(bits(&x), bits(&y), "{path:?}, {n} at once");
            }
        }
    }
}
