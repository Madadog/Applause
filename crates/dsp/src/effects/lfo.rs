//! **Something going round and round**, for the effects that move by
//! themselves: five shapes and a run of chance, at a rate of their own or in
//! time with the song.
//!
//! In time with the song means *at the song's place*: the same bar always
//! sounds the same, however it was reached. While the song is stopped it goes
//! on from where it was, as fast as it would.

use applause_plugin::SongPosition;

/// One time round, in time with the song: names, and quarter notes.
pub const ROUNDS: [(&str, f64); 12] = [
    ("1/16", 0.25),
    ("1/8T", 1.0 / 3.0),
    ("1/8", 0.5),
    ("1/4T", 2.0 / 3.0),
    ("1/8.", 0.75),
    ("1/4", 1.0),
    ("1/4.", 1.5),
    ("1/2", 2.0),
    ("1 bar", 4.0),
    ("2 bars", 8.0),
    ("4 bars", 16.0),
    ("8 bars", 32.0),
];

/// The names of [`ROUNDS`], as a choice wants them.
pub fn round_names() -> [&'static str; ROUNDS.len()] {
    ROUNDS.map(|(name, _)| name)
}

/// How many quarter notes the choice `v` is long.
pub fn round_beats(v: f32) -> f64 {
    ROUNDS[(v.max(0.0) as usize).min(ROUNDS.len() - 1)].1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Sine,
    Triangle,
    Rise,
    Fall,
    Square,
    /// Somewhere else each time round: the same places every time the song is
    /// played.
    Chance,
}

impl Shape {
    pub const ALL: [Self; 6] = [
        Self::Sine,
        Self::Triangle,
        Self::Rise,
        Self::Fall,
        Self::Square,
        Self::Chance,
    ];
    pub const NAMES: [&'static str; 6] = ["Sine", "Triangle", "Rise", "Fall", "Square", "Chance"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(5)]
    }

    /// Where it is, from −1 to 1, after going round `turns` times and a part.
    /// All but the two ramps begin in the middle, going up.
    pub fn after(self, turns: f64) -> f32 {
        let whole = turns.floor();
        let part = (turns - whole) as f32;
        match self {
            Shape::Sine => (part * std::f32::consts::TAU).sin(),
            Shape::Triangle => 1.0 - 4.0 * ((part + 0.25).fract() - 0.5).abs(),
            Shape::Rise => 2.0 * part - 1.0,
            Shape::Fall => 1.0 - 2.0 * part,
            Shape::Square => {
                if part < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            Shape::Chance => {
                // Any good mixing of the bits does.
                let mut x = (whole as i64 as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
                x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
                x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
                (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0
            }
        }
    }
}

/// How many times round it has been.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Round {
    turns: f64,
    tempo: f64,
    /// Where the song is at some frames of the coming block: frame, beat and
    /// tempo.
    marks: [(u32, f64, f64); 8],
    count: usize,
}

impl Round {
    pub(crate) fn new() -> Self {
        Self {
            turns: 0.0,
            tempo: 120.0,
            marks: [(0, 0.0, 120.0); 8],
            count: 0,
        }
    }

    pub(crate) fn song(&mut self, song: &[SongPosition]) {
        self.count = 0;
        for at in song {
            self.tempo = at.tempo;
            if at.playing && self.count < self.marks.len() {
                self.marks[self.count] = (at.frame, at.beat, at.tempo);
                self.count += 1;
            }
        }
    }

    /// Turns at frame `at` of this block, `n` samples after it was last asked.
    /// `beats` is how long a turn is, if it keeps time with the song.
    pub(crate) fn next(
        &mut self,
        at: usize,
        n: usize,
        beats: Option<f64>,
        hz: f32,
        sr: f32,
    ) -> f64 {
        let per = match beats {
            Some(beats) => self.tempo / 60.0 / beats,
            None => f64::from(hz),
        };
        self.turns += per * n as f64 / f64::from(sr);
        if let Some(beats) = beats {
            let marks = &self.marks[..self.count];
            if let Some(&(frame, beat, tempo)) = marks.iter().rev().find(|m| m.0 as usize <= at) {
                let since = (at - frame as usize) as f64 * tempo / 60.0 / f64::from(sr);
                self.turns = (beat + since) / beats;
            }
        } else if self.turns > 1e6 {
            self.turns -= 1e6;
        }
        self.turns
    }

    /// Go on from here.
    pub(crate) fn set(&mut self, turns: f64) {
        self.turns = turns;
    }

    pub(crate) fn turns(&self) -> f64 {
        self.turns
    }

    /// The block is over, and what was said about it with it.
    pub(crate) fn done(&mut self) {
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(beat: f64, frame: u32, tempo: f64, playing: bool) -> SongPosition {
        SongPosition {
            frame,
            playing,
            recording: false,
            sample: 0,
            beat,
            tempo,
            meter: (4, 4),
            bar: 0,
            bar_start: 0.0,
            looping: None,
        }
    }

    #[test]
    fn in_time_it_is_where_the_song_is_and_stopped_it_goes_on() {
        let mut round = Round::new();
        round.song(&[at(6.0, 0, 120.0, true)]);
        assert_eq!(round.next(0, 0, Some(4.0), 1.0, 48_000.0), 1.5);
        assert_eq!(round.next(24_000, 24_000, Some(4.0), 1.0, 48_000.0), 1.75);
        round.song(&[at(0.0, 0, 120.0, false)]);
        assert_eq!(round.next(0, 24_000, Some(4.0), 1.0, 48_000.0), 2.0);
    }

    #[test]
    fn every_shape_stays_between_its_ends_and_chance_repeats() {
        for shape in Shape::ALL {
            let all: Vec<f32> = (0..4_000).map(|k| shape.after(k as f64 * 0.013)).collect();
            assert!(all.iter().all(|x| (-1.0..=1.0).contains(x)), "{shape:?}");
            let (low, high) = all
                .iter()
                .fold((0.0f32, 0.0f32), |(l, h), x| (l.min(*x), h.max(*x)));
            assert!(low < -0.9 && high > 0.9, "{shape:?}: {low} to {high}");
        }
        assert_eq!(Shape::Chance.after(3.1), Shape::Chance.after(3.9));
        assert_ne!(Shape::Chance.after(3.1), Shape::Chance.after(4.1));
    }
}
