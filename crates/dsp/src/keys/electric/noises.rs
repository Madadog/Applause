//! **What is heard of the wood and the felt**: a key that comes down on its
//! bed, and a damper that comes down on a tine.
//!
//! A burst of noise for each, dull and short, and the case it happens in, which
//! has a few low tones of its own that die at once. They are quiet, and a piano
//! without them sounds as if nobody were playing it.

use super::bank::Eight;

#[derive(Clone, Copy, Debug, Default)]
struct Burst {
    loud: f32,
    keep: f32,
    low: f32,
    by: f32,
    high: f32,
    hum: f32,
}

const SEED: u32 = 0x6d2b_79f5;

/// The most at once; one more is put in place of the one nearest its end.
const BURSTS: usize = 12;

#[derive(Clone, Debug)]
pub struct Noises {
    rate: f32,
    bursts: [Burst; BURSTS],
    case: Eight,
    seed: u32,
    /// Samples until it has all died away.
    left: u32,
}

/// The case: hertz, and seconds to be down by 60 dB.
const CASE: [(f64, f64, f32); 5] = [
    (88.0, 0.16, 1.0),
    (142.0, 0.13, 0.8),
    (231.0, 0.10, 0.5),
    (377.0, 0.07, 0.35),
    (590.0, 0.05, 0.25),
];

impl Noises {
    pub fn new(rate: f32) -> Self {
        let mut case = Eight::default();
        for (k, (hz, seconds, ear)) in CASE.into_iter().enumerate() {
            case.tune(k, hz, seconds, f64::from(rate));
            case.ear[k] = ear;
            case.blow[k] = (hz / 48_000.0 * 9.0) as f32 * (48_000.0 / rate);
        }
        Noises {
            rate,
            bursts: [Burst::default(); BURSTS],
            case,
            seed: SEED,
            left: 0,
        }
    }

    pub fn clear(&mut self) {
        self.bursts = [Burst::default(); BURSTS];
        self.case.still();
        (self.left, self.seed) = (0, SEED);
    }

    pub fn rings(&self) -> bool {
        self.left > 0
    }

    fn put(&mut self, loud: f32, seconds: f32, hz: f32, hum: f32) {
        if loud < 1e-5 {
            return;
        }
        let share = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz / self.rate).exp();
        let by = share(hz);
        let new = Burst {
            // As loud through a narrow filter as through a wide one, and at one
            // rate as at another.
            loud: loud * (0.05 / by).sqrt(),
            keep: (-6.9 / (seconds * self.rate)).exp(),
            low: 0.0,
            by,
            high: 0.0,
            hum,
        };
        let at = (0..BURSTS).min_by(|&a, &b| {
            let (a, b) = (self.bursts[a].loud, self.bursts[b].loud);
            a.total_cmp(&b)
        });
        self.bursts[at.unwrap_or(0)] = new;
        self.left = (0.4 * self.rate) as u32;
    }

    /// A key comes down, `hard` from 0 to 1, and is heard `much`.
    pub fn down(&mut self, key: u8, hard: f32, much: f32) {
        let up = f32::from(key) / 127.0;
        let loud = 0.10 * much * (0.15 + 0.85 * hard * hard);
        self.put(loud, 0.035, 500.0 + 1_100.0 * up, 0.8);
        self.put(0.35 * loud, 0.012, 2_600.0, 0.0);
    }

    /// A damper comes down on something that still rings, or a key comes up.
    pub fn up(&mut self, key: u8, much: f32) {
        let up = f32::from(key) / 127.0;
        self.put(0.035 * much, 0.05, 900.0 + 1_200.0 * up, 0.35);
    }

    pub fn play(&mut self, out: &mut [f32]) {
        if self.left == 0 {
            return;
        }
        self.left = self.left.saturating_sub(out.len() as u32);
        let high = 1.0 - (-std::f32::consts::TAU * 150.0 / self.rate).exp();
        for out in out {
            let mut x = self.seed;
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            self.seed = x;
            let white = (x as i32) as f32 * (1.0 / 2_147_483_648.0);
            let (mut all, mut push) = (0.0, 0.0);
            for b in &mut self.bursts {
                b.low += b.by * (white * b.loud - b.low);
                b.high += high * (b.low - b.high);
                b.loud *= b.keep;
                all += b.low - b.high;
                push += b.low * b.hum;
            }
            self.case.step(push);
            *out += all + self.case.heard();
        }
        if self.left == 0 {
            self.bursts = [Burst::default(); BURSTS];
            self.case.still();
        }
    }
}
