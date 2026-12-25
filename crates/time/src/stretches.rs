//! The whole map at a sample rate, read off in one walk.
//!
//! [`TempoMap`] answers a question about one position by walking from the
//! start. That is right for a click and wrong for something that needs every
//! change there is, such as telling hosted plugins where the song has got to:
//! a question a segment would make a map with a thousand changes cost a
//! million steps, on every edit.

use crate::{round_to_u64, MusicalTime, Run, TempoMap};

/// A stretch of one tempo and one meter, resolved to samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// The first sample of it, as [`TempoMap::beats_to_samples`] rounds.
    pub start: u64,
    /// The beat **on that sample**, in quarter notes. Not quite the segment's
    /// own start where that falls between two samples.
    pub beat: f64,
    pub bpm: f64,
    pub numer: u8,
    pub denom: u8,
    /// The bar in force as it starts, counting from 0.
    pub bar: i64,
    /// Where that bar began, in quarter notes: at `beat` or before it.
    pub bar_start: f64,
}

impl TempoMap {
    /// Every stretch of the timeline, in order, the first from sample 0 and the
    /// last without end. Changes closer together than a sample share a `start`,
    /// and the last of them is the one in force.
    pub fn stretches(&self, sample_rate: u32) -> Vec<Stretch> {
        let mut run = Run::first(&self.segments[0]);
        let mut samples = 0.0;
        let mut out: Vec<Stretch> = Vec::with_capacity(self.segments.len());
        for (i, s) in self.segments.iter().enumerate() {
            let at = MusicalTime::from_beats(s.start_beat);
            let before = i.checked_sub(1).map(|p| &self.segments[p]);
            if let Some(before) = before {
                let len = s.start_beat - before.start_beat;
                samples += len * before.samples_per_beat(sample_rate);
                run = run.then(s, at);
            }
            let start = round_to_u64(samples);
            let off = start as f64 - samples;
            // Rounded down, the first sample is still at the tempo before.
            let tempo = before.filter(|_| off < 0.0).unwrap_or(s);
            let bars = (at - run.start).at_least_zero().0 / run.per_bar();
            let stretch = Stretch {
                start,
                beat: s.start_beat + off / tempo.samples_per_beat(sample_rate),
                bpm: s.bpm,
                numer: run.numer,
                denom: run.denom,
                bar: run.bars_before + bars,
                bar_start: (run.start + MusicalTime(bars * run.per_bar())).beats(),
            };
            match out.last_mut() {
                Some(last) if last.start == start => *last = stretch,
                _ => out.push(stretch),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TempoSegment;

    const RATE: u32 = 44_100;

    fn map() -> TempoMap {
        let s = |start_beat, bpm, numer, denom| TempoSegment {
            start_beat,
            bpm,
            numer,
            denom,
        };
        TempoMap::new(vec![
            s(0.0, 121.7, 4, 4),
            s(6.0, 93.1, 4, 4),   // part-way through bar 2
            s(16.0, 93.1, 6, 8),  // on a bar line
            s(17.0, 140.0, 7, 8), // and this one cuts a bar short
            s(40.25, 60.0, 7, 8),
        ])
    }

    #[test]
    fn a_stretch_says_what_the_map_says_of_every_sample_in_it() {
        let map = map();
        let stretches = map.stretches(RATE);
        assert_eq!(stretches.len(), 5);
        for (i, s) in stretches.iter().enumerate() {
            let end = stretches.get(i + 1).map_or(s.start + 90_000, |n| n.start);
            for sample in (s.start..end).step_by(997) {
                let beat = s.beat + (sample - s.start) as f64 * s.bpm / (60.0 * f64::from(RATE));
                let says = map.samples_to_beats(sample, RATE);
                assert!((beat - says).abs() < 1e-9, "{beat} for {says} at {sample}");

                // The bars are counted in ticks. The sample a bar line is
                // played on can be a hair before it.
                let tick = MusicalTime::from_beats(says).beats();
                let (bar, within) = map.bar_beat(tick);
                let per_bar = f64::from(s.numer) * 4.0 / f64::from(s.denom);
                let into = tick - s.bar_start;
                let mine = s.bar + (into / per_bar).floor() as i64;
                assert_eq!(mine, i64::from(bar), "bar at beat {says}");
                assert!((into.rem_euclid(per_bar) - within).abs() < 1e-6);
                assert_eq!((s.numer, s.denom), map.time_sig_at(tick));
            }
        }
    }

    #[test]
    fn changes_within_a_sample_of_each_other_leave_the_last() {
        let mut map = TempoMap::constant(120.0);
        map.set_tempo(4.0, 100.0);
        map.set_tempo(4.00001, 90.0);
        let s = map.stretches(RATE);
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].bpm, 90.0);
    }

    #[test]
    fn a_thousand_changes_are_one_walk() {
        // Not a question of the map for each, which is a thousand walks.
        let seg = |n: usize| TempoSegment {
            start_beat: n as f64,
            bpm: 100.0 + (n % 40) as f64,
            numer: 4,
            denom: 4,
        };
        let time = |n: usize| {
            let map = TempoMap::new((0..n).map(seg).collect());
            let best = (0..20).map(|_| {
                let t = std::time::Instant::now();
                assert_eq!(map.stretches(RATE).len(), n);
                t.elapsed()
            });
            best.min().unwrap()
        };
        let (few, many) = (time(500), time(8000));
        assert!(many < few * 80, "16 times the changes: {few:?} to {many:?}");
    }
}
