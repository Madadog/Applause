//! [`Spectral`]: [`applause_dsp::parts::stretch`] for the length, and a read at another
//! speed for the pitch.

use std::f64::consts::PI;

use applause_dsp::parts::stretch::stretched;

use crate::{TimeStretcher, Warp};

/// Pitch-preserving time-stretch in which hits stay sharp and in place, chords steady
/// and stereo as wide as it was, plus a windowed-sinc resample for pitch.
///
/// Its output is exactly `stretch` times as long as what goes in, to the nearest
/// sample.
pub struct Spectral;

impl TimeStretcher for Spectral {
    fn name(&self) -> &'static str {
        "Spectral"
    }

    fn render(&self, src: &[f32], warp: Warp, sr: f32) -> Vec<f32> {
        self.render_all(&[src], warp, sr).remove(0)
    }

    fn render_all(&self, channels: &[&[f32]], warp: Warp, sr: f32) -> Vec<Vec<f32>> {
        let warp = warp.sanitized();
        let had = channels.iter().map(|c| c.len()).max().unwrap_or(0) as f64;
        let long = (had * warp.stretch).round() as usize;
        // To raise the pitch is to read faster, of something that has been made longer by
        // as much. Which of the two is first does not matter to the ear; it is done in
        // the order that leaves the fewest samples to stretch.
        let speed = 2f64.powf(warp.pitch_semitones / 12.0);
        if speed == 1.0 {
            stretched(channels, sr, long)
        } else if speed > 1.0 {
            let short = (had / speed).round() as usize;
            let read: Vec<Vec<f32>> = channels.iter().map(|c| at_speed(c, speed, short)).collect();
            stretched(&slices(&read), sr, long)
        } else {
            let made = stretched(channels, sr, (long as f64 * speed).round() as usize);
            made.iter().map(|c| at_speed(c, speed, long)).collect()
        }
    }
}

fn slices(channels: &[Vec<f32>]) -> Vec<&[f32]> {
    channels.iter().map(|c| &c[..]).collect()
}

/// Zero crossings of the sinc to either side.
const HALF: f64 = 24.0;
/// Kaiser's β, for 90 dB.
const BETA: f64 = 9.0;
/// Where it lets through half, in parts of the highest frequency there is room for.
const CUT: f64 = 0.96;
/// Places between two samples that the filter is worked out for.
const PHASES: usize = 512;

/// `long` samples of `src` read at `speed`, with nothing left above what there is room
/// for at that speed.
fn at_speed(src: &[f32], speed: f64, long: usize) -> Vec<f32> {
    let cut = CUT / speed.max(1.0);
    let half = ((HALF * speed.max(1.0)).ceil() as usize).next_multiple_of(4);
    let taps = 2 * half;
    let rows: Vec<f32> = (0..=PHASES)
        .flat_map(|p| row(p as f64 / PHASES as f64, half, cut))
        .collect();
    let silence = vec![0.0; half];
    // Further on by `half`, so that there is something before the first sample.
    let src = [&silence, src, &silence, &[0.0; 2]].concat();
    (0..long)
        .map(|j| {
            let at = j as f64 * speed;
            let phase = at.fract() * PHASES as f64;
            let (p, between) = (phase as usize, phase.fract() as f32);
            let Some(x) = src.get(at as usize + 1..at as usize + 1 + taps) else {
                return 0.0;
            };
            let near = &rows[p * taps..][..taps];
            let next = &rows[(p + 1) * taps..][..taps];
            let mut sums = [0.0f32; 8];
            for ((x, a), b) in
                (x.chunks_exact(8).zip(near.chunks_exact(8))).zip(next.chunks_exact(8))
            {
                for k in 0..8 {
                    sums[k] += x[k] * (a[k] + between * (b[k] - a[k]));
                }
            }
            sums.iter().sum()
        })
        .collect()
}

/// The filter for a place `part` of the way from one sample to the next: `half` samples
/// before the later of them and `half` from it on.
fn row(part: f64, half: usize, cut: f64) -> Vec<f32> {
    let bessel = |x: f64| {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..40 {
            term *= (x / (2.0 * f64::from(k))).powi(2);
            sum += term;
        }
        sum
    };
    let tap = |t: usize| {
        let x = t as f64 + 1.0 - half as f64 - part;
        let sinc = if x == 0.0 {
            1.0
        } else {
            (PI * cut * x).sin() / (PI * cut * x)
        };
        let edge = (1.0 - (x / half as f64).powi(2)).max(0.0);
        sinc * bessel(BETA * edge.sqrt())
    };
    let taps: Vec<f64> = (0..2 * half).map(tap).collect();
    let all: f64 = taps.iter().sum();
    taps.iter().map(|t| (t / all) as f32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: f32 = 48_000.0;

    fn sine(hz: f64, long: usize) -> Vec<f32> {
        (0..long)
            .map(|i| 0.5 * (TAU * hz * i as f64 / f64::from(RATE)).sin() as f32)
            .collect()
    }

    /// How loud a sine at `hz` is in the middle of `x`.
    fn level(x: &[f32], hz: f64) -> f64 {
        const N: usize = 8192;
        let x = &x[x.len() / 2 - N / 2..][..N];
        let (mut re, mut im) = (0.0, 0.0);
        for (i, x) in x.iter().enumerate() {
            let window = 0.5 - 0.5 * (TAU * i as f64 / N as f64).cos();
            let turn = TAU * hz * i as f64 / f64::from(RATE);
            re += window * f64::from(*x) * turn.cos();
            im += window * f64::from(*x) * turn.sin();
        }
        re.hypot(im) * 4.0 / N as f64
    }

    fn warp(stretch: f64, pitch_semitones: f64) -> Warp {
        Warp {
            stretch,
            pitch_semitones,
        }
    }

    #[test]
    fn a_warp_that_does_nothing_changes_nothing() {
        let x = sine(440.0, 9_600);
        assert_eq!(Spectral.render(&x, Warp::IDENTITY, RATE), x);
    }

    #[test]
    fn length_and_pitch_go_their_own_ways() {
        let x = sine(440.0, 48_000);
        for (stretch, pitch) in [
            (1.0, 12.0),
            (1.0, -12.0),
            (1.5, 0.0),
            (2.0, 7.0),
            (0.6, -5.0),
            (0.5, 12.0),
            (1.0, 0.1),
        ] {
            let out = Spectral.render(&x, warp(stretch, pitch), RATE);
            assert_eq!(out.len(), (48_000.0 * stretch).round() as usize);
            let hz = 440.0 * 2f64.powf(pitch / 12.0);
            let off = 20.0 * (level(&out, hz) / 0.5).log10();
            assert!(off.abs() < 0.2, "{stretch}, {pitch}: {off} dB at {hz} Hz");
        }
    }

    #[test]
    fn what_there_is_no_room_for_any_more_is_not_folded_back() {
        // 15 kHz an octave up would be 30 kHz, which at this rate would be heard at 18.
        let out = Spectral.render(&sine(15_000.0, 48_000), warp(1.0, 12.0), RATE);
        let loudest = out[4_000..44_000]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(loudest < 5e-4, "{loudest}");
    }

    #[test]
    fn channels_are_rendered_together() {
        let l = sine(330.0, 30_000);
        let r: Vec<f32> = l.iter().map(|x| -0.5 * x).collect();
        for warp in [warp(1.3, 0.0), warp(1.0, 4.0), warp(0.8, -4.0)] {
            let out = Spectral.render_all(&[&l, &r], warp, RATE);
            assert_eq!(out.len(), 2);
            for (l, r) in out[0].iter().zip(&out[1]) {
                assert!((r + 0.5 * l).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn nothing_and_next_to_nothing_can_be_warped() {
        for long in [0, 1, 2, 100] {
            for warp in [warp(10.0, 24.0), warp(0.1, -24.0), warp(3.0, -24.0)] {
                let out = Spectral.render(&vec![0.5; long], warp, RATE);
                assert_eq!(out.len(), (long as f64 * warp.stretch).round() as usize);
                assert!(out.iter().all(|x| x.abs() < 1.0));
            }
        }
    }
}
