//! Bars and beats: where they fall, and which of them a written note may be
//! held across.
//!
//! A player reads a bar by its beats, so a note is written to show them: an
//! eighth, a quarter tied over the middle of the bar, an eighth, where the sum
//! alone would have let one dotted half stand. [`Metre::split`] is that rule.
//! It knows how strong every place in the bar is, and a value may hide a place
//! only if it starts on one at least as strong, or is a plain syncopation.

use std::sync::Arc;

use applause_time::{MusicalTime, TempoMap, PPQN};

use crate::theory::{Key, KeySpan};

/// A whole note, in ticks.
pub const WHOLE: i64 = PPQN * 4;

/// A written length: a power of two, and its dots.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Value {
    /// 0 a whole note, 1 a half, 2 a quarter, 3 an eighth, and so on to 6.
    pub log: u8,
    pub dots: u8,
}

impl Value {
    pub const WHOLE: Value = Value::plain(0);
    pub const QUARTER: Value = Value::plain(2);

    pub const fn plain(log: u8) -> Self {
        Self { log, dots: 0 }
    }

    pub const fn dotted(log: u8) -> Self {
        Self { log, dots: 1 }
    }

    pub const fn ticks(self) -> i64 {
        let base = WHOLE >> self.log;
        // One dot adds a half, two add three quarters.
        base * 2 - (base >> self.dots)
    }

    /// How many beams or flags it has.
    pub const fn tails(self) -> u8 {
        self.log.saturating_sub(2)
    }

    /// The value exactly this long, if there is one.
    pub fn of(ticks: i64) -> Option<Value> {
        CANDIDATES.into_iter().find(|v| v.ticks() == ticks)
    }

    /// "1/4", "1/8.", as a person types it.
    pub fn name(self) -> String {
        format!("1/{}{}", 1 << self.log, ".".repeat(self.dots as usize))
    }
}

/// Every value there is to choose from, longest first.
const CANDIDATES: [Value; 13] = [
    Value::dotted(0),
    Value::plain(0),
    Value::dotted(1),
    Value::plain(1),
    Value::dotted(2),
    Value::plain(2),
    Value::dotted(3),
    Value::plain(3),
    Value::dotted(4),
    Value::plain(4),
    Value::dotted(5),
    Value::plain(5),
    Value::plain(6),
];

/// One beat of a bar, as it is counted: a quarter note, or in a meter of
/// eighths a group of two or three.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Beat {
    pub at: i64,
    pub len: i64,
    /// It divides in three before it divides in two.
    pub three: bool,
}

/// A time signature and what it says about the inside of a bar.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Metre {
    pub numer: u8,
    pub denom: u8,
    pub len: i64,
    pub beats: Vec<Beat>,
    /// Places stronger than a beat: the middle of 4/4.
    halves: Vec<i64>,
    /// Beats of different lengths: 5/8, 7/8.
    uneven: bool,
}

impl Metre {
    pub fn new(numer: u8, denom: u8) -> Self {
        let (numer, denom) = (numer.max(1), denom.max(1));
        let unit = WHOLE / denom as i64;
        let len = unit * numer as i64;
        // In quarters and slower the beat is a quarter; in eighths and faster
        // it is a group of two or three of them.
        let (unit, groups) = match denom {
            0..=4 => {
                let quarters = (len / PPQN).max(1);
                (PPQN / 2, vec![2; quarters as usize])
            }
            _ => (unit, groups(numer)),
        };
        let mut beats = Vec::with_capacity(groups.len());
        let mut at = 0;
        for g in &groups {
            beats.push(Beat {
                at,
                len: g * unit,
                three: *g == 3,
            });
            at += g * unit;
        }
        let uneven = groups.windows(2).any(|w| w[0] != w[1]);
        let every =
            |k: usize| -> Vec<i64> { (beats.iter().skip(k).step_by(k)).map(|b| b.at).collect() };
        let halves = match (denom, beats.len()) {
            _ if uneven => Vec::new(),
            (1 | 2, _) => every(2),
            (_, 4 | 8 | 16) => every(2),
            (_, 12) => every(3),
            (_, 5 | 6) => vec![beats[3].at],
            (_, 7) => vec![beats[4].at],
            _ => Vec::new(),
        };
        Self {
            numer,
            denom,
            len,
            beats,
            halves,
            uneven,
        }
    }

    /// The beat `pos` is in, counting on at the last beat's length past the
    /// end of the bar.
    pub fn beat_at(&self, pos: i64) -> Beat {
        let i = self.beats.partition_point(|b| b.at <= pos).max(1) - 1;
        self.beats[i]
    }

    /// How strong a place is: 0 the bar line, 1 the middle of the bar, 2 a
    /// beat, and weaker by one each time the beat is divided.
    pub fn level(&self, pos: i64) -> u8 {
        if pos <= 0 || pos >= self.len {
            return 0;
        }
        if self.halves.contains(&pos) {
            return 1;
        }
        let b = self.beat_at(pos);
        let off = pos - b.at;
        if off == 0 {
            return 2;
        }
        let mut unit = b.len / if b.three { 3 } else { 2 };
        for level in 3..8 {
            if off % unit == 0 {
                return level;
            }
            unit /= 2;
        }
        8
    }

    /// The strongest place strictly between two others, or 9 for none.
    fn strongest(&self, from: i64, to: i64) -> u8 {
        let inside = |t: &i64| *t > from && *t < to;
        if self.halves.iter().any(inside) {
            return 1;
        }
        if self.beats.iter().any(|b| inside(&b.at)) {
            return 2;
        }
        let b = self.beat_at(from);
        let mut unit = b.len / if b.three { 3 } else { 2 };
        for level in 3..8 {
            let next = b.at + ((from - b.at).div_euclid(unit) + 1) * unit;
            if next < to {
                return level;
            }
            unit /= 2;
        }
        9
    }

    /// Whether one value may stand from `from`, without hiding a beat a reader
    /// needs to see.
    fn may(&self, from: i64, v: Value, rest: bool) -> bool {
        let len = v.ticks();
        let to = from + len;
        let (here, hides) = (self.level(from), self.strongest(from, to));
        let lands = |t: i64| t >= self.len || self.beats.iter().any(|b| b.at == t);
        if rest {
            // Rests never syncopate, and are dotted only where the beat is.
            let beat = self.beat_at(from);
            let whole_beats = len % beat.len == 0 && here <= 2;
            return hides > here
                && (hides > 2 || (!self.halves.is_empty() && !self.uneven))
                && (v.dots == 0 || (beat.three && whole_beats));
        }
        if self.uneven && hides <= 2 && !lands(to) {
            return false;
        }
        if hides >= here {
            return true;
        }
        // A syncopation: off by one step, and twice or three times as long.
        let beat = self.beat_at(from);
        let unit = match here {
            2 => beat.len,
            n => (beat.len / if beat.three { 3 } else { 2 }) >> (n - 3),
        };
        let halved = match here {
            2 => !self.uneven,
            3 => !beat.three,
            _ => true,
        };
        hides + 1 == here && halved && (len == unit * 2 || len == unit * 3)
    }

    /// Write `from..to` of a bar as values, tied together where it takes more
    /// than one. Anything finer than a sixty-fourth note is left over.
    pub fn split(&self, from: i64, to: i64, rest: bool) -> Vec<(i64, Value)> {
        let mut out = Vec::new();
        let mut at = from;
        while at < to {
            let fits = |v: &Value| v.ticks() <= to - at;
            let best = CANDIDATES
                .into_iter()
                .filter(fits)
                .find(|v| self.may(at, *v, rest))
                .or_else(|| CANDIDATES.into_iter().find(fits));
            let Some(v) = best else { break };
            out.push((at, v));
            at += v.ticks();
        }
        out
    }
}

/// How a bar of `n` fast notes is counted: in threes if it can be, and
/// otherwise the twos and the one three of 5/8 and 7/8 where most tunes have
/// them.
fn groups(n: u8) -> Vec<i64> {
    match n {
        1 => vec![1],
        5 => vec![3, 2],
        8 => vec![3, 3, 2],
        10 => vec![3, 3, 2, 2],
        11 => vec![3, 3, 3, 2],
        _ if n.is_multiple_of(3) => vec![3; n as usize / 3],
        _ if n.is_multiple_of(2) => vec![2; n as usize / 2],
        _ => {
            let mut g = vec![2; (n as usize - 3) / 2];
            g.push(3);
            g
        }
    }
}

/// One bar of a score, the same for every staff.
#[derive(Clone, PartialEq, Debug)]
pub struct Bar {
    /// Counting from 1.
    pub n: u32,
    pub at: i64,
    /// Shorter than its meter's own where the meter changes before it is out.
    pub len: i64,
    pub metre: Arc<Metre>,
    /// A time signature is written here.
    pub new_metre: bool,
    pub key: Option<Key>,
    /// The key signature: sharps counted up, flats down.
    pub fifths: i8,
    /// The one before it, where this bar changes it.
    pub was: Option<i8>,
    /// How far a played note may be from its place, in ticks: some thirty
    /// milliseconds at the tempo here.
    pub loose: i64,
    pub bpm: f64,
}

impl Bar {
    pub fn end(&self) -> i64 {
        self.at + self.len
    }
}

/// Every bar from the start to the one `end` falls in, at least one.
pub fn bars(tempo: &TempoMap, keys: &[KeySpan], end: MusicalTime) -> Vec<Bar> {
    let mut out: Vec<Bar> = Vec::new();
    let mut at = MusicalTime::ZERO;
    let mut metre = Arc::new(Metre::new(4, 4));
    let mut key = keys.first().map(|k| k.key);
    let mut k = 0;
    while out.is_empty() || (at < end && out.len() < 20_000) {
        let (numer, denom) = tempo.time_sig_at_tick(at);
        let new_metre = out.is_empty() || (numer, denom) != (metre.numer, metre.denom);
        if new_metre {
            metre = Arc::new(Metre::new(numer, denom));
        }
        // A key that arrives within the first beat was meant for the bar.
        while keys.get(k).is_some_and(|s| s.at.0 <= at.0 + PPQN / 2) {
            key = Some(keys[k].key);
            k += 1;
        }
        let fifths = key.map_or(0, |k| k.fifths() as i8);
        let next = tempo.next_bar(at);
        let bpm = tempo.bpm_at_tick(at);
        out.push(Bar {
            n: out.len() as u32 + 1,
            at: at.0,
            len: (next - at).0.max(1),
            metre: metre.clone(),
            new_metre,
            key,
            fifths,
            was: out.last().map(|b| b.fifths).filter(|f| *f != fifths),
            loose: ((bpm * 0.03 / 60.0 * PPQN as f64) as i64).clamp(50, 150),
            bpm,
        });
        at = next;
    }
    out
}

/// Which bar `at` is in, the last one for anything past the end.
pub fn bar_at(bars: &[Bar], at: i64) -> usize {
    bars.partition_point(|b| b.at <= at).max(1) - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(numer: u8, denom: u8, from: f64, to: f64, rest: bool) -> String {
        let t = |b: f64| (b * PPQN as f64) as i64;
        let m = Metre::new(numer, denom);
        let v: Vec<_> = (m.split(t(from), t(to), rest).into_iter())
            .map(|(_, v)| v.name())
            .collect();
        v.join(" ")
    }

    #[test]
    fn a_note_is_written_so_that_the_beats_can_be_seen() {
        // 4/4: the middle of the bar is hidden only by a note that begins at
        // the start of it, or by a plain quarter-half-quarter.
        assert_eq!(text(4, 4, 0.0, 4.0, false), "1/1");
        assert_eq!(text(4, 4, 0.0, 3.0, false), "1/2.");
        assert_eq!(text(4, 4, 1.0, 3.0, false), "1/2");
        assert_eq!(text(4, 4, 1.0, 2.5, false), "1/4 1/8");
        assert_eq!(text(4, 4, 1.5, 2.5, false), "1/8 1/8");
        assert_eq!(text(4, 4, 0.5, 1.5, false), "1/4");
        assert_eq!(text(4, 4, 0.5, 4.0, false), "1/4. 1/2");
        assert_eq!(text(4, 4, 0.0, 2.5, false), "1/2 1/8");
        assert_eq!(text(4, 4, 0.25, 0.75, false), "1/8");
        assert_eq!(text(4, 4, 0.75, 1.25, false), "1/16 1/16");
        // 3/4 has no middle.
        assert_eq!(text(3, 4, 1.0, 3.0, false), "1/2");
        assert_eq!(text(3, 4, 0.0, 3.0, false), "1/2.");
    }

    #[test]
    fn six_eight_is_two_threes_and_seven_eight_is_two_two_three() {
        assert_eq!(text(6, 8, 0.0, 3.0, false), "1/2.");
        assert_eq!(text(6, 8, 0.0, 1.5, false), "1/4.");
        assert_eq!(text(6, 8, 0.5, 1.5, false), "1/4");
        assert_eq!(text(6, 8, 1.0, 2.0, false), "1/8 1/8");
        assert_eq!(text(7, 8, 0.0, 3.5, false), "1/2 1/4.");
        assert_eq!(text(7, 8, 0.0, 1.5, false), "1/4 1/8");
        assert_eq!(text(5, 8, 0.0, 2.5, false), "1/4. 1/4");
    }

    #[test]
    fn rests_never_syncopate() {
        assert_eq!(text(4, 4, 1.0, 4.0, true), "1/4 1/2");
        assert_eq!(text(4, 4, 0.5, 2.0, true), "1/8 1/4");
        assert_eq!(text(3, 4, 1.0, 3.0, true), "1/4 1/4");
        assert_eq!(text(3, 4, 0.0, 2.0, true), "1/4 1/4");
        assert_eq!(text(6, 8, 1.5, 3.0, true), "1/4.");
        assert_eq!(text(6, 8, 0.5, 1.5, true), "1/8 1/8");
        assert_eq!(text(12, 8, 3.0, 6.0, true), "1/2.");
    }

    #[test]
    fn every_split_adds_up_whatever_the_meter() {
        for (n, d) in [
            (4, 4),
            (3, 4),
            (5, 4),
            (7, 8),
            (6, 8),
            (2, 2),
            (11, 8),
            (5, 16),
        ] {
            let m = Metre::new(n, d);
            assert_eq!(m.beats.iter().map(|b| b.len).sum::<i64>(), m.len);
            let step = PPQN / 4;
            for from in (0..m.len).step_by(step as usize) {
                for to in (from + step..=m.len).step_by(step as usize) {
                    for rest in [false, true] {
                        let got = m.split(from, to, rest);
                        let sum: i64 = got.iter().map(|(_, v)| v.ticks()).sum();
                        assert_eq!(sum, to - from, "{n}/{d} {from}..{to} {got:?}");
                    }
                }
            }
        }
    }
}
