//! Tablature: on which string, and behind which fret, each note is played.
//!
//! Nearly every note of a guitar is in several places, and which one is meant
//! follows from the notes round it: the hand lies over four frets or so, and
//! would rather not move. So a part is fingered as a whole. Every moment of it
//! has some ways to be held, each with what it costs the hand, and going from
//! one to the next costs what the hand has to travel; the cheapest way through
//! all of them is what is written. That is linear in the notes of a part.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::read::ReadNote;
use super::NoteRef;

/// The most strings there are across a neck.
pub const MOST: usize = 12;

/// That a track is shown as tablature too, and for what.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct Tab {
    /// The strings as they lie, the one by the thumb first, as notes, and
    /// after them zeros. All zeros is as the track's own instrument is strung.
    #[serde(default)]
    pub strings: [u8; MOST],
    #[serde(default)]
    pub capo: u8,
}

impl Tab {
    pub fn of(strings: &[u8], capo: u8) -> Self {
        let mut tab = Self { capo, ..Self::default() };
        for (to, from) in tab.strings.iter_mut().zip(strings) {
            *to = *from;
        }
        tab
    }

    /// The strings that were chosen, if any were.
    pub fn strings(&self) -> &[u8] {
        let n = self.strings.iter().position(|s| *s == 0).unwrap_or(MOST);
        &self.strings[..n]
    }

    /// The neck this is of, if its strings were chosen.
    pub fn neck(&self) -> Option<Neck> {
        let open = self.strings();
        (!open.is_empty()).then(|| Neck::new(open.iter().map(|s| *s as i16), self.capo, 24))
    }
}

/// Strings, each with its frets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Neck {
    /// What each sounds with nothing behind it but the capo.
    open: [i16; MOST],
    n: usize,
    pub capo: u8,
    /// How many frets there are past the capo.
    frets: u8,
}

/// Where a note is played.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Place {
    /// 0 is the one by the thumb: the lowest line of the tablature.
    pub string: u8,
    /// From the capo.
    pub fret: u8,
}

impl Neck {
    /// `open` is each string without the capo, the one by the thumb first.
    pub fn new(open: impl IntoIterator<Item = i16>, capo: u8, frets: u8) -> Self {
        let mut neck = Self {
            open: [0; MOST],
            n: 0,
            capo,
            frets: frets.saturating_sub(capo).max(1),
        };
        for s in open.into_iter().take(MOST) {
            neck.open[neck.n] = s + capo as i16;
            neck.n += 1;
        }
        neck
    }

    /// What a part is played on that says nothing of it: a guitar if that has its
    /// notes, with its low string down a tone or one more below it if need be,
    /// and a bass if what is too low for that is not the odd note of a high part.
    pub fn suiting(pitches: &mut [u8]) -> Self {
        pitches.sort_unstable();
        let middle = pitches.get(pitches.len() / 2).copied().unwrap_or(60);
        let low = pitches.first().copied().unwrap_or(60);
        let open: &[i16] = match low {
            40.. => &[40, 45, 50, 55, 59, 64],
            38.. if middle >= 48 => &[38, 45, 50, 55, 59, 64],
            35.. if middle >= 48 => &[35, 40, 45, 50, 55, 59, 64],
            28.. => &[28, 33, 38, 43],
            _ => &[23, 28, 33, 38, 43],
        };
        Self::new(open.iter().copied(), 0, 24)
    }

    pub fn strings(&self) -> usize {
        self.n
    }

    /// What the lowest and the highest of its strings are tuned to, without the
    /// capo.
    pub fn lowest(&self) -> i16 {
        self.open[..self.n].iter().min().map_or(0, |s| s - self.capo as i16)
    }

    pub fn highest(&self) -> i16 {
        self.open[..self.n].iter().max().map_or(0, |s| s - self.capo as i16)
    }

    /// What is written at the start of a string's line: the note it is tuned
    /// to, without the capo.
    pub fn name(&self, string: usize) -> &'static str {
        const NAMES: [&str; 12] = ["C", "C♯", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
        NAMES[(self.open[string] - self.capo as i16).rem_euclid(12) as usize]
    }

    /// The fret of a note on a string, if it has it.
    fn fret(&self, string: usize, pitch: u8) -> Option<u8> {
        let fret = pitch as i16 - self.open[string];
        (0..=self.frets as i16).contains(&fret).then_some(fret as u8)
    }

    /// Where to play the notes of a part, which are in order of time. What is
    /// not there is off the neck, or one more than the strings can sound. Those in
    /// `chosen` are on that string, if it has them.
    pub fn finger(
        &self,
        notes: &[ReadNote],
        chosen: &BTreeMap<NoteRef, u8>,
    ) -> BTreeMap<NoteRef, Place> {
        let mut out = BTreeMap::new();
        if self.n == 0 {
            return out;
        }
        // For each moment every way to hold it, and for each of those the way
        // before it that it is reached from.
        let mut ways: Vec<Vec<(Hold, usize)>> = Vec::new();
        let mut moments: Vec<&[ReadNote]> = Vec::new();
        let mut before = vec![State::default()];
        let mut rest = notes;
        while let Some(first) = rest.first() {
            // A note too quick for a place of its own comes by itself.
            let same = |n: &ReadNote| n.at == first.at && !n.grace;
            let n = match first.grace {
                true => 1,
                false => rest.iter().take_while(|n| same(n)).count().max(1),
            };
            let (now, after) = rest.split_at(n);
            rest = after;
            let holds = self.holds(now, chosen);
            let mut here = Vec::with_capacity(holds.len());
            let mut states = Vec::with_capacity(holds.len());
            for hold in holds {
                let from = (0..before.len())
                    .map(|i| (i, before[i].cost + before[i].to(&hold, now[0].at)))
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                let (from, cost) = from.unwrap_or_default();
                states.push(before[from].after(&hold, cost + hold.cost, now));
                here.push((hold, from));
            }
            // So that no sum grows until small differences are lost in it.
            let least = states.iter().map(|s| s.cost).fold(f32::MAX, f32::min);
            states.iter_mut().for_each(|s| s.cost -= least);
            before = states;
            moments.push(now);
            ways.push(here);
        }
        let best = (0..before.len()).min_by(|a, b| before[*a].cost.total_cmp(&before[*b].cost));
        let mut at = best.unwrap_or(0);
        for (notes, ways) in moments.iter().zip(&ways).rev() {
            let (hold, from) = &ways[at];
            for (string, k) in hold.on.iter().enumerate() {
                if let Some(n) = k.and_then(|k| notes.get(k as usize)) {
                    let fret = self.fret(string, n.pitch).unwrap_or(0);
                    out.insert(n.id, Place { string: string as u8, fret });
                }
            }
            at = *from;
        }
        out
    }

    /// The ways to hold some notes at once, the easiest of them.
    fn holds(&self, notes: &[ReadNote], chosen: &BTreeMap<NoteRef, u8>) -> Vec<Hold> {
        let mut found = Vec::new();
        let on = |n: &ReadNote| {
            let s = *chosen.get(&n.id)? as usize;
            (s < self.n && self.fret(s, n.pitch).is_some()).then_some(s)
        };
        let fixed: Vec<Option<usize>> = match chosen.is_empty() {
            true => Vec::new(),
            false => notes.iter().map(on).collect(),
        };
        // The fewer places a note has, the sooner it is given one.
        let places = |n: &ReadNote| {
            let free = || (0..self.n).filter(|s| self.fret(*s, n.pitch).is_some()).count();
            on(n).map_or_else(free, |_| 1)
        };
        let mut order: Vec<(usize, usize)> = (notes.iter().enumerate())
            .map(|(k, n)| (places(n), k))
            .filter(|(places, _)| *places > 0)
            .collect();
        order.sort_unstable();
        // More notes than strings: the lowest and the highest are what is heard.
        while order.len() > self.n {
            let mut by: Vec<usize> = order.iter().map(|(_, k)| *k).collect();
            by.sort_unstable_by_key(|k| notes[*k].pitch);
            let middle = by[by.len() / 2];
            order.retain(|(_, k)| *k != middle);
        }
        // Nearly always all of them can be held. Where somebody chose strings that
        // takes a stretch for it does, and two notes on one string part again.
        let anywhere = fixed.iter().any(|f| f.is_some());
        let ways = [(&fixed[..], REACH), (&fixed[..], u8::MAX), (&[][..], REACH)];
        for (fixed, reach) in if anywhere { &ways[..] } else { &ways[2..] } {
            if found.is_empty() {
                let mut by = Placing { notes, fixed, reach: *reach, found: &mut found, tries: 0 };
                self.place(&mut by, &order, &mut [None; MOST]);
            }
        }
        // Or without as few of them as will do, and the ones in the middle first.
        let by = |k: usize| (order.iter().filter(|(_, o)| notes[*o].pitch < notes[k].pitch)).count();
        let edge = |k: usize| by(k).min(order.len() - 1 - by(k).min(order.len() - 1));
        let all = if found.is_empty() { 1u32 << order.len() } else { 0 };
        let mut without: Vec<(u32, usize, u32)> = (1..all)
            .map(|set| {
                let out = (0..order.len()).filter(|i| set >> i & 1 == 1);
                let missed = out.map(|i| order.len() - edge(order[i].1)).sum();
                (set.count_ones(), missed, set)
            })
            .collect();
        without.sort_unstable();
        for (_, _, set) in without {
            let kept: Vec<(usize, usize)> = (order.iter().enumerate())
                .filter(|(i, _)| set >> i & 1 == 0)
                .map(|(_, o)| *o)
                .collect();
            let mut by = Placing { notes, fixed: &[], reach: REACH, found: &mut found, tries: 0 };
            self.place(&mut by, &kept, &mut [None; MOST]);
            if !found.is_empty() {
                break;
            }
        }
        let mut all: Vec<Hold> = Vec::new();
        for on in found {
            self.hands(notes, on, &mut all);
        }
        all.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        all.truncate(WAYS);
        all
    }

    /// Put the notes left on the strings left, every way there is.
    fn place(&self, by: &mut Placing, left: &[(usize, usize)], on: &mut On) {
        by.tries += 1;
        if by.tries > TRIES {
            return;
        }
        let Some(((_, k), left)) = left.split_first() else {
            by.found.push(*on);
            return;
        };
        for s in 0..self.n {
            let elsewhere = by.fixed.get(*k).copied().flatten().is_some_and(|f| f != s);
            if elsewhere || on[s].is_some() || self.fret(s, by.notes[*k].pitch).is_none() {
                continue;
            }
            on[s] = Some(*k as u8);
            if self.span(by.notes, on).is_none_or(|(low, high)| high - low <= by.reach) {
                self.place(by, left, on);
            }
            on[s] = None;
        }
    }

    /// The fret a note would have on a string, for somebody who is moving it there.
    pub fn there(&self, string: usize, pitch: u8) -> Option<u8> {
        (string < self.n).then(|| self.fret(string, pitch)).flatten()
    }

    fn frets_of<'a>(&'a self, notes: &'a [ReadNote], on: &'a On) -> impl Iterator<Item = u8> + 'a {
        let on = on.iter().enumerate().filter_map(|(s, k)| k.map(|k| (s, k as usize)));
        on.filter_map(|(s, k)| self.fret(s, notes[k].pitch)).filter(|f| *f > 0)
    }

    /// The lowest and the highest fret a finger is on.
    fn span(&self, notes: &[ReadNote], on: &On) -> Option<(u8, u8)> {
        let frets = || self.frets_of(notes, on);
        Some((frets().min()?, frets().max()?))
    }

    /// Where the hand could lie to hold this, and what each of those costs.
    fn hands(&self, notes: &[ReadNote], on: On, out: &mut Vec<Hold>) {
        let mut frets = [0; MOST];
        for (s, k) in on.iter().enumerate() {
            frets[s] = k.map_or(0, |k| self.fret(s, notes[k as usize].pitch).unwrap_or(0));
        }
        let Some((low, high)) = self.span(notes, &on) else {
            // Nothing but open strings: the hand may be anywhere, though up
            // the neck one of them stands out.
            let cost = |hand| if hand > 4 { 0.4 } else { 0.0 };
            out.extend([1, 3, 5, 7, 9, 12].map(|hand| Hold { on, frets, hand, cost: cost(hand) }));
            return;
        };
        let fingers = self.frets_of(notes, &on).count();
        // One finger lies across the lowest fret, and three are left.
        let barre = self.frets_of(notes, &on).filter(|f| *f > low).count() + 1;
        let open = (on.iter().zip(&frets)).filter(|(k, f)| k.is_some() && **f == 0).count();
        // Frets get narrower up the neck, and the hand reaches over more.
        let wide = (high - low) as f32 * 0.5f32.powf(low as f32 / 24.0);
        let mut cost = (wide - 2.9).max(0.0) * 3.0;
        if fingers > 4 {
            cost += if barre > 4 { 12.0 } else { 0.8 };
            // A string inside a barre cannot be an open one.
            cost += 4.0 * open as f32;
        }
        // Up the neck only for a reason, and an open string there stands out.
        cost += 0.06 * high as f32;
        if low > 5 {
            cost += 0.5 * open as f32;
        }
        // What is below every finger is reached by the first, or the hand
        // lies lower and another one takes it.
        for hand in high.saturating_sub(3).clamp(1, low)..=low {
            out.push(Hold { on, frets, hand, cost });
        }
    }
}

/// What [`Neck::place`] works on.
struct Placing<'a> {
    notes: &'a [ReadNote],
    /// The string each of them has to be on. Empty is none of them.
    fixed: &'a [Option<usize>],
    /// How many frets they may be apart.
    reach: u8,
    found: &'a mut Vec<On>,
    tries: usize,
}

/// Which of the notes of a moment is on each string.
type On = [Option<u8>; MOST];

/// How many ways of holding a moment are followed up.
const WAYS: usize = 40;
/// How many are looked at, for a chord nobody can play.
const TRIES: usize = 2000;
/// The most frets a hand is ever asked to span.
const REACH: u8 = 5;

/// One way to hold a moment.
#[derive(Clone, Copy, Debug)]
struct Hold {
    on: On,
    frets: [u8; MOST],
    /// The fret the first finger lies over.
    hand: u8,
    cost: f32,
}

/// The neck after a moment, held the cheapest way that ends like this.
#[derive(Clone, Copy, Debug)]
struct State {
    cost: f32,
    hand: u8,
    /// Until when each string sounds, and the fret that takes.
    rings: [(i64, u8); MOST],
    /// The strings last played, by the middle of them.
    at: f32,
}

impl Default for State {
    fn default() -> Self {
        Self { cost: 0.0, hand: 0, rings: [(i64::MIN, 0); MOST], at: 0.0 }
    }
}

impl State {
    /// What it costs to hold this next.
    fn to(&self, hold: &Hold, at: i64) -> f32 {
        let mut cost = 0.0;
        // Where a piece begins is no move.
        if self.hand > 0 && hold.hand != self.hand {
            cost += 0.6 + 0.35 * hold.hand.abs_diff(self.hand) as f32;
        }
        for (s, (until, fret)) in self.rings.iter().enumerate() {
            if *until <= at {
                continue;
            }
            // A string has one note at a time, and a fret one finger on it.
            let away = *fret > 0 && !(hold.hand..hold.hand + 4).contains(fret);
            if hold.on[s].is_some() || away {
                cost += 1.5;
            }
        }
        if self.hand > 0 {
            cost += 0.03 * (middle(&hold.on) - self.at).abs();
        }
        cost
    }

    fn after(&self, hold: &Hold, cost: f32, notes: &[ReadNote]) -> Self {
        let mut next = Self { cost, hand: hold.hand, at: middle(&hold.on), ..*self };
        for (s, k) in hold.on.iter().enumerate() {
            if let Some(n) = k.and_then(|k| notes.get(k as usize)) {
                next.rings[s] = (n.end, hold.frets[s]);
            }
        }
        next
    }
}

fn middle(on: &On) -> f32 {
    let on = || on.iter().enumerate().filter(|(_, k)| k.is_some());
    on().map(|(s, _)| s as f32).sum::<f32>() / on().count().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn neck(open: &[i16]) -> Neck {
        Neck::new(open.iter().copied(), 0, 24)
    }

    fn guitar() -> Neck {
        neck(&[40, 45, 50, 55, 59, 64])
    }

    fn notes(moments: &[&[u8]], each: i64, len: i64) -> Vec<ReadNote> {
        let mut out = Vec::new();
        for (i, m) in moments.iter().enumerate() {
            for pitch in *m {
                out.push(ReadNote {
                    id: NoteRef { clip: 1, note: out.len() as u64 },
                    pitch: *pitch,
                    at: i as i64 * each,
                    end: i as i64 * each + len,
                    name: Default::default(),
                    grace: false,
                    short: false,
                    accent: false,
                    lower: false,
                });
            }
        }
        out
    }

    /// What is written, moment by moment, as guitarists write a chord: each
    /// string from the lowest, `x` for one that is silent.
    fn tab(neck: &Neck, moments: &[&[u8]], len: i64) -> Vec<String> {
        let notes = notes(moments, 960, len);
        let at = neck.finger(&notes, &BTreeMap::new());
        (0..moments.len() as i64)
            .map(|i| {
                let mut line = vec!["x".to_string(); neck.strings()];
                for n in notes.iter().filter(|n| n.at == i * 960) {
                    if let Some(p) = at.get(&n.id) {
                        line[p.string as usize] = p.fret.to_string();
                        assert_eq!(neck.open[p.string as usize] + p.fret as i16, n.pitch as i16);
                    }
                }
                line.join(" ")
            })
            .collect()
    }

    #[test]
    fn the_first_chords_of_a_guitar_are_where_everybody_plays_them() {
        for (keys, want) in [
            (&[43, 47, 50, 55, 59, 67][..], "3 2 0 0 0 3"),
            (&[48, 52, 55, 60, 64], "x 3 2 0 1 0"),
            (&[40, 47, 52, 56, 59, 64], "0 2 2 1 0 0"),
            (&[45, 52, 57, 60, 64], "x 0 2 2 1 0"),
            (&[50, 57, 62, 66], "x x 0 2 3 2"),
            (&[41, 48, 53, 57, 60, 65], "1 3 3 2 1 1"),
            (&[47, 54, 59, 62, 66], "x 2 4 4 3 2"),
            (&[40, 47, 52], "0 2 2 x x x"),
        ] {
            assert_eq!(tab(&guitar(), &[keys], 960), [want]);
        }
    }

    #[test]
    fn a_scale_stays_in_one_place_and_a_line_up_the_neck_goes_there() {
        let scale: Vec<[u8; 1]> = [48, 50, 52, 53, 55, 57, 59, 60].map(|p| [p]).to_vec();
        let scale: Vec<&[u8]> = scale.iter().map(|p| &p[..]).collect();
        assert_eq!(
            tab(&guitar(), &scale, 960),
            [
                "x 3 x x x x", "x x 0 x x x", "x x 2 x x x", "x x 3 x x x", "x x x 0 x x",
                "x x x 2 x x", "x x x x 0 x", "x x x x 1 x",
            ]
        );
        // A minor pentatonic in its usual box at the fifth fret.
        let lead: Vec<[u8; 1]> = [72, 69, 67, 64, 69, 72, 74, 72].map(|p| [p]).to_vec();
        let lead: Vec<&[u8]> = lead.iter().map(|p| &p[..]).collect();
        let n = notes(&lead, 960, 960);
        let at = guitar().finger(&n, &BTreeMap::new());
        let frets: Vec<u8> = n.iter().map(|n| at[&n.id].fret).collect();
        let held = || frets.iter().filter(|f| **f > 0);
        assert!(held().max().unwrap() - held().min().unwrap() <= 5, "{frets:?}");
    }

    #[test]
    fn what_rings_on_keeps_its_string() {
        // A C chord one string after another, all of it left to sound.
        let broken: [&[u8]; 5] = [&[48], &[52], &[55], &[60], &[64]];
        assert_eq!(
            tab(&guitar(), &broken, 960 * 8),
            ["x 3 x x x x", "x x 2 x x x", "x x x 0 x x", "x x x x 1 x", "x x x x x 0"]
        );
    }

    #[test]
    fn a_capo_moves_the_nought() {
        let n = notes(&[&[45, 49, 52, 57, 61, 69]], 960, 960);
        let neck = Tab::of(&[40, 45, 50, 55, 59, 64], 2).neck().unwrap();
        let at = neck.finger(&n, &BTreeMap::new());
        assert_eq!(n.iter().map(|n| at[&n.id].fret).collect::<Vec<_>>(), [3, 2, 0, 0, 0, 3]);
        assert_eq!((0..6).map(|s| neck.name(s)).collect::<Vec<_>>(), ["E", "A", "D", "G", "B", "E"]);
    }

    #[test]
    fn a_note_put_on_a_string_stays_there_and_the_others_make_room() {
        let n = notes(&[&[48, 52, 55, 60, 64], &[64]], 960, 960);
        let (e, c) = (n[4].id, n[3].id);
        let place = |string, fret| Some(Place { string, fret });
        let at = |chosen: &[(NoteRef, u8)]| guitar().finger(&n, &chosen.iter().copied().collect());
        assert_eq!(at(&[]).get(&e).copied(), place(5, 0));
        let moved = at(&[(e, 4)]);
        assert_eq!(moved.get(&e).copied(), place(4, 5));
        assert_eq!(moved.get(&c).copied(), place(3, 5), "not where the other went");
        assert_eq!(moved.len(), n.len());
        // A stretch is what was asked for, a string without the note is not, and
        // two notes cannot have one string.
        assert_eq!(at(&[(e, 2)]).get(&e).copied(), place(2, 14));
        assert_eq!(at(&[(e, 9)]), at(&[]));
        assert_eq!(at(&[(e, 4), (c, 4)]).len(), n.len());
    }

    #[test]
    fn what_no_hand_can_hold_loses_notes_and_not_the_rest() {
        let many: Vec<u8> = (40..76).step_by(3).collect();
        let n = notes(&[&[20], &many, &[64], &[30, 64], &[40, 41]], 960, 960);
        let at = guitar().finger(&n, &BTreeMap::new());
        let played = |i: i64| n.iter().filter(|n| n.at == i * 960 && at.contains_key(&n.id)).count();
        assert_eq!([played(0), played(2), played(3)], [0, 1, 1]);
        assert!(played(1) >= 4, "{}", played(1));
        assert!(played(4) >= 1);
        // And strings that do not go up in order are strings all the same.
        let banjo = neck(&[67, 50, 55, 59, 62]);
        assert_eq!(tab(&banjo, &[&[67, 50, 55, 59, 62]], 960), ["0 0 0 0 0"]);
    }

    #[test]
    fn a_part_that_says_nothing_gets_a_guitar_or_a_bass() {
        assert_eq!(Neck::suiting(&mut [52, 60, 64]).strings(), 6);
        assert_eq!(Neck::suiting(&mut [28, 33, 35]).strings(), 4);
        assert_eq!(Neck::suiting(&mut [36, 43, 45, 48, 41]).strings(), 4);
        assert_eq!(Neck::suiting(&mut [38, 50, 57, 62]).name(0), "D");
        assert_eq!(Neck::suiting(&mut [35, 50, 57, 62]).strings(), 7);
        assert_eq!(Neck::suiting(&mut [23, 33, 35]).strings(), 5);
        assert_eq!(Neck::suiting(&mut []).strings(), 6);
    }
}
