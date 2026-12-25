//! The song cut into beats.
//!
//! A beat here is the one a foot taps: a quarter note in 4/4, a dotted quarter
//! in 6/8. Each knows how strongly it is felt, because a chord is far likelier
//! to change on a bar line than on beat two.

use applause_time::{MusicalTime, TempoMap};

use crate::pattern::PatternNote;

/// How strongly a beat is felt.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Strength {
    Beat,
    Half,
    Bar,
}

#[derive(Clone, Copy, Debug)]
pub struct Beat {
    pub at: i64,
    pub len: i64,
    pub strength: Strength,
}

/// A bar, as the beats it is made of.
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub from: usize,
    pub to: usize,
}

#[derive(Debug, Default)]
pub struct Grid {
    pub beats: Vec<Beat>,
    pub bars: Vec<Bar>,
}

/// As much song as is read: about three hours at 120. A note put a million bars
/// out by accident must not cost a million bars of work.
const MOST_BEATS: usize = 20_000;

impl Grid {
    /// The bars from the first note to the end of the last.
    pub fn new(tempo: &TempoMap, tracks: &[Vec<PatternNote>]) -> Self {
        let notes = || tracks.iter().flatten();
        let mut out = Grid::default();
        let (Some(first), Some(last)) = (
            tracks.iter().filter_map(|t| t.first()).map(|n| n.at).min(),
            notes().map(|n| n.at + n.len).max(),
        ) else {
            return out;
        };
        let first = first.at_least_zero();
        let changes: Vec<MusicalTime> = tempo
            .segments()
            .iter()
            .map(|s| MusicalTime::from_beats(s.start_beat))
            .collect();
        let mut at = tempo.start_of_bar(tempo.bar_beat_at(first).bar);
        while at < last && out.beats.len() < MOST_BEATS {
            let per_bar = tempo.ticks_per_bar(at);
            let mut next = at + per_bar;
            let i = changes.partition_point(|c| *c <= at);
            if changes.get(i).is_some_and(|c| *c < next) {
                next = tempo.next_bar(at);
            }
            let next = next.max(at + MusicalTime(1));
            out.bar(at.0, next.0, tempo.time_sig_at_tick(at));
            at = next;
        }
        out
    }

    fn bar(&mut self, at: i64, end: i64, (numer, denom): (u8, u8)) {
        let unit = MusicalTime::note(denom.max(1) as u32).0.max(1);
        let compound = denom >= 8 && numer >= 3 && numer % 3 == 0;
        // Beats in their own length, the odd eighths of a 5/8 or a 7/8 going
        // to the last of them.
        let beat = match compound {
            true => unit * 3,
            false => MusicalTime::BEAT.0,
        };
        let from = self.beats.len();
        let count = ((end - at) / beat).max(1);
        // What splits a bar in two: 4/4 and 12/8 at the middle, 5/4 and 7/4
        // after the larger half. Three has no middle.
        let half = match count {
            1 | 3 => 0,
            n => (n + 1) / 2,
        };
        for i in 0..count {
            let start = at + i * beat;
            let stop = if i + 1 == count { end } else { start + beat };
            self.beats.push(Beat {
                at: start,
                len: stop - start,
                strength: match i {
                    0 => Strength::Bar,
                    _ if i == half => Strength::Half,
                    _ => Strength::Beat,
                },
            });
        }
        self.bars.push(Bar {
            from,
            to: self.beats.len(),
        });
    }

    /// The beat `at` is in, or the number of beats when it is past the end.
    pub fn index(&self, at: i64) -> usize {
        self.beats.partition_point(|b| b.at + b.len <= at)
    }
}
