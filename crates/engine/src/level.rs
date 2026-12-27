//! **How loud a signal is**, measured on the audio thread for a meter to draw.
//!
//! Two readings per channel, because a meter that shows one of them lies about
//! the other:
//!
//! - **Peak** — the largest sample since the last read. It is what clips, and
//!   it is the only thing that sees a snare hit or a pluck: a transient a few
//!   milliseconds long is gone before any average has moved.
//! - **RMS** — a running average of the signal's power with a 300 ms time
//!   constant, which moves the way loudness *feels* and is what a level is set
//!   by. Kept here rather than worked out by the reader from the peaks, because
//!   a reader sampling at frame rate sees one number per 16 ms and an average
//!   of those is an average of the loudest sample in each, not of the signal.
//!
//! Per channel, up to two: everything after a track's instrument or clips is
//! stereo, and an armed track's input is one channel or a pair — so a meter
//! can draw what is actually there rather than inventing a stereo image for a
//! mono microphone.

/// How fast [`Level`]'s RMS follows the signal: the classic VU integration
/// time, slow enough to read and quick enough to follow a phrase.
pub const RMS_TAU: f32 = 0.3;

/// The per-sample step of a one-pole average with time constant [`RMS_TAU`].
pub fn rms_coef(sample_rate: f32) -> f32 {
    if !(sample_rate.is_finite() && sample_rate > 0.0) {
        return 1.0;
    }
    1.0 - (-1.0 / (RMS_TAU * sample_rate)).exp()
}

/// One signal's level as the audio thread accumulates it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    /// Largest absolute sample since it was last published, per channel.
    pub peak: [f32; 2],
    /// Running mean square, per channel. Not reset by publishing: it is an
    /// average over time, not over the gap between two reads.
    pub ms: [f32; 2],
    /// How many channels carry signal: 2 for a mix, 1 or 2 for an input, and 0
    /// for an input nothing is capturing.
    pub channels: u8,
}

impl Level {
    /// Take one sample on channel `ch` (0 or 1).
    #[inline]
    pub fn push(&mut self, ch: usize, x: f32, coef: f32) {
        let a = x.abs();
        if a > self.peak[ch] {
            self.peak[ch] = a;
        }
        self.ms[ch] += (x * x - self.ms[ch]) * coef;
    }

    /// Take one stereo frame.
    #[inline]
    pub fn push_pair(&mut self, l: f32, r: f32, coef: f32) {
        self.push(0, l, coef);
        self.push(1, r, coef);
    }

    /// Take a stretch of both channels: what [`push_pair`](Self::push_pair)
    /// does for each of them in turn, but for the last digit of the average.
    ///
    /// An average that waits for its last sample at every sample is one
    /// sample at a time whatever the processor could do. This keeps eight,
    /// each of every eighth sample, and puts them together at the end by how
    /// long ago each was.
    pub fn push_block(&mut self, l: &[f32], r: &[f32], coef: f32) {
        let keep = 1.0 - f64::from(coef);
        let eighth = keep.powi(8) as f32;
        for (ch, x) in [l, r].into_iter().enumerate() {
            let (eights, rest) = x.as_chunks::<8>();
            let mut tops = [0.0f32; 8];
            let mut sums = [0.0f32; 8];
            for x in eights {
                for k in 0..8 {
                    let a = x[k].abs();
                    tops[k] = if a > tops[k] { a } else { tops[k] };
                    sums[k] = sums[k] * eighth + x[k] * x[k];
                }
            }
            let sum = sums.iter().fold(0.0, |sum, x| sum * keep + f64::from(*x));
            let before = f64::from(self.ms[ch]) * keep.powi(8 * eights.len() as i32);
            self.ms[ch] = (before + sum * f64::from(coef)) as f32;
            self.peak[ch] = tops.into_iter().fold(self.peak[ch], f32::max);
            for x in rest {
                self.push(ch, *x, coef);
            }
        }
    }

    /// The RMS of channel `ch`.
    pub fn rms(&self, ch: usize) -> f32 {
        self.ms[ch].max(0.0).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_steady_sine_settles_at_its_rms_and_its_peak() {
        let sr = 48_000.0;
        let coef = rms_coef(sr);
        let mut level = Level::default();
        // Two seconds: several time constants, so the average has settled.
        for n in 0..96_000 {
            let x = 0.5 * (n as f32 * 440.0 * std::f32::consts::TAU / sr).sin();
            level.push_pair(x, x * 0.5, coef);
        }
        assert!((level.peak[0] - 0.5).abs() < 1e-3);
        assert!(
            (level.rms(0) - 0.5 / 2f32.sqrt()).abs() < 0.01,
            "{}",
            level.rms(0)
        );
        assert!(
            (level.rms(1) - 0.25 / 2f32.sqrt()).abs() < 0.01,
            "channels apart"
        );
    }

    #[test]
    fn a_stretch_at_a_time_reads_what_a_sample_at_a_time_does() {
        let coef = rms_coef(48_000.0);
        let (mut one, mut many) = (Level::default(), Level::default());
        let sound = |n: usize| (n as f32 * 0.13).sin() * (n as f32 * 0.0007).cos();
        let mut from = 0;
        for size in [256, 1, 7, 8, 9, 0, 64, 333, 512]
            .into_iter()
            .cycle()
            .take(900)
        {
            let l: Vec<f32> = (from..from + size).map(sound).collect();
            let r: Vec<f32> = l.iter().map(|x| 0.01 * x - 0.3).collect();
            for (l, r) in l.iter().zip(&r) {
                one.push_pair(*l, *r, coef);
            }
            many.push_block(&l, &r, coef);
            assert_eq!(one.peak, many.peak);
            for (a, b) in one.ms.iter().zip(many.ms) {
                assert!((a - b).abs() <= 2e-5 * a, "{a} {b} after {from}");
            }
            from += size;
        }
        // And one that never changes is read as it is.
        let mut still = Level::default();
        for _ in 0..4_000 {
            still.push_block(&[0.5; 480], &[-0.25; 480], coef);
        }
        assert!((still.rms(0) - 0.5).abs() < 1e-5 && (still.rms(1) - 0.25).abs() < 1e-5);
    }

    #[test]
    fn a_click_reaches_the_peak_and_barely_moves_the_average() {
        // The whole reason for two readings: one sample at full scale.
        let coef = rms_coef(48_000.0);
        let mut level = Level::default();
        level.push(0, 1.0, coef);
        for _ in 0..480 {
            level.push(0, 0.0, coef);
        }
        assert_eq!(level.peak[0], 1.0);
        assert!(level.rms(0) < 0.01, "{}", level.rms(0));
    }
}
