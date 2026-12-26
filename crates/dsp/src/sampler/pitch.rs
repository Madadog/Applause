//! **What note a recording is**, for one that does not say.
//!
//! A sound with a pitch is like itself a period later. How unlike is A. de
//! Cheveigné and H. Kawahara's difference function (YIN, *JASA* 111, 2002),
//! and the first lag at which it is as good as nothing is the period. Several
//! places along the recording are asked and the middle answer is taken, so an
//! attack or a noisy end does not decide it.

/// The lowest and the highest looked for, in Hz: a piano's, and a little.
const LOWEST: f32 = 26.0;
const HIGHEST: f32 = 4_500.0;

/// How unlike itself a sound may be and still have a pitch.
const CLEAR: f32 = 0.16;

/// The pitch of `x` at `rate` in Hz, if it has one that most of it agrees on.
pub fn guess(x: &[f32], rate: f32) -> Option<f32> {
    if !rate.is_finite() || rate < 8_000.0 {
        return None;
    }
    let long = ((rate / LOWEST) as usize * 5 / 2).min(x.len());
    if long < (rate / 200.0) as usize * 3 {
        return None;
    }
    let top = x.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    // Along the first two seconds: later than that a note has often gone out
    // of tune, or away.
    let room = (x.len() - long).min((rate * 2.0) as usize);
    let mut found: Vec<f32> = (0..9)
        .map(|k| &x[room * k / 8..][..long])
        .filter(|piece| {
            let loud = piece.iter().fold(0.0f32, |a, x| a.max(x.abs()));
            loud > 1e-4 && loud > top * 0.05
        })
        .filter_map(|piece| of(piece, rate))
        .collect();
    if found.is_empty() {
        return None;
    }
    found.sort_by(f32::total_cmp);
    let middle = found[found.len() / 2];
    let agree = found
        .iter()
        .filter(|f| (*f / middle).log2().abs() < 0.06)
        .count();
    (agree * 2 > found.len()).then_some(middle)
}

/// The key that is, and how many cents to add to a recording of it to put it in
/// tune.
pub fn key(hz: f32) -> (u8, f32) {
    let at = 69.0 + 12.0 * (hz / 440.0).log2();
    let key = at.round().clamp(0.0, 127.0);
    (key as u8, (key - at) * 100.0)
}

/// The pitch of one piece.
fn of(x: &[f32], rate: f32) -> Option<f32> {
    // Which period it is can be told from a quarter of the samples…
    let step = ((rate / 12_000.0) as usize).max(1);
    if step > 1 {
        let few: Vec<f32> = x
            .chunks_exact(step)
            .map(|c| c.iter().sum::<f32>() / step as f32)
            .collect();
        let slow = rate / step as f32;
        // …but not that of a note so high that its period is a few of them.
        let coarse = period(&few, slow / 700.0, slow / LOWEST).map(|p| p * step as f32);
        let high = period(
            &x[..x.len().min((rate * 0.03) as usize)],
            rate / HIGHEST,
            rate / 600.0,
        );
        let about = match (high, coarse) {
            (Some(high), _) => high,
            (None, Some(coarse)) => coarse,
            _ => return None,
        };
        return Some(rate / finer(x, about, step as f32 + 1.0));
    }
    period(x, rate / HIGHEST, rate / LOWEST).map(|p| rate / finer(x, p, 1.5))
}

/// How unlike itself `x` is `lag` later.
fn unlike(x: &[f32], window: usize, lag: usize) -> f32 {
    let later = &x[lag..lag + window];
    x[..window]
        .iter()
        .zip(later)
        .map(|(a, b)| (a - b) * (a - b))
        .sum()
}

/// The bottom of the curve through three points, from the middle one.
fn bottom(a: f32, b: f32, c: f32) -> f32 {
    let bend = a - 2.0 * b + c;
    match bend > 0.0 {
        true => (0.5 * (a - c) / bend).clamp(-1.0, 1.0),
        false => 0.0,
    }
}

/// The first lag between two at which `x` is clearly like itself.
fn period(x: &[f32], shortest: f32, longest: f32) -> Option<f32> {
    let longest = (longest.ceil() as usize + 1).min(x.len() / 2);
    let shortest = (shortest.floor() as usize).max(2);
    if longest <= shortest + 1 {
        return None;
    }
    let window = x.len() - longest - 1;
    let mut sum = 0.0;
    let mut over = vec![1.0f32; longest + 2];
    for lag in 1..=longest + 1 {
        let d = unlike(x, window, lag);
        sum += d;
        over[lag] = if sum > 0.0 { d * lag as f32 / sum } else { 1.0 };
    }
    let depth = |l: usize| {
        let (a, b, c) = (over[l - 1], over[l], over[l + 1]);
        let nudge = bottom(a, b, c);
        (nudge, b - 0.25 * (a - c) * nudge)
    };
    (shortest..longest)
        .find(|&l| over[l] <= over[l - 1] && over[l] <= over[l + 1] && depth(l).1 < CLEAR)
        .map(|l| l as f32 + depth(l).0)
}

/// `about`, more nearly: from as many periods end to end as there is room for,
/// which shares the error out among them.
fn finer(x: &[f32], about: f32, off: f32) -> f32 {
    let mut period = about;
    let mut off = off;
    for many in [1.0, 2.0, 4.0, 8.0, 16.0] {
        let lag = period * many;
        let (from, to) = (
            (lag - off - 1.0).floor().max(1.0) as usize,
            (lag + off + 1.0).ceil() as usize,
        );
        if to + 1 >= x.len() / 2 || from < 2 {
            break;
        }
        let window = x.len() - to - 2;
        let d: Vec<f32> = (from - 1..=to + 1).map(|l| unlike(x, window, l)).collect();
        let Some(best) = (1..d.len() - 1).min_by(|a, b| d[*a].total_cmp(&d[*b])) else {
            break;
        };
        period = ((from - 1 + best) as f32 + bottom(d[best - 1], d[best], d[best + 1])) / many;
        off = 1.5;
    }
    period
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(hz: f32, rate: f32, partials: usize) -> Vec<f32> {
        (0..(rate * 0.6) as usize)
            .map(|i| {
                let t = i as f64 / f64::from(rate);
                let each = (1..=partials)
                    .filter(|k| *k as f32 * hz < rate * 0.45)
                    .map(|k| {
                        let k = k as f64;
                        (std::f64::consts::TAU * f64::from(hz) * k * t + k * k).sin() / k
                    });
                (each.sum::<f64>() * (-2.0 * t).exp() * 0.3) as f32
            })
            .collect()
    }

    #[test]
    fn notes_all_over_the_piano_are_told_to_a_few_cents() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for key in (24..=105u8).step_by(3) {
                for partials in [1, 12] {
                    let hz = 440.0 * ((f32::from(key) - 69.0) / 12.0).exp2();
                    let got = guess(&note(hz, rate, partials), rate);
                    let got = got.unwrap_or_else(|| panic!("{key} at {rate}, {partials}"));
                    let cents = 1200.0 * (got / hz).log2();
                    assert!(
                        cents.abs() < 4.0,
                        "{key} at {rate}, {partials}: {cents} cents"
                    );
                }
            }
        }
    }

    #[test]
    fn noise_and_nothing_have_none() {
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..30_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                seed as f32 / u32::MAX as f32 - 0.5
            })
            .collect();
        assert_eq!(guess(&noise, 48_000.0), None);
        assert_eq!(guess(&vec![0.0; 30_000], 48_000.0), None);
        assert_eq!(guess(&[0.5; 40], 48_000.0), None);
    }

    #[test]
    fn a_note_a_little_flat_is_put_right_by_a_little_up() {
        let (k, cents) = key(440.0 * (-0.2f32 / 12.0).exp2());
        assert_eq!(k, 69);
        assert!((cents - 20.0).abs() < 0.1);
    }
}
