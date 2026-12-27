//! **Sound over time, painted**: how long a stretch, what it is lined up to,
//! and a waveform of it.
//!
//! One [`Across`] is worked out a frame — what time each column of the picture
//! shows — and every waveform is drawn through it, so a track and the sum it is
//! part of cannot be a sample apart.

use applause_model::document::Document;
use applause_time::MusicalTime;
use egui::epaint::Mesh;
use egui::{pos2, Align2, Color32, FontId, Painter, Rect, Shape, Stroke};

use super::plot::ribbon;
use super::trail::{Extent, Trail, Trails};
use crate::theme;

/// How much time is across the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Ms(u32),
    Beat,
    Bars(u32),
}

impl Span {
    pub const ALL: [Span; 11] = [
        Span::Ms(5),
        Span::Ms(10),
        Span::Ms(20),
        Span::Ms(50),
        Span::Ms(100),
        Span::Ms(500),
        Span::Beat,
        Span::Bars(1),
        Span::Bars(2),
        Span::Bars(4),
        Span::Bars(8),
    ];

    pub fn name(self) -> String {
        match self {
            Span::Ms(n) => format!("{n} ms"),
            Span::Beat => "1 beat".into(),
            Span::Bars(1) => "1 bar".into(),
            Span::Bars(n) => format!("{n} bars"),
        }
    }
}

/// What holds the picture still.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sync {
    /// The song: the bars stand still and the sound is drawn along them.
    #[default]
    Bars,
    /// Nothing: the newest is at the right and it all moves left.
    Scroll,
    /// The wave: it starts where the sum crosses zero going up, so a steady
    /// tone stands still.
    Trigger,
}

/// What one column shows: from when, until when, and whether it is what was
/// there the last time round rather than this time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slice {
    pub from: u64,
    pub until: u64,
    pub old: bool,
}

/// The time across a picture.
pub struct Across {
    pub rect: Rect,
    /// Points a column.
    step: f32,
    slices: Vec<Option<Slice>>,
    /// Lines to draw: where, whether a strong one, and what to call it.
    lines: Vec<(f32, bool, String)>,
    /// Samples in a point, for a picture fine enough to draw the curve itself.
    pub per_point: f64,
    /// The column being written, when the bars stand still.
    pub head: Option<f32>,
    /// Then, where the song is in the first column, and samples a column.
    song: Option<(u64, f64)>,
}

/// What [`Across::new`] goes by.
pub struct Asked<'a> {
    pub doc: &'a Document,
    pub trails: &'a Trails,
    /// The newest there is, in time kept.
    pub now: u64,
    pub span: Span,
    pub sync: Sync,
    /// What a trigger listens to.
    pub by: Option<&'a Trail>,
    pub step: f32,
}

impl Across {
    pub fn new(rect: Rect, asked: &Asked<'_>) -> Self {
        let rate = asked.trails.rate().max(1.0);
        let tempo = &asked.doc.tempo;
        // Where the song is, for a span counted in it.
        let (at, _) = asked.trails.position(last(asked.now)).unwrap_or((0, false));
        // The tick the sample is in, and not the nearest, which just before a
        // bar is in the next one.
        let mut here = tempo.samples_to_ticks(at, rate as u32);
        if tempo.ticks_to_samples(here, rate as u32) > at {
            here -= MusicalTime(1);
        }
        let bars = |n: u32| -> (u64, u64) {
            let bar = tempo.bar_beat_at(here).bar.max(1);
            let first = bar - (bar - 1) % n;
            let edge = |b: u32| tempo.ticks_to_samples(tempo.start_of_bar(b), rate as u32);
            (edge(first), edge(first + n))
        };
        let (window, held) = match asked.span {
            Span::Ms(ms) => {
                let n = (f64::from(ms) * 1e-3 * f64::from(rate)) as u64;
                let n = n.max(1);
                (n, (at - at % n, at - at % n + n))
            }
            Span::Beat => {
                let beat = here.beats().floor();
                let edge = |b: f64| tempo.beats_to_samples(b, rate as u32);
                let held = (edge(beat), edge(beat + 1.0));
                (held.1 - held.0, held)
            }
            Span::Bars(n) => {
                let held = bars(n);
                (held.1 - held.0, held)
            }
        };
        let window = window.max(1);
        let columns = ((rect.width() / asked.step) as usize).max(1);
        let per = window as f64 / columns as f64;
        let mut out = Self {
            rect,
            step: asked.step,
            slices: Vec::with_capacity(columns),
            lines: Vec::new(),
            per_point: window as f64 / f64::from(rect.width().max(1.0)),
            head: None,
            song: None,
        };
        match asked.sync {
            Sync::Bars => out.by_bars(asked, held, columns, per),
            Sync::Scroll | Sync::Trigger => {
                let end = match asked.sync {
                    Sync::Trigger => triggered(asked, window),
                    _ => asked.now,
                };
                let from = end as i64 - window as i64;
                for c in 0..columns {
                    let edge = |c: usize| from + (c as f64 * per) as i64;
                    let (a, b) = (edge(c), edge(c + 1));
                    out.slices.push((a >= 0).then(|| Slice {
                        from: a as u64,
                        until: (b.max(a + 1)) as u64,
                        old: false,
                    }));
                }
            }
        }
        out.rule(asked, window, rate);
        out
    }

    /// The columns of a stretch of song, each from the last time the song was
    /// there — or, ahead of the playhead where it has not been yet, from the
    /// stretch before.
    fn by_bars(&mut self, asked: &Asked<'_>, held: (u64, u64), columns: usize, per: f64) {
        let now = asked.now;
        let here = asked.trails.position(last(now)).map_or(0, |(at, _)| at);
        let window = held.1 - held.0;
        self.song = Some((held.0, per));
        for c in 0..columns {
            let edge = |c: usize| held.0 + (c as f64 * per) as u64;
            let (a, b) = (edge(c), edge(c + 1).max(edge(c) + 1));
            // All of the column, not only its start: the one under the
            // playhead is not finished, and the loop may wrap inside one.
            let before = a.checked_sub(window);
            let this = asked.trails.when(a, now);
            let slice = match this {
                Some(t) => Some(Slice {
                    from: t,
                    until: t + (b - a),
                    // This time round if it is as long ago as the playhead
                    // is further on.
                    old: a > here || last(now) - t > here - a,
                }),
                None => before
                    .and_then(|a| asked.trails.when(a, now))
                    .map(|t| Slice {
                        from: t,
                        until: t + (b - a),
                        old: true,
                    }),
            };
            self.slices.push(slice);
        }
        let along = (here.saturating_sub(held.0)) as f32 / window.max(1) as f32;
        self.head = Some(self.rect.min.x + along.min(1.0) * self.rect.width());
    }

    /// Lines at the bars and beats, or at round numbers of milliseconds.
    fn rule(&mut self, asked: &Asked<'_>, window: u64, rate: f32) {
        let long = matches!(asked.span, Span::Beat | Span::Bars(_) | Span::Ms(500..));
        if !long {
            let ms = window as f32 / rate * 1e3;
            let step = [1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0]
                .into_iter()
                .find(|s| ms / s <= 10.0)
                .unwrap_or(200.0);
            let mut t = step;
            while t < ms {
                let x = self.rect.min.x + t / ms * self.rect.width();
                self.lines.push((x, false, format!("{t:.0} ms")));
                t += step;
            }
            return;
        }
        // A line where the beat changes from one column to the next. Asked of
        // the columns, so it is right whatever holds the picture.
        let tempo = &asked.doc.tempo;
        let mut before = None;
        for (c, slice) in self.slices.iter().enumerate() {
            let x = self.rect.min.x + c as f32 * self.step;
            let at = match self.song {
                // Where the column is in the song, played there or not.
                Some((first, per)) => Some(first + (c as f64 * per) as u64),
                None => slice
                    .and_then(|s| asked.trails.position(s.from))
                    .map(|(at, _)| at),
            };
            let Some(at) = at else {
                before = None;
                continue;
            };
            let b = tempo.bar_beat_at(tempo.samples_to_ticks(at, rate as u32));
            let now = (b.bar, b.beat);
            if before.is_some_and(|was| was != now) || (c == 0 && b.tick < 4) {
                let strong = b.beat == 1;
                let name = match strong {
                    true => format!("{}", b.bar),
                    false => String::new(),
                };
                self.lines.push((x, strong, name));
            }
            before = Some(now);
        }
    }

    pub fn paint(&self, p: &Painter, rect: Rect, names: bool) {
        // Too close together to count is worse than not there.
        let close = self.lines.len() as f32 * 7.0 > rect.width();
        for (x, strong, name) in &self.lines {
            if close && !strong {
                continue;
            }
            let colour = match strong {
                true => theme::grid_bar(),
                false => theme::grid(),
            };
            p.vline(*x, rect.y_range(), Stroke::new(1.0, colour));
            if names && !name.is_empty() && *x < rect.max.x - 24.0 {
                let at = pos2(x + 3.0, rect.min.y + 1.0);
                let font = FontId::proportional(9.0);
                p.text(at, Align2::LEFT_TOP, name, font, theme::text_dim());
            }
        }
    }

    /// The column under `x`.
    pub fn column(&self, x: f32) -> usize {
        ((x - self.rect.min.x) / self.step).max(0.0) as usize
    }

    pub fn slice_at(&self, x: f32) -> Option<Slice> {
        *self.slices.get(self.column(x))?
    }

    /// The least and most of `trail` in each column.
    pub fn extents(&self, trail: &Trail) -> Vec<Extent> {
        let of = |s: &Option<Slice>| s.map_or((0.0, 0.0), |s| trail.extent(s.from, s.until));
        self.slices.iter().map(of).collect()
    }

    /// `trail` as a waveform about the middle of `rect`, with full scale at
    /// its edges after multiplying by `gain`. `extents` are [its
    /// own](Self::extents).
    pub fn wave(
        &self,
        p: &Painter,
        rect: Rect,
        trail: &Trail,
        extents: &[Extent],
        gain: f32,
        colour: Color32,
    ) {
        if self.per_point < 4.0 {
            return self.curve(p, rect, trail, gain, colour);
        }
        self.envelope(p, rect, extents, gain, colour);
    }

    /// How much louder `b` is than `a` in each column, in dB, going by the
    /// peaks within a cycle or so of it: the gain a compressor is at, as it
    /// moves. Nothing where `a` is as good as silent, and nothing at all for
    /// a picture too short to have an answer.
    pub fn gains(&self, a: &Trail, b: &Trail, rate: f32) -> Vec<Option<f32>> {
        let near = (0.012 * rate) as u64;
        let long = self.per_point * f64::from(self.rect.width()) > f64::from(rate) * 0.4;
        let peak = |t: &Trail, s: Slice| {
            let (lo, hi) = t.extent(s.from.saturating_sub(near), s.until + near);
            hi.max(-lo)
        };
        let of = |s: &Option<Slice>| {
            let s = s.filter(|s| !s.old && long)?;
            let (a, b) = (peak(a, s), peak(b, s));
            (a > 1e-3).then(|| 20.0 * (b.max(1e-5) / a).log10())
        };
        self.slices.iter().map(of).collect()
    }

    /// Where column `c` is drawn.
    pub fn x(&self, c: usize) -> f32 {
        self.rect.min.x + c as f32 * self.step
    }

    /// Any extremes a column, as a waveform.
    pub fn envelope(
        &self,
        p: &Painter,
        rect: Rect,
        extents: &[Extent],
        gain: f32,
        colour: Color32,
    ) {
        let mid = rect.center().y;
        let half = rect.height() * 0.5;
        let mut mesh = Mesh::default();
        let mut c = 0;
        while c < self.slices.len() {
            let old = |s: &Option<Slice>| s.map(|s| s.old);
            let kind = old(&self.slices[c]);
            let run = self.slices[c..].iter().take_while(|s| old(s) == kind);
            let run = run.count();
            if let Some(old) = kind {
                let colour = match old {
                    true => colour.gamma_multiply(0.35),
                    false => colour,
                };
                // One more column, so this run meets the next.
                let upto = (c + run + 1).min(self.slices.len());
                let band = (c..upto).filter_map(|k| {
                    self.slices[k]?;
                    let (lo, hi) = extents[k];
                    let y = |v: f32| mid - (v * gain).clamp(-1.0, 1.0) * half;
                    // Never thinner than a line, or silence is nothing.
                    let (a, b) = (y(hi), y(lo));
                    let thin = ((1.0 - (b - a)) * 0.5).max(0.0);
                    let x = self.rect.min.x + k as f32 * self.step;
                    Some((x, a - thin, b + thin))
                });
                ribbon(&mut mesh, band, colour);
            }
            c += run;
        }
        p.add(Shape::mesh(mesh));
    }

    /// The curve itself, sample by sample.
    fn curve(&self, p: &Painter, rect: Rect, trail: &Trail, gain: f32, colour: Color32) {
        let (Some(first), Some(last)) = (
            self.slices.iter().flatten().next(),
            self.slices.iter().flatten().next_back(),
        ) else {
            return;
        };
        let n = last.until.saturating_sub(first.from) as usize;
        let (mut l, mut r) = (Vec::new(), Vec::new());
        trail.window(last.until, n, &mut l, &mut r);
        let mid = rect.center().y;
        let half = rect.height() * 0.5;
        // From the right, where the newest is: a trail that does not go back
        // far enough leaves the left of the picture empty.
        let line = |x: &[f32]| {
            let at = |(k, v): (usize, &f32)| {
                let back = (n - k) as f64 / self.per_point;
                pos2(
                    rect.max.x - back as f32,
                    mid - (v * gain).clamp(-1.0, 1.0) * half,
                )
            };
            x.iter().enumerate().map(at).collect::<Vec<_>>()
        };
        if l != r {
            let faint = Stroke::new(1.0, colour.gamma_multiply(0.45));
            p.add(Shape::line(line(&r), faint));
        }
        p.add(Shape::line(line(&l), Stroke::new(1.3, colour)));
    }
}

/// The last sample before `now`. Where that one is, is where the song has got
/// to: a render up to the end of a bar shows that bar, not the next.
fn last(now: u64) -> u64 {
    now.saturating_sub(1)
}

/// Where a picture that starts on a rising edge ends: the latest there is room
/// for, or simply the newest when there is no edge to find.
fn triggered(asked: &Asked<'_>, window: u64) -> u64 {
    let Some(trail) = asked.by else {
        return asked.now;
    };
    // As far back as one cycle of the lowest note there is.
    let search = (asked.trails.rate() / 20.0) as usize;
    let until = asked.now.saturating_sub(window);
    let (mut l, mut r) = (Vec::new(), Vec::new());
    trail.window(until, search, &mut l, &mut r);
    let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| (a + b) * 0.5).collect();
    let most = mono.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    // Only after it has been well under zero, so a wobble about the line is
    // not an edge; and of those the first, going by where the wave is lowest
    // before it.
    let low = -0.3 * most;
    let mut armed = false;
    let mut edge = None;
    for (k, w) in mono.windows(2).enumerate() {
        armed |= w[0] < low;
        if armed && w[0] < 0.0 && w[1] >= 0.0 {
            edge = Some(k + 1);
            armed = false;
        }
    }
    match edge {
        Some(k) if most > 0.0 => until - (mono.len() - k) as u64 + window,
        _ => asked.now,
    }
}

/// The largest sample in a picture of these.
pub fn most(of: &[Extent]) -> f32 {
    of.iter().fold(0.0f32, |m, (lo, hi)| m.max(*hi).max(-lo))
}

/// The gain to draw a picture whose largest sample is `most` at: a power of
/// two, so it is a round number to read and steady from frame to frame.
pub fn gain_for(most: f32) -> f32 {
    if most <= 0.0 {
        return 1.0;
    }
    let mut gain = 1.0;
    while most * gain < 0.45 && gain < 64.0 {
        gain *= 2.0;
    }
    gain
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::ids::TrackId;
    use applause_session::{Block, Point, Signal};

    const P: Point = Point::Output(TrackId(1));
    const RATE: f32 = 48_000.0;
    /// A bar of 4/4 at 120.
    const BAR: u64 = 96_000;

    /// Played from `from` for `n` samples, in blocks, as `sound` says.
    fn play(trails: &mut Trails, clock: u64, from: u64, n: u64, sound: impl Fn(u64) -> f32) {
        for k in 0..n / 480 {
            let x: Vec<f32> = (0..480).map(|i| sound(from + k * 480 + i)).collect();
            let signal = Signal {
                point: P,
                lag: Some(0),
                l: &x,
                r: &x,
            };
            let (clock, at) = (clock + k * 480, from + k * 480);
            trails.take(&Block::made(clock, at, true, &[signal]));
        }
    }

    fn trails() -> Trails {
        let mut trails = Trails::default();
        trails.keep(&[P], Some(P), RATE);
        trails
    }

    fn across(trails: &Trails, span: Span, sync: Sync) -> Across {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(400.0, 100.0));
        Across::new(
            rect,
            &Asked {
                doc: &Document::default(),
                trails,
                now: trails.now(&[P]),
                span,
                sync,
                by: trails.get(P),
                step: 1.0,
            },
        )
    }

    #[test]
    fn the_bars_stand_still_and_the_last_time_round_is_ahead_of_the_playhead() {
        let mut t = trails();
        // Bars 1 and 2, and then half of bar 3.
        play(&mut t, 0, 0, 2 * BAR + BAR / 2, |_| 0.5);
        let a = across(&t, Span::Bars(2), Sync::Bars);
        let at = |c: usize| a.slices[c].unwrap();
        assert_eq!((at(0).from, at(0).old), (2 * BAR, false));
        assert_eq!((at(99).old, at(101).old), (false, true));
        // Two bars before: bar 1's half way point.
        assert_eq!(at(101).from, 101 * 480);
        let head = a.head.unwrap();
        assert!((head - 100.0).abs() < 1.0, "{head}");
        let names: Vec<&str> = a.lines.iter().map(|(_, _, n)| n.as_str()).collect();
        assert_eq!(names, ["3", "", "", "", "4", "", "", ""]);
    }

    #[test]
    fn what_ends_on_a_bar_line_shows_the_bar_before_it() {
        let mut t = trails();
        play(&mut t, 0, 0, 2 * BAR, |_| 0.5);
        let a = across(&t, Span::Bars(1), Sync::Bars);
        assert_eq!(a.slices[0].unwrap().from, BAR);
        assert!(a.slices.iter().all(|s| !s.unwrap().old));
    }

    #[test]
    fn round_a_loop_each_column_is_the_last_time_the_song_was_there() {
        let mut t = trails();
        play(&mut t, 0, 0, BAR, |_| 0.5);
        play(&mut t, BAR, 0, BAR / 4, |_| 0.5);
        let a = across(&t, Span::Bars(1), Sync::Bars);
        let at = |c: usize| a.slices[c].unwrap();
        assert_eq!((at(10).from, at(10).old), (BAR + 2_400, false));
        assert_eq!((at(200).from, at(200).old), (48_000, true));
    }

    #[test]
    fn a_steady_tone_stands_still_when_triggered() {
        let tone = |at: u64| (at as f32 / RATE * 220.0 * std::f32::consts::TAU).sin();
        let mut t = trails();
        for k in 0..20 {
            play(&mut t, k * 4_800, k * 4_800, 4_800, tone);
            if k < 4 {
                continue;
            }
            let a = across(&t, Span::Ms(10), Sync::Trigger);
            let start = a.slices[0].unwrap().from;
            assert!(tone(start).abs() < 0.03, "at zero: {}", tone(start));
            assert!(tone(start + 10) > 0.1, "and rising");
        }
    }

    #[test]
    fn the_gain_between_two_points_is_in_db_and_silence_has_none() {
        let mut t = trails();
        let tone = |at: u64| (at as f32 * 0.05).sin();
        play(&mut t, 0, 0, BAR / 2, |at| 0.5 * tone(at));
        play(&mut t, BAR / 2, BAR / 2, BAR / 2, |_| 0.0);
        let a = across(&t, Span::Bars(1), Sync::Bars);
        let trail = t.get(P).unwrap();
        let mut quieter = trails();
        play(&mut quieter, 0, 0, BAR / 2, |at| 0.25 * tone(at));
        let db = a.gains(trail, quieter.get(P).unwrap(), RATE);
        assert!((db[50].unwrap() + 6.02).abs() < 0.1, "{:?}", db[50]);
        assert_eq!(db[300], None);
    }

    #[test]
    fn a_quiet_picture_is_drawn_taller_by_a_round_number() {
        assert_eq!(gain_for(0.9), 1.0);
        assert_eq!(gain_for(0.2), 4.0);
        assert_eq!(gain_for(0.0), 1.0);
        assert_eq!(gain_for(1e-4), 64.0);
    }
}
