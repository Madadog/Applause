//! **A text as somebody would say it**: from the [pieces](crate::text) of it to
//! a [`Line`], with the sounds changed as they are when words run together, the
//! rhythm of English and its melody.
//!
//! # Rhythm
//!
//! The rules of D. H. Klatt, "Synthesis by rule of segmental durations in
//! English sentences" (1979): every sound has the length it inherently has and
//! one it cannot be squeezed under, and what surrounds it stretches or squeezes
//! what is between. They are numbered below as they are there.
//!
//! # Melody
//!
//! Semitones from the speaker's own pitch. The line slopes down over a phrase;
//! each word that matters puts a peak on its stressed vowel, each a little lower
//! than the last; and what happens on the last of them and after it says whether
//! that was the end (it falls), a comma (it dips and comes up a little) or a
//! question (it starts low and goes up, unless the question began with one of
//! the words that say so themselves). After J. Pierrehumbert, "Synthesizing
//! intonation" (1981), in outline.

use crate::english;
use crate::line::{Bend, Line, Phone, Stress, Word};
use crate::phoneme::{Kind, Phoneme};
use crate::syllable;
use crate::text::{self, Piece, Spelled, Tune};

/// Words that are passed over lightly.
const LIGHT: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "nor", "of", "to", "in", "on", "at", "by", "for", "from",
    "with", "as", "than", "that", "is", "am", "are", "was", "were", "be", "been", "do", "does",
    "did", "have", "has", "had", "can", "could", "will", "would", "shall", "should", "may",
    "might", "must", "i", "you", "he", "she", "it", "we", "they", "me", "him", "her", "us", "them",
    "my", "your", "his", "its", "our", "their", "if", "so", "some", "i'm", "it's", "you're",
    "i'll", "into", "there",
];

/// Questions that begin with one of these fall at the end.
const ASKING: &[&str] = &[
    "who", "what", "when", "where", "why", "how", "which", "whose", "whom",
];

/// Seconds of nothing at a comma, and after a sentence.
const SHORT_PAUSE: f32 = 0.2;
const LONG_PAUSE: f32 = 0.42;

/// What is known of a sound only until the rhythm has been worked out.
#[derive(Clone, Copy)]
struct Place {
    /// Which word, and whether that one matters.
    word: usize,
    matters: bool,
    strong: bool,
    longer: f32,
}

/// What `text` sounds like, said at an ordinary speed. Empty if there is
/// nothing in it to say. Longer than [`Line::MOST`] sounds is cut off.
pub fn say(text: &str) -> Line {
    let pieces = text::read(text);
    let mut line = Line::default();
    let mut places: Vec<Place> = Vec::new();
    // Where each phrase ends, and how.
    let mut ends: Vec<(usize, Tune, bool)> = Vec::new();
    let mut asks = None;

    for (k, piece) in pieces.iter().enumerate() {
        let (mut sounds, at, strong, word) = match piece {
            Piece::Pause { tune, .. } => {
                if line.phones.last().is_some_and(|p| !p.what.is_pause()) {
                    ends.push((line.phones.len(), *tune, asks == Some(true)));
                    asks = None;
                    let mut p = Phone::new(Phoneme::SIL);
                    p.long = match tune {
                        Tune::Goes => SHORT_PAUSE,
                        _ => LONG_PAUSE,
                    };
                    line.phones.push(p);
                    places.push(Place {
                        word: usize::MAX,
                        matters: false,
                        strong: false,
                        longer: 1.0,
                    });
                }
                continue;
            }
            Piece::Sounds { sounds, at } => (sounds.clone(), at, false, ""),
            Piece::Word { word, at, strong } => (lookup(word), at, *strong, &**word),
        };
        if sounds.is_empty() {
            continue;
        }
        let next = pieces.get(k + 1).and_then(|p| match p {
            Piece::Word { word, .. } => lookup(word).first().map(|s| s.what),
            Piece::Sounds { sounds, .. } => sounds.first().map(|s| s.what),
            Piece::Pause { .. } => None,
        });
        let light = LIGHT.contains(&word) && !strong && next.is_some();
        if !word.is_empty() {
            if light {
                weaken(word, &mut sounds, next);
            }
            for s in &mut sounds {
                s.what = match (s.what, s.stress) {
                    (Phoneme::AH, Stress::None) => Phoneme::AX,
                    (Phoneme::ER, Stress::None) => Phoneme::AXR,
                    (what, _) => what,
                };
            }
        }
        syllable::divide(&mut sounds);
        asks = asks.or(Some(ASKING.contains(&word)));
        let from = line.phones.len();
        for s in &sounds {
            if line.phones.len() >= Line::MOST {
                break;
            }
            line.phones.push(Phone {
                what: s.what,
                stress: s.stress,
                long: 0.0,
                begins: s.begins,
            });
            places.push(Place {
                word: line.words.len(),
                matters: !light,
                strong,
                longer: s.longer,
            });
        }
        if let Some(first) = line.phones.get_mut(from) {
            first.begins |= Phone::WORD | Phone::SYLLABLE;
        }
        line.words.push(Word {
            text: at.clone(),
            phones: from..line.phones.len(),
        });
    }
    if line.phones.last().is_some_and(|p| p.what.is_pause()) {
        line.phones.pop();
        places.pop();
    } else if !line.phones.is_empty() {
        ends.push((line.phones.len(), Tune::Ends, asks == Some(true)));
    }
    ends.dedup_by_key(|e| e.0);
    if line.phones.is_empty() {
        return Line::default();
    }
    run_together(&mut line.phones, &places, &line.words, &pieces);
    let mut from = 0;
    for (to, tune, asked) in ends {
        let to = to.min(line.phones.len());
        if from >= to {
            break;
        }
        line.phones[from].begins |= Phone::PHRASE;
        rhythm(&mut line.phones, &places, from..to);
        melody(&mut line, &places, from..to, tune, asked);
        // Past the pause.
        from = to + 1;
    }
    line.melody.truncate(Line::MOST_BENDS);
    line
}

fn lookup(word: &str) -> Vec<Spelled> {
    english::say(word)
        .iter()
        .map(|(what, stress)| Spelled {
            what,
            stress,
            longer: 1.0,
            told: None,
            begins: 0,
        })
        .collect()
}

/// A little word on its way to the next one.
fn weaken(word: &str, sounds: &mut [Spelled], next: Option<Phoneme>) {
    let vowel = next.is_some_and(Phoneme::is_vowel);
    for s in sounds.iter_mut() {
        s.stress = Stress::None;
    }
    let to = match (word, vowel) {
        ("the", true) => Phoneme::IY,
        ("to", true) | ("you", _) | ("do", _) => Phoneme::UW,
        (
            "a" | "the" | "to" | "of" | "and" | "an" | "than" | "that" | "from" | "was" | "can"
            | "as" | "at" | "some" | "them" | "but" | "must",
            _,
        ) => Phoneme::AX,
        ("for" | "your" | "or", _) => return,
        _ => return,
    };
    if let Some(v) = sounds.iter_mut().find(|s| s.what.is_vowel()) {
        v.what = to;
    }
}

/// What happens to sounds between others: an American t between vowels is a
/// tap, and an l after a vowel a dark one. What was typed in brackets is left
/// alone.
fn run_together(phones: &mut [Phone], places: &[Place], words: &[Word], pieces: &[Piece]) {
    let typed: Vec<bool> = pieces
        .iter()
        .filter_map(|p| match p {
            Piece::Word { word, .. } => (!lookup(word).is_empty()).then_some(false),
            Piece::Sounds { .. } => Some(true),
            Piece::Pause { .. } => None,
        })
        .collect();
    for k in 1..phones.len() {
        let (before, p) = (phones[k - 1], phones[k]);
        let after = phones.get(k + 1).copied();
        let word = places[k].word;
        if word >= words.len() || typed.get(word) == Some(&true) {
            continue;
        }
        let rings = before.what.is_vowel() || before.what == Phoneme::R;
        match p.what {
            Phoneme::T | Phoneme::D => {
                let next = after.is_some_and(|a| a.what.is_vowel() && a.stress == Stress::None);
                // Within a word, or at the end of one that runs on into the next.
                let leaves = after.is_some_and(|a| !a.is_start_of(Phone::WORD))
                    || !p.is_start_of(Phone::WORD);
                if rings && next && leaves && !p.is_start_of(Phone::WORD) {
                    phones[k].what = Phoneme::DX;
                }
            }
            Phoneme::L if before.what.is_vowel() && !p.is_start_of(Phone::SYLLABLE) => {
                phones[k].what = Phoneme::LX;
            }
            _ => {}
        }
    }
}

fn rhythm(phones: &mut [Phone], places: &[Place], range: std::ops::Range<usize>) {
    let (from, to) = (range.start, range.end);
    let get = |k: usize| (k >= from && k < to).then(|| phones[k]);
    let mut longs = Vec::with_capacity(to - from);
    // Where the last syllable of the phrase has its vowel.
    let last = (from..to).rev().find(|k| phones[*k].what.is_vowel());
    for k in from..to {
        let p = phones[k];
        let place = places[k];
        let sound = p.what.sound();
        let (long, mut least) = (f32::from(sound.long), f32::from(sound.least));
        let same_word = |j: usize| j >= from && j < to && places[j].word == place.word;
        let mut by = 1.0f32;
        let vowel = p.what.is_vowel();
        let next = k.checked_add(1).and_then(get);
        let before = k.checked_sub(1).and_then(get);
        let vowels_in = |r: std::ops::Range<usize>| {
            r.filter(|j| same_word(*j) && phones[*j].what.is_vowel())
                .count()
        };
        let (earlier, later) = (vowels_in(from..k), vowels_in(k + 1..to));
        // 2: the end of a clause draws out its last vowel and what follows.
        let final_syllable = last.is_some_and(|l| k >= l);
        if final_syllable && (vowel || p.what.is_sonorant()) {
            by *= 1.4;
        }
        if vowel {
            // 3: and every other is shorter for not being there.
            if !final_syllable {
                by *= 0.6;
            }
            // 4, 5: not at the end of the word; one of several in it.
            if later > 0 {
                by *= 0.85;
            }
            if earlier + later > 0 {
                by *= 0.8;
            }
        } else if !p.is_start_of(Phone::WORD) {
            // 6
            by *= 0.85;
        }
        // 7: not leaned on.
        let leaned = match vowel {
            true => p.stress != Stress::None,
            // The consonants in front of a stressed vowel are part of it.
            false => (k + 1..to)
                .take_while(|j| !phones[*j].is_start_of(Phone::SYLLABLE))
                .chain((from..k).rev().take(2))
                .find(|j| phones[*j].what.is_vowel())
                .is_some_and(|j| phones[j].stress != Stress::None),
        };
        if !leaned {
            least *= 0.5;
            by *= match p.what.kind() {
                Kind::Vowel | Kind::Diphthong if earlier > 0 && later > 0 => 0.5,
                Kind::Vowel | Kind::Diphthong => 0.7,
                Kind::Glide if next.is_some_and(|n| n.what.is_vowel()) => 0.4,
                _ => 0.7,
            };
        }
        // 8
        if place.strong {
            by *= 1.4;
        }
        if vowel {
            // 9: the consonant after a vowel says how long it is.
            let after = (k + 1 < to && same_word(k + 1)).then(|| phones[k + 1]);
            let of = match after {
                None => 1.2,
                Some(a) => match (a.what.kind(), a.what.is_voiced()) {
                    (Kind::Fricative, true) => 1.6,
                    (Kind::Stop, true) => 1.2,
                    (Kind::Nasal, _) => 0.85,
                    (Kind::Stop | Kind::Affricate, false) => 0.7,
                    _ => 1.0,
                },
            };
            by *= match final_syllable {
                true => of,
                false => 0.7 + 0.3 * of,
            };
            // 10
            if next.is_some_and(|n| n.what.is_vowel()) {
                by *= 1.2;
            }
            if before.is_some_and(|b| b.what.is_vowel()) {
                by *= 0.7;
            }
        } else {
            let consonant = |o: Option<Phone>| o.is_some_and(|o| !o.what.is_vowel());
            by *= match (consonant(before), consonant(next)) {
                (true, true) => 0.5,
                (false, false) => 1.0,
                _ => 0.7,
            };
        }
        let mut ms = least + (long - least).max(0.0) * by;
        if p.what.kind() == Kind::Stop
            && !p.what.is_voiced()
            && next.is_some_and(|n| n.what.is_vowel() || n.what.kind() == Kind::Glide)
        {
            // The breath between its opening and the voice is counted with it.
            let after_s = before.is_some_and(|b| b.what == Phoneme::S);
            ms += match (after_s && !p.is_start_of(Phone::SYLLABLE), leaned) {
                (true, _) => 0.0,
                (_, true) => 32.0,
                _ => 14.0,
            };
        }
        longs.push((ms.max(least) * place.longer / 1000.0).clamp(0.015, 4.0));
    }
    for (p, long) in phones[from..to].iter_mut().zip(longs) {
        p.long = long;
    }
}

fn melody(
    line: &mut Line,
    places: &[Place],
    range: std::ops::Range<usize>,
    tune: Tune,
    asked: bool,
) {
    let (from, to) = (range.start, range.end);
    let phones = &line.phones;
    let seconds: f32 = phones[from..to].iter().map(|p| p.long).sum();
    let mut when = Vec::with_capacity(to - from);
    let mut t = 0.0;
    for p in &phones[from..to] {
        when.push(t / seconds.max(0.01));
        t += p.long;
    }
    let rises = tune == Tune::Asks && !asked;
    let (top, slope, size) = match tune {
        Tune::Goes => (1.0, -1.5, 1.0),
        Tune::Ends => (1.0, -3.0, 1.0),
        Tune::Asks if rises => (0.5, -0.5, 0.7),
        Tune::Asks => (1.5, -3.0, 1.25),
        Tune::Calls => (2.0, -3.5, 1.5),
    };
    let base = |k: usize| top + slope * when[k - from];
    let vowels: Vec<usize> = (from..to).filter(|k| phones[*k].what.is_vowel()).collect();
    let mut peaks: Vec<usize> = (vowels.iter().copied())
        .filter(|k| places[*k].matters && phones[*k].stress == Stress::First)
        .collect();
    if peaks.is_empty() {
        peaks.extend(vowels.last());
    }
    let mut out: Vec<Bend> = Vec::new();
    let mut put = |phone: usize, through: f32, semis: f32| {
        out.push(Bend {
            phone: phone as u16,
            through,
            semis,
        });
    };
    put(from, 0.0, top - 0.5);
    for (n, &k) in peaks.iter().enumerate() {
        let last = n + 1 == peaks.len();
        let next = vowels.iter().copied().find(|v| *v > k);
        let fall = n as f32 / peaks.len() as f32;
        let strong = if places[k].strong { 2.5 } else { 0.0 };
        let high = (4.0 - 1.4 * fall) * size + strong;
        if !last {
            put(k, 0.0, base(k) + 0.35 * high);
            put(k, 0.65, base(k) + high);
            if let Some(v) = next {
                put(v, 0.6, base(v) + 0.3);
            }
            continue;
        }
        let end = to - 1;
        if rises {
            put(k, 0.0, -1.0);
            put(k, 0.4, -1.8);
            put(end, 1.0, 6.5);
            continue;
        }
        put(k, 0.0, base(k) + 0.5 * high);
        put(k, 0.3, base(k) + high);
        match (tune, next) {
            (Tune::Goes, None) => {
                put(k, 0.8, base(k) - 1.0);
                put(end, 1.0, base(end) + 1.5);
            }
            (Tune::Goes, Some(v)) => {
                put(v, 0.3, base(v) - 1.0);
                put(end, 1.0, base(end) + 1.5);
            }
            (_, None) => {
                put(k, 0.95, base(k) - 2.5);
                put(end, 1.0, -4.5);
            }
            (_, Some(v)) => {
                put(v, 0.4, base(v) - 2.0);
                put(end, 1.0, -4.5);
            }
        }
    }
    // In order, whatever overlapped.
    out.sort_by(|a, b| {
        (a.phone, a.through)
            .partial_cmp(&(b.phone, b.through))
            .expect("numbers")
    });
    line.melody.extend(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_run_together_as_they_do() {
        let is = [
            ("the apple", "DH IY0 AE1 P AX0 LX"),
            ("the pear", "DH AX0 P EH1 R"),
            ("water", "W AO1 DX AXR0"),
            ("little", "L IH1 DX AX0 LX"),
            ("[W AO1 T ER0]", "W AO1 T ER0"),
            ("tell", "T EH1 LX"),
        ];
        for (text, want) in is {
            assert_eq!(say(text).spelled(), want, "{text}");
        }
    }

    #[test]
    fn talk_is_about_as_fast_as_people_talk() {
        let line =
            say("The quick brown fox jumps over the lazy dog, and then it sleeps in the sun.");
        let syllables = line.phones.iter().filter(|p| p.what.is_vowel()).count();
        let rate = syllables as f32 / line.seconds();
        assert!((3.2..5.5).contains(&rate), "{rate} syllables a second");
        assert!(line.phones.iter().all(|p| p.long >= 0.015));
    }

    #[test]
    fn the_end_of_a_phrase_is_drawn_out_and_a_short_vowel_is_short() {
        let long = |text: &str, n: usize| {
            let line = say(text);
            let v = line.phones.iter().filter(|p| p.what.is_vowel()).nth(n);
            v.unwrap().long
        };
        assert!(long("bead", 0) > 1.4 * long("beat", 0));
        assert!(long("a big dog", 2) > long("a dog bit", 1));
        assert!(long("banana", 1) > 2.0 * long("banana", 0));
    }

    /// The melody at the end of a line, and the highest of it.
    fn tune(text: &str) -> (f32, f32) {
        let line = say(text);
        let most = line.melody.iter().map(|b| b.semis).fold(f32::MIN, f32::max);
        (line.melody.last().unwrap().semis, most)
    }

    #[test]
    fn a_question_goes_up_and_a_statement_down() {
        assert!(tune("You are going home.").0 < -3.0);
        assert!(tune("You are going home?").0 > 4.0);
        assert!(tune("Where are you going?").0 < -3.0);
        let comma = say("First this, then that.");
        let pause = comma.phones.iter().position(|p| p.what.is_pause()).unwrap();
        let before = comma.melody.iter().rfind(|b| usize::from(b.phone) < pause);
        assert!(before.unwrap().semis > -1.5);
        assert!(tune("I said *never*.").1 > tune("I said never.").1 + 1.0);
        assert!(tune("Stop!").1 > tune("Stop.").1);
    }

    #[test]
    fn every_line_is_in_order_and_bounded_whatever_is_typed() {
        let long = "word ".repeat(3000);
        for text in [
            "",
            "[",
            "?!?!",
            "\u{1F600} hi",
            "1/0 $ - %",
            "a [b] c",
            &long,
            "\n\n",
        ] {
            let line = say(text);
            assert!(line.phones.len() <= Line::MOST);
            assert!(line.melody.len() <= Line::MOST_BENDS);
            assert!(line.seconds().is_finite());
            let order = |b: &Bend| (b.phone, b.through);
            assert!(line.melody.windows(2).all(|w| order(&w[0]) <= order(&w[1])));
            assert!(line
                .melody
                .iter()
                .all(|b| usize::from(b.phone) < line.phones.len()));
            for w in &line.words {
                assert!(text.get(w.text.clone()).is_some());
                assert!(w.phones.end <= line.phones.len());
            }
        }
    }
}
