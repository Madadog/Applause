//! **A hand on the fader**: how loud a voice has to be from one phrase to the next so that
//! all of it is about as loud as the rest of it.
//!
//! Loudness is as the ear has it ([`LoudnessMeter`]), over stretches of four tenths of a
//! second, so that a word is turned up and not a letter. What is far under the rest is a
//! breath or a pause, and goes along with what is about it: nothing is turned up because
//! nobody sings. The line comes out with as few points as it takes, for it is there to be
//! looked at and changed.

use crate::LoudnessMeter;

/// How far apart loudness is read, in seconds, and over how long the meter listens.
const HOP: f64 = 0.05;
const WINDOW: f64 = 0.4;
/// What is so much under the whole is no singing, in decibels.
const QUIET: f32 = 20.0;
/// The line may be off by this much for the sake of fewer points, in decibels.
const NEAR: f32 = 0.4;
/// No hand is faster than this, in decibels a second.
const FASTEST: f32 = 30.0;

/// How to go about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hand {
    /// How much of the way to all alike: 1 is all of it.
    pub much: f32,
    /// The most anything is turned up or down, in decibels.
    pub most: f32,
}

/// The line that does it, in seconds from the beginning and decibels, or `None` where there
/// is nothing to hear. On the whole it makes `l` and `r` neither louder nor softer.
pub fn ridden(l: &[f32], r: &[f32], rate: f32, hand: Hand) -> Option<Vec<(f64, f32)>> {
    let hop = (HOP * f64::from(rate)).round() as usize;
    let mut meter = LoudnessMeter::new();
    meter.prepare(rate);
    let mut loud: Vec<(f64, f32)> = Vec::new();
    // So much of silence after the end that the last of it is in the middle of the window.
    let nothing = vec![0.0; (0.5 * WINDOW * f64::from(rate)) as usize];
    let mut done = 0usize;
    let pieces = l.chunks(hop).zip(r.chunks(hop));
    for (l, r) in pieces.chain(nothing.chunks(hop).map(|n| (n, n))) {
        l.iter().zip(r).for_each(|(l, r)| meter.push(*l, *r));
        done += l.len();
        let middle = done as f64 / f64::from(rate) - 0.5 * WINDOW;
        if middle >= 0.0 {
            loud.push((middle, meter.lufs()));
        }
    }
    let whole = mean(loud.iter().map(|x| x.1).filter(|x| *x > -70.0))?;
    let sung = |x: f32| x > whole - QUIET;
    // Of the singing alone.
    let whole = mean(loud.iter().map(|x| x.1).filter(|x| sung(*x)))?;
    let much = hand.much.clamp(0.0, 1.0);
    let wanted = |x: f32| ((whole - x) * much).clamp(-hand.most, hand.most);
    // Where a phrase begins or ends, part of what the meter hears is the silence beside it.
    // So it goes by the middle of each, or of a word by where that is loudest.
    let edge = (WINDOW / HOP).round() as usize;
    let mut voiced: Vec<(f64, f32)> = Vec::new();
    for phrase in loud.chunk_by(|a, b| sung(a.1) == sung(b.1)).filter(|x| sung(x[0].1)) {
        let loudest = || phrase.iter().max_by(|a, b| a.1.total_cmp(&b.1));
        let middle = phrase.get(edge..phrase.len().saturating_sub(edge)).filter(|m| !m.is_empty());
        match middle {
            Some(middle) => voiced.extend(middle),
            None => voiced.extend(loudest()),
        }
    }
    voiced.iter_mut().for_each(|x| x.1 = wanted(x.1));
    // Between two phrases it goes from the one to the other.
    let mut line: Vec<(f64, f32)> = loud.iter().map(|x| (x.0, between(&voiced, x.0))).collect();
    let step = FASTEST * HOP as f32;
    for k in 1..line.len() {
        line[k].1 = line[k].1.clamp(line[k - 1].1 - step, line[k - 1].1 + step);
    }
    Some(fewer(&line))
}

/// The mean of loudnesses, as power.
fn mean(x: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, n) = x.fold((0.0f64, 0u32), |(s, n), x| (s + 10f64.powf(f64::from(x) / 10.0), n + 1));
    (n > 0).then(|| (10.0 * (sum / f64::from(n)).log10()) as f32)
}

fn between(line: &[(f64, f32)], at: f64) -> f32 {
    let next = line.partition_point(|p| p.0 <= at);
    match (next.checked_sub(1).map(|k| line[k]), line.get(next)) {
        (Some(a), Some(b)) => a.1 + (b.1 - a.1) * ((at - a.0) / (b.0 - a.0)) as f32,
        (Some(only), None) => only.1,
        (None, only) => only.map_or(0.0, |p| p.1),
    }
}

/// The same line with no more points than it takes to be within [`NEAR`] of it.
fn fewer(line: &[(f64, f32)]) -> Vec<(f64, f32)> {
    let mut keep = vec![false; line.len()];
    let Some(last) = line.len().checked_sub(1) else {
        return Vec::new();
    };
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((a, b)) = open.pop() {
        let ends = [line[a], line[b]];
        let off = |k: usize| (line[k].1 - between(&ends, line[k].0)).abs();
        let worst = (a + 1..b).max_by(|i, j| off(*i).total_cmp(&off(*j)));
        if let Some(k) = worst.filter(|k| off(*k) > NEAR) {
            keep[k] = true;
            open.extend([(a, k), (k, b)]);
        }
    }
    line.iter().zip(keep).filter(|(_, keep)| *keep).map(|(p, _)| *p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// A tone for so many seconds at each level, and nothing where that is nothing.
    fn phrases(levels: &[f32]) -> Vec<f32> {
        let one = |(k, level): (usize, &f32)| {
            let level = *level;
            (0..RATE as usize * 2).map(move |j| {
                let t = (k * RATE as usize * 2 + j) as f32 / RATE;
                level * (t * 440.0 * std::f32::consts::TAU).sin()
            })
        };
        levels.iter().enumerate().flat_map(one).collect()
    }

    fn at(line: &[(f64, f32)], at: f64) -> f32 {
        between(line, at)
    }

    #[test]
    fn a_soft_phrase_is_brought_up_to_a_loud_one() {
        let x = phrases(&[0.4, 0.1, 0.0, 0.1, 0.4]);
        let hand = Hand { much: 1.0, most: 20.0 };
        let line = ridden(&x, &x, RATE, hand).unwrap();
        let apart = at(&line, 3.0) - at(&line, 1.0);
        assert!((apart - 12.04).abs() < 0.7, "twelve decibels apart: {apart}");
        // The pause is between two phrases turned up as much, and no more than they are.
        assert!((at(&line, 5.0) - at(&line, 3.0)).abs() < 0.7, "{line:?}");
        assert!(line.len() < 20, "{} points", line.len());
        // Half the way.
        let half = ridden(&x, &x, RATE, Hand { much: 0.5, ..hand }).unwrap();
        let apart = at(&half, 3.0) - at(&half, 1.0);
        assert!((apart - 6.02).abs() < 0.7, "{apart}");
        let little = ridden(&x, &x, RATE, Hand { most: 3.0, ..hand }).unwrap();
        assert!(little.iter().all(|p| p.1.abs() <= 3.0));
    }

    #[test]
    fn what_is_even_is_left_and_silence_is_nothing() {
        let hand = Hand { much: 1.0, most: 12.0 };
        let even = phrases(&[0.2, 0.2]);
        let line = ridden(&even, &even, RATE, hand).unwrap();
        assert!(line.iter().filter(|p| p.0 > 0.2 && p.0 < 3.8).all(|p| p.1.abs() < 0.5), "{line:?}");
        assert!(ridden(&[0.0; 9600], &[0.0; 9600], RATE, hand).is_none());
        assert!(ridden(&[], &[], RATE, hand).is_none());
    }
}
