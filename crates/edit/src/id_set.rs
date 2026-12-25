//! An ordered set of ids: what "selected" is made of.
//!
//! Two things are wanted from a selection container and no single standard one
//! gives both:
//!
//! * **Recency order.** The last thing you touched is the *lead* — the track an
//!   inspector shows, the clip a paste anchors on. A `BTreeSet` sorts by id,
//!   which is the order things were *created*, and that is never what a user
//!   means by "the selected track".
//! * **Cheap membership.** A frontend asks "is this selected?" once per visible
//!   item per frame; on a 500-clip arrangement at 60 fps a linear scan of a
//!   large selection is 30 000 scans a second for something that should be a
//!   lookup.
//!
//! So [`IdSet`] keeps both: a `Vec` for order and a `BTreeSet` for the
//! question. They are maintained together and [`IdSet::check`] asserts they
//! agree — the failure mode of two containers is that they quietly stop
//! agreeing, which is exactly the shape of bug this crate exists to delete.

use std::collections::BTreeSet;

/// A set of ids that remembers the order they were selected in.
///
/// Insertion moves an id already present to the end: the invariant is "the
/// thing you just touched is the lead", not "the thing you touched first".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdSet<T: Copy + Ord> {
    order: Vec<T>,
    member: BTreeSet<T>,
}

/// Hand-written because `#[derive(Default)]` would demand `T: Default`, and an
/// id has no meaningful default — `TrackId(0)` is the one number the allocator
/// never mints precisely so it can mean "no track".
impl<T: Copy + Ord> Default for IdSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Ord> IdSet<T> {
    pub fn new() -> Self {
        Self {
            order: Vec::new(),
            member: BTreeSet::new(),
        }
    }

    /// The one-element selection, which is most of them.
    pub fn only(id: T) -> Self {
        Self {
            order: vec![id],
            member: BTreeSet::from([id]),
        }
    }

    /// Add `id`, or move it to the lead if it is already here. Returns whether
    /// it was newly added.
    pub fn insert(&mut self, id: T) -> bool {
        let fresh = self.member.insert(id);
        if !fresh {
            self.order.retain(|x| *x != id);
        }
        self.order.push(id);
        fresh
    }

    /// Remove `id`. Returns whether it was there.
    pub fn remove(&mut self, id: T) -> bool {
        if !self.member.remove(&id) {
            return false;
        }
        self.order.retain(|x| *x != id);
        true
    }

    /// Add if absent, remove if present — a modifier-click.
    pub fn toggle(&mut self, id: T) -> bool {
        if self.member.contains(&id) {
            self.remove(id);
            false
        } else {
            self.insert(id);
            true
        }
    }

    /// Replace the whole set with one id.
    pub fn set_only(&mut self, id: T) {
        self.clear();
        self.insert(id);
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.member.clear();
    }

    /// The question a frontend asks per item per frame.
    pub fn contains(&self, id: T) -> bool {
        self.member.contains(&id)
    }

    /// The most recently selected id — the inspector's subject, a paste's
    /// anchor, the "selected track" of a single-selection action.
    pub fn lead(&self) -> Option<T> {
        self.order.last().copied()
    }

    /// The id when there is exactly one, so an action that only makes sense on
    /// a single target can say so instead of picking.
    pub fn sole(&self) -> Option<T> {
        match self.order.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// Selection order — oldest first, lead last.
    pub fn iter(&self) -> impl Iterator<Item = T> + '_ {
        self.order.iter().copied()
    }

    /// Id order, for output that must not depend on how the user clicked.
    pub fn sorted(&self) -> impl Iterator<Item = T> + '_ {
        self.member.iter().copied()
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Drop every id `keep` rejects. The primitive [`crate::Selection::prune`]
    /// is built from.
    pub fn retain(&mut self, mut keep: impl FnMut(T) -> bool) -> bool {
        let before = self.order.len();
        self.order.retain(|id| keep(*id));
        if self.order.len() == before {
            return false;
        }
        self.member = self.order.iter().copied().collect();
        true
    }

    /// The two halves agree. Called by the tests, and cheap enough to call from
    /// a debug assertion if a bug ever suggests otherwise.
    pub fn check(&self) -> bool {
        self.order.len() == self.member.len()
            && self.order.iter().all(|id| self.member.contains(id))
    }
}

impl<T: Copy + Ord> FromIterator<T> for IdSet<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut set = Self::new();
        for id in iter {
            set.insert(id);
        }
        set
    }
}

impl<T: Copy + Ord> Extend<T> for IdSet<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        for id in iter {
            self.insert(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lead_is_the_last_thing_touched() {
        let mut s = IdSet::new();
        s.insert(1);
        s.insert(2);
        s.insert(3);
        assert_eq!(s.lead(), Some(3));
        // Re-selecting something already in the set makes it the lead rather
        // than doing nothing — clicking a selected track with Ctrl held must
        // move the inspector to it.
        assert!(!s.insert(1), "1 was already selected");
        assert_eq!(s.lead(), Some(1));
        assert_eq!(s.len(), 3, "and it is not duplicated");
        assert!(s.check());
    }

    #[test]
    fn order_and_membership_never_disagree() {
        let mut s = IdSet::new();
        for id in [4, 1, 7, 1, 4, 9] {
            s.toggle(id);
            assert!(s.check(), "after toggling {id}");
        }
        // 4 and 1 were toggled twice (off), 7 and 9 once (on).
        assert_eq!(s.iter().collect::<Vec<_>>(), vec![7, 9]);
        assert_eq!(s.sorted().collect::<Vec<_>>(), vec![7, 9]);
        s.retain(|id| id != 7);
        assert!(s.check(), "after a retain");
        assert_eq!(s.iter().collect::<Vec<_>>(), vec![9]);
    }

    #[test]
    fn selection_order_is_not_id_order() {
        let s: IdSet<u32> = [9, 3, 5].into_iter().collect();
        assert_eq!(s.iter().collect::<Vec<_>>(), vec![9, 3, 5], "as clicked");
        assert_eq!(s.sorted().collect::<Vec<_>>(), vec![3, 5, 9], "as numbered");
        assert_eq!(s.sole(), None, "three is not one");
        assert_eq!(IdSet::only(2).sole(), Some(2));
    }
}
