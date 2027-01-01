//! **What is known of a noise**, and finding it in a recording.

use super::size;
use crate::fft::Real;

/// How loud a noise is everywhere: the power in each Hz, from nothing up to half the rate
/// it was learned at.
#[derive(Clone, Debug, PartialEq)]
pub struct Noise {
    /// How far apart they are, in Hz.
    apart: f32,
    /// In hundredths of a dB over [`LEAST`], which is how it is written down.
    each: Vec<u16>,
    /// The same as power.
    power: Vec<f32>,
}

const MARK: &[u8; 4] = b"NOI1";
const LEAST: f32 = -260.0;
/// The most there can be, for a file that was not written by this.
const BINS: usize = (1 << 13) + 1;

impl Noise {
    fn new(apart: f32, each: Vec<u16>) -> Self {
        let power = |x: &u16| 10f32.powf((f32::from(*x) / 100.0 + LEAST) / 10.0);
        Self { apart, power: each.iter().map(power).collect(), each }
    }

    /// How much power it has in the Hz at `hz`.
    pub fn at(&self, hz: f32) -> f32 {
        let along = (hz / self.apart).max(0.0);
        let k = along as usize;
        let last = self.power.len() - 1;
        let (a, b) = (self.power[k.min(last)], self.power[(k + 1).min(last)]);
        a + (b - a) * along.fract()
    }

    /// How loud all of it is, in dB.
    pub fn loud(&self) -> f32 {
        10.0 * (self.power.iter().sum::<f32>() * self.apart + 1e-20).log10()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MARK.to_vec();
        out.extend(self.apart.to_le_bytes());
        out.extend(self.each.iter().flat_map(|x| x.to_le_bytes()));
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MARK)?;
        let (apart, each) = rest.split_at_checked(4)?;
        let apart = f32::from_le_bytes(apart.try_into().ok()?);
        let (each, odd) = each.as_chunks::<2>();
        let fits = (2..=BINS).contains(&each.len()) && odd.is_empty();
        (fits && (0.1..1_000.0).contains(&apart))
            .then(|| Self::new(apart, each.iter().map(|x| u16::from_le_bytes(*x)).collect()))
    }
}

/// The noise in a recording of one side or two: what there is in the quietest moments of
/// it, a tenth of them all. `None` where nothing is quieter than the rest, or there is too
/// little of it to say.
pub fn learn(sides: &[Vec<f32>], rate: f32) -> Option<Noise> {
    /// How much quieter than the loud of it that has to be, in dB.
    const UNDER: f32 = 9.0;
    /// How many moments are the least to go by.
    const ENOUGH: usize = 12;
    let n = size(rate);
    let step = n / 2;
    let long = sides.first()?.len();
    let window: Vec<f32> =
        (0..n).map(|k| (std::f32::consts::PI * (k as f32 + 0.5) / n as f32).sin()).collect();
    // How loud each moment is, but for those in which there is no recording at all.
    let mut moments: Vec<(f32, usize)> = Vec::new();
    let mut from = 0;
    while from + n <= long {
        let there = (from..from + n).step_by(64).all(|a| {
            let some = |x: &Vec<f32>| x[a..(a + 64).min(from + n)].iter().any(|x| *x != 0.0);
            sides.iter().any(some)
        });
        if there {
            // By what changes from sample to sample as well, or a rumble nobody hears says
            // which moment is quiet.
            let of = |x: &Vec<f32>| -> f32 {
                x[from..from + n].windows(2).map(|w| w[1] * w[1] * 0.1 + (w[1] - w[0]).powi(2)).sum()
            };
            moments.push((sides.iter().map(of).fold(0.0, f32::max), from));
        }
        from += step;
    }
    moments.sort_by(|a, b| a.0.total_cmp(&b.0));
    let few = (moments.len() / 10).max(ENOUGH);
    if moments.len() < 2 * ENOUGH {
        return None;
    }
    let loud = moments[moments.len() * 9 / 10].0;
    let quiet = moments[few / 2].0;
    if 10.0 * (loud / quiet.max(1e-30)).log10() < UNDER {
        return None;
    }
    let mut fft = Real::new(n);
    let (mut re, mut im, mut sound) = (vec![0.0; n / 2 + 1], vec![0.0; n / 2 + 1], vec![0.0; n]);
    let mut sum = vec![0.0f32; n / 2 + 1];
    for (_, from) in &moments[..few] {
        let mut most = vec![0.0f32; n / 2 + 1];
        for side in sides {
            let x = side[*from..from + n].iter().zip(&window);
            sound.iter_mut().zip(x).for_each(|(s, (x, w))| *s = x * w);
            fft.forward(&sound, &mut re, &mut im);
            for (m, (re, im)) in most.iter_mut().zip(re.iter().zip(&im)) {
                *m = m.max(re * re + im * im);
            }
        }
        sum.iter_mut().zip(most).for_each(|(s, m)| *s += m / few as f32);
    }
    let hz = rate / n as f32;
    let each = 0.5 * n as f32 * n as f32 * hz * 0.5;
    let db = |p: &f32| ((10.0 * (p / each + 1e-26).log10() - LEAST) * 100.0).clamp(0.0, 65_535.0) as u16;
    Some(Noise::new(hz, sum.iter().map(db).collect()))
}
