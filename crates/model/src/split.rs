//! **Effects inside a split**: which effects work on which part of the sound.
//!
//! A split ([`PluginRef::parts`]) takes the sound apart, by frequency or into
//! middle and sides, and every part of it has a chain of its own. A strip's
//! effects are one list all the same. What makes some of them a part's chain is
//! that they say so: [`PluginInstance::within`] names the split and the part.
//! Nothing says it twice, so a picture of the strip as boxes and wires is read
//! off the list and is not another thing to keep.
//!
//! So everything that goes over a strip's effects, or names one by its place in
//! the list, is as it was. The list is kept in the order it is drawn in
//! ([`Track::tidy_fx`]): a split, then the effects of its first part, then those
//! of its second, and then whatever comes after the split. An effect in a part
//! may be a split itself.

use std::collections::HashMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::ids::ProcessorId;
use crate::plugin::{PluginInstance, PluginRef};
use crate::track::Track;

/// A part of a split, for an effect to be in.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub struct Within {
    pub split: ProcessorId,
    /// Which part, from 0: the lowest band, or the middle.
    pub part: u8,
}

/// Whether an effect that is `plugin` can be in a part of a split at all. One
/// for notes has nothing to do with the sound, so it has no part of it.
pub fn fits_a_part(plugin: &PluginRef) -> bool {
    !plugin.shapes_notes()
}

impl Track {
    /// Where the effect at `at` and everything inside it are in the list.
    pub fn whole_of(&self, at: usize) -> Range<usize> {
        let Some(first) = self.fx.get(at) else {
            return at..at;
        };
        let mut inside = vec![first.id];
        let mut end = at + 1;
        while let Some(p) = self.fx.get(end) {
            if !p.within.is_some_and(|w| inside.contains(&w.split)) {
                break;
            }
            inside.push(p.id);
            end += 1;
        }
        at..end
    }

    /// The places in the list of the effects right in `within`, in order: those
    /// of a part, or, for `None`, those of the strip itself.
    pub fn row_of(&self, within: Option<Within>) -> impl Iterator<Item = usize> + '_ {
        let there = self.fx.iter().enumerate();
        there.filter(move |(_, p)| p.within == within).map(|(i, _)| i)
    }

    /// How many splits the effect at `at` is inside of.
    pub fn depth_of(&self, at: usize) -> usize {
        let up = |p: &PluginInstance| {
            let split = p.within?.split;
            self.fx.iter().find(|q| q.id == split)
        };
        let first = self.fx.get(at);
        let all = std::iter::successors(first, |p| up(p)).take(self.fx.len());
        all.count().saturating_sub(1)
    }

    /// How late the sound comes out of the chain, where `latency` says how late
    /// each plugin makes it. The parts of a split wait for the latest of them.
    pub fn lateness(&self, latency: impl Fn(&PluginInstance) -> u64) -> u64 {
        let head = self.instrument.iter().filter(|p| !p.bypass).map(&latency).sum::<u64>();
        head + self.row_lateness(None, &latency)
    }

    fn row_lateness(
        &self,
        within: Option<Within>,
        latency: &impl Fn(&PluginInstance) -> u64,
    ) -> u64 {
        let on = self.row_of(within).map(|i| &self.fx[i]).filter(|p| !p.bypass);
        on.map(|p| {
            let split = p.id;
            let parts = (0..p.plugin.parts() as u8)
                .map(|part| self.row_lateness(Some(Within { split, part }), latency));
            latency(p) + parts.max().unwrap_or(0)
        })
        .sum()
    }

    /// Put the effects in the order they are kept in, whatever was done to them.
    /// One that says it is in something that is not there, or that it is inside
    /// itself, is on the strip.
    pub(crate) fn tidy_fx(&mut self) {
        if self.fx.iter().all(|p| p.within.is_none()) {
            return;
        }
        let parts: HashMap<ProcessorId, usize> =
            self.fx.iter().map(|p| (p.id, p.plugin.parts())).collect();
        for p in &mut self.fx {
            let there = |w: &Within| parts.get(&w.split).is_some_and(|n| usize::from(w.part) < *n);
            p.within = p.within.filter(|w| there(w) && fits_a_part(&p.plugin));
        }
        let up: HashMap<ProcessorId, Option<Within>> =
            self.fx.iter().map(|p| (p.id, p.within)).collect();
        for p in &mut self.fx {
            // Going round without coming by itself, it is one of them that
            // hang on a ring and not one of the ring.
            let mut above = std::iter::successors(p.within, |w| up[&w.split]).take(up.len());
            if above.any(|w| w.split == p.id) {
                p.within = None;
            }
        }
        let mut order = Vec::with_capacity(self.fx.len());
        self.lay_fx(None, &mut order);
        if order.windows(2).all(|w| w[0] < w[1]) {
            return;
        }
        let mut from: Vec<Option<PluginInstance>> = self.fx.drain(..).map(Some).collect();
        self.fx.extend(order.into_iter().filter_map(|i| from[i].take()));
    }

    fn lay_fx(&self, within: Option<Within>, order: &mut Vec<usize>) {
        for i in self.row_of(within) {
            order.push(i);
            let split = self.fx[i].id;
            for part in 0..self.fx[i].plugin.parts() as u8 {
                self.lay_fx(Some(Within { split, part }), order);
            }
        }
    }

    /// Lift the effect at `from`, with everything inside it, and put it in
    /// `within` with `to` of those there before it, itself not counted. Where it
    /// is then, or `None` if it can't go there or is there already.
    pub(crate) fn place_fx(
        &mut self,
        from: usize,
        within: Option<Within>,
        to: usize,
    ) -> Option<usize> {
        let id = self.fx.get(from)?.id;
        if self.cannot_place(from, within).is_some() {
            return None;
        }
        let before: Vec<ProcessorId> = self.fx.iter().map(|p| p.id).collect();
        let was = self.fx[from].within;
        let row: Vec<ProcessorId> =
            self.row_of(within).map(|i| self.fx[i].id).filter(|p| *p != id).collect();
        let mut p = self.fx.remove(from);
        p.within = within;
        let at = match row.get(to) {
            Some(next) => self.fx.iter().position(|p| p.id == *next)?,
            None => self.fx.len(),
        };
        self.fx.insert(at, p);
        self.tidy_fx();
        let same = before.iter().eq(self.fx.iter().map(|p| &p.id));
        if was == within && same {
            return None;
        }
        self.fx.iter().position(|p| p.id == id)
    }

    /// Why the effect at `from` can't go in `within`, if it can't.
    pub(crate) fn cannot_place(&self, from: usize, within: Option<Within>) -> Option<String> {
        let p = self.fx.get(from)?;
        let w = within?;
        let inside = self.whole_of(from);
        match self.fx.iter().position(|q| q.id == w.split) {
            None => Some("that split is not on this track".into()),
            Some(at) if inside.contains(&at) => Some("a split cannot go inside itself".into()),
            Some(at) if usize::from(w.part) >= self.fx[at].plugin.parts() => {
                Some(format!("{} has no part {}", self.fx[at].plugin.called(), w.part + 1))
            }
            Some(_) if !fits_a_part(&p.plugin) => {
                Some("an effect for notes works before the sound is made, not on a part of it".into())
            }
            Some(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::diff;
    use crate::document::{Document, Event};
    use crate::ids::TrackId;
    use crate::plugin::{BuiltinId, PluginCommand, PluginSlot, ShaperId};
    use crate::track::{TrackCommand, TrackKind};

    const T: TrackId = TrackId(1);

    fn within(split: u64, part: u8) -> Option<Within> {
        Some(Within { split: ProcessorId(split), part })
    }

    fn insert(d: &mut Document, id: u64, plugin: BuiltinId) {
        let slot = PluginSlot::Fx(d.track(T).unwrap().fx.len());
        let plugin = PluginRef::Builtin(plugin);
        d.apply(PluginCommand::Insert { track: T, slot, id: ProcessorId(id), plugin });
    }

    fn at(d: &Document, id: u64) -> usize {
        d.track(T).unwrap().fx.iter().position(|p| p.id.0 == id).unwrap()
    }

    fn place(d: &mut Document, id: u64, within: Option<Within>, to: usize) -> Vec<Event> {
        let from = at(d, id);
        d.apply(PluginCommand::PlaceFx { track: T, from, within, to })
    }

    fn order(d: &Document) -> Vec<(u64, Option<(u64, u8)>)> {
        let all = d.track(T).unwrap().fx.iter();
        all.map(|p| (p.id.0, p.within.map(|w| (w.split.0, w.part)))).collect()
    }

    /// 1 split [ low: 2, 3 | high: 4 split [ mid: 5 ] ], 6
    fn nested() -> Document {
        let mut d = Document::default();
        d.apply(TrackCommand::Add { id: T, kind: TrackKind::Audio, name: "a".into() });
        use BuiltinId::{Compressor, Delay, Gain, Reverb, Split};
        for (id, plugin) in [(1, Split), (6, Gain), (4, Split), (3, Delay), (2, Compressor), (5, Reverb)]
        {
            insert(&mut d, id, plugin);
        }
        place(&mut d, 4, within(1, 1), 0);
        place(&mut d, 3, within(1, 0), 9);
        place(&mut d, 2, within(1, 0), 0);
        place(&mut d, 5, within(4, 0), 0);
        d
    }

    const NESTED: [(u64, Option<(u64, u8)>); 6] = [
        (1, None),
        (2, Some((1, 0))),
        (3, Some((1, 0))),
        (4, Some((1, 1))),
        (5, Some((4, 0))),
        (6, None),
    ];

    #[test]
    fn the_list_is_in_the_order_it_is_drawn_in() {
        let d = nested();
        assert_eq!(order(&d), NESTED);
        let t = d.track(T).unwrap();
        assert_eq!((t.whole_of(0), t.whole_of(1), t.whole_of(3)), (0..5, 1..2, 3..5));
        assert_eq!((0..6).map(|i| t.depth_of(i)).collect::<Vec<_>>(), [0, 1, 1, 1, 2, 0]);
        assert_eq!(t.row_of(within(1, 0)).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(t.row_of(None).collect::<Vec<_>>(), [0, 5]);
    }

    #[test]
    fn a_split_goes_with_what_is_in_it() {
        let mut d = nested();
        // Past the last, and back before it, by the verb that knows of no parts.
        d.apply(PluginCommand::MoveFx { track: T, from: 0, to: 5 });
        assert_eq!(order(&d).iter().map(|p| p.0).collect::<Vec<_>>(), [6, 1, 2, 3, 4, 5]);
        d.apply(PluginCommand::MoveFx { track: T, from: 1, to: 0 });
        assert_eq!(order(&d), NESTED);
        // One that is taken away takes them along, lanes and all.
        d.apply(PluginCommand::Remove { track: T, slot: PluginSlot::Fx(0) });
        assert_eq!(order(&d), [(6, None)]);
    }

    #[test]
    fn where_it_cannot_go_is_refused_and_where_it_is_already_is_nothing() {
        let mut d = nested();
        for (id, to) in [(1, within(4, 0)), (1, within(1, 0)), (6, within(6, 0)), (6, within(1, 9)), (6, within(77, 0))]
        {
            let events = place(&mut d, id, to, 0);
            assert!(events.iter().all(Event::is_rejection) && !events.is_empty(), "{id} in {to:?}");
        }
        insert(&mut d, 7, BuiltinId::Shaper(ShaperId::Chord));
        assert!(place(&mut d, 7, within(1, 0), 0).iter().any(Event::is_rejection));
        assert!(place(&mut d, 3, within(1, 0), 1).is_empty());
        assert!(place(&mut d, 1, None, 0).is_empty());
    }

    #[test]
    fn putting_one_before_another_puts_it_in_the_same_part() {
        let mut d = nested();
        d.apply(PluginCommand::MoveFx { track: T, from: 5, to: 2 });
        assert_eq!(order(&d)[2], (6, Some((1, 0))));
        d.apply(PluginCommand::Insert {
            track: T,
            slot: PluginSlot::Fx(1),
            id: ProcessorId(9),
            plugin: PluginRef::Builtin(BuiltinId::Eq),
        });
        assert_eq!(order(&d)[1], (9, Some((1, 0))));
    }

    #[test]
    fn the_events_say_all_of_it_and_so_does_the_file() {
        let bare = {
            let mut d = Document::default();
            d.apply(TrackCommand::Add { id: T, kind: TrackKind::Audio, name: "a".into() });
            d
        };
        let there = nested();
        for (from, to) in [(&bare, &there), (&there, &bare)] {
            let mut d = from.clone();
            diff(from, to).iter().for_each(|e| d.fold(e));
            assert_eq!(&d, to);
        }
        // Nothing moved in the list, only into a part of what is before it.
        let mut one = bare.clone();
        insert(&mut one, 1, BuiltinId::Split);
        insert(&mut one, 2, BuiltinId::Gain);
        let mut two = one.clone();
        let events = place(&mut two, 2, within(1, 3), 0);
        let mut folded = one.clone();
        events.iter().for_each(|e| folded.fold(e));
        assert_eq!(folded, two);
        diff(&two, &one).iter().for_each(|e| folded.fold(e));
        assert_eq!(folded, one);

        let (back, _) = crate::file::read_json(&crate::file::to_json(&there)).unwrap();
        assert_eq!(back, there);
        assert!(!crate::file::to_json(&one).contains("within"), "said only where it is so");
    }

    #[test]
    fn a_file_that_makes_no_sense_opens_with_its_effects_on_the_strip() {
        let mut d = nested();
        let t = d.track_mut(T).unwrap();
        t.fx[0].within = within(5, 0); // not a split
        t.fx[1].within = within(99, 0); // nobody
        t.fx[3].within = within(4, 0); // itself
        t.fx.reverse();
        let (back, _) = crate::file::read_json(&crate::file::to_json(&d)).unwrap();
        let mut ids: Vec<u64> = order(&back).iter().map(|p| p.0).collect();
        ids.sort_unstable();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6]);
        let up: HashMap<u64, _> = order(&back).into_iter().collect();
        assert_eq!((up[&1], up[&2], up[&4]), (None, None, None));
        assert_eq!((up[&3], up[&5]), (Some((1, 0)), Some((4, 0))));
    }

    #[test]
    fn copies_are_in_the_copy_of_the_split() {
        let d = nested();
        let mut ids = crate::ids::IdAlloc::new();
        ids.observe(&d);
        let copy = d.track(T).unwrap().beside("b".into(), &mut ids);
        let was = d.track(T).unwrap();
        for (a, b) in was.fx.iter().zip(&copy.fx) {
            assert_ne!(a.id, b.id);
            let up = |t: &Track, w: Option<Within>| w.map(|w| t.fx.iter().position(|p| p.id == w.split));
            assert_eq!(up(was, a.within), up(&copy, b.within));
            assert!(b.within.is_none_or(|w| up(&copy, Some(w)).flatten().is_some()));
        }
    }

    #[test]
    fn the_parts_wait_for_the_latest() {
        let mut d = nested();
        let late = |d: &Document| d.track(T).unwrap().lateness(|p| 10u64.pow(p.id.0 as u32 - 1));
        // 1 and 6, and the later of 2 with 3 and 4 with 5.
        assert_eq!(late(&d), 100_001 + 11_000);
        d.apply(PluginCommand::SetBypass { track: T, slot: PluginSlot::Fx(3), bypass: true });
        assert_eq!(late(&d), 100_001 + 110);
        d.apply(PluginCommand::SetBypass { track: T, slot: PluginSlot::Fx(0), bypass: true });
        assert_eq!(late(&d), 100_000);
    }
}
