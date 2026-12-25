//! **Which syllable of a Japanese singer** says what is wanted.
//!
//! A Japanese bank holds syllables: a consonant, perhaps a y after it, and one
//! of five vowels, and an n that stands alone. Words of other languages are
//! fitted to those, as a Japanese speaker does: a consonant with no vowel after
//! it is the beginning of the syllable it would have with the shortest of them.

use applause_speech::{Phone, Phoneme};

/// The vowels, and the lone n, as rows of a table.
pub(crate) const VOWELS: usize = 5;
pub(crate) const N: usize = 5;
/// The vowels, the n, and silence: what can be before a syllable.
pub(crate) const BEFORE: usize = 7;
pub(crate) const SILENCE: usize = 6;
pub(crate) const BEFORE_NAMES: [&str; BEFORE] = ["a", "i", "u", "e", "o", "n", "-"];

/// A beginning of a syllable: as it is written in Roman letters, with each
/// vowel in kana, and the row to use where a bank has not got it.
pub(crate) struct Row {
    pub roman: &'static str,
    pub kana: [&'static str; VOWELS],
    pub instead: usize,
}

macro_rules! rows {
    ($($id:ident $roman:literal [$($kana:literal)+] $instead:ident;)+) => {
        #[allow(clippy::upper_case_acronyms)]
        enum Order { $($id),+ }
        $(const $id: usize = Order::$id as usize;)+
        pub(crate) static ROWS: &[Row] = &[$(Row {
            roman: $roman, kana: [$($kana),+], instead: $instead,
        }),+];
    };
}

rows! {
    NONE ""  ["あ" "い" "う" "え" "お"] NONE;
    K "k"    ["か" "き" "く" "け" "こ"] NONE;
    KY "ky"  ["きゃ" "き" "きゅ" "きぇ" "きょ"] K;
    KW "kw"  ["くぁ" "くぃ" "く" "くぇ" "くぉ"] K;
    G "g"    ["が" "ぎ" "ぐ" "げ" "ご"] K;
    GY "gy"  ["ぎゃ" "ぎ" "ぎゅ" "ぎぇ" "ぎょ"] G;
    S "s"    ["さ" "すぃ" "す" "せ" "そ"] SH;
    SH "sh"  ["しゃ" "し" "しゅ" "しぇ" "しょ"] S;
    Z "z"    ["ざ" "ずぃ" "ず" "ぜ" "ぞ"] J;
    J "j"    ["じゃ" "じ" "じゅ" "じぇ" "じょ"] Z;
    T "t"    ["た" "てぃ" "とぅ" "て" "と"] CH;
    CH "ch"  ["ちゃ" "ち" "ちゅ" "ちぇ" "ちょ"] TS;
    TS "ts"  ["つぁ" "つぃ" "つ" "つぇ" "つぉ"] T;
    D "d"    ["だ" "でぃ" "どぅ" "で" "ど"] Z;
    DY "dy"  ["でゃ" "でぃ" "でゅ" "でぇ" "でょ"] J;
    NN "n"   ["な" "に" "ぬ" "ね" "の"] NONE;
    NY "ny"  ["にゃ" "に" "にゅ" "にぇ" "にょ"] NN;
    H "h"    ["は" "ひ" "ふ" "へ" "ほ"] NONE;
    HY "hy"  ["ひゃ" "ひ" "ひゅ" "ひぇ" "ひょ"] H;
    F "f"    ["ふぁ" "ふぃ" "ふ" "ふぇ" "ふぉ"] H;
    B "b"    ["ば" "び" "ぶ" "べ" "ぼ"] NONE;
    BY "by"  ["びゃ" "び" "びゅ" "びぇ" "びょ"] B;
    P "p"    ["ぱ" "ぴ" "ぷ" "ぺ" "ぽ"] B;
    PY "py"  ["ぴゃ" "ぴ" "ぴゅ" "ぴぇ" "ぴょ"] P;
    M "m"    ["ま" "み" "む" "め" "も"] NN;
    MY "my"  ["みゃ" "み" "みゅ" "みぇ" "みょ"] M;
    Y "y"    ["や" "い" "ゆ" "いぇ" "よ"] NONE;
    R "r"    ["ら" "り" "る" "れ" "ろ"] NONE;
    RY "ry"  ["りゃ" "り" "りゅ" "りぇ" "りょ"] R;
    W "w"    ["わ" "うぃ" "う" "うぇ" "うぉ"] NONE;
    V "v"    ["ヴぁ" "ヴぃ" "ヴ" "ヴぇ" "ヴぉ"] B;
}

/// Other names for the same thing in Roman letters.
pub(crate) const ROMAN_TOO: &[(&str, &str)] = &[
    ("shi", "si"),
    ("chi", "ti"),
    ("tsu", "tu"),
    ("fu", "hu"),
    ("ji", "zi"),
    ("sha", "sya"),
    ("shu", "syu"),
    ("sho", "syo"),
    ("cha", "tya"),
    ("chu", "tyu"),
    ("cho", "tyo"),
    ("ja", "jya"),
    ("ju", "jyu"),
    ("jo", "jyo"),
];

/// The vowel nearest to one of ours, and the second half if it is two.
pub(crate) fn vowel(p: Phoneme) -> Option<(usize, Option<usize>)> {
    use Phoneme as P;
    const A: usize = 0;
    const I: usize = 1;
    const U: usize = 2;
    const E: usize = 3;
    const O: usize = 4;
    if !p.is_vowel() {
        return None;
    }
    Some(match p {
        P::IY | P::IH | P::IX | P::YY | P::YI | P::IN => (I, None),
        P::UW | P::UH | P::UX | P::UU | P::UN | P::OU => (U, None),
        P::EH | P::E | P::OE | P::OO | P::EN | P::OM => (E, None),
        P::AO | P::O | P::ON | P::OV => (O, None),
        P::EY => (E, Some(I)),
        P::AY => (A, Some(I)),
        P::OY => (O, Some(I)),
        P::AW => (A, Some(U)),
        P::OW => (O, Some(U)),
        _ => (A, None),
    })
}

/// The row nearest to a consonant, or the lone n.
pub(crate) enum Onset {
    Row(usize),
    N,
}

pub(crate) fn onset(p: Phoneme, vowel_next: bool) -> Option<Onset> {
    use Phoneme as P;
    let row = match p {
        P::N | P::NG | P::M | P::NC | P::MV if !vowel_next => return Some(Onset::N),
        P::K | P::KU | P::KY | P::Q => K,
        P::G | P::GU | P::GY | P::GH | P::NG => G,
        P::S | P::TH | P::SR => S,
        P::SH | P::SJ | P::LS => SH,
        P::Z | P::DH | P::DZ | P::ZR => Z,
        P::ZH | P::JH | P::DJ | P::ZJ | P::DR => J,
        P::T | P::TC => T,
        P::CH | P::TJ | P::TR => CH,
        P::TS => TS,
        P::D | P::DC => D,
        P::N | P::NC | P::MV => NN,
        P::NY => NY,
        P::HH | P::X | P::XU | P::HV | P::HU => H,
        P::XJ => HY,
        P::F | P::PH => F,
        P::B | P::BH => B,
        P::P => P,
        P::M => M,
        P::Y | P::ZY => Y,
        P::W | P::WH | P::WY | P::WG => W,
        P::V | P::VW => V,
        P::LY => RY,
        P::DX | P::RR => R,
        p if p.is_vowel() || p.is_pause() => return None,
        _ => R,
    };
    Some(Onset::Row(row))
}

/// With a y after it.
fn softened(row: usize) -> usize {
    match row {
        K => KY,
        G => GY,
        S | SH => SH,
        Z | J => J,
        T | CH | TS => CH,
        D => DY,
        NN => NY,
        H | F => HY,
        B => BY,
        P => PY,
        M => MY,
        R => RY,
        row => row,
    }
}

/// The vowel a consonant is given when it has none.
pub(crate) fn lent(row: usize) -> usize {
    match row {
        T | D => 4,
        CH | J => 1,
        _ => 2,
    }
}

/// What is sung into a vowel at `j`: the row, and how many sounds of the line
/// that takes up.
pub(crate) fn into_vowel(phones: &[Phone], j: usize) -> (usize, usize) {
    let sound = |back: usize| {
        let i = j.checked_sub(back)?;
        onset(phones[i].what, true)
    };
    match sound(1) {
        Some(Onset::Row(Y)) => match sound(2) {
            Some(Onset::Row(row)) if softened(row) != row || matches!(row, SH | J | CH) => {
                (softened(row), 2)
            }
            _ => (Y, 1),
        },
        Some(Onset::Row(W)) => match sound(2) {
            Some(Onset::Row(K)) => (KW, 2),
            _ => (W, 1),
        },
        Some(Onset::Row(row)) => (row, 1),
        _ => (NONE, 0),
    }
}

/// How the sound before something ends: a vowel, n, or silence.
pub(crate) fn ending(p: Option<Phoneme>) -> usize {
    match p {
        Some(p) => match (vowel(p), onset(p, false)) {
            (Some((first, second)), _) => second.unwrap_or(first),
            (_, Some(Onset::N)) => N,
            _ => SILENCE,
        },
        None => SILENCE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &[Phoneme]) -> String {
        let phones: Vec<Phone> = text.iter().map(|&p| Phone::new(p)).collect();
        let mut out = String::new();
        for (j, p) in phones.iter().enumerate() {
            match vowel(p.what) {
                Some((v, second)) => {
                    out += ROWS[into_vowel(&phones, j).0].kana[v];
                    out += second.map_or("", |v| ROWS[0].kana[v]);
                }
                None => {
                    let next = phones.get(j + 1).map(|n| n.what);
                    match onset(p.what, next.is_some_and(|n| n.is_vowel())) {
                        Some(Onset::N) => out += "ん",
                        Some(Onset::Row(r))
                            if !next.is_some_and(|n| {
                                n.is_vowel() || n == Phoneme::Y || n == Phoneme::W
                            }) =>
                        {
                            out += ROWS[r].kana[lent(r)]
                        }
                        _ => {}
                    }
                }
            }
        }
        out
    }

    #[test]
    fn foreign_words_are_said_as_a_japanese_speaker_would() {
        use Phoneme as P;
        assert_eq!(said(&[P::S, P::AA, P::K, P::UH, P::R, P::AA]), "さくら");
        assert_eq!(said(&[P::K, P::Y, P::UW, P::T]), "きゅと");
        assert_eq!(said(&[P::S, P::T, P::R, P::IY, P::NG]), "すとりん");
        assert_eq!(said(&[P::HH, P::EH, P::L, P::OW]), "へろう");
        assert_eq!(said(&[P::V, P::AY, P::B]), "ヴぁいぶ");
    }

    #[test]
    fn every_consonant_has_somewhere_to_go() {
        for p in Phoneme::all() {
            if !p.is_vowel() && !p.is_pause() {
                assert!(onset(p, true).is_some(), "{p:?}");
            } else if p.is_vowel() {
                assert!(vowel(p).is_some());
            }
        }
        assert_eq!(ROWS[0].instead, 0);
    }
}
