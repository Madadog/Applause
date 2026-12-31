//! **Kana into sounds**: each letter of it is a beat of Japanese, so there is
//! nothing to look up and nothing to guess, but for the lengths: `ー`, and a
//! vowel written a second time (or `う` after o, `い` after e), make the one
//! before longer.
//!
//! Chinese characters are not read: which kana one stands for depends on the
//! sentence. Singers of Japanese songs are given kana anyway.

use crate::line::{Phone, Stress};
use crate::phoneme::Phoneme as P;
use crate::text::Spelled;

/// The letters from U+3041 on, in order: one or two consonants and a vowel. The
/// small ones have the vowel they change the beat before to.
const LETTERS: [(P, P, P); 86] = {
    const X: P = P::SIL;
    const A: P = P::A;
    const I: P = P::IY;
    const U: P = P::UU;
    const E: P = P::E;
    const O: P = P::O;
    [
        (X, X, A),
        (X, X, A),
        (X, X, I),
        (X, X, I),
        (X, X, U),
        (X, X, U),
        (X, X, E),
        (X, X, E),
        (X, X, O),
        (X, X, O),
        (P::K, X, A),
        (P::G, X, A),
        (P::K, X, I),
        (P::G, X, I),
        (P::K, X, U),
        (P::G, X, U),
        (P::K, X, E),
        (P::G, X, E),
        (P::K, X, O),
        (P::G, X, O),
        (P::S, X, A),
        (P::Z, X, A),
        (P::SJ, X, I),
        (P::DJ, X, I),
        (P::S, X, U),
        (P::Z, X, U),
        (P::S, X, E),
        (P::Z, X, E),
        (P::S, X, O),
        (P::Z, X, O),
        (P::T, X, A),
        (P::D, X, A),
        (P::TJ, X, I),
        (P::DJ, X, I),
        // The small tsu: a stop for a beat.
        (P::Q, X, X),
        (P::TS, X, U),
        (P::Z, X, U),
        (P::T, X, E),
        (P::D, X, E),
        (P::T, X, O),
        (P::D, X, O),
        (P::N, X, A),
        (P::NY, X, I),
        (P::N, X, U),
        (P::N, X, E),
        (P::N, X, O),
        (P::HH, X, A),
        (P::B, X, A),
        (P::P, X, A),
        (P::XJ, X, I),
        (P::B, X, I),
        (P::P, X, I),
        (P::PH, X, U),
        (P::B, X, U),
        (P::P, X, U),
        (P::HH, X, E),
        (P::B, X, E),
        (P::P, X, E),
        (P::HH, X, O),
        (P::B, X, O),
        (P::P, X, O),
        (P::M, X, A),
        (P::M, X, I),
        (P::M, X, U),
        (P::M, X, E),
        (P::M, X, O),
        (P::Y, X, A),
        (P::Y, X, A),
        (P::Y, X, U),
        (P::Y, X, U),
        (P::Y, X, O),
        (P::Y, X, O),
        (P::DX, X, A),
        (P::DX, X, I),
        (P::DX, X, U),
        (P::DX, X, E),
        (P::DX, X, O),
        (P::W, X, A),
        (P::W, X, A),
        (X, X, I),
        (X, X, E),
        (X, X, O),
        // The n that is a beat of its own.
        (P::NG, X, X),
        (P::V, X, U),
        (P::K, X, A),
        (P::K, X, E),
    ]
};

const FIRST: u32 = 0x3041;

/// A letter of either kind as its place in [`LETTERS`].
fn letter(c: char) -> Option<usize> {
    let at = match u32::from(c) {
        // Katakana are the same letters in the same order.
        c @ 0x30a1..=0x30f6 => c - 0x60 - FIRST,
        c @ 0x3041..=0x3096 => c - FIRST,
        _ => return None,
    };
    Some(at as usize)
}

fn is_small_vowel(at: usize) -> bool {
    matches!(at, 0 | 2 | 4 | 6 | 8)
}

/// ゃ, ゅ and ょ.
fn is_small_y(at: usize) -> bool {
    matches!(at, 66 | 68 | 70)
}

/// っ: see [`LETTERS`].
const SMALL_TSU: usize = 34;

pub(crate) fn is_stretch(c: char) -> bool {
    matches!(c, 'ー' | '〜' | '～')
}

pub(crate) fn is_letter(c: char) -> bool {
    letter(c).is_some()
}

/// How many bytes at the beginning of `text` are kana.
pub fn run(text: &str) -> usize {
    match text.chars().next().and_then(letter) {
        Some(_) => text
            .find(|c| letter(c).is_none() && !is_stretch(c))
            .unwrap_or(text.len()),
        None => 0,
    }
}

/// The beats of some kana, one for each note: a small letter belongs to the one
/// before it, and a length is a note of its own.
pub fn beats(text: &str) -> Vec<&str> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (at, c) in text.char_indices() {
        let small = letter(c).is_some_and(|k| is_small_y(k) || is_small_vowel(k) || k == SMALL_TSU);
        match out.last_mut() {
            Some(last) if small => last.end = at + c.len_utf8(),
            _ => out.push(at..at + c.len_utf8()),
        }
    }
    out.into_iter().map(|r| &text[r]).collect()
}

/// The sounds of `text`, if it is nothing but kana, written into `out`, and how
/// many there were room for. Never allocates.
pub fn read(text: &str, out: &mut [Spelled]) -> Option<usize> {
    let passed = |c: char| c.is_whitespace() || matches!(c, '・' | '、' | '。');
    let known = |c: char| letter(c).is_some() || is_stretch(c) || passed(c);
    if !text.chars().any(|c| letter(c).is_some()) || !text.chars().all(known) {
        return None;
    }
    let mut n = 0;
    let mut word = Phone::WORD;
    let mut put = |n: &mut usize, what: P, begins: u8| {
        if let Some(place) = out.get_mut(*n) {
            let stress = if what.is_vowel() {
                Stress::Second
            } else {
                Stress::None
            };
            *place = Spelled {
                what,
                stress,
                longer: 1.0,
                told: None,
                begins,
            };
            *n += 1;
        }
    };
    // Everything is settled a letter late, because the small ones change the
    // beat before them.
    let mut beat: Option<(P, P, P, f32)> = None;
    let mut finish = |beat: &mut Option<(P, P, P, f32)>, next: P, n: &mut usize, word: &mut u8| {
        let (first, glide, vowel, longer) = beat.take()?;
        let mut begins = Phone::SYLLABLE | std::mem::take(word);
        // The n is made where the next sound is.
        let first = match (first, next) {
            (P::NG, P::M | P::B | P::P) => P::M,
            (P::NG, P::T | P::D | P::N | P::NY | P::DX | P::Z | P::TS | P::TJ | P::DJ) => P::N,
            (first, _) => first,
        };
        for what in [first, glide, vowel] {
            if what != P::SIL {
                put(n, what, std::mem::take(&mut begins));
            }
        }
        Some((n.saturating_sub(1), longer))
    };
    // Where a length has to be written that was only known afterwards.
    let mut lengths = [(0usize, 1.0f32); 64];
    let mut kept = 0;
    let mut keep = |done: Option<(usize, f32)>| {
        if let Some((at, longer)) = done.filter(|(_, l)| *l != 1.0) {
            if kept < lengths.len() {
                lengths[kept] = (at, longer);
                kept += 1;
            }
        }
    };
    for c in text.chars() {
        let Some(at) = letter(c) else {
            match beat.as_mut() {
                Some(b) if is_stretch(c) => b.3 += 1.0,
                _ if passed(c) => {
                    keep(finish(&mut beat, P::SIL, &mut n, &mut word));
                    word = Phone::WORD;
                }
                _ => {}
            }
            continue;
        };
        let (first, glide, vowel) = LETTERS[at];
        if let Some(b) = beat.as_mut() {
            let has_vowel = b.2 != P::SIL;
            if is_small_y(at) && has_vowel && b.0 != P::SIL {
                // し and the like have the y in them already.
                let soft = matches!(b.0, P::SJ | P::TJ | P::DJ | P::NY | P::XJ);
                b.1 = if soft { P::SIL } else { P::Y };
                b.2 = vowel;
                continue;
            }
            if is_small_vowel(at) && has_vowel {
                // う and a small vowel is w and that vowel.
                if b.0 == P::SIL && b.2 == P::UU {
                    b.0 = P::W;
                }
                b.2 = vowel;
                continue;
            }
            let again = first == P::SIL
                && has_vowel
                && (vowel == b.2 || (b.2, vowel) == (P::O, P::UU) || (b.2, vowel) == (P::E, P::IY));
            if again {
                b.3 += 1.0;
                continue;
            }
        }
        let next = if first == P::SIL { vowel } else { first };
        keep(finish(&mut beat, next, &mut n, &mut word));
        beat = Some((first, glide, vowel, 1.0));
    }
    keep(finish(&mut beat, P::SIL, &mut n, &mut word));
    for &(at, longer) in &lengths[..kept] {
        if let Some(s) = out.get_mut(at) {
            s.longer = longer;
        }
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Option<String> {
        let mut out = [Spelled::NONE; 64];
        let n = read(text, &mut out)?;
        let mut said = String::new();
        for s in &out[..n] {
            if s.begins & Phone::WORD != 0 && !said.is_empty() {
                said.push(' ');
            }
            if s.begins == Phone::SYLLABLE {
                said.push('.');
            }
            said += s.what.ipa();
            if s.longer > 1.5 {
                said.push('ː');
            }
        }
        Some(said)
    }

    #[test]
    fn each_letter_is_a_beat_and_the_small_ones_are_not() {
        assert_eq!(said("さくら").unwrap(), "sa.kɯ.ɾa");
        assert_eq!(said("サクラ").unwrap(), "sa.kɯ.ɾa");
        assert_eq!(said("きょう").unwrap(), "kjoː");
        assert_eq!(said("しゃしん").unwrap(), "ɕa.ɕi.ŋ");
        assert_eq!(said("がっこう").unwrap(), "ɡa.ʔ.koː");
        assert_eq!(said("ラーメン").unwrap(), "ɾaː.me.ŋ");
        assert_eq!(said("さんま しんじ").unwrap(), "sa.m.ma ɕi.n.dʑi");
        assert_eq!(said("ファウィティ").unwrap(), "ɸa.wi.ti");
        assert_eq!(said("ひゃく").unwrap(), "ça.kɯ");
        assert_eq!(said("ヴ").unwrap(), "vɯ");
    }

    #[test]
    fn a_word_is_shared_out_a_beat_to_a_note() {
        assert_eq!(
            beats("きゃっとラーメン"),
            ["きゃっ", "と", "ラ", "ー", "メ", "ン"]
        );
        assert_eq!(run("さくら!"), 9);
        assert_eq!(run("sa"), 0);
        assert_eq!(LETTERS[SMALL_TSU].0, P::Q);
        assert_eq!(letter('っ'), Some(SMALL_TSU));
    }

    #[test]
    fn anything_else_is_not_kana() {
        for text in ["", " ", "ー", "sakura", "桜", "さくら!", "さkura", "1"] {
            assert_eq!(said(text), None, "{text}");
        }
        let mut short = [Spelled::NONE; 3];
        assert_eq!(read("さくらさくら", &mut short), Some(3));
        assert_eq!(read("あ", &mut []), Some(0));
        let long = "らーん".repeat(400);
        assert!(read(&long, &mut [Spelled::NONE; 64]).is_some());
    }
}
