//! Which tracks say something about the harmony.
//!
//! Most answer for themselves: a piano part does, a kit named "Drums" does not.
//! The rest are *asked about*. A kit nobody named, a pad holding one note, a
//! chromatic riser: each is measured against the chords the plain tracks gave,
//! by how much of its time it spends on a note that belongs there.
//!
//! # How a drum track gives itself away
//!
//! Not by its channel or its note numbers, which are whatever the kit says.
//! By being short notes, by hitting the same one over and over while the chords
//! move, by a set of pitches no scale holds. And never by one of those alone: a
//! staccato bass line has the first two.

use crate::pattern::PatternNote;
use crate::theory::{Chord, Key, Quality};

use super::grid::Grid;
use super::{TrackNotes, Use};

/// What a track holding chords counts for, and one playing a single line above
/// the bass: a tune leans on notes its chords do not have.
const CHORDAL: f32 = 1.0;
const BROKEN: f32 = 0.8;
const LINE: f32 = 0.4;
/// A held note admitted because it agrees.
pub const HELD: f32 = 0.7;

/// Why a track counts or does not.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Why {
    /// The person said so.
    Told,
    Empty,
    /// Plainly pitched.
    Chords,
    /// One note at a time, by leaps: an arpeggio.
    Broken,
    Bass,
    Line,
    /// Doubtful, and it agreed with the rest.
    HeldAgrees,
    Agrees,
    /// Known to be a kit by its instrument, its name or its notes.
    DrumKit,
    DrumName,
    DrumNotes,
    /// One note, over and over or with nothing to say whether it belongs.
    OneNote,
    /// One note, held, that does not belong to what the rest play.
    Clashes,
    Chromatic,
}

impl Why {
    /// The reason, to follow "ignored," or "used,".
    pub fn text(self) -> &'static str {
        match self {
            Why::Told => "because you said so",
            Why::Empty => "it has no notes",
            Why::Chords => "it plays chords",
            Why::Broken => "it plays broken chords",
            Why::Bass => "it plays the bass",
            Why::Line => "it plays a line",
            Why::HeldAgrees => "its held note fits the other tracks",
            Why::Agrees => "it fits the other tracks",
            Why::DrumKit => "its instrument is a drum kit",
            Why::DrumName => "it is named like drums",
            Why::DrumNotes => "it sounds like drums",
            Why::OneNote => "it only plays one note",
            Why::Clashes => "its notes do not fit the other tracks",
            Why::Chromatic => "it runs up and down in semitones",
        }
    }
}

/// What was decided about one track.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TrackVerdict {
    pub used: bool,
    pub why: Why,
    /// What its notes counted for, `0..=1`.
    pub weight: f32,
}

impl TrackVerdict {
    pub(super) fn yes(why: Why, weight: f32) -> Self {
        Self {
            used: true,
            why,
            weight,
        }
    }

    pub(super) fn no(why: Why) -> Self {
        Self {
            used: false,
            why,
            weight: 0.0,
        }
    }
}

/// What has to be asked of the rest of the song.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Doubt {
    /// Looks like drums this much, at [`DRUMS`] or more.
    Drums(f32),
    /// One or two pitch classes.
    Few,
    Chromatic,
}

/// What a track says for itself.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum First {
    Yes(Why, f32),
    No(Why),
    Ask(Doubt),
}

/// Past this, a track is drums unless the others vouch for it.
const DRUMS: f32 = 2.0;

/// What a track's notes look like, whatever they mean.
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
    pub notes: usize,
    /// Different pitch classes.
    classes: usize,
    /// Median and mean length, in quarter notes.
    median: f32,
    mean: f32,
    /// Time sounding over time covered: 1 for a single line.
    voices: f32,
    /// The average pitch.
    centre: f32,
    /// Of the moments something starts: how many repeat a note the last moment
    /// had, and how many are a chord built in thirds.
    stuck: f32,
    tertian: f32,
    /// Of the moves of a line, how many are a semitone, and how many a third
    /// or more.
    semitones: f32,
    leaps: f32,
    /// The share of the notes that are the commonest one.
    commonest: f32,
    /// How much of it the best major scale holds, a stretch at a time.
    scale: f32,
    /// The notes of the usual kit: a kick, and a snare or a hat, and little
    /// else.
    kit: bool,
}

impl Shape {
    pub fn of(notes: &[PatternNote]) -> Self {
        if notes.is_empty() {
            return Self::default();
        }
        let n = notes.len() as f32;
        let mut hits = [0u32; 128];
        let mut lens: Vec<i64> = Vec::with_capacity(notes.len());
        let (mut sum, mut pitch, mut covered, mut until) = (0i64, 0u64, 0i64, i64::MIN);
        for m in notes {
            hits[(m.pitch & 127) as usize] += 1;
            lens.push(m.len.0);
            sum += m.len.0;
            pitch += m.pitch as u64;
            let end = m.at.0 + m.len.0;
            covered += (end - m.at.0.max(until)).max(0);
            until = until.max(end);
        }
        let mid = lens.len() / 2;
        let (_, median, _) = lens.select_nth_unstable(mid);
        let quarter = applause_time::MusicalTime::BEAT.0 as f32;

        // Moment by moment: what starts together, give or take a hair.
        let (mut moments, mut stuck, mut tertian) = (0u32, 0u32, 0u32);
        let (mut steps, mut semitones, mut leaps) = (0u32, 0u32, 0u32);
        let mut last: u128 = 0;
        let mut i = 0;
        while i < notes.len() {
            let mut now: u128 = 0;
            let mut classes = 0u16;
            let mut j = i;
            while j < notes.len() && notes[j].at.0 - notes[i].at.0 < 60 {
                now |= 1 << (notes[j].pitch & 127);
                classes |= 1 << (notes[j].pitch % 12);
                j += 1;
            }
            moments += 1;
            stuck += (now & last != 0) as u32;
            tertian += in_thirds(classes) as u32;
            if last.count_ones() == 1 && now.count_ones() == 1 {
                let step = now.trailing_zeros().abs_diff(last.trailing_zeros());
                steps += 1;
                semitones += (step == 1) as u32;
                leaps += (step >= 3) as u32;
            }
            last = now;
            i = j;
        }

        let mut scale = 0.0;
        let windows = notes.chunks(64);
        let count = windows.len() as f32;
        for w in windows {
            let mut pc = [0u32; 12];
            for m in w {
                pc[(m.pitch % 12) as usize] += 1;
            }
            let best = (0..12)
                .map(|t| {
                    [0, 2, 4, 5, 7, 9, 11]
                        .iter()
                        .map(|s| pc[(t + s) % 12])
                        .sum()
                })
                .max()
                .unwrap_or(0u32);
            scale += best as f32 / w.len() as f32;
        }

        let total = |set: &[usize]| set.iter().map(|p| hits[*p]).sum::<u32>();
        let usual = [
            35, 36, 37, 38, 39, 40, 42, 44, 46, 49, 51, 54, 56, 57, 59, 69, 70,
        ];
        let kit = total(&usual) as f32 >= n * 0.8
            && total(&[35, 36]) > 0
            && total(&[38, 39, 40, 42, 46]) > 0;
        let mut classes = 0u16;
        for (p, h) in hits.iter().enumerate() {
            classes |= u16::from(*h > 0) << (p % 12);
        }
        Self {
            notes: notes.len(),
            classes: classes.count_ones() as usize,
            median: *median as f32 / quarter,
            mean: sum as f32 / n / quarter,
            voices: sum as f32 / covered.max(1) as f32,
            centre: pitch as f32 / n,
            stuck: stuck as f32 / moments as f32,
            tertian: tertian as f32 / moments as f32,
            semitones: semitones as f32 / steps.max(1) as f32,
            leaps: leaps as f32 / steps.max(1) as f32,
            commonest: *hits.iter().max().unwrap_or(&0) as f32 / n,
            scale: scale / count,
            kit,
        }
    }

    /// Whether its notes are held rather than struck: a pad, a pedal, a drone.
    pub fn is_held(&self) -> bool {
        self.mean >= 0.9 && self.median >= 0.75
    }

    /// Points for being drums, from the notes alone. [`DRUMS`] is enough.
    fn drumlike(&self) -> f32 {
        let mut p: f32 = match self.median {
            m if m <= 0.26 => 1.0,
            m if m <= 0.51 => 0.5,
            m if m < 0.9 => 0.0,
            m if m < 1.75 => -1.0,
            _ => -2.0,
        };
        if self.stuck >= 0.5 {
            p += 1.0;
        }
        if self.commonest >= 0.3 && self.notes >= 12 {
            p += 0.5;
        }
        if self.scale < 0.9 {
            p += 1.5;
        }
        if self.kit {
            p += 1.75;
        }
        if self.tertian >= 0.25 {
            p -= 2.0;
        }
        if self.voices < 1.05 && self.classes >= 3 {
            p -= 0.5;
        }
        p
    }
}

/// Whether a set of pitch classes is a triad or a seventh chord, whole.
fn in_thirds(classes: u16) -> bool {
    if classes.count_ones() < 3 {
        return false;
    }
    const SHAPES: [Quality; 7] = [
        Quality::Major,
        Quality::Minor,
        Quality::Diminished,
        Quality::Dominant7,
        Quality::Major7,
        Quality::Minor7,
        Quality::HalfDiminished7,
    ];
    (0..12).any(|root| {
        let turned = ((classes >> root) | (classes << (12 - root))) & 0xfff;
        SHAPES.iter().any(|q| {
            let set = q.intervals().iter().fold(0u16, |m, i| m | 1 << (i % 12));
            set == turned
        })
    })
}

/// What a name says. Points, as [`Shape::drumlike`] counts them.
fn named(name: &str) -> f32 {
    // A pan, a hang and a set of kettledrums are tuned.
    const TUNED: &[&str] = &[
        "steel", "hang", "handpan", "timpani", "piano", "bass", "keys", "guitar", "pad", "strings",
        "lead", "synth", "vox", "vocal", "vocals", "voice", "organ", "brass", "chord", "chords",
        "arp", "melody", "marimba", "vibes", "bells", "flute", "violin", "cello", "harp", "choir",
    ];
    const SURE: &[&str] = &["drum", "drums", "drumkit", "perc", "percussion", "beats"];
    const LIKELY: &[&str] = &[
        "kick",
        "bd",
        "snare",
        "sd",
        "hat",
        "hats",
        "hihat",
        "hihats",
        "hh",
        "clap",
        "claps",
        "tom",
        "toms",
        "cymbal",
        "cymbals",
        "crash",
        "ride",
        "shaker",
        "conga",
        "congas",
        "bongo",
        "bongos",
        "cowbell",
        "tambourine",
        "rim",
        "rimshot",
        "clave",
        "claves",
        "kit",
        "cajon",
        "break",
        "breaks",
    ];
    let name = name.to_lowercase();
    let mut points: f32 = 0.0;
    let (mut sure, mut tuned) = (false, false);
    for word in name.split(|c: char| !c.is_alphabetic()) {
        sure |= SURE.contains(&word);
        tuned |= TUNED.contains(&word);
        if LIKELY.contains(&word) {
            points = 1.0;
        }
    }
    match (sure, tuned) {
        (true, false) => 3.0,
        (true, true) => 0.0,
        (false, true) => points - 1.5,
        (false, false) => points,
    }
}

/// Whether a track looks like drums, asked of it alone: its instrument, its
/// name, and only then its notes. One with no notes yet can still be called
/// "Drums". For somebody who has to show it one way or the other; the analysis
/// itself asks the other tracks before it decides.
pub fn looks_like_drums(t: &TrackNotes) -> bool {
    if t.drums {
        return true;
    }
    if t.notes.is_empty() {
        return named(&t.name) >= DRUMS;
    }
    let mut t = TrackNotes {
        usage: Use::Auto,
        ..t.clone()
    };
    t.notes.sort_by_key(|n| (n.at, n.pitch));
    let what = first(&t, &Shape::of(&t.notes));
    matches!(what, First::No(Why::DrumName) | First::Ask(Doubt::Drums(_)))
}

/// What can be said about a track on its own.
pub fn first(t: &TrackNotes, s: &Shape) -> First {
    if s.notes == 0 {
        return First::No(Why::Empty);
    }
    match t.usage {
        Use::Never => return First::No(Why::Told),
        Use::Always => return First::Yes(Why::Told, weight(s).1.max(HELD)),
        Use::Auto => {}
    }
    if t.drums {
        return First::No(Why::DrumKit);
    }
    let name = named(&t.name);
    // A name is only a name: a track called "Drums" that plays held chords was
    // renamed by nobody.
    let chordal = s.tertian >= 0.25 && s.median >= 0.75;
    if name >= DRUMS && !chordal {
        return First::No(Why::DrumName);
    }
    if s.classes <= 2 {
        return First::Ask(Doubt::Few);
    }
    if s.semitones >= 0.6 && s.classes >= 5 && s.voices < 1.3 {
        return First::Ask(Doubt::Chromatic);
    }
    let points = s.drumlike() + name;
    if points >= DRUMS && !chordal {
        return First::Ask(Doubt::Drums(points));
    }
    let (why, weight) = weight(s);
    First::Yes(why, weight)
}

fn weight(s: &Shape) -> (Why, f32) {
    if s.voices >= 1.4 || s.tertian >= 0.25 {
        (Why::Chords, CHORDAL)
    } else if s.centre < 54.0 {
        (Why::Bass, CHORDAL)
    } else if s.leaps >= 0.65 {
        (Why::Broken, BROKEN)
    } else {
        (Why::Line, LINE)
    }
}

/// How well a track goes with the chords the others gave.
#[derive(Clone, Copy, Debug)]
pub struct Agreement {
    /// How much of its time is on notes that belong, `0..=1`.
    pub good: f32,
    /// How much better that is than the same notes would do with the chords
    /// dealt out in any other order. A part follows the changes; a kit whose
    /// pads happen to spell a chord does not.
    pub follows: f32,
}

/// Measure a track against the chords the others gave, or `None` when there
/// were no chords where it plays.
///
/// A note the chord has is worth all of its time; so is one that supplies a
/// third nobody played. A note that would only dress the chord up is worth
/// half, and one that is merely in the key a little.
pub fn agreement(
    grid: &Grid,
    notes: &[PatternNote],
    row: &[Option<Chord>],
    keys: &[Option<Key>],
) -> Option<Agreement> {
    let (mut good, mut all) = (0.0f32, 0.0f32);
    // Time on each pitch class, and under each chord, whichever it is.
    let mut on = [0.0f32; 12];
    let mut under: Vec<(Chord, Option<Key>, f32)> = Vec::new();
    let mut bar = 0;
    for n in notes {
        let (at, end) = (n.at.0, n.at.0 + n.len.0);
        let first = grid.index(at);
        for (b, beat) in grid.beats.iter().enumerate().skip(first) {
            if beat.at >= end {
                break;
            }
            let Some(chord) = row[b] else { continue };
            while grid.bars[bar].to <= b {
                bar += 1;
            }
            if grid.bars[bar].from > b {
                bar = grid.bars.partition_point(|x| x.to <= b);
            }
            let over = (end.min(beat.at + beat.len) - at.max(beat.at)) as f32;
            let key = keys.get(bar).copied().flatten();
            good += over * belonging(chord, key, n.pitch);
            all += over;
            on[(n.pitch % 12) as usize] += over;
            match under.iter_mut().find(|(c, k, _)| *c == chord && *k == key) {
                Some((_, _, t)) => *t += over,
                None => under.push((chord, key, over)),
            }
        }
    }
    if all <= 0.0 {
        return None;
    }
    let mut dealt = 0.0;
    for (chord, key, time) in &under {
        for (pc, t) in on.iter().enumerate().filter(|(_, t)| **t > 0.0) {
            dealt += belonging(*chord, *key, pc as u8) * (t / all) * (time / all);
        }
    }
    let good = good / all;
    Some(Agreement {
        good,
        follows: good - dealt,
    })
}

fn belonging(chord: Chord, key: Option<Key>, pitch: u8) -> f32 {
    let i = (pitch % 12 + 12 - chord.root.0) % 12;
    let tones = chord.quality.intervals();
    if tones.contains(&i) || tones.contains(&(i + 12)) {
        return 1.0;
    }
    let in_key = key.is_none_or(|k| k.contains(crate::theory::PitchClass::of(pitch)));
    let open = matches!(
        chord.quality,
        Quality::Power | Quality::Sus2 | Quality::Sus4
    );
    match i {
        3 | 4 if open && in_key => 1.0,
        2 | 9 | 10 | 11 if in_key => 0.5,
        _ if in_key => 0.2,
        _ => 0.0,
    }
}

/// The last word on a doubtful track, once the others have been heard.
pub fn second(t: &TrackNotes, s: &Shape, doubt: Doubt, agreed: Option<Agreement>) -> TrackVerdict {
    match doubt {
        Doubt::Few => {
            let struck = s.drumlike() + named(&t.name) >= DRUMS;
            match agreed {
                _ if s.classes == 1 && !s.is_held() => TrackVerdict::no(Why::OneNote),
                Some(a) if s.is_held() && a.good >= 0.5 => TrackVerdict::yes(Why::HeldAgrees, HELD),
                Some(a) if !struck && a.good >= 0.7 => TrackVerdict::yes(Why::Agrees, HELD),
                Some(_) if !s.is_held() && struck => TrackVerdict::no(Why::DrumNotes),
                Some(_) => TrackVerdict::no(Why::Clashes),
                None if s.classes == 1 => TrackVerdict::no(Why::OneNote),
                None if struck => TrackVerdict::no(Why::DrumNotes),
                // Two notes and nothing else in the song: they are the song.
                None => {
                    let (why, weight) = weight(s);
                    TrackVerdict::yes(why, weight)
                }
            }
        }
        Doubt::Drums(points) => {
            let vouched = match agreed {
                Some(a) if a.good >= 0.9 => -2.0,
                Some(a) if a.good >= 0.65 && a.follows >= 0.15 => -1.5,
                Some(a) if a.good < 0.45 => 0.75,
                _ => 0.0,
            };
            match points + vouched >= DRUMS {
                true => TrackVerdict::no(Why::DrumNotes),
                false => TrackVerdict::yes(Why::Agrees, weight(s).1),
            }
        }
        Doubt::Chromatic => match agreed {
            Some(a) if a.good >= 0.75 => TrackVerdict::yes(Why::Agrees, weight(s).1),
            _ => TrackVerdict::no(Why::Chromatic),
        },
    }
}
