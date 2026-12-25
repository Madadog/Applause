//! **What has been made ready, where the audio thread can reach for it**
//! without waiting, and without ever being the one to throw it away.
//!
//! A worker puts things here and takes the ones nobody has used for longest
//! away again when there is no more room. The audio thread borrows: it counts
//! itself in, looks whether the thing is (still) there, and counts itself out
//! when it is done. The worker takes the name off a thing first and then looks
//! whether anybody is counted in, so one of the two always sees the other.

use std::ops::Deref;
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

pub(crate) struct Shelf<T> {
    slots: Box<[Slot<T>]>,
    /// Bytes on it, and the most there may be. Also held while putting.
    room: Mutex<Room>,
    /// Goes up with every use, for telling which was longest ago.
    clock: AtomicU64,
}

struct Room {
    used: usize,
    most: usize,
}

struct Slot<T> {
    /// 0 when there is nothing here.
    key: AtomicU64,
    readers: AtomicU32,
    used: AtomicU64,
    bytes: AtomicUsize,
    thing: AtomicPtr<T>,
}

impl<T: Send + Sync> Shelf<T> {
    pub fn new(slots: usize, most: usize) -> Arc<Self> {
        let slot = |_| Slot {
            key: AtomicU64::new(0),
            readers: AtomicU32::new(0),
            used: AtomicU64::new(0),
            bytes: AtomicUsize::new(0),
            thing: AtomicPtr::default(),
        };
        Arc::new(Self {
            slots: (0..slots).map(slot).collect(),
            room: Mutex::new(Room { used: 0, most }),
            clock: AtomicU64::new(1),
        })
    }

    fn find(&self, key: u64) -> Option<usize> {
        self.slots.iter().position(|s| s.key.load(SeqCst) == key)
    }

    /// Whether it is there, and if so, that it is still wanted.
    pub fn has(&self, key: u64) -> bool {
        let found = self.find(key);
        if let Some(i) = found {
            let now = self.clock.fetch_add(1, SeqCst);
            self.slots[i].used.store(now, SeqCst);
        }
        found.is_some()
    }

    /// Take one to use. Waits for nobody; for the audio thread.
    pub fn borrow(self: &Arc<Self>, key: u64) -> Option<Held<T>> {
        if key == 0 {
            return None;
        }
        let i = self.find(key)?;
        let slot = &self.slots[i];
        slot.readers.fetch_add(1, SeqCst);
        if slot.key.load(SeqCst) != key {
            slot.readers.fetch_sub(1, SeqCst);
            return None;
        }
        slot.used.store(self.clock.fetch_add(1, SeqCst), SeqCst);
        Some(Held {
            shelf: self.clone(),
            slot: i,
        })
    }

    /// Put one here, making room if there has to be. False if there is none to
    /// be made. Off the audio thread.
    pub fn put(&self, key: u64, thing: T, bytes: usize) -> bool {
        self.store(key, thing, bytes, true, false)
    }

    /// The same, instead of the one that is there under this name. That stays
    /// with whoever is using it.
    pub fn replace(&self, key: u64, thing: T, bytes: usize) -> bool {
        self.store(key, thing, bytes, true, true)
    }

    /// The same, but only into room that is free.
    pub fn put_if_room(&self, key: u64, thing: T, bytes: usize) -> bool {
        self.store(key, thing, bytes, false, false)
    }

    fn store(&self, key: u64, thing: T, bytes: usize, make_room: bool, instead: bool) -> bool {
        let mut room = self.room.lock().unwrap_or_else(|e| e.into_inner());
        if key == 0 || bytes > room.most {
            return false;
        }
        if let Some(i) = self.find(key) {
            if !instead {
                return true;
            }
            // Its name is taken off it, and it is the first to go.
            let nobodys = 1 << 63 | self.clock.fetch_add(1, SeqCst);
            self.slots[i].key.store(nobodys, SeqCst);
            self.slots[i].used.store(0, SeqCst);
        }
        let mut empty = self.find(0);
        while empty.is_none() || room.used + bytes > room.most {
            if !make_room || !self.throw_one_away(&mut room) {
                return false;
            }
            empty = self.find(0);
        }
        let Some(i) = empty else { return false };
        let slot = &self.slots[i];
        slot.thing.store(Box::into_raw(Box::new(thing)), SeqCst);
        slot.bytes.store(bytes, SeqCst);
        slot.used.store(self.clock.fetch_add(1, SeqCst), SeqCst);
        slot.key.store(key, SeqCst);
        room.used += bytes;
        true
    }

    /// The one that was used longest ago and is not in use.
    fn throw_one_away(&self, room: &mut Room) -> bool {
        loop {
            let idle = |s: &&Slot<T>| s.key.load(SeqCst) != 0 && s.readers.load(SeqCst) == 0;
            let oldest = self.slots.iter().filter(idle);
            let Some(slot) = oldest.min_by_key(|s| s.used.load(SeqCst)) else {
                return false;
            };
            let key = slot.key.swap(0, SeqCst);
            if slot.readers.load(SeqCst) != 0 {
                // Somebody got there in between: it stays.
                slot.key.store(key, SeqCst);
                continue;
            }
            room.used -= slot.bytes.load(SeqCst);
            let thing = slot.thing.swap(std::ptr::null_mut(), SeqCst);
            // SAFETY: it came from `Box::into_raw` in `store`, nobody can find
            // it any more, and nobody who found it before is still counted in.
            drop(unsafe { Box::from_raw(thing) });
            return true;
        }
    }

    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.room.lock().unwrap_or_else(|e| e.into_inner()).used
    }
}

impl<T> Drop for Shelf<T> {
    fn drop(&mut self) {
        for slot in &self.slots {
            let thing = slot.thing.load(SeqCst);
            if !thing.is_null() {
                // SAFETY: from `Box::into_raw`, and whoever borrows holds the
                // shelf, so there is nobody.
                drop(unsafe { Box::from_raw(thing) });
            }
        }
    }
}

/// Something borrowed from a [`Shelf`].
pub(crate) struct Held<T> {
    shelf: Arc<Shelf<T>>,
    slot: usize,
}

impl<T> Clone for Held<T> {
    fn clone(&self) -> Self {
        // It is counted in already, so it cannot go while this is done.
        self.shelf.slots[self.slot].readers.fetch_add(1, SeqCst);
        Self {
            shelf: self.shelf.clone(),
            slot: self.slot,
        }
    }
}

impl<T> Deref for Held<T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: it was there when this was counted in, and stays until it is
        // counted out.
        unsafe { &*self.shelf.slots[self.slot].thing.load(SeqCst) }
    }
}

impl<T> Drop for Held<T> {
    fn drop(&mut self) {
        self.shelf.slots[self.slot].readers.fetch_sub(1, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_used_longest_ago_goes_first_and_what_is_in_use_stays() {
        let shelf = Shelf::new(8, 30);
        for key in 1..=3 {
            assert!(shelf.put(key, key, 10));
        }
        assert!(!shelf.put_if_room(4, 4, 10));
        let one = shelf.borrow(1).unwrap();
        assert!(shelf.has(2));
        assert!(shelf.put(4, 4, 10));
        assert!(shelf.borrow(3).is_none());
        assert!(shelf.put(5, 5, 20));
        assert_eq!(*one, 1);
        assert!(shelf.borrow(2).is_none() && shelf.borrow(4).is_none());
        assert!(!shelf.put(6, 6, 25), "what is in use is in the way");
        drop(one);
        assert!(shelf.put(6, 6, 25));
        assert_eq!(shelf.bytes(), 25);
        assert!(!shelf.put(7, 7, 31));
    }

    #[test]
    fn borrowing_and_throwing_away_at_once_never_meet() {
        let shelf = Shelf::<Vec<u64>>::new(4, 4);
        let busy = shelf.clone();
        let reader = std::thread::spawn(move || {
            let mut found = 0u32;
            for i in 0..200_000u64 {
                let key = 1 + i % 7;
                if let Some(held) = busy.borrow(key) {
                    assert!(held.iter().all(|&v| v == key));
                    found += 1;
                }
            }
            found
        });
        let mut i = 0u64;
        while !reader.is_finished() {
            i += 1;
            let key = 1 + i % 7;
            shelf.put(key, vec![key; 16], 1);
        }
        assert!(reader.join().unwrap() > 0);
    }
}
