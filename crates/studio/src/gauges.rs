//! **How loud each open plugin is**: a meter for what goes into it and one for
//! what comes out, for the window it has.
//!
//! The engine meters tracks, not plugins, so these are worked out here from
//! what the window's two points sound like ([`crate::ears`]), with the engine's
//! own arithmetic ([`Gauge`]) and the mixer's ballistics: the same signal reads
//! the same in both places.
//!
//! Only for windows that are open. One that closes takes its meters with it,
//! and one that nobody can hear because there are too many of them says so and
//! does not read as silent.

use std::collections::BTreeMap;

use applause_model::document::Document;
use applause_model::ids::ProcessorId;
use applause_session::{Block, Gauge, Point};

use crate::ears::{sides, Ears};
use crate::meter::Ballistics;

/// After this long with nothing arriving there is nothing to hear: the device
/// was closed, and the average would stand where it was.
const GONE: f64 = 0.3;

/// The sides of one processor: one for an instrument, two for an effect, what
/// goes in first.
#[derive(Default)]
struct Sides {
    points: Vec<Point>,
    gauges: [Gauge; 2],
    shown: [Ballistics; 2],
    deaf: bool,
}

/// The meters of every open window. View state: filled in once a frame by
/// [`App::listen`](crate::App).
#[derive(Default)]
pub struct Gauges {
    open: BTreeMap<ProcessorId, Sides>,
    last: Option<f64>,
    /// When something last arrived.
    heard: f64,
}

impl Gauges {
    /// These are the windows there are. Asks `ears` for what they show.
    pub fn keep(
        &mut self,
        doc: &Document,
        open: impl IntoIterator<Item = ProcessorId>,
        mut want: impl FnMut(ProcessorId, &[Point]),
    ) {
        let mut was = std::mem::take(&mut self.open);
        for processor in open {
            let mut one = was.remove(&processor).unwrap_or_default();
            one.points = sides(doc, processor);
            want(processor, &one.points);
            self.open.insert(processor, one);
        }
    }

    /// Take in one block, at `rate` samples a second.
    pub fn hear(&mut self, block: &Block<'_>, rate: f32, now: f64) {
        self.heard = now;
        block.each(|signal| {
            for one in self.open.values_mut() {
                let side = one.points.iter().position(|p| *p == signal.point);
                if let Some(side) = side {
                    one.gauges[side].hear(&signal, rate);
                }
            }
        });
    }

    /// Let the needles move to where they are by `now`.
    pub fn update(&mut self, ears: &Ears, now: f64) {
        let dt = (self.last).map_or(0.0, |last| (now - last).clamp(0.0, 0.25) as f32);
        self.last = Some(now);
        let gone = now - self.heard > GONE;
        for one in self.open.values_mut() {
            one.deaf = one.points.iter().any(|p| ears.deaf(*p));
            for (gauge, shown) in one.gauges.iter_mut().zip(&mut one.shown) {
                if gone || one.deaf {
                    *gauge = Gauge::default();
                }
                shown.take(&gauge.read(), false, now, dt);
            }
        }
    }

    /// The meters of `processor`, what goes in first: one for an instrument,
    /// two for an effect, none for a window that is not open.
    pub fn of(&self, processor: ProcessorId) -> &[Ballistics] {
        (self.open.get(&processor)).map_or(&[], |one| &one.shown[..one.points.len().min(2)])
    }

    /// Whether there was no room to listen to it. To be drawn as that.
    pub fn deaf(&self, processor: ProcessorId) -> bool {
        self.open.get(&processor).is_some_and(|one| one.deaf)
    }

    /// Put its maximum back, and its clip light out.
    pub fn reset(&mut self, processor: ProcessorId) {
        if let Some(one) = self.open.get_mut(&processor) {
            one.shown.iter_mut().for_each(Ballistics::reset);
        }
    }

    /// Whether any is still on the move.
    pub fn moving(&self) -> bool {
        (self.open.values()).any(|one| one.shown.iter().any(Ballistics::moving))
    }

    /// The same of one.
    pub fn moves(&self, processor: ProcessorId) -> bool {
        let one = self.open.get(&processor);
        one.is_some_and(|one| one.shown.iter().any(Ballistics::moving))
    }

    /// Show these, for a picture of a window.
    pub fn set(&mut self, processor: ProcessorId, shown: [Ballistics; 2]) {
        if let Some(one) = self.open.get_mut(&processor) {
            one.shown = shown;
        }
    }
}
