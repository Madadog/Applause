//! **The mel log spectrum approximation filter**: a throat described by its
//! smoothed spectrum on the ear's scale of pitch, as the statistical voices of
//! 1995 to 2015 describe it, and the buzz and hiss that go through it.
//!
//! The filter: S. Imai, "Cepstral analysis synthesis on the mel frequency
//! scale" (1983), and T. Fukada and others, "An adaptive algorithm for mel-
//! cepstral analysis of speech" (1992), whose table of Padé approximants this
//! has. The sharpening of the formants: K. Koishida and others, "CELP coding
//! based on mel-cepstral analysis" (1995).

/// A voice moment by moment, as a filter and what goes through it.
#[derive(Default)]
pub(crate) struct Frames {
    pub rate: f32,
    /// Samples to a frame.
    pub hop: usize,
    /// How the scale of pitch is bent.
    pub alpha: f64,
    /// How much the formants are sharpened.
    pub sharper: f64,
    pub gain: f32,
    /// Numbers to a spectrum.
    pub order: usize,
    pub spectra: Vec<f32>,
    /// 0 where there is no voice.
    pub hz: Vec<f32>,
    /// Two filters for every frame, for the buzz and for the hiss, so long; if
    /// none, it is one or the other.
    pub taps: usize,
    pub buzz: Vec<f32>,
    pub hiss: Vec<f32>,
}

const PADE: [f64; 6] = [
    1.0,
    0.499_939_1,
    0.110_709_8,
    0.013_699_84,
    0.000_956_485_3,
    0.000_030_417_21,
];
const STAGES: usize = PADE.len() - 1;

/// The sound of it, or nothing if nobody wants it any more.
pub(crate) fn sound(f: &Frames, wanted: &dyn Fn() -> bool) -> Option<Vec<f32>> {
    let n = f.hz.len();
    let mut out = Vec::with_capacity(n * f.hop);
    let mut filter = Filter::new(f.order, f.alpha);
    let mut now = vec![0.0f64; f.order];
    let mut next = vec![0.0f64; f.order];
    let mut room = Room::default();
    coefficients(f, 0, &mut now, &mut room);
    let mut even = room.even(f, 0);
    let mut still = [0.0f64; 2];
    let slow = 1.0 - (-std::f64::consts::TAU * 35.0 / f64::from(f.rate.max(1.0))).exp();
    // What went into the two filters lately, newest first.
    let mut lately = vec![[0.0f32; 2]; f.taps.max(1)];
    let (mut phase, mut seed) = (1.0f32, 1u32);
    let mut coming = [0.0f32; SOFT];
    for t in 0..n {
        if t % 64 == 0 && !wanted() {
            return None;
        }
        coefficients(f, (t + 1).min(n - 1), &mut next, &mut room);
        let next_even = room.even(f, (t + 1).min(n - 1));
        let step = 1.0 / f.hop as f64;
        next.iter_mut()
            .zip(&now)
            .for_each(|(n, c)| *n = (*n - c) * step);
        let after = f.hz[(t + 1).min(n - 1)];
        for i in 0..f.hop {
            let through = i as f32 / f.hop as f32;
            let hz = match (f.hz[t] > 0.0, after > 0.0) {
                (true, true) => f.hz[t] + (after - f.hz[t]) * through,
                (true, false) => f.hz[t],
                _ => 0.0,
            };
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = if seed >> 31 == 0 { 1.0 } else { -1.0 };
            let buzz = coming[0];
            coming.rotate_left(1);
            coming[SOFT - 1] = 0.0;
            if hz > 0.0 {
                phase += hz / f.rate;
                if phase >= 1.0 {
                    // It falls between two samples, and is spread so that
                    // nothing tells where: else every other one would sound
                    // different, which is a note an octave below.
                    phase = (phase - 1.0).min(0.999);
                    let early = (phase * f.rate / hz).min(1.0);
                    let high = (f.rate / hz).sqrt() * (even + (next_even - even) * through);
                    for (i, c) in coming.iter_mut().enumerate() {
                        let x = i as f32 - (SOFT / 2) as f32 + early;
                        *c += high * spread(x);
                    }
                }
            } else {
                phase = 1.0;
            }
            let x = if f.taps > 0 {
                lately.rotate_right(1);
                lately[0] = [buzz, hiss];
                let at = t * f.taps..(t + 1) * f.taps;
                let filters = f.buzz[at.clone()].iter().zip(&f.hiss[at]);
                let sum = filters.zip(&lately);
                sum.map(|((b, h), x)| b * x[0] + h * x[1]).sum()
            } else if hz > 0.0 {
                buzz
            } else {
                hiss
            };
            let loud = now[0].min(20.0).exp() * f64::from(x * f.gain);
            let y = filter.step(loud, &now) / 32_768.0;
            // Without what is too low to be heard: some voices have a lot of it.
            let y = still.iter_mut().fold(y, |y, low| {
                *low += (y - *low) * slow;
                y - *low
            });
            out.push(if y.abs() < 8.0 { y as f32 } else { 0.0 });
            now.iter_mut().zip(&next).for_each(|(c, d)| *c += d);
        }
        even = next_even;
        if !filter.holds() {
            filter = Filter::new(f.order, f.alpha);
        }
    }
    Some(out)
}

/// The samples that a click is spread over.
const SOFT: usize = 12;

/// How much of a click is heard so many samples from it.
fn spread(x: f32) -> f32 {
    let half = (SOFT / 2) as f32;
    if x.abs() < 1e-4 {
        return 1.0;
    }
    if x.abs() >= half {
        return 0.0;
    }
    let pi = std::f32::consts::PI * x;
    pi.sin() / pi * (0.5 + 0.5 * (pi / half).cos())
}

/// The numbers the filter works with, from the spectrum of a frame.
fn coefficients(f: &Frames, t: usize, to: &mut [f64], room: &mut Room) {
    let from = &f.spectra[t * f.order..(t + 1) * f.order];
    to.iter_mut()
        .zip(from)
        .for_each(|(to, c)| *to = f64::from(*c));
    // From what multiplies delays to what multiplies the filter's own steps.
    for k in (0..f.order.saturating_sub(1)).rev() {
        to[k] -= f.alpha * to[k + 1];
    }
    let before = room.power(to, f.alpha);
    if f.sharper > 0.0 && f.order > 2 {
        to[1] -= f.sharper * f.alpha * f64::from(from[2]);
        to[2..].iter_mut().for_each(|b| *b *= 1.0 + f.sharper);
        let after = room.power(to, f.alpha);
        if before > 0.0 && after > 0.0 {
            let same = (before / after).ln() / 2.0;
            to[0] += same;
            room.mel[0] += same;
        }
    }
}

/// Where a spectrum is measured.
#[derive(Default)]
struct Room {
    mel: Vec<f64>,
    straight: Vec<f64>,
    before: Vec<f64>,
    sound: Vec<f64>,
}

impl Room {
    /// For the spectrum last measured: what makes the tones of a voice as loud
    /// as all it could sound. High notes have few of them, and where those fall
    /// between two formants hardly anything is left: singers move their jaw to
    /// keep up with the note, and this is how far it would have carried.
    fn even(&self, f: &Frames, t: usize) -> f32 {
        const MOST: f64 = 8.0;
        /// Below there is no voice, only the rumble of a room.
        const LOWEST: f64 = 90.0;
        const MANY: usize = 80;
        let hz = f64::from(f.hz[t]);
        // Down here they are close enough together.
        if hz < 180.0 || f.rate <= 0.0 {
            return 1.0;
        }
        let end = 0.5 * f64::from(f.rate);
        let tones = (end / hz) as usize;
        let heard = self.over(f, (1..=tones).map(|k| hz * k as f64)) / tones as f64;
        let step = (end - LOWEST) / MANY as f64;
        let all = self.over(f, (0..MANY).map(|k| LOWEST + step * k as f64)) / MANY as f64;
        let off = (all / heard).sqrt();
        match off.is_finite() {
            true => off.clamp(1.0 / MOST, MOST) as f32,
            false => 1.0,
        }
    }

    /// The power at some places, in hertz.
    fn over(&self, f: &Frames, places: impl Iterator<Item = f64>) -> f64 {
        let one = |hz: f64| {
            let w = std::f64::consts::TAU * hz / f64::from(f.rate);
            let bent = w + 2.0 * (f.alpha * w.sin() / (1.0 - f.alpha * w.cos())).atan();
            let (turn, mut now, mut last) = (2.0 * bent.cos(), 1.0, bent.cos());
            let mut log = 0.0;
            for c in &self.mel {
                log += c * now;
                (now, last) = (last, turn * last - now);
            }
            (2.0 * log.min(40.0)).exp()
        };
        places.map(one).sum()
    }

    /// How loud a click comes out of the filter.
    fn power(&mut self, b: &[f64], alpha: f64) -> f64 {
        const LONG: usize = 64;
        let n = b.len();
        self.mel.clear();
        self.mel.extend(b);
        for k in 0..n - 1 {
            self.mel[k] += alpha * b[k + 1];
        }
        // Bent back to an even scale: A. V. Oppenheim and D. H. Johnson,
        // "Discrete representation of signals" (1972).
        let a = -alpha;
        for v in [&mut self.straight, &mut self.before] {
            v.clear();
            v.resize(LONG, 0.0);
        }
        for c in self.mel.iter().rev() {
            std::mem::swap(&mut self.straight, &mut self.before);
            let (new, old) = (&mut self.straight, &self.before);
            new[0] = c + a * old[0];
            new[1] = (1.0 - a * a) * old[0] + a * old[1];
            for m in 2..LONG {
                new[m] = old[m - 1] + a * (old[m] - new[m - 1]);
            }
        }
        // And from the logarithm of a spectrum to the click.
        self.sound.clear();
        self.sound.push(self.straight[0].min(20.0).exp());
        for n in 1..LONG {
            let sum: f64 = (1..=n)
                .map(|k| k as f64 * self.straight[k] * self.sound[n - k])
                .sum();
            self.sound.push(sum / n as f64);
        }
        self.sound.iter().map(|s| s * s).sum()
    }
}

struct Filter {
    alpha: f64,
    /// For the second number alone, and for all from the third on.
    first: [f64; STAGES + 1],
    first_out: [f64; STAGES + 1],
    rows: Vec<Vec<f64>>,
    rest: [f64; STAGES + 1],
}

impl Filter {
    fn new(order: usize, alpha: f64) -> Self {
        Self {
            alpha,
            first: [0.0; STAGES + 1],
            first_out: [0.0; STAGES + 1],
            rows: vec![vec![0.0; order + 2]; STAGES],
            rest: [0.0; STAGES + 1],
        }
    }

    fn step(&mut self, x: f64, b: &[f64]) -> f64 {
        let (a, aa) = (self.alpha, 1.0 - self.alpha * self.alpha);
        // The exponential of a filter, as a ratio of two sums of its powers.
        let (mut x, mut out) = (x, 0.0);
        let b1 = b.get(1).copied().unwrap_or(0.0);
        for i in (1..=STAGES).rev() {
            self.first[i] = aa * self.first_out[i - 1] + a * self.first[i];
            self.first_out[i] = self.first[i] * b1;
            let v = self.first_out[i] * PADE[i];
            x += if i % 2 == 1 { v } else { -v };
            out += v;
        }
        self.first_out[0] = x;
        out += x;
        let (mut x, mut y) = (out, 0.0);
        for i in (1..=STAGES).rev() {
            self.rest[i] = Self::row(&mut self.rows[i - 1], self.rest[i - 1], b, a, aa);
            let v = self.rest[i] * PADE[i];
            x += if i % 2 == 1 { v } else { -v };
            y += v;
        }
        self.rest[0] = x;
        y + x
    }

    /// A chain of the steps that bend the scale, and what each of the numbers
    /// but the first two takes from it.
    fn row(d: &mut [f64], x: f64, b: &[f64], a: f64, aa: f64) -> f64 {
        let m = b.len();
        let mut y = 0.0;
        // Everything moves on by one as it is read, so that it is gone through
        // once and not twice.
        let mut held = aa * x + a * d[1];
        d[1] = held;
        for i in 2..m {
            let new = d[i] + a * (d[i + 1] - held);
            y += new * b[i];
            d[i] = held;
            held = new;
        }
        d[m] = held;
        y
    }

    fn holds(&self) -> bool {
        let all = self.rest.iter().chain(&self.first_out);
        all.sum::<f64>().abs() < 1e12
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::{pitch_of, rms};

    /// What comes out of the filter for a click should be what the numbers say:
    /// the exponential of their sum, on a bent scale.
    #[test]
    fn the_filter_has_the_spectrum_it_is_told() {
        let (alpha, rate) = (0.42f64, 16_000.0f32);
        let mel: Vec<f32> = vec![0.5, 1.2, -0.6, 0.4, 0.3, -0.2, 0.1];
        let mut b = vec![0.0; mel.len()];
        let f = Frames {
            alpha,
            order: mel.len(),
            spectra: mel.clone(),
            ..Frames::default()
        };
        let mut room = Room::default();
        coefficients(&f, 0, &mut b, &mut room);
        let mut filter = Filter::new(mel.len(), alpha);
        let click: Vec<f64> = (0..512)
            .map(|i| filter.step(if i == 0 { b[0].exp() } else { 0.0 }, &b))
            .collect();
        for hz in [0.0f32, 300.0, 1000.0, 2500.0, 6000.0] {
            let w = std::f64::consts::TAU * f64::from(hz / rate);
            let at = |c: &dyn Fn(usize) -> f64, n: usize, w: f64| {
                let sum = |g: fn(f64) -> f64| (0..n).map(|k| c(k) * g(w * k as f64)).sum::<f64>();
                (sum(f64::cos), sum(f64::sin))
            };
            let (re, im) = at(&|k| click[k], 512, w);
            let bent = w + 2.0 * (alpha * w.sin() / (1.0 - alpha * w.cos())).atan();
            let (log, _) = at(&|k| f64::from(mel[k]), mel.len(), bent);
            let off = 20.0 * (re.hypot(im) / log.exp()).log10();
            assert!(off.abs() < 0.1, "{hz}: {off} dB");
        }
        let heard: f64 = click.iter().map(|s| s * s).sum();
        assert!((room.power(&b, alpha) / heard - 1.0).abs() < 1e-3);
        // Sharper, and as loud.
        let f = Frames { sharper: 0.4, ..f };
        let mut sharp = vec![0.0; mel.len()];
        coefficients(&f, 0, &mut sharp, &mut room);
        assert!((room.power(&sharp, alpha) / heard - 1.0).abs() < 1e-3);
    }

    #[test]
    fn it_buzzes_at_the_pitch_it_is_told_and_hisses_where_there_is_none() {
        let n = 200;
        let hz: Vec<f32> = (0..n).map(|t| if t < 100 { 233.0 } else { 0.0 }).collect();
        let f = Frames {
            rate: 16_000.0,
            hop: 80,
            alpha: 0.42,
            sharper: 0.4,
            gain: 1.0,
            order: 4,
            spectra: [7.0, 1.0, 0.2, 0.1].repeat(n),
            hz,
            ..Frames::default()
        };
        let out = sound(&f, &|| true).unwrap();
        assert_eq!(out.len(), n * 80);
        let hz = pitch_of(&out[..7000], 16_000.0);
        assert!((hz - 233.0).abs() < 0.5, "{hz}");
        assert!(rms(&out[9000..]) > 0.01);
        assert!(sound(&f, &|| false).is_none());
        let wild = Frames {
            spectra: [f32::MAX, 9.0, -50.0, 80.0].repeat(n),
            ..f
        };
        assert!(sound(&wild, &|| true)
            .unwrap()
            .iter()
            .all(|s| s.is_finite()));
    }
}
