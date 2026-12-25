//! **The vocoder, with somebody speaking into it.** The machine of 1970 beside
//! this one is given what a mouth would let through; this one listens. What
//! somebody says goes through up to forty filters, how loud it is in each is
//! followed, and a synthesiser goes through the same filters, each as loud as
//! what was heard.
//!
//! * The carrier is made as loud in every band as in the others beforehand, so
//!   what comes out has the loudnesses of the voice and not its own: a saw has
//!   hardly anything left where an "s" or the third resonance is.
//! * The hiss of an "s" goes round it all, as every studio does it.
//! * The bands that speak may be somewhere else than the ones that listen,
//!   which moves the throat and not the note.
//! * Or there are no bands, and the synthesiser goes into the mouth itself
//!   through a hose: [`Vocoder::hose`].

use std::f32::consts::{PI, SQRT_2, TAU};

use super::super::bands::Saws;
use super::super::source::{answer, Noise};
use super::tract::Four;
use super::way::{Vocoder, Wave};
use super::LONGEST;

/// The most bands.
const MOST: usize = 40;
/// From the lowest to the highest, in hertz.
const LOW: f32 = 90.0;
const HIGH: f32 = 11_000.0;
/// Seconds of a voice before it can be frozen.
const THAWED: f32 = 0.14;

type Row = [f32; MOST];

/// Two resonators one after the other for every band.
struct Filters {
    b: [Row; 2],
    c: [Row; 2],
    a: Row,
    x: [f32; 2],
    y: [[Row; 2]; 2],
}

impl Filters {
    const NEW: Filters = Filters {
        b: [[0.0; MOST]; 2],
        c: [[0.0; MOST]; 2],
        a: [0.0; MOST],
        x: [0.0; 2],
        y: [[[0.0; MOST]; 2]; 2],
    };

    fn begin(&mut self) {
        self.x = [0.0; 2];
        self.y = [[[0.0; MOST]; 2]; 2];
    }

    /// Band `k` from `lo` to `hi` hertz.
    fn tune(&mut self, k: usize, lo: f32, hi: f32, rate: f32) {
        let top = 0.45 * rate;
        let (mid, wide) = ((lo * hi).sqrt(), hi - lo);
        let w = TAU / rate;
        let mut gain = 1.0;
        for s in 0..2 {
            let side = if s == 0 { -0.354 } else { 0.354 };
            let f = (mid + side * wide).clamp(20.0, top);
            let r = (-PI * 0.707 * wide / rate).exp();
            (self.b[s][k], self.c[s][k]) = (2.0 * r * (w * f).cos(), -r * r);
            gain *= answer((1.0, self.b[s][k], self.c[s][k]), w * mid.min(top));
        }
        gain *= 2.0 * (w * mid.min(top)).sin().abs();
        // What would be over the top is not there.
        let gone = ((0.5 * rate - mid) / (0.04 * rate)).clamp(0.0, 1.0);
        self.a[k] = gone / gain.max(1e-9);
    }

    /// The first `N` of them for one sample.
    #[inline(always)]
    fn run<const N: usize>(&mut self, x: f32) -> &Row {
        let d = x - self.x[1];
        self.x = [x, self.x[0]];
        let [[y1, y2], [z1, z2]] = &mut self.y;
        for k in 0..N {
            let y = d * self.a[k] + self.b[0][k] * y1[k] + self.c[0][k] * y2[k];
            y2[k] = y1[k];
            y1[k] = y;
            let z = y + self.b[1][k] * z1[k] + self.c[1][k] * z2[k];
            z2[k] = z1[k];
            z1[k] = z;
        }
        z1
    }

    fn settle(&mut self) {
        let left: f32 = self.y[1][0].iter().map(|y| y.abs()).sum();
        if left < 1e-12 {
            self.y = [[[0.0; MOST]; 2]; 2];
        }
    }
}

pub struct Bands {
    hears: Filters,
    speaks: Filters,
    /// How loud each is, followed twice.
    have: [Row; 2],
    /// What makes each band of the carrier as loud as the others.
    level: Row,
    /// What they were tuned for.
    key: Option<(usize, f32, f32, f32)>,
    edges: [f32; MOST + 1],
    saws: Saws,
    under: Saws,
    noise: Noise,
    hz: [f32; 2],
    /// What is said, and what hisses of it.
    said: Box<[[f32; 2]; LONGEST]>,
    wave: Box<[f32; LONGEST]>,
    /// Seconds it has been speaking.
    heard: f32,
    loud: [f32; 2],
    /// How loud what is said is and what comes of it, squared, and what makes
    /// up for the difference.
    even: [f32; 2],
    makes: f32,
}

impl Bands {
    pub fn new(seed: u32) -> Bands {
        Bands {
            hears: Filters::NEW,
            speaks: Filters::NEW,
            have: [[0.0; MOST]; 2],
            level: [0.0; MOST],
            key: None,
            edges: [0.0; MOST + 1],
            saws: Saws::new(),
            under: Saws::new(),
            noise: Noise::new(seed ^ 0x1234_5671),
            hz: [110.0; 2],
            said: Box::new([[0.0; 2]; LONGEST]),
            wave: Box::new([0.0; LONGEST]),
            heard: 0.0,
            loud: [0.0; 2],
            even: [0.0; 2],
            makes: 1.0,
        }
    }

    pub fn begin(&mut self) {
        self.hears.begin();
        self.speaks.begin();
        self.have = [[0.0; MOST]; 2];
        self.heard = 0.0;
        self.loud = [0.0; 2];
        self.even = [0.0; 2];
        self.makes = 1.0;
        self.hz[0] = 0.0;
    }

    /// Where the carrier is to be at the end of the next moment, and how loud the
    /// note is.
    pub fn plays(&mut self, hz: f32, loud: f32) {
        self.hz = [if self.hz[0] > 0.0 { self.hz[1] } else { hz }, hz];
        self.loud = [self.loud[1], loud];
    }

    /// The carrier.
    pub fn wave(&mut self, v: &Vocoder, rate: f32, n: usize) -> &[f32] {
        let out = &mut self.wave[..n];
        match v.wave {
            Wave::Saw => self.saws.run(self.hz, rate, 1, 0.0, false, out),
            Wave::Pulse => self.saws.run(self.hz, rate, 1, 0.0, true, out),
            Wave::Saws => self.saws.run(self.hz, rate, 7, v.apart, false, out),
            Wave::Noise => out.iter_mut().for_each(|y| *y = self.noise.white()),
            Wave::Deep => {
                self.saws.run(self.hz, rate, 2, 0.5 * v.apart, false, out);
                let mut low = [0.0; LONGEST];
                let half = self.hz.map(|hz| 0.5 * hz);
                self.under.run(half, rate, 1, 0.0, true, &mut low[..n]);
                for (y, low) in out.iter_mut().zip(low) {
                    *y += 0.8 * low;
                }
            }
        }
        out
    }

    /// What somebody says: the voice and the hiss of the first of four.
    pub fn hear(&mut self, voice: &[Four], hiss: &[Four], n: usize) {
        for ((to, v), h) in self.said[..n].iter_mut().zip(voice).zip(hiss) {
            *to = [0.42 * v[0], 0.5 * h[0]];
        }
    }

    fn tune(&mut self, v: &Vocoder, rate: f32) {
        let key = (v.bands, rate, v.shift, v.wide);
        if self.key != Some(key) {
            self.key = Some(key);
            let n = v.bands.min(MOST);
            // As the ear has them: even at the bottom, by their ratio higher up.
            let place = |hz: f32| (hz / 500.0).asinh();
            let (lo, hi) = (place(LOW), place(HIGH.min(0.46 * rate)));
            for (k, e) in self.edges.iter_mut().enumerate() {
                *e = 500.0 * (lo + (hi - lo) * (k as f32 / n as f32)).sinh();
            }
            let shift = 2f32.powf(v.shift / 12.0);
            for k in 0..MOST {
                if k >= n {
                    (self.hears.a[k], self.speaks.a[k]) = (0.0, 0.0);
                    (self.have[0][k], self.have[1][k]) = (0.0, 0.0);
                    continue;
                }
                let (lo, hi) = (self.edges[k], self.edges[k + 1]);
                self.hears.tune(k, lo, hi, rate);
                let (mid, half) = ((lo * hi).sqrt(), 0.5 * (hi - lo) * v.wide);
                let (a, b) = ((mid - half).max(0.4 * mid), mid + half);
                self.speaks.tune(k, a * shift, b * shift, rate);
            }
        }
        // How loud the carrier is where each of them is.
        let shift = 2f32.powf(v.shift / 12.0);
        let hz = self.hz[1].max(20.0);
        for k in 0..v.bands.min(MOST) {
            let (lo, hi) = (self.edges[k] * shift, self.edges[k + 1] * shift);
            let wide = (hi - lo) * v.wide;
            let mid = (lo * hi).sqrt();
            let power = match v.wave {
                Wave::Noise => wide / (1.5 * rate),
                // The harmonics there are, each so much lower than the first. In
                // a band with room for less than one it depends on the note.
                _ => (wide / hz).max(0.35) * (hz / (PI * mid.max(0.8 * hz))).powi(2) * 0.5,
            };
            self.level[k] = (1.2 / power.sqrt()).min(60.0);
        }
    }

    /// One sample through the first `N` bands: what is said sets them, and the
    /// wave goes through, to either side.
    #[inline(always)]
    fn heard<const N: usize>(
        &mut self,
        said: f32,
        wave: f32,
        near: f32,
        sides: &[Row; 2],
    ) -> [f32; 2] {
        let heard = self.hears.run::<N>(said);
        let [one, two] = &mut self.have;
        for k in 0..N {
            one[k] += (heard[k].abs() - one[k]) * near;
            two[k] += (one[k] - two[k]) * near;
        }
        let y = self.speaks.run::<N>(wave);
        let mut out = [0.0; 2];
        for (out, side) in out.iter_mut().zip(sides) {
            // In eights, which is how the processor adds them.
            let mut x = [0.0f32; MOST];
            for k in 0..N {
                x[k] = y[k] * two[k] * side[k];
            }
            let mut sum = [0.0f32; 8];
            for x in x[..N].as_chunks::<8>().0 {
                for l in 0..8 {
                    sum[l] += x[l];
                }
            }
            *out = sum.iter().sum();
        }
        out
    }

    /// Everything that was heard, said by the carrier.
    pub fn run(&mut self, v: &Vocoder, width: f32, rate: f32, out: &mut [[f32; 2]]) {
        let n = out.len();
        if v.hose {
            return;
        }
        self.tune(v, rate);
        self.wave(v, rate, n);
        let many = v.bands.min(MOST);
        let thawed = self.heard < THAWED || !v.frozen;
        let near = match thawed {
            true => 1.0 - (-1.6 / (v.follow.max(5e-4) * rate)).exp(),
            false => 0.0,
        };
        let mut sides = [[0.0f32; MOST]; 2];
        for k in 0..many {
            // Each on the other side of the one before, the bass in the middle.
            let side = if k < 2 { 0.0 } else { width * 0.8 };
            let side = if k % 2 == 0 { side } else { -side };
            let turn = (side + 1.0) * std::f32::consts::FRAC_PI_4;
            let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
            let loud = self.level[k] * SQRT_2 * sign;
            (sides[0][k], sides[1][k]) = (turn.cos() * loud, turn.sin() * loud);
        }
        // A frozen one is as loud as the note, whatever is said.
        let by = (self.loud[1] - self.loud[0]) / n as f32;
        let mut loud = self.loud[0];
        let mut most = 0.0f32;
        // A high note has nothing in most of the bands, and the bands that are
        // wanted may be among those: then the rest is louder.
        let had = self.makes;
        let [said, came] = self.even;
        if thawed && said > 1e-7 {
            let wants = (0.25 * said / came.max(1e-9)).sqrt().clamp(1.0, 8.0);
            self.makes += (wants - self.makes) * (1.0 - (-(n as f32) / (0.06 * rate)).exp());
        }
        let makes = (self.makes - had) / n as f32;
        let mut power = [0.0f32; 2];
        let mut made = had;
        let heard_by = match many {
            ..=16 => Self::heard::<16>,
            17..=24 => Self::heard::<24>,
            _ => Self::heard::<MOST>,
        };
        for (k, out) in out.iter_mut().enumerate() {
            let ([voice, hiss], wave) = (self.said[k], self.wave[k]);
            let sum = heard_by(self, voice + 0.35 * hiss, wave, near, &sides);
            loud += by;
            let gain = if thawed { 1.0 } else { loud };
            let round = hiss * v.hiss * 0.7;
            let [a, b] = sum.map(|s| 0.66 * s * gain);
            power[0] += voice * voice;
            power[1] += a * a + b * b;
            made += makes;
            let [a, b] = [a * made + round, b * made + round];
            out[0] += a;
            out[1] += b;
            most = most.max(voice.abs());
        }
        let near = 1.0 - (-(n as f32) / (0.08 * rate)).exp();
        for (even, power) in self.even.iter_mut().zip(power) {
            *even += (power / n as f32 - *even) * near;
        }
        if most > 1e-3 || self.heard > 0.0 {
            self.heard += n as f32 / rate;
        }
        self.hears.settle();
        self.speaks.settle();
        for h in self.have.iter_mut().flatten() {
            if *h < 1e-12 {
                *h = 0.0;
            }
        }
    }

    /// What each band lets through, to be drawn.
    pub fn show(&self, to: &mut [f32]) {
        for (to, have) in to.iter_mut().zip(&self.have[1]) {
            *to = *have;
        }
    }
}
