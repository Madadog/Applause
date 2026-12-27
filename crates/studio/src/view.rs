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
//! # Culling
//!
//! [`View::visible`] and [`View::spans`] are what make a 50-track session cost
//! the same as a 4-track one: the painter asks what is on screen and never
//! touches the rest. They are exact, closed-form and allocation-free.

use applause_time::{MusicalTime, PPQN};

/// A tick range, half-open. Returned by [`View::visible`].
pub type Ticks = std::ops::Range<MusicalTime>;

/// Where the timeline is looking.
///
/// Horizontal state is a tick origin plus a scale; vertical state is a pixel
/// scroll plus a row height. The asymmetry is deliberate: the horizontal axis
/// is musical time and must stay exact, the vertical one is just pixels.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    /// The tick at the left edge of the canvas. Never negative.
    pub origin: MusicalTime,
    /// Zoom, as the width of one beat in points. Points, not physical pixels:
    /// egui works in points and the same session looks the same on a HiDPI
    /// screen.
    pub px_per_beat: f32,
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

/// Zoom limits, in points per beat.
///
/// The floor is "a five-minute song fits in a laptop window" (600 beats across
/// ~1200 points); the ceiling is "one tick is about a point", past which
/// there is nothing left to see and the numbers start being awkward.
pub const MIN_PX_PER_BEAT: f32 = 2.0;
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
            scroll_y: 0.0,
            row_h: DEFAULT_ROW_H,
        }
    }
}

impl View {
    /// Points per tick. The scale everything else is derived from; f64 because
    /// at the zoom floor this is about 1/1000 of a point and an f32 reciprocal
    /// would start losing ticks at the right-hand edge of a long session.
    #[inline]
    pub fn px_per_tick(&self) -> f64 {
        self.px_per_beat as f64 / PPQN as f64
    }

    /// The x offset, in points from the canvas's left edge, of a tick.
    ///
    /// Subtracts in ticks *before* converting, so the precision that matters is
    /// the distance from the left edge (small) rather than the position in the
    /// song (large).
    #[inline]
    pub fn x_of(&self, at: MusicalTime) -> f32 {
        ((at.0 - self.origin.0) as f64 * self.px_per_tick()) as f32
    }

    /// The tick at an x offset in points from the canvas's left edge.
    ///
    /// Clamped at zero: dragging past the start of the session means "bar 1",
    /// not a negative position every downstream `len` would have to defend
    /// against.
    #[inline]
    pub fn tick_at(&self, x: f32) -> MusicalTime {
        let t = self.origin.0 + (x as f64 / self.px_per_tick()).round() as i64;
        MusicalTime(t.max(0))
    }

    /// A tick *delta* for a pixel delta — for drags, where the offset from the
    /// canvas edge is irrelevant and only the movement counts.
    #[inline]
    pub fn ticks_per_px(&self, dx: f32) -> MusicalTime {
        MusicalTime((dx as f64 / self.px_per_tick()).round() as i64)
    }

    /// The half-open tick range visible in a canvas `width` points wide. A
    /// painter that loops over this instead of over the document costs what is
    /// on screen, not what is in the project.
    #[inline]
    pub fn visible(&self, width: f32) -> Ticks {
        let span = (width as f64 / self.px_per_tick()).ceil() as i64;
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
        let back = (anchor_x as f64 / self.px_per_tick()).round() as i64;
        self.origin = MusicalTime((anchor.0 - back).max(0));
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
        let d = (dx as f64 / self.px_per_tick()).round() as i64;
        self.origin = MusicalTime((self.origin.0 + d).max(0));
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
        if x < margin {
            self.origin = MusicalTime((at.0 - (margin / self.px_per_tick()) as i64).max(0));
        } else if x > width as f64 - margin {
            let span = ((width as f64 - margin) / self.px_per_tick()) as i64;
            self.origin = MusicalTime((at.0 - span).max(0));
        }
    }

    /// Fit `end` (the song end, usually) into `width`, with a little air.
    pub fn fit(&mut self, end: MusicalTime, width: f32) {
        self.fit_range(MusicalTime::ZERO, end, width);
    }

    /// Fit an arbitrary span into `width`, with a little air either side — what
    /// opening a clip in the editor does.
    pub fn fit_range(&mut self, from: MusicalTime, to: MusicalTime, width: f32) {
        let span = (to.0 - from.0).max(PPQN);
        let air = span / 20;
        let beats = ((span + 2 * air) as f64 / PPQN as f64).max(0.01);
        self.px_per_beat =
            ((width.max(1.0) as f64 / beats) as f32).clamp(MIN_PX_PER_BEAT, MAX_PX_PER_BEAT);
        self.origin = MusicalTime((from.0 - air).max(0));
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
        let before = v;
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
}
