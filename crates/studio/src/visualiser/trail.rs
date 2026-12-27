//! **What each point has carried lately**, on one time axis.
//!
//! A [`Trail`] is one point's recent past: the samples themselves for a few
//! seconds (what a spectrum, a scope and a grab are cut from) and their
//! extremes for most of a minute (what a waveform bars long is drawn from).
//! [`Trails`] keeps one per point being listened to and answers for time.
//!
//! # Time
//!
//! Everything here is counted in samples **kept**, from zero, and one count
//! does for every point: a point that runs late is stored where its sound
//! belongs, so reading two of them at the same time compares like with like —
//! a plugin's input with its output, or two branches with their sum. What is
//! [`now`](Trails::now) is therefore as far as the *latest* point has got.
//!
//! Sound lost on the way (see `applause_engine::probe`) is a hole of silence
//! of the right length and a number to report. Silence while the transport is
//! stopped is not kept at all: the picture stands at the last thing heard
//! instead of scrolling away, and "the last eight seconds" means eight seconds
//! of music whenever it is asked for.

use std::collections::{BTreeMap, VecDeque};

use applause_session::{Block, Point, Sampled};

/// The least of every point that is kept to the sample: enough for the longest
/// spectrum and the longest scope.
pub const SHORT: usize = 1 << 17;

/// How much of the point that can be grabbed is kept, and the most of any.
pub const LONG_SECONDS: usize = 32;

/// How much of all of them together, in samples: 64 MB. With a few points each
/// is kept for as long as a grab goes back, so another can be picked to grab
/// after the event.
const TOGETHER: usize = 1 << 23;

/// Samples in one entry of each level of the summary.
const FINE: u64 = 64;
const COARSE: u64 = 1024;

/// Entries kept at each level: at 48 kHz, 44 seconds of fine ones.
const FINE_KEPT: usize = 1 << 15;
const COARSE_KEPT: usize = 1 << 12;

/// Quieter than this is silence: −100 dB.
const SILENT: f32 = 1e-5;

/// The least and the most of a stretch of signal, over both sides.
pub type Extent = (f32, f32);

const NOTHING: Extent = (0.0, 0.0);

/// The extremes of these and of what there was already.
fn extremes(of: &[Extent], among: Extent) -> Extent {
    of.iter().fold(among, |(lo, hi), &(a, b)| {
        (if a < lo { a } else { lo }, if b > hi { b } else { hi })
    })
}

/// The extremes of every `size` samples.
struct Summary {
    size: u64,
    kept: Vec<Extent>,
    /// The entry being filled, and what it has so far.
    open: u64,
    so_far: Extent,
}

impl Summary {
    fn new(size: u64, kept: usize) -> Self {
        Self {
            size,
            kept: vec![NOTHING; kept],
            open: 0,
            so_far: NOTHING,
        }
    }

    /// Take the extremes of samples all inside one entry.
    fn push(&mut self, at: u64, (lo, hi): Extent) {
        let entry = at / self.size;
        if entry != self.open {
            // Anything skipped was never heard, and must not show what was
            // there a whole ring ago.
            let skipped = (entry.saturating_sub(self.open)).min(self.kept.len() as u64);
            for k in 1..=skipped {
                let len = self.kept.len() as u64;
                self.kept[((self.open + k) % len) as usize] = NOTHING;
            }
            self.open = entry;
            self.so_far = (lo, hi);
        } else {
            self.so_far = (self.so_far.0.min(lo), self.so_far.1.max(hi));
        }
        let len = self.kept.len() as u64;
        self.kept[(entry % len) as usize] = self.so_far;
    }

    fn over(&self, from: u64, until: u64) -> Extent {
        let len = self.kept.len() as u64;
        let first = (from / self.size).max((self.open + 1).saturating_sub(len));
        let last = (until.div_ceil(self.size)).min(self.open + 1);
        let (from, many) = ((first % len) as usize, last.saturating_sub(first) as usize);
        // What is left of them past the ring's edge is at its beginning.
        let before = many.min(self.kept.len() - from);
        let some = &self.kept[from..from + before];
        extremes(&self.kept[..many - before], extremes(some, NOTHING))
    }
}

/// Somewhere to put both sides of a stretch together.
pub type Room = (Vec<f32>, Vec<f32>);

/// One point's recent past.
pub struct Trail {
    l: Vec<f32>,
    r: Vec<f32>,
    /// The first sample ever kept, and one past the last.
    start: Option<u64>,
    end: u64,
    /// How late the point ran when last heard, or `None` if it was not there.
    lag: Option<u32>,
    fine: Summary,
    coarse: Summary,
}

impl Trail {
    fn new(cap: usize) -> Self {
        Self {
            l: vec![0.0; cap],
            r: vec![0.0; cap],
            start: None,
            end: 0,
            lag: None,
            fine: Summary::new(FINE, FINE_KEPT),
            coarse: Summary::new(COARSE, COARSE_KEPT),
        }
    }

    /// Whether the mix has this point.
    pub fn there(&self) -> bool {
        self.lag.is_some()
    }

    /// How late it runs, in samples.
    pub fn lag(&self) -> u32 {
        self.lag.unwrap_or(0)
    }

    /// One past the last sample there is.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// The first sample there still is.
    pub fn oldest(&self) -> u64 {
        let kept = self.end.saturating_sub(self.l.len() as u64);
        self.start.map_or(self.end, |start| start.max(kept))
    }

    fn resize(&mut self, cap: usize) {
        if cap == self.l.len() {
            return;
        }
        let keep = (cap.min(self.l.len()) as u64).min(self.end);
        let (mut l, mut r) = (vec![0.0; cap], vec![0.0; cap]);
        for t in self.end - keep..self.end {
            let old = (t % self.l.len() as u64) as usize;
            let new = (t % cap as u64) as usize;
            (l[new], r[new]) = (self.l[old], self.r[old]);
        }
        (self.l, self.r) = (l, r);
    }

    /// Put samples where they belong: from `at` on. Anything between what is
    /// kept and there is silence, and anything before is written over.
    fn put(&mut self, at: u64, l: &[f32], r: &[f32]) {
        let cap = self.l.len() as u64;
        let gap = at.saturating_sub(self.end).min(cap);
        for t in at - gap..at {
            let i = (t % cap) as usize;
            (self.l[i], self.r[i]) = (0.0, 0.0);
        }
        // Runs that stay inside one fine entry and do not cross the ring's
        // edge, so the inner loops are straight ones.
        let mut done = 0;
        while done < l.len() {
            let t = at + done as u64;
            let i = (t % cap) as usize;
            let run = (FINE - t % FINE) as usize;
            let run = run.min(l.len() - done).min(cap as usize - i);
            let (a, b) = (&l[done..done + run], &r[done..done + run]);
            self.l[i..i + run].copy_from_slice(a);
            self.r[i..i + run].copy_from_slice(b);
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for &x in a.iter().chain(b) {
                lo = if x < lo { x } else { lo };
                hi = if x > hi { x } else { hi };
            }
            self.fine.push(t, (lo, hi));
            self.coarse.push(t, (lo, hi));
            done += run;
        }
        self.start = self.start.or(Some(at));
        self.end = at + l.len() as u64;
    }

    /// The `n` samples up to `until`, oldest first; silence where there are
    /// none. As they are kept if they lie in one piece, which they nearly
    /// always do, and otherwise put together in `room`.
    pub fn read<'a>(&'a self, until: u64, n: usize, room: &'a mut Room) -> (&'a [f32], &'a [f32]) {
        let cap = self.l.len() as u64;
        let from = until.saturating_sub(n as u64);
        let at = (from % cap) as usize;
        let kept = until >= n as u64 && until <= self.end && from + cap >= self.end;
        if kept && at + n <= self.l.len() {
            return (&self.l[at..at + n], &self.r[at..at + n]);
        }
        self.window(until, n, &mut room.0, &mut room.1);
        (&room.0, &room.1)
    }

    /// The same, as a copy.
    pub fn window(&self, until: u64, n: usize, l: &mut Vec<f32>, r: &mut Vec<f32>) {
        let cap = self.l.len() as u64;
        let oldest = self.end.saturating_sub(cap);
        for (out, x) in [(l, &self.l), (r, &self.r)] {
            out.clear();
            let mut t = until as i64 - n as i64;
            while t < until as i64 {
                let left = (until as i64 - t) as usize;
                let have = t >= oldest as i64 && t < self.end as i64;
                if !have {
                    let to = match t < oldest as i64 {
                        true => (oldest as i64).min(until as i64),
                        false => until as i64,
                    };
                    let to = to.max(t + 1);
                    out.extend(std::iter::repeat_n(0.0, (to - t) as usize));
                    t = to;
                    continue;
                }
                let i = (t as u64 % cap) as usize;
                let run = left
                    .min(cap as usize - i)
                    .min((self.end as i64 - t) as usize);
                out.extend_from_slice(&x[i..i + run]);
                t += run as i64;
            }
        }
    }

    /// The least and most of everything from `from` until `until`.
    pub fn extent(&self, from: u64, until: u64) -> Extent {
        let summary = match until.saturating_sub(from) >= 2 * COARSE {
            true => &self.coarse,
            false => &self.fine,
        };
        summary.over(from, until.min(self.end))
    }
}

/// The transport over a stretch of kept time.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// When it began, in time kept.
    from: u64,
    /// Where the transport was then, in samples.
    at: u64,
    rolling: bool,
}

/// Every point being listened to.
#[derive(Default)]
pub struct Trails {
    trails: BTreeMap<Point, Trail>,
    runs: VecDeque<Run>,
    /// One past the last sample kept of a point that is not late.
    end: u64,
    /// The engine's clock at the end of the last block.
    clock: Option<u64>,
    /// How much silence has gone by since anything was heard, in samples.
    quiet: u64,
    /// The last sound that was lost on the way: how much, and when it was.
    missed: Option<(u64, u64)>,
    rate: f32,
}

/// How many changes of transport are remembered: a loop of one beat for as
/// long as the summary goes back.
const RUNS: usize = 256;

impl Trails {
    /// Keep exactly `points`, and `long` of them for as long as a grab goes
    /// back. The ones already kept stay as they are.
    pub fn keep(&mut self, points: &[Point], long: Option<Point>, rate: f32) {
        let most = rate as usize * LONG_SECONDS;
        let each = (TOGETHER / points.len().max(1)).min(most).max(SHORT);
        self.keep_each(points, rate, |p| if long == Some(p) { most } else { each });
    }

    /// Keep exactly `points`, and no more of any than a spectrum or a scope is
    /// cut from.
    pub fn keep_short(&mut self, points: &[Point], rate: f32) {
        self.keep_each(points, rate, |_| SHORT);
    }

    fn keep_each(&mut self, points: &[Point], rate: f32, room: impl Fn(Point) -> usize) {
        if rate != self.rate {
            *self = Self {
                rate,
                ..Self::default()
            };
        }
        self.trails.retain(|p, _| points.contains(p));
        for &p in points {
            let cap = room(p);
            let trail = self.trails.entry(p).or_insert_with(|| Trail::new(cap));
            trail.resize(cap);
        }
    }

    /// Take a block.
    pub fn take(&mut self, block: &Block<'_>) {
        let mut heard = false;
        // Of what is kept here: a block has other people's points in it too.
        block.each(|s| {
            heard |= self.trails.contains_key(&s.point)
                && s.l.iter().chain(s.r).any(|x| x.abs() > SILENT)
        });
        let paused = self.quiet > self.pause();
        self.quiet = match heard || block.playing {
            true => 0,
            false => self.quiet + block.frames as u64,
        };
        let lost = match self.clock {
            // Nor is it while nothing is kept: an app with nothing to draw
            // stops reading.
            Some(c) if block.clock > c && !paused => block.clock - c,
            // A new engine counts from zero again, and nothing was lost.
            _ => 0,
        };
        self.clock = Some(block.clock + block.frames as u64);
        // A moment of it is kept, so a note's last release is not cut off
        // where it fell under the threshold.
        if self.quiet > self.pause() {
            return;
        }
        // No use counting a hole longer than anything is kept for.
        self.end += lost.min(self.rate as u64 * 60);
        if lost > 0 {
            self.missed = Some((lost, self.end));
        }
        self.note_run(block, lost);
        let end = self.end;
        let trails = &mut self.trails;
        block.each(|s| {
            let Some(t) = trails.get_mut(&s.point) else {
                return;
            };
            t.lag = s.lag;
            let lag = u64::from(s.lag.unwrap_or(0));
            // What belongs before the beginning has nowhere to go.
            let skip = (lag.saturating_sub(end) as usize).min(s.l.len());
            t.put(
                (end + skip as u64) - lag.min(end + skip as u64),
                &s.l[skip..],
                &s.r[skip..],
            );
        });
        self.end += block.frames as u64;
    }

    fn note_run(&mut self, block: &Block<'_>, lost: u64) {
        let next = Run {
            from: self.end,
            at: block.at,
            rolling: block.playing,
        };
        let carries_on = self.runs.back().is_some_and(|run| {
            let gone = match run.rolling {
                true => self.end - run.from,
                false => 0,
            };
            run.rolling == block.playing && run.at + gone == block.at && lost == 0
        });
        if !carries_on {
            self.runs.push_back(next);
            if self.runs.len() > RUNS {
                self.runs.pop_front();
            }
        }
    }

    pub fn get(&self, p: Point) -> Option<&Trail> {
        self.trails.get(&p)
    }

    /// As far as every point in `of` has got.
    pub fn now(&self, of: &[Point]) -> u64 {
        let late = of.iter().filter_map(|p| self.get(*p)).map(Trail::lag).max();
        self.end.saturating_sub(u64::from(late.unwrap_or(0)))
    }

    /// Where on the timeline the sound at `t` belongs, in samples, and whether
    /// the transport was rolling then.
    pub fn position(&self, t: u64) -> Option<(u64, bool)> {
        let run = self.runs.iter().rev().find(|run| run.from <= t)?;
        Some(match run.rolling {
            true => (run.at + (t - run.from), true),
            false => (run.at, false),
        })
    }

    /// When the timeline was last at `at`, looking only before `until`.
    /// The inverse of [`position`](Self::position), as far as it has one.
    pub fn when(&self, at: u64, until: u64) -> Option<u64> {
        let mut end = until;
        for run in self.runs.iter().rev() {
            if run.from > end {
                continue;
            }
            if run.rolling && at >= run.at && at - run.at < end - run.from {
                return Some(run.from + (at - run.at));
            }
            end = run.from;
        }
        None
    }

    /// Where the stretch of unbroken time that `t` is in began.
    pub fn unbroken_since(&self, t: u64) -> u64 {
        let run = self.runs.iter().rev().find(|run| run.from <= t);
        run.map_or(0, |run| run.from)
    }

    /// Whether anything is coming in that would change a picture.
    pub fn moving(&self) -> bool {
        self.clock.is_some() && self.quiet <= self.pause()
    }

    /// How much silence is kept once the transport has stopped.
    fn pause(&self) -> u64 {
        self.rate as u64 / 4
    }

    /// Seconds of sound lost on the way here, if any was in the last few.
    pub fn missed(&self) -> Option<f32> {
        let (lost, when) = self.missed?;
        (self.end - when < 4 * self.rate as u64).then_some(lost as f32 / self.rate)
    }

    pub fn rate(&self) -> f32 {
        self.rate
    }

    pub fn is_empty(&self) -> bool {
        self.end == 0
    }

    /// The last `seconds` of sound at `p`: up to the last thing heard, with
    /// the silence after it left out. `None` if there was none.
    pub fn grab(&self, p: Point, seconds: f32) -> Option<Sampled> {
        let trail = self.get(p)?;
        let (mut l, mut r) = (Vec::new(), Vec::new());
        let all = trail.l.len().min(trail.end as usize);
        trail.window(trail.end, all, &mut l, &mut r);
        let loud = |x: &f32| x.abs() > SILENT;
        let last = l.iter().rposition(loud).max(r.iter().rposition(loud))? + 1;
        // No further back than the point has been listened to.
        let begins = trail.end - all as u64;
        let first = last
            .saturating_sub((seconds * self.rate) as usize)
            .max((trail.oldest() - begins) as usize);
        let from = begins + first as u64;
        Some(Sampled {
            at: self.position(from).map_or(0, |(at, _)| at),
            l: l[first..last].to_vec(),
            r: r[first..last].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::TrackId;
    use applause_session::Signal;

    const RATE: f32 = 48_000.0;
    const A: Point = Point::Output(TrackId(1));
    const B: Point = Point::Master;

    /// Blocks of 256, each point a ramp counted in samples of song, a millionth
    /// each — as it is `lag` samples late.
    struct Player {
        trails: Trails,
        clock: u64,
        at: u64,
        playing: bool,
        points: Vec<(Point, u32)>,
    }

    impl Player {
        fn new(points: &[(Point, u32)]) -> Self {
            let mut trails = Trails::default();
            let names: Vec<Point> = points.iter().map(|(p, _)| *p).collect();
            trails.keep(&names, names.first().copied(), RATE);
            Self {
                trails,
                clock: 0,
                at: 0,
                playing: true,
                points: points.to_vec(),
            }
        }

        fn play(&mut self, blocks: usize) {
            for _ in 0..blocks {
                let ramp = |lag: u32| -> Vec<f32> {
                    (0..256)
                        .map(|k| match self.playing {
                            true => value((self.at + k) as i64 - i64::from(lag)),
                            false => 0.0,
                        })
                        .collect()
                };
                let sound: Vec<Vec<f32>> = self.points.iter().map(|(_, lag)| ramp(*lag)).collect();
                let signals: Vec<Signal> = self
                    .points
                    .iter()
                    .zip(&sound)
                    .map(|((point, lag), x)| Signal {
                        point: *point,
                        lag: Some(*lag),
                        l: x,
                        r: x,
                    })
                    .collect();
                let block = Block::made(self.clock, self.at, self.playing, &signals);
                self.trails.take(&block);
                self.clock += 256;
                if self.playing {
                    self.at += 256;
                }
            }
        }

        fn window(&self, p: Point, until: u64, n: usize) -> Vec<f32> {
            let (mut l, mut r) = (Vec::new(), Vec::new());
            self.trails.get(p).unwrap().window(until, n, &mut l, &mut r);
            assert_eq!(l, r);
            assert_eq!(l.len(), n);
            let mut room = Room::default();
            let read = self.trails.get(p).unwrap().read(until, n, &mut room);
            assert!(read == (&l[..], &r[..]));
            l
        }
    }

    fn value(at: i64) -> f32 {
        match at < 0 {
            true => 0.0,
            false => 0.01 + at as f32 * 1e-6,
        }
    }

    #[test]
    fn a_late_point_is_kept_where_its_sound_belongs() {
        let mut p = Player::new(&[(A, 0), (B, 100)]);
        p.play(20);
        let now = p.trails.now(&[A, B]);
        assert_eq!(now, 20 * 256 - 100, "as far as the later one has got");
        assert_eq!(p.window(A, now, 64), p.window(B, now, 64));
        assert_eq!(p.window(A, now, 1), [value(now as i64 - 1)]);
        assert_eq!(p.trails.now(&[A]), 20 * 256);
    }

    #[test]
    fn what_is_lost_is_a_hole_as_long_as_what_went_missing() {
        let mut p = Player::new(&[(A, 0)]);
        p.play(4);
        (p.clock, p.at) = (p.clock + 512, p.at + 512);
        p.play(4);
        assert_eq!(p.trails.missed(), Some(512.0 / RATE));
        let all = p.window(A, p.trails.now(&[A]), 10 * 256);
        assert!(all[1024..1536].iter().all(|x| *x == 0.0));
        assert_eq!(all[1536], value(1536));
        assert_eq!(p.trails.position(1536), Some((1536, true)));
        p.play(1000);
        assert_eq!(p.trails.missed(), None, "only for a few seconds");
    }

    #[test]
    fn a_stopped_transport_stands_still_and_nothing_is_lost_by_it() {
        let mut p = Player::new(&[(A, 0)]);
        p.play(100);
        p.playing = false;
        p.play(1000);
        let now = p.trails.now(&[A]);
        assert!(now < 100 * 256 + 13_000, "a quarter of a second: {now}");
        assert!(!p.trails.moving());
        p.playing = true;
        p.play(10);
        assert!(p.trails.moving());
        assert_eq!(p.trails.missed(), None);
        assert_eq!(p.trails.position(now), Some((100 * 256, true)));
    }

    #[test]
    fn the_song_is_found_where_it_was_last_played() {
        let mut p = Player::new(&[(A, 0)]);
        p.play(10);
        // Twice round a loop of four blocks.
        for _ in 0..2 {
            p.at = 1024;
            p.play(4);
        }
        let now = p.trails.now(&[A]);
        let t = p.trails.when(1030, now).unwrap();
        assert_eq!(t, (10 + 4) * 256 + 6);
        assert_eq!(p.trails.position(t), Some((1030, true)));
        assert_eq!(p.trails.when(10, now), Some(10), "before the loop, once");
        assert_eq!(p.trails.when(2560, now), None, "never played");
        assert_eq!(p.window(A, t + 1, 1), [value(1030)]);
    }

    #[test]
    fn a_grab_is_the_last_of_the_sound_and_no_more_than_was_heard() {
        let mut p = Player::new(&[(A, 0)]);
        p.play(400);
        p.playing = false;
        p.play(100);
        let got = p.trails.grab(A, 1.0).unwrap();
        assert_eq!(got.l.len(), 48_000);
        assert_eq!(got.at, 400 * 256 - 48_000);
        assert_eq!(*got.l.last().unwrap(), value(400 * 256 - 1));
        assert_eq!(p.trails.grab(A, 30.0).unwrap().l.len(), 400 * 256);
        assert_eq!(p.trails.grab(B, 1.0), None);

        // A point that is listened to later has only what was heard since.
        p.points.push((B, 0));
        p.trails.keep(&[A, B], Some(B), RATE);
        p.playing = true;
        p.play(8);
        assert_eq!(p.trails.grab(B, 30.0).unwrap().l.len(), 8 * 256);
        assert!(p.trails.grab(A, 30.0).unwrap().l.len() > 400 * 256);
    }

    #[test]
    fn a_stretch_is_read_the_same_wherever_it_lies() {
        let mut p = Player::new(&[(A, 0)]);
        p.trails.keep_short(&[A], RATE);
        p.play(2);
        // From before there was anything until after there is.
        for (until, n) in [(512, 512), (512, 600), (600, 300), (100, 30), (0, 10)] {
            p.window(A, until, n);
        }
        // Several times round.
        p.play(3 * SHORT / 256);
        let end = p.trails.now(&[A]);
        for back in (0..SHORT as u64 + 2_000).step_by(700) {
            let until = end - back;
            let got = p.window(A, until, 1_000);
            if back + 1_000 <= SHORT as u64 {
                assert_eq!(got[0], value(until as i64 - 1_000));
                assert_eq!(got[999], value(until as i64 - 1));
            }
        }
    }

    #[test]
    fn the_extremes_are_those_of_the_samples_at_every_length() {
        let mut p = Player::new(&[(A, 0)]);
        p.play(400);
        let trail = p.trails.get(A).unwrap();
        for (from, until) in [(6_400, 6_464), (64_000, 70_400), (0, 102_400)] {
            let (lo, hi) = trail.extent(from, until);
            assert_eq!(lo, 0.0, "about zero, always");
            let exact = value(until as i64 - 1);
            assert!((hi - exact).abs() < 1.1e-3, "{hi} for {exact}");
        }
        assert_eq!(trail.extent(500_000, 600_000), (0.0, 0.0));
    }
}
