//! **The library in a song** — grooves, bass lines, chord parts and sections
//! written over the song's own bars, keys and chords, and put in it.
//!
//! The writing is `applause_music::recipe`'s, which knows nothing about a
//! song. A [`Ground`] is what it needs to know: where the bars are and in which
//! meter, what key it is in, and which chords go by. It is cheap to make and
//! owns what it holds, so that a whole song's worth of a bass line can be
//! written on another thread.
//!
//! [`place`] puts the result in the document and writes it again later;
//! [`sound`] says what plays it, from the list in [`cast`]; [`touch`] is what
//! the player does besides playing the notes; [`hear`] is listening to it first.
//!
//! # Where the chords come from
//!
//! A recipe with changes of its own goes over those. One without follows the
//! song. Where the song has no chords it goes on with the last there was; past
//! the last of them all, the song's chords come round again, since a part that
//! is added at the end of a song is most often more of the same. Only a song
//! with no chords anywhere has nothing to follow, and then somebody has to
//! choose: [`Ground::has_chords`].
//!
//! # The same notes every time
//!
//! What is heard is what is put in the song, and what is written again a week
//! later. So the notes depend on the recipe, the bars and the chords alone, and
//! not on which stretch was asked for: it is always written in the same
//! [blocks](Ground::blocks), counted from where the recipe began.

pub mod cast;
pub mod hear;
pub mod place;
pub mod sound;
pub mod touch;

use std::sync::Arc;

use applause_model::ids::{ClipId, TrackId};
use applause_model::Document;
pub use applause_music::catalogue::{self, Entry, Kind};
use applause_music::detect::Analysis;
pub use applause_music::drums::{Family, Piece};
pub use applause_music::grooves::PartKind;
use applause_music::harmony::Backing;
pub use applause_music::harmony::{progression, Progression, PROGRESSIONS};
pub use applause_music::param::{ParamSpec, Params};
pub use applause_music::recipe::{self, Chair, Changes, Form, Recipe};
use applause_music::ChordSpan;
pub use applause_music::PatternNote;
pub use applause_music::{Key, Mode, PitchClass};
use applause_time::{MusicalTime, TempoMap};

/// The longest stretch to write at once, in bars. A line is made in the light
/// of all of what it goes over, and takes longer than its length to make.
const BLOCK: i64 = 16;

/// A stretch of one meter.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    start: i64,
    end: i64,
    meter: (u8, u8),
}

impl Run {
    fn bar(&self) -> i64 {
        (MusicalTime::note(self.meter.1 as u32) * self.meter.0 as i64)
            .0
            .max(1)
    }
}

/// So many whole bars in one meter and one key, to be written in one go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Block {
    /// Where it begins: before its run does, if the recipe is out of step with
    /// the bars.
    at: i64,
    /// Which bar of the recipe that is.
    first: i64,
    bars: i64,
    key: Key,
    run: Run,
}

/// A song, as somebody writing a part for it hears it.
#[derive(Clone, Debug)]
pub struct Ground {
    runs: Vec<Run>,
    heard: Arc<Analysis>,
    /// From the first chord to the bar line after the last.
    chords: Option<(i64, i64)>,
}

impl Ground {
    pub fn new(tempo: &TempoMap, heard: Arc<Analysis>) -> Self {
        let mut runs: Vec<Run> = Vec::new();
        for s in tempo.segments() {
            let start = MusicalTime::from_beats(s.start_beat).0;
            let meter = (s.numer, s.denom);
            match runs.last_mut() {
                Some(r) if r.meter == meter => {}
                last => {
                    if let Some(r) = last {
                        r.end = start;
                    }
                    let end = i64::MAX / 4;
                    runs.push(Run { start, end, meter });
                }
            }
        }
        let mut ground = Self {
            runs,
            heard,
            chords: None,
        };
        let spans = &ground.heard.chords;
        ground.chords = spans.first().zip(spans.last()).map(|(a, z)| {
            let end = (z.at + z.len).0;
            let run = ground.run(end - 1);
            let bars = (end - run.start + run.bar() - 1) / run.bar();
            let first = ground.run(a.at.0);
            let into = (a.at.0 - first.start) % first.bar();
            (a.at.0 - into, run.start + bars * run.bar())
        });
        ground
    }

    /// The song without some of its clips, its harmony worked out here and now:
    /// what there is for them to follow.
    pub fn without(doc: &Document, clips: &[(TrackId, ClipId)]) -> Self {
        let heard = match clips.is_empty() {
            true => crate::harmony::of(doc),
            false => {
                let mut rest = doc.clone();
                for t in &mut rest.tracks {
                    let id = t.id;
                    t.clips.retain(|c| !clips.contains(&(id, c.id)));
                }
                crate::harmony::of(&rest)
            }
        };
        Self::new(&doc.tempo, Arc::new(heard))
    }

    /// The same, or with them after all if they are all the harmony there is.
    pub fn around(doc: &Document, clips: &[(TrackId, ClipId)]) -> Self {
        let rest = Self::without(doc, clips);
        match rest.has_chords() {
            true => rest,
            false => Self::without(doc, &[]),
        }
    }

    pub fn has_chords(&self) -> bool {
        self.chords.is_some()
    }

    pub fn meter(&self, at: MusicalTime) -> (u8, u8) {
        self.run(at.0).meter
    }

    /// The key at a place, if the song is in one.
    pub fn key(&self, at: MusicalTime) -> Option<Key> {
        let at = self.round(at.0).0;
        let keys = &self.heard.keys;
        let before = keys.partition_point(|k| k.at.0 <= at).saturating_sub(1);
        keys.get(before).map(|k| k.key)
    }

    /// The chords that go by in `from..to`, as places after `from`: for showing
    /// what is being followed.
    pub fn chords(&self, from: MusicalTime, to: MusicalTime) -> Vec<ChordSpan> {
        self.spans(from.0, to.0)
    }

    fn run(&self, at: i64) -> Run {
        let i = self.runs.partition_point(|r| r.start <= at);
        self.runs[i.max(1) - 1]
    }

    /// Where the bar that `at` is in begins.
    pub fn bar_line(&self, at: MusicalTime) -> MusicalTime {
        let run = self.run(at.0.max(0));
        let into = (at.0.max(0) - run.start) % run.bar();
        MusicalTime(at.0.max(0) - into)
    }

    /// How long `bars` bars from `at` are.
    pub fn bars(&self, at: MusicalTime, bars: u32) -> MusicalTime {
        let mut to = at.0;
        let mut left = i64::from(bars);
        while left > 0 {
            let run = self.run(to);
            let fit = (run.end - to + run.bar() - 1) / run.bar();
            let n = fit.clamp(1, left);
            to = (to + n * run.bar()).min(run.end);
            left -= n;
        }
        MusicalTime(to) - at
    }

    /// Where to read the harmony for `at`, and how far on from there it is good
    /// for.
    fn round(&self, at: i64) -> (i64, i64) {
        match self.chords {
            Some((from, to)) if at >= to => {
                let long = (to - from).max(1);
                let into = (at - to) % long;
                (from + into, long - into)
            }
            Some((_, to)) => (at, to - at),
            None => (at, i64::MAX / 4),
        }
    }

    /// The chords in `from..to`, the first of them from its very start. A gap
    /// further on is left as one, which a [`Backing`] plays through.
    fn spans(&self, from: i64, to: i64) -> Vec<ChordSpan> {
        let mut out: Vec<ChordSpan> = Vec::new();
        let mut at = from;
        while at < to && self.has_chords() {
            let (read, good) = self.round(at);
            let end = read + good.min(to - at);
            let by = at - from - read;
            let mut put = |c: &ChordSpan, start: i64, stop: i64| {
                out.push(ChordSpan {
                    at: MusicalTime(start + by),
                    len: MusicalTime(stop - start),
                    ..*c
                });
            };
            let here = self.heard.chords_in(MusicalTime(read), MusicalTime(end));
            // What was sounding before holds until something else does.
            let first = here.first().map_or(end, |c| c.at.0.max(read));
            if first > read {
                let spans = &self.heard.chords;
                let before = spans.partition_point(|c| c.at.0 <= read);
                if let Some(held) = spans.get(before.max(1) - 1) {
                    put(held, read, first);
                }
            }
            for c in here {
                put(c, c.at.0.max(read), (c.at + c.len).0.min(end));
            }
            at += good.min(to - at);
        }
        out
    }

    /// How many bars the changes are that a recipe starting at `at` goes over,
    /// if they come round soon enough to be worth ending with.
    fn changes(&self, recipe: &Recipe, at: MusicalTime) -> Option<u32> {
        if let Some(c) = &recipe.changes {
            return Some(c.bars(self.meter(at)));
        }
        let (from, to) = self.chords?;
        let bar = self.run(from).bar();
        let bars = (to - from + bar - 1) / bar;
        (bars <= BLOCK).then_some(bars as u32)
    }

    /// Once round a recipe that starts at `at`: its parts, and their bars.
    pub fn lap(&self, recipe: &Recipe, at: MusicalTime) -> Vec<(PartKind, u32)> {
        recipe.lap(self.changes(recipe, at))
    }

    /// Whole bars enough to cover `from..to`, for a recipe that starts at
    /// `origin` and comes round every `lap` bars.
    fn blocks(&self, recipe: &Recipe, origin: i64, lap: i64, from: i64, to: i64) -> Vec<Block> {
        let home = self.runs.partition_point(|r| r.start <= origin).max(1) - 1;
        // Where each run's first bar is, and which bar of the recipe.
        let mut starts = vec![(0i64, 0i64); self.runs.len()];
        for i in home..self.runs.len() {
            let run = self.runs[i];
            starts[i] = match i == home {
                true => {
                    let before = (origin - run.start + run.bar() - 1).div_euclid(run.bar());
                    (origin - before * run.bar(), -before)
                }
                false => {
                    let last = self.runs[i - 1];
                    let (at, first) = starts[i - 1];
                    let bars = (last.end - at + last.bar() - 1) / last.bar();
                    (run.start, first + bars)
                }
            };
        }
        for i in (0..home).rev() {
            let run = self.runs[i];
            let bars = (run.end - run.start + run.bar() - 1) / run.bar();
            starts[i] = (run.start, starts[i + 1].1 - bars);
        }
        let mut out = Vec::new();
        for (run, (at, first)) in self.runs.iter().zip(starts) {
            let (a, b) = (from.max(run.start), to.min(run.end));
            if a >= b {
                continue;
            }
            let bar = run.bar();
            let index = |t: i64| first + (t - at).div_euclid(bar);
            let ends = first + (run.end - at + bar - 1).div_euclid(bar);
            let mut i = index(a);
            while i <= index(b - 1) {
                let top = i.div_euclid(lap) * lap;
                let into = (i - top) / BLOCK * BLOCK;
                let start = (top + into).max(first);
                let end = (top + into + BLOCK).min(top + lap).min(ends);
                self.by_key(recipe, *run, (at - first * bar, start, end), &mut out);
                i = end;
            }
        }
        out
    }

    /// The bars `start..end` of the recipe, parted where the key changes.
    fn by_key(
        &self,
        recipe: &Recipe,
        run: Run,
        (zero, start, end): (i64, i64, i64),
        out: &mut Vec<Block>,
    ) {
        let began = out.len();
        for i in start..end {
            let at = zero + i * run.bar();
            let key = match &recipe.changes {
                Some(c) => c.key(),
                None => self.key(MusicalTime(at.max(0))).unwrap_or(HOME),
            };
            match out[began..].last_mut() {
                Some(b) if b.key == key => b.bars += 1,
                _ => out.push(Block {
                    at,
                    first: i,
                    bars: 1,
                    key,
                    run,
                }),
            }
        }
    }

    /// What everybody in `recipe` plays in `from..to` of the song, if its first
    /// bar is at `origin`: places on the song's own timeline, in order. Before
    /// its first bar it is as if it had been going round all along.
    pub fn write(
        &self,
        recipe: &Recipe,
        origin: MusicalTime,
        from: MusicalTime,
        to: MusicalTime,
    ) -> Vec<(Chair, Vec<PatternNote>)> {
        let mut out: Vec<(Chair, Vec<PatternNote>)> = recipe
            .chairs()
            .into_iter()
            .map(|c| (c, Vec::new()))
            .collect();
        let changes = self.changes(recipe, origin);
        let lap = i64::from(recipe::total(&recipe.lap(changes))).max(1);
        for b in self.blocks(recipe, origin.0, lap, from.0, to.0) {
            let bar = b.run.bar();
            let chords = match &recipe.changes {
                Some(c) => c.over(b.run.meter, b.first, b.bars as u32 + 1),
                // One bar more, to know what the last one leads to.
                None => self.spans(b.at.max(0), b.at.max(0) + (b.bars + 1) * bar),
            };
            let over = Backing::new(b.key, b.run.meter, b.bars as u32).with_chords(chords);
            for (chair, part) in recipe.play_round(&over, b.first, changes) {
                let Some((_, notes)) = out.iter_mut().find(|(c, _)| *c == chair) else {
                    continue;
                };
                notes.extend(part.notes.into_iter().filter_map(|n| {
                    let at = n.at.0 + b.at;
                    let inside = at >= from.0.max(b.run.start) && at < to.0.min(b.run.end);
                    inside.then(|| PatternNote {
                        at: MusicalTime(at),
                        len: MusicalTime(n.len.0.min(b.run.end - at)),
                        ..n
                    })
                }));
            }
        }
        for (_, notes) in &mut out {
            notes.sort_by_key(|n| (n.at, n.pitch));
        }
        out
    }
}

/// The key of a song that is in none.
pub const HOME: Key = Key::new(PitchClass(0), Mode::Major);

#[cfg(test)]
mod tests {
    use super::*;
    use applause_music::Chord;

    const BAR: i64 = 7680;

    fn analysis(chords: &[(i64, i64, &str)]) -> Arc<Analysis> {
        let spans = chords.iter().map(|&(at, len, name)| ChordSpan {
            at: MusicalTime(at * BAR),
            len: MusicalTime(len * BAR),
            chord: Chord::parse(name).unwrap(),
        });
        Arc::new(Analysis {
            chords: spans.collect(),
            keys: vec![],
            tracks: vec![],
        })
    }

    fn names(g: &Ground, from: i64, to: i64) -> Vec<(i64, i64, String)> {
        g.spans(from * BAR, to * BAR)
            .iter()
            .map(|c| (c.at.0 / BAR, c.len.0 / BAR, c.chord.name(None)))
            .collect()
    }

    #[test]
    fn past_its_last_chord_a_song_comes_round_again() {
        let song = analysis(&[(2, 1, "Am"), (3, 2, "F"), (6, 2, "G")]);
        let g = Ground::new(&TempoMap::constant(120.0), song);
        let want = |v: &[(i64, i64, &str)]| -> Vec<(i64, i64, String)> {
            v.iter().map(|&(a, b, c)| (a, b, c.to_string())).collect()
        };
        // Before the first, the first. A gap is left to whoever plays over it,
        // unless it is where they begin.
        assert_eq!(names(&g, 0, 3), want(&[(0, 2, "Am"), (2, 1, "Am")]));
        assert_eq!(names(&g, 4, 8), want(&[(0, 1, "F"), (2, 2, "G")]));
        assert_eq!(
            names(&g, 7, 12),
            want(&[(0, 1, "G"), (1, 1, "Am"), (2, 2, "F")])
        );
        assert_eq!(names(&g, 5, 7), want(&[(0, 1, "F"), (1, 1, "G")]));
        let round = names(&g, 8 + 6 * 100, 8 + 6 * 100 + 2);
        assert_eq!(round, want(&[(0, 1, "Am"), (1, 1, "F")]));
    }

    #[test]
    fn the_same_bars_come_out_whichever_stretch_is_asked_for() {
        let song = analysis(&[(0, 4, "C"), (4, 3, "Am"), (7, 1, "G7"), (8, 12, "F")]);
        let mut tempo = TempoMap::constant(120.0);
        tempo.set_meter_at(MusicalTime(12 * BAR), 3, 4);
        let g = Ground::new(&tempo, song);
        let recipe = Recipe::new("bass/walking");
        let origin = MusicalTime(3 * BAR);
        let end = MusicalTime(30 * BAR);
        let whole = g.write(&recipe, origin, MusicalTime::ZERO, end);
        let whole = &whole[0].1;
        assert!(whole.len() > 100);
        for (a, b) in [(0, 1), (3, 5), (5, 14), (11, 13), (29, 30)] {
            let (a, b) = (MusicalTime(a * BAR), MusicalTime(b * BAR));
            let some = g.write(&recipe, origin, a, b);
            let want: Vec<_> = (whole.iter().copied())
                .filter(|n| n.at >= a && n.at < b)
                .collect();
            assert_eq!(some[0].1, want, "{a:?}");
            assert!(!want.is_empty());
        }
        // Waltz time from bar 12: something on every bar line.
        let bars = (0..20).map(|i| MusicalTime(12 * BAR + i * BAR * 3 / 4));
        for at in bars {
            assert!(whole.iter().any(|n| n.at == at), "nothing at {at:?}");
        }
    }

    #[test]
    fn a_part_that_is_out_of_step_with_the_bars_still_starts_where_it_starts() {
        let g = Ground::new(&TempoMap::constant(120.0), analysis(&[(0, 8, "C")]));
        let recipe = Recipe::new("bass/walking");
        let by = MusicalTime(480);
        let long = MusicalTime(8 * BAR);
        let on = g.write(&recipe, MusicalTime::ZERO, MusicalTime::ZERO, long);
        let late = g.write(&recipe, by, by, long + by);
        assert_eq!(on[0].1.len(), late[0].1.len());
        for (a, b) in on[0].1.iter().zip(&late[0].1) {
            assert_eq!(a.at + by, b.at);
        }
    }

    #[test]
    fn bars_are_counted_across_a_change_of_meter() {
        let mut tempo = TempoMap::constant(120.0);
        tempo.set_meter_at(MusicalTime(2 * BAR), 3, 4);
        let g = Ground::new(&tempo, analysis(&[]));
        let at = MusicalTime(BAR);
        assert_eq!(g.bars(at, 3), MusicalTime(BAR + 2 * (BAR * 3 / 4)));
        assert_eq!(g.meter(MusicalTime(2 * BAR)), (3, 4));
        assert_eq!(g.bar_line(MusicalTime(2 * BAR + 5800)), {
            MusicalTime(2 * BAR + BAR * 3 / 4)
        });
        assert!(!g.has_chords());
    }
}
