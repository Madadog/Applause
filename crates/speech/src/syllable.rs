//! **Syllables**: where they begin in a row of sounds, where they divide a
//! written word, and a line of words shared out among notes.
//!
//! What is written on a note is a *mark*: `hel-` and `lo`, a `-` to carry the
//! last vowel on, or sounds in brackets. [`spread`] makes marks out of words,
//! and [`Lyrics`] reads them again, one note at a time, on the audio thread.
//! Between them they keep a promise: whatever words were spread are sung as they
//! are said. A syllable often cannot be read by itself (the `sy` of `dai-sy`),
//! so the reader remembers the word so far, and where that is still not enough
//! the mark carries its sounds with it: `peo-[P IY1]`.

use crate::english;
use crate::kana;
use crate::line::{Phone, Stress};
use crate::phoneme::{Kind, Phoneme};
use crate::text::{self, Piece, Spelled};
use crate::ways;

/// How loud a sound is among its neighbours: up towards the vowel, and down
/// after it.
fn open(p: Phoneme) -> u8 {
    match p.kind() {
        Kind::Pause => 0,
        Kind::Stop | Kind::Affricate => 1,
        Kind::Fricative => 2,
        Kind::Nasal => 3,
        Kind::Tap => 4,
        Kind::Glide => match p {
            Phoneme::W | Phoneme::WH | Phoneme::Y | Phoneme::WY | Phoneme::WG => 5,
            _ => 4,
        },
        Kind::Vowel | Kind::Diphthong => 6,
    }
}

/// Whether a syllable can begin with these two.
fn together(a: Phoneme, b: Phoneme) -> bool {
    use Phoneme as P;
    if a == P::S {
        return matches!(
            b,
            P::P | P::T | P::K | P::M | P::N | P::L | P::W | P::F | P::R
        );
    }
    // No "tl", "dl"; and two stops or two fricatives are two syllables' worth.
    if matches!(a, P::T | P::D | P::TH) && b == P::L {
        return false;
    }
    // An English r, l, w or y after anything that shuts or hisses.
    matches!(a.kind(), Kind::Stop | Kind::Fricative)
        && !matches!(a, P::HH | P::Z | P::ZH | P::DH | P::DX)
        && matches!(b.kind(), Kind::Glide | Kind::Tap)
        && open(b) > open(a)
}

/// Say where the syllables of one word begin: a consonant goes with the vowel
/// after it as far as a word could begin so. Where one was typed (a dot, or a
/// stress mark) it stays, and nothing is worked out.
pub fn divide(sounds: &mut [Spelled]) {
    let Some(first) = sounds.first_mut() else {
        return;
    };
    first.begins |= Phone::SYLLABLE;
    if sounds[1..].iter().any(|s| s.begins & Phone::SYLLABLE != 0) {
        return;
    }
    let mut last = None;
    for k in 0..sounds.len() {
        if !sounds[k].what.is_vowel() {
            continue;
        }
        if let Some(last) = last {
            let mut at = k;
            while at > last + 1 {
                let p = sounds[at - 1].what;
                let goes = match at == k {
                    true => p != Phoneme::NG && p != Phoneme::LX,
                    false => {
                        let next = sounds[at].what;
                        together(p, next)
                            && (at + 1 == k
                                || p == Phoneme::S && together(next, sounds[at + 1].what))
                    }
                };
                if !goes {
                    break;
                }
                at -= 1;
            }
            sounds[at].begins |= Phone::SYLLABLE;
        }
        last = Some(k);
    }
}

fn is_vowel_letter(c: u8) -> bool {
    matches!(c, b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

/// What it costs to say that the letter at `k` stands for these sounds.
fn cost(word: &[u8], k: usize, says: &[Spelled]) -> f32 {
    use Phoneme as P;
    let c = word[k];
    let before = k.checked_sub(1).map(|j| word[j]);
    let vowel = is_vowel_letter(c);
    let usual = |p: P| -> bool {
        match c {
            b'c' => matches!(p, P::K | P::S | P::CH | P::SH),
            b'g' => matches!(p, P::G | P::JH | P::F),
            b's' => matches!(p, P::S | P::Z | P::SH | P::ZH),
            b't' => matches!(p, P::T | P::SH | P::CH | P::TH | P::DH | P::DX),
            b'd' => matches!(p, P::D | P::JH | P::T | P::DX),
            b'x' => matches!(p, P::K | P::Z | P::G),
            b'p' => matches!(p, P::P | P::F),
            b'f' => matches!(p, P::F | P::V),
            b'k' | b'q' => p == P::K,
            b'n' => matches!(p, P::N | P::NG),
            b'm' => p == P::M,
            b'j' => matches!(p, P::JH | P::Y),
            b'z' => matches!(p, P::Z | P::S | P::ZH),
            b'h' => p == P::HH,
            b'w' => matches!(p, P::W | P::V | P::WH),
            b'l' => matches!(p, P::L | P::LX),
            b'r' => p == P::R,
            b'b' => p == P::B,
            b'v' => p == P::V,
            _ => false,
        }
    };
    match says {
        [] if vowel => match before {
            _ if c == b'e' && k + 1 == word.len() => 0.1,
            Some(b) if is_vowel_letter(b) => 0.3,
            _ => 0.7,
        },
        [] => match before {
            Some(b) if b == c => 0.1,
            _ if matches!(c, b'h' | b'g' | b'w' | b'k' | b'\'') => 0.3,
            _ => 0.7,
        },
        [a] if vowel => match a.what {
            p if p.is_vowel() => 0.0,
            P::Y | P::W => 0.5,
            _ => 5.0,
        },
        [a] => match a.what {
            p if usual(p) => 0.0,
            P::ER | P::AXR if c == b'r' => 0.3,
            p if p.is_vowel() => 3.0,
            _ => 1.5,
        },
        [a, b] => match (a.what, b.what) {
            (P::K, P::S) | (P::G, P::Z) if c == b'x' => 0.0,
            (P::Y, b) if c == b'u' && b.is_vowel() => 0.1,
            (P::W, b) if c == b'o' && b.is_vowel() => 0.1,
            (a, b) if a.is_vowel() && usual(b) => 0.5,
            _ => 4.0,
        },
        _ => 9.0,
    }
}

/// Where in `word` (small letters) each of its syllables after the first
/// begins. As many as `sounds` has, unless there are not the letters for it.
pub fn hyphens(word: &str, sounds: &[Spelled]) -> Vec<usize> {
    let w = word.as_bytes();
    let (n, m) = (w.len(), sounds.len());
    let at = |i: usize, j: usize| i * (m + 1) + j;
    let mut best = vec![f32::INFINITY; (n + 1) * (m + 1)];
    let mut took = vec![0usize; (n + 1) * (m + 1)];
    best[0] = 0.0;
    for i in 0..n {
        for j in 0..=m {
            for take in 0..=2.min(m - j) {
                let c = best[at(i, j)] + cost(w, i, &sounds[j..j + take]);
                if c < best[at(i + 1, j + take)] {
                    best[at(i + 1, j + take)] = c;
                    took[at(i + 1, j + take)] = take;
                }
            }
        }
    }
    // The letter each sound came from.
    let mut from = vec![0; m];
    let mut j = m;
    for i in (0..n).rev() {
        let take = took[at(i + 1, j)];
        from[j - take..j].fill(i);
        j -= take;
    }
    let mut out: Vec<usize> = Vec::new();
    for (k, _) in (sounds.iter().enumerate().skip(1))
        .filter(|(_, s)| s.begins & (Phone::SYLLABLE | Phone::WORD) != 0)
    {
        let mut cut = from[k];
        // "hap-py", not "ha-ppy", whichever of the two was taken to speak.
        if cut + 1 < n && w[cut] == w[cut + 1] && !is_vowel_letter(w[cut]) {
            cut += 1;
        }
        if cut > out.last().copied().unwrap_or(0) && cut < n {
            out.push(cut);
        }
    }
    out
}

/// The sounds of one word into `out`: how many. `more`: it is only the beginning
/// of one. Nothing is allocated.
fn say(word: &str, more: bool, out: &mut [Spelled]) -> usize {
    let said = match more {
        true => english::say_beginning(word),
        false => english::say(word),
    };
    let mut n = 0;
    for ((what, stress), to) in said.iter().zip(out.iter_mut()) {
        *to = Spelled {
            what,
            stress,
            longer: 1.0,
            told: None,
            begins: 0,
        };
        n += 1;
    }
    if let Some(first) = out[..n].first_mut() {
        first.begins |= Phone::WORD;
    }
    divide(&mut out[..n]);
    n
}

/// The most sounds one note can have written on it.
pub const MOST: usize = 48;

/// What a note with something written on it does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sung {
    /// There is nothing to read on it.
    Nothing,
    /// Go on with the vowel of the note before.
    Hold,
    /// This many sounds.
    Says(usize),
}

/// Reads the marks of a song, one after another. Never allocates.
#[derive(Clone)]
pub struct Lyrics {
    /// The word so far, its letters only, and in how many pieces it came.
    word: [u8; english::LONGEST_WORD],
    len: usize,
    pieces: usize,
    /// The word goes on in the next mark.
    more: bool,
    /// How it was before the last piece, for another note that sings the same.
    was: (usize, usize),
    /// The whole of the word that is coming, from somebody who can see it.
    whole: [u8; english::LONGEST_WORD],
    known: usize,
}

impl Default for Lyrics {
    fn default() -> Self {
        Self {
            word: [0; english::LONGEST_WORD],
            len: 0,
            pieces: 0,
            more: false,
            was: (0, 0),
            whole: [0; english::LONGEST_WORD],
            known: 0,
        }
    }
}

/// Whether a mark is only a sign that the last vowel goes on.
pub fn is_hold(mark: &str) -> bool {
    let mark = mark.trim();
    !mark.is_empty()
        && mark
            .chars()
            .all(|c| matches!(c, '-' | '_' | '~' | '\u{2013}' | '\u{2014}') || kana::is_stretch(c))
}

impl Lyrics {
    /// The song starts again, or somebody stopped.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// The word that begins with the next mark is this one: so its first
    /// syllable need not be guessed at. What is in the marks counts for more.
    pub fn expect(&mut self, word: &str) {
        let n = word.len().min(self.whole.len());
        self.whole[..n].copy_from_slice(&word.as_bytes()[..n]);
        self.known = n;
    }

    /// Read `mark` into `out`. `with_last`: the note begins together with the
    /// one before it, so a chord that sings one syllable does not get through a
    /// word in one go.
    pub fn read(&mut self, mark: &str, with_last: bool, out: &mut [Spelled; MOST]) -> Sung {
        // How it is sung is somebody else's business.
        let mark = ways::split(mark).0.trim();
        if mark.is_empty() {
            return Sung::Nothing;
        }
        if is_hold(mark) {
            return Sung::Hold;
        }
        let (text, sounds) = match mark.split_once('[') {
            Some((text, rest)) => (text, Some(rest.split(']').next().unwrap_or(rest))),
            None => (mark, None),
        };
        // The hyphen may be on either side of the brackets.
        let more = mark.ends_with('-') || text.trim_end().ends_with('-');
        let goes_on = self.more || text.starts_with('-');
        if with_last && self.pieces > 0 {
            (self.len, self.pieces) = self.was;
        } else if !goes_on {
            (self.len, self.pieces) = (0, 0);
        }
        if self.pieces == 0 && !goes_on && !with_last {
            // Whatever was expected is this word, or was never any use.
            if !self.whole[..self.known].starts_with(text.trim_end_matches('-').as_bytes()) {
                self.known = 0;
            }
        }
        self.was = (self.len, self.pieces);
        self.more = more;

        let mut words = text.split_whitespace();
        let first = words.next().unwrap_or("");
        let begin = self.len;
        for c in first.bytes() {
            let counts = c.is_ascii_alphabetic() || c == b'\'' || !c.is_ascii();
            if counts && self.len < self.word.len() {
                self.word[self.len] = c;
                self.len += 1;
            }
        }
        let piece = self.pieces;
        self.pieces += 1;

        if let Some(sounds) = sounds {
            let n = text::spell(sounds, out);
            divide(&mut out[..n]);
            return match n {
                0 => Sung::Nothing,
                n => Sung::Says(n),
            };
        }
        if let Some(n) = kana::read(text, out).filter(|n| *n > 0) {
            return Sung::Says(n);
        }
        let known = self.whole[..self.known].starts_with(&self.word[..self.len]);
        let (whole, so_far) = match known && self.known > 0 {
            true => (&self.whole[..self.known], false),
            false => (&self.word[..self.len], more),
        };
        let whole = std::str::from_utf8(whole).unwrap_or("");
        if !more {
            self.known = 0;
        }
        let mut n = 0;
        if piece > 0 || (more && !so_far) {
            // This is the so many'th syllable of the word as far as it is
            // known; the last mark has all that are left.
            let mut all = [Spelled::NONE; MOST];
            let m = say(whole, so_far, &mut all);
            let starts = |k: usize| {
                (0..m)
                    .filter(|j| all[*j].begins & Phone::SYLLABLE != 0)
                    .nth(k)
            };
            if let Some(from) = starts(piece) {
                let to = if more { starts(piece + 1) } else { None };
                n = to.unwrap_or(m) - from;
                out[..n].copy_from_slice(&all[from..from + n]);
            }
        }
        if n == 0 {
            let alone = std::str::from_utf8(&self.word[begin..self.len]).unwrap_or("");
            n = say(alone, more, out);
        }
        for w in words {
            n += say(w, false, &mut out[n..]);
        }
        match n {
            0 => Sung::Nothing,
            n => Sung::Says(n),
        }
    }
}

/// The sounds of one note with the lengths they have when they are sung, into
/// `out`: how many, and which of them is held for as long as the note. That is
/// the vowel that is leaned on, the last one if there are several; and where
/// there is no vowel, whatever can be held: a hum, a hiss. Nothing is allocated.
pub fn sung(sounds: &[Spelled], out: &mut [Phone]) -> (usize, Option<usize>) {
    let n = sounds.len().min(out.len());
    let sounds = &sounds[..n];
    let last = |f: &dyn Fn(&Spelled) -> bool| sounds.iter().rposition(f);
    let hold = last(&|s| s.what.is_vowel() && s.stress != Stress::None)
        .or_else(|| last(&|s| s.what.is_vowel()))
        .or_else(|| last(&|s| s.what.is_sonorant()))
        .or_else(|| last(&|s| s.what.kind() == Kind::Fricative));
    for (k, (s, to)) in sounds.iter().zip(out.iter_mut()).enumerate() {
        let what = match (s.what, s.stress) {
            // Swallowed in passing; held, it has to be something.
            (Phoneme::AH, Stress::None) if hold != Some(k) => Phoneme::AX,
            (Phoneme::AX, _) if hold == Some(k) => Phoneme::AH,
            (Phoneme::ER, Stress::None) => Phoneme::AXR,
            (Phoneme::L, _) if hold.is_some_and(|h| k > h) => Phoneme::LX,
            (what, _) => what,
        };
        let mut p = Phone::new(what).stressed(s.stress);
        p.begins = s.begins;
        let next = sounds.get(k + 1);
        let opens = next.is_some_and(|n| n.what.is_vowel() || n.what.kind() == Kind::Glide);
        p.long *= s.longer
            * match what.kind() {
                Kind::Vowel | Kind::Diphthong if hold == Some(k) => 1.0,
                Kind::Vowel | Kind::Diphthong => 0.6,
                Kind::Glide => 0.85,
                _ => 0.8,
            };
        if what.kind() == Kind::Stop && !what.is_voiced() && opens {
            // The breath after it.
            p.long += 0.03;
        }
        if let Some(ms) = s.told.filter(|_| hold != Some(k)) {
            p.long = f32::from(ms.max(LEAST)) / 1000.0;
        }
        *to = p;
    }
    (n, hold)
}

/// The shortest a sound can be told to be, and the longest, in milliseconds.
pub const LEAST: u16 = 10;
pub const LONGEST: u16 = 1000;

/// Which of these is held when they are sung. With none there is nothing to
/// sing.
pub fn held(sounds: &[Spelled]) -> Option<usize> {
    let mut out = [Phone::new(Phoneme::SIL); MOST];
    sung(sounds, &mut out).1
}

/// Have the vowel at `at` be the one that is held.
pub fn lean(sounds: &mut [Spelled], at: usize) {
    for (k, s) in sounds.iter_mut().enumerate() {
        s.stress = match k == at {
            true => Stress::First,
            false => Stress::None,
        };
    }
}

/// Sounds as they are typed between brackets, without the brackets: ARPABET if
/// English has all of them, and IPA if not.
pub fn spelled_out(sounds: &[Spelled]) -> String {
    let told = |s: &Spelled| match s.told {
        None if s.longer != 1.0 => Some((f32::from(s.what.sound().long) * s.longer) as u16),
        told => told,
    };
    let mut out = String::new();
    let long = |out: &mut String, s: &Spelled| {
        if let Some(ms) = told(s) {
            out.push_str(&format!("={ms}"));
        }
    };
    if sounds.iter().all(|s| !s.what.sound().arpa.is_empty()) {
        for (k, s) in sounds.iter().enumerate() {
            if k > 0 {
                out.push(' ');
            }
            out.push_str(s.what.name());
            if s.what.is_vowel() {
                out.push(s.stress.digit());
            }
            long(&mut out, s);
        }
        return out;
    }
    // The stress is written before the syllable, and goes to the next vowel.
    let mut said = Stress::None;
    for (k, s) in sounds.iter().enumerate() {
        let begins = s.begins & Phone::SYLLABLE != 0;
        let vowel = (sounds[k..].iter().enumerate())
            .take_while(|(j, s)| *j == 0 || s.begins & Phone::SYLLABLE == 0)
            .find(|(_, s)| s.what.is_vowel());
        let stress = match vowel {
            Some((j, v)) if begins || j == 0 => v.stress,
            _ => Stress::None,
        };
        match stress {
            Stress::First if said != stress => out.push('\u{2c8}'),
            Stress::Second if said != stress => out.push('\u{2cc}'),
            _ if k == 0 => {}
            _ if begins => out.push('.'),
            // Only so that "t" and "\u{283}" are not read as one.
            _ => out.push('|'),
        }
        if stress != Stress::None {
            said = stress;
        }
        if s.what.is_vowel() {
            said = Stress::None;
        }
        out.push_str(s.what.ipa());
        long(&mut out, s);
    }
    out
}

/// `mark` with these for its sounds. The word it is and the ways it is sung stay.
pub fn respell(mark: &str, sounds: &[Spelled]) -> String {
    let (sung, how) = ways::split(mark);
    let mut out = String::from(word_of(sung));
    out.push('[');
    out.push_str(&spelled_out(sounds));
    out.push(']');
    if !how.is_empty() {
        out.push(' ');
        out.push_str(how);
    }
    out
}

/// `mark` sung as its letters are read again, if there are any and its sounds
/// were given with them.
pub fn as_read(mark: &str) -> Option<String> {
    let (sung, how) = ways::split(mark);
    let word = word_of(sung);
    (sung.contains('[') && !word.is_empty())
        .then(|| format!("{word} {how}").trim_end().to_string())
}

/// What is written before the brackets of a mark: the word, and not its sounds.
pub fn word_of(mark: &str) -> &str {
    mark.split('[').next().unwrap_or("").trim()
}

/// Whether singing one for the other would be noticed. A vowel that is
/// swallowed when it is spoken has to be sung as something, and what it is
/// written as will do.
pub fn alike(sung: &[Spelled], said: &[Spelled]) -> bool {
    let weak = |s: &Spelled| {
        s.stress == Stress::None && matches!(s.what, Phoneme::AH | Phoneme::IH | Phoneme::AX)
    };
    sung.len() == said.len()
        && sung.iter().zip(said).all(|(a, b)| {
            a.what == b.what || (weak(b) && a.what.is_vowel()) || (weak(a) && weak(b))
        })
}

/// Share a line of words out among notes: what to write on each of them, one
/// syllable to a note. Ordinary text, or sounds in brackets.
///
/// What is a mark already stays one: a hold (`-` or `_` by itself), a syllable
/// with its hyphen and the one that goes on from it (`dai- sy`), a word with its
/// sounds behind it (`car-[K AE1]`). A way of singing (`/soft`) goes on the
/// syllable before it. So the marks of some notes, put in a row
/// with spaces between, can be changed in one place and shared out again.
pub fn spread(line: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut lyrics = Lyrics::default();
    // Ordinary text from here on.
    let mut begin = 0;
    // The last syllable had a hyphen: the next belongs to it.
    let mut open = false;
    for token in tokens(line) {
        let given = &line[token.clone()];
        if ways::is_way(given) {
            // It belongs to the syllable before it.
            share(&line[begin..token.start], &mut lyrics, &mut out);
            begin = token.end;
            if let Some(last) = out.last_mut() {
                last.push(' ');
                last.push_str(given);
            }
            continue;
        }
        let word = given.split('[').next().unwrap_or("");
        let hold = given.chars().all(|c| matches!(c, '-' | '_' | '~' | 'ー'));
        if kana::run(given) > 0 && !given.contains('[') {
            share(&line[begin..token.start], &mut lyrics, &mut out);
            begin = token.end;
            let mut rest = given;
            while kana::run(rest) > 0 {
                let (here, more) = rest.split_at(kana::run(rest));
                out.extend(kana::beats(here).into_iter().map(String::from));
                // Past whatever stands between.
                let next = more.find(kana::is_letter).unwrap_or(more.len());
                rest = &more[next..];
            }
            open = false;
            continue;
        }
        let breaks = word.len() > 1 && word.ends_with('-');
        let both = !word.is_empty() && given.ends_with(']');
        if !(hold || open || breaks || both) {
            continue;
        }
        share(&line[begin..token.start], &mut lyrics, &mut out);
        begin = token.end;
        let mark = match given.ends_with(']') {
            true => given,
            false => {
                given.trim_matches(|c: char| c.is_ascii_punctuation() && !"-_~[]'".contains(c))
            }
        };
        if mark.is_empty() {
            continue;
        }
        if !hold {
            open = breaks;
        }
        lyrics.read(mark, false, &mut [Spelled::NONE; MOST]);
        out.push(mark.into());
    }
    share(&line[begin..], &mut lyrics, &mut out);
    out
}

/// What stands between spaces, where a space in brackets is none.
fn tokens(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut begin = None;
    let mut inside = false;
    for (at, c) in line.char_indices() {
        if c.is_whitespace() && !inside {
            out.extend(begin.take().map(|b| b..at));
            continue;
        }
        begin.get_or_insert(at);
        inside = match c {
            '[' => true,
            ']' => false,
            _ => inside,
        };
    }
    out.extend(begin.map(|b| b..line.len()));
    out
}

/// [`spread`] for what is ordinary text.
fn share(line: &str, lyrics: &mut Lyrics, out: &mut Vec<String>) {
    for piece in text::read(line) {
        // The syllables of it as they are written, and as they are said.
        let (word, mut sounds) = match piece {
            Piece::Pause { .. } => continue,
            Piece::Word { word, at, .. } => {
                let mut sounds = [Spelled::NONE; MOST];
                let n = say(&word, false, &mut sounds);
                // With the capitals it was typed with.
                let typed = line.get(at).filter(|t| t.to_lowercase() == word);
                let word = typed.map_or(word.clone(), str::to_string);
                (word, sounds[..n].to_vec())
            }
            Piece::Sounds { mut sounds, .. } => {
                divide(&mut sounds);
                (String::new(), sounds)
            }
        };
        if sounds.is_empty() {
            continue;
        }
        sounds[0].begins |= Phone::SYLLABLE;
        let cuts: Vec<usize> = (0..sounds.len())
            .filter(|k| sounds[*k].begins & Phone::SYLLABLE != 0)
            .chain([sounds.len()])
            .collect();
        let hyphens = hyphens(&word, &sounds);
        let known = !word.is_empty() && hyphens.len() + 2 == cuts.len();
        let texts: Vec<&str> = match known {
            true => {
                let ends = hyphens.iter().copied().chain([word.len()]);
                let begins = [0].into_iter().chain(hyphens.iter().copied());
                begins.zip(ends).map(|(a, b)| &word[a..b]).collect()
            }
            false => vec![""; cuts.len() - 1],
        };
        let last = texts.len() - 1;
        for (k, part) in texts.iter().enumerate() {
            let said = &sounds[cuts[k]..cuts[k + 1]];
            let more = if k < last && known { "-" } else { "" };
            let mut mark = format!("{part}{more}");
            let mut heard = [Spelled::NONE; MOST];
            let mut now = lyrics.clone();
            let fits = match now.read(&mark, false, &mut heard) {
                // "hel-lo" may have its l twice: it is sung across the two.
                Sung::Says(n) if n == said.len() + 1 && k < last => {
                    heard[n - 1].what == sounds[cuts[k + 1]].what && alike(&heard[..n - 1], said)
                }
                Sung::Says(n) => alike(&heard[..n], said),
                _ => false,
            };
            if !fits {
                mark.push('[');
                mark.push_str(&spelled_out(said));
                mark.push(']');
                now = lyrics.clone();
                now.read(&mark, false, &mut heard);
            }
            *lyrics = now;
            out.push(mark);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn divided(word: &str) -> String {
        let mut s = [Spelled::NONE; MOST];
        let n = say(word, false, &mut s);
        let mut out = String::new();
        for (k, s) in s[..n].iter().enumerate() {
            if k > 0 {
                out.push_str(match s.begins & Phone::SYLLABLE != 0 {
                    true => " . ",
                    false => " ",
                });
            }
            out.push_str(s.what.name());
        }
        out
    }

    #[test]
    fn a_consonant_goes_with_the_vowel_after_it() {
        assert_eq!(divided("daisy"), "D EY . Z IY");
        assert_eq!(
            divided("singing"),
            "S IH . NG IH NG"
                .replace("IH . NG", "IH NG . ")
                .replace("  ", " ")
        );
        assert_eq!(divided("extra"), "EH K . S T R AH");
        assert_eq!(divided("computer"), "K AH M . P Y UW . T ER");
        assert_eq!(divided("atlas"), "AE T . L AH S");
        assert_eq!(divided("strengths"), "S T R EH NG K TH S");
    }

    #[test]
    fn a_line_is_shared_out_among_notes() {
        let marks = |s: &str| spread(s).join(" ");
        assert_eq!(
            marks("Daisy, Daisy, give me your answer, do!"),
            "Dai- sy Dai- sy give me your an- swer do"
        );
        assert_eq!(marks("hello"), "hel- lo");
        assert_eq!(marks("I'm on Daisy Street"), "I'm on Dai- sy Street");
        assert_eq!(marks("happy little singing"), "hap- py lit- tle sing- ing");
        assert_eq!(marks("wonderful"), "won- der- ful");
        assert_eq!(marks("21"), "twen- ty one");
        assert_eq!(marks("[L AA1] [l\u{e4}]").split(' ').next(), Some("[L"));
        // One that cannot be read from its letters brings its sounds along.
        let people = spread("people");
        assert_eq!(people.len(), 2);
        assert!(spread("").is_empty() && spread("...").is_empty());
    }

    /// The promise at the top.
    #[test]
    fn marks_put_back_into_a_line_come_out_as_they_were() {
        for (line, marks) in [
            ("dai- sy", vec!["dai-", "sy"]),
            ("dai- - _ sy you", vec!["dai-", "-", "_", "sy", "you"]),
            ("car-[K AE1] ry on", vec!["car-[K AE1]", "ry", "on"]),
            ("[HH AH0] [L OW1]", vec!["[HH AH0]", "[L OW1]"]),
            (
                "Dai- sy, dai- sy, daisy",
                vec!["Dai-", "sy", "dai-", "sy", "dai-", "sy"],
            ),
            ("- ah", vec!["-", "ah"]),
            (
                "twinkle /soft star /fall7 /belt - /fade",
                vec!["twin-", "kle /soft", "star /fall7 /belt", "- /fade"],
            ),
            ("さくら、きゃー。", vec!["さ", "く", "ら", "きゃ", "ー"]),
            ("さ く ら きゃ ー", vec!["さ", "く", "ら", "きゃ", "ー"]),
        ] {
            assert_eq!(spread(line), marks, "{line}");
        }
        for line in [
            "Daisy, Daisy, give me your answer, do! I'm half crazy, all for the love of you.",
            "It won't be a stylish marriage; I can't afford a carriage.",
            "Dr. Smith of 42 St. John St. paid $3.50 on 12/5/1961 at 10:45 p.m.",
            "The NASA well-known co-operative -- and others - read 1,234,567 URLs & e-mails.",
            "[HH AH0 L OW1 DH EH1 R] everybody [zh] of caf\u{e9} na\u{ef}ve colonels",
            "Wednesday's chocolate vegetables were comfortable, weren't they? \"Yes,\" he'd said...",
            "I lead the lead; he read it live. IV XII rhythms, spasm, mmm, shh, tsk.",
            "zzyzx qwrtp brrr 5th 22nd 1990s 3/4 -7 100% #1 a@b.c",
        ] {
            let once = spread(line);
            assert_eq!(spread(&once.join(" ")), once, "{line}");
        }
    }

    #[test]
    fn sounds_with_their_lengths_come_back_as_they_were_written() {
        let read = |mark: &str| {
            let mut s = [Spelled::NONE; MOST];
            match Lyrics::default().read(mark, false, &mut s) {
                Sung::Says(n) => s[..n].to_vec(),
                other => panic!("{mark}: {other:?}"),
            }
        };
        let s = read("strait[S=200 T R=40 EY1 T=90] /soft");
        let told: Vec<_> = s.iter().map(|s| s.told).collect();
        assert_eq!(told, [Some(200), None, Some(40), None, Some(90)]);
        assert_eq!(s[3].stress, Stress::First);
        // With no stress typed the vowel is leaned on, whatever the lengths say.
        assert_eq!(read("[S=200 AH]")[1].stress, Stress::First);
        for mark in [
            "strait[S=200 T R=40 EY1 T=90] /soft",
            "hi[HH AA1 IH0=120]",
            "hi[HH AA0 IH1]",
            "[S=200 AH0]",
        ] {
            assert_eq!(respell(mark, &read(mark)), mark);
        }
        // Sounds that English has not got, among those it has.
        let mut s = read("tsch[T SH=120 AA1 HH0 UW2]");
        s[4].what = Phoneme::YY;
        s[3].what = Phoneme::X;
        let mark = respell("tsch", &s);
        let back = read(&mark);
        let of = |s: &[Spelled]| -> Vec<_> {
            s.iter().map(|s| (s.what, s.stress, s.told)).collect()
        };
        assert_eq!(of(&back), of(&s), "{mark}");
        assert_eq!(spread(&mark), [mark.as_str()]);
        assert_eq!(spread("\u{304b}[k|a=90]"), ["\u{304b}[k|a=90]"]);
        assert_eq!(as_read("hi[HH AA1] /soft").as_deref(), Some("hi /soft"));
        assert_eq!((as_read("hi"), as_read("[AA1]")), (None, None));
    }

    #[test]
    fn a_sound_is_as_long_as_it_is_told_but_the_one_that_is_held() {
        let mut s = [Spelled::NONE; MOST];
        let n = text::spell("S=200 T AA1=500 IH0=120", &mut s);
        let mut p = [Phone::new(Phoneme::SIL); MOST];
        let (n, hold) = sung(&s[..n], &mut p);
        assert_eq!((n, hold), (4, Some(2)));
        assert_eq!((p[0].long, p[3].long), (0.2, 0.12));
        assert_eq!(p[2].long, Phone::new(Phoneme::AA).long);
        assert_eq!((held(&s[..1]), held(&s[1..2])), (Some(0), None));
        lean(&mut s[..4], 3);
        assert_eq!(held(&s[..4]), Some(3));
    }

    #[test]
    fn what_was_spread_is_sung_as_it_is_said() {
        let text = "I'm half crazy all for the love of you. It won't be a stylish \
            marriage, I can't afford a carriage, but you'll look sweet upon the seat of a \
            bicycle built for two. People through enough thought colonel island yacht \
            queue rhythm psychology extraordinary everything orange";
        let mut lyrics = Lyrics::default();
        let mut sung = Vec::new();
        for mark in spread(text) {
            let mut s = [Spelled::NONE; MOST];
            match lyrics.read(&mark, false, &mut s) {
                Sung::Says(n) => sung.extend_from_slice(&s[..n]),
                other => panic!("{mark}: {other:?}"),
            }
        }
        let mut said = Vec::new();
        for p in text::read(text) {
            if let Piece::Word { word, .. } = p {
                let mut s = [Spelled::NONE; MOST];
                let n = say(&word, false, &mut s);
                said.extend_from_slice(&s[..n]);
            }
        }
        // An l that is sung across two notes is in both of them.
        sung.dedup_by(|b, a| a.what == b.what && !a.what.is_vowel());
        said.dedup_by(|b, a| a.what == b.what && !a.what.is_vowel());
        assert!(alike(&sung, &said), "{sung:?}\n{said:?}");
    }

    #[test]
    fn a_mark_may_be_typed_by_hand() {
        let mut l = Lyrics::default();
        let mut s = [Spelled::NONE; MOST];
        let mut read = |mark: &str, with: bool| match l.read(mark, with, &mut s) {
            Sung::Says(n) => {
                let names: Vec<_> = s[..n].iter().map(|s| s.what.name()).collect();
                names.join(" ")
            }
            other => format!("{other:?}"),
        };
        assert_eq!(read("Dai-", false), "D EY");
        // Four voices of a chord sing one syllable.
        assert_eq!(read("Dai-", true), "D EY");
        assert_eq!(read("sy,", false), "Z IY");
        assert_eq!(read("sy", true), "Z IY");
        assert_eq!(read("-", false), "Hold");
        assert_eq!(read("_", false), "Hold");
        assert_eq!(read("", false), "Nothing");
        assert_eq!(read("[HH AH0]", false), "HH AH");
        assert_eq!(read("lo[L OW1]", false), "L OW");
        assert_eq!(read("beau-", false), "B OW");
        assert_eq!(read("tiful", false), "T AH F AH L");
        assert_eq!(read("to me", false), "T UW M IY");
        assert_eq!(read("??", false), "Nothing");
    }
}
