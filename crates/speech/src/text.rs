//! **Reading what is written**: from a line of text to words that can be looked
//! up, sounds spelled out in brackets, and where it pauses.
//!
//! "Dr. Smith paid $3.50 on 12/25/2026, at 5pm." is said "doctor smith paid
//! three dollars fifty on december twenty fifth twenty twenty six ... at five p
//! m": numbers, money, dates, times, units, abbreviations and initials are
//! written out here, so that nothing past this point meets anything but words.
//!
//! Besides, two things can be typed that are not ordinary writing: `[HH AH0 L
//! OW1]` or `[həˈloʊ]` is said as it is spelled, and `*this*` is leaned on.

use std::ops::Range;

use crate::kana;
use crate::line::Stress;
use crate::numbers::{cardinal, digits, ordinal, year};
use crate::phoneme::Phoneme;

/// What the voice does at a pause.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tune {
    /// A comma: there is more to come.
    Goes,
    /// A full stop.
    Ends,
    /// `?`
    Asks,
    /// `!`
    Calls,
}

/// A sound as it was spelled out: it, how hard, how much longer than usual or how
/// long to the millisecond, and whether a syllable or a word begins there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spelled {
    pub what: Phoneme,
    pub stress: Stress,
    pub longer: f32,
    /// Milliseconds, if somebody said (`S=140`). Then nothing else has a say in
    /// it but the instrument's own Consonants.
    pub told: Option<u16>,
    /// See [`Phone::begins`](crate::Phone::begins).
    pub begins: u8,
}

impl Spelled {
    pub const NONE: Spelled = Spelled {
        what: Phoneme::SIL,
        stress: Stress::None,
        longer: 1.0,
        told: None,
        begins: 0,
    };
}

/// One piece of a text.
#[derive(Clone, PartialEq, Debug)]
pub enum Piece {
    /// A word in plain small letters, to be looked up.
    Word {
        word: String,
        at: Range<usize>,
        /// Leaned on on purpose.
        strong: bool,
    },
    Sounds {
        sounds: Vec<Spelled>,
        at: Range<usize>,
    },
    Pause {
        tune: Tune,
        at: usize,
    },
}

/// Common short forms, without their full stop, and what they stand for.
const SHORT: &[(&str, &str)] = &[
    ("mr", "mister"),
    ("mrs", "misses"),
    ("ms", "miz"),
    ("dr", "doctor"),
    ("prof", "professor"),
    ("st", "saint"),
    ("jr", "junior"),
    ("sr", "senior"),
    ("vs", "versus"),
    ("etc", "et cetera"),
    ("e.g", "for example"),
    ("i.e", "that is"),
    ("approx", "approximately"),
    ("dept", "department"),
    ("est", "established"),
    ("inc", "incorporated"),
    ("ltd", "limited"),
    ("mt", "mount"),
    ("ave", "avenue"),
    ("jan", "january"),
    ("feb", "february"),
    ("mar", "march"),
    ("apr", "april"),
    ("jun", "june"),
    ("jul", "july"),
    ("aug", "august"),
    ("sep", "september"),
    ("sept", "september"),
    ("oct", "october"),
    ("nov", "november"),
    ("dec", "december"),
    ("mon", "monday"),
    ("tue", "tuesday"),
    ("tues", "tuesday"),
    ("wed", "wednesday"),
    ("thu", "thursday"),
    ("thurs", "thursday"),
    ("fri", "friday"),
    ("sat", "saturday"),
];

/// What may stand after a number, and what it is for one and for more.
const UNITS: &[(&str, &str, &str)] = &[
    ("km", "kilometre", "kilometres"),
    ("m", "metre", "metres"),
    ("cm", "centimetre", "centimetres"),
    ("mm", "millimetre", "millimetres"),
    ("kg", "kilogram", "kilograms"),
    ("g", "gram", "grams"),
    ("lb", "pound", "pounds"),
    ("lbs", "pound", "pounds"),
    ("ft", "foot", "feet"),
    ("s", "second", "seconds"),
    ("ms", "millisecond", "milliseconds"),
    ("min", "minute", "minutes"),
    ("hz", "hertz", "hertz"),
    ("khz", "kilohertz", "kilohertz"),
    ("mhz", "megahertz", "megahertz"),
    ("db", "decibel", "decibels"),
    ("mph", "mile an hour", "miles an hour"),
    ("bpm", "beat a minute", "beats a minute"),
    ("kb", "kilobyte", "kilobytes"),
    ("mb", "megabyte", "megabytes"),
    ("gb", "gigabyte", "gigabytes"),
    ("%", "percent", "percent"),
    ("°", "degree", "degrees"),
    ("°c", "degree celsius", "degrees celsius"),
    ("°f", "degree fahrenheit", "degrees fahrenheit"),
    ("am", "a. m", "a. m"),
    ("pm", "p m", "p m"),
];

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Small letters, without their accents; what is not a letter is left out.
pub(crate) fn plain(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => "a",
        'æ' => "ae",
        'ç' | 'č' | 'ć' => "c",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' => "i",
        'ñ' | 'ń' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => "o",
        'œ' => "oe",
        'ß' => "ss",
        'š' | 'ś' => "s",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => "u",
        'ý' | 'ÿ' => "y",
        'ž' | 'ź' | 'ż' => "z",
        'ł' => "l",
        '\u{2019}' | '\u{2018}' => "'",
        _ => "",
    }
}

/// `word` in the letters the dictionary has.
pub fn fold(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    for c in word.chars().flat_map(char::to_lowercase) {
        match c {
            'a'..='z' | '\'' => out.push(c),
            '\u{2019}' | '\u{2018}' | '`' => out.push('\''),
            _ => out.push_str(plain(c)),
        }
    }
    out
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic() || matches!(c, '\'' | '\u{2019}')
}

struct Reading {
    out: Vec<Piece>,
    at: Range<usize>,
    strong: bool,
    /// The last thing said was a number, and whether it was just one.
    number: Option<bool>,
    /// Everything is in capitals, so capitals mean nothing.
    shouted: bool,
}

impl Reading {
    /// Say these words, every one of them for the same bit of text.
    fn words<S: AsRef<str>>(&mut self, words: impl IntoIterator<Item = S>) {
        for w in words {
            for w in w.as_ref().split_whitespace() {
                self.out.push(Piece::Word {
                    word: w.into(),
                    at: self.at.clone(),
                    strong: self.strong,
                });
            }
        }
    }

    fn letters(&mut self, s: &str) {
        for c in s.chars().filter(char::is_ascii_alphabetic) {
            match c.to_ascii_lowercase() {
                // By itself it would be the article.
                'a' => self.words(["a."]),
                c => self.words([c.to_string()]),
            }
        }
    }

    fn pause(&mut self, tune: Tune) {
        self.number = None;
        let at = self.at.end;
        match self.out.last_mut() {
            // One after another: the strongest counts.
            Some(Piece::Pause { tune: was, .. }) => {
                if *was == Tune::Goes {
                    *was = tune;
                }
            }
            None => {}
            _ => self.out.push(Piece::Pause { tune, at }),
        }
    }

    /// A number as written, `1,234.5`: with no sign or anything after it.
    fn number(&mut self, s: &str, alone: bool) {
        let bare: String = s.chars().filter(|c| *c != ',').collect();
        let (whole, part) = match bare.split_once('.') {
            Some((a, b)) => (a, Some(b)),
            None => (&*bare, None),
        };
        self.number = Some(whole == "1" && part.is_none());
        // A telephone number, a long serial number, 007.
        let long = whole.len() > 15 || (whole.len() > 1 && whole.starts_with('0'));
        let n: u64 = whole.parse().unwrap_or(0);
        if long {
            self.words(digits(whole));
        } else if alone && whole.len() == 4 && !s.contains(',') && part.is_none() {
            self.words(year(n));
        } else {
            self.words(cardinal(n));
        }
        if let Some(part) = part.filter(|p| !p.is_empty()) {
            self.words(["point"]);
            self.words(digits(part));
        }
    }

    /// Anything with a digit at the front, or just after its sign.
    fn figures(&mut self, s: &str) {
        let (minus, s) = match s.strip_prefix(['-', '\u{2212}']) {
            Some(rest) => (true, rest),
            None => (false, s.strip_prefix('+').unwrap_or(s)),
        };
        if minus {
            self.words(["minus"]);
        }
        let sign = s.chars().next().unwrap_or(' ');
        if let Some((one, more, cent, cents)) = match sign {
            '$' => Some(("dollar", "dollars", "cent", "cents")),
            '£' => Some(("pound", "pounds", "penny", "pence")),
            '€' => Some(("euro", "euros", "cent", "cents")),
            _ => None,
        } {
            let s = &s[sign.len_utf8()..];
            let end = s
                .find(|c: char| !(c.is_ascii_digit() || matches!(c, ',' | '.')))
                .unwrap_or(s.len());
            let (n, rest) = s.split_at(end);
            let (whole, part) = n.split_once('.').unwrap_or((n, ""));
            if whole != "0" || part.is_empty() {
                self.number(whole, false);
                // "$5 million": the dollars come after.
                let scale = match rest.to_ascii_lowercase().as_str() {
                    "k" => "thousand",
                    "m" => "million",
                    "b" | "bn" => "billion",
                    _ => "",
                };
                self.words([scale, if whole == "1" { one } else { more }]);
            }
            let part: u64 = part.get(..2).unwrap_or(part).parse().unwrap_or(0);
            if part > 0 {
                self.words(cardinal(part));
                self.words([if part == 1 { cent } else { cents }]);
            }
            self.number = None;
            return;
        }
        let all = |p: &[&str]| {
            p.iter()
                .all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))
        };
        // 5:30
        let (clock, after) = match s.find(|c: char| c.is_alphabetic()) {
            Some(k) => s.split_at(k),
            None => (s, ""),
        };
        let parts: Vec<&str> = clock.split(':').collect();
        if (2..=3).contains(&parts.len()) && all(&parts) && parts.iter().all(|p| p.len() <= 2) {
            for (k, p) in parts.iter().enumerate() {
                let n: u64 = p.parse().unwrap_or(0);
                match (k, n) {
                    (1, 0) if parts.len() == 2 && after.is_empty() => self.words(["o'clock"]),
                    (1, 0) if parts.len() == 2 => {}
                    (1.., 1..=9) => {
                        self.words(["oh"]);
                        self.words(cardinal(n));
                    }
                    _ => self.words(cardinal(n)),
                }
            }
            self.number = Some(false);
            if !after.is_empty() {
                self.unit(after);
            }
            return;
        }
        // 2026-12-17 and 12/25/2026
        for sep in ['-', '/'] {
            let p: Vec<&str> = s.split(sep).collect();
            if p.len() != 3 || !all(&p) {
                continue;
            }
            let n: Vec<u64> = p.iter().map(|p| p.parse().unwrap_or(0)).collect();
            let (y, mut m, mut d) = match p[0].len() {
                4 => (n[0], n[1], n[2]),
                _ => (n[2], n[0], n[1]),
            };
            if m > 12 {
                (m, d) = (d, m);
            }
            if (1..=12).contains(&m) && (1..=31).contains(&d) {
                self.words([MONTHS[m as usize - 1]]);
                self.words(ordinal(d));
                self.words(year(y));
                return;
            }
        }
        if let Some((a, b)) = s.split_once('/').filter(|(a, b)| all(&[a, b])) {
            let (a, b): (u64, u64) = (a.parse().unwrap_or(0), b.parse().unwrap_or(0));
            self.words(cardinal(a));
            let name = match b {
                2 => "half".into(),
                4 => "quarter".into(),
                _ => ordinal(b).join(" "),
            };
            match (a, b) {
                (1, _) => self.words([name]),
                (_, 2) => self.words(["halves"]),
                _ => self.words([format!("{name}s")]),
            }
            return;
        }
        let end = s
            .char_indices()
            .find(|(k, c)| {
                let more = s[k + c.len_utf8()..].starts_with(|c: char| c.is_ascii_digit());
                !(c.is_ascii_digit() || (matches!(c, ',' | '.') && more))
            })
            .map_or(s.len(), |(k, _)| k);
        let (n, rest) = s.split_at(end);
        let ending = rest.to_lowercase();
        if matches!(&*ending, "st" | "nd" | "rd" | "th") {
            let n = n.replace(',', "").parse().unwrap_or(0);
            self.words(ordinal(n));
            return;
        }
        // The 1980s.
        if matches!(&*ending, "s" | "'s" | "\u{2019}s") && n.len() >= 2 && n.ends_with('0') {
            let n = n.parse().unwrap_or(0);
            let mut words: Vec<String> = year(n).into_iter().map(String::from).collect();
            if let Some(last) = words.last_mut() {
                *last = match last.strip_suffix('y') {
                    Some(stem) => format!("{stem}ies"),
                    None => format!("{last}s"),
                };
            }
            self.words(words);
            return;
        }
        self.number(n, rest.is_empty() && !minus);
        if !rest.is_empty() && !self.unit(rest) {
            match rest.strip_prefix(['-', '/']) {
                Some(rest) => self.core(rest),
                None => self.core(rest),
            }
        }
    }

    /// What a number was a number of. Whether it was a unit.
    fn unit(&mut self, s: &str) -> bool {
        let Some(one) = self.number else {
            return false;
        };
        let low = s.to_lowercase();
        let Some(u) = UNITS.iter().find(|u| u.0 == low) else {
            return false;
        };
        self.words([if one { u.1 } else { u.2 }]);
        self.number = None;
        true
    }

    /// A word, or what is written like one.
    fn core(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let first = s
            .chars()
            .find(|c| !matches!(c, '-' | '+' | '$' | '£' | '€' | '\u{2212}'));
        let signed = s.starts_with(|c: char| !c.is_alphanumeric());
        if first.is_some_and(|c| c.is_ascii_digit()) && (!signed || self.number.is_none()) {
            self.figures(s);
            return;
        }
        if self.number.is_some() && self.unit(s) {
            return;
        }
        self.number = None;
        // Runs of letters, of digits, and what is between them.
        let mut rest = s;
        while let Some(c) = rest.chars().next() {
            let same = |x: char| match c {
                c if is_letter(c) => is_letter(x),
                c if c.is_ascii_digit() => x.is_ascii_digit(),
                _ => false,
            };
            let end = rest
                .char_indices()
                .skip(1)
                .find(|(_, x)| !same(*x))
                .map_or(rest.len(), |(k, _)| k);
            let (run, after) = rest.split_at(end);
            rest = after;
            match c {
                c if is_letter(c) => self.run(run, !after.is_empty() || run.len() < s.len()),
                c if c.is_ascii_digit() => {
                    self.number(run, false);
                    self.number = None;
                }
                '&' => self.words(["and"]),
                '@' => self.words(["at"]),
                '+' => self.words(["plus"]),
                '=' => self.words(["equals"]),
                '%' => self.words(["percent"]),
                '#' => self.words(["number"]),
                '/' if !after.is_empty() => self.words(["slash"]),
                '.' if !after.is_empty() => self.words(["dot"]),
                '°' => self.words(["degrees"]),
                '\u{2014}' | '\u{2013}' => self.pause(Tune::Goes),
                _ => {}
            }
        }
    }

    /// Letters with nothing between them. `mixed`: there are other things in
    /// the word besides.
    fn run(&mut self, s: &str, mixed: bool) {
        let capitals = s.chars().all(|c| c.is_ascii_uppercase());
        let word = fold(s);
        let word = word.trim_matches('\'');
        if word.is_empty() {
            return;
        }
        let vowels = word.chars().any(|c| "aeiouy".contains(c));
        let spell = match word.len() {
            1 => word != "a" && word != "i" && word != "o" || (capitals && mixed),
            _ if !vowels && !word.contains('\'') => capitals || word.len() < 5,
            n => capitals && !self.shouted && (n <= 3 || mixed && n <= 4),
        };
        match spell && !HUSHES.contains(&word) {
            true => self.letters(word),
            false => self.words([word]),
        }
    }

    fn token(&mut self, s: &str, next: Option<&str>) {
        let start = self.at.start;
        // Off the front.
        let core =
            s.trim_start_matches(['"', '(', '\u{201c}', '\u{2018}', '<', '{', '*', '_', '\'']);
        let opened = &s[..s.len() - core.len()];
        self.strong |= opened.contains('*');
        if opened.contains('(') {
            self.at = start..start;
            self.pause(Tune::Goes);
        }
        // Off the back.
        let end = |c: char| {
            matches!(
                c,
                '"' | ')'
                    | '\u{201d}'
                    | '\u{2019}'
                    | '>'
                    | '}'
                    | '*'
                    | '_'
                    | ','
                    | ';'
                    | ':'
                    | '.'
                    | '!'
                    | '?'
                    | '\u{2026}'
                    | '\''
            )
        };
        let bare = core.trim_end_matches(end);
        let closed = &core[bare.len()..];
        self.at = start + opened.len()..start + opened.len() + bare.len();
        let low = bare.to_lowercase();
        let short = SHORT.iter().find(|(s, _)| *s == low).map(|(_, long)| *long);
        let dotted = closed.starts_with('.');
        // "No. 5", but "I said no."
        let numbered =
            low == "no" && next.is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
        let mut full = true;
        if dotted && numbered {
            self.words(["number"]);
            full = false;
        } else if let Some(long) = short.filter(|_| dotted || matches!(&*low, "mr" | "mrs" | "dr"))
        {
            self.words([long]);
            self.number = None;
            full = next.is_none();
        } else if bare.contains('.')
            && bare
                .split('.')
                .all(|p| p.chars().count() == 1 && p.chars().all(char::is_alphabetic))
        {
            // U.S.A., a.m.
            self.letters(bare);
            full = next.is_none();
        } else if dotted
            && bare.len() == 1
            && bare.chars().all(char::is_uppercase)
            && next.is_some()
        {
            // J. Smith
            self.letters(bare);
            full = false;
        } else {
            self.core(bare);
        }
        if closed.contains('*') {
            self.strong = false;
        }
        let mut dots = 0;
        for c in closed.chars() {
            dots += usize::from(c == '.');
            match c {
                '?' => self.pause(Tune::Asks),
                '!' => self.pause(Tune::Calls),
                '.' if dots == 1 && full => self.pause(Tune::Ends),
                ',' | ';' | ':' | ')' | '\u{2026}' => self.pause(Tune::Goes),
                _ => {}
            }
        }
    }
}

/// Words without a vowel in them that are said all the same.
const HUSHES: &[&str] = &[
    "hmm", "hm", "shh", "sh", "psst", "brr", "grr", "pst", "nth", "mm", "mmm",
];

/// What is typed between brackets: ARPABET if every bit of it is, and IPA if
/// not. `None` if there is not a sound in it.
pub fn sounds(s: &str) -> Option<Vec<Spelled>> {
    let mut out = vec![Spelled::NONE; s.len()];
    let n = spell(s, &mut out);
    out.truncate(n);
    (n > 0).then_some(out)
}

/// An ARPABET name, the stress after it, and how long it is if that is said.
fn arpa(t: &str) -> Option<(Phoneme, &str, Option<u16>)> {
    let (t, told) = match t.split_once('=') {
        Some((t, ms)) => (t, Some(ms.parse().ok()?)),
        None => (t, None),
    };
    let bare = t.trim_end_matches(|c: char| c.is_ascii_digit());
    Some((Phoneme::from_arpa(bare)?, &t[bare.len()..], told))
}

/// [`sounds`] without allocating: written into `out`, and how many there were
/// room for.
pub fn spell(s: &str, out: &mut [Spelled]) -> usize {
    use crate::line::Phone;
    let both = Phone::WORD | Phone::SYLLABLE;
    let mut begins = both;
    let mut n = 0;
    let parts = || s.split_whitespace().filter(|t| *t != "|");
    if parts().next().is_some() && parts().all(|t| arpa(t).is_some()) {
        for t in s.split_whitespace() {
            let (Some((what, stress, told)), true) = (arpa(t), n < out.len()) else {
                begins = both;
                continue;
            };
            out[n] = Spelled {
                what,
                stress: match stress {
                    "1" => Stress::First,
                    "2" => Stress::Second,
                    _ => Stress::None,
                },
                longer: 1.0,
                told,
                begins: std::mem::take(&mut begins),
            };
            n += 1;
        }
        // A word typed with no stress at all is leaned on at its first vowel.
        let out = &mut out[..n];
        let light = parts().any(|t| arpa(t).is_some_and(|a| a.1 == "0"));
        if out.iter().all(|s| s.stress == Stress::None) && !light {
            if let Some(v) = out.iter_mut().find(|s| s.what.is_vowel()) {
                v.stress = Stress::First;
            }
        }
        return n;
    }
    let mut rest = s;
    let mut stress = Stress::None;
    while let Some(c) = rest.chars().next() {
        if let Some((what, long)) = Phoneme::from_ipa(rest).filter(|_| n < out.len()) {
            out[n] = Spelled {
                what,
                stress: match what.is_vowel() {
                    true => std::mem::take(&mut stress),
                    false => Stress::None,
                },
                longer: 1.0,
                told: None,
                begins: std::mem::take(&mut begins),
            };
            n += 1;
            rest = &rest[long..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        let mut last = out[..n].last_mut();
        match c {
            '\u{2c8}' => (stress, begins) = (Stress::First, begins | Phone::SYLLABLE),
            '\u{2cc}' => (stress, begins) = (Stress::Second, begins | Phone::SYLLABLE),
            '.' => begins |= Phone::SYLLABLE,
            '\u{2d0}' | ':' => last.iter_mut().for_each(|l| l.longer *= 1.5),
            '=' => {
                let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
                if let (Some(l), Ok(ms)) = (last, rest[..digits].parse()) {
                    l.told = Some(ms);
                }
                rest = &rest[digits..];
            }
            '\u{2d1}' => last.iter_mut().for_each(|l| l.longer *= 1.25),
            c if c.is_whitespace() => begins = both,
            _ => {}
        }
    }
    n
}

/// A text in pieces.
pub fn read(text: &str) -> Vec<Piece> {
    let shouted = !text.chars().any(char::is_lowercase);
    let mut r = Reading {
        out: Vec::new(),
        at: 0..0,
        strong: false,
        number: None,
        shouted,
    };
    let mut k = 0;
    while k < text.len() {
        let rest = &text[k..];
        let c = rest.chars().next().expect("not at the end");
        if c.is_whitespace() {
            // A new line is a pause, for a list or a poem.
            if c == '\n' {
                r.at = k..k;
                r.pause(Tune::Goes);
            }
            k += c.len_utf8();
            continue;
        }
        if c == '[' {
            let end = rest.find(']').unwrap_or(rest.len());
            let inside = &rest[1..end.max(1)];
            r.at = k..(k + end + 1).min(text.len());
            r.number = None;
            if let Some(sounds) = sounds(inside) {
                let at = r.at.clone();
                r.out.push(Piece::Sounds { sounds, at });
            }
            k = r.at.end;
            continue;
        }
        let run = kana::run(rest);
        if run > 0 {
            let mut sounds = vec![Spelled::NONE; 3 * run];
            let n = kana::read(&rest[..run], &mut sounds).unwrap_or(0);
            sounds.truncate(n);
            r.at = k..k + run;
            r.number = None;
            if n > 0 {
                let at = r.at.clone();
                r.out.push(Piece::Sounds { sounds, at });
            }
            k += run;
            continue;
        }
        let ends = match c {
            '。' => Some(Tune::Ends),
            '、' | '・' => Some(Tune::Goes),
            '？' => Some(Tune::Asks),
            '！' => Some(Tune::Calls),
            _ => None,
        };
        if let Some(tune) = ends {
            r.at = k..k + c.len_utf8();
            r.pause(tune);
            k += c.len_utf8();
            continue;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '[' || kana::is_letter(c))
            .unwrap_or(rest.len());
        r.at = k..k + end;
        let next = rest[end..].split_whitespace().next();
        let token = &rest[..end];
        // A dash by itself, between words.
        match token {
            "-" | "--" | "\u{2013}" | "\u{2014}" => r.pause(Tune::Goes),
            _ => r.token(token, next),
        }
        k += end;
    }
    r.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> String {
        let mut out = String::new();
        for p in read(text) {
            let s = match p {
                Piece::Word { word, strong, .. } => match strong {
                    true => word.to_uppercase(),
                    false => word,
                },
                Piece::Sounds { sounds, .. } => format!("<{}>", sounds.len()),
                Piece::Pause { tune, .. } => match tune {
                    Tune::Goes => ",",
                    Tune::Ends => ".",
                    Tune::Asks => "?",
                    Tune::Calls => "!",
                }
                .into(),
            };
            if !out.is_empty() && s.len() > 1
                || s.chars().all(char::is_alphabetic) && !out.is_empty()
            {
                out.push(' ');
            }
            out.push_str(&s);
        }
        out
    }

    #[test]
    fn what_is_not_a_word_is_written_out() {
        let is = [
            ("Hello, world!", "hello, world!"),
            (
                "Dr. Smith paid $3.50.",
                "doctor smith paid three dollars fifty cents.",
            ),
            ("It was $1.", "it was one dollar."),
            (
                "On 12/25/2026 at 5pm?",
                "on december twenty fifth twenty twenty six at five p m?",
            ),
            ("2026-12-17", "december seventeenth twenty twenty six"),
            ("At 5:30 and 6:00", "at five thirty and six o'clock"),
            (
                "It is 44.1 kHz at -6 dB",
                "it is forty four point one kilohertz at minus six decibels",
            ),
            ("It was 1 km away", "it was one kilometre away"),
            (
                "in 1984, 1,984 people",
                "in nineteen eighty four, one thousand nine hundred and eighty four people",
            ),
            (
                "the 1980s and the 21st",
                "the nineteen eighties and the twenty first",
            ),
            ("3/4 of 1/2", "three quarters of one half"),
            ("I said no. No. 5", "i said no. number five"),
            ("The BBC and NASA", "the b b c and nasa"),
            ("MP3 files", "m p three files"),
            ("HELLO I AM SAM", "hello i am sam"),
            ("J. Smith, U.S.A.", "j smith, u s a.."),
            ("don\u{2019}t say caf\u{e9}", "don't say cafe"),
            ("rock-and-roll & more", "rock and roll and more"),
            ("wait... what", "wait. what"),
            ("*Never* do that", "NEVER do that"),
            ("one \u{2014} two (three)", "one, two, three,"),
            ("call 007", "call zero zero seven"),
            ("", ""),
            ("... !", ""),
        ];
        for (text, want) in is {
            assert_eq!(said(text), want, "{text}");
        }
    }

    #[test]
    fn sounds_are_spelled_in_either_alphabet() {
        let names = |s: &str| -> String {
            let s = sounds(s).unwrap();
            s.iter()
                .map(|s| s.what.name())
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(names("HH AH0 L OW1"), "HH AX L OW".replace("AX", "AH"));
        assert_eq!(names("hh ah0 l ow1"), "HH AH L OW");
        assert_eq!(names("həˈloʊ"), "HH AX L OW");
        assert_eq!(names("ʃøːn"), "SH ø N");
        assert_eq!(names("bɔ̃ʒuʁ"), "B ɔ̃ ZH UW ʁ");
        let s = sounds("həˈloʊ").unwrap();
        assert_eq!(s[3].stress, Stress::First);
        assert!(s[2].begins & crate::Phone::SYLLABLE != 0);
        assert_eq!(
            sounds("ʃøːn").unwrap()[1].longer,
            1.0,
            "long is how it is listed"
        );
        assert!(sounds(" 123 ").is_none());
        assert_eq!(said("say [HH AY1] now"), "say <2> now");
        // One that is never closed is closed by the end.
        assert_eq!(said("say [HH AY1"), "say <2>");
        assert_eq!(said("["), "");
    }

    #[test]
    fn every_piece_knows_where_it_came_from() {
        let text = "Well, 25 caf\u{e9}s [K AE1 T]!";
        for p in read(text) {
            match p {
                Piece::Word { at, word, .. } if word == "cafes" => {
                    assert_eq!(&text[at], "caf\u{e9}s");
                }
                Piece::Word { at, word, .. } if word == "five" => assert_eq!(&text[at], "25"),
                Piece::Sounds { at, .. } => assert_eq!(&text[at], "[K AE1 T]"),
                _ => {}
            }
        }
    }
}
