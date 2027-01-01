//! **The groove of a part**: how far off the lines of the grid it is played at each place
//! in the bar, and how loud, taken from notes or from a recording and put on others.
//!
//! It is one bar long. What was played in several bars is the average of them, which
//! leaves what is meant and takes out what was chance. A place in the bar where nothing was
//! played goes by the same place in the other beats.

use applause_time::{MusicalTime, TempoMap};

use super::notes::Group;

/// The most places a bar has here: a bar of 8/4 in sixteenths.
pub const PLACES: usize = 32;
/// Anything further than this from a line, in steps of the grid, was meant for neither
/// this one nor the next.
const MEANT: f64 = 0.4;

/// How a part is played, by its place in the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Groove {
    /// From one place to the next.
    pub step: MusicalTime,
    /// How many of them the bar has.
    pub places: u8,
    /// How much later than its line each is played, in ticks.
    pub late: [i16; PLACES],
    /// How loud each is, in per cent of what they are on average.
    pub loud: [u8; PLACES],
    /// A bit for each at which something was played.
    pub heard: u32,
}

/// Something struck: when in the song, and how hard, on any scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub at: MusicalTime,
    pub hard: f32,
}

/// How much of a groove is put on, each from nothing to all of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Put {
    pub groove: Groove,
    pub time: f32,
    pub loud: f32,
}

/// A line of the grid, and which place in its bar it is.
struct Line {
    at: MusicalTime,
    place: usize,
}

/// The line that is nearest to `at`, its bars beginning where the song's do.
fn line(tempo: &TempoMap, at: MusicalTime, step: MusicalTime) -> Line {
    let bar = tempo.start_of_bar(tempo.bar_beat_at(at).bar);
    let next = tempo.next_bar(at);
    let to = bar + (at - bar).quantize(step);
    match to >= next {
        true => Line { at: next, place: 0 },
        false => Line { at: to, place: ((to - bar).0 / step.0.max(1)) as usize },
    }
}

/// What is struck at the lines of a grid of `step`, each line with the hits meant for it,
/// and how many hits do not fit: those between two lines, and those well apart from
/// another at the same one.
fn heard(tempo: &TempoMap, hits: &[Hit], step: MusicalTime) -> (Vec<(Line, i64, f32)>, usize) {
    let mut lines: Vec<(Line, Vec<(i64, f32)>)> = Vec::new();
    let mut odd = 0;
    for hit in hits {
        let to = line(tempo, hit.at, step);
        let off = (hit.at - to.at).0;
        if off.abs() as f64 > MEANT * step.0 as f64 {
            odd += 1;
            continue;
        }
        match lines.last_mut().filter(|(l, _)| l.at == to.at) {
            Some((_, here)) => here.push((off, hit.hard)),
            None => lines.push((to, vec![(off, hit.hard)])),
        }
    }
    let one = |(line, mut here): (Line, Vec<(i64, f32)>)| {
        // The one nearest to the line, and those struck with it.
        here.sort_by_key(|(off, _)| off.abs());
        let nearest = here[0].0;
        let with = |off: i64| (off - nearest).abs() * 4 <= step.0;
        odd += here.iter().filter(|(off, _)| !with(*off)).count();
        here.retain(|(off, _)| with(*off));
        let mean = here.iter().map(|(off, _)| *off).sum::<i64>() / here.len() as i64;
        (line, mean, here.iter().map(|(_, hard)| *hard).fold(0.0, f32::max))
    };
    let lines = lines.into_iter().map(one).collect();
    (lines, odd)
}

/// The groove of what was struck at `hits`, in order. In eighths if it is played in them,
/// however much they are swung, and otherwise in sixteenths. `None` where too little is on
/// any line.
pub fn of(tempo: &TempoMap, hits: &[Hit]) -> Option<Groove> {
    let eighth = MusicalTime(MusicalTime::BEAT.0 / 2);
    let sixteenth = MusicalTime(MusicalTime::BEAT.0 / 4);
    let (step, lines) = match heard(tempo, hits, eighth) {
        (lines, odd) if odd * 20 <= hits.len() => (eighth, lines),
        _ => (sixteenth, heard(tempo, hits, sixteenth).0),
    };
    if lines.len() < 2 {
        return None;
    }
    let first = lines[0].0.at;
    let bar = tempo.start_of_bar(tempo.bar_beat_at(first).bar);
    let places = ((tempo.next_bar(first) - bar).0 / step.0).clamp(1, PLACES as i64) as usize;
    let all = lines.iter().map(|l| l.2).sum::<f32>() / lines.len() as f32;
    // How often something is there, how late, and how hard, each added up.
    let mut sums = [(0u32, 0.0f64, 0.0f32); PLACES];
    for (line, late, hard) in &lines {
        let s = &mut sums[line.place % places];
        *s = (s.0 + 1, s.1 + *late as f64, s.2 + hard);
    }
    let (mut late, mut loud, mut heard) = ([0i16; PLACES], [100u8; PLACES], 0u32);
    let beat = (MusicalTime::BEAT.0 / step.0) as usize;
    for place in 0..places {
        if sums[place].0 > 0 {
            heard |= 1 << place;
        }
        let same = (0..places).filter(|p| p % beat == place % beat);
        let (n, by, hard) = match sums[place].0 {
            0 => same.map(|p| sums[p]).fold((0, 0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1, a.2 + b.2)),
            _ => sums[place],
        };
        if n > 0 {
            late[place] = (by / f64::from(n)).round() as i16;
            if all > 0.0 {
                loud[place] = (hard / n as f32 / all * 100.0).round().clamp(0.0, 250.0) as u8;
            }
        }
    }
    Some(Groove { step, places: places as u8, late, loud, heard })
}

/// What is struck when `groups` are played.
pub fn struck(groups: &[Group]) -> Vec<Hit> {
    let one = |g: &Group| {
        let start = g.start;
        g.notes.iter().map(move |n| Hit { at: start + n.start, hard: n.velocity }).collect::<Vec<_>>()
    };
    let mut hits: Vec<Hit> = groups.iter().flat_map(one).collect();
    hits.sort_by_key(|h| h.at);
    hits
}

impl Groove {
    /// How late what is at a place is played.
    fn late(&self, place: usize) -> i64 {
        i64::from(self.late[place % usize::from(self.places.max(1))])
    }

    fn loud(&self, place: usize) -> f32 {
        f32::from(self.loud[place % usize::from(self.places.max(1))]) / 100.0
    }

    /// Where the groove has what is meant for the line `at` of its grid.
    pub fn line(&self, tempo: &TempoMap, at: MusicalTime) -> MusicalTime {
        let to = line(tempo, at, self.step);
        to.at + MusicalTime(self.late(to.place))
    }

    /// How late and how loud it is at `at`, by what it is at the lines on both sides.
    fn between(&self, tempo: &TempoMap, at: MusicalTime) -> (f64, f32) {
        let near = line(tempo, at, self.step);
        let off = (at - near.at).0;
        let other = line(tempo, near.at + MusicalTime(self.step.0 * off.signum()), self.step);
        let far = (off.abs() as f64 / self.step.0.max(1) as f64).min(1.0);
        let late = self.late(near.place) as f64;
        let loud = self.loud(near.place);
        (
            late + (self.late(other.place) as f64 - late) * far,
            loud + (self.loud(other.place) - loud) * far as f32,
        )
    }

    /// What was copied, for the status line, `hits` of them having been heard.
    pub fn said(&self, tempo: &TempoMap, at: MusicalTime, hits: usize) -> String {
        let tick = 60_000.0 / tempo.bpm_at_tick(at) / MusicalTime::BEAT.0 as f64;
        let all = &self.late[..usize::from(self.places)];
        let most = all.iter().map(|l| i64::from(*l)).max_by_key(|l| l.abs()).unwrap_or(0);
        let ms = (most.abs() as f64 * tick).round();
        let in_what = match self.step == MusicalTime(MusicalTime::BEAT.0 / 2) {
            true => "eighths",
            false => "sixteenths",
        };
        let off = match (ms > 0.0, most > 0) {
            (false, _) => "all on the grid".to_owned(),
            (_, true) => format!("up to {ms} ms late"),
            (_, false) => format!("up to {ms} ms early"),
        };
        format!("Copied the groove of {hits} hits: {in_what}, {off}")
    }
}

/// `base` played in a groove. What is at a line goes to where the groove has it, a chord
/// as spread as it is, and what is between two goes along with them.
pub fn put(tempo: &TempoMap, base: &[Group], how: Put) -> Vec<Group> {
    let g = &how.groove;
    let count: usize = base.iter().map(|g| g.notes.len()).sum();
    let all: f32 = base.iter().flat_map(|g| &g.notes).map(|n| n.velocity).sum();
    let mean = all / count.max(1) as f32;
    let (time, loud) = (f64::from(how.time.clamp(0.0, 1.0)), how.loud.clamp(0.0, 1.0));
    let mut out = base.to_vec();
    for group in &mut out {
        // How far from each line what is nearest to it is.
        let mut nearest: std::collections::HashMap<i64, i64> = Default::default();
        for n in &group.notes {
            let at = group.start + n.start;
            let to = line(tempo, at, g.step).at;
            let off = (at - to).0;
            let was = nearest.entry(to.0).or_insert(off);
            if off.abs() < was.abs() {
                *was = off;
            }
        }
        for n in &mut group.notes {
            let at = group.start + n.start;
            let to = line(tempo, at, g.step);
            let off = (at - to.at).0;
            let first = nearest[&to.at.0];
            let on = first.abs() as f64 <= MEANT * g.step.0 as f64
                && (off - first).abs() * 8 <= g.step.0;
            let (by, hard) = match on {
                true => ((g.late(to.place) - first) as f64, g.loud(to.place)),
                false => g.between(tempo, at),
            };
            n.start = n.start + MusicalTime((by * time).round() as i64);
            let to = (mean * hard).clamp(1.0 / 127.0, 1.0);
            n.velocity += (to - n.velocity) * loud;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::{ClipId, NoteId, TrackId};
    use applause_model::note::Note;

    const BEAT: i64 = MusicalTime::BEAT.0;

    fn group(notes: &[(i64, f32)]) -> Vec<Group> {
        let one = |(k, (at, v)): (usize, &(i64, f32))| {
            Note::plain(NoteId(k as u64), 60 + k as u8 % 12, MusicalTime(*at), MusicalTime(200), *v)
        };
        let notes = notes.iter().enumerate().map(one).collect();
        vec![Group { track: TrackId(1), clip: ClipId(2), start: MusicalTime(4 * BEAT), notes }]
    }

    fn starts(g: &[Group]) -> Vec<i64> {
        g[0].notes.iter().map(|n| n.start.0).collect()
    }

    /// Two bars of eighths, those off the beat `late` and quieter.
    fn swung(late: i64) -> Vec<Group> {
        let one = |k: i64| (k * BEAT / 2 + (k % 2) * late, if k % 2 == 0 { 0.9 } else { 0.45 });
        group(&(0..16).map(one).collect::<Vec<_>>())
    }

    #[test]
    fn swung_eighths_are_eighths_and_go_onto_straight_ones() {
        let tempo = TempoMap::default();
        let g = of(&tempo, &struck(&swung(BEAT / 6))).unwrap();
        assert_eq!((g.step.0, g.places, g.heard), (BEAT / 2, 8, 0xff));
        assert_eq!(&g.late[..4], &[0, 320, 0, 320]);
        assert_eq!(&g.loud[..2], &[133, 67]);
        let straight = group(&(0..8).map(|k| (k * BEAT / 2, 0.6)).collect::<Vec<_>>());
        let out = put(&tempo, &straight, Put { groove: g, time: 1.0, loud: 1.0 });
        assert_eq!(starts(&out)[..4], [0, 1280, 1920, 3200]);
        assert!((out[0].notes[0].velocity - 0.8).abs() < 0.01, "{:?}", out[0].notes[0]);
        assert!((out[0].notes[1].velocity - 0.4).abs() < 0.01);
        // Put on again it changes nothing, and half of it goes half the way.
        let again = put(&tempo, &out, Put { groove: g, time: 1.0, loud: 0.0 });
        assert_eq!(starts(&again), starts(&out));
        let half = put(&tempo, &straight, Put { groove: g, time: 0.5, loud: 0.0 });
        assert_eq!(starts(&half)[..2], [0, 1120]);
        assert_eq!(half[0].notes[1].velocity, 0.6);
    }

    #[test]
    fn what_is_between_the_lines_goes_along_and_a_chord_stays_spread() {
        let tempo = TempoMap::default();
        let g = of(&tempo, &struck(&swung(320))).unwrap();
        // A sixteenth between two eighths, and a strummed chord off the beat.
        let part = group(&[(0, 0.6), (480, 0.6), (960, 0.6), (990, 0.6), (1020, 0.6)]);
        let out = put(&tempo, &part, Put { groove: g, time: 1.0, loud: 0.0 });
        assert_eq!(starts(&out), [0, 640, 1280, 1310, 1340]);
    }

    #[test]
    fn sixteenths_are_averaged_over_the_bars_and_gaps_go_by_the_other_beats() {
        let tempo = TempoMap::default();
        // The second sixteenth of each beat is 40 late in one bar and 60 in the next, and
        // the last beat of both is left out.
        let one = |k: i64| {
            let late = if k % 4 == 1 { 40 + k / 16 * 20 } else { 0 };
            (k * BEAT / 4 + late, 0.7)
        };
        let played: Vec<_> = (0..32).filter(|k| k % 16 < 12).map(one).collect();
        let g = of(&tempo, &struck(&group(&played))).unwrap();
        assert_eq!((g.step.0, g.places, g.heard), (BEAT / 4, 16, 0x0fff));
        assert_eq!((g.late[1], g.late[13], g.late[14]), (50, 50, 0));
        assert!(of(&tempo, &struck(&group(&[(0, 0.5)]))).is_none());
    }

    #[test]
    fn a_note_before_the_bar_line_is_the_next_bars_first() {
        let tempo = TempoMap::default();
        let played: Vec<_> = (0..8).map(|k| (k * BEAT - 30, 0.7)).skip(1).collect();
        let g = of(&tempo, &struck(&group(&played))).unwrap();
        assert_eq!(g.late[0], -30);
        let out = put(&tempo, &group(&[(4 * BEAT, 0.7)]), Put { groove: g, time: 1.0, loud: 0.0 });
        assert_eq!(starts(&out), [4 * BEAT - 30]);
    }
}
