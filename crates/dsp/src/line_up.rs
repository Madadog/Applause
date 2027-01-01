//! **One singer's timing put on another's**: where in one recording what is sung in
//! another one is, for a double, a harmony or a second guitar that is to be together with
//! the first.
//!
//! The two are never the same: another pitch, another microphone, another voice. What they
//! have in common is the order of the sounds. So each is heard every few milliseconds as
//! how its loudness is spread over broad bands, too broad to tell a note from another but
//! not an *a* from an *s*; how loud it is; and how much of a beginning there is. Then the
//! way through both at once is looked for on which they are the most alike all along
//! (dynamic time warping), neither running at more than twice the speed of the other.
//!
//! Only the moments that stand out are taken from it, the beginnings of syllables and the
//! ends of phrases: what lies between them goes along, and a held note is not pulled about.

use crate::fft::Real;

/// How often it is listened to, in seconds.
const EVERY: f64 = 0.005;
/// How many bands, and from where to where.
const BANDS: usize = 14;
const LOWEST: f32 = 150.0;
const HIGHEST: f32 = 9_000.0;
/// This far under the loudest, in dB, is silence.
const UNDER: f32 = 45.0;
/// The nearest two moments are to one another, in seconds.
const APART: f64 = 0.08;
/// How unlike what is at a moment may be for the two to be the same sound.
const ALIKE: f32 = 0.55;
/// How much of a beginning is one, of the strongest there usually are.
const BEGINS: f32 = 0.2;
/// The two beginnings of one sound are this near on the way, in frames.
const NEAR: usize = 6;

/// What one recording is like at every moment.
struct Heard {
    /// How its loudness is spread over the bands, of length one, or all nought.
    spread: Vec<[f32; BANDS]>,
    /// How loud it is, from silence at nought to the loudest at one.
    loud: Vec<f32>,
    /// How much of something begins, about one where a syllable does.
    begins: Vec<f32>,
}

fn hear(x: &[f32], rate: f32) -> Heard {
    let size = ((rate * 0.02) as usize).next_power_of_two();
    let mut fft = Real::new(size);
    let window: Vec<f32> = (0..size)
        .map(|i| (std::f32::consts::PI * (i as f32 + 0.5) / size as f32).sin().powi(2))
        .collect();
    let mel = |hz: f32| (1.0 + hz / 700.0).ln();
    let top = HIGHEST.min(rate * 0.45);
    let band = |bin: usize| {
        let hz = bin as f32 * rate / size as f32;
        let at = (mel(hz) - mel(LOWEST)) / (mel(top) - mel(LOWEST)) * BANDS as f32;
        (0.0..BANDS as f32).contains(&at).then_some(at as usize)
    };
    let bins: Vec<Option<usize>> = (0..=size / 2).map(band).collect();
    let frames = (x.len() as f64 / (EVERY * f64::from(rate))) as usize + 1;
    let (mut piece, mut re, mut im) =
        (vec![0.0; size], vec![0.0; size / 2 + 1], vec![0.0; size / 2 + 1]);
    let mut bands = Vec::with_capacity(frames);
    for k in 0..frames {
        // About the moment, half of it before.
        let middle = (k as f64 * EVERY * f64::from(rate)) as i64;
        for (i, (p, w)) in piece.iter_mut().zip(&window).enumerate() {
            let at = middle + i as i64 - size as i64 / 2;
            *p = usize::try_from(at).ok().and_then(|at| x.get(at)).copied().unwrap_or(0.0) * w;
        }
        fft.forward(&piece, &mut re, &mut im);
        let mut of = [0.0f32; BANDS];
        for (bin, band) in bins.iter().enumerate() {
            if let Some(b) = band {
                of[*b] += re[bin] * re[bin] + im[bin] * im[bin];
            }
        }
        bands.push(of);
    }
    let all = |of: &[f32; BANDS]| of.iter().sum::<f32>();
    let most = bands.iter().map(all).fold(1e-20, f32::max);
    let over = |e: f32, under: f32| (10.0 * (e / most).max(1e-12).log10() + under).max(0.0) / under;
    let loud: Vec<f32> = bands.iter().map(|of| over(all(of), UNDER)).collect();
    // A band on its own is much quieter than all of them together.
    let tall: Vec<[f32; BANDS]> = bands.iter().map(|of| of.map(|e| over(e, UNDER + 20.0))).collect();
    let spread = tall
        .iter()
        .map(|of| {
            let mean = of.iter().sum::<f32>() / BANDS as f32;
            let off = of.map(|v| v - mean);
            let long = off.iter().map(|v| v * v).sum::<f32>().sqrt();
            match long > 1e-3 {
                true => off.map(|v| v / long),
                false => [0.0; BANDS],
            }
        })
        .collect();
    let rises = |k: usize| -> f32 {
        let (now, before) = (&tall[(k + 1).min(frames - 1)], &tall[k.saturating_sub(2)]);
        now.iter().zip(before).map(|(a, b)| (a - b).max(0.0)).sum()
    };
    let mut begins: Vec<f32> = (0..frames).map(rises).collect();
    let mut sorted = begins.clone();
    sorted.sort_by(f32::total_cmp);
    let usual = sorted[(frames * 97 / 100).min(frames - 1)].max(1e-6);
    begins.iter_mut().for_each(|b| *b = (*b / usual).min(1.5));
    Heard { spread, loud, begins }
}

/// How unlike the moment `i` of one and `j` of another are.
fn unlike(a: &Heard, i: usize, b: &Heard, j: usize) -> f32 {
    let (la, lb) = (a.loud[i], b.loud[j]);
    if la == 0.0 && lb == 0.0 {
        return 0.02;
    }
    let same: f32 = a.spread[i].iter().zip(&b.spread[j]).map(|(x, y)| x * y).sum();
    0.5 * (1.0 - same) * la.min(lb).min(0.5) * 2.0
        + 0.8 * (la - lb).abs()
        + 0.35 * (a.begins[i] - b.begins[j]).abs()
}

/// How one goes on: so many frames of each, and what that costs over going on together.
const STEPS: [(usize, usize, f32); 3] = [(1, 1, 0.0), (1, 2, 0.08), (2, 1, 0.08)];

/// For each frame of `b`, which one of `a` it goes with, `wide` frames away at most.
fn way(a: &Heard, b: &Heard, wide: usize) -> Vec<usize> {
    let (rows, across) = (b.loud.len(), 2 * wide + 1);
    let end = a.loud.len() as i64;
    // Frame `j` of `b` with frame `j + o - wide` of `a`.
    let other = |j: usize, o: usize| {
        let i = j as i64 + o as i64 - wide as i64;
        (0..end).contains(&i).then_some(i as usize)
    };
    let far = f32::INFINITY;
    let mut sums = vec![vec![far; across]; 3];
    let mut from = vec![0u8; rows * across];
    for j in 0..rows {
        let mut now = std::mem::take(&mut sums[j % 3]);
        for o in 0..across {
            now[o] = far;
            let Some(i) = other(j, o) else { continue };
            let here = unlike(a, i, b, j);
            if j == 0 || i == 0 {
                now[o] = here;
                from[j * across + o] = 255;
                continue;
            }
            for (k, &(di, dj, more)) in STEPS.iter().enumerate() {
                // So many back in each, which is so many back or on across.
                let back = o as i64 + dj as i64 - di as i64;
                if dj > j || di > i || !(0..across as i64).contains(&back) {
                    continue;
                }
                let was = if dj == 1 { &sums[(j + 2) % 3] } else { &sums[(j + 1) % 3] };
                let sum = was[back as usize] + (here + more) * dj as f32;
                if sum < now[o] {
                    now[o] = sum;
                    from[j * across + o] = k as u8;
                }
            }
        }
        sums[j % 3] = now;
    }
    let last = &sums[(rows - 1) % 3];
    let mut o = (0..across).min_by(|x, y| last[*x].total_cmp(&last[*y])).unwrap_or(wide);
    let mut out = vec![0; rows];
    let mut j = rows - 1;
    loop {
        out[j] = other(j, o).unwrap_or(0);
        let k = from[j * across + o];
        if j == 0 || k == 255 {
            for before in 0..j {
                out[before] = (out[j] + before).saturating_sub(j);
            }
            return out;
        }
        let (di, dj, _) = STEPS[usize::from(k)];
        if dj == 2 {
            out[j - 1] = out[j].saturating_sub(di.div_ceil(2));
        }
        o = (o as i64 + dj as i64 - di as i64) as usize;
        j -= dj;
    }
}

/// Where between its neighbours the top of `x` at `k` is, in frames.
fn top(x: &[f32], k: usize) -> f64 {
    let at = |k: usize| f64::from(x.get(k).copied().unwrap_or(0.0));
    if k == 0 {
        return 0.0;
    }
    let (a, b, c) = (at(k - 1), at(k), at(k + 1));
    let bow = a - 2.0 * b + c;
    match bow < -1e-9 {
        true => k as f64 + (0.5 * (a - c) / bow).clamp(-0.5, 0.5),
        false => k as f64,
    }
}

/// The moments of `double`, in seconds, that are to be heard at others for it to be
/// together with `lead`: when, and when to be. Both begin at once and have so many samples
/// a second. What is the same sound in both is looked for `furthest` seconds apart at most.
pub fn line_up(lead: &[f32], double: &[f32], rate: f32, furthest: f64) -> Vec<(f64, f64)> {
    let short = (0.1 * rate) as usize;
    if !(rate.is_finite() && rate > 4_000.0) || lead.len() < short || double.len() < short {
        return Vec::new();
    }
    let (a, b) = (hear(lead, rate), hear(double, rate));
    let way = way(&a, &b, ((furthest / EVERY) as usize).clamp(1, 400));
    // How unlike they are about each moment, on the way.
    let off: Vec<f32> = way.iter().enumerate().map(|(j, i)| unlike(&a, *i, &b, j)).collect();
    let fits = |j: usize| {
        let near = &off[j.saturating_sub(NEAR)..(j + 2 * NEAR).min(off.len())];
        near.iter().sum::<f32>() / (near.len() as f32) < ALIKE
    };
    let tops = |x: &[f32], k: usize| {
        x[k] >= BEGINS && (k == 0 || x[k] > x[k - 1]) && x.get(k + 1).is_none_or(|n| x[k] >= *n)
    };
    // How much it stands out, when, and when to be.
    let mut found: Vec<(f32, f64, f64)> = Vec::new();
    for j in 0..b.loud.len() {
        if tops(&b.begins, j) && fits(j) {
            let about = way[j].saturating_sub(NEAR)..(way[j] + NEAR + 1).min(a.loud.len());
            let its = about.filter(|i| tops(&a.begins, *i));
            if let Some(i) = its.max_by(|x, y| a.begins[*x].total_cmp(&a.begins[*y])) {
                let sure = b.begins[j].min(a.begins[i]);
                found.push((sure, top(&b.begins, j) * EVERY, top(&a.begins, i) * EVERY));
            }
        }
        // The end of a phrase: it was heard for a while, and is not any more.
        let ends = |h: &Heard, k: usize| {
            k > NEAR && h.loud[k] < 0.15 && h.loud[k - 1] >= 0.15 && h.loud[k - NEAR] > 0.15
        };
        if ends(&b, j) {
            let about = way[j].saturating_sub(2 * NEAR)..(way[j] + 2 * NEAR + 1).min(a.loud.len());
            let nearest = about.filter(|i| ends(&a, *i)).min_by_key(|i| i.abs_diff(way[j]));
            if let Some(i) = nearest {
                found.push((0.1, j as f64 * EVERY, i as f64 * EVERY));
            }
        }
    }
    // The ones that stand out the most first, and what is left where it fits between.
    found.sort_by(|x, y| y.0.total_cmp(&x.0));
    let mut kept: Vec<(f64, f64)> = Vec::new();
    for (_, at, to) in found {
        let k = kept.partition_point(|m| m.0 < at);
        let goes = |m: &(f64, f64)| {
            let (long, lasts) = ((at - m.0).abs(), (to - m.1) * (at - m.0).signum());
            long >= APART && lasts > 0.4 * long && lasts < 2.5 * long
        };
        let before = k.checked_sub(1).map(|k| &kept[k]);
        if before.is_none_or(goes) && kept.get(k).is_none_or(goes) {
            kept.insert(k, (at, to));
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// Syllables at so many seconds, each a consonant of noise and a vowel of two
    /// formants, `up` semitones higher, as another voice would have them.
    fn sung(at: &[f64], up: f64, seed: u32) -> Vec<f32> {
        const VOWELS: [[f64; 2]; 5] =
            [[700.0, 1200.0], [300.0, 2300.0], [450.0, 800.0], [500.0, 1800.0], [320.0, 700.0]];
        let long = at.last().unwrap() + 1.0;
        let mut x = vec![0.0f32; (long * f64::from(RATE)) as usize];
        let mut noise = seed;
        for (k, from) in at.iter().enumerate() {
            let vowel = VOWELS[(k * 3 + k / 5) % 5].map(|f| f * (1.0 + up * 0.01));
            let until = at.get(k + 1).map_or(from + 0.5, |next| (next - 0.03).min(from + 0.6));
            let hz = 180.0 * 2f64.powf((up + [0.0, 2.0, 4.0, 2.0, 7.0][k % 5]) / 12.0);
            let begin = (from * f64::from(RATE)) as usize;
            let end = ((until * f64::from(RATE)) as usize).min(x.len());
            for (i, x) in x[begin..end].iter_mut().enumerate() {
                let t = i as f64 / f64::from(RATE);
                let left = until - from - t;
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                if t < 0.05 {
                    let hiss = f64::from(noise) / f64::from(u32::MAX) - 0.5;
                    *x += (0.25 * hiss * (t / 0.005).min(1.0)) as f32;
                } else {
                    let mut v = 0.0;
                    for h in 1..18 {
                        let f = hz * f64::from(h);
                        let near = |form: f64| (-((f - form) / 160.0).powi(2)).exp();
                        let loud = 0.03 + near(vowel[0]) + 0.5 * near(vowel[1]);
                        v += loud * (std::f64::consts::TAU * f * t).sin();
                    }
                    *x += (0.15 * v * ((t - 0.05) / 0.01).min(1.0) * (left / 0.03).min(1.0)) as f32;
                }
            }
        }
        x
    }

    /// Two dozen syllables of uneven lengths, and how far off each of a second singer is.
    fn times() -> (Vec<f64>, Vec<f64>) {
        let mut noise = 7u32;
        let mut chance = || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(noise >> 8) / f64::from(1 << 24)
        };
        let mut at = 0.5;
        let lead: Vec<f64> = (0..24)
            .map(|k| {
                at += 0.26 + 0.3 * chance() + if k % 8 == 7 { 0.7 } else { 0.0 };
                at
            })
            .collect();
        let double = lead.iter().map(|t| t + 0.16 * (chance() - 0.5) + 0.03).collect();
        (lead, double)
    }

    #[test]
    fn what_is_sung_twice_is_found_in_both() {
        let (lead, double) = times();
        for up in [0.0, 4.0, 12.0] {
            let found = line_up(&sung(&lead, 0.0, 1), &sung(&double, up, 99), RATE, 0.5);
            let mut off: Vec<f64> = Vec::new();
            for (l, d) in lead.iter().zip(&double) {
                let near = found.iter().min_by(|a, b| (a.0 - d).abs().total_cmp(&(b.0 - d).abs()));
                let (at, to) = near.copied().unwrap();
                if (at - d).abs() < 0.03 {
                    off.push(((to - at) - (l - d)).abs());
                }
            }
            println!("{up}: {} of {} found, off by {off:.3?}", off.len(), lead.len());
            off.sort_by(f64::total_cmp);
            assert!(off.len() >= 20, "{up}: {found:?}");
            assert!(off[off.len() * 9 / 10] < 0.012, "{up}: {off:?}");
        }
    }

    #[test]
    fn what_is_together_stays_and_nothing_is_found_in_silence() {
        let (lead, _) = times();
        let x = sung(&lead, 0.0, 1);
        let found = line_up(&x, &x, RATE, 0.5);
        assert!(found.len() >= 20 && found.iter().all(|(at, to)| (at - to).abs() < 1e-6));
        assert!(line_up(&vec![0.0; 48_000], &vec![0.0; 48_000], RATE, 0.5).is_empty());
        assert!(line_up(&[], &x, RATE, 0.5).is_empty());
    }
}
