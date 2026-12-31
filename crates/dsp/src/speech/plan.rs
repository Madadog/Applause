//! **How a song is laid out in time**: which note is sung on from which, how much
//! earlier than its beat each begins, and how long it has. The synth asks as it
//! plays, and a window that draws the sounds asks for all of them at once
//! ([`Plan::laid`]), so what is drawn is what is sung.

use applause_speech::text::Spelled;
use applause_speech::Phoneme;

use super::params::{Legato, Settings};
use super::script::{Does, Meets, Note};
use super::{people, voice, EARLIEST, LETS_GO, LIVE, TOLD_EARLIEST};
use crate::crowd::Apart;

/// The notes of the song and how the instrument is set.
#[derive(Clone, Copy)]
pub struct Plan<'a> {
    pub notes: &'a [Note],
    pub s: &'a Settings,
    pub sr: f32,
}

/// How a note of the song has to do with the one before it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Joins {
    /// The same voice goes on.
    On,
    /// It lets go of one and begins the other.
    Afresh,
    /// Not at all.
    Not,
}

/// One sound of a note: where it is in the song, in samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    /// Which of [`Laid::sounds`], or none for a breath.
    pub which: Option<usize>,
    pub what: Phoneme,
    pub from: i64,
    pub to: i64,
}

/// A note that is sung, sound by sound.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// When the note begins, in samples, and its key.
    pub at: u64,
    pub pitch: u8,
    pub sounds: Vec<Spelled>,
    /// The one that is held for as long as the note is.
    pub hold: usize,
    /// In order, one end to the next.
    pub cells: Vec<Cell>,
    /// The note that carries it on last, or itself: when it begins, and its key.
    pub last: (u64, u8),
    /// What it takes from the words of the instrument, having nothing written on
    /// it.
    pub word: String,
    /// Whether what comes before the held one is over when the note begins. If
    /// not, it begins there.
    pub before: bool,
    /// How much longer than it is written a sound is, as the instrument and the
    /// note are set.
    pub scale: f32,
}

impl<'a> Plan<'a> {
    /// Seconds a section begins before its time, so that the middle of it is on
    /// it.
    pub fn early(&self) -> f32 {
        let s = &self.s;
        (s.way.as_ref()).map_or(0.0, |w| people::early(&Apart::singers(w.loose), w.many()))
    }

    /// Whether a note goes on from the one before it, as things are set.
    pub fn joins(&self, n: &Note) -> Joins {
        if n.after.is_none() {
            return Joins::Not;
        }
        let set = self.s.legato;
        match (n.how.joins, n.meets) {
            (Some(true), _) => Joins::On,
            (Some(false), Meets::Touch) => Joins::Afresh,
            (Some(false), _) => Joins::Not,
            // What is written as a held vowel is one.
            (None, Meets::Touch) if n.does == Does::Holds => Joins::On,
            (None, Meets::Touch) if set == Legato::Never => Joins::Afresh,
            (None, Meets::Touch) => Joins::On,
            (None, Meets::Over) if set == Legato::Over => Joins::On,
            (None, _) => Joins::Not,
        }
    }

    /// The note that goes on from this one or takes its place, and which of the
    /// two.
    pub fn then(&self, n: &Note) -> Option<(&'a Note, Joins)> {
        let t = &self.notes[n.then? as usize];
        Some((t, self.joins(t))).filter(|(_, j)| *j != Joins::Not)
    }

    /// Whether the voice of a note goes on to another.
    pub fn is_followed(&self, n: &Note) -> bool {
        matches!(self.then(n), Some((_, Joins::On)))
    }

    /// Seconds a note that only holds a vowel moves before its beat.
    pub fn lead(&self, n: &Note) -> f32 {
        let before = n.after.map(|a| &self.notes[a as usize]);
        match before.filter(|_| self.s.glide_ahead && self.joins(n) == Joins::On) {
            Some(b) => {
                let leap = f32::from(n.pitch) - f32::from(b.pitch);
                0.5 * voice::glide(&self.s, &n.how, leap)
            }
            None => 0.0,
        }
    }

    /// Seconds a syllable needs in front of its beat.
    pub fn onset(&self, n: &Note) -> f32 {
        let before = match &n.does {
            Does::Sings(s) => s.onset() * self.s.consonants * n.how.consonants,
            Does::Holds => self.lead(n),
            Does::Nothing => return 0.0,
        };
        // Somebody who says how long they are is given more of the note before.
        let told = matches!(&n.does, Does::Sings(s) if s.is_told());
        let (mut most, share) = match told {
            true => (TOLD_EARLIEST, 0.85),
            false => (EARLIEST, 0.45),
        };
        let before_it = n.after.filter(|_| self.joins(n) != Joins::Not);
        if let Some(a) = before_it.map(|a| &self.notes[a as usize]) {
            // Not all of the note before.
            most = most.min(share * (n.at - a.at) as f32 / self.sr);
        }
        (before + self.early()).min(most)
    }

    /// Seconds until a note of the song has to be done with its vowel and what
    /// comes after it, if it has to be: not when the next one carries it on.
    pub fn lasts(&self, n: &Note) -> Option<f32> {
        let written = (n.samples > 0).then(|| n.samples as f32 / self.sr);
        let until = |t: &Note| (t.at - n.at) as f32 / self.sr - self.onset(t);
        match self.then(n) {
            Some((t, Joins::On)) if t.does == Does::Holds => None,
            Some((t, Joins::On)) => Some(until(t)),
            // Done a moment before the other begins.
            Some((t, _)) => {
                let all = until(t) - LETS_GO;
                // And with its ringing on, if it is one that does.
                let rings = matches!(&n.does, Does::Sings(s) if s.hold + 1 == s.phones.len());
                let tail = if rings { self.s.release } else { 0.0 };
                Some((all - tail.min(0.4 * all)).min(written?).max(0.02))
            }
            None => written,
        }
    }

    /// The note that follows one, and how many seconds after it that begins.
    pub fn next(&self, n: &Note) -> Option<(f32, u8)> {
        let (t, _) = self.then(n).filter(|(_, j)| *j == Joins::On)?;
        Some(((t.at - n.at) as f32 / self.sr - self.onset(t), t.pitch))
    }

    /// Seconds there are for the consonants of a note nobody began beforehand.
    pub fn on_the_beat(&self, n: &Note) -> f32 {
        match &n.does {
            // Set to begin on the beat, they are as long as was said.
            Does::Sings(s) if !self.s.early && s.is_told() => {
                let long = s.onset() * self.s.consonants * n.how.consonants;
                long.clamp(LIVE, TOLD_EARLIEST)
            }
            _ => LIVE,
        }
    }

    /// Every note that is sung, with its sounds where the voice will have them.
    pub fn laid(&self) -> Vec<Laid> {
        self.notes.iter().filter_map(|n| self.lay(n)).collect()
    }

    fn lay(&self, n: &Note) -> Option<Laid> {
        let Does::Sings(s) = &n.does else { return None };
        let scale = self.s.consonants * n.how.consonants;
        let room = match self.s.early {
            true => {
                let room = self.onset(n);
                room - self.early().min(room - LIVE.min(room))
            }
            false => self.on_the_beat(n),
        };
        let squeeze = scale.min(room / s.onset().max(1e-3)).max(0.05);
        let samples = |seconds: f32| (seconds * self.sr) as i64;
        let long: Vec<i64> = (s.phones.iter().enumerate())
            .map(|(k, p)| match k < s.hold {
                true => samples((p.long * squeeze).max(0.004)),
                false => samples(p.long * scale),
            })
            .collect();
        let onset: i64 = long[..s.hold].iter().sum();
        let coda: i64 = long[s.hold + 1..].iter().sum();

        // To the end of the last note that carries it on.
        let mut last = n;
        while let Some((t, Joins::On)) = self.then(last).filter(|(t, _)| t.does == Does::Holds) {
            last = t;
        }
        let end = last.at as i64 + samples(self.lasts(last).unwrap_or(0.3));
        let begins = n.at as i64 - if self.s.early { onset } else { 0 };
        let held_to = (end - coda).max(begins + onset);

        let breath = s.phones.len() - s.sounds.len();
        let mut at = begins;
        let cells = (s.phones.iter().zip(&long).enumerate())
            .map(|(k, (p, long))| {
                let from = at;
                at = match k == s.hold {
                    true => held_to,
                    false => at + long,
                };
                Cell {
                    which: k.checked_sub(breath),
                    what: p.what,
                    from,
                    to: at,
                }
            })
            .collect();
        Some(Laid {
            at: n.at,
            pitch: n.pitch,
            sounds: s.sounds.clone(),
            hold: s.hold - breath,
            cells,
            last: (last.at, last.pitch),
            word: s.mark.clone(),
            before: self.s.early,
            scale,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::params::{param as p, Values};
    use super::super::script::{syllables, Score};
    use super::*;
    use applause_plugin::Foretold;

    const SR: f32 = 1000.0;

    /// Notes of a second each, one after another, with these written on them.
    fn laid(marks: &[&str], params: &[(u32, f32)]) -> Vec<Laid> {
        let one = |(k, mark): (usize, &&str)| Foretold {
            at: 1000 * (k as u64 + 1),
            pitch: 60 + k as u8,
            samples: 1000,
            mark: mark.to_string(),
            slurred: false,
        };
        let told: Vec<Foretold> = marks.iter().enumerate().map(one).collect();
        let score = Score::new(&told, &syllables("la"), SR);
        let mut v = Values::default();
        for (id, x) in params {
            v.set(*id, *x);
        }
        let s = Settings::read(&v, 120.0);
        let notes = &score.notes;
        Plan {
            notes,
            s: &s,
            sr: SR,
        }
        .laid()
    }

    fn cells(l: &Laid) -> Vec<(&'static str, i64, i64)> {
        l.cells
            .iter()
            .map(|c| (c.what.name(), c.from, c.to))
            .collect()
    }

    #[test]
    fn consonants_are_before_the_beat_and_the_vowel_gives_way() {
        let l = laid(&["s[S=200 AA1 T=100]", "-", "n[N=150 IY1]"], &[]);
        // Held through the second note, until the third needs its time.
        assert_eq!(
            cells(&l[0]),
            [("S", 800, 1000), ("AA", 1000, 2750), ("T", 2750, 2850)]
        );
        assert_eq!(l[1].cells[0].from, 2850);
        assert_eq!((l[0].hold, l[0].scale), (1, 1.0));
        assert_eq!((l[0].last, l[1].last), ((2000, 61), (3000, 62)));
        // As the instrument is set, and on the beat if that is how.
        let l = laid(
            &["s[S=200 AA1]"],
            &[(p::CONSONANTS, 150.0), (p::EARLY, 0.0)],
        );
        assert_eq!(cells(&l[0])[0], ("S", 1000, 1300));
    }

    #[test]
    fn a_breath_is_none_of_the_sounds() {
        let l = laid(&["la /breath", ""], &[]);
        let which: Vec<_> = l[0].cells.iter().map(|c| c.which).collect();
        assert_eq!(which, [None, Some(0), Some(1)]);
        assert_eq!((l[0].hold, l[0].sounds.len()), (1, 2));
        assert_eq!(l[1].sounds.len(), 2, "one of the words of the instrument");
        assert_eq!((&*l[0].word, &*l[1].word), ("", "la"));
    }

    #[test]
    fn a_consonant_that_was_told_may_take_most_of_the_note_before() {
        let usual = laid(&["la", "s[S AA1]"], &[]);
        let long = laid(&["la", "s[S=700 AA1]"], &[]);
        let wide = |l: &[Laid]| l[1].cells[0].to - l[1].cells[0].from;
        assert!(wide(&usual) < 200 && wide(&long) == 700);
        let most = laid(&["la", "s[S=1000 AA1]"], &[]);
        assert_eq!(wide(&most), 850);
    }
}
