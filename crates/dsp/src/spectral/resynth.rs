//! **Taking a sound apart**: a short pitched sound, as the levels of its
//! harmonics at up to [`MOMENTS`] moments through it, which a layer then plays
//! like any other spectrum.
//!
//! The pitch is found once for the whole sound, by the difference function of
//! A. de Cheveigné and H. Kawahara's YIN ("YIN, a fundamental frequency
//! estimator for speech and music", JASA 111, 2002) on short pieces of it and
//! the middle of what the confident ones say. Then each moment is looked at
//! through a Hann window four periods long, and each harmonic's level is the
//! highest peak within a third of a harmonic of where it should be, its top
//! found between bins by a parabola through the three around it: the
//! harmonic half of X. Serra and J. Smith's analysis ("Spectral modeling
//! synthesis", CMJ 14:4, 1990), without the tracks, since a pitch is assumed.
//!
//! What is kept is levels, not the sound: the noise in it is lost (breath puts
//! some back), and so is anything that is not a harmonic. A layer plays it at
//! any pitch with its resonances where they were, and through in time or
//! held at a place.

use super::draw::{Sound, FLOOR_DB, HEARD, MOMENTS};
use crate::fft::Fft;

/// The longest sound looked at: anything after is left.
pub const LONGEST: f32 = 6.0;

/// The levels of `samples`' harmonics, or nothing if it has no pitch or no
/// sound.
pub fn analyse(samples: &[f32], rate: f32) -> Option<Sound> {
    let samples = &samples[..samples.len().min((LONGEST * rate) as usize)];
    let pitch = pitch_of(samples, rate)?;
    let period = rate / pitch;
    let size = ((4.0 * period).max(256.0) as usize)
        .next_power_of_two()
        .min(16_384);
    if samples.len() < size / 2 {
        return None;
    }
    let window: Vec<f32> = (0..size)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos())
        .collect();
    let gain = 2.0 / window.iter().sum::<f32>();
    let moments = (samples.len() / (size / 4)).clamp(1, MOMENTS);
    let step = (samples.len() - size / 2) as f32 / moments.max(2) as f32;
    let partials = ((0.45 * rate / pitch) as usize).clamp(1, HEARD);
    let mut fft = Fft::new(size);
    let (mut re, mut im) = (vec![0.0; size], vec![0.0; size]);
    let mut levels = Vec::with_capacity(moments * partials);
    let per_bin = size as f32 / rate;
    for m in 0..moments {
        let middle = (size as f32 / 2.0 + m as f32 * step) as isize;
        for (i, (r, w)) in re.iter_mut().zip(&window).enumerate() {
            let at = middle - size as isize / 2 + i as isize;
            *r = samples
                .get(at as usize)
                .filter(|_| at >= 0)
                .copied()
                .unwrap_or(0.0)
                * w;
        }
        im.fill(0.0);
        fft.forward(&mut re, &mut im);
        let mag = |b: usize| (re[b] * re[b] + im[b] * im[b]).sqrt() * gain;
        for k in 1..=partials {
            let at = k as f32 * pitch * per_bin;
            let reach = (pitch * per_bin / 3.0).max(1.0);
            let from = ((at - reach).floor().max(1.0)) as usize;
            let to = ((at + reach).ceil() as usize).min(size / 2 - 2);
            let Some(top) = (from..=to).max_by(|&a, &b| mag(a).total_cmp(&mag(b))) else {
                levels.push(FLOOR_DB - 1.0);
                continue;
            };
            // A parabola through the three in decibels finds the top between.
            let db = |b: usize| 20.0 * mag(b).max(1e-9).log10();
            let (a, b, c) = (db(top - 1), db(top), db(top + 1));
            let bend = a - 2.0 * b + c;
            // Half a bin either way at most: a top at the edge of where it
            // was looked for is no top.
            let off = match bend < 0.0 {
                true => (0.5 * (a - c) / bend).clamp(-0.5, 0.5),
                false => 0.0,
            };
            let peak = b - 0.25 * (a - c) * off;
            levels.push(peak);
        }
    }
    // As loud as a sawtooth of 64 partials, at its loudest moment.
    let want: f32 = (1..=64).map(|k| 1.0 / (k * k) as f32).sum::<f32>().log10() * 10.0;
    let loudest = (0..moments)
        .map(|m| {
            let e: f32 = levels[m * partials..][..partials]
                .iter()
                .map(|db| 10f32.powf(db / 10.0))
                .sum();
            10.0 * e.max(1e-12).log10()
        })
        .fold(f32::MIN, f32::max);
    let lift = want - loudest;
    for l in &mut levels {
        *l = (*l + lift).min(0.0);
    }
    Some(Sound {
        pitch,
        step: step / rate,
        partials,
        levels,
    })
}

/// The sound's pitch: what most of its confident pieces say.
fn pitch_of(samples: &[f32], rate: f32) -> Option<f32> {
    let (low, high) = (40.0, 2000.0);
    let longest = (rate / low) as usize;
    let piece = 2 * longest;
    let shortest = (rate / high) as usize;
    let mut found = Vec::new();
    let mut d = vec![0.0f32; longest + 1];
    let mut norm = vec![1.0f32; longest + 1];
    // Sixteen pieces at most, spread through it.
    let room = samples.len().saturating_sub(piece + longest);
    let pieces = (room / (piece / 2) + 1).min(16);
    for p in 0..pieces {
        let at = match pieces {
            1 => 0,
            _ => room * p / (pieces - 1),
        };
        let x = |i: usize| samples.get(at + i).copied().unwrap_or(0.0);
        let energy: f32 = (0..piece).map(|i| x(i) * x(i)).sum();
        if energy <= 1e-6 * piece as f32 {
            continue;
        }
        for (tau, d) in d.iter_mut().enumerate().skip(1) {
            *d = (0..piece).map(|i| (x(i) - x(i + tau)).powi(2)).sum();
        }
        // The difference over its running mean, and the first dip under a
        // tenth or so after the shortest period.
        let mut sum = 0.0;
        for tau in 1..=longest {
            sum += d[tau];
            norm[tau] = d[tau] * tau as f32 / sum.max(1e-12);
        }
        let Some(tau) =
            (shortest.max(2)..longest).find(|&tau| norm[tau] < 0.15 && norm[tau] <= norm[tau + 1])
        else {
            continue;
        };
        let (a, b, c) = (norm[tau - 1], norm[tau], norm[tau + 1]);
        let bend = a - 2.0 * b + c;
        let shift = if bend > 0.0 {
            0.5 * (a - c) / bend
        } else {
            0.0
        };
        found.push(rate / (tau as f32 + shift));
    }
    if found.is_empty() {
        return None;
    }
    found.sort_by(f32::total_cmp);
    Some(found[found.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_taken_apart_is_its_pitch_and_its_harmonics() {
        let rate = 48_000.0;
        let pitch = 196.0;
        let samples: Vec<f32> = (0..(rate * 0.8) as usize)
            .map(|i| {
                let t = i as f32 / rate;
                (1..=20)
                    .map(|k| {
                        let a = if k == 3 { 0.0 } else { 0.3 / k as f32 };
                        a * (std::f32::consts::TAU * pitch * k as f32 * t + k as f32).sin()
                    })
                    .sum::<f32>()
                    * (-t).exp()
            })
            .collect();
        let s = analyse(&samples, rate).unwrap();
        assert!((s.pitch / pitch - 1.0).abs() < 0.003, "{}", s.pitch);
        let first = &s.levels[s.partials * 4..][..s.partials];
        for k in [2usize, 4, 5, 8, 12] {
            let said = first[k - 1] - first[0];
            let was = -20.0 * (k as f32).log10();
            assert!((said - was).abs() < 1.0, "{k}: {said} {was}");
        }
        assert!(
            first[2] - first[0] < -40.0,
            "the missing third: {}",
            first[2]
        );
        // And it fades as the sound did.
        let last = &s.levels[s.partials * (s.moments() - 1)..];
        assert!(last[0] < first[0] - 3.0);
        assert!(analyse(&vec![0.0; 48_000], rate).is_none());
    }
}
