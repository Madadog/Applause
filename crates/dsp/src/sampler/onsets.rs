//! **Where a loop can be cut**: at its hits, or evenly.
//!
//! A hit is where a good deal of the spectrum gets louder at once. The spectrum
//! is taken every few milliseconds, how much louder each part of it got (never
//! how much softer) is added up, and what stands out from its surroundings is a
//! hit (after S. Dixon, "Onset detection revisited", DAFx 2006). A bass drum is
//! only a few parts of a spectrum, however loud, so how much louder the sound as
//! a whole got counts for as much. Then the cut is put where the sound itself
//! begins to rise, which the spectrum is too coarse to say.

use super::map::{Looped, Zone};
use crate::fft::Fft;

const SIZE: usize = 512;
pub(crate) const HOP: usize = 128;

/// The closest two hits can be, in seconds.
const APART: f32 = 0.03;

/// A place to cut, and how sure it is, from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onset {
    pub at: u64,
    pub sure: f32,
}

/// Every hit there might be in `x`, in order.
pub fn onsets(x: &[f32], rate: f32) -> Vec<Onset> {
    if x.len() < SIZE * 2 || !(rate.is_finite() && rate > 1_000.0) {
        return Vec::new();
    }
    let rises = strength(x, rate);
    let near = ((0.1 * rate) as usize / HOP).max(2);
    let apart = ((APART * rate) as usize / HOP).max(1);
    let top = rises.iter().copied().fold(0.0f32, f32::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let mut found: Vec<Onset> = Vec::new();
    for (k, &rise) in rises.iter().enumerate() {
        let around = &rises[k.saturating_sub(apart)..(k + apart + 1).min(rises.len())];
        if rise <= 0.0 || around.iter().any(|r| *r > rise) {
            continue;
        }
        let around = &rises[k.saturating_sub(near)..(k + near + 1).min(rises.len())];
        let mean = around.iter().sum::<f32>() / around.len() as f32;
        let sure = ((rise - 1.3 * mean) / top).clamp(0.0, 1.0);
        if sure < 0.01 {
            continue;
        }
        let at = begins(x, k * HOP, rate);
        // Two frames as high as each other are one hit.
        match found.last_mut() {
            Some(last) if at < last.at + (APART * rate) as u64 => {
                last.sure = last.sure.max(sure);
            }
            _ => found.push(Onset { at, sure }),
        }
    }
    found
}

/// How much of a hit there is in every [`HOP`] samples, from 0 to 1.
pub(crate) fn strength(x: &[f32], rate: f32) -> Vec<f32> {
    both(rises(x), louder(x, rate))
}

/// The two together, each against the most there is of it.
fn both(mut spectrum: Vec<f32>, level: Vec<f32>) -> Vec<f32> {
    let part = |all: &[f32]| 0.5 / all.iter().copied().fold(1e-9f32, f32::max);
    let (a, b) = (part(&spectrum), part(&level));
    for (s, l) in spectrum.iter_mut().zip(&level) {
        *s = *s * a + l * b;
    }
    spectrum
}

/// How much higher the highest of the last while is at each frame than it was
/// at the one before. A while is longer than the slowest swing of a bass, which
/// would otherwise be louder with each of its own waves.
pub(crate) fn louder(x: &[f32], rate: f32) -> Vec<f32> {
    let hops: Vec<f32> = x
        .chunks_exact(HOP)
        .map(|c| c.iter().map(|x| x.abs()).fold(0.0, f32::max))
        .collect();
    let long = ((0.022 * rate) as usize / HOP).max(1);
    let mut last = 0.0;
    (0..hops.len())
        .map(|k| {
            let held = &hops[k.saturating_sub(long)..=k];
            let now = held.iter().copied().fold(0.0, f32::max);
            let rise = (now - last).max(0.0);
            last = now;
            rise
        })
        .collect()
}

/// How much louder each frame's spectrum is than the last one's.
fn rises(x: &[f32]) -> Vec<f32> {
    let window: Vec<f32> = (0..SIZE)
        .map(|i| {
            let w = std::f32::consts::TAU * (i as f32 + 0.5) / SIZE as f32;
            0.5 - 0.5 * w.cos()
        })
        .collect();
    let mut fft = Fft::new(SIZE);
    let (mut re, mut im) = (vec![0.0f32; SIZE], vec![0.0f32; SIZE]);
    // Before the beginning is silence, so what begins at once is a hit.
    let mut last = vec![0.0f32; SIZE / 2];
    // Where the recording stops is not a hit, so no frame looks past there.
    (0..x.len() / HOP)
        .map(|k| {
            // A frame that has only just come to a sample is the one it is in.
            let from = (k * HOP + HOP) as i64 - SIZE as i64;
            for (i, (re, w)) in re.iter_mut().zip(&window).enumerate() {
                let at = from + i as i64;
                let x = usize::try_from(at).ok().and_then(|at| x.get(at));
                *re = x.copied().unwrap_or(0.0) * w;
            }
            im.fill(0.0);
            fft.forward(&mut re, &mut im);
            let mut sum = 0.0;
            for (b, last) in last.iter_mut().enumerate().skip(1) {
                let size = (re[b] * re[b] + im[b] * im[b]).sqrt();
                // Twice as loud counts the same in a loud part and a soft one,
                // down to where nobody would hear it.
                let level = (1.0 + 40.0 * size).ln();
                sum += (level - *last).max(0.0);
                *last = level;
            }
            sum
        })
        .collect()
}

/// Where the sound that is a hit by `about` begins to rise.
pub(crate) fn begins(x: &[f32], about: usize, rate: f32) -> u64 {
    let small = ((rate * 0.000_7) as usize).max(8);
    let from = about.saturating_sub(3 * HOP);
    let to = (about + 2 * HOP).min(x.len());
    let loud: Vec<f32> = x[from..to]
        .chunks(small)
        .map(|c| c.iter().map(|x| x.abs()).fold(0.0, f32::max))
        .collect();
    // The steepest step up…
    let step = |k: usize| loud[k] - loud[..k].iter().rev().take(4).copied().fold(0.0, f32::max);
    let Some(best) = (0..loud.len()).max_by(|a, b| step(*a).total_cmp(&step(*b))) else {
        return about as u64;
    };
    // …and back from there to where it was still quiet.
    let floor = loud[..best]
        .iter()
        .rev()
        .take(4)
        .copied()
        .fold(0.0, f32::max);
    let mark = floor + (loud[best] - floor) * 0.1;
    let first = from + best * small;
    let end = (first + small).min(x.len());
    let mut at = (first..end).find(|i| x[*i].abs() > mark).unwrap_or(first);
    // The nearest place before it, if there is one, where it crosses nothing.
    let near = at.saturating_sub(small);
    while at > near && at > 0 && x[at - 1] * x[at] > 0.0 {
        at -= 1;
    }
    at as u64
}

/// The cuts that are at least as sure as `sensitivity` asks: at 1 all of them,
/// at 0 only the surest.
pub fn cuts(onsets: &[Onset], sensitivity: f32) -> Vec<u64> {
    let need = (1.0 - sensitivity.clamp(0.0, 1.0)).powi(2) * 0.8;
    onsets
        .iter()
        .filter(|o| o.sure >= need)
        .map(|o| o.at)
        .collect()
}

/// `parts` as long as each other, from `from` to `to`.
pub fn evenly(from: u64, to: u64, parts: usize) -> Vec<u64> {
    let long = to.saturating_sub(from);
    (0..parts as u64)
        .map(|n| from + long * n / parts as u64)
        .collect()
}

/// A slice for each cut, to the next one or to `end`, each on a key of its own
/// from `first` up, and otherwise as `like` is. No more than there are keys.
pub fn slices(cuts: &[u64], end: u64, first: u8, like: &Zone) -> Vec<Zone> {
    let mut cuts: Vec<u64> = cuts.iter().copied().filter(|c| *c < end).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let next = cuts.iter().copied().skip(1).chain([end]);
    cuts.iter()
        .zip(next)
        .zip(first..=127)
        .enumerate()
        .map(|(n, ((from, to), key))| Zone {
            id: n as u16,
            root: key,
            low: key,
            high: key,
            follow: 0.0,
            start: *from,
            end: to,
            looped: Looped::Off,
            loop_start: 0,
            loop_end: 0,
            cross: 0,
            whole: true,
            ..like.clone()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hits of noise and of a tone, some of them soft, over a quiet hum.
    fn beat(rate: f32, at: &[(usize, f32)]) -> Vec<f32> {
        let mut seed = 3u32;
        let mut out: Vec<f32> = (0..(rate * 2.0) as usize)
            .map(|i| 0.01 * (i as f32 * 0.02).sin())
            .collect();
        for (n, &(from, loud)) in at.iter().enumerate() {
            for (i, out) in out[from..]
                .iter_mut()
                .take((rate * 0.2) as usize)
                .enumerate()
            {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = seed as f32 / u32::MAX as f32 - 0.5;
                let tone = (i as f32 * 0.06).sin();
                let x = if n % 2 == 0 { tone } else { noise };
                *out += loud * x * (-(i as f32) / (rate * 0.04)).exp();
            }
        }
        out
    }

    #[test]
    fn every_hit_is_found_to_a_millisecond_or_so() {
        for rate in [44_100.0f32, 48_000.0] {
            let at = [
                (0, 0.8),
                (12_000, 0.5),
                (24_010, 0.8),
                (36_333, 0.3),
                (47_000, 0.7),
                (60_001, 0.15),
            ];
            let found = cuts(&onsets(&beat(rate, &at), rate), 0.7);
            assert_eq!(found.len(), at.len(), "{found:?}");
            for (got, (want, _)) in found.iter().zip(at) {
                let off = (*got as f32 - want as f32) / rate * 1000.0;
                assert!(off.abs() < 1.5, "{got} for {want}");
            }
        }
    }

    /// Bass drums that are nothing but a low tone, among hats that are nothing
    /// but noise, some of them while the last still sounds.
    #[test]
    fn a_soft_edged_bass_drum_is_a_hit_like_a_hat() {
        let rate = 48_000.0f32;
        let kicks = [0usize, 24_000, 42_000, 48_000];
        let hats = [12_000usize, 36_000, 60_000];
        let mut seed = 1u32;
        let mut x = vec![0.0f32; 72_000];
        for from in kicks {
            for (i, x) in x[from..].iter_mut().enumerate() {
                let t = i as f32 / rate;
                *x += 0.8 * (std::f32::consts::TAU * 55.0 * t).sin() * (-t * 12.0).exp();
            }
        }
        for from in hats {
            for (i, x) in x[from..].iter_mut().enumerate() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
                *x += 0.25 * noise * (-(i as f32) / rate * 28.0).exp();
            }
        }
        let mut at: Vec<usize> = kicks.into_iter().chain(hats).collect();
        at.sort_unstable();
        let all = onsets(&x, rate);
        let found = cuts(&all, 0.5);
        assert_eq!(found.len(), at.len(), "{all:?}");
        for (got, want) in found.iter().zip(at) {
            assert!(got.abs_diff(want as u64) < 100, "{got} for {want}");
        }
    }

    /// A bass that holds its notes has a hit for each and none within them.
    #[test]
    fn a_held_bass_is_not_cut_at_its_own_waves() {
        let rate = 48_000.0f32;
        let x: Vec<f32> = (0..96_000)
            .map(|i| {
                let (note, i) = (i / 24_000, i % 24_000);
                let hz = [55.0, 65.4, 49.0, 73.4][note];
                let t = i as f32 / rate;
                let edge = (t / 0.003).min(1.0) * ((0.5 - t) / 0.02).min(1.0);
                0.5 * edge * (std::f32::consts::TAU * hz * t).sin()
            })
            .collect();
        let all = onsets(&x, rate);
        assert_eq!(cuts(&all, 0.5).len(), 4, "{all:?}");
    }

    #[test]
    fn asked_for_less_it_finds_less_and_silence_has_none() {
        let x = beat(
            48_000.0,
            &[(4_000, 0.8), (20_000, 0.1), (40_000, 0.8), (70_000, 0.2)],
        );
        let all = onsets(&x, 48_000.0);
        let count = |s: f32| cuts(&all, s).len();
        assert!(count(0.0) <= count(0.5) && count(0.5) <= count(1.0));
        assert!(
            count(1.0) >= 4 && count(0.0) < 4,
            "{} {}",
            count(1.0),
            count(0.0)
        );
        assert!(onsets(&vec![0.0; 48_000], 48_000.0).is_empty());
        assert!(onsets(&[0.1; 20], 48_000.0).is_empty());
    }

    #[test]
    fn slices_meet_and_stop_at_the_last_key() {
        let made = slices(&evenly(100, 900, 8), 900, 36, &Zone::default());
        assert_eq!(made.len(), 8);
        assert!(made
            .windows(2)
            .all(|w| w[0].end == w[1].start && w[0].high + 1 == w[1].low));
        assert_eq!((made[0].start, made[7].end), (100, 900));
        assert_eq!(
            slices(&evenly(0, 10_000, 200), 10_000, 100, &Zone::default()).len(),
            28
        );
    }
}
