//! **What a sound does over time**, written down as numbers: how loud it is, all
//! of it and its lows, mids and highs, how bright, and what pitch it has.
//!
//! A [`Follower`] is given a sound a piece at a time and hands back
//! [`Traces`]: one reading every [`HOP`] seconds, each about the moment it
//! stands for and not late by what it took to measure it. There is nothing here
//! for the audio thread: it is for drawing a curve from a sound that is all
//! there.

use crate::effects::common::{biquad_coeffs, Biquad, FilterMode};
use crate::fft::Real;
use crate::tune::ear::Ear;

/// Seconds from one reading to the next.
pub const HOP: f64 = 0.005;
/// Where the lows end and the mids do, in Hz.
pub const BANDS: [f32; 2] = [150.0, 4_000.0];
/// What is written for silence, in dB.
pub const SILENCE: f32 = -120.0;

/// The loudness is of this many seconds round each moment: two halves of a wave
/// at 50 Hz, so that a bass note is one sound and not a hundred a second.
const LOOK: f64 = 0.02;
/// Brightness and pitch are looked at every so many readings.
const SLOW: usize = 2;
/// How much of the sound its brightness is taken from, in samples up to 48 kHz.
const WINDOW: usize = 2048;
/// Quieter than this, in dB, a sound has no brightness.
const FAINT: f32 = -70.0;
/// The lowest and the highest pitch there is.
const PITCHES: [f32; 2] = [35.0, 1_500.0];
/// Seconds of sound either side of a moment that its pitch is taken from: enough
/// for the lowest.
const EITHER: f64 = 0.032;

/// The readings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Traces {
    /// Seconds from one to the next, exactly. The first is half of it after the
    /// beginning.
    pub hop: f64,
    /// How loud, in dB: everything, and then the lows, the mids and the highs.
    pub loud: [Vec<f32>; 4],
    /// Where the middle of the sound is, in Hz. 0 where there is none.
    pub bright: Vec<f32>,
    /// Its pitch in Hz. 0 where it has none.
    pub pitch: Vec<f32>,
}

impl Traces {
    pub fn len(&self) -> usize {
        self.loud[0].len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Steep enough that a band is mostly by itself: 24 dB an octave.
type Cut = [Biquad; 2];

pub struct Follower {
    rate: f64,
    hop: usize,
    /// What is under the first edge, what is over it, and the two sides of the
    /// second.
    cuts: [Cut; 4],
    /// The bands of the piece at hand, left and right.
    split: [[Vec<f32>; 2]; 4],
    /// Squares added up since the last whole hop, and of how many samples.
    sums: [f64; 4],
    of: usize,
    /// The mean square of each hop.
    power: [Vec<f64>; 4],

    /// Both sides together, from `kept_from` on.
    mono: Vec<f32>,
    kept_from: i64,
    heard: i64,
    fft: Real,
    window: Vec<f32>,
    bright: Vec<f32>,
    ear: Ear,
    pitch: Vec<f32>,
    either: i64,
}

impl Follower {
    pub fn new(rate: f32) -> Self {
        let hop = (f64::from(rate) * HOP).round().max(1.0) as usize;
        let either = (f64::from(rate) * EITHER) as usize;
        let mut ear = Ear::new(rate, either, SLOW * hop);
        ear.set_range(PITCHES[0], PITCHES[1]);
        let points = WINDOW * (rate / 50_000.0).ceil().max(1.0) as usize;
        let points = points.next_power_of_two();
        let turn = std::f32::consts::TAU / points as f32;
        let cut = |mode, hz: f32| {
            let mut one = Biquad::default();
            let hz = hz.min(rate * 0.45);
            one.set(biquad_coeffs(mode, rate, hz, std::f32::consts::FRAC_1_SQRT_2, 0.0));
            [one; 2]
        };
        Self {
            rate: f64::from(rate),
            hop,
            cuts: [
                cut(FilterMode::LowPass, BANDS[0]),
                cut(FilterMode::HighPass, BANDS[0]),
                cut(FilterMode::LowPass, BANDS[1]),
                cut(FilterMode::HighPass, BANDS[1]),
            ],
            split: Default::default(),
            sums: [0.0; 4],
            of: 0,
            power: Default::default(),
            mono: Vec::new(),
            kept_from: 0,
            heard: 0,
            fft: Real::new(points),
            window: (0..points).map(|i| 0.5 - 0.5 * (turn * i as f32).cos()).collect(),
            bright: Vec::new(),
            ear,
            pitch: Vec::new(),
            either: either as i64,
        }
    }

    /// Take in what comes next, as much on the one side as on the other.
    pub fn push(&mut self, l: &[f32], r: &[f32]) {
        let sound = |x: &f32| if x.is_finite() { *x } else { 0.0 };
        let [all, low, mid, high] = &mut self.split;
        for (all, side) in all.iter_mut().zip([l, r]) {
            all.clear();
            all.extend(side.iter().map(sound));
        }
        let [under, over, below, above] = &mut self.cuts;
        let through = |from: &[Vec<f32>; 2], cut: &mut Cut, to: &mut [Vec<f32>; 2]| {
            to.clone_from(from);
            let [l, r] = to;
            Biquad::chain(cut, l, r);
        };
        through(all, under, low);
        let mut rest = Default::default();
        through(all, over, &mut rest);
        through(&rest, below, mid);
        through(&rest, above, high);
        for i in 0..l.len() {
            for (sum, [l, r]) in self.sums.iter_mut().zip(&self.split) {
                let (l, r) = (f64::from(l[i]), f64::from(r[i]));
                *sum += 0.5 * (l * l + r * r);
            }
            self.of += 1;
            if self.of == self.hop {
                self.close_hop();
            }
        }
        let from = self.mono.len();
        let [l, r] = &self.split[0];
        self.mono.extend(l.iter().zip(r).map(|(l, r)| 0.5 * (l + r)));
        self.ear.hear(self.heard, &self.mono[from..]);
        self.heard += (self.mono.len() - from) as i64;
        self.look(false);
    }

    fn close_hop(&mut self) {
        for (sum, power) in self.sums.iter_mut().zip(&mut self.power) {
            power.push(std::mem::take(sum) / self.of as f64);
        }
        self.of = 0;
    }

    /// Brightness and pitch, as far as enough has been heard for them; or as far
    /// as there is anything.
    fn look(&mut self, to_the_end: bool) {
        let step = (SLOW * self.hop) as i64;
        let points = self.window.len() as i64;
        // The ear is a little late as well.
        let ahead = (points / 2).max(2 * self.either);
        loop {
            let at = self.bright.len() as i64 * step + step / 2;
            let enough = match to_the_end {
                true => at < self.heard,
                false => at + ahead <= self.heard,
            };
            if !enough {
                break;
            }
            let bright = self.brightness(at - points / 2);
            self.bright.push(bright);
            let sung = self.ear.listen(at);
            self.pitch.push(if sung.voiced { sung.hz[1] } else { 0.0 });
        }
        let next = self.bright.len() as i64 * step - points;
        // Not every time, or most of what is done is moving it along.
        if next - self.kept_from > 8 * points {
            self.mono.drain(..(next - self.kept_from) as usize);
            self.kept_from = next;
        }
    }

    /// The middle of what is in the window from `from` on, by the logarithm of
    /// the frequency, as it is heard.
    fn brightness(&mut self, from: i64) -> f32 {
        let points = self.window.len();
        let at = |i: usize| {
            let i = from + i as i64 - self.kept_from;
            usize::try_from(i).ok().and_then(|i| self.mono.get(i)).copied()
        };
        let x: Vec<f32> = (0..points).map(|i| at(i).unwrap_or(0.0) * self.window[i]).collect();
        // Half as loud as it was, for the window.
        let power = x.iter().map(|x| x * x).sum::<f32>() / points as f32 * 8.0 / 3.0;
        if decibels(f64::from(power)) < FAINT {
            return 0.0;
        }
        let (mut re, mut im) = (vec![0.0; points / 2 + 1], vec![0.0; points / 2 + 1]);
        self.fft.forward(&x, &mut re, &mut im);
        let hz = self.rate / points as f64;
        let (mut sum, mut all) = (0.0, 0.0);
        for k in 1..points / 2 {
            let f = hz * k as f64;
            if !(30.0..18_000.0).contains(&f) {
                continue;
            }
            // Each octave counts for what is in it.
            let loud = f64::from(re[k].hypot(im[k])) / f.sqrt();
            sum += loud * f.ln();
            all += loud;
        }
        if all > 0.0 {
            (sum / all).exp() as f32
        } else {
            0.0
        }
    }

    /// That was all of it.
    pub fn finish(mut self) -> Traces {
        if self.of > self.hop / 2 {
            self.close_hop();
        }
        // The ear takes nothing for granted after the end.
        let rest = vec![0.0; 2 * self.either as usize + self.hop];
        self.ear.hear(self.heard, &rest);
        self.look(true);
        let many = self.power[0].len();
        let reach = (LOOK / HOP / 2.0).round() as usize;
        let loud = self.power.map(|power| {
            let about = |i: usize| {
                let of = &power[i.saturating_sub(reach)..(i + reach + 1).min(many)];
                decibels(of.iter().sum::<f64>() / of.len() as f64)
            };
            (0..many).map(about).collect()
        });
        let each = |slow: Vec<f32>| {
            let last = slow.len().saturating_sub(1);
            let of = |i: usize| slow.get((i / SLOW).min(last)).copied().unwrap_or(0.0);
            (0..many).map(of).collect()
        };
        Traces {
            hop: self.hop as f64 / self.rate,
            loud,
            bright: each(self.bright),
            pitch: each(self.pitch),
        }
    }
}

fn decibels(power: f64) -> f32 {
    (10.0 * power.max(1e-12).log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn sine(hz: f32, loud: f32, seconds: f32) -> Vec<f32> {
        let step = f64::from(hz / RATE);
        let one = |i: usize| (std::f64::consts::TAU * (step * i as f64).fract()).sin() as f32 * loud;
        (0..(seconds * RATE) as usize).map(one).collect()
    }

    fn follow(x: &[f32]) -> Traces {
        let mut f = Follower::new(RATE);
        // In pieces of no particular size.
        for piece in x.chunks(3_001) {
            f.push(piece, piece);
        }
        f.finish()
    }

    /// The reading `at` seconds in.
    fn read(x: &[f32], at: f64) -> f32 {
        x[(at / HOP) as usize]
    }

    #[test]
    fn a_tone_is_as_loud_as_it_is_and_in_the_band_it_is_in() {
        for (hz, band) in [(60.0, 1), (1_000.0, 2), (9_000.0, 3)] {
            let t = follow(&sine(hz, 0.5, 1.0));
            assert_eq!(t.len(), 200);
            let (all, own) = (read(&t.loud[0], 0.5), read(&t.loud[band], 0.5));
            assert!((all + 9.03).abs() < 0.3, "{hz}: {all}");
            assert!((own - all).abs() < 0.8, "{hz}: {own}");
            for other in (1..4).filter(|b| *b != band) {
                let other = read(&t.loud[other], 0.5);
                assert!(other < all - 18.0, "{hz}: {other}");
            }
        }
    }

    #[test]
    fn a_hit_is_where_it_was_and_silence_is_nothing() {
        let mut x = vec![0.0; 24_000];
        x.extend(sine(200.0, 0.8, 0.1));
        x.extend(vec![0.0; 24_000]);
        let t = follow(&x);
        assert_eq!(read(&t.loud[0], 0.3), SILENCE);
        assert_eq!(read(&t.bright, 0.3), 0.0);
        assert_eq!(read(&t.pitch, 0.3), 0.0);
        let from = t.loud[0].iter().position(|l| *l > -10.0).unwrap() as f64 * HOP;
        let last = t.loud[0].iter().rposition(|l| *l > -10.0).unwrap() as f64 * HOP;
        assert!((from - 0.5).abs() <= 0.012, "{from}");
        assert!((last - 0.6).abs() <= 0.012, "{last}");
    }

    #[test]
    fn what_is_brighter_reads_brighter() {
        let mut x = sine(200.0, 0.3, 0.5);
        x.extend(sine(5_000.0, 0.3, 0.5));
        let t = follow(&x);
        let (dull, bright) = (read(&t.bright, 0.25), read(&t.bright, 0.75));
        assert!((180.0..260.0).contains(&dull), "{dull}");
        assert!((4_000.0..5_500.0).contains(&bright), "{bright}");
    }

    #[test]
    fn a_melody_is_followed_from_a_bass_to_a_whistle() {
        let notes = [41.2, 110.0, 440.0, 1_200.0];
        let mut x = Vec::new();
        for hz in notes {
            // With harmonics, as an instrument has.
            let parts = [sine(hz, 0.3, 0.5), sine(2.0 * hz, 0.15, 0.5), sine(3.0 * hz, 0.1, 0.5)];
            x.extend((0..parts[0].len()).map(|i| parts.iter().map(|p| p[i]).sum::<f32>()));
        }
        let t = follow(&x);
        for (i, hz) in notes.into_iter().enumerate() {
            let heard = read(&t.pitch, 0.5 * i as f64 + 0.3);
            let out = 1200.0 * (heard / hz).log2();
            assert!(out.abs() < 25.0, "{hz}: {heard}");
        }
    }
}
