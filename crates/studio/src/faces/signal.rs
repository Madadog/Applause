//! **The sound a face is about**, and what the processor says it is doing to
//! it, kept for as long as it is drawn.
//!
//! Two sources. [`Heard`] is the audio at a few points of the mix, for every
//! open face together, on one time axis so that both sides of a processor line
//! up whatever its latency. [`Told`] is one processor's own numbers
//! ([`applause_session::Watch`]): how far it has turned the sound down, where
//! its echoes are.

use std::sync::Arc;

use applause_model::document::Document;
use applause_model::ids::ProcessorId;
use applause_session::{Block, Point, Watch};

use crate::visualiser::analyst::{Analyst, Want};
use crate::visualiser::trail::{Trail, Trails};

/// What the points every open face looks at have carried lately.
#[derive(Default)]
pub struct Heard {
    trails: Trails,
}

impl Heard {
    pub(super) fn keep(&mut self, points: &[Point], rate: f32) {
        self.trails.keep_short(points, rate);
    }

    pub(super) fn take(&mut self, block: &Block<'_>) {
        self.trails.take(block);
    }

    pub(super) fn moving(&self) -> bool {
        self.trails.moving()
    }

    pub fn trails(&self) -> &Trails {
        &self.trails
    }

    /// Samples a second, before anything has been heard too.
    pub fn rate(&self) -> f32 {
        match self.trails.rate() > 0.0 {
            true => self.trails.rate(),
            false => 48_000.0,
        }
    }

    pub fn get(&self, p: Point) -> Option<&Trail> {
        self.trails.get(p)
    }
}

/// How many readings are kept: what the longest history drawn has in it.
const KEPT: usize = 1600;

/// What a processor has said about itself lately, oldest first.
#[derive(Default)]
pub struct Told {
    watch: Option<Arc<Watch>>,
    seen: u64,
    width: usize,
    rows: Vec<f32>,
    /// How many readings there have been since one said anything new.
    same: usize,
}

impl Told {
    /// Take in everything said since the last time, or stop.
    pub(super) fn follow(&mut self, watch: Option<&Arc<Watch>>) {
        let Some(watch) = watch else {
            self.watch = None;
            return;
        };
        // Another instance is another story: a new sample rate, a project
        // opened in this one's place.
        if !self.watch.as_ref().is_some_and(|w| Arc::ptr_eq(w, watch)) {
            *self = Self {
                watch: Some(Arc::clone(watch)),
                seen: watch.written(),
                width: watch.width(),
                ..Self::default()
            };
            return;
        }
        let (rows, width, same) = (&mut self.rows, self.width, &mut self.same);
        watch.read(&mut self.seen, |r| {
            let last = rows.len().saturating_sub(width);
            let new = rows.len() < width
                || rows[last..]
                    .iter()
                    .zip(r)
                    .any(|(a, b)| (a - b).abs() > 1e-3 * (1.0 + a.abs()));
            *same = if new { 0 } else { *same + 1 };
            rows.extend_from_slice(r);
        });
        // Let go of the oldest half at a time, not a reading at a time.
        if self.rows.len() > 2 * KEPT * width {
            self.rows.drain(..self.rows.len() - KEPT * width);
        }
    }

    pub(super) fn moving(&self, settles: usize) -> bool {
        self.watch.is_some() && !self.rows.is_empty() && self.same < settles
    }

    /// How many readings there have been altogether.
    pub fn counted(&self) -> u64 {
        self.seen
    }

    /// The last thing it said.
    pub fn last(&self) -> Option<&[f32]> {
        self.back(1).next()
    }

    /// The last `n` readings there are, oldest first.
    pub fn back(&self, n: usize) -> impl ExactSizeIterator<Item = &[f32]> {
        let width = self.width.max(1);
        let from = self.rows.len().saturating_sub(n * width);
        self.rows[from..].chunks_exact(width)
    }

    /// Put readings in as if they had been said, for a picture of a moment.
    pub fn pretend(&mut self, width: usize, rows: Vec<f32>) {
        self.width = width;
        self.seen = (rows.len() / width.max(1)) as u64;
        self.rows = rows;
    }
}

/// What one face is listening to.
pub struct Live {
    /// What goes into the processor, unless it makes the sound, and what comes
    /// out.
    pub before: Option<Point>,
    pub after: Option<Point>,
    /// Everything it hears: those two, and what it asked for besides.
    pub(super) points: Vec<Point>,
    /// Points it wants beyond its own two sides. Said every frame, like the
    /// rest: it is emptied before the face is drawn.
    pub extra: Vec<Point>,
    pub told: Told,
    /// What to ask the processor for while this is drawn — see
    /// [`Watch::ask`](applause_session::Watch).
    pub ask: u32,
    /// How many readings with nothing new in them before the picture is at
    /// rest: as many as it shows.
    pub settles: usize,
    analyst: Option<Analyst>,
    /// The widget that Delete means something to, while it has the keyboard,
    /// and whether it was pressed.
    pub keyboard: Option<egui::Id>,
    pub(super) delete: bool,
    wanted: bool,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            before: None,
            after: None,
            points: Vec::new(),
            extra: Vec::new(),
            told: Told::default(),
            ask: 0,
            settles: 16,
            analyst: None,
            keyboard: None,
            delete: false,
            wanted: false,
        }
    }
}

impl Live {
    pub(super) fn wanted(&self) -> bool {
        self.wanted
    }

    /// The face is about to be drawn: it wants its own two sides, and whatever
    /// else it says.
    pub(super) fn drawn(&mut self, doc: &Document, processor: ProcessorId) {
        self.wanted = true;
        let sides = crate::ears::sides(doc, processor);
        (self.before, self.after) = match sides[..] {
            [before, after] => (Some(before), Some(after)),
            [after] => (None, Some(after)),
            _ => (None, None),
        };
        self.points = sides;
    }

    /// Whether Delete was pressed on the picture since it was last drawn.
    pub fn deleted(&mut self) -> bool {
        std::mem::take(&mut self.delete)
    }

    /// Read the spectra of `points` as they are now, each an average over
    /// `tau` seconds.
    pub fn spectra(&mut self, heard: &Heard, points: &[Point], tau: f32) {
        let want = Want { spectra: true, tau };
        self.analyst
            .get_or_insert_default()
            .look(heard.trails(), points, points.len(), want);
    }

    /// The averaged spectrum at `p`, and its peaks, as power in each of
    /// [`COLUMNS`](crate::visualiser::analyst::COLUMNS) columns.
    pub fn spectrum(&self, p: Point) -> Option<(&[f32], &[f32])> {
        let reading = self.analyst.as_ref()?.get(p)?;
        let (mean, peak) = (reading.spectrum.mean(), reading.spectrum.peak());
        (!mean.is_empty()).then_some((mean, peak))
    }
}
