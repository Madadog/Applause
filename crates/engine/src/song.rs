//! Telling the processors that ask where the song is.
//!
//! The engine counts samples and has no use for a beat. A synced delay has, so
//! the compiler resolves the tempo map into a [`SongMap`], as it does the
//! metronome's grid into [`ClickSpan`](crate::ClickSpan)s: arithmetic over
//! samples, in the program, replaced whole when the tempo is edited. What comes
//! out of it goes to the processors and is read by nothing here.
//!
//! # Whose position
//!
//! **A processor is told the position of the audio it is handed.** Behind a
//! look-ahead limiter that is the playhead less the limiter's latency, and on a
//! bus less the latency of the slowest branch into it
//! ([`ProcPlan::late`](crate::ProcPlan::late)). The whole mix is heard late by
//! the same amount in the end, so a gate that follows the audio opens on the
//! beat, and one that followed the playhead would open before it.
//!
//! A late processor's song is therefore the transport's, later: when the loop
//! wraps, it is still being handed the end of the last pass, and is told so
//! until the start reaches it, part-way through a block if that is where it
//! falls. Starting from a stop there is nothing before to be handed, and it is
//! told a pre-roll instead: the beginning less its latency, rolling. Stopped,
//! nothing is on its way, and everybody is told where the playhead stands.
//!
//! # Cost
//!
//! Nothing for a processor that does not ask ([`Plugin::follows_song`]), which
//! is every built-in. Whether it does is settled when its cell is made.
//!
//! [`Plugin::follows_song`]: applause_plugin::Plugin::follows_song

use applause_plugin::{SongLoop, SongPosition};

use crate::program::Program;

/// How many positions a block can have: where it starts, and each tempo change
/// and jump inside it. More than this in ten milliseconds and the last of them
/// wait for the next block, which starts with the right one whatever happened.
const IN_A_BLOCK: usize = 16;

/// A stretch of one tempo and one meter. The last runs for ever, and the first
/// back for ever before the beginning.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongStretch {
    pub start: u64,
    /// The beat on that sample, in quarter notes.
    pub beat: f64,
    /// Quarter notes a minute.
    pub tempo: f64,
    pub meter: (u16, u16),
    /// The bar it starts in, from 0, and the beat that bar began on.
    pub bar: i32,
    pub bar_start: f64,
}

/// The song's tempo and meter over samples.
#[derive(Clone, Debug)]
pub struct SongMap {
    /// Samples a minute, which is what a tempo divides.
    minute: f64,
    grid: f64,
    stretches: Vec<SongStretch>,
}

impl Default for SongMap {
    fn default() -> Self {
        Self::new(48_000, 1, Vec::new())
    }
}

impl SongMap {
    /// `grid` is how many steps the document's positions are stated in, to a
    /// quarter note. What falls between two samples is played on the nearer,
    /// and on that sample the song is **at** it: told instead that it is a
    /// hair before the bar line, a sequencer would play the last step of the
    /// bar for one sample.
    pub fn new(sample_rate: u32, grid: u32, mut stretches: Vec<SongStretch>) -> Self {
        stretches.retain(|s| s.tempo.is_finite() && s.tempo > 0.0 && s.meter.0 > 0);
        stretches.sort_by_key(|s| s.start);
        if stretches.is_empty() {
            stretches.push(SongStretch {
                start: 0,
                beat: 0.0,
                tempo: 120.0,
                meter: (4, 4),
                bar: 0,
                bar_start: 0.0,
            });
        }
        Self {
            minute: f64::from(sample_rate.max(1)) * 60.0,
            grid: f64::from(grid.max(1)),
            stretches,
        }
    }

    /// Where the song is at `sample`, as a position standing still on the first
    /// sample of a block.
    pub fn at(&self, sample: i64) -> SongPosition {
        let exact = self.exactly(sample);
        let s = &self.stretches[self.after(sample).saturating_sub(1)];
        let near = (exact * self.grid).round() / self.grid;
        let half_a_sample = 0.500_001 * s.tempo / self.minute;
        let beat = match (exact - near).abs() <= half_a_sample {
            true => near,
            false => exact,
        };
        let per_bar = f64::from(s.meter.0) * 4.0 / f64::from(s.meter.1.max(1));
        let bars = ((beat - s.bar_start) / per_bar + 1e-9).floor();
        SongPosition {
            frame: 0,
            playing: false,
            recording: false,
            sample,
            beat,
            tempo: s.tempo,
            meter: s.meter,
            bar: s.bar.saturating_add(bars as i32),
            bar_start: s.bar_start + bars * per_bar,
            looping: None,
        }
    }

    /// Which beat it is at `sample`, whether or not one is stated there.
    fn exactly(&self, sample: i64) -> f64 {
        let s = &self.stretches[self.after(sample).saturating_sub(1)];
        s.beat + (sample - s.start as i64) as f64 * s.tempo / self.minute
    }

    /// The sample a beat falls on: [`at`](Self::at) the other way round.
    pub fn sample_of(&self, beat: f64) -> i64 {
        let s = self.stretch_at(beat);
        (s.start as f64 + (beat - s.beat) * self.minute / s.tempo).round() as i64
    }

    /// Where the place in the music that is at `sample` by the map `was` is by
    /// this one, for a song whose tempo is changed under it as it plays.
    ///
    /// What was played before `sample` lies before it, and what was not does
    /// not: between the same two steps of the grid, so that a note is neither
    /// struck again nor passed over.
    pub fn sample_from(&self, was: &SongMap, sample: u64) -> u64 {
        let beat = was.at(sample as i64).beat;
        let near = (beat * self.grid).round();
        let at = |step: f64| self.sample_of(step / self.grid);
        let ahead = was.sample_of(near / self.grid) - sample as i64;
        if ahead == 0 {
            return at(near).max(0) as u64;
        }
        let next = if ahead > 0 { near } else { near + 1.0 };
        let (from, until) = (at(next - 1.0) + 1, at(next) - 1);
        self.sample_of(beat).min(until).max(from).max(0) as u64
    }

    /// Whether the song is at the same place at `sample` by both maps, and goes
    /// on from there at the same tempo.
    pub(crate) fn agrees_at(&self, other: &SongMap, sample: u64) -> bool {
        let stretch = |m: &SongMap| m.stretches[m.after(sample as i64).saturating_sub(1)];
        let (a, b) = (stretch(self), stretch(other));
        (a.start, a.beat, a.tempo) == (b.start, b.beat, b.tempo)
    }

    pub(crate) fn same_rate(&self, other: &SongMap) -> bool {
        self.minute == other.minute
    }

    /// The step of the grid at `sample`, or the nearest.
    pub(crate) fn step_at(&self, sample: u64) -> i64 {
        (self.at(sample as i64).beat * self.grid).round() as i64
    }

    /// Samples to a quarter note at `sample`.
    pub(crate) fn samples_a_beat(&self, sample: i64) -> f64 {
        let s = &self.stretches[self.after(sample).saturating_sub(1)];
        self.minute / s.tempo
    }

    /// The bar line at `beat`, or the first one after it: what is nearer than
    /// `near` counts as on it.
    pub(crate) fn bar_from(&self, beat: f64, near: f64) -> f64 {
        let s = self.stretch_at(beat + near);
        let per_bar = f64::from(s.meter.0) * 4.0 / f64::from(s.meter.1.max(1));
        let bars = ((beat - s.bar_start - near) / per_bar).ceil();
        let line = s.bar_start + bars * per_bar;
        // A change of meter starts a bar of its own, wherever it comes.
        let cut = self
            .stretches
            .iter()
            .find(|n| n.beat > beat + near && n.bar_start >= n.beat - near)
            .map(|n| n.beat);
        match cut {
            Some(cut) if cut < line => cut,
            _ => line,
        }
    }

    fn stretch_at(&self, beat: f64) -> &SongStretch {
        let after = self.stretches.partition_point(|s| s.beat <= beat);
        &self.stretches[after.saturating_sub(1)]
    }

    /// How many stretches have started by `sample`.
    fn after(&self, sample: i64) -> usize {
        self.stretches.partition_point(|s| s.start as i64 <= sample)
    }

    /// The first change of tempo or meter after `sample`.
    fn next_change(&self, sample: i64) -> Option<i64> {
        Some(self.stretches.get(self.after(sample).max(1))?.start as i64)
    }
}

/// What a program says of the song. Made by the builder.
#[derive(Clone, Debug, Default)]
pub(crate) struct SongPlan {
    pub(crate) map: SongMap,
    pub(crate) looping: Option<SongLoop>,
    /// From and until where a take is being recorded, if anything is armed to.
    pub(crate) records: Option<(u64, u64)>,
}

impl SongPlan {
    pub(crate) fn new(map: SongMap, looping: Option<(u64, u64)>) -> Self {
        let looping = looping.map(|(start, end)| SongLoop {
            start,
            end,
            start_beat: map.at(start as i64).beat,
            end_beat: map.at(end as i64).beat,
        });
        Self {
            map,
            looping,
            records: None,
        }
    }

    /// Something records between `from` and `until`.
    pub(crate) fn recording(&mut self, from: u64, until: u64) {
        let (a, b) = self.records.unwrap_or((from, until));
        self.records = Some((a.min(from), b.max(until)));
    }
}

/// The transport, as this block finds it.
pub(crate) struct Block<'a> {
    pub(crate) program: &'a Program,
    pub(crate) playhead: u64,
    pub(crate) playing: bool,
    /// A bounce does not loop and does not record, and says neither.
    pub(crate) offline: bool,
    pub(crate) frames: usize,
}

/// The transport left `from` for somewhere else, `ago` samples before now.
#[derive(Clone, Copy)]
struct Jump {
    from: u64,
    ago: u64,
}

/// The engine's part in it: the last jump, for those still being handed what
/// came before it, and room for the answer.
pub(crate) struct Song {
    jump: Option<Jump>,
    told: Vec<SongPosition>,
    /// How late `told` is for, this block. Nearly everything in a project is as
    /// late as everything else.
    late: Option<u32>,
    /// Whether the beats in it are the exact ones.
    exact: bool,
}

impl Song {
    pub(crate) fn new() -> Self {
        Self {
            jump: None,
            told: Vec::with_capacity(IN_A_BLOCK),
            late: None,
            exact: false,
        }
    }

    /// A new block: the last one's answers are no use.
    pub(crate) fn begin(&mut self) {
        self.late = None;
    }

    /// A new block, and the transport has been where it has for `other`.
    pub(crate) fn follow(&mut self, other: &Song) {
        self.jump = other.jump;
        self.begin();
    }

    /// The transport rolled on by `frames`.
    pub(crate) fn rolled(&mut self, frames: usize) {
        if let Some(j) = &mut self.jump {
            j.ago += frames as u64;
        }
    }

    /// The transport is about to leave `from`.
    ///
    /// Only the last jump is remembered. A loop shorter than a processor's
    /// latency has it told of one pass before the last, which is bars it was
    /// handed the audio of, if not the right time round.
    pub(crate) fn jumped(&mut self, from: u64, playing: bool) {
        self.jump = playing.then_some(Jump { from, ago: 0 });
    }

    /// The transport started or stopped, so nothing from before is on its way.
    pub(crate) fn restarted(&mut self) {
        self.jump = None;
    }

    /// What to tell a processor whose audio is `late` samples behind the
    /// playhead: at least one position, at frame 0.
    pub(crate) fn told(&mut self, block: &Block<'_>, late: u32) -> &[SongPosition] {
        if self.late != Some(late) || self.exact {
            self.late = Some(late);
            self.exact = false;
            self.work_out(block, i64::from(late));
        }
        &self.told
    }

    /// What to tell one that puts notes in the song itself, and so has to know
    /// where between two samples a beat is: from the nearest beat there is a
    /// note could be a sample off, one way in one block and the other in the
    /// next.
    pub(crate) fn told_exactly(&mut self, block: &Block<'_>) -> &[SongPosition] {
        if self.late != Some(0) || !self.exact {
            self.late = Some(0);
            self.exact = true;
            self.work_out(block, 0);
            for at in &mut self.told {
                at.beat = block.program.song().map.exactly(at.sample);
            }
        }
        &self.told
    }

    fn work_out(&mut self, block: &Block<'_>, late: i64) {
        self.told.clear();
        let plan = block.program.song();
        let here = block.playhead as i64;
        if !block.playing {
            let at = plan.map.at(here);
            self.push(block, at, 0);
            return;
        }
        // How much of the block is still from before the jump.
        let before = self.jump.map_or(0, |j| late - j.ago as i64);
        let before = before.clamp(0, block.frames as i64);
        if let (Some(jump), true) = (self.jump, before > 0) {
            let at = jump.from as i64 - (late - jump.ago as i64);
            self.run(block, at, 0, before);
        }
        self.run(block, here - late + before, before, block.frames as i64);
    }

    /// A stretch of the block, `from..until`, that starts at `sample`.
    fn run(&mut self, block: &Block<'_>, mut sample: i64, mut from: i64, until: i64) {
        let map = &block.program.song().map;
        while from < until && self.told.len() < IN_A_BLOCK {
            self.push(block, map.at(sample), from);
            let Some(next) = map.next_change(sample) else {
                return;
            };
            from += next - sample;
            sample = next;
        }
    }

    fn push(&mut self, block: &Block<'_>, at: SongPosition, frame: i64) {
        let plan = block.program.song();
        let live = block.playing && !block.offline;
        let within = |(a, b): (u64, u64)| (a..b).contains(&block.playhead);
        self.told.push(SongPosition {
            frame: frame as u32,
            playing: block.playing,
            recording: live && plan.records.is_some_and(within),
            looping: plan.looping.filter(|_| !block.offline),
            ..at
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> SongMap {
        let s = |start, beat, tempo, meter, bar, bar_start| SongStretch {
            start,
            beat,
            tempo,
            meter,
            bar,
            bar_start,
        };
        SongMap::new(
            48_000,
            1920,
            vec![
                s(0, 0.0, 117.0, (4, 4), 0, 0.0),
                // Eight beats at 117: 196923.08 samples.
                s(196_923, 8.0, 90.0, (4, 4), 2, 8.0),
                // A change of meter two beats into bar 4.
                s(388_923, 14.0, 90.0, (3, 4), 4, 14.0),
            ],
        )
    }

    #[test]
    fn a_beat_and_its_sample_are_each_others() {
        let map = map();
        for n in 0..2000 {
            let beat = f64::from(n) / 48.0;
            let sample = map.sample_of(beat);
            let back = map.at(sample).beat;
            assert!((back - beat).abs() < 1e-9, "{beat} -> {sample} -> {back}");
        }
    }

    #[test]
    fn a_song_whose_tempo_changes_has_played_what_it_had_played() {
        let (was, grid) = (map(), 1920.0);
        for tempo in [20.0, 89.0, 117.0, 118.0, 300.0] {
            let mut all = was.stretches.clone();
            all[0].tempo = tempo;
            for k in 1..3 {
                let (a, b) = (all[k - 1], all[k].beat);
                all[k].start = a.start + ((b - a.beat) * 60.0 * 48_000.0 / a.tempo).round() as u64;
            }
            let is = SongMap::new(48_000, 1920, all);
            for sample in (0..400_000).step_by(37) {
                let now = is.sample_from(&was, sample) as i64;
                let step = (was.at(sample as i64).beat * grid).round();
                for k in -2..=2 {
                    let beat = (step + f64::from(k)).max(0.0) / grid;
                    let (before, after) = (was.sample_of(beat), is.sample_of(beat));
                    assert_eq!(
                        before < sample as i64,
                        after < now,
                        "beat {beat} at {tempo}, from {sample} to {now}"
                    );
                }
            }
        }
        // To itself, it is where it was.
        for sample in (0..400_000).step_by(41) {
            assert_eq!(was.sample_from(&was, sample), sample);
        }
    }

    #[test]
    fn the_next_bar_is_the_songs() {
        let map = map();
        for (from, to) in [
            (0.0, 0.0),
            (0.1, 4.0),
            (4.0, 4.0),
            (7.9, 8.0),
            (12.5, 14.0),
            (14.5, 17.0),
        ] {
            assert_eq!(map.bar_from(from, 1e-6), to, "from {from}");
        }
    }
}
