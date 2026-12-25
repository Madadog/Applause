//! **How an English word is said**: every word of the CMU Pronouncing
//! Dictionary as it has it, and any other by rules learned from those.
//!
//! `data/english.bin` is made by `examples/pack_dictionary.rs`, which explains
//! how. It is read where it lies: nothing is unpacked, nothing is worked out at
//! the start, and looking up a word allocates nothing, so a note can be given a
//! word on the audio thread.
//!
//! In the file, one after the other, numbers little end first:
//!
//! * how many *chunks* (what one letter says: none, one or two sounds), and two
//!   bytes for each;
//! * how many nodes the trees have, and five bytes for each: from the top, five
//!   bits of letter, five of how many children, ten of chunk and twenty of where
//!   the first child is. The first node is above all the letters. Each step down
//!   looks at the letter in another [place](LOOKS);
//! * the lengths of the codes for the sounds, one byte each, for a canonical
//!   Huffman code;
//! * the words the trees get wrong, in order, in [blocks](BLOCK): how many, how
//!   many bytes, where each block begins (three bytes each), and the words: four
//!   bits of how much is the same as in the word before, the other letters in
//!   five bits each to a nought, and the sounds in their codes to a nought;
//! * in the same way, the beginnings of words: what the first syllable or two
//!   usually sound like, where the trees cannot tell from so few letters.

use std::sync::OnceLock;

use crate::line::Stress;
use crate::phoneme::Phoneme;

/// The letters a word can have, numbered from 1. 0 is past either end of it.
pub const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz'-.";
/// The places looked at, one after another, from the letter that is being said.
/// One is no letter: [`LEANED`], whether the word has been leaned on yet, which
/// is how a word comes to be leaned on once.
pub const LOOKS: &[i8] = &[0, 1, -1, LEANED, 2, -2, 3, -3, 4, -4, 5];
pub const LEANED: i8 = i8::MAX;
/// Words to a block.
pub const BLOCK: usize = 24;
/// The most letters in a word, and the most sounds.
pub const LONGEST_WORD: usize = 36;
pub const MOST_SOUNDS: usize = 48;

/// A sound and how it is leaned on is one symbol. The consonants, from 1:
const CONSONANTS: [Phoneme; 24] = {
    use Phoneme as P;
    [
        P::P,
        P::B,
        P::T,
        P::D,
        P::K,
        P::G,
        P::CH,
        P::JH,
        P::F,
        P::V,
        P::TH,
        P::DH,
        P::S,
        P::Z,
        P::SH,
        P::ZH,
        P::HH,
        P::M,
        P::N,
        P::NG,
        P::L,
        P::R,
        P::W,
        P::Y,
    ]
};
/// And the vowels after them, three symbols each.
const VOWELS: [Phoneme; 15] = {
    use Phoneme as P;
    [
        P::AA,
        P::AE,
        P::AH,
        P::AO,
        P::AW,
        P::AY,
        P::EH,
        P::ER,
        P::EY,
        P::IH,
        P::IY,
        P::OW,
        P::OY,
        P::UH,
        P::UW,
    ]
};
/// How many symbols there are, from 1.
pub const SYMBOLS: usize = CONSONANTS.len() + 3 * VOWELS.len();

/// What a symbol stands for.
pub fn sound(symbol: u8) -> (Phoneme, Stress) {
    let k = usize::from(symbol).saturating_sub(1);
    match k.checked_sub(CONSONANTS.len()) {
        None => (CONSONANTS[k], Stress::None),
        Some(v) => {
            let stress = [Stress::None, Stress::First, Stress::Second][v % 3];
            (VOWELS[(v / 3).min(VOWELS.len() - 1)], stress)
        }
    }
}

/// The symbol for a sound as the dictionary writes it, `AH0`.
pub fn symbol(name: &str) -> Option<u8> {
    let bare = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let p = Phoneme::from_arpa(bare)?;
    if let Some(k) = CONSONANTS.iter().position(|c| *c == p) {
        return Some(k as u8 + 1);
    }
    let v = VOWELS.iter().position(|v| *v == p)?;
    let stress = name[bare.len()..].parse::<usize>().unwrap_or(0).min(2);
    Some((CONSONANTS.len() + v * 3 + stress + 1) as u8)
}

/// Whether a word has been leaned on, by the last symbol that was a vowel: 0
/// before there is one, 1 while none was leaned on, 2 from then on.
pub fn leaned(before: u8, symbol: u8) -> u8 {
    match usize::from(symbol).checked_sub(CONSONANTS.len() + 1) {
        None => before,
        Some(v) if v % 3 == 1 => 2,
        Some(_) => before.max(1),
    }
}

/// What there is at the place `off` from the `i`th letter: the number of the
/// letter, or for [`LEANED`] what that was given as.
#[inline]
pub fn at(letters: &[u8], i: usize, off: i8, leaned: u8) -> u8 {
    if off == LEANED {
        return leaned;
    }
    i.checked_add_signed(isize::from(off))
        .and_then(|k| letters.get(k))
        .copied()
        .unwrap_or(0)
}

/// Canonical codes for these lengths: the code and how many bits of it.
pub fn codes(lengths: &[u8]) -> Vec<(u32, u8)> {
    let mut out = vec![(0, 0); lengths.len()];
    let mut code = 0;
    for long in 1..=15 {
        for (k, _) in lengths.iter().enumerate().filter(|(_, l)| **l == long) {
            out[k] = (code, long);
            code += 1;
        }
        code <<= 1;
    }
    out
}

/// A word's sounds, without allocating.
#[derive(Clone, Copy)]
pub struct Said {
    symbols: [u8; MOST_SOUNDS],
    len: usize,
}

impl Said {
    const NONE: Said = Said {
        symbols: [0; MOST_SOUNDS],
        len: 0,
    };

    fn push(&mut self, symbol: u8) {
        if self.len < MOST_SOUNDS {
            self.symbols[self.len] = symbol;
            self.len += 1;
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (Phoneme, Stress)> + '_ {
        self.symbols[..self.len].iter().map(|s| sound(*s))
    }
}

/// Words written down in order, in blocks.
struct Words {
    count: usize,
    blocks: &'static [u8],
    text: &'static [u8],
}

impl Words {
    fn block(&self, k: usize) -> Bits {
        let b = &self.blocks[k * 3..k * 3 + 3];
        let at = usize::from(b[0]) | usize::from(b[1]) << 8 | usize::from(b[2]) << 16;
        Bits {
            bytes: self.text,
            at: at * 8,
        }
    }
}

/// A packed dictionary.
pub struct Reader {
    chunks: &'static [u8],
    nodes: &'static [u8],
    /// For each length of code: the first code, the first place in `order`, and
    /// how many there are.
    lengths: [(u32, u16, u16); 16],
    order: [u8; SYMBOLS + 1],
    words: Words,
    beginnings: Words,
}

struct Bits {
    bytes: &'static [u8],
    at: usize,
}

impl Bits {
    #[inline]
    fn bit(&mut self) -> u32 {
        let byte = self.bytes.get(self.at / 8).copied().unwrap_or(0);
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        u32::from(bit)
    }

    #[inline]
    fn take(&mut self, n: usize) -> u32 {
        (0..n).fold(0, |v, _| v << 1 | self.bit())
    }
}

impl Reader {
    pub fn new(bytes: &'static [u8]) -> Self {
        let mut rest = bytes;
        let mut take = |n: usize| {
            let (a, b) = rest.split_at(n);
            rest = b;
            a
        };
        let word = |b: &[u8]| u32::from_le_bytes(b.try_into().expect("four")) as usize;
        let n = word(take(4));
        let chunks = take(n * 2);
        let n = word(take(4));
        let nodes = take(n * 5);
        let long = take(SYMBOLS + 1);
        let mut list = || {
            let count = word(take(4));
            let size = word(take(4));
            Words {
                count,
                blocks: take(count.div_ceil(BLOCK) * 3),
                text: take(size),
            }
        };
        let (words, beginnings) = (list(), list());

        let mut order = [0; SYMBOLS + 1];
        let mut lengths = [(0, 0, 0); 16];
        let (mut code, mut k) = (0, 0);
        for (l, slot) in lengths.iter_mut().enumerate().skip(1) {
            let first = k;
            for (s, _) in long.iter().enumerate().filter(|(_, x)| **x as usize == l) {
                order[k] = s as u8;
                k += 1;
            }
            *slot = (code, first as u16, (k - first) as u16);
            code = (code + (k - first) as u32) << 1;
        }
        Self {
            chunks,
            nodes,
            lengths,
            order,
            words,
            beginnings,
        }
    }

    /// The one that comes with this crate. The first asking reads the two
    /// hundred bytes in front of it; the rest is read as it is wanted.
    pub fn get() -> &'static Reader {
        static READER: OnceLock<Reader> = OnceLock::new();
        READER.get_or_init(|| Reader::new(include_bytes!("../data/english.bin")))
    }

    fn node(&self, k: usize) -> (u8, usize, usize, usize) {
        let mut b = [0; 8];
        b[..5].copy_from_slice(&self.nodes[k * 5..k * 5 + 5]);
        let n = u64::from_le_bytes(b);
        let part = |from: u32, bits: u32| (n >> from & ((1 << bits) - 1)) as usize;
        (part(35, 5) as u8, part(30, 5), part(20, 10), part(0, 20))
    }

    /// What the trees say. `more`: there are letters to come, and nobody knows
    /// which, so what is usual has to do.
    fn guess(&self, letters: &[u8], more: bool) -> Said {
        let mut out = Said::NONE;
        let mut lean = 0;
        for i in 0..letters.len() {
            let (_, mut kids, mut chunk, mut first) = self.node(0);
            let mut any = false;
            for look in LOOKS {
                let past = i.checked_add_signed(isize::from(*look)) >= Some(letters.len());
                if more && past && *look != LEANED {
                    break;
                }
                let l = at(letters, i, *look, lean);
                // There are thirty at most, and they are in order.
                let (mut lo, mut hi) = (first, first + kids);
                let mut found = None;
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let n = self.node(mid);
                    match n.0.cmp(&l) {
                        std::cmp::Ordering::Less => lo = mid + 1,
                        std::cmp::Ordering::Greater => hi = mid,
                        std::cmp::Ordering::Equal => {
                            found = Some(n);
                            break;
                        }
                    }
                }
                let Some((_, k, c, f)) = found else { break };
                (kids, chunk, first, any) = (k, c, f, true);
            }
            if any {
                for s in &self.chunks[chunk * 2..chunk * 2 + 2] {
                    if *s != 0 {
                        lean = leaned(lean, *s);
                        out.push(*s);
                    }
                }
            }
        }
        out
    }

    /// Read the next word's letters over the last one's.
    fn next_word(bits: &mut Bits, word: &mut [u8; LONGEST_WORD], len: &mut usize) {
        *len = bits.take(4) as usize;
        loop {
            match bits.take(5) as u8 {
                0 => break,
                l if *len < LONGEST_WORD => {
                    word[*len] = l;
                    *len += 1;
                }
                _ => break,
            }
        }
    }

    fn next_sound(&self, bits: &mut Bits) -> u8 {
        let mut code = 0;
        for (first, from, n) in &self.lengths[1..] {
            code = code << 1 | bits.bit();
            let k = code.wrapping_sub(*first);
            if k < u32::from(*n) {
                return self.order[usize::from(*from) + k as usize];
            }
        }
        0
    }

    /// The word as it is written down, if it is.
    fn written(&self, words: &Words, letters: &[u8]) -> Option<Said> {
        let mut word = [0; LONGEST_WORD];
        let mut len = 0;
        // The last block that does not begin past it.
        let (mut lo, mut hi) = (0, words.count.div_ceil(BLOCK));
        while lo < hi {
            let mid = (lo + hi) / 2;
            Self::next_word(&mut words.block(mid), &mut word, &mut len);
            match &word[..len] <= letters {
                true => lo = mid + 1,
                false => hi = mid,
            }
        }
        let block = lo.checked_sub(1)?;
        let mut bits = words.block(block);
        for _ in 0..BLOCK.min(words.count - block * BLOCK) {
            Self::next_word(&mut bits, &mut word, &mut len);
            let found = &word[..len] == letters;
            let mut said = Said::NONE;
            loop {
                match self.next_sound(&mut bits) {
                    0 => break,
                    s => said.push(s),
                }
            }
            if found {
                return Some(said);
            }
        }
        None
    }

    /// The symbols of a word given as letter numbers: for the packer.
    pub fn said(&self, letters: &[u8]) -> Vec<u8> {
        let s = self.look_up(letters, false);
        s.symbols[..s.len].to_vec()
    }

    /// The same of the beginning of one.
    pub fn beginning(&self, letters: &[u8]) -> Vec<u8> {
        let s = self.look_up(letters, true);
        s.symbols[..s.len].to_vec()
    }

    /// The word as it is written down, or as the trees have it.
    fn look_up(&self, letters: &[u8], more: bool) -> Said {
        let words = match more {
            true => &self.beginnings,
            false => &self.words,
        };
        self.written(words, letters)
            .unwrap_or_else(|| self.guess(letters, more))
    }

    /// How `word` is said. In either case and with or without its accents;
    /// anything that is not a letter, an apostrophe, a hyphen or a full stop is
    /// passed over.
    pub fn say(&self, word: &str) -> Said {
        self.read(word, false)
    }

    fn read(&self, word: &str, more: bool) -> Said {
        let mut letters = [0; LONGEST_WORD];
        let mut len = 0;
        let small = word.chars().flat_map(char::to_lowercase);
        for c in small.flat_map(|c| {
            let plain = crate::text::plain(c).bytes();
            c.is_ascii().then_some(c as u8).into_iter().chain(plain)
        }) {
            if let Some(k) = LETTERS.iter().position(|l| *l == c) {
                if len < LONGEST_WORD {
                    letters[len] = k as u8 + 1;
                    len += 1;
                }
            }
        }
        self.look_up(&letters[..len], more)
    }
}

/// How an English word is said.
pub fn say(word: &str) -> Said {
    Reader::get().say(word)
}

/// How the beginning of a word is probably said, when the rest of it is not
/// known: the `dai` of "daisy", not the one that rhymes with "Thai".
pub fn say_beginning(word: &str) -> Said {
    Reader::get().read(word, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelled(word: &str) -> String {
        let said = say(word);
        let names = said.iter().map(|(p, s)| match p.is_vowel() {
            true => format!("{}{}", p.name(), s.digit()),
            false => p.name().into(),
        });
        names.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn words_the_dictionary_has_are_said_as_it_has_them() {
        // Of both kinds: written down, and right by rule.
        let is = [
            ("hello", "HH AH0 L OW1"),
            ("colonel", "K ER1 N AH0 L"),
            ("Through", "TH R UW1"),
            ("cat", "K AE1 T"),
            ("synthesizer", "S IH1 N TH AH0 S AY2 Z ER0"),
            ("don't", "D OW1 N T"),
            ("caf\u{e9}", "K AH0 F EY1"),
            ("w", "D AH1 B AH0 L Y UW0"),
        ];
        for (word, want) in is {
            assert_eq!(spelled(word), want, "{word}");
        }
    }

    #[test]
    fn a_word_it_has_not_got_is_said_all_the_same() {
        assert_eq!(spelled("blorping"), "B L AO1 R P IH0 NG");
        assert_eq!(spelled("applausify"), spelled("APPLAUSIFY"));
        assert!(!say("zxqv").is_empty());
        assert!(say("").is_empty() && say("123").is_empty());
        assert!(say(&"antidis".repeat(40)).len() <= MOST_SOUNDS);
    }
}
