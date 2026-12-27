//! **What a signal is made of**, as a picture wants it: levels along a
//! logarithmic frequency axis, followed over time.
//!
//! Four small parts, each usable alone:
//!
//! - [`Analyser`] — one window of a stereo signal to the power in each bin,
//!   calibrated so a full-scale sine reads 1.0 (0 dB).
//! - [`Scale`] — bins to columns evenly spaced in pitch. Where columns are
//!   narrower than bins (the bass) it draws a smooth curve through them; where
//!   they are wider (the treble) it takes the strongest, so a tone reads its
//!   level wherever it is.
//! - [`Follow`] — a running average, and the peaks it passed.
//! - [`Stereo`] — level, and how alike the two sides are.
//!
//! Everything before the picture is **power**, not dB: averages and shares of
//! a sum mean something in power and nothing in dB.

use crate::fft::Fft;
use crate::parts::wide::{on_path, Eight, Path};

/// Below this is silence: −120 dB.
pub const FLOOR: f32 = 1e-12;

/// Power in dB, silence at −120.
pub fn db(power: f32) -> f32 {
    10.0 * power.max(FLOOR).log10()
}

/// Reads a window of signal as power per frequency.
pub struct Analyser {
    fft: Fft,
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    power: Vec<f32>,
}

impl Analyser {
    /// Over windows of `n` samples, a power of two. Longer tells bass notes
    /// apart and blurs time; 8192 at 48 kHz is 6 Hz a bin and a sixth of a
    /// second.
    pub fn new(n: usize) -> Self {
        // Hann: side lobes that fall away fast, so a loud bass does not
        // raise the treble.
        let window = (0..n)
            .map(|k| {
                let a = std::f64::consts::TAU * k as f64 / n as f64;
                (0.5 - 0.5 * a.cos()) as f32
            })
            .collect();
        Self {
            fft: Fft::new(n),
            window,
            re: vec![0.0; n],
            im: vec![0.0; n],
            power: vec![0.0; n / 2 + 1],
        }
    }

    /// How many samples a window is.
    pub fn size(&self) -> usize {
        self.fft.size()
    }

    /// The power in each bin, zero to half the rate: the mean of the two
    /// sides, so a sound in one of them reads 3 dB less than in both. The last
    /// [`size`](Self::size) samples of `l` and `r`; shorter is silence before.
    pub fn power(&mut self, l: &[f32], r: &[f32]) -> &[f32] {
        let n = self.size();
        for (out, x) in [(&mut self.re, l), (&mut self.im, r)] {
            let x = &x[x.len().saturating_sub(n)..];
            let lead = n - x.len();
            out[..lead].fill(0.0);
            for ((out, x), w) in out[lead..].iter_mut().zip(x).zip(&self.window[lead..]) {
                *out = x * w;
            }
        }
        self.fft.forward(&mut self.re, &mut self.im);
        // Left is the real part and right the imaginary, so what a bin and its
        // mirror hold together is both sides' power, and which is which does
        // not matter to a sum.
        let scale = 4.0 / (n as f32 * n as f32);
        let (re, im, power) = (&self.re[..], &self.im[..], &mut self.power[..]);
        on_path!(
            Path::best(),
            both_sides(re: &[f32], im: &[f32], scale: f32, power: &mut [f32])
        );
        &self.power
    }
}

/// What each bin and its mirror hold together, eight at a time.
#[inline(always)]
fn both_sides<E: Eight>(re: &[f32], im: &[f32], scale: f32, power: &mut [f32]) {
    let n = re.len();
    let one = |k: usize| {
        let m = (n - k) & (n - 1);
        let here = re[k] * re[k] + im[k] * im[k];
        let mirror = re[m] * re[m] + im[m] * im[m];
        (here + mirror) * scale
    };
    let eight = |x: &[f32], at: usize| E::of(x[at..].first_chunk().unwrap());
    let back = |x: &[f32], at: usize| {
        let mut x: [f32; 8] = *x[at..].first_chunk().unwrap();
        x.reverse();
        E::of(&x)
    };
    // The first bin is its own mirror, and so is the last.
    power[0] = one(0);
    let mut k = 1;
    while k + 8 < power.len() {
        let (a, b) = (eight(re, k), eight(im, k));
        let (c, d) = (back(re, n - k - 7), back(im, n - k - 7));
        let sum = (a * a + b * b) + (c * c + d * d);
        (sum * E::all(scale)).put(power[k..].first_chunk_mut().unwrap());
        k += 8;
    }
    for (k, p) in power.iter_mut().enumerate().skip(k) {
        *p = one(k);
    }
}

/// How one column is read from the bins.
#[derive(Clone, Copy, Debug)]
enum Read {
    /// Between bin `.0` and the next, this far along.
    Between(usize, f32),
    /// The strongest of these.
    Most(usize, usize),
}

/// Columns evenly spaced in pitch, from one frequency to another.
#[derive(Clone, Debug)]
pub struct Scale {
    from: f32,
    to: f32,
    reads: Vec<Read>,
    octaves: Vec<f32>,
}

impl Scale {
    /// `columns` from `from` Hz to `to` Hz, for an [`Analyser`] of `n` samples
    /// at `rate`.
    pub fn new(columns: usize, from: f32, to: f32, n: usize, rate: f32) -> Self {
        let columns = columns.max(1);
        let bin = rate / n as f32;
        let last = n / 2;
        let at = |x: f32| from * (to / from).powf(x / columns as f32);
        let reads = (0..columns)
            .map(|c| {
                let (lo, hi) = (at(c as f32) / bin, at(c as f32 + 1.0) / bin);
                let mid = (at(c as f32 + 0.5) / bin).clamp(0.0, last as f32 - 1.0);
                let (a, b) = (lo.ceil() as usize, hi.ceil() as usize);
                // Two bins at least before it is a choice between them.
                match b.min(last) > a + 1 {
                    true => Read::Most(a, b.min(last)),
                    false => Read::Between(mid as usize, mid.fract()),
                }
            })
            .collect();
        let mut scale = Self {
            from,
            to,
            reads,
            octaves: Vec::new(),
        };
        let over = |c: usize| (scale.hz(c as f32) / 1_000.0).log2();
        scale.octaves = (0..columns).map(over).collect();
        scale
    }

    pub fn columns(&self) -> usize {
        self.reads.len()
    }

    /// The frequency at the middle of a column, or between two.
    pub fn hz(&self, column: f32) -> f32 {
        self.from * (self.to / self.from).powf((column + 0.5) / self.reads.len() as f32)
    }

    /// How many octaves over 1 kHz the middle of each column is: what a picture
    /// that is tilted asks for at every point of every curve.
    pub fn octaves(&self) -> &[f32] {
        &self.octaves
    }

    /// Which column a frequency is in, not necessarily one there is.
    pub fn column(&self, hz: f32) -> f32 {
        (hz / self.from).ln() / (self.to / self.from).ln() * self.reads.len() as f32 - 0.5
    }

    /// Power per bin, as power per column.
    pub fn fold(&self, power: &[f32], out: &mut Vec<f32>) {
        out.clear();
        let log = |k: usize| power[k.min(power.len() - 1)].max(FLOOR).ln();
        // The four around it, kept from one column to the next: in the bass
        // many columns fall between the same two bins.
        let mut near = (usize::MAX, [0.0f32; 4]);
        out.extend(self.reads.iter().map(|read| match *read {
            Read::Most(a, b) => power[a..b].iter().copied().fold(0.0, f32::max),
            Read::Between(k, t) => {
                if near.0 != k {
                    near = (
                        k,
                        [log(k.saturating_sub(1)), log(k), log(k + 1), log(k + 2)],
                    );
                }
                curve(near.1, t).exp()
            }
        }));
    }
}

/// Catmull-Rom through the middle two of four points.
fn curve([a, b, c, d]: [f32; 4], t: f32) -> f32 {
    let m = (c - a) * 0.5;
    let n = (d - b) * 0.5;
    let (t2, t3) = (t * t, t * t * t);
    b * (2.0 * t3 - 3.0 * t2 + 1.0)
        + m * (t3 - 2.0 * t2 + t)
        + c * (3.0 * t2 - 2.0 * t3)
        + n * (t3 - t2)
}

/// How long a passed peak stands, and how fast it then falls.
const HOLD: f32 = 1.5;
const FALL_DB: f32 = 18.0;

/// A spectrum over time: its running average, and the highest it has been
/// lately.
#[derive(Clone, Debug, Default)]
pub struct Follow {
    mean: Vec<f32>,
    peak: Vec<f32>,
    since: Vec<f32>,
    /// How many readings a plain mean has had — see [`Follow::average`].
    counted: u32,
}

impl Follow {
    /// Take a reading into a plain mean of every one since this was cleared:
    /// for a stretch that is all there at once, where no part of it is more
    /// recent than another. Its peak is the highest reading.
    pub fn average(&mut self, now: &[f32]) {
        if self.counted == 0 || self.mean.len() != now.len() {
            self.clear();
            self.take(now, 0.0, 0.0);
            self.counted = 1;
            return;
        }
        self.counted += 1;
        let a = 1.0 / self.counted as f32;
        for (k, &x) in now.iter().enumerate() {
            self.mean[k] += (x - self.mean[k]) * a;
            self.peak[k] = self.peak[k].max(x);
        }
    }

    /// Take a reading `dt` seconds after the last, into an average over `tau`
    /// seconds.
    pub fn take(&mut self, now: &[f32], dt: f32, tau: f32) {
        if self.mean.len() != now.len() {
            self.mean = now.to_vec();
            self.peak = now.to_vec();
            self.since = vec![0.0; now.len()];
            return;
        }
        let a = match tau > 0.0 {
            true => 1.0 - (-dt / tau).exp(),
            false => 1.0,
        };
        let fall = 10f32.powf(-FALL_DB * dt / 10.0);
        let was = self.mean.iter_mut().zip(&mut self.peak);
        for (((mean, peak), since), x) in was.zip(&mut self.since).zip(now) {
            *mean += (x - *mean) * a;
            *since = if *mean >= *peak { 0.0 } else { *since + dt };
            let stands = if *since > HOLD { *peak * fall } else { *peak };
            *peak = if stands > *mean { stands } else { *mean };
        }
    }

    /// The average, as power. Empty until something has been taken.
    pub fn mean(&self) -> &[f32] {
        &self.mean
    }

    pub fn peak(&self) -> &[f32] {
        &self.peak
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// How loud a stretch of signal is, and how its two sides relate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stereo {
    /// The largest sample on either side.
    pub peak: f32,
    /// Mean square over both sides.
    pub power: f32,
    /// 1 for the same on both sides, 0 for unrelated, −1 for opposite, which
    /// cancels in mono. Silence is 0.
    pub correlation: f32,
}

impl Stereo {
    pub fn of(l: &[f32], r: &[f32]) -> Self {
        let Sums {
            ll, rr, lr, peak, ..
        } = Sums::of(l, r);
        let n = l.len().min(r.len());
        let both = (ll * rr).sqrt();
        Self {
            peak,
            power: (ll + rr) / (2 * n.max(1)) as f32,
            correlation: match both > FLOOR {
                true => (lr / both).clamp(-1.0, 1.0),
                false => 0.0,
            },
        }
    }

    /// The mean square of the left, the right, their middle and what they
    /// differ by, half each.
    pub fn parts(l: &[f32], r: &[f32]) -> [f32; 4] {
        let s = Sums::of(l, r);
        let n = l.len().min(r.len()).max(1) as f32;
        [s.ll, s.rr, s.middle, s.sides].map(|x| x / n)
    }
}

/// What everything about two sides is worked out from, added up over all of
/// them in one go: pictures ask for this with every frame.
#[derive(Clone, Copy, Debug, Default)]
struct Sums {
    ll: f32,
    rr: f32,
    lr: f32,
    /// Of half what they come to together, and of half of what they differ by.
    middle: f32,
    sides: f32,
    peak: f32,
}

impl Sums {
    fn of(l: &[f32], r: &[f32]) -> Self {
        let mut out = Self::default();
        let sums = &mut out;
        on_path!(Path::best(), add_up(l: &[f32], r: &[f32], sums: &mut Sums));
        out
    }
}

#[inline(always)]
fn add_up<E: Eight>(l: &[f32], r: &[f32], out: &mut Sums) {
    let n = l.len().min(r.len());
    let (l, l_rest) = l[..n].as_chunks::<8>();
    let (r, r_rest) = r[..n].as_chunks::<8>();
    // Two eights by turns, so that neither waits for the other's sum.
    let zero = E::all(0.0);
    let (mut sums, mut peak) = ([[zero; 5]; 2], zero);
    let half = E::all(0.5);
    for (k, (a, b)) in l.iter().zip(r).enumerate() {
        let (a, b) = (E::of(a), E::of(b));
        let (m, s) = (half * (a + b), half * (a - b));
        let to = &mut sums[k % 2];
        for (to, x) in to.iter_mut().zip([a * a, b * b, a * b, m * m, s * s]) {
            *to = *to + x;
        }
        peak = peak.most(a.abs().most(b.abs()));
    }
    let [one, two] = sums;
    let mut all: [f32; 5] =
        std::array::from_fn(|k| (one[k] + two[k]).each().into_iter().sum::<f32>());
    out.peak = peak.each().into_iter().fold(0.0, f32::max);
    for (&a, &b) in l_rest.iter().zip(r_rest) {
        let (m, s) = (0.5 * (a + b), 0.5 * (a - b));
        for (to, x) in all.iter_mut().zip([a * a, b * b, a * b, m * m, s * s]) {
            *to += x;
        }
        out.peak = out.peak.max(a.abs()).max(b.abs());
    }
    [out.ll, out.rr, out.lr, out.middle, out.sides] = all;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: f32 = 48_000.0;

    fn sine(hz: f32, level: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|k| level * (TAU * (hz * k as f32 / RATE).fract()).sin())
            .collect()
    }

    fn columns(l: &[f32], r: &[f32]) -> (Scale, Vec<f32>) {
        let mut a = Analyser::new(8192);
        let scale = Scale::new(300, 20.0, 20_000.0, 8192, RATE);
        let mut out = Vec::new();
        scale.fold(a.power(l, r), &mut out);
        (scale, out)
    }

    #[test]
    fn what_two_sides_come_to_is_what_adding_them_up_one_by_one_says() {
        for n in [0, 1, 7, 8, 9, 100, 4_801] {
            let l = sine(330.0, 0.5, n);
            let r: Vec<f32> = sine(471.0, 0.3, n);
            let mean = |f: &dyn Fn(f64, f64) -> f64| {
                let each = l
                    .iter()
                    .zip(&r)
                    .map(|(l, r)| f(f64::from(*l), f64::from(*r)));
                (each.sum::<f64>() / n.max(1) as f64) as f32
            };
            let [a, b, m, s] = Stereo::parts(&l, &r);
            for (is, want) in [
                (a, mean(&|l, _| l * l)),
                (b, mean(&|_, r| r * r)),
                (m, mean(&|l, r| (0.5 * (l + r)).powi(2))),
                (s, mean(&|l, r| (0.5 * (l - r)).powi(2))),
            ] {
                assert!((is - want).abs() <= 1e-5 * want, "{n}: {is} for {want}");
            }
            let both = Stereo::of(&l, &r);
            let most = l.iter().chain(&r).fold(0.0f32, |m, x| m.max(x.abs()));
            assert_eq!(both.peak, most);
            assert!((both.power - 0.5 * (a + b)).abs() <= 1e-5 * both.power);
            let alike = mean(&|l, r| l * r) / (a * b).sqrt().max(FLOOR);
            assert!((both.correlation - alike).abs() < 1e-5, "{n}");
        }
    }

    #[test]
    fn a_tone_reads_its_level_at_its_pitch_wherever_it_is() {
        for hz in [41.2, 110.0, 440.0, 2_000.0, 9_000.0] {
            let x = sine(hz, 0.5, 8192);
            let (scale, out) = columns(&x, &x);
            let (at, most) = out
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap();
            // A window cannot say exactly where between two bins a tone is:
            // up to 1.4 dB under, never over.
            let off = db(*most) - (-6.02);
            assert!((-1.6..0.3).contains(&off), "{hz} Hz is off by {off} dB");
            // Within half a bin, or the columns' own spacing.
            let away = (scale.hz(at as f32) - hz).abs();
            assert!(away < (0.5 * RATE / 8192.0).max(hz * 0.02), "{hz}: {away}");
        }
    }

    #[test]
    fn one_side_reads_three_decibels_under_both_and_opposites_do_not_cancel() {
        let x = sine(1_000.0, 1.0, 8192);
        let no = vec![0.0; 8192];
        let minus: Vec<f32> = x.iter().map(|x| -x).collect();
        let top = |l: &[f32], r: &[f32]| db(columns(l, r).1.into_iter().fold(0.0, f32::max));
        let both = top(&x, &x);
        assert!((top(&x, &no) - both + 3.01).abs() < 0.05);
        assert!((top(&x, &minus) - both).abs() < 0.05);
    }

    #[test]
    fn the_bass_of_the_scale_is_a_curve_and_silence_is_the_floor() {
        let x = sine(60.0, 0.5, 8192);
        let (_, out) = columns(&x, &x);
        // No step between neighbours: the bins are 6 Hz apart and the columns
        // half a hertz.
        for w in out[..60].windows(2) {
            assert!((db(w[0]) - db(w[1])).abs() < 12.0, "{w:?}");
        }
        let (_, quiet) = columns(&[], &[]);
        assert!(quiet.iter().all(|p| db(*p) <= -119.9));
    }

    #[test]
    fn a_column_and_its_frequency_are_inverses() {
        let s = Scale::new(240, 20.0, 20_000.0, 8192, RATE);
        for c in [0.0, 17.0, 120.5, 239.0] {
            assert!((s.column(s.hz(c)) - c).abs() < 1e-2);
        }
    }

    #[test]
    fn an_average_gets_there_and_a_peak_stands_then_falls() {
        let mut f = Follow::default();
        f.take(&[0.0], 0.02, 0.25);
        for _ in 0..100 {
            f.take(&[1.0], 0.02, 0.25);
        }
        assert!((f.mean()[0] - 1.0).abs() < 1e-3);
        for _ in 0..50 {
            f.take(&[0.0], 0.02, 0.25);
        }
        assert!(f.mean()[0] < 0.03);
        assert!(f.peak()[0] > 0.99, "a second on, the peak stands");
        for _ in 0..100 {
            f.take(&[0.0], 0.02, 0.25);
        }
        assert!(db(f.peak()[0]) < -15.0, "and then comes down");
    }

    #[test]
    fn a_plain_mean_gives_every_reading_the_same_say() {
        let mut f = Follow::default();
        for x in [1.0, 2.0, 6.0] {
            f.average(&[x]);
        }
        assert!((f.mean()[0] - 3.0).abs() < 1e-6);
        assert_eq!(f.peak()[0], 6.0);
    }

    #[test]
    fn correlation_tells_mono_from_wide_from_cancelling() {
        let x = sine(440.0, 0.5, 4800);
        let minus: Vec<f32> = x.iter().map(|x| -x).collect();
        let other = sine(663.0, 0.5, 4800);
        assert!((Stereo::of(&x, &x).correlation - 1.0).abs() < 1e-3);
        assert!((Stereo::of(&x, &minus).correlation + 1.0).abs() < 1e-3);
        assert!(Stereo::of(&x, &other).correlation.abs() < 0.05);
        assert_eq!(Stereo::of(&[0.0; 8], &[0.0; 8]).correlation, 0.0);
        let s = Stereo::of(&x, &x);
        assert!((db(s.power) + 9.03).abs() < 0.1, "{}", db(s.power));
    }

    /// ```text
    /// CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp spectrum -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "a measurement"]
    fn what_a_spectrum_costs() {
        for n in [2048, 4096, 8192, 16384] {
            let mut a = Analyser::new(n);
            let scale = Scale::new(300, 20.0, 20_000.0, n, RATE);
            let x = sine(440.0, 0.5, n);
            let mut out = Vec::new();
            let mut best = [f64::MAX; 2];
            for _ in 0..300 {
                let began = std::time::Instant::now();
                let p = a.power(&x, &x);
                best[0] = best[0].min(began.elapsed().as_secs_f64() * 1e6);
                let began = std::time::Instant::now();
                scale.fold(p, &mut out);
                best[1] = best[1].min(began.elapsed().as_secs_f64() * 1e6);
            }
            println!(
                "{n:>6} points: {:.1} us to transform, {:.1} us to fold",
                best[0], best[1]
            );
        }
    }
}
