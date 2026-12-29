//! The tempo map: the bridge between **musical time** (beats, bars) and
//! **sample time**.
//!
//! Musical time is authoritative — clips, automation, and MIDI are positioned
//! in *beats*, and sample positions are *derived* for a given sample rate.
//! This crate owns that derivation, and is the only place the conversion
//! happens.
//!
//! A [`TempoMap`] is a piecewise-constant BPM curve over the timeline, anchored
//! in beats: a sorted list of [`TempoSegment`]s, the first always at beat 0.
//! Within a segment the tempo is constant, so converting beats to samples is a
//! simple per-segment integral (samples-per-beat is constant), added to the sum
//! of the segments before it. The inverse reads the same sums, so the two
//! directions round-trip to within rounding error. The map keeps the sums, and
//! finds the segment by binary search: a question costs about the same whether
//! the tempo changes twice or two thousand times.
//!
//! # Ramps
//!
//! A segment can go gradually to the tempo of the next. Then there are two ways
//! to read a map: [`segments`](TempoMap::segments), what is written and edited,
//! and [`steps`](TempoMap::steps), what is played, in which every ramp is many
//! small segments of one tempo each. All the conversions here are over the
//! steps, so whoever asks where a beat is has ramps right without knowing of
//! them. `ramp.rs` says how they are cut.
//!
//! # Two vocabularies for position
//!
//! [`MusicalTime`] — integer ticks at [`PPQN`] — is what a *document* stores:
//! exact, sortable, comparable, and unchanged by a save/load round trip. `f64`
//! beats remain the currency of the tempo integrals themselves, where a
//! position is being turned into a number of samples and fractional beats are
//! the whole point.
//!
//! Every `*_ticks` method below is the same integral as its `f64` twin,
//! reached through one conversion at the edge — so there is still exactly one
//! definition of where a segment boundary falls, which is what makes the round
//! trip stable.
//!
//! # Bars
//!
//! Bars follow the meter, not the tempo. A segment that changes the meter
//! starts a new bar where it begins — cutting the bar before it short, if it
//! lands part-way through one — and a segment that changes only the tempo
//! leaves the bars alone. Bars are numbered on from the start, short ones
//! included, so bar 17 is one place however the map changes around it.

// Named for its manifest alone: see `crates/one-build/Cargo.toml`.
use applause_one_build as _;

use serde::{Deserialize, Serialize};

mod musical;
mod ramp;
mod stretches;
mod totals;
pub use musical::{BarBeat, MusicalTime, PPQN};
pub use stretches::Stretch;
use totals::{last_of, Totals};

/// Lowest tempo we allow; also the fallback when a non-finite/0/negative BPM is
/// supplied. Keeps samples-per-beat finite so the integrals never blow up.
const MIN_BPM: f64 = 1.0;
/// Highest tempo we allow. Far above any musical use; just guards the math.
const MAX_BPM: f64 = 1_000_000.0;

/// One constant-tempo span of the timeline, positioned in beats.
///
/// A segment takes effect at `start_beat` and runs until the next segment's
/// `start_beat` (or forever, if it's the last). Segment 0 always starts at beat
/// 0. The time signature is carried per-segment so bar/beat queries use the
/// meter in force at a position.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TempoSegment {
    /// Beat at which this tempo takes effect (segment 0 is always `0.0`).
    pub start_beat: f64,
    /// Tempo of this span, in quarter-notes per minute.
    pub bpm: f64,
    /// Time-signature numerator (beats per bar), for bar/beat helpers.
    pub numer: u8,
    /// Time-signature denominator (note value that gets one beat).
    pub denom: u8,
    /// Whether the tempo goes gradually from this one to the next segment's,
    /// evenly in beats, rather than holding until there. The last segment has
    /// nowhere to go, and holds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ramp: bool,
}

impl TempoSegment {
    /// Samples that elapse over one quarter-note beat of this segment, at
    /// `sample_rate`. Kept as `f64`; rounding happens once at the public edge.
    fn samples_per_beat(&self, sample_rate: u32) -> f64 {
        f64::from(sample_rate) * 60.0 / self.bpm
    }
}

/// A stretch of the timeline in one meter: from the start, or from a segment
/// that changes the meter, to the next such segment. A segment that changes
/// only the tempo starts none.
#[derive(Clone, Copy, Debug)]
struct Run {
    start: MusicalTime,
    numer: u8,
    denom: u8,
    /// How many bars come before it, a short one included.
    bars_before: i64,
}

impl Run {
    /// The stretch the map starts with.
    fn first(s: &TempoSegment) -> Self {
        Run {
            start: MusicalTime::ZERO,
            numer: s.numer,
            denom: s.denom,
            bars_before: 0,
        }
    }

    /// The stretch after this one, in the meter of `s`, which starts at `start`.
    fn then(self, s: &TempoSegment, start: MusicalTime) -> Self {
        // A bar the change cuts short is still a bar.
        let len = (start - self.start).0.max(0);
        let bars = (len + self.per_bar() - 1) / self.per_bar();
        Run {
            start,
            numer: s.numer,
            denom: s.denom,
            bars_before: self.bars_before + bars,
        }
    }

    fn meter(&self) -> (u8, u8) {
        (self.numer, self.denom)
    }

    fn per_bar(&self) -> i64 {
        (MusicalTime::note(self.denom as u32) * self.numer as i64)
            .0
            .max(1)
    }
}

/// A tempo map: piecewise-constant BPM over the (musical) timeline, with
/// [ramps](crate#ramps) between the pieces where they are asked for, positioned
/// in beats. Converts between beats and samples for a given sample rate.
///
/// Invariants (established by [`TempoMap::new`] and upheld by [`TempoMap::set_tempo`]):
/// the segments are sorted by `start_beat`, the first is at beat `0.0`, and
/// every `bpm` is finite and within `[MIN_BPM, MAX_BPM]`.
///
/// So is one that is read from a file, whatever the file has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written")]
pub struct TempoMap {
    /// Sorted segments; `segments[0].start_beat == 0.0` always.
    segments: Vec<TempoSegment>,
    /// What they add up to.
    #[serde(skip)]
    totals: Totals,
}

/// A map as a file has it.
#[derive(Deserialize)]
struct Written {
    segments: Vec<TempoSegment>,
}

impl From<Written> for TempoMap {
    fn from(it: Written) -> Self {
        Self::new(it.segments)
    }
}

impl Default for TempoMap {
    fn default() -> Self {
        Self::constant(120.0)
    }
}

impl TempoMap {
    /// A single 4/4 segment at beat 0 with the given tempo.
    pub fn constant(bpm: f64) -> Self {
        Self::new(vec![TempoSegment {
            start_beat: 0.0,
            bpm,
            numer: 4,
            denom: 4,
            ramp: false,
        }])
    }

    /// Build from arbitrary segments, normalizing to the map's invariants:
    /// sort by `start_beat`, prepend a default `120` 4/4 segment if none starts
    /// at beat 0, and clamp every BPM to a sane positive range (so a `0`,
    /// negative, or non-finite tempo can't poison the integrals).
    pub fn new(mut segments: Vec<TempoSegment>) -> Self {
        // Sort by where each segment begins. `total_cmp` keeps NaN from making
        // the order inconsistent (it sinks to the end rather than vanishing).
        // One further on than any song gets is where no beat can be.
        segments.retain(|s| !(s.start_beat.is_finite() && s.start_beat.abs() > 1e11));
        segments.sort_by(|a, b| a.start_beat.total_cmp(&b.start_beat));

        for seg in &mut segments {
            seg.bpm = sane_bpm(seg.bpm);
            // A zero/garbage meter would break bar math; fall back to 4/4.
            if seg.numer == 0 {
                seg.numer = 4;
            }
            if seg.denom == 0 {
                seg.denom = 4;
            }
        }

        // Guarantee a segment anchored at beat 0. If the earliest segment starts
        // later (or there are none), prepend a default tempo so position 0 is
        // always defined.
        let needs_anchor = match segments.first() {
            None => true,
            Some(s) => s.start_beat > 0.0,
        };
        if needs_anchor {
            segments.insert(
                0,
                TempoSegment {
                    start_beat: 0.0,
                    bpm: 120.0,
                    numer: 4,
                    denom: 4,
                    ramp: false,
                },
            );
        } else {
            // The earliest segment is at (or, defensively, just below) beat 0;
            // pin it exactly to 0 so the anchor invariant is literal.
            segments[0].start_beat = 0.0;
        }

        Self {
            segments,
            totals: Totals::default(),
        }
    }

    /// Read-only view of the underlying segments (sorted, first at beat 0).
    /// They are what is written: what is played are the [`steps`](Self::steps).
    pub fn segments(&self) -> &[TempoSegment] {
        &self.segments
    }

    /// The segments with every ramp cut into small ones of one tempo each: the
    /// map as it is played. The [module docs](crate#ramps) say more.
    pub fn steps(&self) -> &[TempoSegment] {
        self.totals.steps(&self.segments)
    }

    /// Index of the segment in force at `beat`: the last one whose `start_beat`
    /// is `<= beat`. Beats before 0 (or NaN) map to segment 0.
    fn segment_index(&self, beat: f64) -> usize {
        last_of(&self.segments, |s| s.start_beat <= beat)
    }

    /// The same of the [`steps`](Self::steps).
    fn step_index(&self, beat: f64) -> usize {
        let segment = self.segment_index(beat);
        self.totals.step_at(&self.segments, segment, beat)
    }

    /// The tempo (BPM) in force at `beat`: in a ramp, what it has got to there.
    pub fn bpm_at(&self, beat: f64) -> f64 {
        let i = self.segment_index(beat);
        self.segments[i].bpm_towards(self.segments.get(i + 1), beat)
    }

    /// Convert a beat position to a sample position by integrating tempo across
    /// the steps it spans. Rounds once, at the end.
    ///
    /// Negative or non-finite `beats` clamp to 0.
    pub fn beats_to_samples(&self, beats: f64, sample_rate: u32) -> u64 {
        round_to_u64(self.beats_to_samples_f64(beats, sample_rate))
    }

    /// The unrounded forward map. Kept private so both public directions share
    /// exactly one definition of where the segment boundaries land in samples,
    /// which is what makes the round-trip stable.
    fn beats_to_samples_f64(&self, beats: f64, sample_rate: u32) -> f64 {
        if !beats.is_finite() || beats <= 0.0 {
            return 0.0;
        }
        // Most songs have one tempo, and then there is nothing to add up.
        if let [s] = self.segments[..] {
            return (beats - s.start_beat) * s.samples_per_beat(sample_rate);
        }
        let steps = self.steps();
        let i = self.step_index(beats);
        let before = |sums: &[f64]| sums[i];
        self.totals.samples(steps, sample_rate, before)
            + (beats - steps[i].start_beat) * steps[i].samples_per_beat(sample_rate)
    }

    /// Convert a sample position back to a beat position — the monotonic inverse
    /// of [`beats_to_samples`](Self::beats_to_samples), interpolated within the
    /// step the sample lands in. Saturating: any sample maps to a finite beat.
    pub fn samples_to_beats(&self, samples: u64, sample_rate: u32) -> f64 {
        self.samples_f64_to_beats(samples as f64, sample_rate)
    }

    /// The same, of a position that may lie between two samples.
    fn samples_f64_to_beats(&self, target: f64, sample_rate: u32) -> f64 {
        if target <= 0.0 {
            return 0.0;
        }
        if let [s] = self.segments[..] {
            return s.start_beat + target / s.samples_per_beat(sample_rate);
        }
        let steps = self.steps();
        let (i, before) = self.totals.samples(steps, sample_rate, |sums| {
            let i = last_of(sums, |s| *s <= target);
            (i, sums[i])
        });
        steps[i].start_beat + (target - before) / steps[i].samples_per_beat(sample_rate)
    }

    /// Quarter-note beats per bar at `beat`: `numer * (4 / denom)`.
    ///
    /// Beats here are quarter-notes (the unit of `bpm`), so a 6/8 bar — six
    /// eighth-notes — is `6 * 4/8 = 3` quarter-note beats long.
    pub fn beats_per_bar(&self, beat: f64) -> f64 {
        let seg = self.segments[self.segment_index(beat)];
        f64::from(seg.numer) * (4.0 / f64::from(seg.denom))
    }

    /// The time signature `(numerator, denominator)` in force at `beat` — e.g.
    /// `(7, 8)` for 7/8 — for display in the transport bar. (`beats_per_bar` collapses
    /// the meter to a quarter-note count, which can't be shown back as "7/8".)
    pub fn time_sig_at(&self, beat: f64) -> (u8, u8) {
        let seg = self.segments[self.segment_index(beat)];
        (seg.numer, seg.denom)
    }

    /// `(bar index from 0, beat within the bar)` for `beat`, using the meter in
    /// force there. Bars as the [module docs](crate#bars) count them.
    pub fn bar_beat(&self, beat: f64) -> (u32, f64) {
        let beat = if beat.is_finite() { beat.max(0.0) } else { 0.0 };
        let run = self.run_at(MusicalTime::from_beats(beat));
        let per_bar = f64::from(run.numer) * (4.0 / f64::from(run.denom));
        let into = (beat - run.start.beats()).max(0.0);
        let bar = (into / per_bar).floor();
        let within = into - bar * per_bar;
        // `bar` is non-negative and finite (per_bar >= ~0.5 always); clamp into
        // u32 range defensively for absurd inputs.
        let bar = (run.bars_before as f64 + bar).clamp(0.0, f64::from(u32::MAX)) as u32;
        (bar, within)
    }

    /// The stretch of one meter that `at` is in.
    fn run_at(&self, at: MusicalTime) -> Run {
        let runs = self.totals.runs(&self.segments);
        runs[last_of(runs, |r| r.start <= at)]
    }

    /// The first bar line after `at`: a bar's length on, or sooner where a
    /// meter change cuts the bar short.
    pub fn next_bar(&self, at: MusicalTime) -> MusicalTime {
        self.start_of_bar(self.bar_beat_at(at).bar.saturating_add(1))
    }

    /// Where bar `bar` begins, counting from 1 as the clock does. Bar 0 is
    /// read as bar 1.
    pub fn start_of_bar(&self, bar: u32) -> MusicalTime {
        let index = i64::from(bar.max(1) - 1);
        let runs = self.totals.runs(&self.segments);
        let run = runs[last_of(runs, |r| r.bars_before <= index)];
        run.start + MusicalTime(run.per_bar() * (index - run.bars_before))
    }

    /// Insert a tempo change at `start_beat`, or replace one already there. One
    /// put into a ramp is a corner of it: it goes there, and on from there.
    ///
    /// A negative/non-finite `start_beat` targets beat 0 (replacing the anchor's
    /// tempo). The map is re-normalized, so its invariants always hold after.
    pub fn set_tempo(&mut self, start_beat: f64, bpm: f64) {
        let start_beat = if start_beat.is_finite() {
            start_beat.max(0.0)
        } else {
            0.0
        };
        let bpm = sane_bpm(bpm);
        // Inherit the meter from whatever segment is in force at this position,
        // so a bare tempo edit doesn't silently reset the time signature.
        let around = self.segments[self.segment_index(start_beat)];

        // Replace an existing segment that starts exactly here, else add one.
        if let Some(seg) = self
            .segments
            .iter_mut()
            .find(|s| s.start_beat == start_beat)
        {
            seg.bpm = bpm;
        } else {
            self.segments.push(TempoSegment {
                start_beat,
                bpm,
                ..around
            });
        }
        // Re-run normalization to keep everything sorted/anchored/clamped.
        *self = Self::new(std::mem::take(&mut self.segments));
    }

    /// Set the time signature (`numer`/`denom`) at `start_beat`, editing the
    /// segment already there or inserting a new one that **inherits the tempo**
    /// in force at that beat (so a bare meter edit doesn't reset the BPM — the
    /// mirror of [`set_tempo`](Self::set_tempo), which inherits the meter).
    ///
    /// A negative/non-finite `start_beat` targets beat 0 (the anchor). A zero
    /// numerator or denominator falls back to 4 (normalization in
    /// [`new`](Self::new) enforces this too). The map is re-normalized so its
    /// invariants always hold after.
    pub fn set_meter(&mut self, start_beat: f64, numer: u8, denom: u8) {
        let start_beat = if start_beat.is_finite() {
            start_beat.max(0.0)
        } else {
            0.0
        };
        let numer = if numer == 0 { 4 } else { numer };
        let denom = if denom == 0 { 4 } else { denom };
        // Inherit the tempo from whatever segment is in force here, so a bare
        // meter edit doesn't silently reset the BPM. In a ramp that is what it
        // has got to, and it goes on from there.
        let bpm = self.bpm_at(start_beat);
        let ramp = self.segments[self.segment_index(start_beat)].ramp;
        if let Some(seg) = self
            .segments
            .iter_mut()
            .find(|s| s.start_beat == start_beat)
        {
            seg.numer = numer;
            seg.denom = denom;
        } else {
            self.segments.push(TempoSegment {
                start_beat,
                bpm,
                numer,
                denom,
                ramp,
            });
        }
        *self = Self::new(std::mem::take(&mut self.segments));
    }

    // -----------------------------------------------------------------------
    // Tick-native surface
    //
    // What a document-facing caller should reach for. Each is its `f64` twin
    // with a conversion at the edge, so the two can't drift apart: there is
    // still one integral, one definition of where a segment starts, and one
    // rounding point.
    // -----------------------------------------------------------------------

    /// Sample position of a musical position, at `sample_rate`.
    pub fn ticks_to_samples(&self, at: MusicalTime, sample_rate: u32) -> u64 {
        self.beats_to_samples(at.beats(), sample_rate)
    }

    /// The inverse: which musical position a sample lands on.
    ///
    /// Rounds to the nearest tick, so a round trip through samples is stable to
    /// within one tick — about 0.16 ms at 120 bpm, three orders of magnitude
    /// finer than anything a person can place by hand.
    pub fn samples_to_ticks(&self, samples: u64, sample_rate: u32) -> MusicalTime {
        MusicalTime::from_beats(self.samples_to_beats(samples, sample_rate))
    }

    /// How many seconds into the song a position is. One before the start is as
    /// long before it as the tempo there makes it.
    pub fn seconds_at(&self, at: MusicalTime) -> f64 {
        // A second is what a rate of one has one sample of.
        match at.0 < 0 {
            true => at.beats() * self.steps()[0].samples_per_beat(1),
            false => self.beats_to_samples_f64(at.beats(), 1),
        }
    }

    /// The beat so many seconds into the song: the inverse of
    /// [`seconds_at`](Self::seconds_at), between two ticks where it falls there.
    pub fn beat_at_seconds(&self, seconds: f64) -> f64 {
        match seconds < 0.0 {
            true => seconds / self.steps()[0].samples_per_beat(1),
            false => self.samples_f64_to_beats(seconds, 1),
        }
    }

    /// The changes that are played between the two ends of `range`, the
    /// [`steps`](Self::steps) of a ramp among them.
    pub fn changes_in(&self, range: &std::ops::Range<MusicalTime>) -> &[TempoSegment] {
        between(self.steps(), range)
    }

    /// The changes that are written between the two ends of `range`, of which a
    /// ramp is one.
    pub fn segments_in(&self, range: &std::ops::Range<MusicalTime>) -> &[TempoSegment] {
        between(&self.segments, range)
    }

    /// The tempo in force at a musical position.
    pub fn bpm_at_tick(&self, at: MusicalTime) -> f64 {
        self.bpm_at(at.beats())
    }

    /// The time signature `(numerator, denominator)` in force at a position.
    pub fn time_sig_at_tick(&self, at: MusicalTime) -> (u8, u8) {
        self.time_sig_at(at.beats())
    }

    /// How long one bar is, in ticks, under the meter in force at `at`.
    ///
    /// Exact for every meter whose denominator divides `4 * PPQN` — which is
    /// every meter anyone writes — so bar lines are grid lines and a "snap to
    /// bar" lands on one.
    pub fn ticks_per_bar(&self, at: MusicalTime) -> MusicalTime {
        let (numer, denom) = self.time_sig_at_tick(at);
        MusicalTime::note(denom as u32) * numer as i64
    }

    /// A position as a transport clock reads it: bar, beat within the bar, and
    /// tick within the beat, all **1-based** except the tick. Bars as the
    /// [module docs](crate#bars) count them.
    ///
    /// **Not** identical to [`bar_beat`](Self::bar_beat) in compound meters,
    /// and deliberately so: that one reports the position within the bar in
    /// *quarter-notes*, so the third eighth of a 6/8 bar reads as beat 1.0.
    /// Here a beat is the meter's own denominator, so it reads as beat 3 —
    /// which is what the musician counting the bar is saying out loud, and what
    /// Ardour's clock shows.
    pub fn bar_beat_at(&self, at: MusicalTime) -> BarBeat {
        let run = self.run_at(at);
        let beat_len = MusicalTime::note(run.denom as u32).0.max(1);
        let per_bar = run.per_bar();

        let into = (at - run.start).at_least_zero().0;
        let bar = run.bars_before + into / per_bar;
        let within_bar = into % per_bar;
        let beat = within_bar / beat_len;
        let tick = within_bar % beat_len;

        BarBeat {
            bar: (bar + 1).clamp(0, u32::MAX as i64) as u32,
            beat: (beat + 1).clamp(0, u32::MAX as i64) as u32,
            tick: tick.clamp(0, u32::MAX as i64) as u32,
        }
    }

    /// Insert or replace a tempo change at a musical position — the tick-native
    /// [`set_tempo`](Self::set_tempo).
    pub fn set_tempo_at(&mut self, at: MusicalTime, bpm: f64) {
        self.set_tempo(at.beats(), bpm);
    }

    /// Set the time signature at a musical position — the tick-native
    /// [`set_meter`](Self::set_meter).
    pub fn set_meter_at(&mut self, at: MusicalTime, numer: u8, denom: u8) {
        self.set_meter(at.beats(), numer, denom);
    }

    /// Have the tempo set at `at` go gradually to the next one, or hold until
    /// there. Returns whether one is set exactly there.
    pub fn set_ramp_at(&mut self, at: MusicalTime, ramp: bool) -> bool {
        let start = at.beats();
        let Some(i) = self.segments.iter().position(|s| s.start_beat == start) else {
            return false;
        };
        self.segments[i].ramp = ramp;
        self.totals = Totals::default();
        true
    }

    /// Remove the tempo segment starting at a musical position — the tick-native
    /// [`remove_segment`](Self::remove_segment).
    pub fn remove_segment_at(&mut self, at: MusicalTime) -> bool {
        self.remove_segment(at.beats())
    }

    /// Remove the tempo segment that starts exactly at `start_beat`, returning
    /// whether one was found and removed.
    ///
    /// The beat-0 anchor is structural (position 0 must always have a defined
    /// tempo), so a request to remove it — or any non-positive/non-finite beat —
    /// is a no-op that returns `false`. Removing an interior segment lets the
    /// previous segment's tempo, or its ramp, extend across the gap; the map is
    /// re-normalized so its invariants still hold.
    pub fn remove_segment(&mut self, start_beat: f64) -> bool {
        if !start_beat.is_finite() || start_beat <= 0.0 {
            return false;
        }
        match self
            .segments
            .iter()
            .position(|s| s.start_beat == start_beat)
        {
            Some(i) => {
                self.segments.remove(i);
                // Re-normalize defensively (the remaining set is still sorted and
                // anchored, but this keeps one definition of the invariants).
                *self = Self::new(std::mem::take(&mut self.segments));
                true
            }
            None => false,
        }
    }
}

/// Those of `all` that start between the two ends of `range`.
fn between<'a>(
    all: &'a [TempoSegment],
    range: &std::ops::Range<MusicalTime>,
) -> &'a [TempoSegment] {
    let (from, to) = (range.start.beats(), range.end.beats());
    let first = all.partition_point(|s| s.start_beat <= from);
    let last = all.partition_point(|s| s.start_beat < to);
    &all[first..last.max(first)]
}

/// Clamp a BPM into the sane positive range, mapping non-finite/0/negative
/// values to [`MIN_BPM`].
fn sane_bpm(bpm: f64) -> f64 {
    if bpm.is_finite() && bpm > 0.0 {
        bpm.clamp(MIN_BPM, MAX_BPM)
    } else {
        MIN_BPM
    }
}

/// Round a non-negative `f64` sample count to the nearest `u64` (round half
/// away from zero), saturating rather than wrapping on overflow / NaN.
fn round_to_u64(x: f64) -> u64 {
    // The conversion cuts, is nothing for what is negative or no number, and
    // stops at the largest there is.
    let whole = x as u64;
    whole.saturating_add(u64::from(x - whole as f64 >= 0.5))
}

/// The tick-native surface: the same integrals, reached from integer
/// positions. What these check is mostly *agreement* — that going through
/// ticks never gives a different answer from going through beats, because a
/// second definition of "where does bar 5 start" is exactly the bug this crate
/// exists to prevent.
#[cfg(test)]
mod tick_tests {
    use super::*;

    const SR: u32 = 48_000;

    #[test]
    fn ticks_and_beats_reach_the_same_sample() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 8.0,
                bpm: 90.0,
                numer: 3,
                denom: 4,
                ramp: false,
            },
        ]);
        for beats in [0.0, 0.5, 4.0, 8.0, 11.25, 64.0] {
            let via_ticks = map.ticks_to_samples(MusicalTime::from_beats(beats), SR);
            assert_eq!(
                via_ticks,
                map.beats_to_samples(beats, SR),
                "at beat {beats}"
            );
        }
    }

    #[test]
    fn a_position_survives_a_round_trip_through_samples() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 137.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 16.0,
                bpm: 71.5,
                numer: 7,
                denom: 8,
                ramp: false,
            },
        ]);
        // One tick of slack: samples are integers, so the inverse cannot be
        // exact — but it must not accumulate, which is what a whole-timeline
        // sweep checks.
        for ticks in (0..64).map(|k| MusicalTime(k * 977)) {
            let back = map.samples_to_ticks(map.ticks_to_samples(ticks, SR), SR);
            assert!(
                back.0.abs_diff(ticks.0) <= 1,
                "round trip drifted: {ticks:?} -> {back:?}"
            );
        }
    }

    #[test]
    fn a_bar_is_a_whole_number_of_ticks_in_every_meter_anyone_writes() {
        for (numer, denom) in [(4, 4), (3, 4), (6, 8), (7, 8), (5, 4), (12, 8), (2, 2)] {
            let map = TempoMap::new(vec![TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer,
                denom,
                ramp: false,
            }]);
            let bar = map.ticks_per_bar(MusicalTime::ZERO);
            // The f64 twin agrees, and the tick answer is exact rather than
            // 2.9999999999999996 beats.
            assert_eq!(bar.beats(), map.beats_per_bar(0.0), "{numer}/{denom}");
            assert!(bar.0 > 0);
        }
    }

    #[test]
    fn the_transport_clock_counts_bars_and_beats_from_one() {
        let map = TempoMap::constant(120.0); // 4/4
        let bar = map.ticks_per_bar(MusicalTime::ZERO);

        assert_eq!(
            map.bar_beat_at(MusicalTime::ZERO),
            BarBeat {
                bar: 1,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            map.bar_beat_at(MusicalTime::BEAT),
            BarBeat {
                bar: 1,
                beat: 2,
                tick: 0
            }
        );
        assert_eq!(
            map.bar_beat_at(bar),
            BarBeat {
                bar: 2,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            map.bar_beat_at(bar + MusicalTime::BEAT * 2 + MusicalTime(960)),
            BarBeat {
                bar: 2,
                beat: 3,
                tick: 960
            }
        );
    }

    /// The one place the tick surface deliberately disagrees with its `f64`
    /// twin. `bar_beat` reports the offset within the bar in quarter-notes, so
    /// the third eighth of a 6/8 bar comes back as beat 1.0; `bar_beat_at`
    /// counts the meter's own beats, so it comes back as beat 3 — what the
    /// musician is counting.
    #[test]
    fn a_compound_meter_counts_its_own_beats_not_quarter_notes() {
        let map = TempoMap::new(vec![TempoSegment {
            start_beat: 0.0,
            bpm: 120.0,
            numer: 6,
            denom: 8,
            ramp: false,
        }]);
        let third_eighth = MusicalTime::note(8) * 2;

        assert_eq!(
            map.bar_beat_at(third_eighth),
            BarBeat {
                bar: 1,
                beat: 3,
                tick: 0
            }
        );
        assert_eq!(map.bar_beat(third_eighth.beats()), (0, 1.0));
        // Both agree on where the bar ends, which is the part that must not
        // diverge.
        assert_eq!(
            map.ticks_per_bar(MusicalTime::ZERO).beats(),
            map.beats_per_bar(0.0)
        );
    }

    #[test]
    fn a_meter_change_rebars_from_where_it_begins() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 8.0,
                bpm: 120.0,
                numer: 3,
                denom: 4,
                ramp: false,
            },
        ]);
        // Beat 8 is where 3/4 starts: a new bar, numbered on from the two
        // bars of 4/4 before it.
        assert_eq!(
            map.bar_beat_at(MusicalTime::from_beats(8.0)),
            BarBeat {
                bar: 3,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            map.bar_beat_at(MusicalTime::from_beats(11.0)),
            BarBeat {
                bar: 4,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            map.ticks_per_bar(MusicalTime::from_beats(8.0)),
            MusicalTime::BEAT * 3
        );
        assert_eq!(map.start_of_bar(3), MusicalTime::from_beats(8.0));
        assert_eq!(map.start_of_bar(4), MusicalTime::from_beats(11.0));
    }

    #[test]
    fn a_tempo_change_part_way_through_a_bar_leaves_the_bars_alone() {
        let mut map = TempoMap::constant(120.0);
        map.set_tempo_at(MusicalTime::from_beats(5.0), 90.0);
        assert_eq!(
            map.bar_beat_at(MusicalTime::from_beats(5.0)),
            BarBeat {
                bar: 2,
                beat: 2,
                tick: 0
            },
            "the second beat of bar 2, as it was before the tempo changed"
        );
        assert_eq!(map.bar_beat(9.0), (2, 1.0));
        assert_eq!(map.start_of_bar(3), MusicalTime::from_beats(8.0));
    }

    #[test]
    fn a_meter_change_part_way_through_a_bar_cuts_it_short_and_counts_it() {
        let mut map = TempoMap::constant(120.0);
        // Bar 2 of 4/4 is cut off after one beat by a change to 3/4.
        map.set_meter_at(MusicalTime::from_beats(5.0), 3, 4);
        assert_eq!(map.bar_beat_at(MusicalTime::from_beats(4.0)).bar, 2);
        assert_eq!(
            map.bar_beat_at(MusicalTime::from_beats(5.0)),
            BarBeat {
                bar: 3,
                beat: 1,
                tick: 0
            }
        );
        assert_eq!(
            map.next_bar(MusicalTime::from_beats(4.5)),
            MusicalTime::from_beats(5.0),
            "the short bar ends at the change"
        );
        for bar in 1..=6 {
            let at = map.start_of_bar(bar);
            assert_eq!(
                map.bar_beat_at(at),
                BarBeat {
                    bar,
                    beat: 1,
                    tick: 0
                },
                "bar {bar} starts where the clock reads it"
            );
        }
    }

    #[test]
    fn snapping_to_a_bar_lands_on_a_bar_line() {
        let map = TempoMap::constant(140.0);
        let bar = map.ticks_per_bar(MusicalTime::ZERO);
        for t in [1, 999, 1920, 7679, 7680, 100_000] {
            let snapped = MusicalTime(t).quantize(bar);
            assert_eq!(map.bar_beat_at(snapped).beat, 1);
            assert_eq!(map.bar_beat_at(snapped).tick, 0);
        }
    }
}

/// The sums a map keeps against a walk from the start for each question.
#[cfg(test)]
mod total_tests {
    use super::*;

    /// A change of tempo every beat or so, none of them a round number, and of
    /// meter every now and then.
    fn restless(n: usize) -> TempoMap {
        let seg = |i: usize| TempoSegment {
            start_beat: i as f64 * 1.25,
            bpm: 60.0 + ((i * 7919) % 1301) as f64 / 7.0,
            numer: 3 + (i / 50 % 4) as u8,
            denom: 4 << (i / 100 % 2),
            ramp: false,
        };
        TempoMap::new((0..n).map(seg).collect())
    }

    /// The samples before `beats`, one segment after another.
    fn walked(map: &TempoMap, beats: f64, rate: u32) -> f64 {
        let mut samples = 0.0;
        for (i, s) in map.segments().iter().enumerate() {
            let next = map.segments().get(i + 1);
            let end = next.map_or(beats, |n| n.start_beat.min(beats));
            samples += (end - s.start_beat).max(0.0) * s.samples_per_beat(rate);
        }
        samples
    }

    #[test]
    fn a_position_is_where_a_walk_from_the_start_comes_to_to_the_bit() {
        for n in [1, 2, 20, 700] {
            let map = restless(n);
            // More rates than are kept, and the first one again after them.
            for rate in [48_000, 44_100, 1, 96_000, 22_050, 48_000] {
                for k in 0..500 {
                    let beats = f64::from(k) * 1.875;
                    let says = map.beats_to_samples_f64(beats, rate);
                    let walk = walked(&map, beats, rate);
                    assert_eq!(says.to_bits(), walk.to_bits(), "{n} at {beats}, {rate}");
                    let back = map.samples_to_beats(says as u64, rate);
                    let off = 2.0 / f64::from(rate) * 1000.0 / 60.0;
                    assert!((back - beats).abs() <= off, "{back} for {beats} at {rate}");
                }
            }
        }
    }

    #[test]
    fn the_bars_are_numbered_through_every_meter() {
        let map = restless(700);
        let mut at = MusicalTime::ZERO;
        for bar in 1..=400 {
            assert_eq!(map.start_of_bar(bar), at, "bar {bar}");
            assert_eq!(map.bar_beat_at(at).bar, bar);
            if bar > 1 {
                assert_eq!(map.bar_beat_at(at - MusicalTime(1)).bar, bar - 1);
            }
            let next = map.next_bar(at);
            assert!(next > at && next <= at + map.ticks_per_bar(at));
            at = next;
        }
    }

    #[test]
    fn an_edit_and_a_copy_do_not_read_the_sums_of_another_map() {
        let mut map = restless(20);
        let copy = map.clone();
        let (at, rate) = (20.0, 48_000);
        let was = map.beats_to_samples(at, rate);
        map.set_tempo(0.0, 30.0);
        assert!(map.beats_to_samples(at, rate) > was);
        assert_eq!(copy.beats_to_samples(at, rate), was);
        assert_ne!(map, copy);
        map.set_tempo(0.0, copy.bpm_at(0.0));
        assert_eq!(map, copy, "the sums are not what is compared");
        assert_eq!(map.start_of_bar(2).beats(), 3.0);
        map.set_meter(0.0, 7, 8);
        assert_eq!(map.start_of_bar(2).beats(), 1.25, "cut short by 3/4");
    }

    #[test]
    fn a_position_in_seconds_is_the_one_in_samples_and_comes_back() {
        let map = restless(700);
        for k in -40..2000 {
            let at = MusicalTime(k * 1501);
            let seconds = map.seconds_at(at);
            let sample = map.ticks_to_samples(at, 48_000) as f64;
            assert!(
                (seconds.max(0.0) * 48_000.0 - sample).abs() < 0.51,
                "{at:?}"
            );
            let back = MusicalTime::from_beats(map.beat_at_seconds(seconds));
            assert_eq!(back, at);
        }
        let beat = |n: f64| MusicalTime::from_beats(n);
        let starts = |from, to| -> Vec<f64> {
            let changes = map.changes_in(&(from..to)).iter();
            changes.map(|s| s.start_beat).collect()
        };
        assert_eq!(starts(beat(1.25), beat(3.75)), [2.5], "between, not at");
        assert_eq!(starts(beat(1.0), beat(1.25)), [0.0; 0]);
        assert_eq!(starts(beat(3.0), beat(1.0)), [0.0; 0]);
    }

    #[test]
    fn a_question_costs_about_the_same_however_many_changes_there_are() {
        let time = |n: usize| {
            let map = restless(n);
            let end = MusicalTime::from_beats(n as f64 * 1.25).0;
            let best = (0..20).map(|_| {
                let t = std::time::Instant::now();
                for k in 0..2000 {
                    let at = MusicalTime(k * 7919 % end);
                    let sample = map.ticks_to_samples(at, 48_000);
                    std::hint::black_box(map.samples_to_ticks(sample, 48_000));
                    std::hint::black_box(map.start_of_bar(map.bar_beat_at(at).bar));
                }
                t.elapsed()
            });
            best.min().unwrap()
        };
        let (few, many) = (time(20), time(4000));
        assert!(
            many < few * 10,
            "200 times the changes: {few:?} to {many:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    #[test]
    fn a_sample_is_the_nearest_one_and_halves_go_up() {
        for x in [
            0.0,
            0.5f64.next_down(),
            0.5,
            1.49,
            1.5,
            2.5,
            1e9 + 0.5,
            4_503_599_627_370_495.5,
        ] {
            assert_eq!(round_to_u64(x), x.round() as u64, "{x}");
        }
        assert_eq!([-0.7, -3.0, f64::NAN].map(round_to_u64), [0; 3]);
        assert_eq!([1e30, f64::INFINITY].map(round_to_u64), [u64::MAX; 2]);
    }

    /// `120` BPM @ 48 kHz is exactly 24000 samples per beat — the anchor for the
    /// rest of the constant-tempo assertions.
    #[test]
    fn constant_120_at_48k() {
        let map = TempoMap::constant(120.0);
        assert_eq!(map.beats_to_samples(0.0, SR), 0);
        assert_eq!(map.beats_to_samples(1.0, SR), 24_000);
        assert_eq!(map.beats_to_samples(4.0, SR), 96_000);
        // a fractional beat rounds cleanly too: half a beat = 12000 samples.
        assert_eq!(map.beats_to_samples(0.5, SR), 12_000);
    }

    #[test]
    fn default_is_120() {
        let map = TempoMap::default();
        assert_eq!(map.bpm_at(0.0), 120.0);
        assert_eq!(map.beats_to_samples(1.0, SR), 24_000);
    }

    /// 120 BPM on `[0,4)`, then 60 BPM from beat 4. At 48 kHz: 120 BPM = 24000
    /// spb, 60 BPM = 48000 spb. So beat 4 = 96000, and beat 6 = 96000 + 2*48000.
    #[test]
    fn tempo_change_integrates_each_segment() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 4.0,
                bpm: 60.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
        ]);
        assert_eq!(map.beats_to_samples(0.0, SR), 0);
        assert_eq!(map.beats_to_samples(2.0, SR), 48_000); // 2 * 24000
        assert_eq!(map.beats_to_samples(4.0, SR), 96_000); // 4 * 24000
        assert_eq!(map.beats_to_samples(6.0, SR), 192_000); // 96000 + 2 * 48000
                                                            // partway into the slow segment: beat 5 = 96000 + 48000.
        assert_eq!(map.beats_to_samples(5.0, SR), 144_000);
    }

    /// `samples_to_beats` must invert `beats_to_samples` to within a sample's
    /// worth of rounding, across both tempi of a tempo-changing map.
    #[test]
    fn samples_to_beats_inverts_forward() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 4.0,
                bpm: 60.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
        ]);
        for &beat in &[0.0, 1.0, 2.5, 3.999, 4.0, 4.5, 6.0, 7.25, 10.0] {
            let s = map.beats_to_samples(beat, SR);
            let back = map.samples_to_beats(s, SR);
            // one sample of slop: at 60 BPM a sample is 1/48000 beat, so well
            // under 1e-3 of a beat either way.
            assert!(
                (back - beat).abs() < 1e-3,
                "beat {beat} -> {s} samples -> {back} beats (delta {})",
                back - beat
            );
        }
    }

    /// Forward then back at a fixed sample also round-trips (the other
    /// direction): samples -> beats -> samples returns the same sample.
    #[test]
    fn beats_to_samples_inverts_samples_to_beats() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 90.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 8.0,
                bpm: 140.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
        ]);
        for &samp in &[0u64, 1, 7_000, 24_000, 100_000, 250_001, 1_000_000] {
            let b = map.samples_to_beats(samp, SR);
            let again = map.beats_to_samples(b, SR);
            let delta = again.abs_diff(samp);
            assert!(
                delta <= 1,
                "sample {samp} -> {b} beats -> {again} samples (delta {delta})"
            );
        }
    }

    /// Increasing beats must never decrease samples, and increasing samples must
    /// never decrease beats — checked across the tempo boundary.
    #[test]
    fn conversions_are_monotonic_across_a_tempo_change() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 4.0,
                bpm: 60.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
        ]);
        // beats -> samples non-decreasing.
        let mut prev_s = 0u64;
        let mut beat = 0.0;
        while beat <= 12.0 {
            let s = map.beats_to_samples(beat, SR);
            assert!(
                s >= prev_s,
                "samples dropped at beat {beat}: {s} < {prev_s}"
            );
            prev_s = s;
            beat += 0.1;
        }
        // samples -> beats non-decreasing.
        let mut prev_b = 0.0;
        let mut samp = 0u64;
        while samp <= 400_000 {
            let b = map.samples_to_beats(samp, SR);
            assert!(
                b >= prev_b - 1e-9,
                "beats dropped at sample {samp}: {b} < {prev_b}"
            );
            prev_b = b;
            samp += 1_000;
        }
    }

    /// `bpm_at` resolves to the correct segment on both sides of a boundary; the
    /// boundary beat itself belongs to the *new* (later) segment.
    #[test]
    fn bpm_at_picks_the_right_segment_around_a_boundary() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 4.0,
                bpm: 60.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
        ]);
        assert_eq!(map.bpm_at(0.0), 120.0);
        assert_eq!(map.bpm_at(3.999), 120.0);
        assert_eq!(map.bpm_at(4.0), 60.0); // boundary is inclusive of the new segment
        assert_eq!(map.bpm_at(100.0), 60.0);
        assert_eq!(map.bpm_at(-5.0), 120.0); // before the start clamps to segment 0
    }

    /// 4/4: bars are 4 beats; bar index ticks every 4 beats and the within-bar
    /// beat wraps.
    #[test]
    fn bar_beat_in_four_four() {
        let map = TempoMap::constant(120.0);
        assert_eq!(map.beats_per_bar(0.0), 4.0);
        assert_eq!(map.bar_beat(0.0), (0, 0.0));
        assert_eq!(map.bar_beat(3.0), (0, 3.0));
        assert_eq!(map.bar_beat(4.0), (1, 0.0));
        assert_eq!(map.bar_beat(9.5), (2, 1.5));
    }

    /// A 3/4 segment makes bars 3 beats long; with the segment anchored at beat
    /// 0 the bars line up on multiples of 3.
    #[test]
    fn bar_beat_in_three_four() {
        let map = TempoMap::new(vec![TempoSegment {
            start_beat: 0.0,
            bpm: 120.0,
            numer: 3,
            denom: 4,
            ramp: false,
        }]);
        assert_eq!(map.beats_per_bar(0.0), 3.0);
        assert_eq!(map.bar_beat(0.0), (0, 0.0));
        assert_eq!(map.bar_beat(2.0), (0, 2.0));
        assert_eq!(map.bar_beat(3.0), (1, 0.0));
        assert_eq!(map.bar_beat(7.5), (2, 1.5));
    }

    /// 6/8 is three quarter-note beats per bar (`6 * 4/8`).
    #[test]
    fn beats_per_bar_handles_compound_meter() {
        let map = TempoMap::new(vec![TempoSegment {
            start_beat: 0.0,
            bpm: 120.0,
            numer: 6,
            denom: 8,
            ramp: false,
        }]);
        assert_eq!(map.beats_per_bar(0.0), 3.0);
        assert_eq!(map.bar_beat(3.0), (1, 0.0));
    }

    /// Meter changes re-bar from the segment start, numbering on.
    #[test]
    fn bar_beat_rebars_at_a_meter_change() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 8.0,
                bpm: 120.0,
                numer: 3,
                denom: 4,
                ramp: false,
            },
        ]);
        // up to beat 8: 4/4, so beat 8 starts a fresh 3/4 bar — the third.
        assert_eq!(map.bar_beat(7.0), (1, 3.0)); // second 4/4 bar, beat 3
        assert_eq!(map.bar_beat(8.0), (2, 0.0)); // 3/4 segment, fresh bar
        assert_eq!(map.bar_beat(11.0), (3, 0.0)); // 8 + 3 -> next 3/4 bar
    }

    /// `new` normalizes: out-of-order input is sorted, a missing beat-0 segment
    /// is prepended (default 120/4-4), and a non-positive BPM is clamped.
    #[test]
    fn new_normalizes_input() {
        // Out of order, no segment at beat 0, and a bogus 0-BPM segment.
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 8.0,
                bpm: 90.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 2.0,
                bpm: 0.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
        ]);
        let segs = map.segments();
        // anchor prepended at beat 0 with the default tempo.
        assert_eq!(segs[0].start_beat, 0.0);
        assert_eq!(segs[0].bpm, 120.0);
        // sorted ascending by start_beat.
        assert_eq!(segs[1].start_beat, 2.0);
        assert_eq!(segs[2].start_beat, 8.0);
        // the 0-BPM segment was clamped up to MIN_BPM, not left at 0.
        assert_eq!(segs[1].bpm, MIN_BPM);
        // and a negative tempo would clamp the same way.
        let neg = TempoMap::constant(-50.0);
        assert_eq!(neg.bpm_at(0.0), MIN_BPM);
    }

    /// `set_tempo` inserts a new change and replaces an existing one in place,
    /// inheriting the meter at that position.
    #[test]
    fn set_tempo_inserts_and_replaces() {
        let mut map = TempoMap::constant(120.0);
        map.set_tempo(4.0, 60.0); // insert a new segment
        assert_eq!(map.bpm_at(3.9), 120.0);
        assert_eq!(map.bpm_at(4.0), 60.0);
        assert_eq!(map.segments().len(), 2);

        map.set_tempo(4.0, 90.0); // replace the one we just made
        assert_eq!(map.bpm_at(4.0), 90.0);
        assert_eq!(map.segments().len(), 2, "replacing must not add a segment");

        // editing the anchor's tempo in place.
        map.set_tempo(0.0, 100.0);
        assert_eq!(map.bpm_at(0.0), 100.0);
        assert_eq!(map.segments().len(), 2);
    }

    /// `remove_segment` drops an interior change (the prior tempo then extends
    /// across the gap) but refuses to remove the beat-0 anchor.
    #[test]
    fn remove_segment_drops_interior_but_keeps_anchor() {
        let mut map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 120.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 4.0,
                bpm: 60.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 8.0,
                bpm: 90.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
        ]);
        // remove the beat-4 change: beat 4 now inherits the 120 from beat 0.
        assert!(map.remove_segment(4.0));
        assert_eq!(map.segments().len(), 2);
        assert_eq!(map.bpm_at(4.0), 120.0);
        assert_eq!(map.bpm_at(8.0), 90.0);

        // removing a beat with no segment is a no-op returning false.
        assert!(!map.remove_segment(5.0));
        assert_eq!(map.segments().len(), 2);

        // the anchor at beat 0 (and non-positive/non-finite beats) cannot be removed.
        assert!(!map.remove_segment(0.0));
        assert!(!map.remove_segment(-1.0));
        assert!(!map.remove_segment(f64::NAN));
        assert_eq!(map.segments().len(), 2);
        assert_eq!(map.segments()[0].start_beat, 0.0);
    }

    /// `set_meter` edits the meter in place and inserts a new segment that
    /// inherits the tempo in force, without disturbing the BPM curve.
    #[test]
    fn set_meter_edits_and_inserts_inheriting_tempo() {
        let mut map = TempoMap::constant(120.0);
        // edit the anchor's meter in place: still one segment, tempo untouched.
        map.set_meter(0.0, 3, 4);
        assert_eq!(map.segments().len(), 1);
        assert_eq!(map.beats_per_bar(0.0), 3.0);
        assert_eq!(map.bpm_at(0.0), 120.0, "meter edit must not change tempo");

        // insert a 7/8 change at beat 8 — a new segment inheriting 120 BPM.
        map.set_meter(8.0, 7, 8);
        assert_eq!(map.segments().len(), 2);
        assert_eq!(
            map.bpm_at(8.0),
            120.0,
            "inserted meter segment inherits tempo"
        );
        assert_eq!(map.beats_per_bar(8.0), 7.0 * 4.0 / 8.0); // 7/8 -> 3.5 quarter beats
        assert_eq!(
            map.beats_per_bar(7.999),
            3.0,
            "before the change it's still 3/4"
        );

        // a 0 numerator/denominator falls back to 4/4.
        map.set_meter(8.0, 0, 0);
        assert_eq!(map.beats_per_bar(8.0), 4.0);
    }

    /// A bare tempo edit must not clobber a meter set earlier (the two edits are
    /// orthogonal: `set_tempo` inherits the meter, `set_meter` inherits the tempo).
    #[test]
    fn tempo_and_meter_edits_are_orthogonal() {
        let mut map = TempoMap::constant(120.0);
        map.set_meter(4.0, 5, 4);
        map.set_tempo(4.0, 90.0); // edits the same segment's tempo
        assert_eq!(map.segments().len(), 2);
        assert_eq!(map.bpm_at(4.0), 90.0);
        assert_eq!(
            map.beats_per_bar(4.0),
            5.0,
            "tempo edit preserved the 5/4 meter"
        );
    }

    /// A multi-segment map survives a JSON round-trip unchanged.
    #[test]
    fn serde_round_trip() {
        let map = TempoMap::new(vec![
            TempoSegment {
                start_beat: 0.0,
                bpm: 128.0,
                numer: 4,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 16.0,
                bpm: 64.0,
                numer: 3,
                denom: 4,
                ramp: false,
            },
            TempoSegment {
                start_beat: 32.0,
                bpm: 174.0,
                numer: 7,
                denom: 8,
                ramp: false,
            },
        ]);
        let json = serde_json::to_string(&map).expect("serialize");
        let back: TempoMap = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(map, back);
    }
}
