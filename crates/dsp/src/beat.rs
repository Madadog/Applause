//! **How fast a recording goes, and where its beats are.**
//!
//! What is struck stands out of the sound ([`onsets`](crate::sampler::onsets)), and
//! where something is played in time that comes back after every beat. So:
//!
//! 1. how much of a hit there is every few milliseconds, each against what is round it,
//!    so that a soft verse counts as a loud chorus does;
//! 2. how like itself that is one, two, three and four beats later, for every tempo
//!    there might be. Twice a tempo and half of it are about as good, as they are to
//!    somebody tapping along, so the ones that people tap at are preferred;
//! 3. the chain of hits about that far apart that has the most in it (D. Ellis, "Beat
//!    tracking by dynamic programming", 2007), which may drift with the playing;
//! 4. the straight line that is nearest to those, which is the tempo.
//!
//! A tempo that is as near to a whole number as it can be told is that number, and a
//! loop that is as long as so many bars is exactly so long.

use crate::sampler::onsets::{begins, louder, strength, HOP};

/// The slowest and the fastest there is looked for, and what people tap at most.
const SLOWEST: f64 = 50.0;
const FASTEST: f64 = 220.0;
const USUAL: f64 = 115.0;
/// How many beats later it is compared with itself.
const LATER: usize = 4;
/// Less like itself than this, and there is no beat: noise comes to 0.28 by chance.
const LEAST: f64 = 0.35;
/// How much is listened to, in seconds: enough to be sure, and no more to wait for.
pub const LONGEST: f64 = 240.0;

/// The beat of a recording.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub bpm: f64,
    /// The first beat on which something is struck, in seconds. With `bpm` it says where
    /// all the others are.
    pub first: f64,
    /// How far its beats are from where they would be at an even tempo, in seconds: more
    /// than a hundredth or two and it was not played to a click.
    pub drift: f64,
    /// How like itself it is from beat to beat, from 0 to 1.
    pub sure: f64,
}

/// The beat of `x`, at so many samples a second, or nothing where there is none.
pub fn beat(x: &[f32], rate: f32) -> Option<Beat> {
    let a_second = f64::from(rate) / HOP as f64;
    let x = &x[..x.len().min((LONGEST * f64::from(rate)) as usize)];
    if !(rate.is_finite() && rate > 1_000.0) || (x.len() as f64) < 1.5 * f64::from(rate) {
        return None;
    }
    let hits = evened(&strength(x, rate), a_second);
    let (period, sure) = period(&hits, a_second)?;
    let chain = chain(&hits, period);
    if !is_struck(x, &chain, rate) {
        return None;
    }
    let line = line(x, &hits, &chain, rate)?;
    Some(Beat { sure, ..on_the_bass(x, &hits, line, rate) })
}

/// Whether it gets louder at the beats at all. A hum is as like itself as anything.
fn is_struck(x: &[f32], beats: &[usize], rate: f32) -> bool {
    let rises = louder(x, rate);
    let most = x.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let at = |beat: &usize| -> f32 {
        let near = beat.saturating_sub(4)..(beat + 5).min(rises.len());
        rises.get(near).unwrap_or_default().iter().sum()
    };
    // The first may only be where it begins.
    let later = beats.get(1..).unwrap_or_default();
    later.iter().map(at).sum::<f32>() > 0.01 * most * later.len().max(1) as f32
}

/// The mean of `x` over `near` to either side.
fn mean_round(x: &[f32], near: usize) -> Vec<f32> {
    let mut sum = 0.0f64;
    let sums: Vec<f64> = std::iter::once(0.0)
        .chain(x.iter().map(|x| {
            sum += f64::from(*x);
            sum
        }))
        .collect();
    (0..x.len())
        .map(|k| {
            let (a, b) = (k.saturating_sub(near), (k + near + 1).min(x.len()));
            ((sums[b] - sums[a]) / (b - a) as f64) as f32
        })
        .collect()
}

/// What stands out of what is round it, the soft parts brought up to the loud ones.
fn evened(hits: &[f32], a_second: f64) -> Vec<f32> {
    let frames = |seconds: f64| ((seconds * a_second) as usize).max(1);
    let round = mean_round(hits, frames(0.2));
    let out: Vec<f32> = hits.iter().zip(&round).map(|(x, m)| (x - m).max(0.0)).collect();
    let squares: Vec<f32> = out.iter().map(|x| x * x).collect();
    let whole = (squares.iter().sum::<f32>() / squares.len().max(1) as f32).sqrt();
    let level = mean_round(&squares, frames(3.0));
    let out: Vec<f32> = out
        .iter()
        .zip(level)
        .map(|(x, l)| (x / (l.sqrt() + 0.1 * whole + 1e-9)).min(8.0))
        .collect();
    // Nobody plays to the millisecond.
    mean_round(&out, frames(0.008))
}

/// How many frames a beat is, and how sure that is.
fn period(hits: &[f32], a_second: f64) -> Option<(f64, f64)> {
    let mean = hits.iter().sum::<f32>() / hits.len() as f32;
    let z: Vec<f32> = hits.iter().map(|h| h - mean).collect();
    let most = ((LATER as f64 * 60.0 / SLOWEST + 0.1) * a_second) as usize;
    let most = most.min(z.len() * 3 / 4);
    let like = |lag: usize| -> f64 {
        let sum: f32 = z[lag..].iter().zip(&z).map(|(a, b)| a * b).sum();
        f64::from(sum) / (z.len() - lag) as f64
    };
    let own = like(0);
    if own <= 1e-9 {
        return None;
    }
    let like: Vec<f64> = (0..most).map(|lag| like(lag) / own).collect();
    // As like itself as it is there or right beside it.
    let at = |lag: f64| {
        let near = (0.01 * lag).ceil() as usize;
        let lag = lag.round() as usize;
        let all = like.get(lag.saturating_sub(near)..(lag + near + 1))?;
        Some(all.iter().copied().fold(f64::MIN, f64::max))
    };
    let mut best = (0.0, 0.0, f64::MIN);
    let steps = ((FASTEST / SLOWEST).ln() / 0.003) as usize;
    for k in 0..=steps {
        let bpm = SLOWEST * (0.003 * k as f64).exp();
        let period = 60.0 * a_second / bpm;
        let all = (1..=LATER).map_while(|m| at(period * m as f64));
        let (n, sum) = all.fold((0.0, 0.0), |(n, sum), x| (n + 1.0, sum + x));
        if n == 0.0 {
            continue;
        }
        let sure = sum / n;
        let far = (bpm / USUAL).log2() / 0.9;
        let score = sure.max(0.0).powi(2) * (-0.5 * far * far).exp();
        if score > best.2 {
            best = (period, sure, score);
        }
    }
    (best.1 >= LEAST).then_some((best.0, best.1))
}

/// The hits about `period` apart that have the most in them together.
fn chain(hits: &[f32], period: f64) -> Vec<usize> {
    /// How much worse it is for a beat to come early or late.
    const TIGHT: f64 = 400.0;
    let (near, far) = ((period * 0.6) as usize, (period * 1.6) as usize);
    let cost: Vec<f64> = (near..=far)
        .map(|d| {
            let off = (d as f64 / period).ln();
            TIGHT * off * off
        })
        .collect();
    let mut sum = vec![0.0f64; hits.len()];
    let mut from = vec![usize::MAX; hits.len()];
    for k in 0..hits.len() {
        let mut best = (0.0, usize::MAX);
        for (d, cost) in (near..=far).zip(&cost) {
            let Some(at) = k.checked_sub(d) else { break };
            let score = sum[at] - cost;
            if score > best.0 {
                best = (score, at);
            }
        }
        sum[k] = f64::from(hits[k]) + best.0;
        from[k] = best.1;
    }
    let last = hits.len().saturating_sub(period as usize)..hits.len();
    let Some(mut at) = last.max_by(|a, b| sum[*a].total_cmp(&sum[*b])) else {
        return Vec::new();
    };
    let mut out = vec![at];
    while from[at] != usize::MAX {
        at = from[at];
        out.push(at);
    }
    out.reverse();
    out
}

/// The same beat, or half a beat later or sooner if the bass drum is there: what is
/// between two beats can be as loud as they are, and a snare drum louder. Where the two
/// are alike it is the one that it all begins on.
fn on_the_bass(x: &[f32], hits: &[f32], beat: Beat, rate: f32) -> Beat {
    let keep = (-std::f32::consts::TAU * 110.0 / rate).exp();
    let mut kept = [0.0f32; 3];
    let low: Vec<f32> = x
        .iter()
        .map(|x| kept.iter_mut().fold(*x, |x, k| {
            *k = x + (*k - x) * keep;
            *k
        }))
        .collect();
    let rises = louder(&low, rate);
    let each = 60.0 / beat.bpm;
    let sum = |from: f64| -> f64 {
        let at = |n: usize| (from + n as f64 * each) * f64::from(rate) / HOP as f64;
        // A low sound takes a while to be there.
        let near = |at: f64| (at - 4.0).max(0.0) as usize..(at + 0.03 * f64::from(rate) / HOP as f64) as usize;
        let most = |range: std::ops::Range<usize>| -> Option<f64> {
            let range = range.start..range.end.min(rises.len());
            (!range.is_empty()).then(|| rises[range].iter().map(|r| f64::from(*r)).sum())
        };
        (0..).map_while(|n| most(near(at(n)))).sum()
    };
    let start = beat.first % each;
    let half = (start + 0.5 * each) % each;
    let sooner = beat.first - 0.5 * each;
    let begins = {
        let at = (sooner.max(0.0) * f64::from(rate)) as usize / HOP;
        let near = hits.get(at.saturating_sub(3)..(at + 8).min(hits.len())).unwrap_or_default();
        sooner > -0.02 && near.iter().any(|h| *h > 1.0)
    };
    if sum(half) <= if begins { 0.7 } else { 1.4 } * sum(start) {
        return beat;
    }
    // Nothing is struck before the recording begins.
    let first = if sooner > -0.02 { sooner.max(0.0) } else { beat.first + 0.5 * each };
    Beat { first, ..beat }
}

/// The even beat nearest to those of `chain`.
fn line(x: &[f32], hits: &[f32], chain: &[usize], rate: f32) -> Option<Beat> {
    let mut strong: Vec<f32> = chain.iter().map(|k| hits[*k]).collect();
    strong.sort_by(f32::total_cmp);
    let middle = *strong.get(strong.len() / 2)?;
    // Only where something is struck: between those the chain goes by itself.
    let struck = |k: usize| hits[k] > 0.35 * middle.max(0.3);
    let beats: Vec<(f64, f64)> = chain
        .iter()
        .enumerate()
        .filter(|(_, k)| struck(**k))
        .map(|(n, k)| {
            let at = begins(x, *k * HOP, rate) as f64;
            (n as f64, at / f64::from(rate))
        })
        .collect();
    if beats.len() < 3 {
        return None;
    }
    // Fitted, and again without those that are out of place.
    let mut all = beats.clone();
    let (mut first, mut each, mut drift) = (0.0, 0.0, 0.0);
    for _ in 0..4 {
        let n = all.len() as f64;
        let (a, b) = all.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / n, s.1 + p.1 / n));
        let (xy, xx) = all.iter().fold((0.0, 0.0), |s, p| {
            (s.0 + (p.0 - a) * (p.1 - b), s.1 + (p.0 - a) * (p.0 - a))
        });
        each = xy / xx.max(1e-9);
        first = b - each * a;
        let off = |p: &(f64, f64)| (p.1 - first - each * p.0).abs();
        let mut offs: Vec<f64> = all.iter().map(off).collect();
        offs.sort_by(f64::total_cmp);
        drift = offs[offs.len() / 2] * 1.48;
        let limit = (3.0 * drift).max(0.004);
        let kept: Vec<_> = all.iter().filter(|p| off(p) <= limit).copied().collect();
        if kept.len() == all.len() || kept.len() < 3 {
            break;
        }
        all = kept;
    }
    if each <= 0.0 {
        return None;
    }
    let mut bpm = 60.0 / each;
    // How far the line can be tilted by what its beats are off it.
    let long = beats.len() as f64;
    let unsure = (2.0 * drift.max(0.001) * (12.0 / (long * long * long)).sqrt() / each).min(0.003);
    let seconds = x.len() as f64 / f64::from(rate);
    let bars = seconds / each / 4.0;
    let loops = bars.round() >= 1.0 && (bars / bars.round() - 1.0).abs() < (2.0 * unsure).max(0.001);
    let whole = (2.0 * bpm).round() / 2.0;
    if loops {
        bpm = 240.0 * bars.round() / seconds;
    }
    if (bpm / whole - 1.0).abs() < if loops { 1e-4 } else { unsure.max(2e-4) } {
        bpm = whole;
    }
    // The first that is struck, on the line, which goes through the middle of them.
    let (n, _) = beats[0];
    let middle = all.iter().map(|p| p.0).sum::<f64>() / all.len() as f64;
    let first = first + each * middle + (n - middle) * 60.0 / bpm;
    Some(Beat {
        bpm,
        first: first.max(0.0),
        drift,
        sure: 0.0,
    })
}
