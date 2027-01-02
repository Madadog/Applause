//! **The pitch transform** — the piano roll's vertical axis, and only that.
//!
//! The sibling of [`View`](crate::view::View), and a *separate* value: the
//! horizontal axis is shared by every surface in the window, but the vertical
//! one is not — the arrangement's is a list of tracks, the roll's is 128
//! semitones.
//!
//! # Pitch grows up, y grows down
//!
//! Every formula here is that sentence. `lo` is the pitch at the **bottom**
//! edge, so scrolling up raises it, and it is `f32` rather than `u8` so a
//! scroll is smooth rather than snapping a semitone at a time — a roll zoomed
//! to 3-point keys would otherwise jump twelve pixels per wheel notch.
//!
//! # Everything takes the canvas height
//!
//! There is no `height` field: a roll on the timeline and a split roll can be on
//! screen together, looking at the same clip at two different sizes, and both
//! use the one value.

use std::ops::RangeInclusive;

use applause_edit::ops::notes;
use applause_model::tuning::{Step, Tuning};

/// The pitches MIDI has. `HIGHEST + 1` semitones in total.
pub const HIGHEST: u8 = 127;

/// Key-height limits, in points. The floor is where a note body is still a
/// visible line; the ceiling is a comfortable one-hand-span keyboard. Zooming
/// out stops sooner than the floor in any pane taller than [`RANGE`] points —
/// see [`min_key_h`].
pub const MIN_KEY_H: f32 = 1.0;
pub const MAX_KEY_H: f32 = 32.0;

/// How far past either end of the keyboard the view may go, in semitones:
/// rows with no key, drawn void, so the highest and lowest notes can be
/// scrolled off the edge of the pane rather than sitting against it.
pub const MARGIN: f32 = 3.0;

/// Everything the view can show, in semitones: the 128 keys and the void
/// either side of them. Zooming out stops when this fills the pane.
pub const RANGE: f32 = HIGHEST as f32 + 1.0 + 2.0 * MARGIN;

/// The smallest a key may be in a canvas `height` points tall: the zoom at
/// which the whole [`RANGE`] fills it, and never below [`MIN_KEY_H`].
#[inline]
pub fn min_key_h(height: f32) -> f32 {
    (height / RANGE).max(MIN_KEY_H)
}

/// The key height a roll opens at: two-and-a-bit octaves in a 300-point pane.
pub const DEFAULT_KEY_H: f32 = 11.0;

/// The pitch a roll opens at the bottom of, when there is nothing to frame —
/// C3, so middle C sits comfortably in view.
pub const DEFAULT_LO: f32 = 48.0;

/// **A fold**: the rows a roll shows when it does not show all 128 — the
/// notes of the key, or only the pitches that have a note on them.
///
/// With one in force, everything [`Pitch`] says is about *rows*: `lo` is the
/// row at the bottom edge, and a pitch is found through the fold on the way
/// in and out. So nothing that draws or presses has to know: a note is at
/// `y_of(its pitch)` either way, and a press lands on `at(y)`, which is always
/// a pitch the fold keeps.
///
/// It is in force for the length of a draw ([`folded`]), on this thread, for
/// the reason [`crate::pane`] gives: every function that turns a pitch into a
/// `y` would otherwise be handed it.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    /// The pitches kept, lowest first. Never empty.
    rows: Vec<u8>,
    /// For each pitch, the row of the nearest kept pitch at or below it (or
    /// the lowest row, under them all).
    row_of: [u8; 128],
    kept: [bool; 128],
}

impl Fold {
    /// A fold keeping `pitches`; `None` if that is none of them, or all.
    pub fn of(pitches: impl IntoIterator<Item = u8>) -> Option<Self> {
        let mut kept = [false; 128];
        for p in pitches {
            kept[usize::from(p.min(HIGHEST))] = true;
        }
        let rows: Vec<u8> = (0..=HIGHEST).filter(|p| kept[usize::from(*p)]).collect();
        if rows.is_empty() || rows.len() == 128 {
            return None;
        }
        let mut row_of = [0u8; 128];
        let mut row = 0u8;
        for p in 0..=HIGHEST {
            if kept[usize::from(p)] && p > rows[0] {
                row += 1;
            }
            row_of[usize::from(p)] = row;
        }
        Some(Self { rows, row_of, kept })
    }

    pub fn rows(&self) -> &[u8] {
        &self.rows
    }
}

thread_local! {
    static FOLD: std::cell::RefCell<Option<std::rc::Rc<Fold>>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` with `fold` in force (or, with `None`, every pitch a row).
pub fn folded<R>(fold: Option<Fold>, f: impl FnOnce() -> R) -> R {
    struct Back(Option<std::rc::Rc<Fold>>);
    impl Drop for Back {
        fn drop(&mut self) {
            FOLD.with(|c| *c.borrow_mut() = self.0.take());
        }
    }
    let _back = Back(FOLD.with(|c| c.replace(fold.map(std::rc::Rc::new))));
    f()
}

/// How many rows there are: 128, or the fold's.
#[inline]
pub fn rows() -> usize {
    FOLD.with(|c| c.borrow().as_ref().map_or(128, |f| f.rows.len()))
}

/// Whether `pitch` has a row of its own.
#[inline]
pub fn shows(pitch: u8) -> bool {
    FOLD.with(|c| (c.borrow().as_ref()).is_none_or(|f| f.kept[usize::from(pitch.min(HIGHEST))]))
}

/// The row a pitch is drawn on.
#[inline]
fn row(pitch: u8) -> f32 {
    FOLD.with(|c| match c.borrow().as_ref() {
        None => f32::from(pitch),
        Some(f) => f32::from(f.row_of[usize::from(pitch.min(HIGHEST))]),
    })
}

/// The pitch of a row; the nearest there is, past either end.
#[inline]
fn pitch_of(row: f32) -> u8 {
    FOLD.with(|c| match c.borrow().as_ref() {
        None => row.clamp(0.0, f32::from(HIGHEST)) as u8,
        Some(f) => f.rows[(row.max(0.0) as usize).min(f.rows.len() - 1)],
    })
}

/// A fractional pitch as a fractional row, and back.
fn row_f(pitch: f32) -> f32 {
    FOLD.with(|c| match c.borrow().as_ref() {
        None => pitch,
        Some(f) => {
            let whole = pitch.floor().clamp(0.0, f32::from(HIGHEST));
            f32::from(f.row_of[whole as usize]) + (pitch - whole)
        }
    })
}

fn pitch_f_of(row: f32) -> f32 {
    FOLD.with(|c| match c.borrow().as_ref() {
        None => row,
        Some(f) => {
            let whole = row.floor().clamp(0.0, (f.rows.len() - 1) as f32);
            f32::from(f.rows[whole as usize]) + (row - whole)
        }
    })
}

/// **A tuning**: what the keys sound in a roll whose song is not in twelve equal
/// steps, in force for the length of a draw as a [`Fold`] is ([`tuned`]). The rows
/// are keys all the same: where something is drawn or pressed between two of them
/// it is as far between what those sound.
struct Tune {
    /// What each key sounds; not a number for one that is mapped to nothing.
    sounds: [f32; 128],
    /// The name of each, where the key's own would mislead.
    names: Option<Vec<String>>,
    /// The keys on which the scale begins again.
    roots: u128,
    /// What sounds on each row, and the same the other way round, from the
    /// lowest pitch up.
    by_row: Vec<f32>,
    by_pitch: Vec<(f32, f32)>,
}

thread_local! {
    static TUNE: std::cell::RefCell<Option<std::rc::Rc<Tune>>> = const { std::cell::RefCell::new(None) };
}

impl Tune {
    fn of(t: &Tuning) -> Self {
        let sounds: [f32; 128] =
            std::array::from_fn(|k| t.pitch(k as u8).map_or(f32::NAN, |p| p as f32));
        let round = (t.scale.len() as i32).max(1);
        let twelve = t.is_twelve();
        let root = |k: u8| match twelve {
            true => k % 12 == 0,
            false => t.degree(k).is_some_and(|d| d.rem_euclid(round) == 0),
        };
        let roots = (0..128u8).filter(|k| root(*k)).fold(0, |all, k| all | 1 << k);
        let names = (!twelve).then(|| (0..128u8).map(|k| step_name(t, k)).collect());
        // The rows there are, and of those that sound nothing what would be
        // between their neighbours.
        let rows: Vec<f32> = (0..rows()).map(|r| sounds[usize::from(pitch_of(r as f32))]).collect();
        let known: Vec<usize> = (0..rows.len()).filter(|r| !rows[*r].is_nan()).collect();
        let by_row = (0..rows.len()).map(|r| {
            let above = known.partition_point(|k| *k < r);
            match (above.checked_sub(1).map(|i| known[i]), known.get(above)) {
                (_, Some(&b)) if b == r => rows[r],
                (Some(a), Some(&b)) => {
                    rows[a] + (rows[b] - rows[a]) * (r - a) as f32 / (b - a) as f32
                }
                (Some(a), None) => rows[a] + (r - a) as f32,
                (None, Some(&b)) => rows[b] - (b - r) as f32,
                (None, None) => r as f32,
            }
        });
        let by_row: Vec<f32> = by_row.collect();
        let mut by_pitch: Vec<(f32, f32)> = known.iter().map(|r| (rows[*r], *r as f32)).collect();
        by_pitch.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            sounds,
            names,
            roots,
            by_row,
            by_pitch,
        }
    }
}

/// What a key is called in a scale that does not have twelve: its step, as a ratio
/// if that is how the scale has it, and where the scale begins the note nearest to
/// it.
fn step_name(t: &Tuning, key: u8) -> String {
    let (Some(degree), Some(pitch)) = (t.degree(key), t.pitch(key)) else {
        return String::new();
    };
    match degree.rem_euclid((t.scale.len() as i32).max(1)) {
        0 => notes::pitch_name(pitch.round().clamp(0.0, 127.0) as u8),
        k => match t.scale.steps.get(k as usize - 1) {
            Some(Step::Ratio(n, d)) if n.max(d) < &1000 => format!("{n}/{d}"),
            _ => k.to_string(),
        },
    }
}

/// Run `f` with the keys sounding as `tuning` has them. Inside [`folded`], whose
/// rows it goes by.
pub fn tuned<R>(tuning: Option<&Tuning>, f: impl FnOnce() -> R) -> R {
    struct Back(Option<std::rc::Rc<Tune>>);
    impl Drop for Back {
        fn drop(&mut self) {
            TUNE.with(|c| *c.borrow_mut() = self.0.take());
        }
    }
    let tune = tuning.map(|t| std::rc::Rc::new(Tune::of(t)));
    let _back = Back(TUNE.with(|c| std::mem::replace(&mut *c.borrow_mut(), tune)));
    f()
}

/// What a key sounds, 69 being 440 Hz. One that is mapped to nothing is where the
/// ordinary keyboard has it.
#[inline]
pub fn sounds(key: u8) -> f32 {
    TUNE.with(|c| match c.borrow().as_ref() {
        None => f32::from(key),
        Some(t) => {
            let at = t.sounds[usize::from(key.min(HIGHEST))];
            if at.is_nan() { f32::from(key) } else { at }
        }
    })
}

/// Whether a key sounds anything at all.
pub fn is_mapped(key: u8) -> bool {
    TUNE.with(|c| (c.borrow().as_ref()).is_none_or(|t| !t.sounds[usize::from(key.min(HIGHEST))].is_nan()))
}

/// The key of the ordinary keyboard a key is nearest to in what it sounds: what
/// chords, keys and the black and white of a keyboard are about.
#[inline]
pub fn ordinary(key: u8) -> u8 {
    TUNE.with(|c| match c.borrow().as_ref() {
        Some(t) if t.names.is_some() => {
            let at = t.sounds[usize::from(key.min(HIGHEST))];
            if at.is_nan() { key } else { at.round().clamp(0.0, 127.0) as u8 }
        }
        _ => key,
    })
}

/// The key whose sound is nearest to a pitch.
pub fn nearest(pitch: f32) -> u8 {
    let tuned = TUNE.with(|c| {
        let tune = c.borrow();
        let all = tune.as_ref()?.sounds.iter().enumerate().filter(|(_, p)| !p.is_nan());
        let near = all.min_by(|a, b| (a.1 - pitch).abs().total_cmp(&(b.1 - pitch).abs()))?;
        Some(near.0 as u8)
    });
    tuned.unwrap_or_else(|| pitch.round().clamp(0.0, f32::from(HIGHEST)) as u8)
}

/// Whether every row is as far from the next in pitch.
pub fn is_even() -> bool {
    rows() == 128 && TUNE.with(|c| c.borrow().is_none())
}

/// What a key is called: C4, or in a scale that has not twelve steps which of them
/// it is.
pub fn name(key: u8) -> String {
    let own = TUNE.with(|c| {
        let tune = c.borrow();
        Some(tune.as_ref()?.names.as_ref()?[usize::from(key.min(HIGHEST))].clone())
    });
    own.unwrap_or_else(|| notes::pitch_name(key))
}

/// Where a pitch sounds, in rows: the middle of a key's own, and between the
/// middles of two neighbours as far as it is between their pitches, which may
/// be more than a semitone apart. Past either end a row is a semitone.
fn sounding_row(pitch: f32) -> f32 {
    if let Some(t) = TUNE.with(|c| c.borrow().clone()) {
        let all = &t.by_pitch;
        let above = all.partition_point(|(p, _)| *p <= pitch);
        let row = match (above.checked_sub(1).map(|i| all[i]), all.get(above)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (pitch - a.0) / (b.0 - a.0),
            (Some(a), None) => a.1 + pitch - a.0,
            (None, Some(b)) => b.1 - (b.0 - pitch),
            (None, None) => pitch,
        };
        return row + 0.5;
    }
    FOLD.with(|c| match c.borrow().as_ref() {
        None => pitch + 0.5,
        Some(f) => {
            let at = |i: usize| f32::from(f.rows[i]);
            let above = f.rows.partition_point(|r| f32::from(*r) <= pitch);
            let row = match above {
                0 => pitch - at(0),
                n if n == f.rows.len() => (n - 1) as f32 + pitch - at(n - 1),
                n => (n - 1) as f32 + (pitch - at(n - 1)) / (at(n) - at(n - 1)),
            };
            row + 0.5
        }
    })
}

/// And back.
fn sounding_pitch(row: f32) -> f32 {
    let between = |row: f32, last: usize, at: &dyn Fn(usize) -> f32| match row {
        r if r < 0.0 => at(0) + r,
        r if r >= last as f32 => at(last) + r - last as f32,
        r => at(r as usize) + r.fract() * (at(r as usize + 1) - at(r as usize)),
    };
    if let Some(t) = TUNE.with(|c| c.borrow().clone()) {
        return between(row - 0.5, t.by_row.len() - 1, &|i| t.by_row[i]);
    }
    FOLD.with(|c| match c.borrow().as_ref() {
        None => row - 0.5,
        Some(f) => between(row - 0.5, f.rows.len() - 1, &|i| f32::from(f.rows[i])),
    })
}

/// How many rows what sounds `pitch` is above the row of `key`.
pub fn off_row(key: u8, pitch: f32) -> f32 {
    sounding_row(pitch) - 0.5 - row(key)
}

/// Everything the view can show, in rows: the keys and the void either side.
#[inline]
pub fn range() -> f32 {
    rows() as f32 + 2.0 * MARGIN
}

/// The highest pitch that has a row.
#[inline]
pub fn top() -> u8 {
    pitch_of(f32::from(HIGHEST))
}

/// Where the piano roll is looking, vertically.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pitch {
    /// The pitch at the bottom edge of the canvas. Fractional, and kept inside
    /// `0..=128` by [`Pitch::clamp`].
    pub lo: f32,
    /// One semitone's height in points.
    pub key_h: f32,
}

impl Default for Pitch {
    fn default() -> Self {
        Self {
            lo: DEFAULT_LO,
            key_h: DEFAULT_KEY_H,
        }
    }
}

impl Pitch {
    /// How many semitones fit in a canvas `height` points tall.
    #[inline]
    pub fn span(&self, height: f32) -> f32 {
        height / self.key_h
    }

    /// The **top** edge of a pitch's row, in points from the canvas top.
    ///
    /// Top rather than bottom because that is what a rectangle wants, and
    /// because "the row of pitch p" is then `[y_of(p), y_of(p) + key_h)`.
    #[inline]
    pub fn y_of(&self, pitch: u8, height: f32) -> f32 {
        height - (row(pitch) - self.lo + 1.0) * self.key_h
    }

    /// Where `y` is in pitch, fractionally and unclamped: row `p` is the
    /// half-open `(p, p + 1]`. What a rubber band is measured in, so it can
    /// stop between two rows.
    #[inline]
    pub fn pitch_f(&self, y: f32, height: f32) -> f32 {
        pitch_f_of(self.lo + (height - y) / self.key_h)
    }

    /// The `y` of a fractional pitch — the inverse of [`Pitch::pitch_f`].
    #[inline]
    pub fn y_of_f(&self, pitch: f32, height: f32) -> f32 {
        height - (row_f(pitch) - self.lo) * self.key_h
    }

    /// The `y` of something sounding at a pitch, which need not be a key's: the
    /// middle of a key's row, and between two rows where it is between keys.
    pub fn y_sounding(&self, pitch: f32, height: f32) -> f32 {
        height - (sounding_row(pitch) - self.lo) * self.key_h
    }

    /// The pitch that sounds at `y` — the inverse of [`Pitch::y_sounding`].
    pub fn sounding_at(&self, y: f32, height: f32) -> f32 {
        sounding_pitch(self.lo + (height - y) / self.key_h)
    }

    /// The pitch whose row contains `y`, or the nearest key when `y` is over
    /// the void past either end — for a drag, which should pin at the end of
    /// the keyboard rather than stop responding.
    #[inline]
    pub fn at_clamped(&self, y: f32, height: f32) -> u8 {
        pitch_of((self.lo + (height - y) / self.key_h).ceil() - 1.0)
    }

    /// The pitch whose row contains `y`, or `None` past either end.
    ///
    /// The row is half-open at the bottom (`[top, bottom)`), which is why this
    /// is `ceil(..) - 1` and not `floor(..)`: at exactly `y_of(p)` the answer
    /// must be `p`, or the top pixel of every note belongs to the note above it.
    #[inline]
    pub fn at(&self, y: f32, height: f32) -> Option<u8> {
        let a = self.lo + (height - y) / self.key_h;
        let p = a.ceil() - 1.0;
        (p >= 0.0 && p < rows() as f32).then(|| pitch_of(p))
    }

    /// The pitches whose rows touch the canvas. The vertical cull — a roll
    /// paints these, never `0..=127`.
    pub fn visible(&self, height: f32) -> RangeInclusive<u8> {
        // A row touches the canvas when `y_of(p) < height` and
        // `y_of(p) + key_h > 0`. Solved for `p`, those are exactly these two —
        // and the `- 1` at the top is not slack, it is the difference between
        // the last row on screen and the first one above it.
        let lo = pitch_of(self.lo.floor());
        let hi = pitch_of((self.lo + self.span(height)).ceil() - 1.0);
        lo..=hi.max(lo)
    }

    /// The pitches with a row that touches the canvas, lowest first: what a
    /// roll paints its rows and its keys from. All of [`visible`](Self::visible)
    /// unless the roll is folded.
    pub fn shown(&self, height: f32) -> impl Iterator<Item = u8> {
        self.visible(height).filter(|p| shows(*p))
    }

    /// Keep the view over the keyboard and its [`MARGIN`]: no scrolling
    /// further past either end, and no zooming out past the whole [`RANGE`].
    pub fn clamp(&mut self, height: f32) {
        let floor = min_key_h(height);
        self.key_h = self.key_h.clamp(floor, MAX_KEY_H.max(floor));
        let top = (rows() as f32 + MARGIN) - self.span(height);
        self.lo = self.lo.clamp(-MARGIN, top.max(-MARGIN));
    }

    /// Scroll by `dy` points, positive being "look higher".
    pub fn scroll(&mut self, dy: f32, height: f32) {
        self.lo += dy / self.key_h;
        self.clamp(height);
    }

    /// Zoom about a point, keeping the pitch under `anchor_y` where it is, as
    /// [`View::zoom_around`] does for time.
    ///
    /// [`View::zoom_around`]: crate::view::View::zoom_around
    pub fn zoom(&mut self, anchor_y: f32, height: f32, factor: f32) {
        let under = self.lo + (height - anchor_y) / self.key_h;
        let floor = min_key_h(height);
        self.key_h = (self.key_h * factor).clamp(floor, MAX_KEY_H.max(floor));
        self.lo = under - (height - anchor_y) / self.key_h;
        self.clamp(height);
    }

    /// The canvas went from `from` to `to` points tall: keep the same pitches
    /// in view, centred where they were, by changing the key height.
    pub fn resize(&mut self, from: f32, to: f32) {
        let span = self.span(from);
        let centre = self.lo + span * 0.5;
        let floor = min_key_h(to);
        self.key_h = (to / span).clamp(floor, MAX_KEY_H.max(floor));
        self.lo = centre - self.span(to) * 0.5;
        self.clamp(to);
    }

    /// Scroll the least amount that brings a pitch into view, with a
    /// semitone of margin so a revealed note is not flush against the edge.
    pub fn reveal(&mut self, pitch: u8, height: f32) {
        let p = row(pitch);
        let top = self.lo + self.span(height);
        if p < self.lo + 1.0 {
            self.lo = p - 1.0;
        } else if p > top - 2.0 {
            self.lo = p + 2.0 - self.span(height);
        }
        self.clamp(height);
    }

    /// Frame a pitch range — what opening a clip in the roll does, so the
    /// notes are on screen without anyone scrolling to find them.
    ///
    /// `margin` semitones of room above the highest note and below the
    /// lowest, and at least `min_span` semitones in all, so a one-note clip
    /// does not open at the zoom ceiling with a single enormous key.
    pub fn fit(&mut self, lo: u8, hi: u8, height: f32, min_span: u32, margin: u32) {
        let (lo, hi) = (row(lo.min(hi)), row(hi.max(lo)));
        // The middle of the rows `lo..=hi`, which run from `lo` to `hi + 1`.
        let centre = (lo + hi + 1.0) * 0.5;
        // No more than there is: a folded roll of a dozen rows is framed
        // as a dozen rows, not as two octaves of which most are void.
        let want = (hi - lo + 1.0 + 2.0 * margin as f32)
            .max(min_span as f32)
            .min(range())
            .max(1.0);
        let floor = min_key_h(height);
        self.key_h = (height / want).clamp(floor, MAX_KEY_H.max(floor));
        self.lo = centre - self.span(height) * 0.5;
        self.clamp(height);
    }
}

/// Whether a pitch is one of the five black keys of its octave — the roll's
/// row shading, which makes a pitch readable without counting from a label. In a
/// scale without twelve, one that is nearest to one of those.
#[inline]
pub fn is_black(pitch: u8) -> bool {
    matches!(ordinary(pitch) % 12, 1 | 3 | 6 | 8 | 10)
}

/// Whether a pitch is a C — the row the roll draws a heavier line under, and
/// the only pitch it has room to name at small key heights. In a scale without
/// twelve steps, where that begins.
#[inline]
pub fn is_c(pitch: u8) -> bool {
    TUNE.with(|c| match c.borrow().as_ref() {
        None => pitch.is_multiple_of(12),
        Some(t) => t.roots & 1 << pitch.min(HIGHEST) != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A roll pane, in points.
    const H: f32 = 300.0;

    #[test]
    fn what_sounds_between_two_rows_is_between_their_pitches() {
        let p = Pitch {
            lo: 0.0,
            key_h: 10.0,
        };
        let h = 100.0;
        // Every pitch a row: the middle of each, and half a semitone half a row.
        assert_eq!(p.y_sounding(3.0, h), p.y_of(3, h) + 5.0);
        assert_eq!(p.y_sounding(3.5, h), p.y_of(3, h));
        let fold = Fold::of([60, 62, 67]).unwrap();
        folded(Some(fold), || {
            for key in [60, 62, 67] {
                assert_eq!(p.y_sounding(f32::from(key), h), p.y_of(key, h) + 5.0);
            }
            // C sharp is half way between the rows of C and D, and a semitone
            // past the last of them is a row.
            assert_eq!(p.y_sounding(61.0, h), p.y_of(62, h) + 10.0);
            assert_eq!(p.y_sounding(68.0, h), p.y_of(67, h) - 5.0);
            for tenth in 580..700 {
                let pitch = tenth as f32 / 10.0;
                let back = p.sounding_at(p.y_sounding(pitch, h), h);
                assert!((back - pitch).abs() < 1e-3, "{pitch} came back {back}");
            }
        });
    }

    #[test]
    fn a_folded_roll_has_a_row_for_each_pitch_kept_and_no_other() {
        let p = Pitch { lo: 0.0, key_h: 10.0 };
        // C major's notes in one octave, and one a long way up.
        let fold = Fold::of([60, 62, 64, 65, 67, 69, 71, 96]).unwrap();
        folded(Some(fold), || {
            assert_eq!(rows(), 8);
            assert!(shows(64) && !shows(63));
            // A row each, one above the other, whatever the gaps between them.
            for (i, pitch) in [60u8, 62, 64, 65, 67, 69, 71, 96].into_iter().enumerate() {
                let top = p.y_of(pitch, H);
                assert_eq!(top, H - (i as f32 + 1.0) * 10.0);
                assert_eq!(p.at(top + 5.0, H), Some(pitch));
                assert_eq!(p.at_clamped(top + 5.0, H), pitch);
            }
            // Past either end there is no row, and a drag stops at the last.
            assert_eq!(p.at(H - 85.0, H), None);
            assert_eq!(p.at_clamped(-500.0, H), 96);
            assert_eq!(p.at_clamped(H + 500.0, H), 60);
            assert_eq!(p.shown(H).collect::<Vec<_>>(), [60, 62, 64, 65, 67, 69, 71, 96]);
            // A band from the middle of one row to the middle of another
            // comes back as the pitches between.
            let (a, b) = (p.pitch_f(H - 15.0, H), p.pitch_f(H - 45.0, H));
            assert!((62.0..63.0).contains(&a) && (67.0..68.0).contains(&b), "{a} {b}");
            assert!((p.y_of_f(a, H) - (H - 15.0)).abs() < 1e-3);
            // The view cannot be scrolled far past the rows there are.
            let mut q = Pitch { lo: 100.0, key_h: 10.0 };
            q.clamp(50.0);
            assert_eq!(q.lo, 8.0 + MARGIN - 5.0);
            assert_eq!(top(), 96);
        });
        // And out of it, every pitch is a row again.
        assert_eq!(rows(), 128);
        assert_eq!(p.at(p.y_of(63, H) + 5.0, H), Some(63));
        assert_eq!(Fold::of(0..=127), None);
        assert_eq!(Fold::of([]), None);
    }

    #[test]
    fn a_taller_canvas_shows_the_same_pitches_bigger() {
        let mut p = Pitch {
            lo: 48.0,
            key_h: 5.0,
        };
        let before = (p.lo, p.lo + p.span(200.0));
        p.resize(200.0, 400.0);
        assert_eq!(p.key_h, 10.0);
        let after = (p.lo, p.lo + p.span(400.0));
        assert!((before.0 - after.0).abs() < 1e-3 && (before.1 - after.1).abs() < 1e-3);
    }

    #[test]
    fn a_pitch_row_contains_every_point_of_itself_and_nothing_else() {
        let p = Pitch {
            lo: 48.0,
            key_h: 10.0,
        };
        for pitch in 48..=(48 + (H / 10.0) as u8 - 1) {
            let top = p.y_of(pitch, H);
            // The top pixel is this row's; the bottom edge belongs to the next
            // one down.
            assert_eq!(p.at(top, H), Some(pitch), "top of {pitch}");
            assert_eq!(p.at(top + 5.0, H), Some(pitch), "middle of {pitch}");
            assert_eq!(
                p.at(top + 10.0, H),
                Some(pitch - 1),
                "the bottom edge of {pitch} is the top of the row below"
            );
        }
    }

    #[test]
    fn the_bottom_of_the_canvas_is_the_bottom_pitch() {
        let p = Pitch {
            lo: 36.0,
            key_h: 12.0,
        };
        assert_eq!(p.at(H - 1.0, H), Some(36));
        assert_eq!(p.y_of(36, H), H - 12.0);
        // And off either end is nothing rather than a clamped guess: a drag
        // that runs off the top must not silently pile notes onto pitch 127.
        let high = Pitch {
            lo: 120.0,
            key_h: 12.0,
        };
        assert_eq!(high.at(0.0, H), None, "above the keyboard");
        let low = Pitch {
            lo: 0.0,
            key_h: 12.0,
        };
        assert_eq!(low.at(H + 1.0, H), None, "below it");
    }

    #[test]
    fn zooming_keeps_the_pitch_under_the_pointer() {
        for anchor in [0.0, 40.0, 150.0, 299.0] {
            for factor in [0.5, 0.8, 1.25, 2.0] {
                let mut p = Pitch {
                    lo: 40.0,
                    key_h: 10.0,
                };
                let before = p.lo + (H - anchor) / p.key_h;
                p.zoom(anchor, H, factor);
                let after = p.lo + (H - anchor) / p.key_h;
                // Exact unless the clamp legitimately pulled the view back over
                // the end of the keyboard, which is the same concession
                // `View::zoom_around` makes at bar 1.
                let pinned =
                    p.lo == -MARGIN || p.lo + p.span(H) >= HIGHEST as f32 + 1.0 + MARGIN - 0.001;
                assert!(
                    (before - after).abs() < 0.001 || pinned,
                    "anchor {anchor} factor {factor}: {before} -> {after}"
                );
            }
        }
    }

    #[test]
    fn the_view_goes_no_further_than_the_margin_past_the_keyboard() {
        let mut p = Pitch::default();
        p.scroll(10_000.0, H);
        assert!(
            (p.lo + p.span(H) - (HIGHEST as f32 + 1.0 + MARGIN)).abs() < 0.001,
            "the top of the view is {} semitones past the top key: {p:?}",
            p.lo + p.span(H) - (HIGHEST as f32 + 1.0)
        );
        p.scroll(-10_000.0, H);
        assert_eq!(p.lo, -MARGIN, "scrolled past the bottom margin");
        // The void has no pitch: nothing can be drawn into it.
        assert_eq!(p.at(H - 1.0, H), None);
        assert_eq!(p.at_clamped(H - 1.0, H), 0, "a drag there pins at the end");
    }

    #[test]
    fn zooming_out_stops_when_the_whole_range_fills_the_pane() {
        let mut p = Pitch::default();
        p.zoom(H * 0.5, H, 0.0001);
        assert!(
            (p.span(H) - RANGE).abs() < 0.001,
            "zoomed out to {} semitones",
            p.span(H)
        );
        assert_eq!(p.lo, -MARGIN, "and it shows all of it");
        // A short pane cannot get its keys below a visible line, so it stops
        // before the whole range instead.
        let mut short = Pitch::default();
        short.zoom(20.0, 60.0, 0.0001);
        assert_eq!(short.key_h, MIN_KEY_H);
    }

    #[test]
    fn fitting_a_clip_puts_its_notes_on_screen_with_room_around_them() {
        let mut p = Pitch::default();
        p.fit(40, 90, H, 48, 7);
        let vis = p.visible(H);
        assert!(
            vis.contains(&33) && vis.contains(&97),
            "a fit of 40..=90 with 7 either side shows {vis:?}"
        );
        assert!(
            (p.span(H) - (51.0 + 14.0)).abs() < 0.001,
            "and no more: {}",
            p.span(H)
        );

        // A single note opens at the minimum span, centred on it, rather than
        // one key filling the pane.
        let mut one = Pitch::default();
        one.fit(64, 64, H, 48, 7);
        assert!((one.span(H) - 48.0).abs() < 0.001, "{}", one.span(H));
        let middle = one.lo + one.span(H) * 0.5;
        assert!((middle - 64.5).abs() < 0.001, "centred on {middle}");
    }

    #[test]
    fn revealing_scrolls_the_least_it_can() {
        let mut p = Pitch {
            lo: 48.0,
            key_h: 10.0,
        };
        let before = p;
        p.reveal(60, H);
        assert_eq!(p, before, "a pitch already in view moves nothing");

        p.reveal(20, H);
        assert!(p.visible(H).contains(&20), "{p:?}");
        p.reveal(100, H);
        assert!(p.visible(H).contains(&100), "{p:?}");
    }

    #[test]
    fn the_visible_range_is_what_is_actually_drawn() {
        let p = Pitch {
            lo: 48.3,
            key_h: 10.0,
        };
        let vis = p.visible(H);
        // Everything in the range has a row touching the canvas...
        for pitch in vis.clone() {
            let top = p.y_of(pitch, H);
            assert!(
                top < H && top + p.key_h > 0.0,
                "{pitch} is in the range but off screen"
            );
        }
        // ...and the rows either side of it do not.
        let below = *vis.start() as i32 - 1;
        if below >= 0 {
            assert!(
                p.y_of(below as u8, H) >= H,
                "the row below the range is on screen"
            );
        }
        assert!(
            p.y_of(vis.end() + 1, H) + p.key_h <= 0.0,
            "the row above it is on screen"
        );
    }

    #[test]
    fn the_black_keys_are_the_black_keys() {
        // C major has none of them; the pattern repeats every octave.
        let white: Vec<u8> = (60..72).filter(|p| !is_black(*p)).collect();
        assert_eq!(white, [60, 62, 64, 65, 67, 69, 71]);
        for c in [0, 12, 24, 60, 120] {
            assert!(is_c(c) && !is_black(c));
        }
        assert!(!is_c(61));
    }
}
