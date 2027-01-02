//! One part of a score: a track's notes, read once and written out a bar at a
//! time, when somebody looks at that bar.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::clef::{self, Clef, Setting};
use super::engrave::{shape, Shaped};
use super::kit::{self, KitMap};
use super::metre::{bar_at, Bar, WHOLE};
use super::read::{self, Ask, Played, ReadNote, Reading, Swing};
use super::spell::signed;
use super::tab::{Neck, Place};
use super::write::{write, Contents};
use super::NoteRef;
use crate::theory::ChordSpan;

/// How a part is to be read and set.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub setting: Setting,
    /// The fastest note to write: 3 an eighth, 4 a sixteenth, 5 a
    /// thirty-second.
    pub finest: u8,
    pub swing: Option<Swing>,
    /// What a drum part's numbers mean. A part without one is pitched.
    pub kit: Option<Arc<KitMap>>,
    /// What it is fingered on, to be written as tablature too.
    pub neck: Option<Neck>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            setting: Setting::Auto,
            finest: 5,
            swing: None,
            kit: None,
            neck: None,
        }
    }
}

/// A bar once written: from what, and what came of it.
type Kept = Option<(u32, Contents, Arc<Shaped>)>;

#[derive(Clone, Debug, Default)]
pub struct Part {
    clefs: Vec<Clef>,
    reading: Reading,
    kit: Option<Arc<KitMap>>,
    neck: Option<Neck>,
    places: BTreeMap<NoteRef, Place>,
    /// The first note written in each bar, and after the last bar the end.
    first: Vec<u32>,
    /// Notes sounding on into a bar from an earlier one: which bar, which note.
    held: Vec<(u32, u32)>,
    /// Lowest and highest place of any note on each staff.
    range: Vec<(i16, i16)>,
    /// How many times it has been read.
    reads: u32,
    kept: Vec<Vec<Kept>>,
    /// How many bars have been written out, ever: what a test counts.
    pub written: usize,
}

impl Part {
    /// Read the part again from its notes, which are in order. Bars that come
    /// out as they were keep what was made of them.
    pub fn read(&mut self, notes: &[Played], bars: &[Bar], chords: &[ChordSpan], how: &Options) {
        self.reads += 1;
        let drums = how.kit.is_some() || how.setting == Setting::One(Clef::Percussion);
        self.kit = match drums {
            true => Some(
                how.kit
                    .clone()
                    .unwrap_or_else(|| kit::general_midi().into()),
            ),
            false => None,
        };
        self.reading = read::read(
            notes,
            &Ask {
                bars,
                chords,
                swing: how.swing,
                finest: how.finest,
                drums,
            },
        );
        let read = &mut self.reading.notes;
        self.clefs = match drums {
            true => vec![Clef::Percussion],
            false => clef::clefs(
                how.setting,
                &mut read.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            ),
        };
        if self.clefs.len() == 2 {
            clef::hands(read, |n| bar_at(bars, n.at), bars.len());
        }
        self.neck = how.neck.filter(|_| !drums);
        self.places = (self.neck.as_ref())
            .map(|neck| {
                let chosen = notes.iter().filter_map(|n| Some((n.id, n.string?))).collect();
                neck.finger(&self.reading.notes, &chosen)
            })
            .unwrap_or_default();
        self.index(bars);
        self.kept.resize(self.clefs.len(), Vec::new());
        for staff in &mut self.kept {
            staff.resize(bars.len(), None);
        }
    }

    /// Give these notes an accent, and no others. Until it is read again.
    pub fn accent(&mut self, notes: &std::collections::BTreeSet<NoteRef>) {
        for n in &mut self.reading.notes {
            n.accent = notes.contains(&n.id);
        }
    }

    fn index(&mut self, bars: &[Bar]) {
        let notes = &self.reading.notes;
        self.first.clear();
        self.held.clear();
        self.range = vec![(4, 4); self.clefs.len()];
        let mut i = 0;
        for (b, bar) in bars.iter().enumerate() {
            self.first.push(i as u32);
            // Past the last bar line there is nowhere to write it.
            while i < notes.len() && (notes[i].at < bar.end()) {
                let n = &notes[i];
                let mut later = b + 1;
                while bars.get(later).is_some_and(|x| x.at < n.end) {
                    self.held.push((later as u32, i as u32));
                    later += 1;
                }
                let staff = self.staff_of(n);
                let pos = match &self.kit {
                    Some(k) => kit::place(k[n.pitch as usize & 127]).pos,
                    None => self.clefs[staff].pos(n.name.step),
                };
                let r = &mut self.range[staff];
                *r = (r.0.min(pos), r.1.max(pos));
                i += 1;
            }
        }
        self.first.push(i as u32);
        self.held.sort_unstable();
    }

    fn staff_of(&self, n: &ReadNote) -> usize {
        (n.lower && self.clefs.len() == 2) as usize
    }

    /// One clef for each staff, top to bottom.
    pub fn clefs(&self) -> &[Clef] {
        &self.clefs
    }

    pub fn is_drums(&self) -> bool {
        self.kit.is_some()
    }

    /// What it is written as tablature for, if it is.
    pub fn neck(&self) -> Option<&Neck> {
        self.neck.as_ref()
    }

    /// Where a note is played on that neck. `None` is off it.
    pub fn place(&self, id: NoteRef) -> Option<Place> {
        self.places.get(&id).copied()
    }

    /// How far a staff's notes go below and above it, as places on it.
    pub fn range(&self, staff: usize) -> (i16, i16) {
        self.range.get(staff).copied().unwrap_or((4, 4))
    }

    /// Whether any beat of it is divided by a number over the beam.
    pub fn has_tuplets(&self) -> bool {
        !self.reading.tuplets.is_empty()
    }

    /// Every note as it is written, in order.
    pub fn notes(&self) -> &[ReadNote] {
        &self.reading.notes
    }

    /// The notes that start in a bar.
    pub fn starting(&self, bar: usize) -> &[ReadNote] {
        let at = |i: usize| self.first.get(i).map_or(0, |n| *n as usize);
        let (from, to) = (at(bar), at(bar + 1));
        &self.reading.notes[from..to.max(from)]
    }

    /// Whether nothing at all sounds in a bar.
    pub fn rests(&self, bar: usize) -> bool {
        let held = self.held.partition_point(|(b, _)| *b < bar as u32);
        let goes_on = self.held.get(held).is_some_and(|(b, _)| *b == bar as u32);
        !goes_on && self.starting(bar).is_empty()
    }

    /// One staff's bar, written out and shaped.
    pub fn bar(&mut self, bar: usize, staff: usize, bars: &[Bar]) -> Arc<Shaped> {
        if let Some(Some((reads, _, s))) = self.kept.get(staff).and_then(|k| k.get(bar)) {
            if *reads == self.reads {
                return s.clone();
            }
        }
        let (Some(b), true) = (bars.get(bar), staff < self.clefs.len()) else {
            return Arc::default();
        };
        let now = self.contents(bar, staff, b, bars);
        let slot = &mut self.kept[staff][bar];
        if let Some((reads, was, s)) = slot {
            if *was == now {
                *reads = self.reads;
                return s.clone();
            }
        }
        self.written += 1;
        let shaped = Arc::new(shape(write(&now, self.kit.as_deref())));
        *slot = Some((self.reads, now, shaped.clone()));
        shaped
    }

    fn contents(&self, bar: usize, staff: usize, b: &Bar, bars: &[Bar]) -> Contents {
        let mine = |n: &&ReadNote| self.staff_of(n) == staff;
        let held = self.held.partition_point(|(x, _)| *x < bar as u32);
        let held = (self.held[held..].iter())
            .take_while(|(x, _)| *x == bar as u32)
            .map(|(_, i)| &self.reading.notes[*i as usize]);
        let notes = held
            .chain(self.starting(bar))
            .filter(mine)
            .copied()
            .collect();
        let t = &self.reading.tuplets;
        let from = t.partition_point(|t| t.at < b.at);
        let to = t.partition_point(|t| t.at < b.end());
        let mut before: Vec<(i16, i8)> = Vec::new();
        if let (Some(last), false) = (bar.checked_sub(1), self.is_drums()) {
            for n in self.starting(last).iter().filter(mine) {
                let (step, alter) = (n.name.step, n.name.alter);
                before.retain(|(s, _)| *s != step);
                if alter != signed(step, bars[last].fifths) {
                    before.push((step, alter));
                }
            }
        }
        Contents {
            at: b.at,
            len: b.len,
            metre: b.metre.clone(),
            fifths: b.fifths,
            clef: self.clefs[staff],
            notes,
            tuplets: t[from..to].to_vec(),
            before,
        }
    }

    /// Where things start in a bar, added to `into`: all that is needed to
    /// guess how wide it will be.
    pub fn starts(&self, bar: usize, b: &Bar, into: &mut Vec<i64>) {
        into.extend(
            (self.starting(bar).iter())
                .filter(|n| !n.grace)
                .map(|n| n.at - b.at),
        );
    }

    /// Where and how long a note is written, as it would be played: what an
    /// edited note is given, so that it is clean from then on.
    pub fn written_time(&self, id: NoteRef, swing: Option<Swing>) -> Option<(i64, i64)> {
        let n = self.reading.notes.iter().find(|n| n.id == id)?;
        let play = |t: i64| swing.map_or(t, |s| s.play(t));
        let end = n.end.max(n.at + WHOLE / 64);
        Some((play(n.at), play(end) - play(n.at)))
    }
}
