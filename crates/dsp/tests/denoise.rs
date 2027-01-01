//! **The noise remover**, measured: how far a noise goes down that it has learned out of
//! the recording itself, and what becomes of the sound that was over it.

use applause_dsp_shared as _;

mod measure;

use applause_dsp::effects::denoise::{learn, size, Noise, NoiseRemover as N, COLUMNS, WIDTH};
use applause_plugin::{BuiltinId, Plugin};
use measure::*;

/// It with this noise learned, and how late it is.
fn remover(noise: &Noise, sets: &[(u32, f32)]) -> (Box<dyn Plugin>, usize) {
    let mut p = applause_dsp::make(BuiltinId::NoiseRemover);
    p.takes_state().unwrap().put_state(Some(&noise.to_bytes()));
    sets.iter().for_each(|&(id, v)| p.set_param(id, v));
    p.prepare(RATE, 512);
    let late = p.latency() as usize;
    (p, late)
}

/// `x` through it, and no later than it went in.
fn through(noise: &Noise, sets: &[(u32, f32)], x: &[f32]) -> Vec<f32> {
    let (mut p, late) = remover(noise, sets);
    let mut l = x.to_vec();
    l.extend(vec![0.0; late]);
    let mut r = l.clone();
    play(&mut *p, &mut l, &mut r);
    l.split_off(late)
}

/// Hiss and a hum under three sung notes with rests between them, and the notes alone.
fn recording() -> (Vec<f32>, Vec<f32>) {
    let n = 48_000 * 8;
    let mut notes = vec![0.0f32; n];
    for (k, hz) in [220.0f32, 277.2, 329.6].into_iter().enumerate() {
        let from = 48_000 * (1 + 2 * k) + 24_000;
        for h in 1..12 {
            for (i, x) in tone(hz * h as f32, 0.2 / h as f32, 48_000).into_iter().enumerate() {
                let edge = (i.min(48_000 - i) as f32 / 960.0).min(1.0);
                notes[from + i] += x * edge;
            }
        }
    }
    let mut all = noise(n, 0.01);
    for h in [1.0, 2.0, 3.0, 5.0] {
        all.iter_mut().zip(tone(50.0 * h, 0.01 / h, n)).for_each(|(a, x)| *a += x);
    }
    all.iter_mut().zip(&notes).for_each(|(a, x)| *a += x);
    (all, notes)
}

/// Where there is a note, and where there is nothing but noise, clear of the edges.
const NOTE: std::ops::Range<usize> = 77_000..115_000;
const REST: std::ops::Range<usize> = 130_000..160_000;

#[test]
fn with_nothing_learned_it_is_only_late() {
    let x = noise(48_000, 0.5);
    let mut p = ready(BuiltinId::NoiseRemover, &[]);
    let late = p.latency() as usize;
    assert_eq!(late, size(RATE));
    let (mut l, mut r) = (x.clone(), vec![0.0; x.len()]);
    play(&mut *p, &mut l, &mut r);
    let worst = (late..x.len()).map(|i| (l[i] - x[i - late]).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-5 && peak(&l[..late]) < 1e-5 && peak(&r) == 0.0, "{worst}");
}

#[test]
fn the_noise_goes_down_as_far_as_is_said_and_the_notes_stay() {
    let (x, notes) = recording();
    let noise = learn(&[x.clone()], RATE).expect("there are rests");
    println!("the noise is at {:.1} dB, and was heard to be at {:.1}", db(rms(&x[REST])), noise.loud());
    assert!((noise.loud() - db(rms(&x[REST]))).abs() < 1.0);
    for most in [6.0, 14.0, 24.0] {
        let y = through(&noise, &[(N::AMOUNT, most)], &x);
        let down = db(rms(&y[REST])) - db(rms(&x[REST]));
        let off: Vec<f32> = y[NOTE].iter().zip(&notes[NOTE]).map(|(y, x)| y - x).collect();
        let was: Vec<f32> = x[NOTE].iter().zip(&notes[NOTE]).map(|(y, x)| y - x).collect();
        let (off, was) = (db(rms(&off)), db(rms(&was)));
        println!("{most}: {down:.1} dB in the rests; under the notes {off:.1} dB, where there was {was:.1}");
        assert!((-most - 0.5..-most + 1.5).contains(&down), "{most}: {down}");
        // What is left of the noise and what was taken from the notes, together.
        assert!(off < was - 0.35 * most.min(14.0), "{off} {was}");
        for h in 1..12 {
            let hz = 220.0 * h as f32;
            let by = db(at(&y[NOTE], hz)) - db(at(&notes[NOTE], hz));
            assert!(by.abs() < 0.5, "{hz} Hz by {by}");
        }
    }
}

#[test]
fn what_is_left_of_the_noise_does_not_chirp() {
    let (x, _) = recording();
    let noise = learn(&[x.clone()], RATE).unwrap();
    // How far the loudest hundredth of all there is at some moment and frequency is over
    // the middle of it: chance peaks that are let through by themselves are what chirps.
    let peaks = |x: &[f32]| {
        let mut fft = applause_dsp::fft::Real::new(1_024);
        let (mut re, mut im) = (vec![0.0; 513], vec![0.0; 513]);
        let mut all = Vec::new();
        for part in x.chunks_exact(1_024) {
            let hann = |k: usize| 0.5 - 0.5 * (std::f32::consts::TAU * k as f32 / 1_024.0).cos();
            let part: Vec<f32> = part.iter().enumerate().map(|(k, x)| x * hann(k)).collect();
            fft.forward(&part, &mut re, &mut im);
            all.extend((40..480).map(|k| re[k] * re[k] + im[k] * im[k]));
        }
        all.sort_by(f32::total_cmp);
        db((all[all.len() * 99 / 100] / all[all.len() / 2]).sqrt())
    };
    let was = peaks(&x[REST]);
    for (smooth, more) in [(0.0, 6.0), (50.0, 1.5), (100.0, 1.0)] {
        let y = through(&noise, &[(N::AMOUNT, 24.0), (N::SMOOTH, smooth)], &x);
        let is = peaks(&y[REST]);
        println!("smooth {smooth}: {is:.1} dB where there was {was:.1}");
        assert!(is < was + more, "{smooth}: {is} {was}");
    }
}

#[test]
fn what_is_taken_and_what_is_left_are_what_came_in() {
    let (x, _) = recording();
    let noise = learn(&[x.clone()], RATE).unwrap();
    let left = through(&noise, &[], &x);
    let taken = through(&noise, &[(N::LISTEN, 1.0)], &x);
    let worst = (4_096..x.len()).map(|i| (left[i] + taken[i] - x[i]).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-5, "{worst}");
}

#[test]
fn a_noise_is_kept_and_is_the_same_at_another_rate_and_only_where_there_is_one() {
    let (x, _) = recording();
    let noise = learn(&[x.clone()], RATE).unwrap();
    assert_eq!(Noise::from_bytes(&noise.to_bytes()), Some(noise.clone()));
    assert_eq!(Noise::from_bytes(b"something else"), None);
    assert_eq!(Noise::from_bytes(&noise.to_bytes()[..9]), None);
    // A sound that never stops has no quiet to learn from, and one that is short too little.
    assert_eq!(learn(&[tone(440.0, 0.3, 200_000)], RATE), None);
    assert_eq!(learn(&[x[..20_000].to_vec()], RATE), None);
    assert_eq!(learn(&[vec![0.0; 200_000]], RATE), None);
    // Twice the rate: the same noise is as loud in each Hz of it.
    let mut p = applause_dsp::make(BuiltinId::NoiseRemover);
    p.takes_state().unwrap().put_state(Some(&noise.to_bytes()));
    p.prepare(96_000.0, 512);
    assert_eq!(p.latency(), 4_096);
    // White noise of as much in each Hz as that has, which is twice the power in all.
    let hiss = self::noise(200_000, 0.01 * std::f32::consts::SQRT_2);
    let (mut l, mut r) = (hiss.clone(), hiss.clone());
    play(&mut *p, &mut l, &mut r);
    let high = |x: &[f32]| (1..40).map(|k| at(&x[100_000..], 300.0 * k as f32).powi(2)).sum::<f32>();
    let by = db((high(&l) / high(&hiss)).sqrt());
    assert!((-16.0..-10.0).contains(&by), "{by}");
}

#[test]
fn it_tells_what_goes_in_and_what_comes_out() {
    let (x, _) = recording();
    let noise = learn(&[x.clone()], RATE).unwrap();
    let (mut p, _) = remover(&noise, &[]);
    let watch = p.watch().unwrap();
    watch.look(true, 0);
    let (mut l, mut r) = (x[REST].to_vec(), x[REST].to_vec());
    play(&mut *p, &mut l, &mut r);
    let (mut seen, mut sums, mut n) = (0, [0.0f32; 2], 0);
    watch.read(&mut seen, |row| {
        assert_eq!(row.len(), WIDTH);
        for side in 0..2 {
            sums[side] += row[side * COLUMNS + COLUMNS - 4];
        }
        n += 1;
    });
    let [into, out] = sums.map(|s| s / n as f32);
    // White noise of a hundredth either way, spread over half the rate.
    let each = db(rms(&self::noise(48_000, 0.01))) - 10.0 * 24_000f32.log10();
    assert!((into - each).abs() < 1.5, "{into} {each}");
    assert!((-15.0..-10.0).contains(&(out - into)), "{out} {into}");
}

#[test]
fn it_costs_little() {
    let (x, _) = recording();
    let noise = learn(&[x.clone()], RATE).unwrap();
    let (mut p, _) = remover(&noise, &[]);
    let (each, slow) = paced(&mut *p, &x[..96_000]);
    println!("{each:.1} ns a sample, {:.2} % of a core", each * 48_000.0 / 1e7);
    let most = if cfg!(debug_assertions) { 2_500.0 } else { 150.0 };
    assert!(each < most * slow, "{each}");
}
