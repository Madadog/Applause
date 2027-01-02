//! **How loud, and how joined**: dynamics, hairpins, accents and slurs, read from how
//! hard the notes are struck and which are one phrase.
//!
//! What is read has to be steady to be of use: a player is told *piano* once, and not
//! at every note that came out a little softer. So the levels are the ones that fit
//! the notes best with as few changes as can be, and a change is made for something
//! that lasts or is far off. A note that has exactly the strength of a level had it
//! given, and counts for more: what somebody writes is there as soon as it is written.

use std::collections::BTreeSet;

use super::NoteRef;

/// How loud, from *ppp* to *fff*.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Level {
    Ppp,
    Pp,
    P,
    Mp,
    Mf,
    F,
    Ff,
    Fff,
}

impl Level {
    pub const ALL: [Level; 8] =
        [Level::Ppp, Level::Pp, Level::P, Level::Mp, Level::Mf, Level::F, Level::Ff, Level::Fff];

    /// How hard a note of this level is struck, `[0, 1]`: the MIDI velocities that
    /// notation programs write.
    pub fn velocity(self) -> f32 {
        [16.0, 33.0, 49.0, 64.0, 80.0, 96.0, 112.0, 126.0][self as usize] / 127.0
    }

    pub fn name(self) -> &'static str {
        ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff"][self as usize]
    }

    /// Its sign in the music font, and about how far that reaches to either side of
    /// where it is put, in staff spaces.
    pub fn sign(self) -> (char, f32, f32) {
        match self {
            Level::Ppp => ('\u{E52A}', -0.37, 4.29),
            Level::Pp => ('\u{E52B}', -0.33, 2.91),
            Level::P => ('\u{E520}', -0.36, 1.46),
            Level::Mp => ('\u{E52C}', -0.08, 3.3),
            Level::Mf => ('\u{E52D}', -0.08, 3.27),
            Level::F => ('\u{E522}', -0.56, 1.46),
            Level::Ff => ('\u{E52F}', -0.54, 2.44),
            Level::Fff => ('\u{E530}', -0.62, 3.32),
        }
    }

    pub fn nearest(velocity: f32) -> Level {
        let far = |l: &Level| (l.velocity() - velocity).abs();
        Level::ALL.into_iter().min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(Level::Mf)
    }
}

/// A note, as far as this goes: when it is written, in order of that.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Touch {
    pub id: NoteRef,
    pub at: i64,
    pub velocity: f32,
    pub phrase: Option<u64>,
}

/// Louder or softer all the way from one note to another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hairpin {
    pub from: i64,
    pub to: i64,
    pub louder: bool,
}

/// From the first note of a phrase to its last.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Slur {
    pub notes: Vec<NoteRef>,
    pub from: i64,
    pub to: i64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Signs {
    /// From when on, and how loud.
    pub levels: Vec<(i64, Level)>,
    pub hairpins: Vec<Hairpin>,
    pub accents: BTreeSet<NoteRef>,
    pub slurs: Vec<Slur>,
}

/// What a note is struck with that nobody has said anything of: a part that has only
/// these has nothing written under it.
const PLAIN: f32 = 0.8;
/// From one level to the next.
const STEP: f32 = 0.126;
/// What a change of level costs, against a note that is one level off.
const CHANGE: f32 = 1.5;
/// How much harder than those around it a note with an accent is struck.
pub const ACCENT: f32 = 0.2;

/// Read the signs of a part.
pub fn read(notes: &[Touch]) -> Signs {
    let mut out = Signs { slurs: slurs(notes), ..Signs::default() };
    // One strength to a moment: the loudest note of it.
    let mut hits: Vec<(i64, f32, NoteRef)> = Vec::new();
    for n in notes {
        match hits.last_mut().filter(|h| h.0 == n.at) {
            Some(h) if n.velocity > h.1 => *h = (n.at, n.velocity, n.id),
            Some(_) => {}
            None => hits.push((n.at, n.velocity, n.id)),
        }
    }
    if hits.is_empty() {
        return out;
    }
    let pins = hairpins(&hits);
    let inside = |i: usize| pins.iter().any(|(a, b)| *a < i && i < *b);
    let ends = |i: usize| pins.iter().any(|(a, b)| *a == i || i == *b);
    let levels = levels(&hits, &inside, &ends);

    let plain = hits.iter().all(|h| (h.1 - PLAIN).abs() < 0.005);
    let mut last = None;
    for (i, level) in levels.iter().enumerate() {
        // Where a hairpin leads to another level, that is where it ends.
        if !plain && !inside(i) && last != Some(*level) {
            out.levels.push((hits[i].0, *level));
            last = Some(*level);
        }
    }
    for i in 0..hits.len() {
        let near = (i.saturating_sub(2)..(i + 3).min(hits.len())).filter(|k| *k != i);
        let same = near.clone().all(|k| levels[k] == levels[i]);
        let (sum, n) = near.fold((0.0, 0), |(s, n), k| (s + hits[k].1, n + 1));
        let over = n > 1 && hits[i].1 - sum / n as f32 > ACCENT * 0.8;
        if (over && same || stressed(hits[i].1, levels[i])) && !inside(i) && !ends(i) {
            out.accents.insert(hits[i].2);
        }
    }
    out.hairpins = (pins.iter())
        .map(|(a, b)| Hairpin { from: hits[*a].0, to: hits[*b].0, louder: hits[*b].1 > hits[*a].1 })
        .collect();
    out
}

/// Whether a note is struck exactly as hard as one of this level with an accent: one
/// it was given, also where several have one in a row.
fn stressed(velocity: f32, l: Level) -> bool {
    let is = |base: f32| ((base + ACCENT).min(1.0) - velocity).abs() < 1e-4;
    is(l.velocity()) || l == Level::nearest(PLAIN) && is(PLAIN)
}

/// The level of every moment: the ones nearest to what is struck, with as few changes
/// as can be.
fn levels(hits: &[(i64, f32, NoteRef)], inside: &dyn Fn(usize) -> bool, ends: &dyn Fn(usize) -> bool) -> Vec<Level> {
    let cost = |i: usize, l: Level| {
        if inside(i) {
            return 0.0;
        }
        if stressed(hits[i].1, l) {
            return 0.0;
        }
        let off = (hits[i].1 - l.velocity()).abs() / STEP;
        let given = Level::ALL.iter().any(|l| (l.velocity() - hits[i].1).abs() < 1e-4);
        (off * off).min(4.0) * if given || ends(i) { 4.0 } else { 1.0 }
    };
    let mut sum = Level::ALL.map(|l| cost(0, l));
    let mut from: Vec<[usize; 8]> = vec![[0; 8]];
    for i in 1..hits.len() {
        let best = (0..8).min_by(|a, b| sum[*a].total_cmp(&sum[*b])).unwrap_or(0);
        let mut row = [0; 8];
        let was = sum;
        for (k, l) in Level::ALL.into_iter().enumerate() {
            let stays = was[k] <= was[best] + CHANGE;
            row[k] = if stays { k } else { best };
            sum[k] = was[k].min(was[best] + CHANGE) + cost(i, l);
        }
        from.push(row);
    }
    let mut k = (0..8).min_by(|a, b| sum[*a].total_cmp(&sum[*b])).unwrap_or(0);
    let mut out = vec![Level::Mf; hits.len()];
    for i in (0..hits.len()).rev() {
        out[i] = Level::ALL[k];
        k = from[i][k];
    }
    out
}

/// Where it gets louder or softer evenly over four notes or more, by a level at least:
/// the first and the last of each.
fn hairpins(hits: &[(i64, f32, NoteRef)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 3 < hits.len() {
        let side = (hits[i + 1].1 - hits[i].1).signum();
        let mut j = i;
        while j + 1 < hits.len() && (hits[j + 1].1 - hits[j].1) * side > 0.002 {
            j += 1;
        }
        let even = |j: usize| {
            let whole = hits[j].1 - hits[i].1;
            let long = (hits[j].0 - hits[i].0).max(1) as f32;
            let off = |k: usize| hits[k].1 - hits[i].1 - whole * (hits[k].0 - hits[i].0) as f32 / long;
            whole.abs() > STEP * 0.95 && (i..=j).all(|k| off(k).abs() < whole.abs() * 0.15)
        };
        // What it leads to may be a step louder still, and is not part of it.
        match (i + 3..=j).rev().take(3).find(|j| even(*j)) {
            Some(j) => {
                out.push((i, j));
                i = j;
            }
            None => i += 1,
        }
    }
    out
}

fn slurs(notes: &[Touch]) -> Vec<Slur> {
    let mut out: Vec<(u64, Slur)> = Vec::new();
    for n in notes {
        let Some(phrase) = n.phrase else { continue };
        match out.iter_mut().rev().find(|(p, _)| *p == phrase) {
            Some((_, s)) => {
                s.notes.push(n.id);
                s.to = n.at;
            }
            None => out.push((phrase, Slur { notes: vec![n.id], from: n.at, to: n.at })),
        }
    }
    out.into_iter().map(|(_, s)| s).filter(|s| s.to > s.from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note every quarter, struck like this.
    fn touches(v: &[f32]) -> Vec<Touch> {
        let of = |(i, v): (usize, &f32)| Touch {
            id: NoteRef { clip: 1, note: i as u64 },
            at: i as i64 * 960,
            velocity: *v,
            phrase: None,
        };
        v.iter().enumerate().map(of).collect()
    }

    fn said(v: &[f32]) -> Vec<(i64, &'static str)> {
        read(&touches(v)).levels.iter().map(|(at, l)| (at / 960, l.name())).collect()
    }

    #[test]
    fn nothing_is_said_of_notes_nobody_said_anything_of() {
        assert_eq!(read(&touches(&[PLAIN; 9])), Signs::default());
        assert_eq!(read(&[]), Signs::default());
    }

    #[test]
    fn what_is_written_is_there_even_for_one_note() {
        let (p, mp, f) = (Level::P.velocity(), Level::Mp.velocity(), Level::F.velocity());
        assert_eq!(said(&[mp, mp, mp, p, mp, mp]), [(0, "mp"), (3, "p"), (4, "mp")]);
        assert_eq!(said(&[p, p, f, f, f]), [(0, "p"), (2, "f")]);
        assert_eq!(said(&[p; 3]), [(0, "p")]);
    }

    #[test]
    fn loose_playing_has_one_level_and_a_loud_note_an_accent() {
        // Round 0.6, a tenth to either side.
        let loose = [0.55, 0.66, 0.6, 0.52, 0.68, 0.61, 0.57, 0.65, 0.53, 0.62];
        assert_eq!(said(&loose), [(0, "mf")]);
        let mut one = loose;
        one[5] = 0.84;
        let signs = read(&touches(&one));
        assert_eq!(signs.levels.len(), 1);
        assert_eq!(signs.accents.iter().map(|n| n.note).collect::<Vec<_>>(), [5]);
    }

    #[test]
    fn accents_that_were_given_are_accents_also_side_by_side() {
        for base in [PLAIN, Level::P.velocity()] {
            let mut v = [base; 8];
            (0..3).for_each(|i| v[i] += ACCENT);
            let signs = read(&touches(&v));
            assert_eq!(signs.levels.len(), 1, "{:?}", signs.levels);
            assert_eq!(signs.accents.iter().map(|n| n.note).collect::<Vec<_>>(), [0, 1, 2]);
        }
    }

    #[test]
    fn a_ramp_is_a_hairpin_between_two_levels() {
        let (p, f) = (Level::P.velocity(), Level::F.velocity());
        let mut v = vec![p; 2];
        v.extend((1..=5).map(|i| p + (f - p) * i as f32 / 5.0));
        v.extend([f; 3]);
        let signs = read(&touches(&v));
        assert_eq!(signs.hairpins, [Hairpin { from: 960, to: 6 * 960, louder: true }]);
        assert_eq!(said(&v), [(0, "p"), (6, "f")]);
        assert!(signs.accents.is_empty());
        // The same with what it leads to louder by a step.
        v[7] = Level::Fff.velocity();
        assert_eq!(read(&touches(&v)).hairpins, [Hairpin { from: 960, to: 6 * 960, louder: true }]);
        v[7] = f;
        v.reverse();
        assert!(!read(&touches(&v)).hairpins[0].louder);
    }

    #[test]
    fn a_phrase_has_a_slur_and_a_note_alone_has_none() {
        let mut t = touches(&[PLAIN; 6]);
        (1..4).for_each(|i| t[i].phrase = Some(7));
        t[5].phrase = Some(8);
        let slurs = read(&t).slurs;
        assert_eq!(slurs.len(), 1);
        assert_eq!((slurs[0].from, slurs[0].to, slurs[0].notes.len()), (960, 3 * 960, 3));
    }
}
