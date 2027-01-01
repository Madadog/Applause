//! **What is in key**: the notes that belong somewhere in a song, a pitch
//! brought among them, and a chord built on one.
//!
//! Three things use it, and so it is here and not in any of them: a note
//! drawn or dragged with "in key" on lands on a note that belongs, rows that
//! are folded show only those, and a chord stamped "in the key" is made of
//! them.

use serde::{Deserialize, Serialize};

use applause_model::prefs::Scale;
use applause_time::MusicalTime;

use crate::harmony::{Analysis, Chord, Key, Quality};

/// Some of the twelve notes of the octave: a bit each, C the lowest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tones(pub u16);

impl Tones {
    pub const ALL: Tones = Tones(0x0fff);
    pub const NONE: Tones = Tones(0);

    pub fn of_scale(s: Scale) -> Tones {
        let steps = s.kind.steps().iter();
        Tones(steps.fold(0, |m, i| m | 1 << ((s.root as u16 + *i as u16) % 12)))
    }

    pub fn of_key(k: Key) -> Tones {
        let steps = k.mode.steps().iter();
        Tones(steps.fold(0, |m, i| m | 1 << ((k.tonic.0 as u16 + *i as u16) % 12)))
    }

    pub fn of_chord(c: Chord) -> Tones {
        Tones(c.tones().fold(0, |m, t| m | 1 << (t.0 % 12)))
    }

    /// The notes these pitches are, in any octave.
    pub fn of_pitches(pitches: impl IntoIterator<Item = u8>) -> Tones {
        Tones(pitches.into_iter().fold(0, |m, p| m | 1 << (p % 12)))
    }

    pub fn has(self, pitch: u8) -> bool {
        self.0 & (1 << (pitch % 12)) != 0
    }

    pub fn count(self) -> i32 {
        (self.0 & Self::ALL.0).count_ones() as i32
    }

    pub fn is_empty(self) -> bool {
        self.count() == 0
    }

    pub fn with(self, other: Tones) -> Tones {
        Tones(self.0 | other.0)
    }

    /// How many of these there are below `pitch`, counting from the bottom of
    /// the keyboard: where a pitch stands among them.
    pub fn rank(self, pitch: i32) -> i32 {
        let below = (1u16 << pitch.rem_euclid(12)) - 1;
        pitch.div_euclid(12) * self.count() + (self.0 & below).count_ones() as i32
    }

    /// The pitch that stands at `rank` among them: the inverse of
    /// [`rank`](Self::rank) for a pitch that is one of them. `None` off either
    /// end of the keyboard, or of nothing.
    pub fn at_rank(self, rank: i32) -> Option<u8> {
        let n = self.count();
        if n == 0 {
            return None;
        }
        let (octave, mut nth) = (rank.div_euclid(n), rank.rem_euclid(n));
        let class = (0..12).find(|c| {
            let on = self.0 & (1 << c) != 0;
            if on && nth == 0 {
                return true;
            }
            nth -= on as i32;
            false
        })?;
        u8::try_from(octave * 12 + class).ok().filter(|p| *p <= 127)
    }

    /// The one of these nearest `pitch`. Of two as near, the upper if `lean`
    /// is positive and the lower otherwise, so a pitch on its way up goes on
    /// up. A pitch with none of them in reach stays where it is.
    pub fn nearest(self, pitch: u8, lean: i32) -> u8 {
        if self.has(pitch) || self.is_empty() {
            return pitch;
        }
        let rank = self.rank(pitch as i32);
        let (below, above) = (self.at_rank(rank - 1), self.at_rank(rank));
        match (below, above) {
            (Some(b), Some(a)) => {
                let (down, up) = (pitch - b, a - pitch);
                match up < down || (up == down && lean > 0) {
                    true => a,
                    false => b,
                }
            }
            (Some(p), None) | (None, Some(p)) => p,
            (None, None) => pitch,
        }
    }

    /// `n` of these up from `pitch`, or down. A pitch that is not one of them
    /// goes to the next one that way for its first step. It stops at the last
    /// of them on the keyboard.
    pub fn step(self, pitch: u8, n: i32) -> u8 {
        if n == 0 || self.is_empty() {
            return pitch;
        }
        let rank = self.rank(pitch as i32);
        let from = match (self.has(pitch), n > 0) {
            (true, _) | (false, false) => rank,
            (false, true) => rank - 1,
        };
        let top = self.rank(128) - 1;
        let to = (from + n).clamp(0, top.max(0));
        self.at_rank(to).unwrap_or(pitch)
    }
}

/// Where the notes that belong are known from: one scale set for the whole
/// song, or else the song as it was read.
#[derive(Clone, Copy, Default)]
pub struct Ground<'a> {
    pub scale: Option<Scale>,
    pub heard: Option<&'a Analysis>,
}

impl Ground<'_> {
    /// The key the song is in at `at`, where it has been read: the one in
    /// force, or past the end of the music the last one, since what is
    /// written next most likely goes on in it.
    pub fn key_at(&self, at: MusicalTime) -> Option<Key> {
        let heard = self.heard?;
        let k = (heard.key_at(at))
            .or_else(|| heard.keys.iter().rev().find(|k| k.at <= at))
            .or_else(|| heard.keys.first())?;
        Some(k.key)
    }

    /// The chord sounding at `at`, where the song has one.
    pub fn chord_at(&self, at: MusicalTime) -> Option<Chord> {
        self.heard?.chord_at(at).map(|c| c.chord)
    }

    /// The notes of the key at `at`: the scale that was set, or the song's.
    /// `None` where neither is known, and then every note belongs.
    pub fn key(&self, at: MusicalTime) -> Option<Tones> {
        match self.scale {
            Some(s) => Some(Tones::of_scale(s)),
            None => self.key_at(at).map(Tones::of_key),
        }
    }

    /// The notes of the chord at `at`, or of the key where there is no chord.
    pub fn chord(&self, at: MusicalTime) -> Option<Tones> {
        (self.chord_at(at).map(Tones::of_chord)).or_else(|| self.key(at))
    }

    /// The notes a pitch is held to at `at`.
    pub fn tones(&self, at: MusicalTime, hold: Hold) -> Option<Tones> {
        match hold {
            Hold::Off | Hold::Ratio => None,
            Hold::Key => self.key(at),
            Hold::Chord => self.chord(at),
        }
    }

    /// `pitch` as `hold` leaves it at `at`.
    pub fn held(&self, at: MusicalTime, hold: Hold, pitch: u8, lean: i32) -> u8 {
        match self.tones(at, hold) {
            Some(t) => t.nearest(pitch, lean),
            None => pitch,
        }
    }
}

/// What a note being drawn or moved is held to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hold {
    /// Any of the twelve.
    #[default]
    Off,
    /// The notes of the key.
    Key,
    /// The notes of the chord sounding there, and of the key where none is.
    Chord,
    /// Exact ratios from the lowest note that sounds there, whatever keys those
    /// are between: see [`tuned`](super::tuned).
    Ratio,
}

impl Hold {
    pub const ALL: [Hold; 4] = [Hold::Off, Hold::Key, Hold::Chord, Hold::Ratio];

    /// Whether it is about the twelve notes of ordinary keys.
    pub fn is_of_twelve(self) -> bool {
        matches!(self, Hold::Key | Hold::Chord)
    }

    pub fn name(self) -> &'static str {
        match self {
            Hold::Off => "Any note",
            Hold::Key => "Notes of the key",
            Hold::Chord => "Notes of the chord",
            Hold::Ratio => "Exact ratios",
        }
    }
}

/// How the notes of a chord are spread out.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Voicing {
    /// One above another, as near as they go.
    #[default]
    Close,
    /// Every other note an octave up: the same chord over twice the room.
    Open,
    /// The second note from the top an octave down, as a guitar or a horn
    /// section has it.
    Drop2,
    /// Root, third and seventh: what is left when the fifth and anything
    /// above the seventh is somebody else's to play.
    Shell,
    /// The root again an octave below, for a left hand.
    Bass,
}

impl Voicing {
    pub const ALL: [Voicing; 5] = [
        Voicing::Close,
        Voicing::Open,
        Voicing::Drop2,
        Voicing::Shell,
        Voicing::Bass,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Voicing::Close => "Close",
            Voicing::Open => "Open",
            Voicing::Drop2 => "Drop 2",
            Voicing::Shell => "Shell",
            Voicing::Bass => "With a bass note",
        }
    }

    /// `close`, a chord in close position from the bottom up, spread this
    /// way. Still from the bottom up, and still on the keyboard.
    pub fn spread(self, close: &[u8]) -> Vec<u8> {
        let mut out: Vec<i32> = close.iter().map(|p| *p as i32).collect();
        let n = out.len();
        match self {
            Voicing::Close => {}
            Voicing::Open => {
                for p in out.iter_mut().skip(1).step_by(2) {
                    *p += 12;
                }
            }
            Voicing::Drop2 if n >= 3 => out[n - 2] -= 12,
            Voicing::Drop2 => {}
            Voicing::Shell if n >= 4 => out = vec![out[0], out[1], out[3]],
            Voicing::Shell => {}
            Voicing::Bass => {
                if let Some(root) = out.first().copied() {
                    out.insert(0, root - 12);
                }
            }
        }
        tidy(out)
    }
}

/// On the keyboard, from the bottom up, each pitch once. A chord that would
/// go off either end comes back by octaves, whole.
fn tidy(mut pitches: Vec<i32>) -> Vec<u8> {
    while pitches.iter().any(|p| *p < 0) {
        pitches.iter_mut().for_each(|p| *p += 12);
    }
    while pitches.iter().any(|p| *p > 127) && pitches.iter().all(|p| *p >= 12) {
        pitches.iter_mut().for_each(|p| *p -= 12);
    }
    let mut out: Vec<u8> = pitches.into_iter().map(|p| p.clamp(0, 127) as u8).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A chord in close position turned over `n` times: the bottom note goes to
/// the top, an octave up, or with `n` negative the top one to the bottom.
pub fn inverted(close: &[u8], n: i32) -> Vec<u8> {
    let mut out: Vec<i32> = close.iter().map(|p| *p as i32).collect();
    out.sort_unstable();
    for _ in 0..n.unsigned_abs().min(12) {
        if out.len() < 2 {
            break;
        }
        match n > 0 {
            true => {
                let low = out.remove(0);
                let top = *out.last().unwrap_or(&low);
                out.push(low + 12 * ((top - low).div_euclid(12) + 1));
            }
            false => {
                let high = out.pop().unwrap_or(0);
                let low = *out.first().unwrap_or(&high);
                out.insert(0, high - 12 * ((high - low).div_euclid(12) + 1));
            }
        }
    }
    tidy(out)
}

/// Which chord a stamp makes on the note it is put on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Thirds stacked on it out of the key there: this many notes, so 3 is
    /// the triad the key has on that note and 4 its seventh chord.
    Key(u8),
    /// This chord, whatever the key.
    Of(Quality),
}

/// A chord to put down with one press: which, turned over how far, spread how.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Stamp {
    pub kind: Kind,
    /// How many times it is turned over: 1 is the first inversion.
    pub inversion: u8,
    pub voicing: Voicing,
}

impl Default for Stamp {
    fn default() -> Self {
        Self {
            kind: Kind::Key(3),
            inversion: 0,
            voicing: Voicing::Close,
        }
    }
}

impl Stamp {
    /// The most notes a chord stacked out of the key has.
    pub const MOST: u8 = 5;

    /// The chord's pitches on `root`, from the bottom up. `key` is the notes
    /// of the key there, which a chord of the key is made from; where no key
    /// is known it is made from the white notes.
    pub fn pitches(self, root: u8, key: Option<Tones>) -> Vec<u8> {
        let close = self.close(root, key);
        self.voicing
            .spread(&inverted(&close, self.inversion as i32))
    }

    /// Root position, close.
    fn close(self, root: u8, key: Option<Tones>) -> Vec<u8> {
        match self.kind {
            Kind::Of(q) => tidy(
                q.intervals()
                    .iter()
                    .map(|i| root as i32 + *i as i32)
                    .collect(),
            ),
            Kind::Key(n) => {
                let key = key.filter(|k| k.count() >= 5).unwrap_or(WHITE);
                let root = key.nearest(root, -1);
                let rank = key.rank(root as i32);
                // Every other note of a scale of seven is a third; of one of
                // five, the same count gives its own nearest thing to one.
                let n = n.clamp(2, Self::MOST) as i32;
                tidy(
                    (0..n)
                        .filter_map(|i| key.at_rank(rank + 2 * i))
                        .map(i32::from)
                        .collect(),
                )
            }
        }
    }

    /// The chord this makes on `root`, by name, for a readout.
    pub fn name(self, root: u8, key: Option<Tones>, spelt: Option<Key>) -> String {
        let close = self.close(root, key);
        let named = Chord::of(&self.pitches(root, key)).or_else(|| Chord::of(&close));
        match named {
            Some(c) => c.name(spelt),
            None => crate::ops::notes::pitch_name(root),
        }
    }
}

/// C major: what a chord "of the key" is made from where no key is known.
const WHITE: Tones = Tones(0b1010_1011_0101);

#[cfg(test)]
mod tests {
    use super::*;
    use applause_model::prefs::ScaleKind;

    fn c_major() -> Tones {
        Tones::of_scale(Scale {
            root: 0,
            kind: ScaleKind::Major,
        })
    }

    #[test]
    fn a_pitch_out_of_the_key_goes_to_the_nearest_one_in_it() {
        let c = c_major();
        assert_eq!(c.nearest(60, 0), 60, "in it already");
        assert_eq!(c.nearest(61, -1), 60, "as near either way: down");
        assert_eq!(c.nearest(61, 1), 62, "or up, on the way up");
        assert_eq!(c.nearest(66, 1), 67);
        assert_eq!(c.nearest(0, 0), 0);
        assert_eq!(c.nearest(127, 0), 127, "G9 is a white key");
        assert_eq!(c.nearest(126, 1), 127);
        // D minor pentatonic has gaps of three: the nearer side wins.
        let pent = Tones::of_scale(Scale {
            root: 2,
            kind: ScaleKind::MinorPentatonic,
        });
        assert_eq!(pent.nearest(63, 1), 62, "a semitone below beats two above");
        assert_eq!(pent.nearest(64, -1), 65);
        assert_eq!(Tones::NONE.nearest(61, 0), 61, "nothing to go to");
    }

    #[test]
    fn a_rank_and_the_pitch_at_it_are_each_others_inverse() {
        for tones in [c_major(), Tones::ALL, Tones(0b1001_0001_0001)] {
            for p in (0..=127u8).filter(|p| tones.has(*p)) {
                assert_eq!(tones.at_rank(tones.rank(p as i32)), Some(p));
            }
        }
        assert_eq!(c_major().at_rank(-1), None);
        assert_eq!(c_major().at_rank(10_000), None);
    }

    #[test]
    fn steps_of_the_key_count_only_its_notes_and_stop_at_the_ends() {
        let c = c_major();
        assert_eq!(c.step(60, 1), 62);
        assert_eq!(c.step(60, 7), 72, "seven steps is an octave");
        assert_eq!(c.step(64, -2), 60);
        assert_eq!(c.step(61, 1), 62, "from outside, the first step is in");
        assert_eq!(c.step(61, -1), 60);
        assert_eq!(c.step(127, 3), 127, "there is nothing above");
        assert_eq!(c.step(0, -3), 0);
        assert_eq!(Tones::ALL.step(60, -13), 47, "all twelve is semitones");
    }

    #[test]
    fn a_chord_of_the_key_is_the_one_the_key_has_there() {
        let c = Some(c_major());
        let triad = Stamp::default();
        assert_eq!(triad.pitches(60, c), [60, 64, 67], "C");
        assert_eq!(triad.pitches(62, c), [62, 65, 69], "Dm");
        assert_eq!(triad.pitches(71, c), [71, 74, 77], "B dim");
        assert_eq!(triad.pitches(61, c), [60, 64, 67], "from the note below");
        let seventh = Stamp {
            kind: Kind::Key(4),
            ..triad
        };
        assert_eq!(seventh.pitches(67, c), [67, 71, 74, 77], "G7");
        assert_eq!(seventh.name(67, c, None), "G7");
        assert_eq!(triad.name(62, c, None), "Dm");
        assert_eq!(triad.pitches(60, None), [60, 64, 67], "no key: white notes");
    }

    #[test]
    fn inversions_and_voicings_keep_the_chords_notes() {
        let c7 = [60, 64, 67, 70];
        assert_eq!(inverted(&c7, 1), [64, 67, 70, 72]);
        assert_eq!(inverted(&c7, 2), [67, 70, 72, 76]);
        assert_eq!(inverted(&c7, -1), [58, 60, 64, 67]);
        assert_eq!(
            inverted(&[60], 3),
            [60],
            "one note has nothing to turn over"
        );
        assert_eq!(Voicing::Open.spread(&c7), [60, 67, 76, 82]);
        assert_eq!(Voicing::Drop2.spread(&c7), [55, 60, 64, 70]);
        assert_eq!(Voicing::Shell.spread(&c7), [60, 64, 70]);
        assert_eq!(Voicing::Bass.spread(&c7), [48, 60, 64, 67, 70]);
        for v in Voicing::ALL {
            for inv in -3..=3 {
                let got = v.spread(&inverted(&c7, inv));
                let same = Tones::of_pitches(got.iter().copied());
                assert_eq!(same.0 & !Tones::of_pitches(c7).0, 0, "{v:?} {inv}");
                assert!(got.windows(2).all(|w| w[0] < w[1]));
            }
        }
        // Off the ends of the keyboard a chord comes back whole.
        let low = Stamp {
            kind: Kind::Of(Quality::Major),
            inversion: 0,
            voicing: Voicing::Bass,
        };
        assert_eq!(low.pitches(2, None), [2, 14, 18, 21]);
        let high = Stamp {
            kind: Kind::Of(Quality::Major9),
            ..Stamp::default()
        };
        assert!(high.pitches(127, None).iter().all(|p| *p <= 127));
        assert_eq!(high.pitches(127, None).len(), 5);
    }
}
