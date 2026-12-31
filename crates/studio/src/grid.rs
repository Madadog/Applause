//! **The visible grid lines**, resolved once and drawn by everyone.
//!
//! The ruler, the arrangement and the piano roll all draw the same vertical
//! lines, and they must agree exactly, so the lines are computed here from the
//! tempo map and [`paint`] draws them on the full-height canvases.
//!
//! # Two jobs
//!
//! Walking bars is easy at 4/4 and constant tempo. The map is neither in
//! general: the meter can change, and a change part-way through a bar cuts it
//! short (see [`applause_time`'s bars](applause_time#bars)). So the walk asks
//! the map where each next bar begins rather than adding a bar's length.
//!
//! The second job is **density**. At the zoom floor a five-minute song is 600
//! beats across 1200 points; drawing all of them costs real time and produces a
//! grey wash rather than a grid. [`Density`] decides which lines are worth
//! drawing at this zoom.

use egui::{Painter, Rect};

use applause_time::MusicalTime;
use applause_time::TempoMap;

use applause_edit::Snap;

use crate::theme;
use crate::upright;
use crate::view::{Ticks, View};

/// One vertical line on the timeline.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Line {
    pub at: MusicalTime,
    /// `Some(n)` for a bar line, carrying the bar number the ruler prints;
    /// `None` for a beat subdivision.
    pub bar: Option<u32>,
}

impl Line {
    pub fn is_bar(&self) -> bool {
        self.bar.is_some()
    }
}

/// What is worth drawing at the current zoom.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Density {
    /// Bars only, and only every `every` of them. Zoomed out.
    Bars { every: u32 },
    /// Bars and beats. The normal working range.
    Beats,
}

/// The smallest gap, in points, two grid lines may have before the finer of
/// them is dropped. Below this they stop reading as a grid.
const MIN_GAP: f64 = 9.0;

/// The closest two subdivision lines may be before the grid stops being drawn
/// at all, and the spacing at which it is drawn at full strength.
///
/// Separate from [`MIN_GAP`], which governs the bar and beat lines: a beat line
/// the eye cannot separate is a wash, whereas a snap grid getting too fine to
/// aim at is *information*. So it fades out over the last few points instead
/// of vanishing between one frame and the next.
const SUB_MIN_GAP: f64 = 3.0;
const SUB_FULL_GAP: f64 = 9.0;

/// A subdivision grid may be denser than the bar/beat one, because it fades
/// rather than thinning. At the 3-point floor a wide canvas wants about 640
/// lines, and [`MAX_LINES`] would leave the right third of the window bare.
const SUB_MAX_LINES: usize = 1400;

/// Never emit more than this many lines, whatever the zoom and the meter: the
/// loop count comes from user-controlled numbers (zoom × tempo × meter), and a
/// 1/128 meter should cost a slightly bare grid, not a frozen window.
const MAX_LINES: usize = 512;

impl Density {
    /// Decide from the zoom and the meter in force at the left edge.
    pub fn pick(tempo: &TempoMap, at: MusicalTime, px_per_tick: f64) -> Self {
        let beat = MusicalTime::note(tempo.time_sig_at_tick(at).1 as u32);
        if beat.0 as f64 * px_per_tick >= MIN_GAP {
            return Density::Beats;
        }
        let bar = tempo.ticks_per_bar(at).0.max(1) as f64 * px_per_tick;
        // Thin bar lines out in powers of two rather than one at a time, so
        // the grid halves as you zoom out instead of shimmering between 7 and
        // 8 bars per line.
        let mut every = 1u32;
        while (bar * every as f64) < MIN_GAP && every < 1 << 12 {
            every *= 2;
        }
        Density::Bars { every }
    }
}

/// The tick at which the bar containing `at` begins.
///
/// Derived from the map's own bar counting rather than from division, so it
/// stays right across a meter change.
pub fn bar_start(tempo: &TempoMap, at: MusicalTime) -> MusicalTime {
    tempo.start_of_bar(tempo.bar_beat_at(at).bar)
}

/// Every grid line in `vis`, in order, at the density the zoom of `view` earns:
/// where the timeline is even in seconds, each bar by how wide it is.
/// One bounded `Vec` per frame, shared by the ruler and the canvas.
pub fn lines(tempo: &TempoMap, vis: &Ticks, view: &View) -> Vec<Line> {
    let mut out = Vec::new();
    if vis.end.0 <= vis.start.0 || view.px_per_beat <= 0.0 {
        return out;
    }
    let pick = |at| Density::pick(tempo, vis.start, view.px_per_tick_at(at));
    let mut density = pick(vis.start);

    let mut cur = bar_start(tempo, vis.start);
    while cur.0 < vis.end.0 && out.len() < MAX_LINES {
        let next = tempo.next_bar(cur);
        let bar = tempo.bar_beat_at(cur).bar;
        if view.clock.is_some() {
            density = pick(cur);
        }

        let show_bar = match density {
            Density::Bars { every } => bar.saturating_sub(1).is_multiple_of(every),
            Density::Beats => true,
        };
        if show_bar && cur.0 >= vis.start.0 {
            out.push(Line {
                at: cur,
                bar: Some(bar),
            });
        }

        if density == Density::Beats {
            let beat_len = MusicalTime::note(tempo.time_sig_at_tick(cur).1 as u32)
                .0
                .max(1);
            let mut b = cur.0 + beat_len;
            while b < next.0 && out.len() < MAX_LINES {
                if b >= vis.start.0 && b < vis.end.0 {
                    out.push(Line {
                        at: MusicalTime(b),
                        bar: None,
                    });
                }
                b += beat_len;
            }
        }

        // Never stall, whatever the map says: a bar is at least a tick.
        cur = MusicalTime(next.0.max(cur.0 + 1));
    }
    out
}

/// Where the **snap grid** falls inside `vis` — the soft preview of what a
/// drag will land on.
///
/// Separate from [`lines`]: those come from the tempo map and are the
/// timeline's structure, the same for everyone; these come from this client's
/// grid setting and change the moment `g` is pressed.
///
/// Returns nothing when the grid is no finer than the beat lines already
/// drawn, when snapping is off, or when the lines would be closer together
/// than `SUB_MIN_GAP`.
pub fn subdivisions(tempo: &TempoMap, vis: &Ticks, view: &View, snap: Snap) -> Subdivisions {
    let none = Subdivisions {
        lines: Vec::new(),
        fade: 0.0,
    };
    let grid = snap.grid.0;
    let px_per_tick = view.least_px_per_tick(vis);
    if !snap.active() || grid <= 0 || vis.end.0 <= vis.start.0 || px_per_tick <= 0.0 {
        return none;
    }
    let fade = fade_at(grid as f64 * px_per_tick);
    if fade <= 0.0 {
        return none;
    }
    let beat = MusicalTime::note(tempo.time_sig_at_tick(vis.start).1 as u32)
        .0
        .max(1);
    if grid >= beat {
        return none; // the beat lines are already at least this fine
    }

    let mut lines = Vec::new();
    let mut at = vis.start.0.div_euclid(grid) * grid;
    while at < vis.end.0 && lines.len() < SUB_MAX_LINES {
        // Skip the ones a beat line is already drawn on, or the beat lines
        // gain a second, dimmer line half a pixel away and look doubled.
        if at >= vis.start.0 && at % beat != 0 {
            lines.push(MusicalTime(at));
        }
        at += grid;
    }
    Subdivisions { lines, fade }
}

/// How strongly to draw a subdivision grid whose lines are `gap` points apart:
/// full strength down to [`SUB_FULL_GAP`], then linearly to nothing at
/// [`SUB_MIN_GAP`]. The fade says the lines are getting too close to aim at.
fn fade_at(gap: f64) -> f32 {
    if gap >= SUB_FULL_GAP {
        return 1.0;
    }
    if gap <= SUB_MIN_GAP {
        return 0.0;
    }
    ((gap - SUB_MIN_GAP) / (SUB_FULL_GAP - SUB_MIN_GAP)) as f32
}

/// Where the snap grid falls, and how strongly to draw it.
pub struct Subdivisions {
    pub lines: Vec<MusicalTime>,
    /// `1.0` at a comfortable spacing, falling to `0.0` as the lines close up.
    /// Apply with `Color32::gamma_multiply` — toward *transparent* rather than
    /// toward a named background, because one line crosses several of them.
    pub fade: f32,
}

/// The bars to draw a little lighter than those beside them: every other one of
/// those that have a line, by their numbers, so that they stay the same ones as
/// the view scrolls.
pub fn alternate(
    tempo: &TempoMap,
    lines: &[Line],
    vis: &Ticks,
) -> Vec<(MusicalTime, MusicalTime)> {
    let bars: Vec<(u32, MusicalTime)> = lines.iter().filter_map(|l| Some((l.bar?, l.at))).collect();
    let step = bars.windows(2).map(|w| w[1].0.saturating_sub(w[0].0)).min().unwrap_or(1).max(1);
    let Some((first, _)) = bars.first() else {
        // Inside one bar, which has no line in sight.
        return Vec::new();
    };
    let last = bars[bars.len() - 1].0;
    // From the one before those in sight, which reaches into it.
    let from = first.saturating_sub(step).max(1);
    (from..=last)
        .step_by(step as usize)
        .filter(|n| (n - 1) / step % 2 == 1)
        .map(|n| (tempo.start_of_bar(n), tempo.start_of_bar(n + step)))
        .filter(|(a, b)| *a < vis.end && *b > vis.start)
        .collect()
}

/// Paint the snap grid and then the bar and beat lines, full height across
/// `canvas` — the same picture on every canvas that has a grid.
///
/// The snap grid goes underneath: it is a hint about where a drag will land,
/// not part of the timeline's structure.
pub fn paint(p: &Painter, canvas: Rect, view: &View, lines: &[Line], subs: &Subdivisions) {
    let line = |at: MusicalTime| {
        let x = (canvas.min.x + view.x_of(at)).round();
        (x, canvas.min.y, canvas.max.y)
    };
    let sub = theme::grid_sub().gamma_multiply(subs.fade);
    upright::lines(p, subs.lines.iter().map(|at| line(*at)), sub);
    for (bars, colour) in [(false, theme::grid()), (true, theme::grid_bar())] {
        let some = lines.iter().filter(|l| l.is_bar() == bars);
        upright::lines(p, some.map(|l| line(l.at)), colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use applause_time::PPQN;

    fn beat(n: i64) -> MusicalTime {
        MusicalTime(n * PPQN)
    }

    /// The zoom at which one beat is comfortably wide.
    const ZOOMED_IN: f64 = 32.0;

    fn zoom(px_per_beat: f64) -> View {
        View {
            px_per_beat: px_per_beat as f32,
            ..View::default()
        }
    }

    #[test]
    fn a_bar_line_lands_on_every_bar() {
        let t = TempoMap::constant(120.0);
        let ls = lines(&t, &(MusicalTime::ZERO..beat(16)), &zoom(ZOOMED_IN));
        let bars: Vec<_> = ls.iter().filter(|l| l.is_bar()).collect();
        assert_eq!(bars.len(), 4, "four bars of 4/4 in sixteen beats");
        for (i, l) in bars.iter().enumerate() {
            assert_eq!(l.at, beat(i as i64 * 4));
            assert_eq!(
                l.bar,
                Some(i as u32 + 1),
                "bars are 1-based, as the clock reads"
            );
        }
        assert_eq!(ls.len(), 16, "and a line on every beat between them");
    }

    #[test]
    fn every_other_bar_is_lighter_and_stays_so_as_it_scrolls() {
        let t = TempoMap::constant(120.0);
        let of = |vis: std::ops::Range<MusicalTime>, px: f64| {
            let ls = lines(&t, &vis, &zoom(px));
            alternate(&t, &ls, &vis)
        };
        let bar = |n: i64| beat((n - 1) * 4);
        assert_eq!(of(bar(1)..bar(6), ZOOMED_IN), [(bar(2), bar(3)), (bar(4), bar(5))]);
        assert_eq!(of(bar(2) + beat(1)..bar(6), ZOOMED_IN), [(bar(2), bar(3)), (bar(4), bar(5))]);
        assert_eq!(of(bar(3) - beat(1)..bar(5), ZOOMED_IN)[0], (bar(2), bar(3)));
    }

    #[test]
    fn nothing_is_emitted_outside_the_window() {
        let t = TempoMap::constant(120.0);
        let vis = beat(5)..beat(11);
        for l in lines(&t, &vis, &zoom(ZOOMED_IN)) {
            assert!(
                l.at >= vis.start && l.at < vis.end,
                "{l:?} is outside {vis:?}"
            );
        }
    }

    #[test]
    fn no_two_grid_lines_are_closer_than_the_eye_can_use() {
        // At *every* zoom, from the floor to the ceiling, consecutive lines are
        // at least `MIN_GAP` points apart.
        let t = TempoMap::constant(120.0);
        for px_per_beat in [2.0f64, 3.7, 8.0, 9.0, 16.0, 33.0, 120.0, 1920.0] {
            let ppt = px_per_beat / PPQN as f64;
            let vis = MusicalTime::ZERO..beat(2400);
            let ls = lines(&t, &vis, &zoom(px_per_beat));
            assert!(!ls.is_empty(), "the grid vanished at {px_per_beat} px/beat");
            for w in ls.windows(2) {
                let gap = (w[1].at.0 - w[0].at.0) as f64 * ppt;
                assert!(
                    gap >= MIN_GAP - 1e-9,
                    "{px_per_beat} px/beat: {gap:.2} points between {:?} and {:?}",
                    w[0],
                    w[1]
                );
            }
        }
    }

    #[test]
    fn zooming_out_thins_the_grid_instead_of_greying_it() {
        let t = TempoMap::constant(120.0);
        let floor = 2.0 / PPQN as f64;
        let ls = lines(&t, &(MusicalTime::ZERO..beat(2400)), &zoom(2.0));
        assert!(
            ls.iter().all(|l| l.is_bar()),
            "no beat lines survive this far out"
        );

        // And the thinning is by powers of two, so it halves rather than
        // shimmers between 7 and 8 bars to a line.
        let Density::Bars { every } = Density::pick(&t, MusicalTime::ZERO, floor) else {
            panic!("expected to be drawing bars only at the zoom floor");
        };
        assert!(every.is_power_of_two(), "thinned every {every} bars");
        assert_eq!(
            ls.len(),
            600 / every as usize,
            "and every surviving bar got a line"
        );
    }

    #[test]
    fn the_grid_is_bounded_however_absurd_the_meter() {
        // 128 lines per bar at a zoom that wants all of them: this must still
        // return, and quickly.
        let mut t = TempoMap::constant(120.0);
        t.set_meter_at(MusicalTime::ZERO, 32, 128);
        let ls = lines(
            &t,
            &(MusicalTime::ZERO..beat(4000)),
            &zoom(4.0 * PPQN as f64),
        );
        assert!(ls.len() <= 512, "got {} lines", ls.len());
    }

    #[test]
    fn a_meter_change_re_bars_the_grid_from_where_it_begins() {
        let mut t = TempoMap::constant(120.0);
        t.set_meter_at(beat(8), 3, 4); // bar 3 onward is 3/4
        let ls = lines(&t, &(MusicalTime::ZERO..beat(20)), &zoom(ZOOMED_IN));
        let bars: Vec<MusicalTime> = ls.iter().filter(|l| l.is_bar()).map(|l| l.at).collect();
        assert_eq!(
            bars,
            vec![beat(0), beat(4), beat(8), beat(11), beat(14), beat(17)],
            "two bars of four, then bars of three from the change"
        );
    }

    #[test]
    fn a_meter_change_mid_bar_cuts_that_bar_short_and_a_tempo_change_does_not() {
        let mut t = TempoMap::constant(120.0);
        t.set_tempo_at(beat(2), 90.0);
        t.set_meter_at(beat(5), 3, 4);
        let ls = lines(&t, &(MusicalTime::ZERO..beat(12)), &zoom(ZOOMED_IN));
        let bars: Vec<(MusicalTime, Option<u32>)> = ls
            .iter()
            .filter(|l| l.is_bar())
            .map(|l| (l.at, l.bar))
            .collect();
        assert_eq!(
            bars,
            [
                (beat(0), Some(1)),
                (beat(4), Some(2)),
                (beat(5), Some(3)),
                (beat(8), Some(4)),
                (beat(11), Some(5)),
            ],
            "a one-beat bar 2, and the bars numbered on through both changes"
        );
        assert!(
            !ls.iter().any(|l| l.at > beat(4) && l.at < beat(5)),
            "no beat line of the bar that was cut short spills past the cut"
        );
    }

    #[test]
    fn a_position_knows_which_bar_it_is_in() {
        let t = TempoMap::constant(120.0);
        assert_eq!(bar_start(&t, beat(0)), beat(0));
        assert_eq!(bar_start(&t, MusicalTime(beat(6).0 + 137)), beat(4));
        assert_eq!(
            bar_start(&t, beat(4)),
            beat(4),
            "a bar line is its own bar start"
        );
    }

    #[test]
    fn the_snap_grid_fades_rather_than_vanishing() {
        // Out over the last few points of spacing, rather than blinking off
        // at a threshold.
        let tempo = TempoMap::default();
        let vis = Ticks {
            start: MusicalTime::ZERO,
            end: beat(64),
        };
        let snap = Snap {
            grid: MusicalTime::note(16),
            on: true,
            suspended: false,
        };
        let at = |px_per_beat: f64| subdivisions(&tempo, &vis, &zoom(px_per_beat), snap).fade;

        assert_eq!(at(160.0), 1.0, "comfortably spaced, drawn in full");
        let dim = at(24.0); // a 1/16 grid at 24 px/beat is 6 points apart
        assert!(dim > 0.0 && dim < 1.0, "part way out, got {dim}");
        assert!(at(24.0) > at(16.0), "and further out as it gets tighter");
        assert_eq!(at(10.0), 0.0, "gone by the time they are 2.5 points apart");
    }

    #[test]
    fn a_faded_grid_is_still_a_whole_grid() {
        // At three points a wide canvas wants about 640 lines; stopping at
        // `MAX_LINES` would leave the right third of the window ungridded.
        let tempo = TempoMap::default();
        let vis = Ticks {
            start: MusicalTime::ZERO,
            end: beat(400),
        };
        let snap = Snap {
            grid: MusicalTime::note(16),
            on: true,
            suspended: false,
        };
        let subs = subdivisions(&tempo, &vis, &zoom(16.0), snap);
        assert!(subs.fade > 0.0, "this zoom still draws something");

        // Every line that should be there, is: the last one is within a grid
        // step of the right edge.
        let last = subs.lines.last().copied().expect("lines");
        assert!(
            vis.end.0 - last.0 <= snap.grid.0 * 2,
            "the grid stopped short at {last:?} of {:?}",
            vis.end
        );
    }

    #[test]
    fn a_grid_no_finer_than_the_beat_lines_draws_nothing() {
        // Bars and beats already show it.
        let tempo = TempoMap::default();
        let vis = Ticks {
            start: MusicalTime::ZERO,
            end: beat(16),
        };
        for grid in [MusicalTime::note(4), MusicalTime::note(1)] {
            let snap = Snap {
                grid,
                on: true,
                suspended: false,
            };
            let subs = subdivisions(&tempo, &vis, &zoom(64.0), snap);
            assert!(
                subs.lines.is_empty(),
                "{grid:?} should draw no subdivisions"
            );
        }
    }

    #[test]
    fn snapping_off_means_no_preview() {
        let tempo = TempoMap::default();
        let vis = Ticks {
            start: MusicalTime::ZERO,
            end: beat(16),
        };
        let snap = Snap {
            grid: MusicalTime::note(16),
            on: false,
            suspended: false,
        };
        assert!(subdivisions(&tempo, &vis, &zoom(64.0), snap)
            .lines
            .is_empty());
    }

    #[test]
    fn a_timeline_even_in_seconds_thins_its_lines_where_they_are_close() {
        // 60 bpm and then 240: the bars after beat 16 are a quarter as wide.
        let mut t = TempoMap::constant(60.0);
        t.set_tempo(16.0, 240.0);
        let mut view = zoom(20.0);
        view.even_in_seconds(Some(&t));
        let ls = lines(&t, &(MusicalTime::ZERO..beat(200)), &view);
        assert!(ls.iter().any(|l| !l.is_bar()), "beats where there is room");
        for w in ls.windows(2) {
            let gap = f64::from(view.width(w[0].at, w[1].at));
            assert!(gap >= MIN_GAP - 1e-3, "{gap} between {w:?}");
            let bar = |l: &Line| l.at.0 % beat(4).0 == 0;
            assert!(w[0].at < beat(16) || bar(&w[0]), "a beat drawn as {w:?}");
        }
        let snap = Snap {
            grid: MusicalTime(PPQN / 4),
            ..Snap::default()
        };
        let fade = |vis| subdivisions(&t, &vis, &view, snap).fade;
        assert!(fade(beat(0)..beat(8)) > 0.0);
        assert_eq!(fade(beat(0)..beat(40)), 0.0, "too close to aim at");
    }
}
