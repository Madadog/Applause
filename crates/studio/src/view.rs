//! **The timeline transform** — ticks to pixels, and back, and what is on screen.
//!
//! Every canvas in this frontend (arrangement, ruler, automation lanes, piano
//! roll) shares one [`View`], because they share one horizontal axis: a clip,
//! its automation and the playhead above it must line up to the pixel.
//!
//! # Why this is a struct and not four closures
//!
//! Because zoom is not a scale factor, it is a *fixed point*. "Zoom in" means
//! "keep the tick under the mouse where it is and make everything else move
//! away from it" — an operation on `(origin, scale)` together, which is only
//! correct if one owner has both.
//!
//! # Even in beats, or even in seconds
//!
//! A beat is as wide as any other, and a recording is drawn wider where the
//! tempo is slower; or a second is as wide as any other, a recording is always
//! as wide as it is long, and the bars are what changes. A [`View`] with a
//! [`clock`](View::clock) is of the second kind. Then **a length has no width**:
//! two bars are wide or narrow by where they are. So the only questions there
//! are take positions: [`x_of`](View::x_of) one, [`width`](View::width) from one
//! to another, [`tick_at`](View::tick_at) an x, and [`beat_at`](View::beat_at),
//! the scale at one place, for what needs no more than a guess at it. What lies
//! between a tick and an x is [`place`](View::place) and its inverse, and nobody
//! multiplies ticks by a scale for himself.
//!
//! # Culling
//!
//! [`View::visible`] and [`View::spans`] are what make a 50-track session cost
//! the same as a 4-track one: the painter asks what is on screen and never
//! touches the rest. They are exact, closed-form and allocation-free.

use std::sync::Arc;

use applause_time::{MusicalTime, TempoMap, PPQN};

/// A tick range, half-open. Returned by [`View::visible`].
pub type Ticks = std::ops::Range<MusicalTime>;

/// Where the timeline is looking.
///
/// Horizontal state is a tick origin plus a scale; vertical state is a pixel
/// scroll plus a row height. The asymmetry is deliberate: the horizontal axis
/// is musical time and must stay exact, the vertical one is just pixels.
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    /// The tick at the left edge of the canvas. Never negative.
    pub origin: MusicalTime,
    /// Zoom, as the width of one beat in points. Points, not physical pixels:
    /// egui works in points and the same session looks the same on a HiDPI
    /// screen. Where the timeline is even in seconds, of a beat at [`EVEN`]
    /// bpm, which is half a second.
    pub px_per_beat: f32,
    /// The song's tempo, where the timeline is even in seconds. `None` where it
    /// is even in beats.
    pub clock: Option<Arc<TempoMap>>,
    /// Vertical scroll in points, from the top of the first track.
    pub scroll_y: f32,
    /// Track row height in points, the same for every track.
    pub row_h: f32,
}

/// Keeping the playhead in frame, until somebody looks elsewhere.
///
/// A view scrolled by hand while the song rolls stays where it was put, and is
/// followed again once the playhead is in it, or the song is stopped.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Following {
    /// Where following left the view, so that a view somewhere else was moved
    /// by hand.
    left: Option<MusicalTime>,
    at: MusicalTime,
    held: bool,
}

impl Following {
    /// One frame of it: `on` while the song rolls and is to be followed.
    pub fn step(&mut self, view: &mut View, at: MusicalTime, width: f32, on: bool) {
        if !on {
            *self = Self::default();
            return;
        }
        let (x, margin) = (view.x_of(at), width * 0.1);
        let from = if view.origin == MusicalTime::ZERO { 0.0 } else { margin };
        let inside = (from..=width - margin).contains(&x);
        let by_hand = self.left.is_some_and(|left| left != view.origin);
        // Sent somewhere else in the song, it is shown there.
        let sent = self.left.is_some() && at.0 - self.at.0 > 4 * PPQN;
        self.held = (self.held || by_hand) && !inside && !sent;
        if !self.held {
            view.reveal(at, width);
        }
        (self.left, self.at) = (Some(view.origin), at);
    }
}

/// The tempo at which a timeline even in seconds looks as one even in beats.
const EVEN: f64 = 120.0;

/// Zoom limits, in points per beat.
///
/// The floor is "an hour at any tempo fits in a small window": a concert, a long session at
/// the microphone; the ceiling is "one tick is about a point", past which
/// there is nothing left to see and the numbers start being awkward.
pub const MIN_PX_PER_BEAT: f32 = 0.05;
pub const MAX_PX_PER_BEAT: f32 = PPQN as f32;

/// The row height a new session opens at.
pub const DEFAULT_ROW_H: f32 = 64.0;

/// How far past the last row the arrangement scrolls. See [`View::pan_v`].
pub const TAIL: f32 = 26.0;

impl Default for View {
    fn default() -> Self {
        Self {
            origin: MusicalTime::ZERO,
            px_per_beat: 32.0,
            clock: None,
            scroll_y: 0.0,
            row_h: DEFAULT_ROW_H,
        }
    }
}

impl View {
    /// Even in seconds by `tempo`, or with none even in beats. What is at the
    /// left edge stays there, and as wide as it was.
    pub fn even_in_seconds(&mut self, tempo: Option<&TempoMap>) {
        if self.clock.as_deref() == tempo {
            return;
        }
        let wide = self.beat_at(self.origin);
        let was = self.clock.is_some();
        self.clock = tempo.map(|t| Arc::new(t.clone()));
        if self.clock.is_some() != was {
            let scale = f64::from(self.px_per_beat) * wide / self.beat_at(self.origin);
            self.px_per_beat = (scale as f32).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
        }
    }

    /// Points for each step of a [`place`](Self::place). f64 because at the zoom
    /// floor this is about 1/1000 of a point and an f32 reciprocal would start
    /// losing ticks at the right-hand edge of a long session.
    #[inline]
    pub fn scale(&self) -> f64 {
        self.px_per_beat as f64 / PPQN as f64
    }

    /// How far along the axis a tick is, whatever the zoom: in ticks, or where
    /// it is even in seconds in as many as there would be at [`EVEN`] bpm.
    #[inline]
    pub fn place(&self, at: MusicalTime) -> f64 {
        match &self.clock {
            None => at.0 as f64,
            Some(tempo) => tempo.seconds_at(at) * (EVEN / 60.0 * PPQN as f64),
        }
    }

    /// The tick at a [`place`](Self::place), and what it is past it.
    #[inline]
    pub fn at_place(&self, place: f64) -> f64 {
        match &self.clock {
            None => place,
            Some(tempo) => tempo.beat_at_seconds(place / (EVEN / 60.0 * PPQN as f64)) * PPQN as f64,
        }
    }

    /// The points between two ticks: less than none where the second is before
    /// the first.
    ///
    /// Subtracts *before* converting, so the precision that matters is the
    /// distance (small) rather than the position in the song (large).
    #[inline]
    pub fn width(&self, from: MusicalTime, to: MusicalTime) -> f32 {
        ((self.place(to) - self.place(from)) * self.scale()) as f32
    }

    /// The ticks from `at` to what is `px` points to the right of it.
    #[inline]
    pub fn ticks_over(&self, at: MusicalTime, px: f64) -> f64 {
        let places = px / self.scale();
        match &self.clock {
            None => places,
            Some(_) => self.at_place(self.place(at) + places) - at.0 as f64,
        }
    }

    /// How wide a beat is at `at`, in points.
    pub fn beat_at(&self, at: MusicalTime) -> f64 {
        let beat = f64::from(self.px_per_beat);
        match &self.clock {
            None => beat,
            Some(tempo) => beat * EVEN / tempo.bpm_at_tick(at),
        }
    }

    /// How wide a tick is at `at`, in points.
    pub fn px_per_tick_at(&self, at: MusicalTime) -> f64 {
        self.beat_at(at) / PPQN as f64
    }

    /// How wide a tick is where the ticks on screen are narrowest, for what has
    /// one width everywhere or none.
    pub fn least_px_per_tick(&self, vis: &Ticks) -> f64 {
        let here = self.px_per_tick_at(vis.start);
        let Some(tempo) = &self.clock else {
            return here;
        };
        let beat = f64::from(self.px_per_beat);
        let changes = tempo.changes_in(vis).iter();
        changes.fold(here, |least, s| least.min(beat * EVEN / s.bpm / PPQN as f64))
    }

    /// Whether what goes evenly from one tick to another goes evenly across the
    /// screen as well, and can be drawn as one line.
    pub fn is_even(&self, from: MusicalTime, to: MusicalTime) -> bool {
        let tempo = self.clock.as_ref();
        tempo.is_none_or(|t| t.changes_in(&(from..to)).is_empty())
    }

    /// The x offset, in points from the canvas's left edge, of a tick.
    #[inline]
    pub fn x_of(&self, at: MusicalTime) -> f32 {
        self.width(self.origin, at)
    }

    /// The tick at an x offset in points from the canvas's left edge.
    ///
    /// Clamped at zero: dragging past the start of the session means "bar 1",
    /// not a negative position every downstream `len` would have to defend
    /// against.
    #[inline]
    pub fn tick_at(&self, x: f32) -> MusicalTime {
        let t = self.origin.0 + self.ticks_over(self.origin, x as f64).round() as i64;
        MusicalTime(t.max(0))
    }

    /// The half-open tick range visible in a canvas `width` points wide. A
    /// painter that loops over this instead of over the document costs what is
    /// on screen, not what is in the project.
    #[inline]
    pub fn visible(&self, width: f32) -> Ticks {
        let span = self.ticks_over(self.origin, width as f64).ceil() as i64;
        self.origin..MusicalTime(self.origin.0 + span.max(1))
    }

    /// Whether a clip at `start` for `len` is on screen at all.
    ///
    /// Half-open at the right and *closed at the left*: a zero-length clip
    /// still has an edge worth drawing, and a clip that starts exactly at the
    /// right edge does not.
    #[inline]
    pub fn spans(&self, vis: &Ticks, start: MusicalTime, len: MusicalTime) -> bool {
        start.0 < vis.end.0 && start.0 + len.0.max(0) >= vis.start.0
    }

    /// Zoom by `factor`, keeping whatever tick is under `anchor_x` there, so
    /// the wheel feels like a magnifier rather than a scrollbar.
    pub fn zoom_around(&mut self, anchor_x: f32, factor: f32) {
        let anchor = self.tick_at(anchor_x);
        self.px_per_beat = (self.px_per_beat * factor).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
        // Re-place the origin so `anchor` lands back under `anchor_x`.
        self.origin = anchor;
        self.pan(-anchor_x);
    }

    /// [`zoom_around`](Self::zoom_around) for a pointer over a canvas `width`
    /// points wide — what the wheel and a pinch do.
    ///
    /// With the start of the song on screen and the pointer in the canvas's
    /// left quarter, the zoom is about the left edge instead, so bar 1 stays
    /// glued there: zooming in on the opening otherwise slides it off screen
    /// by however far the pointer was from the edge.
    pub fn zoom_at(&mut self, anchor_x: f32, factor: f32, width: f32) {
        let glued = self.origin == MusicalTime::ZERO && anchor_x < width * 0.25;
        self.zoom_around(if glued { 0.0 } else { anchor_x }, factor);
    }

    /// Scroll horizontally by a pixel delta, clamped at the start of the song.
    pub fn pan(&mut self, dx: f32) {
        self.origin = self.tick_at(dx);
    }

    /// Scroll vertically, clamped so the last row cannot be scrolled past.
    ///
    /// `content` is how tall the arrangement is — [`Rows::content_h`], which
    /// counts the open automation lanes as well as the tracks.
    ///
    /// [`Rows::content_h`]: crate::rows::Rows::content_h
    pub fn pan_v(&mut self, dy: f32, height: f32, content: f32) {
        // `TAIL` past the last row, so the "add a track" button under it can
        // be scrolled to on a session taller than the window.
        let max = (content + TAIL - height).max(0.0);
        self.scroll_y = (self.scroll_y + dy).clamp(0.0, max);
    }

    /// Move the view so `at` is visible, scrolling the least amount that works.
    /// The margin keeps the playhead off the very edge during playback.
    pub fn reveal(&mut self, at: MusicalTime, width: f32) {
        let margin = (width * 0.1) as f64;
        let x = self.x_of(at) as f64;
        let back = match () {
            _ if x < margin => margin,
            _ if x > width as f64 - margin => width as f64 - margin,
            _ => return,
        };
        self.origin = MusicalTime((at.0 + self.ticks_over(at, -back) as i64).max(0));
    }

    /// Fit `end` (the song end, usually) into `width`, with a little air.
    pub fn fit(&mut self, end: MusicalTime, width: f32) {
        self.fit_range(MusicalTime::ZERO, end, width);
    }

    /// Fit an arbitrary span into `width`, with a little air either side — what
    /// opening a clip in the editor does.
    pub fn fit_range(&mut self, from: MusicalTime, to: MusicalTime, width: f32) {
        let span = ((self.place(to) - self.place(from)).round() as i64).max(PPQN);
        let air = span / 20;
        let beats = ((span + 2 * air) as f64 / PPQN as f64).max(0.01);
        self.px_per_beat =
            ((width.max(1.0) as f64 / beats) as f32).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
        let before = self.ticks_over(from, -(air as f64) * self.scale());
        self.origin = MusicalTime((from.0 + before.round() as i64).max(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beat(n: i64) -> MusicalTime {
        MusicalTime(n * PPQN)
    }

    #[test]
    fn a_tick_and_a_pixel_agree_in_both_directions() {
        let v = View::default();
        for b in 0..64 {
            let t = beat(b);
            assert_eq!(
                v.tick_at(v.x_of(t)),
                t,
                "beat {b} did not survive the round trip"
            );
        }
    }

    #[test]
    fn zooming_keeps_the_tick_under_the_pointer() {
        // Off-grid anchors and both directions.
        //
        // The one exception: zooming *out* near the start of the song wants an
        // origin before bar 1, which does not exist. So the anchor holds unless
        // the view has hit the start, and then it can only slide later.
        for anchor_x in [0.0f32, 137.0, 640.0, 1279.0] {
            for factor in [1.25f32, 0.8, 4.0, 0.25] {
                let mut v = View {
                    origin: beat(9),
                    px_per_beat: 37.0,
                    ..View::default()
                };
                let before = v.tick_at(anchor_x);
                v.zoom_around(anchor_x, factor);
                let after = v.tick_at(anchor_x);
                // One tick of slack: the origin is an integer number of ticks,
                // so it can only ever be re-placed to the nearest one.
                let slip = after.0 - before.0;
                let pinned_at_the_start = v.origin == MusicalTime::ZERO && slip > 0;
                assert!(
                    slip.abs() <= 1 || pinned_at_the_start,
                    "anchor {anchor_x} x{factor}: tick moved {slip} (from {before:?} to {after:?})"
                );
            }
        }

        // Far enough into the song that the clamp cannot be what makes it
        // pass, the anchor is exact in every direction.
        for anchor_x in [0.0f32, 137.0, 640.0, 1279.0] {
            for factor in [1.25f32, 0.8, 4.0, 0.25] {
                let mut v = View {
                    origin: beat(4000),
                    px_per_beat: 37.0,
                    ..View::default()
                };
                let before = v.tick_at(anchor_x);
                v.zoom_around(anchor_x, factor);
                assert!(
                    (v.tick_at(anchor_x).0 - before.0).abs() <= 1,
                    "anchor {anchor_x} x{factor} mid-song"
                );
            }
        }
    }

    #[test]
    fn zooming_near_the_start_keeps_bar_one_at_the_edge() {
        // The pointer in the left quarter, the song's start on screen: bar 1
        // stays where it is, in both directions.
        for factor in [1.25f32, 4.0, 0.8] {
            let mut v = View::default();
            v.zoom_at(200.0, factor, 1000.0);
            assert_eq!(v.origin, MusicalTime::ZERO, "x{factor}");
            assert_eq!(v.x_of(MusicalTime::ZERO), 0.0);
        }
        // Past the quarter, the tick under the pointer holds as ever.
        let mut v = View::default();
        let under = v.tick_at(600.0);
        v.zoom_at(600.0, 2.0, 1000.0);
        assert!((v.tick_at(600.0).0 - under.0).abs() <= 1);
        assert!(v.origin > MusicalTime::ZERO);
        // And with the start scrolled away, nothing is glued.
        let mut v = View {
            origin: beat(16),
            ..View::default()
        };
        let under = v.tick_at(100.0);
        v.zoom_at(100.0, 2.0, 1000.0);
        assert!((v.tick_at(100.0).0 - under.0).abs() <= 1);
    }

    #[test]
    fn zoom_stays_between_its_stops() {
        let mut v = View::default();
        for _ in 0..100 {
            v.zoom_around(100.0, 2.0);
        }
        assert_eq!(v.px_per_beat, MAX_PX_PER_BEAT);
        for _ in 0..100 {
            v.zoom_around(100.0, 0.5);
        }
        assert_eq!(v.px_per_beat, MIN_PX_PER_BEAT);
    }

    #[test]
    fn the_song_cannot_be_scrolled_before_it_starts() {
        let mut v = View::default();
        v.pan(-10_000.0);
        assert_eq!(v.origin, MusicalTime::ZERO);
        assert_eq!(v.tick_at(-500.0), MusicalTime::ZERO);
    }

    #[test]
    fn only_what_is_on_screen_is_visible() {
        let v = View {
            origin: beat(8),
            px_per_beat: 32.0,
            ..View::default()
        };
        let vis = v.visible(320.0); // 10 beats across
        assert_eq!(vis.start, beat(8));
        assert_eq!(vis.end, beat(18));

        assert!(v.spans(&vis, beat(10), beat(2)), "a clip inside the window");
        assert!(
            v.spans(&vis, beat(4), beat(8)),
            "a clip crossing the left edge"
        );
        assert!(
            v.spans(&vis, beat(17), beat(40)),
            "a clip crossing the right edge"
        );
        assert!(
            !v.spans(&vis, beat(0), beat(4)),
            "a clip that ends before the window"
        );
        assert!(
            !v.spans(&vis, beat(20), beat(4)),
            "a clip that starts after it"
        );
        assert!(
            v.spans(&vis, beat(12), MusicalTime::ZERO),
            "a zero-length clip still has an edge"
        );
    }

    #[test]
    fn the_last_row_cannot_be_scrolled_past() {
        // Past the last row by exactly `TAIL`, and no further.
        let mut v = View {
            row_h: 64.0,
            ..View::default()
        };
        v.pan_v(10_000.0, 200.0, 50.0 * 64.0);
        assert_eq!(v.scroll_y, 50.0 * 64.0 + TAIL - 200.0);
        v.pan_v(-10_000.0, 200.0, 50.0 * 64.0);
        assert_eq!(v.scroll_y, 0.0);
        // A song shorter than the window does not scroll at all.
        v.pan_v(500.0, 900.0, 300.0);
        assert_eq!(v.scroll_y, 0.0);
    }

    #[test]
    fn the_playhead_is_revealed_from_either_side() {
        let mut v = View {
            origin: beat(100),
            px_per_beat: 32.0,
            ..View::default()
        };
        v.reveal(beat(20), 640.0);
        assert!(v.x_of(beat(20)) >= 0.0 && v.x_of(beat(20)) <= 640.0);

        v.reveal(beat(400), 640.0);
        assert!(v.x_of(beat(400)) >= 0.0 && v.x_of(beat(400)) <= 640.0);

        // Already comfortably on screen: nothing moves, or the view would
        // jitter during playback.
        let before = v.clone();
        let mid = v.tick_at(320.0);
        v.reveal(mid, 640.0);
        assert_eq!(v, before);
    }

    #[test]
    fn fitting_a_song_shows_all_of_it() {
        let mut v = View::default();
        v.fit(beat(600), 1200.0);
        assert_eq!(v.origin, MusicalTime::ZERO);
        assert!(
            v.x_of(beat(600)) <= 1200.0,
            "the end of the song is on screen"
        );
        assert!(
            v.x_of(beat(600)) > 1000.0,
            "and it fills most of the window"
        );
    }

    #[test]
    fn a_view_scrolled_by_hand_is_left_alone_until_the_playhead_is_in_it() {
        let (mut v, mut f) = (View::default(), Following::default());
        let bar = |n: i64| MusicalTime(n * 4 * PPQN);
        let w = 640.0; // twenty beats
        f.step(&mut v, bar(1), w, true);
        f.step(&mut v, bar(6), w, true);
        assert!(v.origin > MusicalTime::ZERO, "it follows");
        // Ahead, to look at what is coming: it is let look.
        v.origin = bar(20);
        f.step(&mut v, bar(7), w, true);
        f.step(&mut v, bar(8), w, true);
        assert_eq!(v.origin, bar(20));
        // The song gets there, and is followed on from there.
        for n in 9..40 {
            f.step(&mut v, bar(n), w, true);
        }
        assert!(v.visible(w).contains(&bar(39)));
        // And a stop forgets that it was elsewhere.
        v.origin = bar(1);
        f.step(&mut v, bar(39), w, false);
        f.step(&mut v, bar(39), w, true);
        assert!(v.visible(w).contains(&bar(39)));
    }

    /// A song that starts at 90, goes at 45 for two bars and then at 180.
    fn uneven() -> TempoMap {
        let mut tempo = TempoMap::constant(90.0);
        tempo.set_tempo(8.0, 45.0);
        tempo.set_tempo(16.0, 180.0);
        tempo
    }

    fn in_seconds(tempo: &TempoMap) -> View {
        let mut v = View::default();
        v.even_in_seconds(Some(tempo));
        v
    }

    #[test]
    fn a_song_of_one_tempo_looks_the_same_whatever_it_is_even_in() {
        for bpm in [120.0, 90.0, 173.3] {
            let tempo = TempoMap::constant(bpm);
            let (beats, seconds) = (View::default(), in_seconds(&tempo));
            for b in 0..600 {
                let (a, b) = (beats.x_of(beat(b)), seconds.x_of(beat(b)));
                assert!((a - b).abs() < 0.01, "{a} and {b} at {bpm}");
            }
            // And back again it is as it was.
            let mut back = seconds.clone();
            back.even_in_seconds(None);
            assert!((back.px_per_beat - beats.px_per_beat).abs() < 1e-4);
        }
    }

    #[test]
    fn a_second_is_as_wide_as_any_other_and_a_beat_is_not() {
        let tempo = uneven();
        let v = in_seconds(&tempo);
        let second = v.width(beat(0), beat(3)) / 2.0;
        assert!((v.beat_at(beat(0)) - 32.0).abs() < 1e-4, "as wide as it was");
        for k in 0..60 {
            let at = MusicalTime(k * 977);
            let x = tempo.seconds_at(at) as f32 * second;
            assert!((v.x_of(at) - x).abs() < 0.02, "{at:?}");
            assert_eq!(v.tick_at(v.x_of(at)), at);
        }
        assert_eq!(v.beat_at(beat(8)), 2.0 * v.beat_at(beat(7)));
        assert_eq!(v.beat_at(beat(16)), v.beat_at(beat(0)) / 2.0);
        let vis = v.visible(2000.0);
        assert_eq!(v.least_px_per_tick(&vis), v.px_per_tick_at(beat(16)));
        assert!(v.is_even(beat(8), beat(16)) && !v.is_even(beat(7), beat(9)));
    }

    #[test]
    fn moving_about_in_seconds_holds_what_it_holds_in_beats() {
        let tempo = uneven();
        let at = |x: f32, v: &View| tempo.seconds_at(v.tick_at(x));
        for from in [0, 7, 12, 40] {
            for x in [0.0f32, 137.0, 640.0, 1279.0] {
                for factor in [1.25f32, 0.8, 4.0, 0.25] {
                    let mut v = in_seconds(&tempo);
                    v.origin = beat(from);
                    let was = at(x, &v);
                    v.zoom_around(x, factor);
                    let slip = at(x, &v) - was;
                    let start = v.origin == MusicalTime::ZERO && slip > 0.0;
                    assert!(slip.abs() < 0.002 || start, "{from} {x} x{factor}: {slip}");
                }
                let mut v = in_seconds(&tempo);
                v.origin = beat(from);
                let was = at(x, &v);
                v.pan(300.0);
                assert!((at(x - 300.0, &v) - was).abs() < 0.002);
            }
            let mut v = in_seconds(&tempo);
            v.reveal(beat(from), 640.0);
            assert!((0.0..=640.0).contains(&v.x_of(beat(from))));
            v.fit_range(beat(from), beat(from + 20), 640.0);
            assert!(v.x_of(beat(from)) >= -0.1);
            let end = v.x_of(beat(from + 20));
            assert!((550.0..=640.0).contains(&end), "{end}");
        }
    }
}
