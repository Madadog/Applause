//! **The filter of one voice**: both sides at once, from six to twenty-four
//! decibels an octave.
//!
//! State-variable sections solved for their own output (V. Zavalishin, *The
//! Art of VA Filter Design*), which stay where they are put however fast the
//! cutoff is moved; the four-pole ones are two in a row, damped as Butterworth
//! damped his, and only the second is made to ring. What moves goes in a
//! straight line over the samples between two settings, so nothing steps.

use crate::synth::fast::tan;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Off,
    Low6,
    Low12,
    Low24,
    High6,
    High12,
    High24,
    Band,
    Notch,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Off,
        Kind::Low6,
        Kind::Low12,
        Kind::Low24,
        Kind::High6,
        Kind::High12,
        Kind::High24,
        Kind::Band,
        Kind::Notch,
    ];
    pub const NAMES: [&'static str; 9] = [
        "Off",
        "Low 6 dB",
        "Low 12 dB",
        "Low 24 dB",
        "High 6 dB",
        "High 12 dB",
        "High 24 dB",
        "Band",
        "Notch",
    ];

    pub fn at(v: usize) -> Self {
        Self::ALL[v.min(Self::ALL.len() - 1)]
    }

    fn four(self) -> bool {
        matches!(self, Kind::Low24 | Kind::High24)
    }

    /// How loud `hz` comes out, as a gain: for a picture.
    pub fn gain(self, hz: f32, cutoff: f32, resonance: f32) -> f32 {
        let w = f64::from(hz / cutoff.max(1.0));
        let k = |k: f32| f64::from(k);
        let (first, second) = damping(self, resonance);
        // |numerator| / |1 − w² + jkw|.
        let two = |top: f64, k: f64| top / ((1.0 - w * w).powi(2) + (k * w).powi(2)).sqrt();
        (match self {
            Kind::Off => 1.0,
            Kind::Low6 => 1.0 / (1.0 + w * w).sqrt(),
            Kind::High6 => w / (1.0 + w * w).sqrt(),
            Kind::Low12 => two(1.0, k(second)),
            Kind::High12 => two(w * w, k(second)),
            Kind::Low24 => two(1.0, k(first)) * two(1.0, k(second)),
            Kind::High24 => two(w * w, k(first)) * two(w * w, k(second)),
            Kind::Band => two(k(second) * w, k(second)),
            Kind::Notch => two((1.0 - w * w).abs(), k(second)),
        }) as f32
    }
}

/// How both sections are damped, for a `resonance` in dB over none.
fn damping(kind: Kind, resonance: f32) -> (f32, f32) {
    let ring = crate::synth::fast::exp2(resonance.clamp(0.0, 40.0) * -0.166_096_4);
    match kind.four() {
        true => (1.847_759, 0.765_367 * ring),
        false => (1.0, std::f32::consts::SQRT_2 * ring),
    }
}

/// Where a filter stands: what [`Filter::run`] goes from and to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Set {
    g: f32,
    first: f32,
    second: f32,
}

impl Set {
    /// `cutoff` in Hz and `resonance` in dB, at `rate`.
    pub fn new(kind: Kind, cutoff: f32, resonance: f32, rate: f32) -> Self {
        let part = (cutoff / rate).clamp(1e-4, 0.49);
        let (first, second) = damping(kind, resonance);
        Self {
            g: tan(std::f32::consts::PI * part),
            first,
            second,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Section {
    a: [f32; 2],
    b: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    sections: [Section; 2],
}

impl Filter {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Filter `x` in place, moving from `from` to `to` over it.
    pub fn run<const N: usize>(&mut self, kind: Kind, from: Set, to: Set, x: &mut [[f32; N]; 2]) {
        match kind {
            Kind::Off => {}
            Kind::Low6 => self.one::<N>(from, to, x, |_, low| low),
            Kind::High6 => self.one::<N>(from, to, x, |x, low| x - low),
            Kind::Low12 => self.two::<N>(1, from, to, x, |_, _, _, low| low),
            Kind::High12 => self.two::<N>(1, from, to, x, |x, k, band, low| x - k * band - low),
            Kind::Band => self.two::<N>(1, from, to, x, |_, k, band, _| k * band),
            Kind::Notch => self.two::<N>(1, from, to, x, |x, k, band, _| x - k * band),
            Kind::Low24 => {
                self.two::<N>(0, from, to, x, |_, _, _, low| low);
                self.two::<N>(1, from, to, x, |_, _, _, low| low);
            }
            Kind::High24 => {
                self.two::<N>(0, from, to, x, |x, k, band, low| x - k * band - low);
                self.two::<N>(1, from, to, x, |x, k, band, low| x - k * band - low);
            }
        }
        // Too small to hear and slow to work with.
        for s in &mut self.sections {
            for v in s.a.iter_mut().chain(&mut s.b) {
                if v.abs() < 1e-15 {
                    *v = 0.0;
                }
            }
        }
    }

    #[inline(always)]
    fn one<const N: usize>(
        &mut self,
        from: Set,
        to: Set,
        x: &mut [[f32; N]; 2],
        pick: impl Fn(f32, f32) -> f32,
    ) {
        let s = &mut self.sections[0];
        let dg = (to.g - from.g) / N as f32;
        for i in 0..N {
            let g = from.g + dg * (i + 1) as f32;
            let g = g / (1.0 + g);
            for c in 0..2 {
                let v = (x[c][i] - s.a[c]) * g;
                let low = v + s.a[c];
                s.a[c] = low + v;
                x[c][i] = pick(x[c][i], low);
            }
        }
    }

    #[inline(always)]
    fn two<const N: usize>(
        &mut self,
        which: usize,
        from: Set,
        to: Set,
        x: &mut [[f32; N]; 2],
        pick: impl Fn(f32, f32, f32, f32) -> f32,
    ) {
        let s = &mut self.sections[which];
        let (k0, k1) = match which {
            0 => (from.first, to.first),
            _ => (from.second, to.second),
        };
        let part = 1.0 / N as f32;
        let (dg, dk) = ((to.g - from.g) * part, (k1 - k0) * part);
        for i in 0..N {
            let g = from.g + dg * (i + 1) as f32;
            let k = k0 + dk * (i + 1) as f32;
            let h = 1.0 / (1.0 + g * (g + k));
            for c in 0..2 {
                let v3 = x[c][i] - s.b[c];
                let band = h * (s.a[c] + g * v3);
                let low = s.b[c] + g * band;
                s.a[c] = 2.0 * band - s.a[c];
                s.b[c] = 2.0 * low - s.b[c];
                x[c][i] = pick(x[c][i], k, band, low);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud a tone at `hz` comes out.
    fn through(kind: Kind, hz: f32, set: Set) -> f32 {
        let mut f = Filter::default();
        let mut sum = 0.0;
        for block in 0..800 {
            let mut x = [[0.0f32; 16]; 2];
            for (i, x) in x[0].iter_mut().enumerate() {
                let t = (block * 16 + i) as f64 / 48_000.0;
                *x = (std::f64::consts::TAU * f64::from(hz) * t).sin() as f32;
            }
            f.run(kind, set, set, &mut x);
            if block >= 400 {
                sum += x[0].iter().map(|x| x * x).sum::<f32>();
            }
        }
        (sum / 6_400.0 * 2.0).sqrt()
    }

    #[test]
    fn each_does_what_its_name_says_and_what_its_picture_says() {
        for kind in Kind::ALL {
            for resonance in [0.0, 12.0] {
                let set = Set::new(kind, 1_000.0, resonance, 48_000.0);
                for hz in [125.0, 500.0, 750.0, 1_500.0, 3_000.0] {
                    let is = 20.0 * through(kind, hz, set).log10();
                    let says = 20.0 * kind.gain(hz, 1_000.0, resonance).log10();
                    assert!(
                        (is - says).abs() < 0.6,
                        "{kind:?} {resonance} {hz}: {is} against {says}"
                    );
                }
            }
        }
        let at = |kind, hz| 20.0 * through(kind, hz, Set::new(kind, 500.0, 0.0, 48_000.0)).log10();
        for (kind, fall) in [(Kind::Low6, 6.0), (Kind::Low12, 12.0), (Kind::Low24, 24.0)] {
            let fell = at(kind, 2_000.0) - at(kind, 4_000.0);
            assert!((fell - fall).abs() < 1.5, "{kind:?}: {fell}");
        }
    }

    #[test]
    fn thrown_about_it_stays_in_bounds() {
        let mut f = Filter::default();
        let mut seed = 1u32;
        for n in 0..4_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let a = Set::new(Kind::Low24, (seed >> 16) as f32, 30.0, 48_000.0);
            let b = Set::new(Kind::Low24, (seed >> 8) as f32 % 24_000.0, 0.0, 48_000.0);
            let mut x = [[if n % 7 < 3 { 1.0 } else { -1.0 }; 16]; 2];
            f.run(Kind::Low24, a, b, &mut x);
            assert!(x[0].iter().all(|x| x.abs() < 100.0), "{n}");
        }
    }
}
