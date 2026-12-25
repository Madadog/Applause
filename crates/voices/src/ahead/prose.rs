//! **What is said, taken apart** the way the statistical voices were taught:
//! sounds in syllables, those in words, those in phrases between two breaths.
//! They ask where in all that a sound is before they decide what it is like.

use std::ops::Range;

use applause_speech::{Phone, Phoneme, Stress};

#[derive(Debug, Default)]
pub(crate) struct Prose {
    /// With a silence before the first and after the last.
    pub sounds: Vec<Sound>,
    pub syllables: Vec<Syllable>,
    pub words: Vec<Word>,
    /// The words of each.
    pub phrases: Vec<Range<usize>>,
}

#[derive(Debug)]
pub(crate) struct Sound {
    pub what: Phoneme,
    /// Silence is in none.
    pub syllable: Option<usize>,
}

#[derive(Debug)]
pub(crate) struct Syllable {
    pub word: usize,
    pub sounds: Range<usize>,
    pub stress: Stress,
    /// Whether the melody does something here.
    pub accent: bool,
}

#[derive(Debug)]
pub(crate) struct Word {
    pub phrase: usize,
    pub syllables: Range<usize>,
    /// What kind of word it is, if it is one of the small ones.
    pub class: &'static str,
}

/// The small words of English by how they sound when nothing is made of them;
/// there are no letters left by the time they come here.
const SMALL: &[(&str, &[&[Phoneme]])] = {
    use Phoneme as P;
    &[
        (
            "det",
            &[
                &[P::DH, P::AX],
                &[P::DH, P::IY],
                &[P::AX],
                &[P::AX, P::N],
                &[P::AE, P::N],
                &[P::DH, P::IH, P::S],
            ],
        ),
        ("to", &[&[P::T, P::AX], &[P::T, P::UW], &[P::T, P::UH]]),
        (
            "in",
            &[
                &[P::IH, P::N],
                &[P::AX, P::V],
                &[P::AH, P::V],
                &[P::F, P::AO, P::R],
                &[P::F, P::ER],
                &[P::AA, P::N],
                &[P::AO, P::N],
                &[P::DH, P::AE, P::T],
                &[P::W, P::IH, P::DH],
                &[P::B, P::AY],
                &[P::AE, P::T],
                &[P::F, P::R, P::AH, P::M],
                &[P::AE, P::Z],
                &[P::IH, P::F],
            ],
        ),
        (
            "cc",
            &[
                &[P::AX, P::N, P::D],
                &[P::AE, P::N, P::D],
                &[P::B, P::AH, P::T],
                &[P::AO, P::R],
            ],
        ),
        (
            "aux",
            &[
                &[P::IH, P::Z],
                &[P::AE, P::M],
                &[P::AA, P::R],
                &[P::W, P::AA, P::Z],
                &[P::W, P::AH, P::Z],
                &[P::W, P::ER],
                &[P::HH, P::AE, P::Z],
                &[P::HH, P::AE, P::V],
                &[P::HH, P::AE, P::D],
                &[P::B, P::IY],
            ],
        ),
        (
            "md",
            &[
                &[P::W, P::IH, P::L],
                &[P::K, P::AE, P::N],
                &[P::W, P::UH, P::D],
                &[P::K, P::UH, P::D],
                &[P::SH, P::UH, P::D],
            ],
        ),
        (
            "pps",
            &[
                &[P::HH, P::ER],
                &[P::HH, P::IH, P::Z],
                &[P::DH, P::EH, P::R],
                &[P::IH, P::T, P::S],
                &[P::AW, P::ER],
            ],
        ),
        (
            "wp",
            &[
                &[P::HH, P::UW],
                &[P::W, P::AH, P::T],
                &[P::W, P::EH, P::R],
                &[P::HH, P::AW],
                &[P::W, P::EH, P::N],
            ],
        ),
    ]
};

fn class(sounds: &[Sound]) -> &'static str {
    let same = |small: &[Phoneme]| small.iter().copied().eq(sounds.iter().map(|s| s.what));
    let found = SMALL.iter().find(|(_, all)| all.iter().any(|s| same(s)));
    found.map_or("content", |(class, _)| class)
}

impl Prose {
    pub fn of(phones: &[Phone]) -> Self {
        let mut out = Self::default();
        let silence = || Sound {
            what: Phoneme::SIL,
            syllable: None,
        };
        out.sounds.push(silence());
        let mut begins = Phone::PHRASE;
        let mut has_vowel = false;
        for p in phones {
            if p.what.is_pause() {
                out.sounds.push(silence());
                begins = Phone::PHRASE;
                continue;
            }
            begins |= p.begins;
            let at = out.sounds.len();
            if p.what.is_vowel() && has_vowel {
                begins |= Phone::SYLLABLE;
            }
            if begins & Phone::PHRASE != 0 {
                out.phrases.push(out.words.len()..out.words.len());
                begins |= Phone::WORD;
            }
            if begins & Phone::WORD != 0 {
                let phrase = out.phrases.len() - 1;
                out.phrases[phrase].end += 1;
                out.words.push(Word {
                    phrase,
                    syllables: out.syllables.len()..out.syllables.len(),
                    class: "content",
                });
                begins |= Phone::SYLLABLE;
            }
            if begins & Phone::SYLLABLE != 0 {
                let word = out.words.len() - 1;
                out.words[word].syllables.end += 1;
                out.syllables.push(Syllable {
                    word,
                    sounds: at..at,
                    stress: Stress::None,
                    accent: false,
                });
                has_vowel = false;
            }
            begins = 0;
            has_vowel |= p.what.is_vowel();
            let syllable = out.syllables.len() - 1;
            let its = &mut out.syllables[syllable];
            its.sounds.end = at + 1;
            its.stress = its.stress.max(p.stress);
            out.sounds.push(Sound {
                what: p.what,
                syllable: Some(syllable),
            });
        }
        out.sounds.push(silence());
        for w in &mut out.words {
            let its = &out.syllables[w.syllables.clone()];
            let (first, last) = (its[0].sounds.start, its[its.len() - 1].sounds.end);
            w.class = class(&out.sounds[first..last]);
        }
        for i in 0..out.syllables.len() {
            let word = &out.words[out.syllables[i].word];
            let leaned = out.syllables[i].stress == Stress::First && word.class == "content";
            let last = word.syllables.end == i + 1
                && out.phrases[word.phrase].end == out.syllables[i].word + 1;
            out.syllables[i].accent = leaned || last;
        }
        out
    }

    /// The syllables of a phrase.
    pub fn syllables_of(&self, phrase: usize) -> Range<usize> {
        let words = &self.phrases[phrase];
        let (first, last) = (&self.words[words.start], &self.words[words.end - 1]);
        first.syllables.start..last.syllables.end
    }

    /// The sounds of a phrase.
    pub fn sounds_of(&self, phrase: usize) -> Range<usize> {
        let its = self.syllables_of(phrase);
        self.syllables[its.start].sounds.start..self.syllables[its.end - 1].sounds.end
    }

    /// Which word of all and which phrase a sound is in.
    pub fn place(&self, sound: usize) -> Option<(usize, usize, usize)> {
        let syllable = self.sounds.get(sound)?.syllable?;
        let word = self.syllables[syllable].word;
        Some((syllable, word, self.words[word].phrase))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_comes_apart_into_what_it_is_made_of() {
        let line = applause_speech::say("The captain, and his dog.");
        let prose = Prose::of(&line.phones);
        assert_eq!((prose.phrases.len(), prose.words.len()), (2, 5));
        let classes: Vec<&str> = prose.words.iter().map(|w| w.class).collect();
        assert_eq!(classes, ["det", "content", "cc", "pps", "content"]);
        assert_eq!(prose.words[1].syllables.len(), 2);
        let accents: Vec<bool> = prose.syllables.iter().map(|s| s.accent).collect();
        assert_eq!(accents, [false, true, true, false, false, true]);
        assert!(prose.sounds[0].syllable.is_none());
        assert_eq!(prose.place(1), Some((0, 0, 0)));
        assert!(prose.sounds.last().unwrap().what.is_pause());
        // Nothing but sounds: every vowel is a syllable.
        use Phoneme as P;
        let bare = [P::S, P::AA, P::L, P::IY].map(Phone::new);
        assert_eq!(Prose::of(&bare).syllables.len(), 2);
        assert_eq!(Prose::of(&[]).sounds.len(), 2);
    }
}
