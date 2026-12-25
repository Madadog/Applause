//! **Which of several players plays which note**: divisi, as a section does it
//! without a word.
//!
//! * A chord is divided among whoever has nothing to do, as evenly as it goes,
//!   and each takes what is near where they were.
//! * Who holds a note goes on holding it. If nobody is free for a new one, some
//!   of the most that share a note leave it to the others and take it, until it
//!   has its share.
//! * If nobody shares a note either, those who play it too are those with a
//!   string to spare that reaches it: double stops, and triple. No note is
//!   left out while anybody has one.
//! * A line stays with those who were playing it: a note that follows theirs is
//!   theirs, and others join in who have rested, and not who have only just
//!   stopped with something else.
//! * If a note is held into the next by somebody who cannot say how long it
//!   will last, half of them go on to the new one, and the others follow when
//!   the old one is let go at once.
//!
//! All of it goes by the notes and when they came, and by nothing that sounds,
//! so it comes out the same however it is worked out. Who is too high or too
//! low for a note says [`Reach`].

use super::params::NECK_STRINGS;

/// Notes one player can have at once.
pub const EACH: usize = 12;
/// What comes of it: at most this many steps at one moment.
pub const STEPS: usize = 512;
/// Seconds before its end that a note may as well be over, and after it that
/// another still follows it.
const ENDS: f64 = 0.08;
/// Seconds after which somebody has rested, and may join in anywhere.
const RESTED: f64 = 1.0;
/// Seconds within which a note let go was held into the next by way of legato.
const HELD_OVER: f64 = 0.15;
/// Further out of somebody's way than this is not for them to join in.
const FAR: f32 = 4.0;

/// What somebody can play.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    /// The strings from the lowest, if it has a neck, and how far up it goes.
    pub strings: [f32; NECK_STRINGS],
    pub count: usize,
    pub frets: f32,
    /// How many notes at once, if it has none.
    pub fingers: usize,
    /// From where to where it sounds as it should, and what is its own.
    pub from: f32,
    pub to: f32,
}

impl Default for Reach {
    fn default() -> Self {
        Reach {
            strings: [0.0; NECK_STRINGS],
            count: 0,
            frets: 0.0,
            fingers: EACH,
            from: 0.0,
            to: 127.0,
        }
    }
}

impl Reach {
    /// Semitones outside of where it is at home.
    pub fn far(&self, pitch: f32) -> f32 {
        (self.from - pitch).max(pitch - self.to).max(0.0)
    }

    /// Strings there are for it.
    fn ways(&self, pitch: f32) -> usize {
        match self.count {
            0 => self.fingers,
            n => {
                let on = |open: &&f32| (-0.01..=self.frets).contains(&(pitch - **open));
                self.strings[..n].iter().filter(on).count()
            }
        }
    }

    /// How hard it is to hold all of these at once, lowest first, each on a
    /// string of its own; nothing if it cannot be done.
    pub fn hold(&self, pitches: &[f32]) -> Option<f32> {
        let (m, n) = (self.count, pitches.len());
        if m == 0 {
            return (n <= self.fingers).then_some(0.3 * n as f32);
        }
        if n > m {
            return None;
        }
        // best[j]: the least it takes to have the notes so far on the first j.
        let mut best = [0.0f32; NECK_STRINGS + 1];
        for (k, pitch) in pitches.iter().enumerate() {
            let mut next = [f32::INFINITY; NECK_STRINGS + 1];
            for j in k + 1..=m {
                let fret = pitch - self.strings[j - 1];
                // A hand spans five frets or so; further up is further off.
                let here = match (-0.01..=self.frets).contains(&fret) {
                    true => best[j - 1] + 0.04 * fret + 0.3 * (fret - 7.0).max(0.0),
                    false => f32::INFINITY,
                };
                next[j] = next[j - 1].min(here);
            }
            best = next;
        }
        best[m].is_finite().then_some(best[m])
    }
}

/// A note that begins.
#[derive(Clone, Copy, Debug)]
pub struct New {
    pub key: u8,
    pub pitch: f32,
    /// When it ends, if that is known.
    pub ends: Option<u64>,
}

/// What somebody is to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Play the note of this key: with what they hold, or in its place.
    Press {
        who: usize,
        key: u8,
        beside: bool,
    },
    /// Leave `from` for `key`, as if it had never been if it has not begun.
    Leave {
        who: usize,
        from: u8,
        key: u8,
    },
    Lift {
        who: usize,
        key: u8,
    },
}

#[derive(Clone, Copy, Debug)]
struct Someone {
    reach: Reach,
    has: [u8; EACH],
    count: usize,
    /// What they played last, and when they let it go.
    last: Option<f32>,
    until: Option<u64>,
}

impl Someone {
    fn keys(&self) -> &[u8] {
        &self.has[..self.count]
    }

    fn drop(&mut self, key: u8) {
        if let Some(i) = self.keys().iter().position(|k| *k == key) {
            self.has[i] = self.has[self.count - 1];
            self.count -= 1;
        }
    }

    fn take(&mut self, key: u8) {
        if self.count < EACH {
            self.has[self.count] = key;
            self.count += 1;
        }
    }
}

/// A key that is down.
#[derive(Clone, Copy, Default, Debug)]
struct Down {
    on: bool,
    pitch: f32,
    began: u64,
    ends: Option<u64>,
    /// Who has been told of it, a bit each.
    told: u32,
}

/// Who has what. See the [module](self).
pub struct Dealer {
    people: [Someone; 32],
    n: usize,
    /// Whom to ask first among equals.
    order: [usize; 32],
    /// A new note may take over the hand that has the one before.
    line: bool,
    /// Whoever is at home higher up has the higher of two notes that begin
    /// together.
    in_order: bool,
    down: [Down; 128],
    second: f64,
}

impl Default for Dealer {
    fn default() -> Self {
        Dealer {
            people: [Someone {
                reach: Reach::default(),
                has: [0; EACH],
                count: 0,
                last: None,
                until: None,
            }; 32],
            n: 1,
            order: std::array::from_fn(|k| k),
            line: false,
            in_order: false,
            down: [Down::default(); 128],
            second: 48_000.0,
        }
    }
}

impl Dealer {
    /// Samples to a second.
    pub fn at_rate(&mut self, rate: f64) {
        self.second = rate;
    }

    /// Who they are: how many, whom to ask first, and whether a note held into
    /// the next is slurred into it.
    pub fn set(&mut self, reach: &[Reach], order: impl Fn(usize) -> usize, line: bool) {
        self.n = reach.len().clamp(1, self.people.len());
        for (p, r) in self.people.iter_mut().zip(reach) {
            p.reach = *r;
        }
        for (k, o) in self.order[..self.n].iter_mut().enumerate() {
            *o = order(k).min(self.n - 1);
        }
        self.line = line;
    }

    /// Whether those who begin at one moment are to be in the order of what
    /// they have in their hands: no oboe over the flute unless it was there
    /// before.
    pub fn in_order(&mut self, yes: bool) {
        self.in_order = yes;
    }

    /// Nobody has anything, nor ever had.
    pub fn clear(&mut self) {
        self.down = [Down::default(); 128];
        for p in &mut self.people {
            (p.count, p.last, p.until) = (0, None, None);
        }
    }

    /// How many have this key.
    pub fn playing(&self, key: u8) -> usize {
        let all = self.people[..self.n].iter();
        all.filter(|p| p.keys().contains(&key)).count()
    }

    fn samples(&self, seconds: f64) -> u64 {
        (seconds * self.second) as u64
    }

    /// Everything they hold is as good as over, if they hold anything.
    fn ending(&self, who: usize, now: u64) -> bool {
        let soon = now + self.samples(ENDS);
        let over = |k: &u8| self.down[usize::from(*k)].ends.is_some_and(|e| e <= soon);
        self.people[who].keys().iter().all(over)
    }

    /// They have only now stopped, or are about to: what begins follows it.
    fn follows(&self, who: usize, now: u64) -> bool {
        let p = &self.people[who];
        let just = |u: u64| u + self.samples(ENDS) >= now;
        p.count > 0 || p.until.is_some_and(just)
    }

    /// They have done nothing for a while.
    fn rested(&self, who: usize, now: u64) -> bool {
        let long = |u: u64| u + self.samples(RESTED) <= now;
        self.people[who].count == 0 && self.people[who].until.is_none_or(long)
    }

    /// How little a note is for somebody, with nothing else in their hands.
    fn strange(&self, who: usize, pitch: f32) -> f32 {
        let p = &self.people[who];
        let r = &p.reach;
        let cannot = if r.ways(pitch) == 0 { 100.0 } else { 0.0 };
        let off = (pitch - 0.5 * (r.from + r.to)).abs();
        let way = p.last.map_or(0.0, |l| (0.05 * (pitch - l).abs()).min(0.9));
        cannot + 2.0 * r.far(pitch) + 0.02 * off + way
    }

    /// What they hold and are to hold, and this, lowest first: how hard.
    fn with(&self, who: usize, pitch: f32, without: Option<u8>) -> Option<f32> {
        let p = &self.people[who];
        let mut all = [0.0f32; EACH + 1];
        let mut n = 0;
        for k in p.keys().iter().filter(|k| Some(**k) != without) {
            all[n] = self.down[usize::from(*k)].pitch;
            n += 1;
        }
        all[n] = pitch;
        let all = &mut all[..=n];
        all.sort_unstable_by(f32::total_cmp);
        p.reach.hold(all)
    }

    /// The key that most share, if it is more than `share`, and of them who is
    /// best at `pitch`. Of two it is the one that began last: that is the line,
    /// and the other the chord it goes over.
    fn shared(&self, pitch: f32, new: u128, share: usize) -> Option<(u8, usize)> {
        let old = (0..128u8).filter(|k| new & (1 << k) == 0);
        let all = old.map(|k| (self.playing(k), self.down[usize::from(k)].began, k));
        let (n, _, key) = all.max()?;
        if n <= share {
            return None;
        }
        let of = self.order[..self.n].iter().copied();
        let of = of.filter(|w| self.people[*w].keys() == [key]);
        let best = of.min_by(|a, b| {
            let (a, b) = (self.strange(*a, pitch), self.strange(*b, pitch));
            a.total_cmp(&b)
        })?;
        Some((key, best))
    }

    /// These begin now: who plays them. Steps are added to `out`.
    pub fn begin(&mut self, now: u64, notes: &[New], out: &mut Vec<Step>) {
        let mut new = 0u128;
        for n in notes {
            new |= 1 << n.key;
            let told = self.down[usize::from(n.key)].told;
            self.down[usize::from(n.key)] = Down {
                on: true,
                pitch: n.pitch,
                began: now,
                ends: n.ends,
                told,
            };
        }
        let mut free = [false; 32];
        let mut follow = [false; 32];
        let mut rested = [false; 32];
        for k in 0..self.n {
            free[k] = self.people[k].count == 0 || self.ending(k, now);
            follow[k] = free[k] && self.follows(k, now);
            rested[k] = self.rested(k, now);
        }
        // Whoever is free of the last note is done with it.
        let mut leaves = [None; 32];
        let count = |f: &[bool; 32]| f.iter().filter(|x| **x).count();
        if count(&free) < notes.len() {
            // Nobody to spare: those that share a note share it less.
            let held = (0..128u8).filter(|k| self.down[usize::from(*k)].on).count();
            let share = (self.n / held.max(1)).max(1);
            let mut from = 0;
            while count(&free) < notes.len() * share {
                let pitch = notes[from % notes.len()].pitch;
                let Some((key, who)) = self.shared(pitch, new, share) else {
                    break;
                };
                self.people[who].drop(key);
                leaves[who] = Some(key);
                (free[who], follow[who]) = (true, true);
                from += 1;
            }
        }
        // What is hardest to place goes first: for a low note there may be one
        // string in all.
        let mut order = [0usize; 64];
        let m = notes.len().min(order.len());
        let order = &mut order[..m];
        order.iter_mut().enumerate().for_each(|(n, o)| *o = n);
        let ways = |n: usize| -> usize {
            let all = self.people[..self.n].iter();
            let home = all.filter(|p| p.reach.far(notes[n].pitch) == 0.0);
            home.map(|p| p.reach.ways(notes[n].pitch)).sum()
        };
        let mut many = [0usize; 64];
        (0..m).for_each(|n| many[n] = ways(n));
        order.sort_by(|a, b| {
            let low = notes[*a].pitch.total_cmp(&notes[*b].pitch);
            many[*a].cmp(&many[*b]).then(low)
        });

        let enough = count(&free) >= m;
        // Those who are given something now; what else they had is over.
        let mut given = [0usize; 32];
        for &n in order.iter() {
            let pitch = notes[n].pitch;
            let mut best: Option<(f32, usize)> = None;
            for &who in &self.order[..self.n] {
                let p = &self.people[who];
                let cost = match (free[who], given[who]) {
                    (true, 0) => self.strange(who, pitch) + if follow[who] { 0.0 } else { 0.5 },
                    _ if enough => continue,
                    (_, has) => {
                        let Some(hard) = self.with(who, pitch, None) else {
                            continue;
                        };
                        // Rather one who has only new ones than one who holds.
                        let busy = if free[who] { 0.0 } else { 3.0 };
                        let far = 2.0 * p.reach.far(pitch);
                        5.0 * has.max(p.count) as f32 + busy + hard + far
                    }
                };
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, who));
                }
            }
            let best = best.filter(|b| b.0 < 90.0);
            let who = match best.or_else(|| self.make_room(pitch, new).map(|w| (0.0, w))) {
                Some((_, who)) => who,
                // Nobody has a string for it. It takes one that has another
                // note, as it would from a single player.
                None => {
                    let all = self.order[..self.n].iter().copied();
                    let least = |w: &usize| {
                        let far = self.people[*w].reach.far(pitch);
                        (10.0 * far) as usize + self.people[*w].count
                    };
                    all.min_by_key(least).unwrap_or(0)
                }
            };
            self.give(who, notes[n].key, free[who] && given[who] == 0);
            given[who] += 1;
        }
        self.join(notes, &free, &follow, &rested, &mut given);

        if self.in_order {
            self.uncross(new);
        }

        // What has come of it, now that nobody's part will change any more.
        for who in 0..self.n {
            let keys = self.people[who].has;
            let keys = &keys[..self.people[who].count];
            let mut first = true;
            let keeps = keys.iter().any(|k| new & (1 << k) == 0);
            for key in keys.iter().copied().filter(|k| new & (1 << k) != 0) {
                let step = match leaves[who].filter(|_| first) {
                    Some(from) => Step::Leave { who, from, key },
                    None => Step::Press {
                        who,
                        key,
                        beside: keeps,
                    },
                };
                Self::say(out, step);
                self.down[usize::from(key)].told |= 1 << who;
                first = false;
            }
            if let Some(from) = leaves[who] {
                // Nothing came of it after all.
                if first {
                    self.people[who].take(from);
                } else {
                    self.down[usize::from(from)].told &= !(1 << who);
                }
            }
        }
    }

    /// Two who were each given one note, the higher to the lower of them, have
    /// each other's if both can.
    fn uncross(&mut self, new: u128) {
        let middle = |p: &Someone| p.reach.from + p.reach.to;
        for a in 0..self.n {
            for b in 0..self.n {
                let (low, high) = (self.people[a], self.people[b]);
                let ([x], [y]) = (low.keys(), high.keys()) else {
                    continue;
                };
                let (x, y) = (*x, *y);
                let [at, to] = [x, y].map(|k| self.down[usize::from(k)].pitch);
                let begin = new & (1 << x) != 0 && new & (1 << y) != 0;
                let crossed = middle(&low) < middle(&high) && at > to;
                if begin && crossed && low.reach.far(to) == 0.0 && high.reach.far(at) == 0.0 {
                    (self.people[a].has[0], self.people[a].last) = (y, Some(to));
                    (self.people[b].has[0], self.people[b].last) = (x, Some(at));
                }
            }
        }
    }

    fn say(out: &mut Vec<Step>, step: Step) {
        if out.len() < out.capacity() {
            out.push(step);
        }
    }

    fn give(&mut self, who: usize, key: u8, only: bool) {
        let p = &mut self.people[who];
        if only {
            p.count = 0;
        }
        p.take(key);
        p.last = Some(self.down[usize::from(key)].pitch);
    }

    /// Somebody gives one of the notes they were just given to another, and so
    /// has a string for `pitch`. Who.
    fn make_room(&mut self, pitch: f32, new: u128) -> Option<usize> {
        for a in 0..self.n {
            let keys = self.people[a].has;
            let keys = &keys[..self.people[a].count];
            for key in keys.iter().copied().filter(|k| new & (1 << k) != 0) {
                if self.with(a, pitch, Some(key)).is_none() {
                    continue;
                }
                let its = self.down[usize::from(key)].pitch;
                let could = |b: &usize| *b != a && self.with(*b, its, None).is_some();
                let Some(b) = (0..self.n).find(could) else {
                    continue;
                };
                self.people[a].drop(key);
                self.people[b].take(key);
                return Some(a);
            }
        }
        None
    }

    /// Whoever is still free joins where there are fewest.
    fn join(
        &mut self,
        notes: &[New],
        free: &[bool; 32],
        follow: &[bool; 32],
        rested: &[bool; 32],
        given: &mut [usize; 32],
    ) {
        // If it goes on from something it is for those whom it goes on from.
        let goes_on = (0..self.n).any(|k| given[k] > 0 && follow[k]);
        for at in 0..self.n {
            let who = self.order[at];
            if !free[who] || given[who] > 0 || (goes_on && !follow[who] && !rested[who]) {
                continue;
            }
            let mut best: Option<(f32, u8)> = None;
            for n in notes {
                if self.people[who].reach.far(n.pitch) > FAR {
                    continue;
                }
                let cost = self.playing(n.key) as f32 + 0.5 * self.strange(who, n.pitch);
                if cost < 40.0 && best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, n.key));
                }
            }
            if let Some((_, key)) = best {
                self.give(who, key, true);
                given[who] = 1;
            }
        }
    }

    /// This key comes up: who stops, and who goes on to what has begun since.
    pub fn end(&mut self, now: u64, key: u8, out: &mut Vec<Step>) {
        let was = std::mem::take(&mut self.down[usize::from(key)]);
        for who in 0..self.n {
            if self.people[who].keys().contains(&key) {
                let p = &mut self.people[who];
                p.drop(key);
                p.until = Some(now);
                if self.line && p.count == 0 {
                    if let Some(next) = self.next(now, who, &was) {
                        self.give(who, next, true);
                        self.down[usize::from(next)].told |= 1 << who;
                        let beside = false;
                        Self::say(
                            out,
                            Step::Press {
                                who,
                                key: next,
                                beside,
                            },
                        );
                    }
                }
            }
            if was.told & (1 << who) != 0 {
                Self::say(out, Step::Lift { who, key });
            }
        }
    }

    /// The note that the one that is over was held into.
    fn next(&self, now: u64, who: usize, was: &Down) -> Option<u8> {
        let late = now.saturating_sub(self.samples(HELD_OVER));
        let ours = |k: &u8| {
            let d = &self.down[usize::from(*k)];
            let near = self.strange(who, d.pitch) < 90.0;
            let home = self.people[who].reach.far(d.pitch) <= FAR;
            d.on && d.began > was.began && d.began >= late && near && home
        };
        (0..128u8).filter(ours).min_by_key(|k| self.playing(*k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 48_000;

    fn violin() -> Reach {
        let mut r = Reach {
            count: 4,
            frets: 36.0,
            from: 55.0,
            to: 100.0,
            ..Reach::default()
        };
        r.strings[..4].copy_from_slice(&[55.0, 62.0, 69.0, 76.0]);
        r
    }

    struct Section {
        d: Dealer,
        out: Vec<Step>,
    }

    impl Section {
        fn of(n: usize) -> Self {
            let c = crate::crowd::Crowd::new(1, n, Default::default());
            let mut d = Dealer::default();
            d.set(&vec![violin(); n], |k| c.spread(k), true);
            Section {
                d,
                out: Vec::with_capacity(STEPS),
            }
        }

        fn on(&mut self, at: f64, keys: &[u8]) -> Vec<Step> {
            let of = |k: &u8| New {
                key: *k,
                pitch: f32::from(*k),
                ends: None,
            };
            let notes: Vec<_> = keys.iter().map(of).collect();
            self.out.clear();
            self.d
                .begin((at * SECOND as f64) as u64, &notes, &mut self.out);
            self.out.clone()
        }

        fn off(&mut self, at: f64, keys: &[u8]) -> Vec<Step> {
            self.out.clear();
            for k in keys {
                self.d.end((at * SECOND as f64) as u64, *k, &mut self.out);
            }
            self.out.clone()
        }

        fn who(&self, key: u8) -> Vec<usize> {
            let all = (0..self.d.n).filter(|k| self.d.people[*k].keys().contains(&key));
            all.collect()
        }

        fn counts(&self, keys: &[u8]) -> Vec<usize> {
            keys.iter().map(|k| self.d.playing(*k)).collect()
        }
    }

    #[test]
    fn one_note_is_everybodys_and_a_chord_is_divided_evenly() {
        let mut s = Section::of(8);
        assert_eq!(s.on(0.0, &[67]).len(), 8);
        s.off(1.0, &[67]);
        s.on(1.0, &[60, 64, 67]);
        let mut counts = s.counts(&[60, 64, 67]);
        counts.sort_unstable();
        assert_eq!(counts, [2, 3, 3]);
        // And every note is heard from both sides.
        for key in [60, 64, 67] {
            let who = s.who(key);
            assert!(who[0] < 4 && who[who.len() - 1] >= 4, "{key}: {who:?}");
        }
    }

    #[test]
    fn voices_go_on_to_the_nearest_note_of_the_next_chord() {
        let mut s = Section::of(6);
        s.on(0.0, &[60, 67, 76]);
        let was = [60, 67, 76].map(|k| s.who(k));
        s.off(1.0, &[60, 67, 76]);
        s.on(1.0, &[59, 67, 74]);
        let is = [59, 67, 74].map(|k| s.who(k));
        assert_eq!(was, is);
    }

    #[test]
    fn twelve_notes_on_four_violins_lose_none() {
        let mut s = Section::of(4);
        let chord = [55, 59, 62, 65, 69, 72, 76, 79, 83, 86, 89, 93];
        s.on(0.0, &chord);
        for who in &s.d.people[..4] {
            let mut has: Vec<f32> = who.keys().iter().map(|k| f32::from(*k)).collect();
            has.sort_by(f32::total_cmp);
            assert!(violin().hold(&has).is_some(), "nobody can play {has:?}");
        }
        assert_eq!(s.counts(&chord), [1; 12]);
        // Four strings each: sixteen is the end of it, if they can be reached.
        let mut s = Section::of(4);
        let chord: Vec<u8> = (0..4)
            .flat_map(|k| [55 + k, 63 + k, 71 + k, 79 + k])
            .collect();
        s.on(0.0, &chord);
        assert_eq!(s.counts(&chord), [1; 16]);
    }

    #[test]
    fn who_holds_goes_on_holding_and_a_melody_over_it_stays_with_its_players() {
        let mut s = Section::of(8);
        s.on(0.0, &[60, 64, 67]);
        let mut steps = s.on(2.0, &[76]);
        let melody = s.who(76);
        assert_eq!(melody.len(), 2, "{steps:?}");
        for (n, key) in [77u8, 79, 81, 77, 76].into_iter().enumerate() {
            let at = 2.5 + 0.5 * n as f64;
            let before = [76u8, 77, 79, 81, 77][n];
            s.off(at, &[before]);
            steps = s.on(at, &[key]);
            assert_eq!(s.who(key), melody, "{steps:?}");
            assert!(s.counts(&[60, 64, 67]).iter().all(|n| *n == 2));
        }
    }

    #[test]
    fn those_who_have_just_stopped_with_something_else_do_not_fall_into_a_line() {
        let mut s = Section::of(8);
        s.on(0.0, &[60, 64, 67]);
        s.on(0.5, &[76]);
        s.off(1.5, &[60, 64, 67]);
        s.off(2.0, &[76]);
        s.on(2.0, &[77]);
        assert_eq!(s.counts(&[77]), [2]);
        // Once they have rested they do.
        s.off(3.0, &[77]);
        s.on(3.0, &[79]);
        assert_eq!(s.counts(&[79]), [8]);
    }

    #[test]
    fn a_note_held_into_the_next_takes_everybody_with_it() {
        let mut s = Section::of(8);
        s.on(0.0, &[67]);
        let steps = s.on(1.0, &[69]);
        assert_eq!(s.counts(&[67, 69]), [4, 4], "{steps:?}");
        let steps = s.off(1.05, &[67]);
        assert_eq!(s.counts(&[69]), [8], "{steps:?}");
        // Those who follow go there before they let go, and everybody who was
        // told of the first is told that it is over.
        let first = |who: usize| {
            steps.iter().find(|x| matches!(x, Step::Press { who: w, .. } | Step::Lift { who: w, .. } if *w == who))
        };
        let followed = (0..8).filter(|w| matches!(first(*w), Some(Step::Press { .. })));
        assert_eq!(followed.count(), 4);
        // Held for long, it was two notes.
        let mut s = Section::of(8);
        s.on(0.0, &[67]);
        s.on(1.0, &[69]);
        s.off(2.0, &[67]);
        assert_eq!(s.counts(&[69]), [4]);
    }

    #[test]
    fn if_it_is_known_when_a_note_ends_nobody_has_to_be_split_for_it() {
        let mut s = Section::of(8);
        let long = |key: u8, ends: f64| New {
            key,
            pitch: f32::from(key),
            ends: Some((ends * SECOND as f64) as u64),
        };
        s.d.begin(0, &[long(67, 1.02)], &mut s.out);
        s.out.clear();
        s.d.begin(SECOND, &[long(69, 2.0)], &mut s.out);
        assert_eq!(s.counts(&[67, 69]), [0, 8]);
        assert_eq!(s.off(1.02, &[67]).len(), 8, "all were told of it");
    }

    #[test]
    fn everybody_who_was_told_to_begin_is_told_to_stop() {
        let mut dice = crate::strings::touch::Hiss(99);
        let mut draw = |n: usize| ((dice.draw() * 0.5 + 0.5) * n as f32) as usize % n;
        let mut s = Section::of(7);
        // What each of them has been told and not yet told to stop.
        let mut on = vec![Vec::<u8>::new(); 7];
        let heed = |steps: &[Step], on: &mut Vec<Vec<u8>>| {
            for step in steps {
                match *step {
                    Step::Press { who, key, .. } => on[who].push(key),
                    Step::Leave { who, from, key } => {
                        on[who].retain(|k| *k != from);
                        on[who].push(key);
                    }
                    Step::Lift { who, key } => on[who].retain(|k| *k != key),
                }
            }
        };
        let mut down: Vec<u8> = Vec::new();
        let mut at = 0.0;
        for _ in 0..4000 {
            at += 0.01 * draw(60) as f64;
            if draw(2) == 0 && down.len() < 14 {
                let all = [
                    55 + draw(40) as u8,
                    55 + draw(40) as u8,
                    55 + draw(40) as u8,
                ];
                let mut notes = all[..1 + draw(3)].to_vec();
                notes.sort_unstable();
                notes.dedup();
                notes.retain(|k| !down.contains(k));
                if !notes.is_empty() {
                    let steps = s.on(at, &notes);
                    heed(&steps, &mut on);
                    down.extend(notes);
                }
            } else if !down.is_empty() {
                let key = down.swap_remove(draw(down.len()));
                let steps = s.off(at, &[key]);
                heed(&steps, &mut on);
            }
            for key in &down {
                let has = on.iter().any(|o| o.contains(key));
                assert!(has, "{at}: nobody plays {key} of {down:?}");
            }
            if down.is_empty() {
                assert!(on.iter().all(Vec::is_empty), "{at}: {on:?}");
            }
        }
    }
}
