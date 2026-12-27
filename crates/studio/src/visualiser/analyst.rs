//! **Turning sound into spectra**, as much of it as a frame can afford.
//!
//! A transform is some 25 µs in an optimised build and several times that in a
//! debug one, and forty tracks want sixty a second each. So a frame has a
//! [budget](Analyst::budget): the points that must be right now — the sum, the
//! two being compared — are read every frame, and the rest take turns until the
//! time is up. With a few points everything is read every frame; with forty the
//! least recent is a few frames old, which an average over a quarter of a
//! second does not show.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use applause_session::spectrum::{Analyser, Follow, Scale, Stereo};
use applause_session::Point;

use super::trail::Trails;

/// How many columns a spectrum has: some 32 to the octave, as fine as a window
/// a thousand points wide can show.
pub const COLUMNS: usize = 320;
pub const LOWEST: f32 = 20.0;
pub const HIGHEST: f32 = 20_000.0;

/// With more points than this on screen, shorter windows: half the work, and
/// with that many curves nobody is reading two bass notes apart.
const MANY: usize = 16;

/// What is known about one point.
#[derive(Default)]
pub struct Reading {
    pub spectrum: Follow,
    pub level: Stereo,
    /// When it was last read, in time kept.
    at: u64,
}

pub struct Analyst {
    analyser: Analyser,
    scale: Scale,
    rate: f32,
    /// The window `scale` was made for.
    scaled: usize,
    readings: BTreeMap<Point, Reading>,
    /// Whose turn it is among the ones that take turns.
    turn: usize,
    /// How long a frame may go on analysing. The points that must be right,
    /// and one more, are read whatever it is.
    pub budget: Duration,
    /// The window being read, and its columns: kept for the room in them.
    l: Vec<f32>,
    r: Vec<f32>,
    columns: Vec<f32>,
}

impl Default for Analyst {
    fn default() -> Self {
        Self {
            analyser: Analyser::new(8192),
            scale: Scale::new(COLUMNS, LOWEST, HIGHEST, 8192, 48_000.0),
            rate: 48_000.0,
            scaled: 8192,
            readings: BTreeMap::new(),
            turn: 0,
            budget: Duration::from_micros(1_500),
            l: Vec::new(),
            r: Vec::new(),
            columns: Vec::new(),
        }
    }
}

/// What a picture needs.
#[derive(Clone, Copy, Debug)]
pub struct Want {
    /// Spectra as well as levels.
    pub spectra: bool,
    /// Average over about this long, in seconds.
    pub tau: f32,
}

impl Analyst {
    /// Read `points` as they are now: the first `must` of them without fail.
    /// Returns whether there was time for all of them.
    pub fn look(&mut self, trails: &Trails, points: &[Point], must: usize, want: Want) -> bool {
        self.fit(trails.rate(), points);
        let began = Instant::now();
        let now = trails.now(points);
        let must = must.min(points.len());
        for &p in &points[..must] {
            self.read(trails, p, now, want);
        }
        let rest = &points[must..];
        for k in 0..rest.len() {
            // One at least, however slow the machine: with none, the points
            // that must be right would leave the rest never read at all.
            if k > 0 && began.elapsed() >= self.budget {
                // Next frame carries on from here.
                self.turn = (self.turn + k) % rest.len();
                return false;
            }
            self.read(trails, rest[(self.turn + k) % rest.len()], now, want);
        }
        true
    }

    /// Put `points` as they are at `now` into a plain average of everything so
    /// put since [`clear`](Self::clear): how a rendered stretch is read.
    pub fn average(&mut self, trails: &Trails, points: &[Point]) {
        self.fit(trails.rate(), points);
        let now = trails.now(points);
        for &p in points {
            let Some(trail) = trails.get(p) else { continue };
            trail.window(now, self.analyser.size(), &mut self.l, &mut self.r);
            let reading = self.readings.entry(p).or_default();
            let here = Stereo::of(&self.l, &self.r);
            reading.level.peak = reading.level.peak.max(here.peak);
            let power = self.analyser.power(&self.l, &self.r);
            self.scale.fold(power, &mut self.columns);
            reading.spectrum.average(&self.columns);
            reading.at = now;
        }
    }

    /// The levels of a whole rendered stretch, worked out by whoever rendered
    /// it.
    pub fn set_level(&mut self, p: Point, level: Stereo) {
        self.readings.entry(p).or_default().level = level;
    }

    pub fn get(&self, p: Point) -> Option<&Reading> {
        self.readings.get(&p)
    }

    /// The average spectrum at `p`, as power per column, if there is one.
    pub fn spectrum(&self, p: Point) -> Option<&[f32]> {
        let mean = self.get(p)?.spectrum.mean();
        (!mean.is_empty()).then_some(mean)
    }

    /// Samples a second.
    pub fn rate(&self) -> f32 {
        self.rate
    }

    pub fn scale(&self) -> &Scale {
        &self.scale
    }

    /// How many samples a window is.
    pub fn window(&self) -> usize {
        self.analyser.size()
    }

    /// The spectrum of the one window up to `until`, with no averaging.
    pub fn instant(&mut self, trails: &Trails, p: Point, until: u64) -> &[f32] {
        self.columns.clear();
        if let Some(trail) = trails.get(p) {
            trail.window(until, self.analyser.size(), &mut self.l, &mut self.r);
            let power = self.analyser.power(&self.l, &self.r);
            self.scale.fold(power, &mut self.columns);
        }
        &self.columns
    }

    pub fn clear(&mut self) {
        self.readings.clear();
    }

    fn fit(&mut self, rate: f32, points: &[Point]) {
        let size = match points.len() > MANY {
            true => 4096,
            false => 8192,
        };
        if size != self.analyser.size() {
            self.analyser = Analyser::new(size);
        }
        if size != self.scaled || rate != self.rate {
            (self.scaled, self.rate) = (size, rate);
            self.scale = Scale::new(COLUMNS, LOWEST, HIGHEST, size, rate);
        }
        self.readings.retain(|p, _| points.contains(p));
    }

    fn read(&mut self, trails: &Trails, p: Point, now: u64, want: Want) {
        let Some(trail) = trails.get(p) else { return };
        let reading = self.readings.entry(p).or_default();
        let fresh = want.spectra && reading.spectrum.mean().is_empty();
        if reading.at == now && !fresh {
            return;
        }
        let gone = now.abs_diff(reading.at) as f32 / self.rate;
        trail.window(now, self.analyser.size(), &mut self.l, &mut self.r);
        reading.level = Stereo::of(&self.l, &self.r);
        if want.spectra {
            let power = self.analyser.power(&self.l, &self.r);
            self.scale.fold(power, &mut self.columns);
            reading.spectrum.take(&self.columns, gone, want.tau);
        } else {
            // Whatever it was is no longer what is heard.
            reading.spectrum.clear();
        }
        reading.at = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::TrackId;
    use applause_session::{Block, Signal};

    const WANT: Want = Want {
        spectra: true,
        tau: 0.1,
    };

    fn with(budget: Duration) -> Analyst {
        Analyst {
            budget,
            ..Analyst::default()
        }
    }

    fn tone(hz: f32) -> Vec<f32> {
        (0..1 << 14)
            .map(|k| 0.5 * (k as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin())
            .collect()
    }

    /// `n` points, each with a tone an eighth of a decade over the last.
    fn heard(n: u64) -> (Trails, Vec<Point>) {
        let points: Vec<Point> = (1..=n).map(|t| Point::Output(TrackId(t))).collect();
        let tones: Vec<Vec<f32>> = (0..n)
            .map(|k| tone(100.0 * 10f32.powf(k as f32 / 8.0)))
            .collect();
        let signals: Vec<Signal> = points
            .iter()
            .zip(&tones)
            .map(|(point, x)| Signal {
                point: *point,
                lag: Some(0),
                l: x,
                r: x,
            })
            .collect();
        let mut trails = Trails::default();
        trails.keep(&points, None, 48_000.0);
        trails.take(&Block::made(0, 0, true, &signals));
        (trails, points)
    }

    #[test]
    fn a_tone_is_where_it_is_and_as_loud_as_it_is() {
        let (trails, points) = heard(8);
        let mut a = with(Duration::from_secs(1));
        a.look(&trails, &points, 1, WANT);
        for (k, p) in points.iter().enumerate() {
            let x = a.spectrum(*p).unwrap();
            let most = (0..COLUMNS).max_by(|b, c| x[*b].total_cmp(&x[*c])).unwrap();
            let hz = a.scale().hz(most as f32);
            let want = 100.0 * 10f32.powf(k as f32 / 8.0);
            assert!((hz / want - 1.0).abs() < 0.05, "{hz} for {want}");
            let level = a.get(*p).unwrap().level;
            assert!((level.power - 0.125).abs() < 0.01, "{level:?}");
            assert!((level.correlation - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn with_no_time_to_spare_everything_still_gets_its_turn() {
        let (trails, points) = heard(8);
        let mut a = with(Duration::ZERO);
        let read = |a: &Analyst| points.iter().filter(|p| a.spectrum(**p).is_some()).count();
        a.look(&trails, &points, 2, WANT);
        assert_eq!(read(&a), 3, "the two that must be, and one more");
        for _ in 0..5 {
            a.look(&trails, &points, 2, WANT);
        }
        assert_eq!(read(&a), 8);
    }

    #[test]
    fn a_point_no_longer_looked_at_is_forgotten() {
        let (trails, points) = heard(3);
        let mut a = with(Duration::from_secs(1));
        a.look(&trails, &points, 3, WANT);
        a.look(&trails, &points[..1], 1, WANT);
        assert!(a.get(points[0]).is_some() && a.get(points[2]).is_none());
    }
}
