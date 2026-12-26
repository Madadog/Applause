//! **Where the song is, to the sample.**
//!
//! The host says where a block begins and where in it the tempo changes or the
//! song jumps. From that this says which sample a beat falls on, and the answer
//! must not depend on how the song was cut into blocks: so it goes on counting
//! from the first place it was told of, and takes another only when the song is
//! somewhere it would not have got to by itself.
//!
//! A beat that falls between two samples is on the nearer, and half way between
//! them on the later, which is where the session puts a clip.
//!
//! With the song stopped it goes on at the song's own pace from where it was,
//! so what is played by hand is cut up too.

use applause_plugin::SongPosition;

/// What a position that was told changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Moved {
    /// Nothing: it is where it was going.
    On,
    /// The beats go by faster or slower from here, or the bars are other bars.
    Pace,
    /// The song is somewhere else.
    Jumped,
}

/// A bar of the song: where it began and how long it is, in quarter notes, and
/// which it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bar {
    pub start: f64,
    pub long: f64,
    pub index: i64,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Beats {
    rate: f64,
    /// The sample, by the processor's own count, where the rest is true.
    at: i64,
    beat: f64,
    /// Quarter notes a sample.
    per: f64,
    tempo: f64,
    /// The song's own sample there.
    sample: i64,
    playing: bool,
    bar: Bar,
    meter: (u16, u16),
    /// Where the song will turn back, and to where: its sample, and beats.
    turn: Option<(i64, f64, f64)>,
    told: bool,
}

impl Beats {
    pub fn new(rate: f64) -> Self {
        let tempo = 120.0;
        Self {
            rate,
            at: 0,
            beat: 0.0,
            per: tempo / (60.0 * rate),
            tempo,
            sample: 0,
            playing: false,
            bar: Bar {
                start: 0.0,
                long: 4.0,
                index: 0,
            },
            meter: (4, 4),
            turn: None,
            told: false,
        }
    }

    /// The beat at sample `time`.
    pub fn beat_at(&self, time: i64) -> f64 {
        self.beat + (time - self.at) as f64 * self.per
    }

    /// The sample `beat` falls on.
    pub fn time_of(&self, beat: f64) -> i64 {
        self.at + ((beat - self.beat) / self.per + 0.5 + 1e-6).floor() as i64
    }

    /// How many samples `beats` last.
    pub fn samples(&self, beats: f64) -> f64 {
        beats / self.per
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// The song's own sample at `time`.
    pub fn sample_at(&self, time: i64) -> i64 {
        self.sample + time - self.at
    }

    /// The bar `beat` is in, as long as the meter does not change on the way.
    pub fn bar_at(&self, beat: f64) -> Bar {
        let bars = ((beat - self.bar.start) / self.bar.long + 1e-7).floor();
        Bar {
            start: self.bar.start + bars * self.bar.long,
            index: self.bar.index + bars as i64,
            ..self.bar
        }
    }

    /// Where the stretch of `bars` bars that `beat` is in began. Stretches are
    /// counted from the beginning of the song.
    pub fn stretch(&self, beat: f64, bars: i64) -> f64 {
        let bar = self.bar_at(beat);
        bar.start - bar.index.rem_euclid(bars.max(1)) as f64 * bar.long
    }

    /// Where the song will turn back, if it will: the sample it does so on, and
    /// the beats it goes from and to.
    pub fn turn(&self) -> Option<(i64, f64, f64)> {
        let (sample, from, to) = self.turn.filter(|_| self.playing)?;
        Some((self.at + sample - self.sample, from, to))
    }

    /// The time as it will be told once the song has turned back.
    pub fn turned(&self) -> Option<Self> {
        let (at, _, to) = self.turn()?;
        Some(Self {
            at,
            beat: to,
            turn: None,
            ..*self
        })
    }

    /// The host says the song is at `p` on sample `time`.
    pub fn hear(&mut self, time: i64, p: &SongPosition) -> Moved {
        let tempo = match p.tempo.is_finite() && p.tempo > 0.0 {
            true => p.tempo.clamp(5.0, 2_000.0),
            false => self.tempo,
        };
        self.turn = p
            .looping
            .filter(|l| p.sample < l.end as i64 && l.start < l.end)
            .map(|l| (l.end as i64, l.end_beat, l.start_beat));
        let here = self.beat_at(time);
        if !p.playing {
            // It stands still where it is told to be; this goes on.
            let moved = match self.told && tempo == self.tempo && !self.playing {
                true => return Moved::On,
                false => Moved::Pace,
            };
            let beat = if self.told { here } else { p.beat };
            self.set(time, beat, tempo, p);
            return moved;
        }
        // What is told may have been put on a tick it was within half a sample
        // of, and what it was told before that may have been too. That is not
        // somewhere else.
        let near = (p.beat - here).abs() <= 1.1 * self.per.max(tempo / (60.0 * self.rate));
        let follows = self.told && self.playing && p.sample == self.sample_at(time) && near;
        if !follows {
            self.set(time, self.exactly(p, tempo), tempo, p);
            return Moved::Jumped;
        }
        let bar = self.bar_at(p.beat);
        let same = p.meter == self.meter
            && i64::from(p.bar) == bar.index
            && (p.bar_start - bar.start).abs() < 1e-6;
        if tempo == self.tempo && same {
            return Moved::On;
        }
        self.set(time, p.beat, tempo, p);
        Moved::Pace
    }

    /// Where the song is at `p` before it was put on a tick: where it would be
    /// had it gone on from where this last knew it to be, or had it been at
    /// this tempo from the beginning, whichever fits; if neither does, what it
    /// says.
    fn exactly(&self, p: &SongPosition, tempo: f64) -> f64 {
        let per = tempo / (60.0 * self.rate);
        let gone_on = self.beat + (p.sample - self.sample) as f64 * per;
        let gone_on = (self.told && tempo == self.tempo).then_some(gone_on);
        let fits = |b: &f64| (b - p.beat).abs() <= 0.501 * per;
        let steady = Some(p.sample as f64 * per);
        gone_on
            .filter(fits)
            .or(steady.filter(fits))
            .unwrap_or(p.beat)
    }

    /// Keep time by itself, at `tempo`.
    pub fn alone(&mut self, time: i64, tempo: f64) -> Moved {
        self.turn = None;
        if tempo == self.tempo && !self.playing {
            return Moved::On;
        }
        self.beat = self.beat_at(time);
        self.at = time;
        self.tempo = tempo;
        self.per = tempo / (60.0 * self.rate);
        self.playing = false;
        self.told = false;
        Moved::Pace
    }

    fn set(&mut self, time: i64, beat: f64, tempo: f64, p: &SongPosition) {
        self.at = time;
        self.beat = if beat.is_finite() { beat } else { 0.0 };
        self.tempo = tempo;
        self.per = tempo / (60.0 * self.rate);
        self.sample = p.sample;
        self.playing = p.playing;
        self.meter = p.meter;
        let long = 4.0 * f64::from(p.meter.0.max(1)) / f64::from(p.meter.1.max(1));
        let start = if p.bar_start.is_finite() {
            p.bar_start
        } else {
            0.0
        };
        self.bar = Bar {
            start,
            long,
            index: i64::from(p.bar),
        };
        self.told = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(sample: i64, beat: f64, tempo: f64) -> SongPosition {
        SongPosition {
            frame: 0,
            playing: true,
            recording: false,
            sample,
            beat,
            tempo,
            meter: (4, 4),
            bar: (beat / 4.0).floor() as i32,
            bar_start: (beat / 4.0).floor() * 4.0,
            looping: None,
        }
    }

    #[test]
    fn a_beat_is_on_the_nearer_sample_however_the_song_is_cut_up() {
        // A sixteenth at 120 is 5512 and a half samples of these.
        for block in [1, 7, 64, 512] {
            let mut b = Beats::new(44_100.0);
            let mut t = 0;
            while t < 6_000 {
                b.hear(t, &at(t, t as f64 * 120.0 / (60.0 * 44_100.0), 120.0));
                assert_eq!(b.time_of(0.25), 5_513, "in blocks of {block}");
                assert_eq!(b.time_of(0.5), 11_025);
                t += block;
            }
        }
    }

    #[test]
    fn a_jump_to_a_tick_between_two_samples_is_exact() {
        // At this tempo no beat but the first is on a sample.
        let tempo = 133.7f64;
        let per = tempo / (60.0 * 44_100.0);
        let from = (17.0 / per).round() as i64;
        let mut b = Beats::new(44_100.0);
        b.hear(0, &at(from, 17.0, tempo));
        for k in 0..64 {
            let beat = 17.0 + f64::from(k) * 0.25;
            let want = (beat / per).round() as i64 - from;
            assert_eq!(b.time_of(beat), want, "{beat}");
        }
    }

    #[test]
    fn it_knows_a_jump_from_a_change_of_pace() {
        let mut b = Beats::new(48_000.0);
        assert_eq!(b.hear(0, &at(0, 0.0, 120.0)), Moved::Jumped);
        assert_eq!(b.hear(24_000, &at(24_000, 1.0, 120.0)), Moved::On);
        assert_eq!(b.hear(48_000, &at(48_000, 2.0, 60.0)), Moved::Pace);
        assert_eq!(b.time_of(3.0), 96_000);
        assert_eq!(b.hear(60_000, &at(0, 0.0, 60.0)), Moved::Jumped);
        let mut still = at(0, 0.0, 60.0);
        still.playing = false;
        assert_eq!(b.hear(70_000, &still), Moved::Pace);
        assert_eq!(b.hear(80_000, &still), Moved::On);
        assert!((b.beat_at(108_000) - 1.0).abs() < 1e-9, "it goes on");
    }

    #[test]
    fn stretches_of_bars_are_counted_from_the_beginning() {
        let mut b = Beats::new(48_000.0);
        b.hear(0, &at(48_000 * 11, 22.0, 120.0));
        assert_eq!(b.stretch(22.0, 1), 20.0);
        assert_eq!(b.stretch(22.0, 2), 16.0);
        assert_eq!(b.stretch(24.0, 4), 16.0);
        assert_eq!(b.stretch(-1.0, 2), -8.0);
    }
}
