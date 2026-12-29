//! **What does not follow from the sound before it.**
//!
//! A kick over a bass is hard to place by how loud things are: every pulse of the bass
//! is as sudden, and may be louder. But the bass does what it did before, and the kick does
//! not. So the sound just before is asked what will come: from each sample's last few, which
//! foretells whatever rings (J. Makhoul, "Linear prediction: a tutorial review", 1975), and
//! then from one turn ago, which foretells the pulses. What is left is next to nothing until
//! something begins that was not there.

use crate::fft::Fft;

/// From how many samples the next is foretold.
const ORDER: usize = 32;
/// So much of the sound before is asked, in samples at 48 kHz, and no less than this.
const HAD: f32 = 2400.0;
const LEAST: f32 = 600.0;
/// How long a turn may be, in samples at 48 kHz: from 530 Hz to 37.
const TURN: [f32; 2] = [90.0, 1300.0];
/// How much the sound has to be like itself one turn ago for that to be believed.
const LIKE: f64 = 0.3;

/// What it takes to ask.
#[derive(Default)]
pub struct Foretold {
    /// The last transform that was used: all but the first few are of one size.
    fft: Option<Fft>,
}

impl Foretold {
    /// Add to `left`, over all `sides`, how much of the samples from `from` on does not follow
    /// from those before `from`. `fine` is how many samples there are for one at 48 kHz.
    /// False, and nothing is added, if there is too little before.
    pub fn surprise(&mut self, sides: &[&[f32]], from: usize, fine: f32, left: &mut [f32]) -> bool {
        let of = |samples: f32| (samples * fine) as usize;
        let had = of(HAD).min(from);
        if had < of(LEAST).max(8 * ORDER) {
            return false;
        }
        let size = (2 * had).next_power_of_two();
        let fft = self.fft.take().filter(|f| f.size() == size);
        let mut fft = fft.unwrap_or_else(|| Fft::new(size));
        for side in sides {
            let x: Vec<f64> = (from - had..from + left.len())
                .map(|i| side.get(i).map_or(0.0, |&x| f64::from(x)))
                .collect();
            let weights = weights(&x[..had]);
            let rest: Vec<f64> = (0..x.len())
                .map(|t| {
                    let before = x[..t].iter().rev().zip(&weights);
                    x[t] - before.map(|(x, w)| x * w).sum::<f64>()
                })
                .collect();
            let turns = [of(TURN[0]).max(2), of(TURN[1]).min(had / 2)];
            let (turn, taps) = turn(&mut fft, &rest[ORDER..had], turns);
            for (k, left) in left.iter_mut().enumerate() {
                let t = had + k;
                let told: f64 = (0..3).map(|i| taps[i] * rest[t + 1 - turn - i]).sum();
                *left += (rest[t] - told).abs() as f32;
            }
        }
        self.fft = Some(fft);
        true
    }
}

/// `x` times itself `lag` samples later, summed up.
fn like(x: &[f64], lag: usize) -> f64 {
    x[lag..].iter().zip(x).map(|(a, b)| a * b).sum()
}

/// The weights that foretell a sample of `x` best from those before it, the last one first
/// (Levinson's way).
fn weights(x: &[f64]) -> [f64; ORDER] {
    let step = std::f64::consts::TAU / x.len() as f64;
    let seen: Vec<f64> = (x.iter().enumerate())
        .map(|(i, x)| x * (0.5 - 0.5 * (step * (i as f64 + 0.5)).cos()))
        .collect();
    let mut r: [f64; ORDER + 1] = std::array::from_fn(|k| like(&seen, k));
    // As if there were a little noise in it, so that silence and pure tones are no trouble.
    r[0] = r[0] * (1.0 + 1e-7) + 1e-15;
    let mut w = [0.0; ORDER];
    let mut left = r[0];
    for i in 0..ORDER {
        let k = (r[i + 1] - (0..i).map(|j| w[j] * r[i - j]).sum::<f64>()) / left;
        let was = w;
        w[i] = k;
        for j in 0..i {
            w[j] = was[j] - k * was[i - 1 - j];
        }
        left *= 1.0 - k * k;
    }
    // What is not a number foretells nothing.
    match w.iter().all(|w| w.is_finite()) {
        true => w,
        false => [0.0; ORDER],
    }
}

/// After how many samples, `least` to `most`, `x` comes round again, and what the three
/// samples about there are to be multiplied by: a turn is not a whole number of samples.
fn turn(fft: &mut Fft, x: &[f64], [least, most]: [usize; 2]) -> (usize, [f64; 3]) {
    let nothing = (least, [0.0; 3]);
    let power = like(x, 0);
    if !power.is_finite() || power < 1e-20 {
        return nothing;
    }
    // How like itself it is at every distance: there and back through its spectrum.
    let by = 1.0 / power.sqrt();
    let mut re: Vec<f32> = x.iter().map(|x| (x * by) as f32).collect();
    re.resize(fft.size(), 0.0);
    let mut im = vec![0.0; fft.size()];
    fft.forward(&mut re, &mut im);
    for (re, im) in re.iter_mut().zip(&mut im) {
        (*re, *im) = (*re * *re + *im * *im, 0.0);
    }
    fft.forward(&mut re, &mut im);
    let even = |lag: usize| {
        let long = x.len() as f64;
        f64::from(re[lag]) / fft.size() as f64 * long / (long - lag as f64)
    };
    let more = |m: (usize, f64), lag: usize| {
        let now = even(lag);
        if now > m.1 {
            (lag, now)
        } else {
            m
        }
    };
    let (lag, much) = (least..most).fold((least, 0.0), more);
    if much < LIKE {
        return nothing;
    }
    let r: [f64; 3] = std::array::from_fn(|i| like(x, i));
    let c: [f64; 3] = std::array::from_fn(|i| like(x, lag + i - 1));
    (lag, solved(r, c))
}

/// The weights with which the matrix that has `r` along its first row, and is the same along
/// every diagonal, makes `c`.
fn solved(r: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    let r0 = r[0] * 1.001;
    let mut m = [
        [r0, r[1], r[2], c[0]],
        [r[1], r0, r[1], c[1]],
        [r[2], r[1], r0, c[2]],
    ];
    for i in 0..3 {
        for j in i + 1..3 {
            let by = m[j][i] / m[i][i];
            for k in i..4 {
                m[j][k] -= by * m[i][k];
            }
        }
    }
    let mut w = [0.0; 3];
    for i in (0..3).rev() {
        let rest: f64 = (i + 1..3).map(|k| m[i][k] * w[k]).sum();
        w[i] = (m[i][3] - rest) / m[i][i];
    }
    w
}
