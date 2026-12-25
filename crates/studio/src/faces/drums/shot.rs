//! **One hit of the drum that is being worked on**, as a picture needs it: made
//! again whenever a knob that changes it has moved, a little in each frame, so
//! that the window never waits for it.

use applause_session::drums::glimpse::Glimpse;
use applause_session::drums::param::{self as p, of};
use applause_session::drums::Slot;
use applause_session::spectrum::{Analyser, Scale};

use super::Desk;
use crate::visualiser::analyst::{COLUMNS, HIGHEST, LOWEST};

const RATE: f32 = 48_000.0;
/// The longest that is looked at, in seconds: a cymbal has said what it is.
const LONGEST: f32 = 4.0;
/// How much of it is made in a frame, in samples: a few tenths of a
/// millisecond's work.
const AT_ONCE: usize = 8_192;
/// The window its colours are read through.
const WINDOW: usize = 4_096;
/// Heights kept for the picture of its wave.
const HEIGHTS: usize = 512;
/// Where a tail is too quiet to be worth the room, under the peak.
const GONE: f32 = 0.006;

/// A hit, as heights and as colours.
pub struct Hit {
    /// How long the stretch is that the heights are of, in seconds.
    pub seconds: f32,
    /// How far from the middle it goes, the loudest being one.
    pub heights: Vec<f32>,
    /// Its power in each of [`COLUMNS`] columns, over its first third of a
    /// second.
    pub power: Vec<f32>,
}

#[derive(Default)]
pub struct Shot {
    slot: Option<Slot>,
    /// The knobs it was made with, or is being.
    asked: Vec<(u32, f32)>,
    making: Option<Glimpse>,
    reader: Option<(Analyser, Scale)>,
    hit: Option<Hit>,
}

impl Shot {
    pub fn hit(&self) -> Option<&Hit> {
        self.hit.as_ref()
    }

    /// See that the hit is that of `slot` as it is set, or will be. Whether
    /// there is more to do.
    pub fn follow(&mut self, desk: &Desk<'_, '_>, slot: Slot) -> bool {
        let master = [p::KIT, p::TUNE, p::DECAY, p::DRIVE];
        let own = (0..p::KNOBS).filter(|k| !matches!(*k, p::LEVEL | p::PAN));
        let ids = master.into_iter().chain(own.map(|k| of(slot, k)));
        let rest = &desk.instance.params;
        // Only what was moved: where everything else is the machine knows.
        let want: Vec<(u32, f32)> = ids
            .filter_map(|id| rest.iter().find(|(i, _)| *i == id))
            .map(|(id, v)| (*id, *v as f32))
            .collect();
        if self.slot != Some(slot) {
            *self = Self {
                slot: Some(slot),
                reader: self.reader.take(),
                ..Self::default()
            };
            self.start(slot, want.clone());
        }
        if let Some(making) = &mut self.making {
            if making.go_on(AT_ONCE) {
                self.hit = Some(read(making.heard(), &mut self.reader));
                self.making = None;
            }
        }
        // One that was begun is seen through, or a knob being turned would
        // never have a picture.
        if self.making.is_none() && self.asked != want {
            self.start(slot, want);
        }
        self.making.is_some()
    }

    fn start(&mut self, slot: Slot, want: Vec<(u32, f32)>) {
        self.making = Some(Glimpse::new(&want, slot, RATE, LONGEST));
        self.asked = want;
    }
}

fn read(x: &[f32], reader: &mut Option<(Analyser, Scale)>) -> Hit {
    let most = x.iter().fold(1e-6f32, |m, x| m.max(x.abs()));
    let loud = x.iter().rposition(|x| x.abs() > GONE * most);
    let len = (loud.unwrap_or(0) as f32 * 1.08).max(0.03 * RATE) as usize;
    let each = len as f32 / HEIGHTS as f32;
    let heights = (0..HEIGHTS).map(|k| {
        let from = (k as f32 * each) as usize;
        let to = ((k + 1) as f32 * each) as usize;
        let some = x.get(from..to.min(x.len())).unwrap_or(&[]);
        some.iter().fold(0.0f32, |m, x| m.max(x.abs())) / most
    });

    let (analyser, scale) = reader.get_or_insert_with(|| {
        let scale = Scale::new(COLUMNS, LOWEST, HIGHEST, WINDOW, RATE);
        (Analyser::new(WINDOW), scale)
    });
    let mut sum = vec![0.0f32; WINDOW / 2 + 1];
    for k in 1..=8 {
        let until = (k * WINDOW / 2).min(x.len());
        let from = (k * WINDOW / 2).saturating_sub(WINDOW).min(until);
        let power = analyser.power(&x[from..until], &x[from..until]);
        sum.iter_mut().zip(power).for_each(|(s, p)| *s += p);
    }
    let mut power = Vec::with_capacity(COLUMNS);
    scale.fold(&sum, &mut power);
    Hit {
        seconds: len as f32 / RATE,
        heights: heights.collect(),
        power,
    }
}
