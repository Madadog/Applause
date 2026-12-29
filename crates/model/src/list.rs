//! **A list whose items are shared** between the documents that have them.
//!
//! A song is copied with every edit: the undo stack keeps what it was. Written
//! out, that is every note of it, for a fader that moved. So the tracks of a
//! [`Document`](crate::Document), and the clips and lanes of a
//! [`Track`](crate::Track), are kept in a [`List`]: a copy of one is a copy of
//! its handles, and an item is copied when it is written to and somebody else
//! has it too, and not before.
//!
//! It reads as a `Vec` does, and is written to a file as one.
//!
//! # The same one
//!
//! Two lists that share an item can say so without looking inside
//! ([`same`](List::same), [`same_at`](List::same_at)). That is what makes a
//! comparison of two versions of a long song short: what they share cannot
//! differ. And what is worked out from the items of a list can be kept beside a
//! note of which they were ([`Seen`]), and used again while the list has the same
//! ones.
//!
//! # What takes them apart
//!
//! Every way to write to an item copies it if it is shared, whether or not
//! anything is then written. [`find_mut`](List::find_mut) copies the one it
//! finds, and [`filter_mut`](List::filter_mut) those it is asked for;
//! [`iter_mut`](List::iter_mut) copies them all, which is only right for a
//! change that is made to all of them.

use std::ops::{Index, IndexMut};
use std::sync::{Arc, Weak};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// See the [module](self).
pub struct List<T>(Vec<Arc<T>>);

impl<T> List<T> {
    pub const fn new() -> Self {
        Self(Vec::new())
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> Iter<'_, T> {
        Iter(self.0.iter())
    }

    pub fn get(&self, index: usize) -> Option<&T> {
        self.0.get(index).map(|t| &**t)
    }

    /// The handle of the item at `index`, which must be there: it can be put in
    /// another list and be the same one.
    pub fn handle(&self, index: usize) -> Arc<T> {
        Arc::clone(&self.0[index])
    }

    pub fn first(&self) -> Option<&T> {
        self.0.first().map(|t| &**t)
    }

    pub fn last(&self) -> Option<&T> {
        self.0.last().map(|t| &**t)
    }

    /// Put an item last: a new one, or the handle of one.
    pub fn push(&mut self, item: impl Into<Arc<T>>) {
        self.0.push(item.into());
    }

    pub fn insert(&mut self, index: usize, item: impl Into<Arc<T>>) {
        self.0.insert(index, item.into());
    }

    /// Take an item out, by its handle: it can be put back somewhere else and
    /// be the same one still.
    pub fn remove(&mut self, index: usize) -> Arc<T> {
        self.0.remove(index)
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        self.0.retain(|t| keep(t));
    }

    pub fn reverse(&mut self) {
        self.0.reverse();
    }

    pub fn sort_by_key<K: Ord>(&mut self, mut key: impl FnMut(&T) -> K) {
        self.0.sort_by_key(|t| key(t));
    }

    /// Have `item` in the place of the one at `index`, which is given back.
    pub fn replace(&mut self, index: usize, item: impl Into<Arc<T>>) -> Arc<T> {
        std::mem::replace(&mut self.0[index], item.into())
    }

    /// The items that are `wanted`, and the others, each in the order they were.
    pub fn parted(self, wanted: impl Fn(&T) -> bool) -> (Self, Self) {
        let (a, b) = self.0.into_iter().partition(|t| wanted(t));
        (Self(a), Self(b))
    }

    /// Whether the two hold the very same items, in the same order. They are
    /// equal then. If not they may be all the same.
    pub fn same(&self, other: &Self) -> bool {
        self.len() == other.len() && (self.0.iter().zip(&other.0)).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// Whether the item at `index` here is the very one at `at` in `other`.
    pub fn same_at(&self, index: usize, other: &Self, at: usize) -> bool {
        match (self.0.get(index), other.0.get(at)) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Which items a list had, to be asked later whether one has the same: those,
/// as they were, in that order.
///
/// It is no handle on them. They go when the last document that has them does,
/// and one that only one document has is still written to without being copied:
/// it is another item from then on, which is what the answer turns on.
pub struct Seen<T>(Vec<Weak<T>>);

impl<T> Seen<T> {
    pub fn of(list: &List<T>) -> Self {
        Self(list.0.iter().map(Arc::downgrade).collect())
    }

    /// One item of a list.
    pub fn one(list: &List<T>, index: usize) -> Self {
        Self(vec![Arc::downgrade(&list.0[index])])
    }

    /// Whether `list` has these and no others.
    pub fn are(&self, list: &List<T>) -> bool {
        self.0.len() == list.0.len() && self.0.iter().zip(&list.0).all(|(a, b)| told(a, b))
    }

    /// Whether the item at `at` in `list` is the one seen at `index`.
    pub fn same_at(&self, index: usize, list: &List<T>, at: usize) -> bool {
        matches!((self.0.get(index), list.0.get(at)), (Some(a), Some(b)) if told(a, b))
    }
}

/// Whether `item` is what `seen` was taken from. A place in memory is not given
/// to another item while there is a `Weak` on it, so it is enough to compare
/// those; and an item with a `Weak` on it is moved to be written to.
fn told<T>(seen: &Weak<T>, item: &Arc<T>) -> bool {
    std::ptr::eq(seen.as_ptr(), Arc::as_ptr(item))
}

/// What writes to an item.
impl<T: Clone> List<T> {
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.0.get_mut(index).map(Arc::make_mut)
    }

    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.0.last_mut().map(Arc::make_mut)
    }

    /// The first item that is `wanted`, to write to. The others stay shared.
    pub fn find_mut(&mut self, wanted: impl Fn(&T) -> bool) -> Option<&mut T> {
        self.filter_mut(wanted).next()
    }

    /// The items that are `wanted`, to write to. The others stay shared.
    pub fn filter_mut(&mut self, wanted: impl Fn(&T) -> bool) -> impl Iterator<Item = &mut T> {
        (self.0.iter_mut())
            .filter(move |t| wanted(t))
            .map(Arc::make_mut)
    }

    /// Every item, to write to: none of them is shared afterwards.
    pub fn iter_mut(&mut self) -> IterMut<'_, T> {
        self.0.iter_mut().map(Arc::make_mut)
    }
}

pub type IterMut<'a, T> =
    std::iter::Map<std::slice::IterMut<'a, Arc<T>>, fn(&mut Arc<T>) -> &mut T>;

/// The items of a [`List`], in order.
pub struct Iter<'a, T>(std::slice::Iter<'a, Arc<T>>);

impl<T> Clone for Iter<'_, T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<&'a T> {
        self.0.next().map(|t| &**t)
    }

    fn nth(&mut self, n: usize) -> Option<&'a T> {
        self.0.nth(n).map(|t| &**t)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<'a, T> DoubleEndedIterator for Iter<'a, T> {
    fn next_back(&mut self) -> Option<&'a T> {
        self.0.next_back().map(|t| &**t)
    }
}

impl<T> ExactSizeIterator for Iter<'_, T> {}

impl<'a, T> IntoIterator for &'a List<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;

    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

impl<'a, T: Clone> IntoIterator for &'a mut List<T> {
    type Item = &'a mut T;
    type IntoIter = IterMut<'a, T>;

    fn into_iter(self) -> IterMut<'a, T> {
        self.iter_mut()
    }
}

impl<T: Clone> IntoIterator for List<T> {
    type Item = T;
    type IntoIter = std::iter::Map<std::vec::IntoIter<Arc<T>>, fn(Arc<T>) -> T>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter().map(Arc::unwrap_or_clone)
    }
}

impl<T> Index<usize> for List<T> {
    type Output = T;

    fn index(&self, index: usize) -> &T {
        &self.0[index]
    }
}

impl<T: Clone> IndexMut<usize> for List<T> {
    fn index_mut(&mut self, index: usize) -> &mut T {
        Arc::make_mut(&mut self.0[index])
    }
}

impl<T> FromIterator<T> for List<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        Self(items.into_iter().map(Arc::new).collect())
    }
}

impl<T> Extend<T> for List<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        self.0.extend(items.into_iter().map(Arc::new));
    }
}

impl<T> From<Vec<T>> for List<T> {
    fn from(items: Vec<T>) -> Self {
        items.into_iter().collect()
    }
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Clone for List<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T: PartialEq> PartialEq for List<T> {
    /// An item the two share is not looked at.
    fn eq(&self, other: &Self) -> bool {
        let one = |(a, b): (&Arc<T>, &Arc<T>)| Arc::ptr_eq(a, b) || **a == **b;
        self.len() == other.len() && self.0.iter().zip(&other.0).all(one)
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for List<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self).finish()
    }
}

impl<T: Serialize> Serialize for List<T> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Vec::deserialize(from).map(Self::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abc() -> List<String> {
        ["a", "b", "c"].map(String::from).into_iter().collect()
    }

    /// Which of the two's items are the same ones.
    fn shared(a: &List<String>, b: &List<String>) -> Vec<bool> {
        (0..a.len()).map(|i| a.same_at(i, b, i)).collect()
    }

    #[test]
    fn a_copy_shares_every_item_until_one_is_written_to() {
        let was = abc();
        let mut now = was.clone();
        assert!(now.same(&was));
        now.find_mut(|s| s == "b").unwrap().push('!');
        assert_eq!(shared(&now, &was), [true, false, true]);
        assert_eq!((&was[1], &now[1]), (&"b".into(), &"b!".into()));
        now.filter_mut(|s| s == "c").for_each(|s| s.push('?'));
        assert_eq!(shared(&now, &was), [true, false, false]);
        now[0].push('?');
        assert_eq!(shared(&now, &was), [false; 3]);
        assert_eq!(was, abc(), "what was there before was written to");
    }

    #[test]
    fn an_item_nobody_else_has_is_written_to_where_it_is() {
        let mut list = abc();
        let before: *const String = &list[1];
        list[1].push('!');
        list.find_mut(|s| s == "b!").unwrap().push('!');
        assert!(std::ptr::eq(before, &list[1]));
    }

    #[test]
    fn a_list_is_told_from_what_it_was_and_not_kept_as_that() {
        let mut list = abc();
        let (all, b) = (Seen::of(&list), Seen::one(&list, 1));
        assert!(all.are(&list) && all.are(&list.clone()) && b.same_at(0, &list, 1));
        assert!(!all.are(&abc()) && !b.same_at(0, &list, 0) && !b.same_at(0, &list, 9));
        assert!(all.same_at(2, &list, 2) && !all.same_at(3, &list, 2));
        // Written to, though nobody else has it, it is another one.
        list[0].push('!');
        assert!(!all.are(&list) && b.same_at(0, &list, 1));
        for n in 0..100 {
            list[1] = n.to_string();
            assert!(!b.same_at(0, &list, 1), "{n}");
        }
        let was = abc();
        let seen = Seen::of(&was);
        let mut other = was.clone();
        other.reverse();
        assert!(!seen.are(&other));
        other.reverse();
        assert!(seen.are(&other));
        other.push(String::from("d"));
        assert!(!seen.are(&other));
    }

    #[test]
    fn taking_one_out_or_moving_it_leaves_the_rest_as_they_are() {
        let was = abc();
        let mut now = was.clone();
        let a = now.remove(0);
        assert!(now.same_at(0, &was, 1) && now.same_at(1, &was, 2));
        now.push(a);
        assert_eq!(now.iter().collect::<Vec<_>>(), ["b", "c", "a"]);
        assert!(now.same_at(2, &was, 0));
        let b = now.replace(0, String::from("d"));
        assert_eq!((b.as_str(), now[0].as_str()), ("b", "d"));
        let (c, rest) = now.parted(|s| s == "c");
        assert!(c.same_at(0, &was, 2) && rest.same_at(1, &was, 0));
    }

    #[test]
    fn lists_of_the_same_things_are_equal_whoever_made_them() {
        assert_eq!(abc(), abc());
        assert!(!abc().same(&abc()), "they were made apart");
        let mut other = abc();
        other[0].push('!');
        assert_ne!(abc(), other);
        other.remove(0);
        assert_ne!(abc(), other);
        // Shared, it is not looked at: this one is not even equal to itself.
        let odd: List<f32> = vec![f32::NAN].into();
        assert_eq!(odd, odd.clone());
    }

    #[test]
    fn it_is_written_as_a_vec_is() {
        let (list, vec) = (abc(), vec!["a", "b", "c"]);
        let json = serde_json::to_string(&list).unwrap();
        assert_eq!(json, serde_json::to_string(&vec).unwrap());
        assert_eq!(serde_json::from_str::<List<String>>(&json).unwrap(), list);
        assert_eq!(format!("{list:?}"), format!("{vec:?}"));
    }

    #[test]
    fn it_is_gone_through_from_either_end() {
        let list = abc();
        assert_eq!(list.iter().rev().collect::<Vec<_>>(), ["c", "b", "a"]);
        assert_eq!(
            (list.iter().len(), list.iter().nth(1)),
            (3, Some(&"b".into()))
        );
        assert_eq!(list.into_iter().collect::<Vec<_>>(), ["a", "b", "c"]);
    }
}
