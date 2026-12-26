//! **Unison**: how the copies of an oscillator are placed about the note, in
//! pitch, from side to side, in loudness and along the table.

use super::params::COPIES;
use crate::synth::fast::exp2;

pub const NAMES: [&str; 6] = [
    "Strewn", "Even", "Close in", "Wide", "Octaves", "Fifths",
];

/// How far each of `n` copies is from the note: a share of the detune, −1 to 1,
/// and whole semitones.
pub fn places(shape: f32, n: usize) -> ([f32; COPIES], [f32; COPIES]) {
    /// What keeps the strewn ones from beating together.
    const OFF: [f32; 16] = [
        0.0, 0.22, -0.18, 0.09, -0.27, 0.13, 0.24, -0.11, 0.17, -0.21, 0.06, 0.26, -0.15, 0.19,
        -0.08, 0.0,
    ];
    let (mut off, mut semis) = ([0.0; COPIES], [0.0; COPIES]);
    let n = n.clamp(1, COPIES);
    if n == 1 {
        return (off, semis);
    }
    let shape = shape.max(0.0).round() as usize;
    let apart = 2.0 / (n - 1) as f32;
    for c in 0..n {
        let even = c as f32 * apart - 1.0;
        let ends = c == 0 || c + 1 == n;
        off[c] = match shape {
            0 if !ends => even + OFF[c] * apart,
            2 => even * even.abs(),
            3 => even.abs().sqrt().copysign(even),
            _ => even,
        };
        let jumps: &[f32] = match shape {
            4 => &[0.0, 12.0, -12.0, 0.0],
            5 => &[0.0, 7.0, 12.0, 0.0],
            _ => &[0.0],
        };
        semis[c] = jumps[c % jumps.len()];
    }
    (off, semis)
}

/// What each copy's pitch is times the note's.
pub fn ratios(off: &[f32; COPIES], semis: &[f32; COPIES], cents: f32) -> [f32; COPIES] {
    std::array::from_fn(|c| exp2(off[c] * cents * (1.0 / 1_200.0) + semis[c] * (1.0 / 12.0)))
}

/// How loud each of `n` is, left and right. Between them they are as loud as
/// one by itself.
pub fn loudness(n: usize, width: f32, blend: f32) -> [[f32; COPIES]; 2] {
    let n = n.clamp(1, COPIES);
    let mut out = [[0.0; COPIES]; 2];
    let gain = |c: usize| match (2 * c + 1).abs_diff(n) <= 1 {
        true => 1.0,
        false => blend,
    };
    let all: f32 = (0..n).map(|c| gain(c) * gain(c)).sum();
    let each = 1.0 / all.max(1e-6).sqrt();
    for c in 0..n {
        let even = match n {
            1 => 0.0,
            _ => 2.0 * c as f32 / (n - 1) as f32 - 1.0,
        };
        // Pairs turn about, so that flat is not left and sharp right.
        let turned = c.min(n - 1 - c) % 2 == 1;
        let pan = width * if turned { -even } else { even };
        out[0][c] = each * gain(c) * (1.0 - pan).max(0.0).sqrt();
        out[1][c] = each * gain(c) * (1.0 + pan).max(0.0).sqrt();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_about_the_note_and_as_loud_as_one() {
        for shape in 0..NAMES.len() {
            for n in 1..=COPIES {
                let (off, _) = places(shape as f32, n);
                assert!(off.iter().all(|x| x.abs() <= 1.0), "{shape} {n}");
                let mean = off[..n].iter().sum::<f32>() / n as f32;
                assert!(mean.abs() < 0.12, "{} of {n}: {mean}", NAMES[shape]);
                assert!(shape > 3 || off[..n].windows(2).all(|w| w[0] < w[1]));
            }
        }
        for n in 1..=COPIES {
            for (width, blend) in [(0.0, 1.0), (1.0, 0.5), (0.7, 0.0)] {
                let sides = loudness(n, width, blend);
                let power = |s: &[f32; COPIES]| s.iter().map(|x| x * x).sum::<f32>();
                let (l, r) = (power(&sides[0]), power(&sides[1]));
                assert!((l + r - 2.0).abs() < 1e-4, "{n}: {l} {r}");
                assert!((l - r).abs() < 0.35, "{n} at {width}: {l} {r}");
            }
        }
    }
}
