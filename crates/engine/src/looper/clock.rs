//! **What time it is for the loops**: the song's, while it rolls, and one of
//! their own while it does not.
//!
//! Loops are placed in beats on a clock that never jumps while they play. With
//! the transport rolling it is the song's position plus an offset, so a lap
//! begins on the very sample a clip on that beat would, through every change of
//! tempo. With it stopped the clock runs by itself at the tempo and meter where
//! the playhead stands.
//!
//! When the song goes somewhere else — a locate, the end of the loop region —
//! the loops do not go with it. The clock keeps its place and takes up the
//! song's position *within the bar*, whichever way is shorter: round a loop
//! region of whole bars nothing moves at all, and after a locate to the middle
//! of a bar the loops are in step again within half a bar.

use crate::song::SongMap;

/// Where the transport is, for one block.
#[derive(Clone, Copy)]
pub(crate) struct Roll<'a> {
    pub map: &'a SongMap,
    pub playhead: u64,
    pub playing: bool,
}

/// What an action waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum When {
    #[default]
    Bar,
    Beat,
    /// Now, wherever that is.
    Now,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    /// Samples since the looper was first used: what a recording is measured
    /// by, whatever the beats do.
    pub abs: i64,
    /// Whether anything is keeping it going.
    pub on: bool,
    rolling: bool,
    /// The clock's beat less the song's.
    offset: f64,
    /// Beat `beat` fell on `sample` of `abs`, at `per` samples a beat.
    beat: f64,
    sample: i64,
    per: f64,
    /// A bar line, how far apart they are, and a beat of the meter.
    line: f64,
    bar: f64,
    unit: f64,
    /// The tempo was set by a loop and the document has not heard yet, so the
    /// program is not to be asked.
    pub held: bool,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            abs: 0,
            on: false,
            rolling: false,
            offset: 0.0,
            beat: 0.0,
            sample: 0,
            per: 24_000.0,
            line: 0.0,
            bar: 4.0,
            unit: 1.0,
            held: false,
        }
    }
}

impl Clock {
    /// The clock over one block.
    pub fn pulse<'a>(&self, roll: &Roll<'a>) -> Pulse<'a> {
        Pulse {
            clock: *self,
            song: (self.rolling && roll.playing).then_some((roll.map, roll.playhead as i64)),
        }
    }

    /// Begin, from nothing: on the song's own clock if it is rolling, and else
    /// on one that has a bar line here, `lead` beats from now.
    pub fn start(&mut self, roll: &Roll<'_>, lead: f64) {
        let abs = self.abs;
        *self = Self {
            abs,
            on: true,
            rolling: roll.playing,
            ..Self::default()
        };
        self.sample = abs;
        self.beat = -lead;
        self.measure(roll);
    }

    /// Whether it is running with nothing but itself to keep time by.
    pub fn alone(&self) -> bool {
        self.on && !self.rolling
    }

    /// Tempo and meter from the song where the playhead stands.
    fn measure(&mut self, roll: &Roll<'_>) {
        let at = roll.map.at(roll.playhead as i64);
        self.per = roll.map.samples_a_beat(roll.playhead as i64);
        self.bar = f64::from(at.meter.0) * 4.0 / f64::from(at.meter.1.max(1));
        self.unit = 4.0 / f64::from(at.meter.1.max(1));
    }

    /// The clock stands at `beat` now, and goes on alone from there.
    fn set(&mut self, beat: f64) {
        (self.beat, self.sample) = (beat, self.abs);
    }

    /// The transport has stopped and the loops have not.
    pub fn stopped(&mut self, roll: &Roll<'_>) {
        let was = Roll {
            playing: true,
            ..*roll
        };
        let now = self.pulse(&was).beat(0);
        // `at` gives the bar in the song's beats.
        self.line = roll.map.at(roll.playhead as i64).bar_start + self.offset;
        self.rolling = false;
        self.set(now);
        self.measure(roll);
    }

    /// The transport has started, or has gone to where it now is from where
    /// the clock was at beat `now`.
    pub fn follow(&mut self, roll: &Roll<'_>, now: f64) {
        let song = roll.map.at(roll.playhead as i64);
        let bar = f64::from(song.meter.0) * 4.0 / f64::from(song.meter.1.max(1));
        let into = song.beat - song.bar_start;
        // A bar line of the clock's own, as near as any.
        let line = match self.rolling {
            true => self.line,
            false => self.pulse(roll).line_before(now),
        };
        let bars = ((now - line - into) / bar).round();
        let to = line + bars * bar + into;
        self.offset = to - song.beat;
        self.rolling = true;
        self.held = false;
        self.line = line + bars * bar;
        self.measure(roll);
    }

    /// Remember a bar line of the block about to be played, for
    /// [`follow`](Self::follow) to go by.
    pub fn keep_line(&mut self, roll: &Roll<'_>) {
        if self.rolling && roll.playing {
            self.line = roll.map.at(roll.playhead as i64).bar_start + self.offset;
        }
    }

    /// The map or the place it is read at may have changed while the clock
    /// runs alone.
    pub fn remeasure(&mut self, roll: &Roll<'_>) {
        if self.rolling || self.held {
            return;
        }
        let pulse = self.pulse(roll);
        let (now, line) = (pulse.beat(0), pulse.line_before(pulse.beat(0)));
        self.line = line;
        self.set(now);
        self.measure(roll);
    }

    /// A recording of `samples` ending now is `beats` long, and that is the
    /// tempo from here on. It began on a bar line.
    pub fn take_tempo(&mut self, samples: i64, beats: f64) {
        self.per = samples as f64 / beats;
        (self.beat, self.sample) = (0.0, self.abs - samples);
        self.line = 0.0;
        self.held = true;
    }

    /// Beats from now until the clock is as far into its bar as the song is
    /// into the one the playhead stands in.
    pub fn until_in_step(&self, roll: &Roll<'_>) -> f64 {
        let pulse = self.pulse(roll);
        let song = roll.map.at(roll.playhead as i64);
        let now = pulse.beat(0);
        let mut at = pulse.line_before(now) + (song.beat - song.bar_start);
        while at < now - pulse.near() {
            at += self.bar;
        }
        at
    }
}

/// The clock over one block: beats to frames of it, and back.
#[derive(Clone, Copy)]
pub(crate) struct Pulse<'a> {
    clock: Clock,
    song: Option<(&'a SongMap, i64)>,
}

impl Pulse<'_> {
    /// The beat on `frame` of the block, which need not be inside it.
    #[inline]
    pub fn beat(&self, frame: i64) -> f64 {
        match self.song {
            Some((map, playhead)) => map.at(playhead + frame).beat + self.clock.offset,
            None => {
                let c = &self.clock;
                c.beat + (c.abs + frame - c.sample) as f64 / c.per
            }
        }
    }

    /// The frame a beat falls on.
    #[inline]
    pub fn frame(&self, beat: f64) -> i64 {
        match self.song {
            Some((map, playhead)) => map.sample_of(beat - self.clock.offset) - playhead,
            None => {
                let c = &self.clock;
                c.sample + ((beat - c.beat) * c.per).round() as i64 - c.abs
            }
        }
    }

    /// Nearer than this is the same place: half a sample, in beats.
    pub fn near(&self) -> f64 {
        let per = match self.song {
            Some((map, playhead)) => map.samples_a_beat(playhead),
            None => self.clock.per,
        };
        0.51 / per
    }

    /// Samples to a beat here.
    pub fn per(&self) -> f64 {
        0.51 / self.near()
    }

    /// The first line at or after `beat`.
    pub fn next(&self, beat: f64, when: When) -> f64 {
        let near = self.near();
        let step = match when {
            When::Now => return beat,
            When::Bar => self.clock.bar,
            When::Beat => self.unit(),
        };
        match (self.song, when) {
            (Some((map, _)), When::Bar) => {
                map.bar_from(beat - self.clock.offset, near) + self.clock.offset
            }
            _ => {
                let line = self.line_before(beat);
                line + ((beat - line - near) / step).ceil() * step
            }
        }
    }

    /// The bar line at or before `beat`.
    pub fn line_before(&self, beat: f64) -> f64 {
        let near = self.near();
        match self.song {
            Some((map, _)) => {
                let at = map.at(map.sample_of(beat - self.clock.offset));
                at.bar_start + self.clock.offset
            }
            None => {
                let c = &self.clock;
                c.line + ((beat - c.line + near) / c.bar).floor() * c.bar
            }
        }
    }

    /// How long a bar is at `beat`, and a beat of the meter.
    pub fn bar(&self, beat: f64) -> f64 {
        match self.song {
            Some((map, _)) => {
                let at = map.at(map.sample_of(beat - self.clock.offset));
                f64::from(at.meter.0) * 4.0 / f64::from(at.meter.1.max(1))
            }
            None => self.clock.bar,
        }
    }

    pub fn unit(&self) -> f64 {
        match self.song {
            Some((map, playhead)) => 4.0 / f64::from(map.at(playhead).meter.1.max(1)),
            None => self.clock.unit,
        }
    }

    /// The song's sample under `frame`, if the song is moving.
    pub fn song(&self, frame: i64) -> Option<i64> {
        self.song.map(|(_, playhead)| playhead + frame)
    }
}

/// The tempo a loop of `samples` sets when there is none to keep to: how many
/// beats it is, in bars of `bar` beats, for a tempo a song would have.
///
/// A power of two of bars, because that is what people play; of those the one
/// nearest to 110 bpm. One too short to be a bar of anything is fitted as a
/// bar all the same, and the tempo is then as high as it has to be.
pub fn tempo_of(samples: u64, rate: f64, bar: f64) -> (f64, f64) {
    let minutes = samples.max(1) as f64 / rate / 60.0;
    let bpm = |bars: f64| bars * bar / minutes;
    let off = |bars: f64| (bpm(bars) / 110.0).ln().abs();
    let bars = (0..8)
        .map(|k| f64::from(1 << k))
        .min_by(|a, b| off(*a).total_cmp(&off(*b)))
        .unwrap_or(1.0);
    (bars * bar, bpm(bars))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roll(map: &SongMap, playhead: u64, playing: bool) -> Roll<'_> {
        Roll {
            map,
            playhead,
            playing,
        }
    }

    #[test]
    fn alone_it_keeps_the_songs_tempo_and_never_drifts() {
        let map = SongMap::default();
        let mut clock = Clock::default();
        clock.start(&roll(&map, 0, false), 0.0);
        for _ in 0..10_000 {
            clock.abs += 64;
        }
        let pulse = clock.pulse(&roll(&map, 0, false));
        assert_eq!(pulse.frame(1000.0), 24_000_000 - 640_000);
        assert_eq!(pulse.next(26.0, When::Bar), 28.0);
        assert_eq!(pulse.next(26.5, When::Beat), 27.0);
        assert_eq!(pulse.next(28.0, When::Bar), 28.0, "on the line is now");
    }

    #[test]
    fn a_locate_moves_the_loops_by_less_than_half_a_bar() {
        let map = SongMap::default();
        let mut clock = Clock::default();
        clock.start(&roll(&map, 0, true), 0.0);
        // Not quite three beats in, the song jumps to the second beat of bar 11.
        clock.keep_line(&roll(&map, 66_000, true));
        let now = clock.pulse(&roll(&map, 66_000, true)).beat(0);
        assert_eq!(now, 2.75);
        let to = roll(&map, 41 * 24_000, true);
        clock.follow(&to, now);
        assert_eq!(clock.pulse(&to).beat(0), 1.0);
        // And by nothing round a whole number of bars.
        clock.keep_line(&to);
        let to = roll(&map, 24_000, true);
        clock.follow(&to, 1.0);
        assert_eq!(clock.pulse(&to).beat(0), 1.0);
    }

    #[test]
    fn a_first_loop_is_given_a_tempo_somebody_would_play() {
        // Two bars at 120, four at 150, and one very slow one.
        assert_eq!(tempo_of(192_000, 48_000.0, 4.0), (8.0, 120.0));
        let (beats, bpm) = tempo_of(4 * 4 * 19_200, 48_000.0, 4.0);
        assert!(beats == 16.0 && (bpm - 150.0).abs() < 1e-9, "{beats} {bpm}");
        let (beats, bpm) = tempo_of(4 * 4 * 19_200, 48_000.0, 3.0);
        assert!(beats == 12.0 && (bpm - 112.5).abs() < 1e-9, "{beats} {bpm}");
    }
}
