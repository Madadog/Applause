//! **A tempo that goes gradually** from one change to the next.
//!
//! # The curve
//!
//! Even in beats, as in most programs: half way through the music between 120
//! and 140 bpm it is 130. So with `k` bpm to a beat, the beat that is `b` bpm
//! comes `60 / k * ln(b / b0)` seconds after the one that is `b0`.
//!
//! # Small steps
//!
//! What plays a song knows stretches of one tempo. So a ramp **is** steps, cut
//! here and nowhere else: one at every [`STEP`] of the song's grid, and one at
//! the ramp's start if that is between two. Each has the one tempo that takes as
//! long as the formula does from its start to its end. The start of a step is
//! where the formula has it, to the rounding of a float, so nothing adds up
//! however long a ramp is. Inside a step the two part by a little: at 48 kHz half
//! a sample where 120 goes to 140 in a bar, and twelve where 60 goes to 180.

use crate::{MusicalTime, TempoSegment, PPQN};

/// How far apart the steps of a ramp are: a 64th note.
pub(crate) const STEP: i64 = PPQN / 16;

impl TempoSegment {
    /// The tempo at `beat`, which this segment is in force at, with `next` the
    /// one after it.
    pub(crate) fn bpm_towards(&self, next: Option<&TempoSegment>, beat: f64) -> f64 {
        let Some(next) = next.filter(|_| self.ramp) else {
            return self.bpm;
        };
        let part = (beat - self.start_beat) / (next.start_beat - self.start_beat);
        self.bpm + (next.bpm - self.bpm) * part.clamp(0.0, 1.0)
    }
}

/// The steps of a map, or nothing where it has no ramp.
#[derive(Debug, Default)]
pub(crate) struct Steps {
    pub all: Vec<TempoSegment>,
    /// Which of them each segment begins with, and after the last how many there
    /// are.
    first: Vec<usize>,
}

impl Steps {
    /// `segments` with every ramp cut.
    pub fn of(segments: &[TempoSegment]) -> Steps {
        let mut out = Steps::default();
        if !segments.iter().any(|s| s.ramp) {
            return out;
        }
        for (i, s) in segments.iter().enumerate() {
            out.first.push(out.all.len());
            let next = segments.get(i + 1).filter(|n| n.start_beat > s.start_beat);
            match next.filter(|n| s.ramp && n.bpm != s.bpm) {
                Some(next) => cut(s, next, &mut out.all),
                None => out.all.push(TempoSegment { ramp: false, ..*s }),
            }
        }
        out.first.push(out.all.len());
        out
    }

    /// Which step `beat` is in, with `segment` the one in force there. The grid
    /// says how far into the ramp it is, so there is nothing to look for.
    pub fn at(&self, segment: usize, beat: f64) -> usize {
        let Some(&[first, next]) = self.first.get(segment..segment + 2) else {
            return segment;
        };
        let into = on_grid(beat) - on_grid(self.all[first].start_beat);
        first + (into.max(0) as usize).min(next - first - 1)
    }
}

/// The last line of the grid that `beat` is not before.
fn on_grid(beat: f64) -> i64 {
    (beat * (PPQN / STEP) as f64).floor() as i64
}

fn cut(s: &TempoSegment, next: &TempoSegment, out: &mut Vec<TempoSegment>) {
    let first = on_grid(s.start_beat) + 1;
    let grid = (first..).map(|k| MusicalTime(k * STEP).beats());
    let grid = grid.take_while(|b| *b < next.start_beat);
    let mut from = (s.start_beat, s.bpm);
    for to in grid.chain([next.start_beat]) {
        let bpm = s.bpm_towards(Some(next), to);
        out.push(TempoSegment {
            start_beat: from.0,
            bpm: as_long_as(from.1, bpm),
            ramp: false,
            ..*s
        });
        from = (to, bpm);
    }
}

/// The tempo at which some beats last as long as they do while it goes evenly
/// from `a` to `b`: what is called their logarithmic mean.
fn as_long_as(a: f64, b: f64) -> f64 {
    let by = b - a;
    match by == 0.0 {
        true => a,
        false => by / (by / a).ln_1p(),
    }
}

#[cfg(test)]
mod tests {
    use crate::{MusicalTime, TempoMap, PPQN};

    /// 100 bpm for two bars, then to 180 over eight bars and a bit, and there.
    fn ramped(from: f64, to: f64) -> (TempoMap, MusicalTime, MusicalTime) {
        let (a, b) = (MusicalTime(8 * PPQN), MusicalTime(40 * PPQN + 77));
        let mut map = TempoMap::constant(from);
        map.set_tempo_at(a, from);
        map.set_tempo_at(b, to);
        assert!(map.set_ramp_at(a, true));
        (map, a, b)
    }

    /// Seconds into a ramp by the formula.
    fn formula(from: f64, to: f64, beats: f64, into: f64) -> f64 {
        let k = (to - from) / beats;
        60.0 / k * ((from + k * into) / from).ln()
    }

    #[test]
    fn every_step_of_a_ramp_begins_where_the_formula_has_it() {
        for (from, to) in [(100.0, 180.0), (180.0, 60.0), (120.0, 120.001)] {
            let (map, a, b) = ramped(from, to);
            let (start, beats) = (map.seconds_at(a), (b - a).beats());
            for s in map.steps().iter().filter(|s| s.start_beat > a.beats()) {
                let at = MusicalTime::from_beats(s.start_beat);
                let want = start + formula(from, to, beats, (at - a).beats());
                let says = map.seconds_at(at);
                assert!((says - want).abs() < 1e-9, "{says} for {want}");
            }
            // And between two it is not far off.
            for k in (0..(b - a).0).step_by(7) {
                let at = a + MusicalTime(k);
                let want = start + formula(from, to, beats, MusicalTime(k).beats());
                assert!((map.seconds_at(at) - want).abs() < 4e-5, "at {k}");
            }
        }
    }

    #[test]
    fn the_step_a_beat_is_in_is_the_last_that_begins_by_then() {
        let (mut map, a, b) = ramped(100.0, 180.0);
        // Another right after it, one that stays where it is, and one from
        // between two ticks.
        map.set_tempo_at(b + MusicalTime(50), 90.0);
        map.set_ramp_at(b, true);
        map.set_tempo_at(b * 2, 90.0);
        map.set_ramp_at(b + MusicalTime(50), true);
        let mut segments = map.segments().to_vec();
        segments[1].start_beat += 0.000_1;
        for map in [map, TempoMap::new(segments)] {
            let steps = map.steps();
            let mut beats: Vec<f64> = steps.iter().map(|s| s.start_beat).collect();
            beats.extend((0..b.0 * 3).step_by(31).map(|k| MusicalTime(k).beats()));
            for beat in beats
                .into_iter()
                .flat_map(|b| [b, b.next_down(), b.next_up()])
            {
                let want = steps.iter().rposition(|s| s.start_beat <= beat);
                assert_eq!(map.step_index(beat), want.unwrap_or(0), "at {beat}");
            }
            assert!(map.step_index(a.beats()) <= 1);
        }
    }

    #[test]
    fn a_ramp_reads_evenly_and_ends_at_the_next_tempo() {
        let (map, a, b) = ramped(100.0, 180.0);
        let half = MusicalTime((a.0 + b.0) / 2);
        assert_eq!(map.bpm_at_tick(MusicalTime::ZERO), 100.0);
        assert!((map.bpm_at_tick(half) - 140.0).abs() < 0.01);
        assert_eq!(map.bpm_at_tick(b), 180.0);
        assert_eq!(map.bpm_at_tick(b * 3), 180.0);
        assert_eq!(map.segments().len(), 3, "what is written is three tempos");
        assert_eq!(map.steps().len(), 1 + 32 * 16 + 1 + 1);
        assert_eq!(map.stretches(48_000).len(), map.steps().len());
        // Its samples come back, and it has the bars it would have had.
        for k in 0..400 {
            let at = MusicalTime(k * 313);
            let back = map.samples_to_ticks(map.ticks_to_samples(at, 48_000), 48_000);
            assert!((back - at).0.abs() <= 1);
        }
        assert_eq!(map.start_of_bar(5), MusicalTime(16 * PPQN));
    }

    #[test]
    fn a_change_put_into_a_ramp_leaves_it_as_it_was() {
        let (map, a, b) = ramped(100.0, 180.0);
        let at = MusicalTime(20 * PPQN);
        let mut meter = map.clone();
        meter.set_meter_at(at, 3, 4);
        let mut tempo = map.clone();
        tempo.set_tempo_at(at, map.bpm_at_tick(at));
        for other in [&meter, &tempo] {
            assert_eq!(other.segments().len(), 4);
            for t in [a, at, MusicalTime(30 * PPQN), b, b * 2] {
                assert!((other.seconds_at(t) - map.seconds_at(t)).abs() < 1e-9);
            }
        }
        assert_eq!(meter.time_sig_at_tick(at), (3, 4));
        // Taken out again, the one before it goes on to what follows.
        assert!(tempo.remove_segment_at(at));
        assert_eq!(tempo, map);
        // The last has nowhere to go.
        let mut last = map.clone();
        assert!(last.set_ramp_at(b, true));
        assert_eq!(last.bpm_at_tick(b * 2), 180.0);
        assert!(!last.set_ramp_at(at, true), "nothing starts there");
    }

    #[test]
    fn a_song_without_a_ramp_is_written_as_it_was_before_there_were_any() {
        let map = TempoMap::constant(90.0);
        let old = r#"{"segments":[{"start_beat":0.0,"bpm":90.0,"numer":4,"denom":4}]}"#;
        assert_eq!(serde_json::to_string(&map).unwrap(), old);
        assert_eq!(serde_json::from_str::<TempoMap>(old).unwrap(), map);
        let (map, ..) = ramped(100.0, 180.0);
        let json = serde_json::to_string(&map).unwrap();
        assert_eq!(json.matches("\"ramp\":true").count(), 1);
        let back: TempoMap = serde_json::from_str(&json).unwrap();
        assert_eq!(back, map);
        assert_eq!(back.steps(), map.steps());
    }
}
