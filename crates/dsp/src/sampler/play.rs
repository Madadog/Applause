//! **A map made ready to be played**, and where it is left for the audio
//! thread ([`Desk`]).
//!
//! Everything that takes time is done here, off the audio thread: the bytes
//! read, the copies of each recording at half its rate, the turns of the loops.
//! None of it is done twice. A window sends a new map for every step of a drag,
//! and all that is new in it is one zone.
//!
//! **Nothing is freed on the audio thread.** A note holds what it plays for as
//! long as it sounds, which can be long after the map it was struck in is gone;
//! so the desk holds everything as well, and lets go of it only once it is the
//! last that does.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use applause_plugin::{Inbox, Recording, TakesState};

use super::levels::{Levels, Owned, MOST};
use super::made;
use super::map::{Group, Looped, Map, Shape, Sieve, Zone, MADE};
use super::seam::Seam;

/// How many keys further up than a zone goes there are copies for: a bend, a
/// tune, a knob.
const SPARE_KEYS: f32 = 10.0;

/// What a note needs to know of its zone's group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shared {
    pub gain: f32,
    pub choke: u8,
    pub choked_by: u8,
    pub gently: bool,
    pub shape: Option<Shape>,
    pub sieve: Option<Sieve>,
    pub touch: Option<f32>,
}

impl From<&Group> for Shared {
    fn from(g: &Group) -> Self {
        Self {
            gain: g.gain,
            choke: g.choke,
            choked_by: g.choked_by,
            gently: g.gently,
            shape: g.shape,
            sieve: g.sieve,
            touch: g.touch,
        }
    }
}

/// A zone and what it plays.
pub struct Ready {
    pub zone: Zone,
    pub group: Shared,
    pub levels: Arc<Levels>,
    pub seam: Option<Arc<Seam>>,
    /// Where it begins and ends, in the samples of `levels`.
    pub start: i64,
    pub stop: i64,
    /// Samples a second; nought is the rate it is played at.
    pub rate: f32,
    /// Whether it begins in the middle of something, and has to be let in.
    pub abrupt: bool,
    /// Whether it is cut off, and has to be let out.
    pub cut: bool,
    /// Zone's and group's gain together.
    pub gain: f32,
    /// For a picture: how a place in `levels` is one in the zone's own count.
    scale: f64,
    turned: bool,
}

impl Ready {
    /// Where `at` is, as the zone's own places count.
    pub fn place(&self, at: f64) -> f64 {
        let at = self.seam.as_ref().map_or(at, |s| s.place(at));
        let at = match self.turned {
            true => self.levels.frames() as f64 - at,
            false => at,
        };
        at / self.scale
    }

    /// How long the whole recording is, in the same count.
    pub fn long(&self) -> f64 {
        (self.levels.frames() as f64 / self.scale).max(1.0)
    }

    /// Whether it plays the same sound round the same loop.
    pub fn is_as(&self, other: &Self) -> bool {
        let same = |a: &Arc<Seam>, b: &Arc<Seam>| Arc::ptr_eq(a, b);
        Arc::ptr_eq(&self.levels.whole, &other.levels.whole)
            && match (&self.seam, &other.seam) {
                (None, None) => true,
                (Some(a), Some(b)) => same(a, b),
                _ => false,
            }
    }
}

/// What the audio thread plays from.
#[derive(Clone, Default)]
pub struct Built {
    /// None is a zone whose recording could not be read.
    pub zones: Vec<Arc<Ready>>,
    /// For each key, where in `list` its zones are.
    keys: Vec<(u32, u32)>,
    list: Vec<u16>,
    /// For each zone, how many notes it might have been played for.
    pub turns: Vec<u8>,
    /// There is a map of the user's own.
    pub own: bool,
}

impl Built {
    fn new(zones: Vec<Arc<Ready>>, own: bool) -> Self {
        let mut keys = Vec::with_capacity(128);
        let mut list = Vec::new();
        for key in 0..128u8 {
            let from = list.len() as u32;
            let on = |z: &Zone| z.low <= key && key <= z.high;
            list.extend((0..zones.len() as u16).filter(|n| on(&zones[usize::from(*n)].zone)));
            keys.push((from, list.len() as u32));
        }
        Self {
            turns: vec![0; zones.len()],
            zones,
            keys,
            list,
            own,
        }
    }

    /// The zones over `key`, by where they are in `zones`.
    #[inline]
    pub fn over(&self, key: u8) -> std::ops::Range<usize> {
        let (from, to) = self.keys.get(usize::from(key)).copied().unwrap_or((0, 0));
        from as usize..to as usize
    }

    #[inline]
    pub fn listed(&self, n: usize) -> usize {
        usize::from(self.list[n])
    }
}

/// The recordings and what has been made of them.
#[derive(Default)]
struct Shelf {
    sounds: Vec<Option<Arc<dyn Recording>>>,
    map: Map,
    /// By where its samples are, and whether it is turned round: with the
    /// recording itself, so that no other comes to be there.
    levels: HashMap<(usize, bool), (Arc<dyn Recording>, Arc<Levels>)>,
    /// By which copies it was made from, and which loop.
    seams: HashMap<(usize, [i64; 4]), (Arc<Levels>, Arc<Seam>)>,
    zones: HashMap<u16, Arc<Ready>>,
    /// What is no longer in the map and may still be sounding.
    gone: Vec<Arc<dyn Send + Sync>>,
}

/// Which recording it is: where its samples are, whoever holds them.
fn which(r: &Arc<dyn Recording>) -> usize {
    r.channel(0).as_ptr() as usize
}

/// Where a new map and new recordings are left. See
/// [`Plugin::takes_state`](applause_plugin::Plugin::takes_state).
#[derive(Default)]
pub struct Desk {
    shelf: Mutex<Shelf>,
    pub(super) inbox: Inbox<Built>,
}

impl Desk {
    fn shelf(&self) -> MutexGuard<'_, Shelf> {
        self.shelf.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The recording at `n` in the project's list, if it could be read: for a
    /// picture of it.
    pub fn sound(&self, n: u16) -> Option<Arc<dyn Recording>> {
        self.shelf().sound(n)
    }

    /// How many recordings there are.
    pub fn sounds(&self) -> usize {
        self.shelf().sounds.len()
    }
}

impl TakesState for Desk {
    fn put_state(&self, state: Option<&[u8]>) {
        let map = state.and_then(Map::from_bytes).unwrap_or_default();
        let built = {
            let mut shelf = self.shelf();
            shelf.map = map;
            shelf.build()
        };
        self.inbox.put(Box::new(built));
        self.shelf().clear_out();
    }

    fn put_sounds(&self, sounds: &[Option<Arc<dyn Recording>>]) {
        self.shelf().sounds = sounds.to_vec();
    }

    fn any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

impl Shelf {
    fn sound(&self, n: u16) -> Option<Arc<dyn Recording>> {
        match n >= MADE {
            true => made::sound(usize::from(n - MADE)).map(|s| s as Arc<dyn Recording>),
            false => self.sounds.get(usize::from(n)).cloned().flatten(),
        }
    }

    fn build(&mut self) -> Built {
        let map = std::mem::take(&mut self.map);
        let mut before = std::mem::take(&mut self.zones);
        let mut zones = Vec::with_capacity(map.zones.len());
        let mut used = HashSet::new();
        for zone in &map.zones {
            let Some(sound) = self.sound(zone.sound) else {
                continue;
            };
            if sound.frames() < 2 || sound.channels() == 0 {
                continue;
            }
            let group = Shared::from(&map.group(zone.group));
            let old = before.remove(&zone.id);
            let ready = match old {
                Some(old)
                    if old.zone == *zone
                        && old.group == group
                        && self.levels.contains_key(&(which(&sound), zone.back))
                        && old.levels.copies() >= copies(zone, &sound) =>
                {
                    old
                }
                old => {
                    self.gone.extend(old.map(|o| o as Arc<dyn Send + Sync>));
                    let rate = map
                        .sounds
                        .get(usize::from(zone.sound))
                        .map_or(0, |i| i.rate);
                    Arc::new(self.ready(zone, group, &sound, rate))
                }
            };
            used.insert((which(&sound), zone.back));
            self.zones.insert(zone.id, ready.clone());
            zones.push(ready);
        }
        self.gone
            .extend(before.into_values().map(|o| o as Arc<dyn Send + Sync>));
        // What no zone plays any more is put with what is to be let go of.
        for (_, (_, old)) in self.levels.extract_if(|key, _| !used.contains(key)) {
            self.gone.push(old);
        }
        let seam = |z: &Arc<Ready>| z.seam.as_ref().map(Arc::as_ptr);
        let held: HashSet<_> = zones.iter().filter_map(seam).collect();
        for (_, (_, old)) in self
            .seams
            .extract_if(|_, s| !held.contains(&Arc::as_ptr(&s.1)))
        {
            self.gone.push(old);
        }
        let own = !map.zones.is_empty();
        self.map = map;
        Built::new(zones, own)
    }

    /// Everything nobody else holds any longer is freed: here, and nowhere else.
    fn clear_out(&mut self) {
        // One may hold the next, so until there is nothing more to free.
        loop {
            let before = self.gone.len();
            self.gone.retain(|g| Arc::strong_count(g) > 1);
            if self.gone.len() == before {
                return;
            }
        }
    }

    /// A recording, and its copies at half the rate for as far up as `zone`
    /// goes.
    fn levels(&mut self, zone: &Zone, sound: &Arc<dyn Recording>) -> Arc<Levels> {
        let need = copies(zone, sound);
        let key = (which(sound), zone.back);
        let new = match self.levels.get(&key) {
            Some((_, levels)) if levels.copies() >= need => return levels.clone(),
            Some((_, levels)) => levels.with(need),
            None if zone.back => Levels::new(Arc::new(turned(&**sound)), need),
            None => Levels::new(sound.clone(), need),
        };
        let new = Arc::new(new);
        if let Some((_, old)) = self.levels.insert(key, (sound.clone(), new.clone())) {
            self.gone.push(old);
        }
        new
    }

    fn ready(
        &mut self,
        zone: &Zone,
        group: Shared,
        sound: &Arc<dyn Recording>,
        said: u32,
    ) -> Ready {
        let levels = self.levels(zone, sound);
        ready(
            zone,
            group,
            levels,
            said,
            |levels, looped, [start, end, cross]| {
                let by = Arc::as_ptr(levels) as usize;
                let key = (by, [start, end, cross, looped as i64]);
                let make = || {
                    let seam = Seam::new(levels, looped, start, end, cross);
                    (levels.clone(), Arc::new(seam))
                };
                self.seams.entry(key).or_insert_with(make).1.clone()
            },
        )
    }
}

/// How many copies at half the rate a zone can want.
fn copies(zone: &Zone, sound: &Arc<dyn Recording>) -> usize {
    let keys = match zone.follow >= 0.0 {
        true => f32::from(zone.high) - f32::from(zone.root),
        false => f32::from(zone.root) - f32::from(zone.low),
    };
    let faster = match sound.rate() > 0.0 {
        true => 12.0 * (sound.rate() / 48_000.0).log2(),
        false => 0.0,
    };
    let up = keys * zone.follow.abs() / 100.0 + zone.tune / 100.0 + faster + SPARE_KEYS;
    // The kernels do the first octave.
    ((up / 12.0).ceil() - 1.0).clamp(0.0, MOST as f32) as usize
}

/// The same backwards.
fn turned(of: &dyn Recording) -> Owned {
    let side = |c: usize| of.channel(c).iter().rev().copied().collect();
    Owned {
        channels: (0..of.channels().min(2)).map(side).collect(),
        rate: of.rate(),
    }
}

/// `zone` ready to be played from `levels`, whose places are counted at `said`
/// samples a second.
fn ready(
    zone: &Zone,
    group: Shared,
    levels: Arc<Levels>,
    said: u32,
    seam: impl FnOnce(&Arc<Levels>, Looped, [i64; 3]) -> Arc<Seam>,
) -> Ready {
    let rate = levels.whole.rate();
    // As it was recorded, a place is a place. Read at another rate than it was
    // cut at (a file that has been changed), it is as far along.
    let scale = match said > 0 && rate > 0.0 {
        true => f64::from(rate) / f64::from(said),
        false => 1.0,
    };
    let there = levels.frames() as i64;
    let long = (there as f64 / scale) as u64;
    let place = |at: u64| ((at as f64 * scale).round() as i64).clamp(0, there);
    let stops = zone.stops(long);
    let mut stop = match zone.end {
        0 => there,
        _ => place(stops),
    };
    let mut start = place(zone.start).min(stop - 1).max(0);
    let round = zone.round(long).filter(|_| !zone.whole && !zone.on_release);
    let mut turn = round.map(|(from, to)| {
        let end = match to == long {
            true => there,
            false => place(to),
        };
        [place(from), end.min(stop)]
    });
    if zone.back {
        // Everything is as far from the other end.
        (start, stop) = (there - stop, there - start);
        turn = turn.map(|[from, to]| [there - to, there - from]);
    }
    let turn = turn.filter(|[from, to]| to - from >= 2);
    let cross = place(zone.cross.min(long));
    let seam = turn.map(|[from, to]| seam(&levels, zone.looped, [from, to, cross]));
    let loud = |at: i64| {
        let near = (at - 1).max(0) as usize..=(at.min(there - 1)) as usize;
        let side = |c: usize| near.clone().any(|i| levels.at(0, c)[i].abs() > 0.003);
        side(0) || (levels.stereo() && side(1))
    };
    Ready {
        gain: crate::effects::common::db2lin(zone.gain + group.gain),
        abrupt: start > 0 && loud(start),
        cut: loud(stop),
        zone: zone.clone(),
        group,
        seam,
        start,
        stop,
        rate,
        scale,
        turned: zone.back,
        levels,
    }
}

/// A map of sounds that are made here, ready to be played.
pub(super) fn made_ready(map: &Map) -> Built {
    let mut zones = Vec::new();
    let mut levels: HashMap<u16, Arc<Levels>> = HashMap::new();
    for zone in &map.zones {
        let Some(sound) = zone
            .sound
            .checked_sub(MADE)
            .and_then(|n| made::sound(n.into()))
        else {
            continue;
        };
        let sound = sound as Arc<dyn Recording>;
        // As many as the zone that goes furthest up wants.
        let same = map.zones.iter().filter(|z| z.sound == zone.sound);
        let need = same.map(|z| copies(z, &sound)).max().unwrap_or(0);
        let levels = levels
            .entry(zone.sound)
            .or_insert_with(|| Arc::new(Levels::new(sound, need)))
            .clone();
        let group = Shared::from(&map.group(zone.group));
        let seam = |of: &Arc<Levels>, looped, [from, to, cross]: [i64; 3]| {
            Arc::new(Seam::new(of, looped, from, to, cross))
        };
        zones.push(Arc::new(ready(zone, group, levels, 0, seam)));
    }
    Built::new(zones, false)
}
