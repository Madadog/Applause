//! **The throats of four people at once**: eight resonances, the nose and the
//! hollows beside it, and what hisses at the front of the mouth.
//!
//! A throat is a row of resonances one after another, which is how the formant
//! voice has them. Written out side by side instead (as a sum of fractions) it
//! is the same filter: each resonance then has a loudness, which is what all the
//! others let through of it. That loudness is worked out here from where they
//! all are, and three things come for nothing with it:
//!
//! * A **zero** costs no filter. The mouth shut behind a nose, the hollows
//!   beside the voice box (the piriform sinuses, J. Dang and K. Honda, "Acoustic
//!   characteristics of the piriform fossa in models and humans", JASA 101,
//!   1997) and those beside the nose only change the loudnesses.
//! * The resonances **above the eighth** cost none either: a throat has one
//!   every kilohertz without end, and all they do to the lower ones is make them
//!   louder (G. Fant, *Acoustic Theory of Speech Production*, 1960, the
//!   correction for higher poles).
//! * All of them run at once, four people to an instruction.
//!
//! While the folds are open the throat has a hole at its end, and the lowest
//! resonance dies faster: that happens here within every cycle, and is a good
//! part of what tells a throat from a filter (source and throat acting on each
//! other: G. Fant and Q. Lin, "Glottal source - vocal tract acoustic
//! interaction", STL-QPSR 1, 1987).

use std::f32::consts::PI;

use crate::parts::wide::{on_path, Eight, Path};

/// How many people a group is.
pub const LANES: usize = 4;
pub type Four = [f32; LANES];

/// The resonances of a throat, those of the nose, and the peaks of a hiss.
pub const TUBES: usize = 8;
pub const SIDES: usize = 2;
pub const PEAKS: usize = 3;
const VOICED: usize = TUBES + SIDES;

/// How often the numbers of the filters move.
pub const PIECE: usize = 16;

/// A pole and the zero beside it, in hertz: the same number twice is nothing at
/// all.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pair {
    pub pole: f32,
    pub zero: f32,
    pub wide: f32,
}

/// One person's throat at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// Hertz: where each resonance is, lowest first, and how wide.
    pub f: [f32; TUBES],
    pub b: [f32; TUBES],
    /// The nose, and the hollows beside it.
    pub sides: [Pair; SIDES],
    /// What the hollows beside the voice box take out, and how much: a fraction.
    pub hollow: (f32, f32),
    /// Hertz over which the voice itself is duller than usual: a shut mouth.
    pub dull: f32,
    /// How much brighter than usual it is: each octave over a kilohertz so many
    /// times as loud.
    pub bright: f32,
    /// What hisses: hertz, how wide, how loud; and what there is of everything.
    pub hiss: [(f32, f32, f32); PEAKS],
    pub flat: f32,
    /// How much faster the lowest dies while the folds are open.
    pub open: f32,
}

/// Eight numbers with a direction.
#[derive(Clone, Copy)]
struct Turn<E>(E, E);

impl<E: Eight> Turn<E> {
    #[inline(always)]
    fn times(self, o: Self) -> Self {
        Turn(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }

    #[inline(always)]
    fn over(self, o: Self) -> Self {
        let p = E::all(1.0) / (o.0 * o.0 + o.1 * o.1).most(E::all(1e-24));
        Turn(
            (self.0 * o.0 + self.1 * o.1) * p,
            (self.1 * o.0 - self.0 * o.1) * p,
        )
    }

    /// The same, but where `away` is nothing it is still this.
    #[inline(always)]
    fn times_but(self, o: Self, away: E) -> Self {
        let (all, half) = (self.times(o), E::all(0.5));
        Turn(self.0.or(all.0, away, half), self.1.or(all.1, away, half))
    }
}

/// One resonance as a filter, `a / (1 - b z^-1 - c z^-2)`, 1 at nothing hertz;
/// and where it rings.
#[derive(Clone, Copy, Default)]
struct Ring {
    a: f32,
    b: f32,
    c: f32,
    /// `z^-1` there.
    at: (f32, f32),
}

impl Ring {
    #[inline]
    fn new(f: f32, b: f32, rate: f32) -> Ring {
        let r = (-PI * b / rate).exp();
        let (sin, cos) = (2.0 * PI * (f / rate).min(0.49)).sin_cos();
        let (b, c) = (2.0 * r * cos, -r * r);
        Ring {
            a: 1.0 - b - c,
            b,
            c,
            at: (cos / r, -sin / r),
        }
    }

    /// What it divides by at each `u`, beside what it does at nothing hertz.
    #[inline(always)]
    fn under<E: Eight>(&self, u: Turn<E>, uu: Turn<E>) -> Turn<E> {
        let g = E::all(1.0 / self.a);
        let (b, c) = (E::all(self.b), E::all(self.c));
        Turn(
            (E::all(1.0) - b * u.0 - c * uu.0) * g,
            E::all(-1.0) * (b * u.1 + c * uu.1) * g,
        )
    }
}

/// All there is in one throat: the first `many` resonances of it, and those of
/// its sides that are `open`, with what they take out.
struct All {
    many: usize,
    rings: [Ring; VOICED],
    zeros: [Ring; SIDES],
    open: [bool; SIDES],
}

/// What is left of eight resonances from `from` on, or as many as there are, when
/// all the others are taken off them: of this sample and of the last. All eight
/// at once, for each has to be held against every other.
#[inline(always)]
fn alone<E: Eight>(all: &All, from: usize, out: &mut [[f32; 8]; 2]) {
    let ring = |k: usize| all.rings.get(from + k).copied().unwrap_or_default();
    let each = E::of(&[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]) + E::all(from as f32);
    // How far each is from being `j` itself.
    let away = |j: usize| (each - E::all(j as f32)).abs();
    let u = Turn(
        E::of(&std::array::from_fn(|k| ring(k).at.0)),
        E::of(&std::array::from_fn(|k| ring(k).at.1)),
    );
    let uu = u.times(u);
    let one = Turn(E::all(1.0), E::all(0.0));
    let (mut under, mut top) = (one, one);
    for (j, ring) in all.rings[..all.many].iter().enumerate() {
        under = under.times_but(ring.under(u, uu), away(j));
    }
    for n in (0..SIDES).filter(|n| all.open[*n]) {
        top = top.times(all.zeros[n].under(u, uu));
        let j = TUBES + n;
        under = under.times_but(all.rings[j].under(u, uu), away(j));
    }
    let c = top.over(under);
    let last = c.1 / u.1.least(E::all(-1e-6));
    (c.0 - last * u.0).put(&mut out[0]);
    last.put(&mut out[1]);
}

/// What each resonance is when they are side by side, the nose's after the
/// throat's: what it takes of this sample and of the last, and what goes on
/// ringing.
pub fn aside(path: Path, s: &Shape, rate: f32) -> [[f32; 4]; VOICED] {
    let mut out = [[0.0; 4]; VOICED];
    // What the next ones up do, that are not there: a resonance every so often,
    // without end.
    let apart = (s.f[TUBES - 1] - s.f[2]) / (TUBES - 3) as f32;
    let first = s.f[TUBES - 1] + 0.5 * apart;
    let over = |f: f32| {
        // The sum of (f / Fk)² from there on, and of the fourth powers.
        let x = f / apart;
        let k = first / apart;
        let x = x * x / (k * k);
        (k * x * (1.0 + x * (1.0 / 6.0 + x / 15.0))).min(12.0).exp()
    };
    let other = |f: f32| {
        let (hz, share) = s.hollow;
        let x = (f - hz) / (0.16 * hz);
        let hollow = 1.0 - share / (1.0 + x * x);
        let dull = 1.0 / (1.0 + (f / s.dull) * (f / s.dull));
        let bright = (s.bright * (1.0 + f / 1000.0).log2()).exp();
        over(f) * hollow * dull * bright
    };
    let mut rings = [Ring::default(); VOICED];
    let mut many = TUBES;
    for k in 0..TUBES {
        rings[k] = Ring::new(s.f[k], s.b[k], rate);
        if s.f[k] >= 0.47 * rate {
            many = k;
            break;
        }
    }
    let mut zeros = [Ring::default(); SIDES];
    for (k, p) in s.sides.iter().enumerate() {
        rings[TUBES + k] = Ring::new(p.pole, p.wide, rate);
        zeros[k] = Ring::new(p.zero, p.wide, rate);
    }
    // One that is shut is where what it takes out is.
    let open = s.sides.map(|p| p.pole != p.zero);
    let all = All {
        many,
        rings,
        zeros,
        open,
    };
    let sides = (TUBES..VOICED).filter(|k| open[*k - TUBES]);
    let mut left = [[[0.0; 8]; 2]; 2];
    for (from, left) in [0, TUBES].into_iter().zip(&mut left) {
        if from == 0 || open.contains(&true) {
            let all = &all;
            on_path!(
                path,
                alone(all: &All, from: usize, left: &mut [[f32; 8]; 2])
            );
        }
    }
    for k in (0..many).chain(sides) {
        let hz = match k.checked_sub(TUBES) {
            None => s.f[k],
            Some(n) => s.sides[n].pole,
        };
        let own = rings[k];
        let by = other(hz) * own.a;
        let [now, last] = left[k / 8].map(|x| x[k % 8]);
        out[k] = [now * by, last * by, own.b, own.c];
    }
    out
}

/// The numbers of a filter: what it takes of this sample, of the last, and of
/// what it last gave and what it gave before that.
const OF: usize = 4;

impl Shape {
    /// Whether nobody could hear the difference.
    fn is_near(&self, o: &Shape) -> bool {
        let by = |a: f32, b: f32, share: f32| (a - b).abs() <= share * a.abs();
        let pair = |a: &Pair, b: &Pair| {
            let wide = by(a.wide, b.wide, 0.01);
            // Exactly, because that is how one that is shut is told.
            a.pole == b.pole && a.zero == b.zero && wide
        };
        self.f.iter().zip(&o.f).all(|(a, b)| by(*a, *b, 5e-4))
            && self.b.iter().zip(&o.b).all(|(a, b)| by(*a, *b, 0.01))
            && self.sides.iter().zip(&o.sides).all(|(a, b)| pair(a, b))
            && by(self.hollow.0, o.hollow.0, 1e-3)
            && by(self.hollow.1, o.hollow.1, 1e-3)
            && by(self.dull, o.dull, 2e-3)
            && (self.bright - o.bright).abs() < 1e-3
            && self.hiss == o.hiss
    }
}

/// Some resonances in four throats, one throat beside the other and then the
/// next resonance: in rows of eight, because that is what a processor can do at
/// a time.
struct Row<const M: usize> {
    /// Now, where they are going, and how far in a piece.
    now: [[[f32; 8]; M]; OF],
    to: [[[f32; 8]; M]; OF],
    by: [[[f32; 8]; M]; OF],
    /// What each gave last, and before that.
    y1: [[f32; 8]; M],
    y2: [[f32; 8]; M],
    /// What went in last.
    was: Four,
}

impl<const M: usize> Row<M> {
    const NEW: Self = Row {
        now: [[[0.0; 8]; M]; OF],
        to: [[[0.0; 8]; M]; OF],
        by: [[[0.0; 8]; M]; OF],
        y1: [[0.0; 8]; M],
        y2: [[0.0; 8]; M],
        was: [0.0; LANES],
    };

    fn clear(&mut self) {
        (self.y1, self.y2, self.was) = ([[0.0; 8]; M], [[0.0; 8]; M], [0.0; LANES]);
    }

    fn put(&mut self, k: usize, lane: usize, of: [f32; OF]) {
        for (to, of) in self.to.iter_mut().zip(of) {
            to.as_flattened_mut()[k * LANES + lane] = of;
        }
    }

    /// One throat is to be where it was put in as many pieces as 1 / `by`, or at
    /// once.
    fn aim(&mut self, lane: usize, by: f32, at_once: bool) {
        for ((to, by_), now) in self.to.iter().zip(&mut self.by).zip(&mut self.now) {
            let (to, now) = (to.as_flattened(), now.as_flattened_mut());
            let by_ = by_.as_flattened_mut();
            for at in (lane..to.len()).step_by(LANES) {
                if at_once {
                    now[at] = to[at];
                }
                by_[at] = (to[at] - now[at]) * by;
            }
        }
    }

    fn go(&mut self) {
        let by = self.by.as_flattened().as_flattened();
        let now = self.now.as_flattened_mut().as_flattened_mut();
        for (now, by) in now.iter_mut().zip(by) {
            *now += by;
        }
    }

    fn arrive(&mut self) {
        self.now = self.to;
        self.by = [[[0.0; 8]; M]; OF];
        // To nothing, while these are still numbers the processor is quick with.
        let (y1, y2) = (self.y1.as_flattened_mut(), self.y2.as_flattened_mut());
        for l in 0..LANES {
            let left: f32 = y1.iter().skip(l).step_by(LANES).map(|y| y.abs()).sum();
            if left < 1e-12 {
                for k in (l..y1.len()).step_by(LANES) {
                    (y1[k], y2[k]) = (0.0, 0.0);
                }
            }
        }
    }

    /// Whether something comes out of them whatever goes in, or would if
    /// something did.
    fn rings(&self) -> bool {
        let is = |y: &[[f32; 8]; M]| y.as_flattened().iter().any(|y| *y != 0.0);
        is(&self.y1) || is(&self.y2)
    }

    fn lets_through(&self) -> bool {
        let is = |row: &[[f32; 8]; M]| row.as_flattened().iter().any(|a| *a != 0.0);
        is(&self.now[0]) || is(&self.now[1]) || is(&self.to[0]) || is(&self.to[1])
    }

    /// All of it together is added to `out`. The lowest loses so much of what it
    /// has as `open` says of the gate, if it is told.
    #[inline(always)]
    fn run<E: Eight>(&mut self, x: &[Four], open: Option<(&Four, &[Four])>, out: &mut [Four]) {
        let of = |row: &[[f32; 8]; M]| -> [E; M] { std::array::from_fn(|m| E::of(&row[m])) };
        let wide = |[a, b, c, d]: Four| E::of(&[a, b, c, d, a, b, c, d]);
        let [a, d, b, c] = self.now.each_ref().map(of);
        let (mut one, mut two) = (of(&self.y1), of(&self.y2));
        let mut was = wide(self.was);
        for (n, (new, out)) in x.iter().zip(out).enumerate() {
            let x = wide(*new);
            for m in 0..M {
                let y = a[m] * x + d[m] * was + b[m] * one[m] + c[m] * two[m];
                (one[m], two[m]) = (y, one[m]);
                for y in y.each().as_chunks::<LANES>().0 {
                    for (out, y) in out.iter_mut().zip(y) {
                        *out += y;
                    }
                }
            }
            was = x;
            if let Some((open, gate)) = open {
                let mut left = [1.0; 8];
                for (l, left) in left[..LANES].iter_mut().enumerate() {
                    *left = 1.0 - open[l] * gate[n][l];
                }
                let left = E::of(&left);
                (one[0], two[0]) = (one[0] * left, two[0] * left);
            }
        }
        for m in 0..M {
            one[m].put(&mut self.y1[m]);
            two[m].put(&mut self.y2[m]);
        }
        if let Some(x) = x.last() {
            self.was = *x;
        }
    }
}

/// How many rows of eight so many of each throat are.
const fn rows(many: usize) -> usize {
    (many * LANES).div_ceil(8)
}

pub struct Tract {
    path: Path,
    tubes: Row<{ rows(TUBES) }>,
    sides: Row<{ rows(SIDES) }>,
    peaks: Row<{ rows(PEAKS) }>,
    flat: Four,
    open: Four,
    /// What each was told last: nothing out of silence.
    last: [Option<Shape>; LANES],
}

impl Default for Tract {
    fn default() -> Self {
        Self {
            path: Path::best(),
            tubes: Row::NEW,
            sides: Row::NEW,
            peaks: Row::NEW,
            flat: [0.0; LANES],
            open: [0.0; LANES],
            last: [None; LANES],
        }
    }
}

impl Tract {
    pub fn clear(&mut self) {
        self.tubes.clear();
        self.sides.clear();
        self.peaks.clear();
        self.last = [None; LANES];
    }

    /// Where one person's throat is to be when the next `pieces` are over.
    pub fn aim(&mut self, lane: usize, s: &Shape, rate: f32, pieces: usize) {
        self.flat[lane] = s.flat;
        self.open[lane] = s.open;
        // On a note that is held there is nothing to work out again.
        if self.last[lane].as_ref().is_some_and(|last| last.is_near(s)) {
            return;
        }
        let fresh = self.last[lane].replace(*s).is_none();
        for (k, of) in aside(self.path, s, rate).into_iter().enumerate() {
            match k.checked_sub(TUBES) {
                None => self.tubes.put(k, lane, of),
                Some(k) => self.sides.put(k, lane, of),
            }
        }
        for (k, (hz, wide, gain)) in s.hiss.iter().enumerate() {
            // The same loudness at its peak however wide, and nothing at the
            // bottom.
            let r = Ring::new(*hz, *wide, rate);
            let rises = 2.0 * (PI * (hz / rate).min(0.49)).sin();
            let a = 0.5 * (1.0 + r.c) * gain / rises.max(0.05);
            self.peaks.put(k, lane, [a, -a, r.b, r.c]);
        }
        let by = 1.0 / pieces as f32;
        self.tubes.aim(lane, by, fresh);
        self.sides.aim(lane, by, fresh);
        self.peaks.aim(lane, by, fresh);
    }

    /// As many pieces as there are in this: what goes in at the folds, what
    /// hisses, how far open the folds are, and what comes out, the voice and the
    /// hiss apart.
    pub fn run(
        &mut self,
        voice: &[Four],
        hiss: &[Four],
        gate: &[Four],
        out: &mut [Four],
        front: &mut [Four],
    ) {
        #[inline(always)]
        fn work<E: Eight>(
            tract: &mut Tract,
            [voice, hiss, gate]: [&[Four]; 3],
            [out, front]: [&mut [Four]; 2],
        ) {
            let ins = voice.chunks(PIECE).zip(hiss.chunks(PIECE));
            let outs = out.chunks_mut(PIECE).zip(front.chunks_mut(PIECE));
            for (((voice, hiss), gate), (out, front)) in ins.zip(gate.chunks(PIECE)).zip(outs) {
                tract.piece::<E>(voice, hiss, gate, out, front);
            }
        }
        let (path, tract) = (self.path, self);
        let (ins, outs) = ([voice, hiss, gate], [out, front]);
        on_path!(
            path,
            work(tract: &mut Tract, ins: [&[Four]; 3], outs: [&mut [Four]; 2])
        );
    }

    #[inline(always)]
    fn piece<E: Eight>(
        &mut self,
        voice: &[Four],
        hiss: &[Four],
        gate: &[Four],
        out: &mut [Four],
        front: &mut [Four],
    ) {
        out.fill([0.0; LANES]);
        front.fill([0.0; LANES]);
        self.tubes.go();
        self.tubes.run::<E>(voice, Some((&self.open, gate)), out);
        // Most of the time nobody speaks through the nose, and nothing hisses.
        self.sides.go();
        if self.sides.lets_through() || self.sides.rings() {
            self.sides.run::<E>(voice, None, out);
        } else {
            self.sides.was = voice.last().copied().unwrap_or_default();
        }
        self.peaks.go();
        if hiss.iter().flatten().any(|h| *h != 0.0) || self.peaks.rings() {
            self.peaks.run::<E>(hiss, None, front);
            for (front, h) in front.iter_mut().zip(hiss) {
                for l in 0..LANES {
                    front[l] += h[l] * self.flat[l];
                }
            }
        }
    }

    /// After so many pieces it is where it was told to be.
    pub fn arrive(&mut self) {
        self.tubes.arrive();
        self.sides.arrive();
        self.peaks.arrive();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(f: [f32; 3]) -> Shape {
        let up = [3500.0, 4500.0, 5500.0, 6500.0, 7500.0];
        Shape {
            f: std::array::from_fn(|k| if k < 3 { f[k] } else { up[k - 3] }),
            b: [60.0, 70.0, 110.0, 180.0, 250.0, 300.0, 350.0, 400.0],
            sides: [
                Pair {
                    pole: 280.0,
                    zero: 280.0,
                    wide: 100.0,
                },
                Pair {
                    pole: 1000.0,
                    zero: 1000.0,
                    wide: 100.0,
                },
            ],
            hollow: (4500.0, 0.0),
            dull: 1e6,
            bright: 0.0,
            hiss: [(3000.0, 500.0, 0.0); PEAKS],
            flat: 0.0,
            open: 0.0,
        }
    }

    /// How it answers a click, in decibels at each of these.
    fn answers(s: &Shape, at: &[f32]) -> Vec<f32> {
        let rate = 48_000.0;
        let mut t = Tract::default();
        t.aim(0, s, rate, 1);
        let mut y = Vec::new();
        let (zero, mut x) = ([[0.0; 4]; PIECE], [[0.0; 4]; PIECE]);
        x[0][0] = 1.0;
        for k in 0..512 {
            let (mut out, mut front) = ([[0.0; 4]; PIECE], [[0.0; 4]; PIECE]);
            let x = if k == 0 { &x } else { &zero };
            t.run(x, &zero, &zero, &mut out, &mut front);
            t.arrive();
            y.extend(out.iter().map(|o| o[0]));
        }
        at.iter()
            .map(|hz| {
                let (mut a, mut b) = (0.0f64, 0.0f64);
                for (n, y) in y.iter().enumerate() {
                    let (s, c) =
                        (std::f64::consts::TAU * f64::from(*hz) * n as f64 / 48e3).sin_cos();
                    a += f64::from(*y) * s;
                    b += f64::from(*y) * c;
                }
                20.0 * (a.hypot(b) as f32).log10()
            })
            .collect()
    }

    /// What one lets through, in decibels.
    fn pole(f: f32, b: f32, at: f32) -> f32 {
        let part = (1.0 - (at / f) * (at / f)).hypot(at * b / (f * f));
        -20.0 * part.log10()
    }

    /// The same resonances one after another, and all the ones above them.
    fn row(s: &Shape, hz: f32) -> f32 {
        let apart = (s.f[7] - s.f[2]) / 5.0;
        let mut y: f32 = (s.f.iter().zip(&s.b)).map(|(f, b)| pole(*f, *b, hz)).sum();
        for k in 1..400 {
            let f = s.f[7] + apart * k as f32;
            y += pole(f, 0.06 * f, hz);
        }
        for p in &s.sides {
            let part = |f: f32| (1.0 - (hz / f) * (hz / f)).hypot(hz * p.wide / (f * f));
            y += 20.0 * (part(p.zero) / part(p.pole)).log10();
        }
        y
    }

    #[test]
    fn side_by_side_they_are_the_same_throat_as_in_a_row() {
        let at: Vec<f32> = (1..50).map(|k| 100.0 * k as f32).collect();
        for f in [
            [270.0, 2290.0, 3010.0],
            [730.0, 1090.0, 2440.0],
            [500.0, 1500.0, 2500.0],
            [300.0, 870.0, 2240.0],
        ] {
            for nose in [280.0f32, 520.0] {
                let mut s = shape(f);
                s.sides[0].zero = nose;
                for (hz, y) in at.iter().zip(answers(&s, &at)) {
                    let want = row(&s, *hz);
                    // The ones above the eighth are only guessed at from afar.
                    let near = match *hz < 3500.0 {
                        // In the dips a little is a lot of decibels.
                        true if want < -20.0 => 4.0,
                        true => 2.5,
                        false => 3.6,
                    };
                    assert!(
                        (y - want).abs() < near,
                        "{f:?} {nose} at {hz}: {y} and {want}"
                    );
                }
            }
        }
    }

    /// What comes out, and what each resonance is left with.
    #[test]
    fn four_throats_are_the_same_on_every_path() {
        let mut dice = 1u32;
        let mut draw = || {
            dice = dice.wrapping_mul(0x5bd1_e995).wrapping_add(0x9e37_79b9);
            (dice ^ (dice >> 15)) as f32 / u32::MAX as f32
        };
        let mut four = || -> Vec<Four> {
            let all = (0..2 * PIECE).map(|_| std::array::from_fn(|_| draw() - 0.5));
            all.collect()
        };
        let (voice, hiss, gate) = (four(), four(), four());
        let answers: Vec<Vec<u32>> = Path::all()
            .into_iter()
            .map(|path| {
                let mut t = Tract {
                    path,
                    ..Tract::default()
                };
                let mut heard = Vec::new();
                for k in 0..4 {
                    for lane in 0..LANES {
                        let mut s = shape([300.0 + 90.0 * (lane + k) as f32, 1100.0, 2400.0]);
                        (s.open, s.flat) = (0.1 * lane as f32, 0.2);
                        s.hiss[0].2 = 0.3 * k as f32;
                        // Some speak through the nose.
                        s.sides[0].zero += 90.0 * (lane % 2) as f32;
                        t.aim(lane, &s, 48_000.0, 2);
                    }
                    let mut out = vec![[0.0; LANES]; voice.len()];
                    let mut front = out.clone();
                    t.run(&voice, &hiss, &gate, &mut out, &mut front);
                    t.arrive();
                    for x in out.iter().chain(&front).flatten() {
                        heard.push(x.to_bits());
                    }
                }
                heard
            })
            .collect();
        assert!(answers[0].iter().any(|x| *x != 0));
        assert!(answers.iter().all(|a| *a == answers[0]));
    }
}
