//! **How much of each part is in what a recording is taken apart into**: a song is made of
//! parts that are known, and what comes back is held against them.

use applause_dsp_shared as _;

use applause_dsp::unmix::{unmix, PARTS};

const RATE: f32 = 32_000.0;
const SECONDS: f32 = 16.0;

type Sides = [Vec<f32>; 2];

/// A tone with harmonics that fall off, its phase counted along.
fn tone(phase: f32, many: i32) -> f32 {
    (1..=many).map(|k| (phase * k as f32 * std::f32::consts::TAU).sin() / (k * k) as f32).sum()
}

fn made(f: impl FnMut(f32) -> [f32; 2]) -> Sides {
    let n = (RATE * SECONDS) as usize;
    (0..n).map(|i| i as f32 / RATE).map(f).map(|[l, r]| (l, r)).unzip::<f32, f32, Vec<_>, Vec<_>>().into()
}

/// A voice in the middle, drums, a bass and two chords that go round to the sides.
fn parts() -> [Sides; 4] {
    // It wavers, goes on to another note every now and then, and never comes round again.
    const SUNG: [f32; 13] = [220.0, 262.0, 294.0, 0.0, 330.0, 294.0, 392.0, 349.0, 0.0, 440.0, 392.0, 247.0, 330.0];
    let (mut at, mut low) = (0.0f32, 0.0f32);
    let voice = made(|t| {
        let n = (t / 0.61) as usize;
        let note = SUNG[(n * 7 + n / 5) % SUNG.len()] * (1.0 + 0.012 * (t * 34.0).sin());
        at = (at + note / RATE).fract();
        let within = (t / 0.61).fract();
        let s = if note > 0.0 { 0.3 * tone(at, 9) * (within * 12.0).min(1.0) * (1.0 - within).min(0.2) * 5.0 } else { 0.0 };
        [s; 2]
    });
    let mut noise = 1u32;
    let drums = made(|t| {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = (noise >> 8) as f32 / (1 << 23) as f32 - 1.0;
        let (beat, half) = ((t * 2.0).fract() / 2.0, (t * 4.0).fract() / 4.0);
        let kick = (std::f32::consts::TAU * (50.0 * beat + 2.0 * (1.0 - (-30.0 * beat).exp()))).sin() * (-18.0 * beat).exp();
        let snare = if (t * 2.0) as u32 % 2 == 1 { hiss * (-22.0 * beat).exp() } else { 0.0 };
        [0.6 * kick + 0.3 * snare + 0.1 * hiss * (-60.0 * half).exp(); 2]
    });
    let bass = made(|t| {
        let note = [55.0, 65.4, 73.4, 49.0][(t / 2.0) as usize % 4];
        low = (low + note / RATE).fract();
        [0.25 * tone(low, 3) * (1.0 - 0.5 * (t / 2.0).fract()); 2]
    });
    let other = made(|t| {
        let root = [220.0, 261.6, 293.7, 196.0][(t / 2.0) as usize % 4];
        let of = |by: f32| 0.08 * tone((t * root * by).fract(), 6) * (1.0 - 0.6 * (t * 2.0).fract());
        let (l, r) = (of(1.0) + of(1.5), of(1.26) + of(2.0));
        [l + 0.2 * r, r + 0.2 * l]
    });
    [voice, drums, bass, other]
}

/// How much more there is of `part` in `found` than of everything else, in dB.
fn clean(part: &Sides, found: &[Vec<f32>]) -> f32 {
    let all = || (0..2).flat_map(|c| part[c].iter().zip(&found[c]));
    let (its, off) = all().fold((0.0, 1e-9), |(a, b), (p, f)| (a + p * p, b + (p - f) * (p - f)));
    10.0 * (its / off).log10()
}

fn together(parts: &[Sides]) -> Sides {
    std::array::from_fn(|c| (0..parts[0][c].len()).map(|i| parts.iter().map(|p| p[c][i]).sum()).collect())
}

#[test]
fn a_song_comes_apart() {
    let parts = parts();
    let song = together(&parts);
    let sides = [&song[0][..], &song[1][..]];
    let mut told = Vec::new();
    let found = unmix(&sides, RATE, 3, |far| {
        told.push(far);
        true
    });
    let found = found.unwrap();
    // How much better than the song itself is, which has the part in it too.
    for ((name, least), (part, found)) in PARTS.iter().zip([5.0, 5.0, 5.0, 5.0]).zip(parts.iter().zip(&found)) {
        let (before, now) = (clean(part, &song), clean(part, found));
        println!("{name}: {before:.1} dB before, {now:.1} dB now");
        assert!(now > before + least && now > 2.0, "{name}: {before:.1} dB before, {now:.1} dB now");
    }
    // Together they are the song.
    for c in 0..2 {
        for (i, s) in song[c].iter().enumerate() {
            let sum: f32 = found.iter().map(|p| p[c][i]).sum();
            assert!((sum - s).abs() < 1e-5, "{sum} for {s} at {i}");
        }
    }
    assert!(told.windows(2).all(|t| t[0] <= t[1]) && told[0] == 0.0);
}

/// As many threads as there are make no difference to what comes of it.
#[test]
fn one_side_and_one_thread() {
    let song = together(&parts());
    let side = [&song[0][..]];
    let one = unmix(&side, RATE, 1, |_| true).unwrap();
    assert!(one == unmix(&side, RATE, 4, |_| true).unwrap());
    assert!(one.iter().all(|p| p.len() == 1 && p[0].len() == song[0].len()));
}
