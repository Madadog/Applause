//! **Ramps out of a MIDI file.** The file knows none: there one is the many
//! small steps it was played in.
//!
//! A run of steps is a ramp again where a ramp cut by this program and rounded
//! as a file rounds it is that run, every step of it to the microsecond, and
//! goes from one tempo to another that a person could have set: of no more than
//! two decimals. Any other run stays the steps it is, which sound the same.

use applause_midi::smf::{micros, SmfTempo};
use applause_time::{TempoMap, TempoSegment};

/// How far apart steps may be to be a ramp's, in quarter notes.
const STEP: f64 = 1.0 / 16.0;

/// What a file's tempos change, the ramps among them put together.
pub fn read(tempo: &[SmfTempo]) -> Vec<TempoSegment> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < tempo.len() {
        let run = &tempo[at..at + run(&tempo[at..])];
        match ramps(run) {
            Some(ramps) => out.extend(ramps),
            None => out.extend(run.iter().map(|t| segment(t, t.bpm))),
        }
        at += run.len();
    }
    out
}

fn segment(t: &SmfTempo, bpm: f64) -> TempoSegment {
    TempoSegment {
        start_beat: t.start_beats,
        bpm,
        numer: t.numer,
        denom: t.denom,
        ramp: false,
    }
}

/// How many of `tempo` follow each other as closely as steps do, with the one
/// they lead to.
fn run(tempo: &[SmfTempo]) -> usize {
    let near = |w: &&[SmfTempo]| w[1].start_beats - w[0].start_beats <= STEP;
    tempo.windows(2).take_while(near).count() + 1
}

/// A run as one ramp after another, each from where the last arrived, and where
/// the last of them does.
fn ramps(run: &[SmfTempo]) -> Option<Vec<TempoSegment>> {
    let (mut out, mut left) = (Vec::new(), run);
    let mut arrived = None;
    while let Some((ramp, to, steps)) = ramp(left) {
        if arrived.is_some_and(|bpm| bpm != ramp.bpm) {
            return None;
        }
        out.push(ramp);
        arrived = Some(to);
        left = &left[steps..];
    }
    let end = segment(&left[0], arrived?);
    out.push(end);
    (left.len() == 1 && micros(left[0].bpm) == micros(end.bpm)).then_some(out)
}

/// The longest ramp `run` begins with, the tempo it goes to, and how many steps
/// it is.
fn ramp(run: &[SmfTempo]) -> Option<(TempoSegment, f64, usize)> {
    let of = |n: usize| {
        let (from, to) = ends(&run[..=n])?;
        let ramp = TempoSegment {
            ramp: true,
            ..segment(&run[0], from)
        };
        let map = TempoMap::new(vec![ramp, segment(&run[n], to)]);
        let steps = map
            .steps()
            .iter()
            .filter(|s| s.start_beat >= ramp.start_beat);
        let same = steps.zip(&run[..n]).all(|(s, t)| {
            let meter = (t.numer, t.denom) == (ramp.numer, ramp.denom);
            meter && s.start_beat == t.start_beats && micros(s.bpm) == micros(t.bpm)
        });
        same.then_some((ramp, to, n))
    };
    (2..run.len()).rev().find_map(of)
}

/// The tempos a ramp of all `steps` but the last, which is where it has arrived,
/// goes from and to, if it can be one: half way it has to be half way.
fn ends(steps: &[SmfTempo]) -> Option<(f64, f64)> {
    let decimals = |bpm: f64| (bpm * 100.0).round() / 100.0;
    let last = steps.len() - 2;
    let long = |k: usize| steps[k + 1].start_beats - steps[k].start_beats;
    let middle = |k: usize| steps[k].start_beats + long(k) / 2.0;
    let slope = |a: f64, b: f64| (b - a) / (middle(last) - middle(0));
    // What a step has is a little less than the tempo there is in the middle of
    // it, by the square of what it changes.
    let rough = slope(steps[0].bpm, steps[last].bpm);
    let there = |k: usize| steps[k].bpm + (rough * long(k)).powi(2) / (12.0 * steps[k].bpm);
    let by = slope(there(0), there(last));
    let from = decimals(there(0) - by * long(0) / 2.0);
    let to = decimals(there(last) + by * long(last) / 2.0);
    let half = last / 2;
    let near = (there(0) + by * (middle(half) - middle(0)) - there(half)).abs() < 0.01;
    (near && from != to).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::MusicalTime;

    const BAR: MusicalTime = MusicalTime(4 * applause_time::PPQN);

    /// As a file has it: a step wherever a tempo or a meter is another.
    fn filed(map: &TempoMap) -> Vec<SmfTempo> {
        let steps = map.steps().iter();
        steps
            .map(|s| SmfTempo {
                start_beats: s.start_beat,
                bpm: 60_000_000.0 / f64::from(micros(s.bpm)),
                numer: s.numer,
                denom: s.denom,
            })
            .collect()
    }

    fn back(map: &TempoMap) -> Vec<(f64, f64, bool)> {
        let decimals = |bpm: f64| (bpm * 100.0).round() / 100.0;
        let all = read(&filed(map)).into_iter();
        all.map(|s| (s.start_beat, decimals(s.bpm), s.ramp))
            .collect()
    }

    fn map(changes: &[(i64, f64, bool)]) -> TempoMap {
        let mut map = TempoMap::constant(changes[0].1);
        for &(tick, bpm, _) in changes {
            map.set_tempo_at(MusicalTime(tick), bpm);
        }
        for &(tick, _, ramp) in changes {
            map.set_ramp_at(MusicalTime(tick), ramp);
        }
        map
    }

    #[test]
    fn a_ramp_comes_back_from_the_steps_it_went_out_as() {
        let bar = BAR.0;
        let songs: [&[(i64, f64, bool)]; 4] = [
            &[
                (0, 120.0, false),
                (bar, 120.0, true),
                (bar * 5, 140.0, false),
            ],
            // One after another, up, up faster and down, and one between two
            // lines of the grid.
            &[
                (0, 92.5, true),
                (bar * 2, 100.0, true),
                (bar * 3, 163.27, true),
                (bar * 9, 60.0, false),
                (bar * 12 + 77, 60.0, true),
                (bar * 13 - 51, 61.0, false),
            ],
            // So slow that a step is less than a microsecond.
            &[(0, 120.0, true), (bar * 64, 120.5, false)],
            &[(0, 100.0, false), (bar, 90.0, false)],
        ];
        for song in songs {
            let want: Vec<_> = song
                .iter()
                .map(|&(tick, bpm, ramp)| (MusicalTime(tick).beats(), bpm, ramp))
                .collect();
            assert_eq!(back(&map(song)), want);
        }
    }

    #[test]
    fn steps_that_are_not_quite_a_ramp_stay_steps() {
        let mut steps = filed(&map(&[(0, 120.0, true), (BAR.0 * 4, 140.0, false)]));
        steps[100].bpm += 0.01;
        let read = read(&steps);
        assert_eq!(read.len(), steps.len());
        assert!(read.iter().all(|s| !s.ramp));
    }
}
