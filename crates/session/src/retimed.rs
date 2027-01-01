//! **A recording with its moments moved**: what a clip with a
//! [`Timing`] reads from, and what that is made of.
//!
//! It is put together from stretches of the recording, one for each two places that are
//! held. Each begins and ends as it was recorded, which is how the stretcher leaves a
//! recording's ends ([`applause_dsp::parts::stretch`]), so the one goes on from the other
//! without a seam. What is as long as it was is a copy. And since no stretch depends on
//! the others, those that a render before had already are taken from there: after one
//! place is moved only the two about it are made.

use std::sync::Arc;

use applause_dsp::parts::stretch;
use applause_engine::Source;
use applause_dsp::tune::hand::{self, Note};
use applause_model::timing::{Sung, Timing};

/// A place in the recording and where in what is made of it that is, in samples.
pub(crate) type Cut = (i64, i64);

/// What was made before, and of which pieces.
#[derive(Clone)]
pub(crate) struct Retimed {
    pub cuts: Vec<Cut>,
    pub sound: Arc<Source>,
    /// The notes that are sung otherwise, and the recording with them, in its own time.
    notes: Vec<Note>,
    sung: Arc<Source>,
}

/// All of `recording` as `timing` has it: first what is sung otherwise, then when.
pub(crate) fn whole(
    recording: Arc<Source>,
    timing: &Timing,
    rate: u32,
    before: &[Retimed],
) -> Retimed {
    let place = |seconds: f64| (seconds * f64::from(rate)).round() as i64;
    let note = |s: &Sung| Note {
        from: place(s.from),
        to: place(s.to),
        by: s.by,
        steady: s.steady,
    };
    let notes: Vec<Note> = timing.sung().iter().map(note).collect();
    let sung = match notes.is_empty() {
        true => recording,
        false => match before.iter().find(|b| b.notes == notes) {
            Some(same) => Arc::clone(&same.sung),
            None => {
                let here: Vec<&[f32]> =
                    (0..recording.channels()).map(|c| recording.channel(c)).collect();
                // The one it has most of its notes from.
                let shared = |b: &&Retimed| b.notes.iter().filter(|n| notes.contains(n)).count();
                let had = before.iter().filter(|b| shared(b) > 0).max_by_key(shared);
                let was: Vec<&[f32]> = had.map_or(Vec::new(), |b| {
                    (0..b.sung.channels()).map(|c| b.sung.channel(c)).collect()
                });
                let had = had.map(|b| (&b.notes[..], &was[..]));
                Source::new(hand::sung(&here, rate as f32, &notes, had))
            }
        },
    };
    let cuts = cuts(timing, sung.frames(), rate);
    let sound = match timing.in_time() {
        true => Arc::clone(&sung),
        false => {
            let same = before.iter().filter(|b| b.notes == notes);
            let before: Vec<_> = same.map(|b| (b.cuts.clone(), Arc::clone(&b.sound))).collect();
            made(&sung, &cuts, rate, &before)
        }
    };
    Retimed { cuts, sound, notes, sung }
}

/// The pieces that `whole` is cut into at `rate`, all of it from where it would begin.
pub(crate) fn cuts(timing: &Timing, frames: usize, rate: u32) -> Vec<Cut> {
    let place = |seconds: f64| (seconds * f64::from(rate)).round() as i64;
    let mut cuts: Vec<Cut> = (timing.held().iter())
        .map(|h| (place(h.at), place(h.to)))
        .collect();
    let (Some(&first), Some(&last)) = (cuts.first(), cuts.last()) else {
        return vec![(0, 0), (frames as i64, frames as i64)];
    };
    if first.1 > 0 {
        cuts.insert(0, (first.0 - first.1, 0));
    }
    let end = frames as i64;
    if last.0 < end {
        cuts.push((end, last.1 + end - last.0));
    }
    cuts
}

/// The part from `from` on, `long` samples of it, each of them `longer` times as many in
/// what comes out, which is `out` in all.
pub(crate) fn part(all: &[Cut], (from, long): (i64, f64), longer: f64, out: u64) -> Vec<Cut> {
    let until = from as f64 + long;
    let played = |at: f64| {
        let next = all.partition_point(|c| c.1 as f64 <= at);
        match (next.checked_sub(1).map(|i| all[i]), all.get(next)) {
            (Some(a), Some(b)) => {
                let along = (at - a.1 as f64) / (b.1 - a.1) as f64;
                a.0 as f64 + along * (b.0 - a.0) as f64
            }
            (Some(c), None) => at + (c.0 - c.1) as f64,
            (None, Some(c)) => at + (c.0 - c.1) as f64,
            (None, None) => at,
        }
    };
    let mut cuts = vec![(played(from as f64).round() as i64, 0)];
    for &(at, to) in all {
        if (to as f64) < until && to > from {
            let to = ((to - from) as f64 * longer).round() as i64;
            let last = cuts[cuts.len() - 1];
            if at > last.0 && to > last.1 && to < out as i64 {
                cuts.push((at, to));
            }
        }
    }
    let last = cuts[cuts.len() - 1];
    cuts.push(((played(until).round() as i64).max(last.0 + 1), out as i64));
    cuts
}

/// `whole` laid out as `cuts` say. What comes before the first of them that is heard is
/// left out, and what `before` has is not made again.
pub(crate) fn made(
    whole: &Source,
    cuts: &[Cut],
    rate: u32,
    before: &[(Vec<Cut>, Arc<Source>)],
) -> Arc<Source> {
    let sides = whole.channels();
    let long = cuts.last().map_or(0, |c| c.1.max(0)) as usize;
    let mut out: Vec<Vec<f32>> = vec![Vec::with_capacity(long); sides];
    for two in cuts.windows(2) {
        let [(from, start), (to, end)] = [two[0], two[1]];
        let long = (end - start).max(0) as usize;
        let skipped = (-start).clamp(0, long as i64) as usize;
        let same = |c: &&[Cut]| {
            (c[0].0, c[1].0) == (from, to) && c[1].1 - c[0].1 == long as i64 && c[0].1 >= 0
        };
        let had = before.iter().find_map(|(cuts, sound)| {
            let at = cuts.windows(2).find(same)?[0].1 as usize;
            (at + long <= sound.frames()).then_some((at, sound))
        });
        if let Some((at, sound)) = had {
            for (c, out) in out.iter_mut().enumerate() {
                out.extend_from_slice(&sound.channel(c)[at + skipped..at + long]);
            }
            continue;
        }
        let read: Vec<Vec<f32>> = (0..sides).map(|c| read(whole.channel(c), from, to)).collect();
        let laid = match to - from == end - start {
            true => read,
            false => {
                let of: Vec<&[f32]> = read.iter().map(|c| &c[..]).collect();
                stretch::stretched(&of, rate as f32, long)
            }
        };
        for (out, laid) in out.iter_mut().zip(laid) {
            out.extend_from_slice(&laid[skipped.min(laid.len())..]);
        }
    }
    Source::new(out)
}

/// `x` from one place to another, which is silence where there is none of it.
fn read(x: &[f32], from: i64, to: i64) -> Vec<f32> {
    let inside = |at: i64| at.clamp(0, x.len() as i64) as usize;
    let (a, b) = (inside(from), inside(to));
    let mut out = vec![0.0; (to - from).max(0) as usize];
    let at = (a as i64 - from).max(0) as usize;
    if b > a {
        out[at..at + b - a].copy_from_slice(&x[a..b]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::timing::Held;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;

    fn timing(held: &[(f64, f64)]) -> Timing {
        Timing::of(held.iter().map(|&(at, to)| Held { at, to }).collect())
    }

    /// A tone under clicks at these places.
    fn song(clicks: &[usize], n: usize) -> Arc<Source> {
        let mut x: Vec<f32> = (0..n)
            .map(|i| (0.2 * (TAU * 220.0 * i as f64 / f64::from(RATE)).sin()) as f32)
            .collect();
        for &at in clicks {
            for i in 0..600.min(n - at) {
                x[at + i] += 0.7 * (-(i as f32) / 120.0).exp() * if i % 7 < 3 { 1.0 } else { -1.0 };
            }
        }
        Source::mono(x)
    }

    #[test]
    fn a_hit_is_heard_where_it_is_put_and_the_rest_is_a_copy() {
        let whole = song(&[24_000, 50_000, 72_000], 96_000);
        let t = timing(&[(0.5, 0.5), (50_000.0 / 48_000.0, 1.0), (1.5, 1.5)]);
        let cuts = cuts(&t, 96_000, RATE);
        let out = made(&whole, &cuts, RATE, &[]);
        assert_eq!(out.frames(), 96_000);
        let (x, y) = (whole.channel(0), out.channel(0));
        assert_eq!(x[..24_000], y[..24_000]);
        assert_eq!(x[72_000..], y[72_000..]);
        // The very samples of the hit, and nothing of it where it was.
        let off = (0..200).map(|i| (x[50_000 + i] - y[48_000 + i]).abs());
        assert!(off.fold(0.0, f32::max) < 0.02);
        assert!(y[49_990..50_600].iter().all(|v| v.abs() < 0.3));
        // And no step anywhere but at the hits.
        let step = |x: &[f32], skip: &[usize]| {
            let near = |i: usize| skip.iter().any(|s| i + 4 > *s && i < *s + 1_200);
            (1..x.len()).filter(|i| !near(*i)).map(|i| (x[i] - x[i - 1]).abs()).fold(0.0, f32::max)
        };
        let (had, has) = (step(x, &[24_000, 50_000, 72_000]), step(y, &[24_000, 48_000, 72_000]));
        assert!(has < had * 1.6, "{has} {had}");
    }

    #[test]
    fn a_place_that_is_moved_makes_only_what_is_about_it() {
        let whole = song(&[12_000, 24_000, 36_000, 48_000], 60_000);
        let held = [(0.25, 0.25), (0.5, 0.52), (0.75, 0.74), (1.0, 1.0)];
        let first = cuts(&timing(&held), 60_000, RATE);
        let had = vec![(first.clone(), made(&whole, &first, RATE, &[]))];
        let mut held = held;
        held[2].1 = 0.76;
        let then = cuts(&timing(&held), 60_000, RATE);
        let (fresh, again) = (made(&whole, &then, RATE, &[]), made(&whole, &then, RATE, &had));
        assert_eq!(fresh.channel(0), again.channel(0));
    }

    #[test]
    fn what_is_put_earlier_than_the_beginning_is_not_heard_and_later_leaves_silence() {
        let whole = song(&[12_000], 48_000);
        for (at, to) in [(0.25, 0.1), (0.25, 0.4)] {
            let cuts = cuts(&timing(&[(at, to)]), 48_000, RATE);
            let out = made(&whole, &cuts, RATE, &[]);
            let by = ((to - at) * 48_000.0f64).round() as i64;
            assert_eq!(out.frames() as i64, 48_000 + by);
            let place = (12_000 + by) as usize;
            assert_eq!(out.channel(0)[place..], whole.channel(0)[12_000..]);
        }
    }

    #[test]
    fn a_part_of_it_at_another_length_has_its_hits_in_proportion() {
        let whole = song(&[24_000, 50_000, 72_000], 96_000);
        let t = timing(&[(0.5, 0.5), (50_000.0 / 48_000.0, 1.0), (1.5, 1.5)]);
        let all = cuts(&t, 96_000, RATE);
        let part = part(&all, (12_000, 72_000.0), 1.5, 108_000);
        assert_eq!(part, [(12_000, 0), (24_000, 18_000), (50_000, 54_000), (72_000, 90_000), (84_000, 108_000)]);
        let out = made(&whole, &part, RATE, &[]);
        assert_eq!(out.frames(), 108_000);
        let x = out.channel(0);
        let loud = |at: usize| x[at..at + 60].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        for at in [18_000, 54_000, 90_000] {
            assert!(loud(at) > 0.6 && loud(at - 200) < 0.3, "{at}: {} {}", loud(at), loud(at - 200));
        }
    }

    #[test]
    fn notes_are_sung_first_and_then_moved_and_neither_makes_the_other_again() {
        let x = |i: usize| (1..6).map(move |h| (TAU * 220.0 * f64::from(h) * i as f64 / 48e3).sin() / f64::from(h));
        let recording = Source::mono((0..96_000).map(|i| 0.2 * x(i).sum::<f64>() as f32).collect());
        let sung = Timing::default().singing(vec![Sung { from: 0.5, to: 1.0, by: 1.0, steady: 0.0 }]);
        let first = super::whole(Arc::clone(&recording), &sung, RATE, &[]);
        assert!(first.sound.channel(0) != recording.channel(0));
        let both = sung.holding(vec![Held { at: 1.2, to: 1.3 }, Held { at: 1.5, to: 1.5 }]);
        let then = super::whole(Arc::clone(&recording), &both, RATE, std::slice::from_ref(&first));
        assert!(Arc::ptr_eq(&then.sung, &first.sung));
        assert_eq!(then.sound.channel(0), made(&first.sung, &cuts(&both, 96_000, RATE), RATE, &[]).channel(0));
        // And plain again it is the recording itself.
        let back = super::whole(Arc::clone(&recording), &Timing::default(), RATE, &[then]);
        assert!(Arc::ptr_eq(&back.sound, &recording));
    }
}
