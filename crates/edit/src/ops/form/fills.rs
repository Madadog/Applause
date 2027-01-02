//! **Drum fills** for the ends of the parts of a song.
//!
//! The drummer who played the loop plays them: a loop from the library has fills
//! of its own. To drums from anywhere else, those are taken of the loop in the
//! library that is most like them, as loud as they are and on the drums they
//! have.

use std::collections::HashMap;

use applause_model::clip::ClipCommand;
use applause_model::document::{Command, Document};
use applause_model::ids::{IdAlloc, TrackId};
use applause_model::recipe::Made;
use applause_model::track::{Track, TrackKind};
use applause_music::drums::{Family, Piece};
use applause_music::grooves::{self, Groove};
use applause_music::harmony::Backing;
use applause_time::{MusicalTime, PPQN};

use crate::loops::place::{fill, landed};
use crate::loops::recipe::total;
use crate::loops::{Chair, Form, Key, Mode, PartKind, PitchClass, Recipe};

/// The drums that fills are played on, and whose they are.
pub struct Kit {
    pub track: TrackId,
    recipe: Recipe,
    /// How many there are to take turns.
    many: usize,
    meter: (u8, u8),
    /// How loud they are played next to how the library has them.
    gain: f32,
}

/// How often a drum is struck at a place in the bar.
type Beat = HashMap<(Family, i64), f32>;

impl Kit {
    /// The first of these tracks that is a whole kit in notes, over these bars.
    pub fn of(doc: &Document, span: (MusicalTime, MusicalTime), drums: &[TrackId]) -> Option<Kit> {
        drums.iter().find_map(|id| Self::on(doc, doc.track(*id)?, span))
    }

    fn on(doc: &Document, t: &Track, (from, to): (MusicalTime, MusicalTime)) -> Option<Kit> {
        let map = crate::drums::map_of(t).filter(|_| t.kind == TrackKind::Midi)?;
        let map = map.get();
        // A track of one drum has nothing to play a fill on.
        let has = |f| map.lanes.iter().any(|l| l.family() == Some(f));
        if !(has(Family::Kick) && has(Family::Snare)) {
            return None;
        }
        let meter = doc.tempo.time_sig_at_tick(from);
        let fills = |r: &Recipe| {
            let parts = r.parts();
            let of = parts.iter().find(|(k, _)| *k == PartKind::Fill);
            of.map(|(_, names)| names.len()).filter(|_| r.meter() == Some(meter))
        };
        let over = || t.clips.iter().filter(|c| c.start < to && c.start + c.len > from);
        let own = over().find_map(|c| {
            let mut r = c.made.as_ref()?.recipe.clone();
            r.chair = Some(Chair::Drums);
            fills(&r).map(|many| (r, many))
        });
        if let Some((recipe, many)) = own {
            return Some(Kit { track: t.id, recipe, many, meter, gain: 1.0 });
        }

        let bar = doc.tempo.next_bar(from) - from;
        let notes = over().flat_map(|c| {
            let inside = c.notes.iter().filter(|n| n.start >= MusicalTime::ZERO && n.start < c.len);
            inside.map(move |n| (c.start + n.start, n.pitch, n.velocity))
        });
        let played: Vec<(i64, Piece, f32)> = notes
            .filter(|(at, ..)| *at >= from && *at < to)
            .filter_map(|(at, pitch, loud)| Some(((at - from).0, map.piece(pitch)?, loud)))
            .collect();
        let theirs = beat(&played, bar.0);
        let (mut best, mut like) = (None, -1.0);
        for g in grooves::library().iter().filter(|g| g.meter == meter) {
            if g.parts_of(PartKind::Fill).next().is_none() {
                continue;
            }
            let now = alike(&theirs, &beat(&main(g), bar.0));
            if now > like {
                (best, like) = (Some(g), now);
            }
        }
        let g = best?;
        let mean = |all: &[(i64, Piece, f32)]| {
            all.iter().map(|n| n.2).sum::<f32>() / all.len().max(1) as f32
        };
        let gain = match played.is_empty() {
            true => 1.0,
            false => mean(&played) / mean(&main(g)).max(0.1),
        };
        let mut recipe = Recipe::new(&g.id);
        recipe.chair = Some(Chair::Drums);
        let many = g.parts_of(PartKind::Fill).count();
        Some(Kit { track: t.id, recipe, many, meter, gain })
    }

    /// A clip with the `nth` fill in this bar, which has nothing in it.
    pub fn fill(
        &self,
        doc: &Document,
        (from, to): (MusicalTime, MusicalTime),
        nth: usize,
        ids: &mut IdAlloc,
    ) -> Vec<Command> {
        let Some(t) = doc.track(self.track) else {
            return Vec::new();
        };
        let nth = (nth % self.many.max(1)) as u8;
        let mut recipe = self.recipe.clone();
        recipe.form = Form::Only(PartKind::Fill, nth);
        // The last bar of a longer one is where it goes.
        let bars = total(&recipe.lap(None));
        let over = Backing::new(Key::new(PitchClass::new(0), Mode::Major), self.meter, 1);
        let played = recipe.play(&over, i64::from(bars) - 1);
        let Some((_, pattern)) = played.into_iter().find(|(c, _)| *c == Chair::Drums) else {
            return Vec::new();
        };
        let mut notes = pattern.notes;
        for n in &mut notes {
            n.velocity = (n.velocity * self.gain).clamp(0.05, 1.0);
        }
        let notes = landed(&notes, &[], MusicalTime::ZERO, Some(t), ids);
        let (track, clip) = (self.track, ids.clip());
        let name = Some(PartKind::Fill.name().to_string());
        let mut out: Vec<Command> = vec![
            ClipCommand::AddMidi { track, clip, start: from, len: to - from }.into(),
            ClipCommand::SetName { track, clip, name }.into(),
        ];
        out.extend(fill(track, clip, &notes));
        // It can be made another in the loop window, as what it is of can.
        let into = (to - from) * (i64::from(bars) - 1);
        let made = Some(Box::new(Made::new(recipe, into, &notes)));
        out.push(ClipCommand::SetRecipe { track, clip, made }.into());
        out
    }
}

fn main(g: &Groove) -> Vec<(i64, Piece, f32)> {
    let main = g.part(PartKind::Main, 0);
    main.strokes.iter().map(|s| (s.at, s.piece, s.velocity)).collect()
}

/// What is struck where in the bar, as a part of all there is.
fn beat(notes: &[(i64, Piece, f32)], bar: i64) -> Beat {
    // Finer than either a sixteenth or a triplet.
    let step = PPQN / 12;
    let mut out = Beat::new();
    for (at, piece, _) in notes {
        let at = (at + step / 2).rem_euclid(bar.max(1)) / step;
        *out.entry((piece.family(), at)).or_default() += 1.0 / notes.len() as f32;
    }
    out
}

/// How much of two beats is the same: nothing at 0, all of it at 1.
fn alike(a: &Beat, b: &Beat) -> f32 {
    a.iter().map(|(k, n)| b.get(k).copied().unwrap_or(0.0).min(*n)).sum()
}
