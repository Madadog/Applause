//! **A throat that stays where it is when the pitch moves.**
//!
//! A voice is a row of partials, and a throat that lets some of them through better than
//! others. Read faster, both move up, and a grown singer becomes a small one. What moves
//! the pitch and leaves the singer has to undo the second: every partial is made as loud
//! as the throat would have let it through where it is going.
//!
//! The throat is read off the spectrum as the smoothest line that goes over the tops of all
//! partials: smooth it, put the result wherever it is higher, and do that again until
//! nothing stands out any more (S. Imai and Y. Abe, "Spectral envelope extraction by improved
//! cepstral method", 1979; A. Röbel and X. Rodet, "Efficient spectral envelope estimation and
//! its application to pitch shifting and envelope preservation", 2005). How smooth it may be goes by
//! the pitch: the partials are as far apart as that, and between them nothing is known.

use super::turns::part;
use crate::fft::Fft;

/// How finely the line is drawn: half as many points, evenly up to half the rate, at 48 kHz.
const POINTS: usize = 2048;
/// The turns a voice may have, in seconds: 900 Hz to 65.
const TURN: [f32; 2] = [0.0011, 0.0154];
/// By how much a spectrum has to go up and down once every partial, in nepers, for there to
/// be a pitch; and how fine a line to draw if there is none, in seconds.
const VOICED: f32 = 0.12;
const NONE: f32 = 0.0011;
/// How much of a turn the line may follow, and how much of the finest of that is left. More of
/// either and it dips between the partials; less, and it misses how narrow a throat's peaks are.
const FINE: f32 = 0.8;
const LEFT: f32 = 0.6;
/// So often it is smoothed at most, or until nothing stands out by more than this, in nepers.
const ROUNDS: usize = 6;
const OUT: f32 = 0.3;
/// Nothing under the loudest by more than this counts, in nepers.
const DEEP: f32 = 11.0;
/// By how much a partial is made quieter or louder at most, in nepers.
const LEAST: f32 = -5.0;
const MOST: f32 = 3.5;
/// Of a few partials there is no saying what throat they came through: between them the line may
/// be anywhere. So many it takes for some of it to count, and for all, below so many Hz and
/// no quieter than this part of the loudest one's power.
const PARTIALS: [f32; 2] = [4.0, 8.0];
const VOICE: f32 = 7000.0;
const LOUD: f32 = 1e-5;

#[derive(Clone)]
pub struct Throat {
    /// How many times as high the pitch will be.
    by: f32,
    rate: f32,
    fft: Fft,
    im: Vec<f32>,
}

impl Throat {
    pub fn new(by: f32, rate: f32) -> Self {
        let n = (POINTS as f32 * super::scale(rate)) as usize;
        Self {
            by,
            rate,
            fft: Fft::new(n),
            im: vec![0.0; n],
        }
    }

    /// What each bin is to be multiplied by, for a spectrum as loud as `power` up to its middle
    /// bin, with these `peaks`.
    pub fn gains(&mut self, power: &[f32], peaks: &[usize]) -> Vec<f32> {
        let below = VOICE / self.rate * 2.0 * power.len() as f32;
        let loud = LOUD * power.iter().fold(0.0f32, |m, &p| m.max(p));
        let counts = |&&k: &&usize| (k as f32) < below && power[k] > loud;
        let sure = part(peaks.iter().filter(counts).count() as f32, PARTIALS);
        if sure == 0.0 {
            return vec![1.0; power.len()];
        }
        let line = self.line(power);
        let step = (line.len() - 1) as f32 / (power.len() - 1) as f32;
        let at = |x: f32| {
            let x = x.min((line.len() - 1) as f32);
            let i = (x as usize).min(line.len() - 2);
            line[i] + (x - i as f32) * (line[i + 1] - line[i])
        };
        (0..power.len())
            .map(|k| {
                let x = k as f32 * step;
                (sure * (at(x * self.by) - at(x)).clamp(LEAST, MOST)).exp()
            })
            .collect()
    }

    /// The line over the tops of a spectrum, in nepers.
    fn line(&mut self, power: &[f32]) -> Vec<f32> {
        let half = self.fft.size() / 2;
        let logs = self.logs(power, half);
        let mut waves = logs.clone();
        self.across(&mut waves);
        let cut = self.cut(&waves);
        let mut over = logs.clone();
        let mut line = Vec::new();
        for _ in 0..ROUNDS {
            line.clone_from(&over);
            self.across(&mut line);
            for (t, w) in line.iter_mut().enumerate() {
                // By degrees, so that the line does not ring.
                let far = t as f32 / cut;
                *w *= if far < 1.0 {
                    0.5 * (1.0 + LEFT + (1.0 - LEFT) * (std::f32::consts::PI * far).cos())
                } else {
                    0.0
                };
            }
            self.across(&mut line);
            let mut most = 0.0f32;
            for ((over, line), log) in over.iter_mut().zip(&line).zip(&logs) {
                most = most.max(log - line);
                *over = log.max(*line);
            }
            if most < OUT {
                break;
            }
        }
        // Where there is nothing to hold it, such as under the lowest partial, it may have
        // swung up higher than anything there is.
        let top = logs.iter().fold(f32::MIN, |m, &l| m.max(l));
        line.iter_mut().for_each(|l| *l = l.min(top));
        line
    }

    /// How loud it is at `half` + 1 places from 0 to half the rate, in nepers: the loudest there
    /// is about each, or between two where there are fewer.
    fn logs(&self, power: &[f32], half: usize) -> Vec<f32> {
        let last = power.len() - 1;
        let top = power.iter().fold(1e-20f32, |m, &p| m.max(p));
        let floor = top * (-2.0 * DEEP).exp();
        let log = |p: f32| 0.5 * (p + floor).ln();
        let many = last / half;
        (0..=half)
            .map(|j| {
                if many > 1 {
                    let about =
                        (j * many).saturating_sub(many / 2)..=(j * many + many / 2).min(last);
                    return log(power[about].iter().fold(0.0f32, |m, &p| m.max(p)));
                }
                let x = j as f32 * last as f32 / half as f32;
                let i = (x as usize).min(last - 1);
                let (a, b) = (log(power[i]), log(power[i + 1]));
                a + (x - i as f32) * (b - a)
            })
            .collect()
    }

    /// From a line over half the rate to the waves it is made of, and back again. Twice is
    /// once.
    fn across(&mut self, x: &mut Vec<f32>) {
        let n = self.fft.size();
        let half = n / 2;
        x.resize(n, 0.0);
        for k in 1..half {
            x[n - k] = x[k];
        }
        self.im.fill(0.0);
        self.fft.forward(x, &mut self.im);
        x.truncate(half + 1);
        let by = 1.0 / (n as f32).sqrt();
        x.iter_mut().for_each(|x| *x *= by);
    }

    /// How fine a line may be: up to which of the `waves`.
    fn cut(&self, waves: &[f32]) -> f32 {
        let of = |seconds: f32| (seconds * self.rate) as usize;
        let (from, to) = (of(TURN[0]).max(2), of(TURN[1]).min(waves.len() - 1));
        let best = (from..to).fold(from, |m, t| if waves[t] > waves[m] { t } else { m });
        let size = 2.0 * waves[best] / (self.fft.size() as f32).sqrt();
        match size > VOICED {
            true => FINE * best as f32,
            false => NONE * self.rate,
        }
    }
}
