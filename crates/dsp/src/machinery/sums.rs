//! **The small things the works are made of**: chance, a filter, a smooth
//! pulse, and a blow.

use crate::parts::wide::{exp2, sine};

/// Chance that starts where it is told to.
#[derive(Clone, Copy, Debug)]
pub struct Chance(u32);

impl Chance {
    pub fn new(seed: u32) -> Self {
        Chance(scatter(seed) | 1)
    }

    /// From −1 to 1.
    #[inline(always)]
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as i32 as f32 * (1.0 / 2_147_483_648.0)
    }

    /// From 0 to 1.
    #[inline(always)]
    pub fn part(&mut self) -> f32 {
        0.5 + 0.5 * self.next()
    }
}

/// A number that has nothing to do with the one before it.
pub fn scatter(x: u32) -> u32 {
    let x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
    let x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

/// What is wrong with part `k` of a thing: always the same, −1 to 1.
#[inline]
pub fn flaw(seed: u32, k: u32) -> f32 {
    scatter(seed ^ k.wrapping_mul(0x9E37_79B9)) as i32 as f32 * (1.0 / 2_147_483_648.0)
}

/// The sine of so many turns, 0 to 1.
#[inline(always)]
pub fn turned(turns: f32) -> f32 {
    let x = 2.0 * turns;
    sine::<f32>(if x > 1.0 { x - 2.0 } else { x })
}

/// The cosine of so many turns, 0 to 1.
#[inline(always)]
pub fn leaned(turns: f32) -> f32 {
    let t = turns + 0.25;
    turned(if t >= 1.0 { t - 1.0 } else { t })
}

/// `e` to the `x`.
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    exp2::<f32>(x * std::f32::consts::LOG2_E)
}

/// How little of something is left over after `secs`, if it is to be a
/// thousandth of what it was: by what it is multiplied every sample.
pub fn fall(secs: f32, rate: f32) -> f32 {
    (-6.908 / (secs.max(1e-5) * rate)).exp()
}

/// A pulse once round, without a corner in it: *e* to a cosine. Its harmonics
/// fall away as a bell curve does, so how sharp it may be for nothing to fold
/// back is known beforehand.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pulse {
    sharp: f32,
    /// What it is on average, and how much louder it is made.
    mean: f32,
    gain: f32,
}

impl Pulse {
    /// As `sharp` as asked, or as long as `secs` if that is shorter, or as sharp
    /// as it may be at `hz`.
    pub fn new(sharp: f32, secs: f32, hz: f32, rate: f32) -> Self {
        let hz = hz.max(0.01);
        let round = 1.0 / (std::f32::consts::TAU * hz * secs);
        let most = 0.45 * rate / hz;
        let sharp = sharp.max(round * round).min(most * most / 18.4).max(0.02);
        Pulse {
            sharp,
            mean: 1.0 / (1.0 + std::f32::consts::TAU * sharp).sqrt(),
            gain: (1.0 + 4.0 * std::f32::consts::PI * sharp)
                .powf(0.25)
                .min(5.0),
        }
    }

    /// Between nothing and one, highest half way round.
    #[inline(always)]
    pub fn at(&self, turns: f32) -> f32 {
        exp(-self.sharp * (1.0 + leaned(turns)))
    }

    /// The same with as much under nothing as over it, and as loud whatever its
    /// shape.
    #[inline(always)]
    pub fn sound(&self, turns: f32) -> f32 {
        (self.at(turns) - self.mean) * self.gain
    }

    /// How far before its top it begins, in turns.
    pub fn begins(&self) -> f32 {
        (3.0 / self.sharp.sqrt() / std::f32::consts::TAU).min(0.45)
    }
}

/// A filter with two poles that may be moved while it runs (Zavalishin).
#[derive(Clone, Copy, Debug, Default)]
pub struct Two {
    g: f32,
    k: f32,
    a: f32,
    s: [f32; 2],
}

impl Two {
    pub fn set(&mut self, hz: f32, q: f32, rate: f32) {
        let hz = hz.clamp(5.0, 0.45 * rate);
        self.g = (std::f32::consts::PI * hz / rate).tan();
        self.k = 1.0 / q.max(0.1);
        self.a = 1.0 / (1.0 + self.g * (self.g + self.k));
    }

    /// What is under it, what is at it (as loud there as it came) and what is
    /// over it.
    #[inline(always)]
    pub fn next(&mut self, x: f32) -> [f32; 3] {
        let high = (x - (self.g + self.k) * self.s[0] - self.s[1]) * self.a;
        let v = self.g * high;
        let band = v + self.s[0];
        self.s[0] = band + v;
        let v = self.g * band;
        let low = v + self.s[1];
        self.s[1] = low + v;
        [low, band * self.k, high]
    }

    pub fn clear(&mut self) {
        self.s = [0.0; 2];
    }

    /// What is next to nothing is nothing: a processor takes ten times as long
    /// over it.
    pub fn calm(&mut self) {
        if self.s[0].abs() + self.s[1].abs() < 1e-12 {
            self.clear();
        }
    }
}

/// Something struck: a push that is over in so many samples, begun between two
/// of them, and the scrape that goes with it.
#[derive(Clone, Copy, Debug, Default)]
struct Blow {
    at: f32,
    by: f32,
    much: f32,
}

/// Blows on their way.
#[derive(Clone, Copy, Debug, Default)]
pub struct Blows {
    each: [Blow; 6],
    busy: u32,
    next: usize,
    click: f32,
    dies: f32,
    was: f32,
}

impl Blows {
    /// How long the scrape of one lasts.
    pub fn set(&mut self, secs: f32, rate: f32) {
        self.dies = fall(secs, rate);
    }

    /// Strike as hard as `much`, for `samples`, `since` samples ago (or, under
    /// nothing, so many from now).
    pub fn strike(&mut self, much: f32, samples: f32, since: f32) {
        let samples = samples.max(4.0);
        self.each[self.next] = Blow {
            at: since / samples,
            by: 1.0 / samples,
            much,
        };
        self.next = (self.next + 1) % self.each.len();
        self.busy = self.each.len() as u32;
    }

    /// The push, and the scrape.
    #[inline(always)]
    pub fn next(&mut self, chance: &mut Chance) -> [f32; 2] {
        if self.busy == 0 && self.click < 1e-5 {
            self.click = 0.0;
            return [0.0; 2];
        }
        let mut push = 0.0;
        if self.busy > 0 {
            self.busy = 0;
            for b in &mut self.each {
                if b.much == 0.0 {
                    continue;
                }
                let now = b.at;
                b.at += b.by;
                if now >= 1.0 {
                    b.much = 0.0;
                    continue;
                }
                self.busy += 1;
                if now >= 0.0 {
                    if now < b.by {
                        self.click += b.much;
                    }
                    push += b.much * (0.5 - 0.5 * leaned(now));
                }
            }
        }
        let x = chance.next();
        let scrape = (x - self.was) * self.click;
        self.was = x;
        self.click *= self.dies;
        [push, scrape]
    }

    pub fn clear(&mut self) {
        let dies = self.dies;
        *self = Blows {
            dies,
            ..Blows::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pulse_does_not_fold_back() {
        // The most of it there is at half the rate, by its harmonics.
        for hz in [50.0, 440.0, 3_000.0, 9_000.0] {
            let p = Pulse::new(1e6, 1e-6, hz, 48_000.0);
            let n = (24_000.0 / hz).ceil() as usize;
            let steps = 4 * n + 64;
            let of = |k: usize| {
                let mut sum = [0.0f64; 2];
                for i in 0..steps {
                    let t = i as f64 / steps as f64;
                    let x = f64::from(p.at(t as f32));
                    let w = std::f64::consts::TAU * t * k as f64;
                    sum[0] += x * w.cos();
                    sum[1] += x * w.sin();
                }
                sum[0].hypot(sum[1]) / steps as f64
            };
            assert!(of(n) < 1e-3 * of(0).max(of(1)), "{hz}: {}", of(n) / of(1));
        }
    }

    #[test]
    fn a_blow_is_the_same_push_wherever_it_begins() {
        let whole = |since: f32| {
            let mut b = Blows::default();
            b.set(0.001, 48_000.0);
            b.strike(1.0, 20.0, since);
            let mut c = Chance::new(1);
            (0..40).map(|_| b.next(&mut c)[0]).sum::<f32>()
        };
        for since in [0.0, 0.3, 0.9, -5.5] {
            assert!((whole(since) - 10.0).abs() < 0.05, "{}", whole(since));
        }
    }
}
