//! **What there is to say**: the text in the window, as it is kept in a project,
//! and everything worked out from it before anybody plays a note.
//!
//! The text is the plugin's state, in lines of plain UTF-8:
//!
//! ```text
//! speech 1
//! phrase 60 Hello there.
//! words la la la
//! voice /home/somebody/voices/a file
//! ```
//!
//! A line this version does not know is kept as it is.

use std::path::PathBuf;

use applause_plugin::Foretold;
use applause_speech::syllable::{self, is_hold, MOST as MOST_SOUNDS};
use applause_speech::text::Spelled;
use applause_speech::{say, spread, ways, Line, Lyrics, Manner, Phone, Phoneme, Sung};

/// A key and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    pub key: u8,
    pub text: String,
}

/// The text in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Script {
    pub phrases: Vec<Phrase>,
    /// What notes with nothing written on them sing, one syllable each.
    pub words: String,
    /// The file or folder a voice is read from.
    pub voice: Option<PathBuf>,
    /// Lines of a later version.
    other: Vec<String>,
}

impl Default for Script {
    fn default() -> Self {
        Self {
            phrases: vec![Phrase {
                key: 60,
                text: "Hello. I can speak, and I can sing.".into(),
            }],
            words: "la la la la".into(),
            voice: None,
            other: Vec::new(),
        }
    }
}

const FIRST: &str = "speech 1";

/// On one line.
fn folded(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
}

fn unfolded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some(c) => out.push(c),
                None => {}
            },
            c => out.push(c),
        }
    }
    out
}

impl Script {
    /// `None` for what is not a script at all.
    pub fn from_bytes(bytes: &[u8]) -> Option<Script> {
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.lines();
        lines.next()?.strip_prefix("speech ")?;
        let mut s = Script {
            phrases: Vec::new(),
            words: String::new(),
            voice: None,
            other: Vec::new(),
        };
        for line in lines {
            let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
            match what {
                "phrase" => {
                    let (key, text) = rest.split_once(' ').unwrap_or((rest, ""));
                    let Ok(key) = key.parse::<u8>() else { continue };
                    s.phrases.push(Phrase {
                        key: key.min(127),
                        text: unfolded(text),
                    });
                }
                "words" => s.words = unfolded(rest),
                "voice" => s.voice = Some(unfolded(rest).into()),
                "" => {}
                _ => s.other.push(line.into()),
            }
        }
        Some(s)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = String::from(FIRST);
        for p in &self.phrases {
            out.push_str(&format!("\nphrase {} {}", p.key, folded(&p.text)));
        }
        out.push_str(&format!("\nwords {}", folded(&self.words)));
        if let Some(v) = &self.voice {
            out.push_str(&format!("\nvoice {}", folded(&v.to_string_lossy())));
        }
        for o in &self.other {
            out.push('\n');
            out.push_str(o);
        }
        out.push('\n');
        out.into_bytes()
    }
}

/// One syllable, ready to be sung.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Syllable {
    pub phones: Vec<Phone>,
    /// Which of them is held.
    pub hold: usize,
    /// What they were read from, as it would be written again: one for each of
    /// `phones`, but for the breath before them.
    pub sounds: Vec<Spelled>,
    /// How it would be written on a note, for one of the instrument's words.
    pub mark: String,
    pub how: Manner,
}

/// Seconds a breath before a note takes.
const BREATH: f32 = 0.24;

impl Syllable {
    fn new(sounds: &[Spelled]) -> Option<Syllable> {
        let mut phones = vec![Phone::new(applause_speech::Phoneme::SIL); sounds.len()];
        let (n, hold) = syllable::sung(sounds, &mut phones);
        phones.truncate(n);
        hold.map(|hold| Syllable {
            phones,
            hold,
            sounds: sounds[..n].to_vec(),
            mark: String::new(),
            how: Manner::default(),
        })
    }

    /// With a breath drawn before it.
    fn breathed(mut self) -> Syllable {
        let mut rest = Phone::new(Phoneme::SIL);
        rest.long = BREATH;
        self.phones.insert(0, rest);
        self.hold += 1;
        self
    }

    /// Whether somebody has said how long a sound before the held one is.
    pub fn is_told(&self) -> bool {
        let before = self.hold - (self.phones.len() - self.sounds.len()).min(self.hold);
        self.sounds.iter().take(before).any(|s| s.told.is_some())
    }

    /// Seconds before what is held.
    pub fn onset(&self) -> f32 {
        self.phones[..self.hold].iter().map(|p| p.long).sum()
    }
}

/// The text as it will be said: what the audio thread is given.
#[derive(Default)]
pub struct Book {
    /// By key, lowest first.
    pub phrases: Vec<(u8, Line)>,
    pub words: Vec<Syllable>,
}

impl Book {
    pub fn new(script: &Script) -> Book {
        let mut phrases: Vec<(u8, Line)> = (script.phrases.iter())
            .map(|p| (p.key, say(&p.text)))
            .filter(|(_, line)| !line.phones.is_empty())
            .collect();
        phrases.sort_by_key(|p| p.0);
        Book {
            phrases,
            words: syllables(&script.words),
        }
    }

    /// What a key says, and how far it is from the key the phrase is at home on:
    /// a key without a phrase says the one under it.
    pub fn phrase(&self, key: u8) -> Option<(&Line, i32)> {
        let k = self.phrases.partition_point(|p| p.0 <= key);
        let (at, line) = self.phrases.get(k.saturating_sub(1))?;
        Some((line, i32::from(key) - i32::from(*at)))
    }
}

/// The syllables of a line of words, to be sung one to a note.
pub fn syllables(words: &str) -> Vec<Syllable> {
    let mut lyrics = Lyrics::default();
    let mut out = Vec::new();
    for mark in spread(words) {
        let mut sounds = [Spelled::NONE; MOST_SOUNDS];
        if let Sung::Says(n) = lyrics.read(&mark, false, &mut sounds) {
            let how = ways::read(&mark).1;
            out.extend(Syllable::new(&sounds[..n]).map(|s| Syllable { how, mark, ..s }));
        }
    }
    out
}

/// What a note that is coming will do.
#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// Nothing to sing is known for it.
    Nothing,
    /// The vowel goes on.
    Holds,
    Sings(Syllable),
}

/// How a note lies to the one it could be sung on from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Meets {
    /// One ends about where the other begins.
    #[default]
    Touch,
    /// The one before is still held.
    Over,
    /// There is a little silence between.
    Gap,
}

/// One note of the song.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub at: u64,
    pub pitch: u8,
    pub samples: u32,
    pub does: Does,
    pub how: Manner,
    /// What is written on it, for a voice that speaks.
    pub line: Option<Box<Line>>,
    /// The note this one could be sung on from, in the same part, and the one
    /// that could be from it; and how this one lies to the one before.
    pub after: Option<u32>,
    pub then: Option<u32>,
    pub meets: Meets,
}

impl Note {
    /// Whether it goes on from the note before, unless the instrument is set to
    /// have it otherwise.
    pub fn goes_on(&self) -> bool {
        self.after.is_some() && self.how.joins.unwrap_or(self.meets == Meets::Touch)
    }
}

/// The song as it is written, for a voice that looks ahead.
#[derive(Default)]
pub struct Score {
    pub notes: Vec<Note>,
}

impl Score {
    /// `words` is for the notes that have nothing written on them.
    pub fn new(told: &[Foretold], words: &[Syllable], rate: f32) -> Score {
        let mut notes: Vec<Note> = Vec::with_capacity(told.len());
        let does = read(told);
        let mut word = 0;
        let mut last = None;
        // The vowel that was sung last, to begin again with.
        let mut vowel = Phone::new(Phoneme::AA);
        for (n, does) in told.iter().zip(does) {
            let (text, mut how) = ways::read(&n.mark);
            let slur = |how: &mut Manner| {
                if n.slurred {
                    how.joins.get_or_insert(true);
                }
            };
            let does = match does {
                Does::Nothing if !words.is_empty() && text.trim().is_empty() => {
                    // A chord sings one of them together.
                    if last.is_some_and(|at| at != n.at) {
                        word += 1;
                    }
                    last = Some(n.at);
                    let s = &words[word % words.len()];
                    if how == Manner::default() {
                        how = s.how;
                    }
                    slur(&mut how);
                    Does::Sings(s.clone())
                }
                // To hold a vowel afresh is to sing it again.
                Does::Holds if how.joins == Some(false) => Does::Sings(Syllable {
                    phones: vec![vowel],
                    sounds: vec![Spelled {
                        what: vowel.what,
                        ..Spelled::NONE
                    }],
                    ..Syllable::default()
                }),
                does => {
                    slur(&mut how);
                    does
                }
            };
            let does = match does {
                Does::Sings(s) => {
                    vowel = Phone::new(s.phones[s.hold].what);
                    Does::Sings(if how.breath_before { s.breathed() } else { s })
                }
                does => does,
            };
            let line = Some(text.trim())
                .filter(|m| !m.is_empty() && !is_hold(m))
                .map(say)
                .filter(|l| !l.phones.is_empty())
                .map(Box::new);
            notes.push(Note {
                at: n.at,
                pitch: n.pitch,
                samples: match how.lasts < 1.0 {
                    true => (n.samples as f32 * how.lasts) as u32,
                    false => n.samples,
                },
                does,
                how,
                line,
                after: None,
                then: None,
                meets: Meets::Touch,
            });
        }
        link(&mut notes, rate);
        link_further(&mut notes, rate);
        hold(&mut notes, rate);
        Score { notes }
    }

    /// The notes that begin at or after `at`.
    pub fn from(&self, at: u64) -> usize {
        self.notes.partition_point(|n| n.at < at)
    }

    pub fn find(&self, at: u64, pitch: u8) -> Option<&Note> {
        self.notes[self.from(at)..]
            .iter()
            .take_while(|n| n.at == at)
            .find(|n| n.pitch == pitch)
    }
}

/// What each note does, its mark read with the ones after it as well as the ones
/// before: "peo-" is the beginning of "people" if "ple" comes next.
fn read(told: &[Foretold]) -> Vec<Does> {
    let mut out: Vec<Does> = Vec::with_capacity(told.len());
    let mut lyrics = Lyrics::default();
    let mut last = None;
    let mut k = 0;
    while k < told.len() {
        let sung = |n: &'_ Foretold| ways::split(&n.mark).0.trim().to_string();
        let mark = &*sung(&told[k]);
        let with_last = last == Some(told[k].at);
        // The whole word, if this is the beginning of one and it has no sounds
        // of its own.
        if mark.ends_with('-') && !mark.starts_with('-') && !is_hold(mark) && !with_last {
            let mut pieces = vec![mark.trim_end_matches('-').to_string()];
            let mut at = told[k].at;
            for n in &told[k + 1..] {
                let m = &*sung(n);
                if n.at == at || is_hold(m) || m.is_empty() {
                    at = n.at;
                    continue;
                }
                at = n.at;
                // One whose sounds are written out has its letters all the same.
                let m = match syllable::word_of(m) {
                    "" => m,
                    word => word,
                };
                pieces.push(m.trim_matches('-').to_string());
                if !m.ends_with('-') || pieces.len() > 12 {
                    break;
                }
            }
            let plain = |p: &String| p.chars().all(|c| c.is_alphabetic() || c == '\'');
            let whole: String = pieces.concat();
            if pieces.len() > 1 && pieces.iter().all(plain) {
                lyrics.expect(&whole);
            }
        }
        let mut sounds = [Spelled::NONE; MOST_SOUNDS];
        out.push(match lyrics.read(mark, with_last, &mut sounds) {
            Sung::Nothing => Does::Nothing,
            Sung::Hold => Does::Holds,
            Sung::Says(n) => Syllable::new(&sounds[..n]).map_or(Does::Nothing, Does::Sings),
        });
        if !mark.is_empty() && !is_hold(mark) {
            last = Some(told[k].at);
        }
        k += 1;
    }
    out
}

/// Give every vowel the length it will have, with the notes that carry it on: a
/// voice that is worked out beforehand has to know.
fn hold(notes: &mut [Note], rate: f32) {
    for k in 0..notes.len() {
        let mut lasts = notes[k].samples as f32;
        let mut next = notes[k].then;
        while let Some(n) = next.map(|n| &notes[n as usize]) {
            if n.does != Does::Holds || !n.goes_on() {
                break;
            }
            lasts += n.samples as f32;
            next = n.then;
        }
        if let Does::Sings(s) = &mut notes[k].does {
            let after: f32 = s.phones[s.hold + 1..].iter().map(|p| p.long).sum();
            if lasts > 0.0 {
                s.phones[s.hold].long = (lasts / rate - after).max(0.03);
            }
        }
    }
}

/// Find which note each follows on from, out of those that ended as it began.
/// Of a chord the two that are nearest in pitch find each other first, so four
/// voices that move from chord to chord stay four voices.
fn link(notes: &mut [Note], rate: f32) {
    let (gap, over) = ((0.06 * rate) as u64, (0.12 * rate) as u64);
    let end = |n: &Note| n.at + u64::from(n.samples);
    let (mut begin, mut k) = (0, 0);
    while k < notes.len() {
        let at = notes[k].at;
        let chord = k + notes[k..].iter().take_while(|n| n.at == at).count();
        while begin < k && (notes[begin].then.is_some() || end(&notes[begin]) + gap < at) {
            begin += 1;
        }
        let ended: Vec<usize> = (begin..k)
            .filter(|j| {
                let n = &notes[*j];
                let touches = end(n) + gap >= at && end(n) <= at + over;
                n.samples > 0 && n.then.is_none() && touches && n.does != Does::Nothing
            })
            .collect();
        let pairs = |notes: &[Note]| {
            let free = |j: &usize| notes[*j].then.is_none();
            (k..chord)
                .filter(|n| notes[*n].after.is_none())
                .flat_map(|n| ended.iter().copied().filter(free).map(move |j| (n, j)))
                .min_by_key(|(n, j)| notes[*n].pitch.abs_diff(notes[*j].pitch))
        };
        while let Some((n, j)) = pairs(notes) {
            notes[j].then = Some(n as u32);
            notes[n].after = Some(j as u32);
        }
        k = chord;
    }
}

/// How long a silence somebody can be told to sing on over.
const OVER: f32 = 1.0;
/// How many notes back that is looked for.
const BACK: usize = 32;

/// For the notes that touch none, the one they would go on from if they were
/// told to: whatever is still held, or ended not long ago. The newest of them,
/// and of a chord the nearest.
fn link_further(notes: &mut [Note], rate: f32) {
    let far = (OVER * rate) as u64;
    for k in 0..notes.len() {
        let n = &notes[k];
        if n.after.is_some() || n.does == Does::Nothing {
            continue;
        }
        let end = |j: usize| notes[j].at + u64::from(notes[j].samples);
        let could = (k.saturating_sub(BACK)..k).filter(|j| {
            let b = &notes[*j];
            let free = b.then.is_none() && b.does != Does::Nothing && b.samples > 0;
            free && b.at < n.at && end(*j) + far >= n.at
        });
        let best = could.max_by_key(|j| {
            let b = &notes[*j];
            (b.at, std::cmp::Reverse(b.pitch.abs_diff(n.pitch)))
        });
        let Some(j) = best else { continue };
        let meets = match end(j) > n.at {
            true => Meets::Over,
            false => Meets::Gap,
        };
        notes[j].then = Some(k as u32);
        notes[k].after = Some(j as u32);
        notes[k].meets = meets;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_comes_back_as_it_was_kept() {
        let mut s = Script::default();
        s.phrases.push(Phrase {
            key: 62,
            text: "Two\nlines, a \\ and caf\u{e9} [HH AY1]".into(),
        });
        s.voice = Some("/a b/c".into());
        assert_eq!(Script::from_bytes(&s.to_bytes()), Some(s.clone()));
        // One from a later version keeps what it had.
        let mut later = s.to_bytes();
        later.extend(b"mood cheerful\n");
        let read = Script::from_bytes(&later).unwrap();
        assert!(String::from_utf8(read.to_bytes())
            .unwrap()
            .contains("mood cheerful"));
        assert_eq!(Script::from_bytes(b"\xff\x00"), None);
        assert_eq!(Script::from_bytes(b""), None);
    }

    #[test]
    fn a_key_without_a_phrase_says_the_one_under_it() {
        let phrases = [(60, "one"), (64, "two"), (62, "")].map(|(key, text)| Phrase {
            key,
            text: text.into(),
        });
        let s = Script {
            phrases: phrases.into(),
            ..Script::default()
        };
        let b = Book::new(&s);
        assert_eq!(b.phrases.len(), 2, "an empty one says nothing");
        assert_eq!(b.phrase(60).unwrap().1, 0);
        assert_eq!(b.phrase(63).unwrap().1, 3);
        assert_eq!(b.phrase(70).unwrap().1, 6);
        assert_eq!(
            b.phrase(50).unwrap().1,
            -10,
            "and below them all, the lowest"
        );
    }

    fn told(notes: &[(u64, u8, u32, &str)]) -> Vec<Foretold> {
        let one = |n: &(u64, u8, u32, &str)| Foretold {
            at: n.0,
            pitch: n.1,
            samples: n.2,
            mark: n.3.into(),
            slurred: false,
        };
        notes.iter().map(one).collect()
    }

    fn spelled(n: &Note) -> String {
        match &n.does {
            Does::Sings(s) => {
                let names: Vec<_> = s.phones.iter().map(|p| p.what.name()).collect();
                names.join(" ")
            }
            d => format!("{d:?}"),
        }
    }

    #[test]
    fn a_syllable_is_read_with_the_rest_of_its_word() {
        let s = told(&[
            (0, 60, 1000, "peo-"),
            (1000, 62, 1000, "ple"),
            (2000, 62, 1000, "co-"),
            (3000, 64, 1000, "-"),
            (4000, 62, 1000, "lo-"),
            (5000, 62, 1000, "nel"),
        ]);
        let score = Score::new(&s, &[], 1000.0);
        let said: Vec<String> = score.notes.iter().map(spelled).collect();
        assert_eq!(said[0], "P IY");
        assert_eq!(said[1], "P AH LX");
        assert_eq!(said[3], "Holds");
        assert_eq!(score.notes[3].after, Some(2));
    }

    #[test]
    fn sounds_written_out_on_one_note_leave_the_one_before_as_it_was() {
        let s = told(&[
            (0, 60, 1000, "peo-"),
            (1000, 62, 1000, "ple[P=200 AH0 LX]"),
        ]);
        let score = Score::new(&s, &[], 1000.0);
        assert_eq!(spelled(&score.notes[0]), "P IY");
        let Does::Sings(ple) = &score.notes[1].does else {
            panic!("it is sung");
        };
        assert_eq!((ple.phones[0].long, ple.is_told()), (0.2, true));
    }

    #[test]
    fn four_voices_stay_four_voices() {
        let chord = |at, keys: [u8; 4], mark| keys.map(|k| (at, k, 1000, mark));
        let notes = [
            chord(0, [48, 55, 60, 64], "dai-"),
            chord(1000, [50, 57, 62, 65], "sy"),
        ]
        .concat();
        let s = Score::new(&told(&notes), &[], 1000.0);
        assert_eq!(spelled(&s.notes[2]), "D EY");
        assert_eq!(spelled(&s.notes[6]), "Z IY");
        for (k, n) in s.notes.iter().enumerate().skip(4) {
            assert_eq!(n.after, Some(k as u32 - 4));
        }
        // A note held under the next is not a note before it.
        let s = Score::new(
            &told(&[(0, 48, 5000, "ah"), (1000, 60, 500, "oh")]),
            &[],
            1000.0,
        );
        assert!(!s.notes[1].goes_on());
        assert_eq!(s.notes[1].meets, Meets::Over);
    }

    #[test]
    fn a_way_of_singing_is_not_sung() {
        let words = syllables("la lo");
        let s = Score::new(
            &told(&[
                (0, 60, 1000, "peo- /soft"),
                (1000, 62, 1000, "ple /apart"),
                (2000, 64, 1000, "- /apart"),
                (3000, 64, 1000, "/short50"),
                (4000, 64, 1000, "/legato"),
                (5000, 64, 1000, "oh /breath"),
            ]),
            &words,
            1000.0,
        );
        let n = &s.notes;
        assert_eq!((&*spelled(&n[0]), &*spelled(&n[1])), ("P IY", "P AH LX"));
        assert!(n[0].how.louder < 0.0 && !n[1].goes_on());
        assert_eq!(spelled(&n[2]), "AH", "the vowel again");
        assert_eq!(spelled(&n[3]), "L AA");
        assert_eq!(n[3].samples, 500);
        assert!(n[4].goes_on() && n[4].meets == Meets::Gap);
        assert_eq!(spelled(&n[5]), "SIL OW");
        assert_eq!(syllables("la /soft lo")[0].how.louder, n[0].how.louder);
    }

    #[test]
    fn notes_with_nothing_on_them_go_through_the_words() {
        let words = syllables("hello you");
        assert_eq!(words.len(), 3);
        let notes = [
            (0, 60, 100, ""),
            (0, 64, 100, ""),
            (500, 60, 100, ""),
            (900, 60, 100, "ah"),
            (1200, 60, 100, ""),
        ];
        let s = Score::new(&told(&notes), &words, 1000.0);
        assert_eq!(s.notes[0].does, s.notes[1].does);
        assert_eq!(spelled(&s.notes[2]), "L OW");
        assert_eq!(spelled(&s.notes[4]), "Y UW");
    }
}
