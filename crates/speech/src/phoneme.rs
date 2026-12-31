//! **The sounds of speech**: an inventory wide enough for English and for most
//! of what its neighbours say, and the three ways of writing one down.
//!
//! A [`Phoneme`] is a small number that looks itself up in [`TABLE`]. It knows
//! its names (ARPABET for the English ones, IPA and X-SAMPA for all of them),
//! what kind of sound it is and where in the mouth it is made, how long it
//! usually lasts, and which English sound is nearest to it, for a generator that
//! was only ever given English ones.
//!
//! What a phoneme sounds like is not here: that is the business of whichever
//! voice speaks it.
//!
//! The numbers are for use while running. What is saved is always text.
//!
//! Durations: the inherent and the shortest, in milliseconds, after D. H. Klatt,
//! "Synthesis by rule of segmental durations in English sentences" (1979), in
//! Lindblom & Öhman (eds.), *Frontiers of Speech Communication Research*. The
//! sounds English has not got are given those of their nearest relation.

/// One sound. Eight bits, so that a line of them is cheap to copy on the audio
/// thread.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Phoneme(u8);

/// What kind of sound it is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Pause,
    Vowel,
    /// A vowel that moves: its second half is another one.
    Diphthong,
    /// w, y, r, l: a vowel in the place of a consonant.
    Glide,
    Nasal,
    Stop,
    /// A stop that opens into a fricative.
    Affricate,
    Fricative,
    /// One quick touch, or several.
    Tap,
}

/// Where in the mouth it is made. For a vowel, where the tongue is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Lips,
    LipTeeth,
    Teeth,
    Ridge,
    BehindRidge,
    Curled,
    Palate,
    Velum,
    Uvula,
    Throat,
    Glottis,
    Front,
    Central,
    Back,
}

/// What is known of one sound.
#[derive(Debug)]
pub struct Sound {
    /// Its ARPABET name, empty if English has not got it.
    pub arpa: &'static str,
    /// As the IPA writes it: the first is how it is written here, the rest are
    /// other ways it may be read.
    pub ipa: &'static [&'static str],
    pub xsampa: &'static str,
    pub kind: Kind,
    pub place: Place,
    pub voiced: bool,
    /// Milliseconds: what it lasts in a stressed syllable inside a phrase, and
    /// what it cannot be squeezed under.
    pub long: u16,
    pub least: u16,
    /// The English sound to use instead: itself, for an English one.
    pub nearest: Phoneme,
}

macro_rules! sounds {
    ($($id:ident $arpa:literal [$($ipa:literal)+] $xs:literal $kind:ident $place:ident $voiced:literal $long:literal $least:literal $near:ident;)+) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u8)]
        enum Order { $($id),+ }
        impl Phoneme {
            $(pub const $id: Phoneme = Phoneme(Order::$id as u8);)+
        }
        /// Every sound there is, by number.
        pub static TABLE: &[Sound] = &[$(Sound {
            arpa: $arpa,
            ipa: &[$($ipa),+],
            xsampa: $xs,
            kind: Kind::$kind,
            place: Place::$place,
            voiced: $voiced,
            long: $long,
            least: $least,
            nearest: Phoneme::$near,
        }),+];
    };
}

sounds! {
    SIL "SIL" ["_"]             "_"   Pause     Glottis false 120 30  SIL;

    // English vowels.
    IY "IY" ["i" "iː"]          "i"   Vowel     Front   true 155 55  IY;
    IH "IH" ["ɪ"]               "I"   Vowel     Front   true 135 40  IH;
    EH "EH" ["ɛ"]               "E"   Vowel     Front   true 150 70  EH;
    AE "AE" ["æ"]               "{"   Vowel     Front   true 230 80  AE;
    AA "AA" ["ɑ" "ɑː"]          "A"   Vowel     Back    true 240 100 AA;
    AO "AO" ["ɔ" "ɔː"]          "O"   Vowel     Back    true 240 100 AO;
    AH "AH" ["ʌ"]               "V"   Vowel     Central true 140 60  AH;
    AX "AX" ["ə"]               "@"   Vowel     Central true 120 60  AX;
    IX "IX" ["ɨ" "ᵻ"]           "1"   Vowel     Central true 110 40  IX;
    UH "UH" ["ʊ"]               "U"   Vowel     Back    true 160 60  UH;
    UW "UW" ["u" "uː"]          "u"   Vowel     Back    true 210 70  UW;
    UX "UX" ["ʉ" "ʉː"]          "}"   Vowel     Central true 200 70  UW;
    ER "ER" ["ɝ" "ɜːɹ"]         "3`"  Vowel     Central true 180 80  ER;
    AXR "AXR" ["ɚ"]             "@`"  Vowel     Central true 140 60  ER;
    EY "EY" ["eɪ"]              "eI"  Diphthong Front   true 190 100 EY;
    AY "AY" ["aɪ"]              "aI"  Diphthong Central true 250 150 AY;
    OY "OY" ["ɔɪ"]              "OI"  Diphthong Back    true 280 150 OY;
    AW "AW" ["aʊ"]              "aU"  Diphthong Central true 260 100 AW;
    OW "OW" ["oʊ" "əʊ"]         "oU"  Diphthong Back    true 220 80  OW;

    // Other people's.
    A "" ["a" "aː"]             "a"   Vowel     Front   true 230 80  AA;
    E "" ["e" "eː"]             "e"   Vowel     Front   true 180 70  EY;
    O "" ["o" "oː"]             "o"   Vowel     Back    true 190 70  OW;
    OD "" ["ɒ"]                 "Q"   Vowel     Back    true 200 80  AA;
    OX "" ["ɜ" "ɜː"]            "3"   Vowel     Central true 190 80  ER;
    AT "" ["ɐ"]                 "6"   Vowel     Central true 130 50  AH;
    YY "" ["y" "yː"]            "y"   Vowel     Front   true 170 60  UW;
    YI "" ["ʏ"]                 "Y"   Vowel     Front   true 140 45  UH;
    OE "" ["ø" "øː"]            "2"   Vowel     Front   true 190 70  ER;
    OO "" ["œ"]                 "9"   Vowel     Front   true 170 70  ER;
    OU "" ["ɵ"]                 "8"   Vowel     Central true 160 60  UH;
    UU "" ["ɯ"]                 "M"   Vowel     Back    true 170 60  UW;
    OV "" ["ɤ"]                 "7"   Vowel     Back    true 180 70  AH;
    AN "" ["ɑ̃" "ɑ̃"]            "A~"  Vowel     Back    true 250 100 AA;
    AM "" ["ɐ̃" "ã" "ã"]         "6~"  Vowel     Central true 220 90  AH;
    EN "" ["ɛ̃" "ẽ" "ẽ"]         "E~"  Vowel     Front   true 230 90  AE;
    ON "" ["ɔ̃" "õ" "õ"]         "O~"  Vowel     Back    true 240 100 AO;
    OM "" ["œ̃"]                 "9~"  Vowel     Front   true 230 90  AH;
    IN "" ["ĩ" "ĩ"]             "i~"  Vowel     Front   true 200 80  IY;
    UN "" ["ũ" "ũ"]             "u~"  Vowel     Back    true 210 80  UW;

    // English consonants.
    P "P" ["p"]                 "p"   Stop      Lips    false 90 50  P;
    B "B" ["b"]                 "b"   Stop      Lips    true  85 60  B;
    T "T" ["t"]                 "t"   Stop      Ridge   false 75 50  T;
    D "D" ["d"]                 "d"   Stop      Ridge   true  75 50  D;
    K "K" ["k"]                 "k"   Stop      Velum   false 80 60  K;
    G "G" ["ɡ" "g"]             "g"   Stop      Velum   true  80 60  G;
    CH "CH" ["tʃ" "ʧ"]          "tS"  Affricate BehindRidge false 110 70 CH;
    JH "JH" ["dʒ" "ʤ"]          "dZ"  Affricate BehindRidge true 90 60 JH;
    F "F" ["f"]                 "f"   Fricative LipTeeth false 100 80 F;
    V "V" ["v"]                 "v"   Fricative LipTeeth true 60 40  V;
    TH "TH" ["θ"]               "T"   Fricative Teeth   false 90 60  TH;
    DH "DH" ["ð"]               "D"   Fricative Teeth   true  50 30  DH;
    S "S" ["s"]                 "s"   Fricative Ridge   false 105 60 S;
    Z "Z" ["z"]                 "z"   Fricative Ridge   true  75 40  Z;
    SH "SH" ["ʃ"]               "S"   Fricative BehindRidge false 105 80 SH;
    ZH "ZH" ["ʒ"]               "Z"   Fricative BehindRidge true 70 40 ZH;
    HH "HH" ["h"]               "h"   Fricative Glottis false 80 30  HH;
    M "M" ["m"]                 "m"   Nasal     Lips    true  70 60  M;
    N "N" ["n"]                 "n"   Nasal     Ridge   true  60 50  N;
    NG "NG" ["ŋ"]               "N"   Nasal     Velum   true  95 60  NG;
    L "L" ["l"]                 "l"   Glide     Ridge   true  80 40  L;
    LX "LX" ["ɫ"]               "5"   Glide     Ridge   true  90 50  L;
    R "R" ["ɹ" "ɻ"]             "r\\" Glide     BehindRidge true 80 30 R;
    W "W" ["w"]                 "w"   Glide     Lips    true  80 60  W;
    WH "WH" ["ʍ"]               "W"   Glide     Lips    false 70 60  W;
    Y "Y" ["j"]                 "j"   Glide     Palate  true  80 40  Y;
    DX "DX" ["ɾ"]               "4"   Tap       Ridge   true  30 20  D;
    Q "Q" ["ʔ"]                 "?"   Stop      Glottis false 50 25  SIL;

    // Other people's.
    RR "" ["r"]                 "r"   Tap       Ridge   true  90 55  R;
    RU "" ["ʀ"]                 "R\\" Tap       Uvula   true  90 55  R;
    RH "" ["ʁ"]                 "R"   Fricative Uvula   true  70 45  R;
    RD "" ["ɽ"]                 "r`"  Tap       Curled  true  35 25  D;
    X "" ["x"]                  "x"   Fricative Velum   false 100 60 K;
    GH "" ["ɣ"]                 "G"   Fricative Velum   true  65 40  G;
    XU "" ["χ"]                 "X"   Fricative Uvula   false 100 60 K;
    XJ "" ["ç"]                 "C"   Fricative Palate  false 100 60 SH;
    ZY "" ["ʝ"]                 "j\\" Fricative Palate  true  70 40  Y;
    NY "" ["ɲ"]                 "J"   Nasal     Palate  true  80 55  N;
    LY "" ["ʎ"]                 "L"   Glide     Palate  true  80 45  L;
    BH "" ["β"]                 "B"   Fricative Lips    true  60 40  V;
    PH "" ["ɸ"]                 "p\\" Fricative Lips    false 95 60  F;
    VW "" ["ʋ"]                 "P"   Glide     LipTeeth true 65 45  V;
    HV "" ["ɦ"]                 "h\\" Fricative Glottis true  70 30  HH;
    WY "" ["ɥ"]                 "H"   Glide     Palate  true  70 45  W;
    WG "" ["ɰ"]                 "M\\" Glide     Velum   true  70 45  W;
    TS "" ["ts" "ʦ"]            "ts"  Affricate Ridge   false 110 70 S;
    DZ "" ["dz" "ʣ"]            "dz"  Affricate Ridge   true  90 60  Z;
    TJ "" ["tɕ" "ʨ"]            "ts\\" Affricate Palate false 110 70 CH;
    DJ "" ["dʑ" "ʥ"]            "dz\\" Affricate Palate true 90 60  JH;
    SJ "" ["ɕ"]                 "s\\" Fricative Palate  false 105 70 SH;
    ZJ "" ["ʑ"]                 "z\\" Fricative Palate  true  75 45  ZH;
    SR "" ["ʂ"]                 "s`"  Fricative Curled  false 105 70 SH;
    ZR "" ["ʐ"]                 "z`"  Fricative Curled  true  75 45  ZH;
    TR "" ["tʂ" "ʈʂ"]           "ts`" Affricate Curled  false 110 70 CH;
    DR "" ["dʐ" "ɖʐ"]           "dz`" Affricate Curled  true  90 60  JH;
    TC "" ["ʈ"]                 "t`"  Stop      Curled  false 80 50  T;
    DC "" ["ɖ"]                 "d`"  Stop      Curled  true  75 50  D;
    NC "" ["ɳ"]                 "n`"  Nasal     Curled  true  65 50  N;
    LC "" ["ɭ"]                 "l`"  Glide     Curled  true  80 45  L;
    KY "" ["c"]                 "c"   Stop      Palate  false 85 60  K;
    GY "" ["ɟ"]                 "J\\" Stop      Palate  true  80 60  G;
    KU "" ["q"]                 "q"   Stop      Uvula   false 85 60  K;
    GU "" ["ɢ"]                 "G\\" Stop      Uvula   true  80 60  G;
    HU "" ["ħ"]                 "X\\" Fricative Throat  false 95 60  HH;
    AY_N "" ["ʕ"]               "?\\" Fricative Throat  true  65 40  AA;
    LS "" ["ɬ"]                 "K"   Fricative Ridge   false 100 60 SH;
    LZ "" ["ɮ"]                 "K\\" Fricative Ridge   true  75 45  L;
    MV "" ["ɱ"]                 "F"   Nasal     LipTeeth true 70 55  M;
}

/// Where each is heard. See [`Phoneme::like`].
static LIKE: &[(Phoneme, &str)] = &[
    (Phoneme::IY, "see"),
    (Phoneme::IH, "sit"),
    (Phoneme::EH, "bed"),
    (Phoneme::AE, "cat"),
    (Phoneme::AA, "father"),
    (Phoneme::AO, "law"),
    (Phoneme::AH, "cup"),
    (Phoneme::AX, "about"),
    (Phoneme::IX, "roses"),
    (Phoneme::UH, "book"),
    (Phoneme::UW, "moon"),
    (Phoneme::UX, "few"),
    (Phoneme::ER, "bird"),
    (Phoneme::AXR, "butter"),
    (Phoneme::EY, "day"),
    (Phoneme::AY, "my"),
    (Phoneme::OY, "boy"),
    (Phoneme::AW, "now"),
    (Phoneme::OW, "go"),
    (Phoneme::A, "Spanish casa"),
    (Phoneme::E, "French été"),
    (Phoneme::O, "Spanish loco"),
    (Phoneme::OD, "British hot"),
    (Phoneme::OX, "British bird"),
    (Phoneme::AT, "German besser"),
    (Phoneme::YY, "French tu"),
    (Phoneme::YI, "German fünf"),
    (Phoneme::OE, "French deux"),
    (Phoneme::OO, "French sœur"),
    (Phoneme::OU, "Swedish full"),
    (Phoneme::UU, "Turkish ı"),
    (Phoneme::OV, "Vietnamese ơ"),
    (Phoneme::AN, "French sans"),
    (Phoneme::AM, "Portuguese lã"),
    (Phoneme::EN, "French vin"),
    (Phoneme::ON, "French bon"),
    (Phoneme::OM, "French un"),
    (Phoneme::IN, "Portuguese sim"),
    (Phoneme::UN, "Portuguese um"),
    (Phoneme::P, "pie"),
    (Phoneme::B, "buy"),
    (Phoneme::T, "tie"),
    (Phoneme::D, "die"),
    (Phoneme::K, "key"),
    (Phoneme::G, "go"),
    (Phoneme::CH, "chin"),
    (Phoneme::JH, "joy"),
    (Phoneme::F, "fan"),
    (Phoneme::V, "van"),
    (Phoneme::TH, "thin"),
    (Phoneme::DH, "this"),
    (Phoneme::S, "sun"),
    (Phoneme::Z, "zoo"),
    (Phoneme::SH, "she"),
    (Phoneme::ZH, "vision"),
    (Phoneme::HH, "hat"),
    (Phoneme::M, "me"),
    (Phoneme::N, "no"),
    (Phoneme::NG, "sing"),
    (Phoneme::L, "low"),
    (Phoneme::LX, "full"),
    (Phoneme::R, "red"),
    (Phoneme::W, "we"),
    (Phoneme::WH, "Scottish which"),
    (Phoneme::Y, "yes"),
    (Phoneme::DX, "American water"),
    (Phoneme::Q, "uh-oh"),
    (Phoneme::RR, "Spanish perro"),
    (Phoneme::RU, "rolled in the throat"),
    (Phoneme::RH, "French rouge"),
    (Phoneme::RD, "Hindi ṛ"),
    (Phoneme::X, "German Bach"),
    (Phoneme::GH, "Spanish lago"),
    (Phoneme::XU, "Hebrew ḥet"),
    (Phoneme::XJ, "German ich"),
    (Phoneme::ZY, "Swedish jord"),
    (Phoneme::NY, "Spanish niño"),
    (Phoneme::LY, "Italian figlio"),
    (Phoneme::BH, "Spanish lobo"),
    (Phoneme::PH, "Japanese fu"),
    (Phoneme::VW, "Hindi v"),
    (Phoneme::HV, "Dutch hoed"),
    (Phoneme::WY, "French huit"),
    (Phoneme::WG, "a w without the lips"),
    (Phoneme::TS, "cats"),
    (Phoneme::DZ, "beds"),
    (Phoneme::TJ, "Japanese chi"),
    (Phoneme::DJ, "Japanese ji"),
    (Phoneme::SJ, "Japanese shi"),
    (Phoneme::ZJ, "Polish źle"),
    (Phoneme::SR, "Mandarin shī"),
    (Phoneme::ZR, "Polish żaba"),
    (Phoneme::TR, "Mandarin zhī"),
    (Phoneme::DR, "Polish dżem"),
    (Phoneme::TC, "Hindi ṭ"),
    (Phoneme::DC, "Hindi ḍ"),
    (Phoneme::NC, "Hindi ṇ"),
    (Phoneme::LC, "Swedish Karl"),
    (Phoneme::KY, "Hungarian tyúk"),
    (Phoneme::GY, "Hungarian gyár"),
    (Phoneme::KU, "Arabic qalb"),
    (Phoneme::GU, "a g far back"),
    (Phoneme::HU, "Arabic ḥubb"),
    (Phoneme::AY_N, "Arabic ʿayn"),
    (Phoneme::LS, "Welsh llan"),
    (Phoneme::LZ, "Zulu dla"),
    (Phoneme::MV, "comfort"),
];

/// How many there are.
pub const COUNT: usize = TABLE.len();

impl Phoneme {
    pub fn all() -> impl DoubleEndedIterator<Item = Phoneme> {
        (0..COUNT as u8).map(Phoneme)
    }

    /// The one with this number, if there is one.
    pub fn at(index: usize) -> Option<Phoneme> {
        (index < COUNT).then_some(Phoneme(index as u8))
    }

    #[inline]
    pub fn index(self) -> usize {
        usize::from(self.0)
    }

    #[inline]
    pub fn sound(self) -> &'static Sound {
        &TABLE[self.index()]
    }

    #[inline]
    pub fn kind(self) -> Kind {
        self.sound().kind
    }

    /// What a syllable is built round, and what is sung.
    #[inline]
    pub fn is_vowel(self) -> bool {
        matches!(self.kind(), Kind::Vowel | Kind::Diphthong)
    }

    #[inline]
    pub fn is_pause(self) -> bool {
        self.kind() == Kind::Pause
    }

    /// Whether the mouth is open enough for the voice to go on ringing: a
    /// vowel, a glide or a nasal.
    pub fn is_sonorant(self) -> bool {
        self.is_vowel() || matches!(self.kind(), Kind::Glide | Kind::Nasal)
    }

    pub fn is_voiced(self) -> bool {
        self.sound().voiced
    }

    /// A nasal vowel: it is let out through the nose as well.
    pub fn is_nasal_vowel(self) -> bool {
        (Self::AN.0..=Self::UN.0).contains(&self.0)
    }

    /// The English one to use where only those are known.
    pub fn nearest(self) -> Phoneme {
        self.sound().nearest
    }

    /// By its ARPABET name, in either case and without a stress.
    pub fn from_arpa(name: &str) -> Option<Phoneme> {
        if name.is_empty() {
            return None;
        }
        let same = |s: &Sound| s.arpa.eq_ignore_ascii_case(name);
        TABLE.iter().position(same).and_then(Self::at)
    }

    pub fn from_xsampa(name: &str) -> Option<Phoneme> {
        TABLE
            .iter()
            .position(|s| s.xsampa == name)
            .and_then(Self::at)
    }

    /// The one that `text` begins with as the IPA writes it, and how many bytes
    /// of it that was: the longest that fits.
    pub fn from_ipa(text: &str) -> Option<(Phoneme, usize)> {
        let mut best: Option<(Phoneme, usize)> = None;
        for p in Self::all() {
            for ipa in p.sound().ipa {
                if text.starts_with(ipa) && best.is_none_or(|(_, n)| ipa.len() > n) {
                    best = Some((p, ipa.len()));
                }
            }
        }
        best
    }

    /// An English word it is in, or somebody else's; empty if there is no telling
    /// it so shortly.
    pub fn like(self) -> &'static str {
        LIKE.iter().find(|l| l.0 == self).map_or("", |l| l.1)
    }

    /// The two vowels one that moves goes between, for having them apart.
    pub fn halves(self) -> Option<[Phoneme; 2]> {
        Some(match self {
            Self::EY => [Self::EH, Self::IH],
            Self::AY => [Self::AA, Self::IH],
            Self::OY => [Self::AO, Self::IH],
            Self::AW => [Self::AA, Self::UH],
            Self::OW => [Self::AO, Self::UH],
            _ => return None,
        })
    }

    /// How it is written here: ARPABET if it has a name there, IPA if not.
    pub fn name(self) -> &'static str {
        match self.sound().arpa {
            "" => self.ipa(),
            arpa => arpa,
        }
    }

    pub fn ipa(self) -> &'static str {
        self.sound().ipa[0]
    }

    pub fn xsampa(self) -> &'static str {
        self.sound().xsampa
    }
}

impl std::fmt::Debug for Phoneme {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_finds_its_own_sound_and_no_other() {
        for p in Phoneme::all() {
            let s = p.sound();
            if !s.arpa.is_empty() {
                assert_eq!(Phoneme::from_arpa(s.arpa), Some(p));
                assert_eq!(Phoneme::from_arpa(&s.arpa.to_lowercase()), Some(p));
            }
            assert_eq!(Phoneme::from_xsampa(s.xsampa), Some(p), "{}", s.xsampa);
            for ipa in s.ipa {
                assert_eq!(Phoneme::from_ipa(ipa), Some((p, ipa.len())), "{ipa}");
            }
        }
    }

    #[test]
    fn it_is_said_of_every_sound_where_it_is_heard() {
        for p in Phoneme::all().filter(|p| !p.is_pause()) {
            assert!(!p.like().is_empty(), "{p:?}");
            let moves = p.kind() == Kind::Diphthong;
            assert_eq!(p.halves().is_some(), moves, "{p:?}");
        }
    }

    #[test]
    fn what_stands_in_for_a_foreign_sound_is_english_and_of_its_kind() {
        for p in Phoneme::all() {
            let near = p.nearest();
            assert!(!near.sound().arpa.is_empty(), "{p:?}");
            assert_eq!(near.nearest(), near);
            if p != Phoneme::AY_N {
                assert_eq!(p.is_vowel(), near.is_vowel(), "{p:?}");
            }
            assert!(p.sound().least < p.sound().long);
        }
        assert_eq!(Phoneme::X.nearest(), Phoneme::K);
        assert!(Phoneme::AN.is_nasal_vowel() && !Phoneme::AA.is_nasal_vowel());
    }
}
