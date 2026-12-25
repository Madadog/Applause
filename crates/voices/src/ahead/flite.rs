//! **Flite's voices**: files that end in `.flitevox`, made at Carnegie Mellon
//! University with the methods of A. W. Black, "CLUSTERGEN: A Statistical
//! Parametric Synthesizer using Trajectory Modeling" (2006).
//!
//! For every third of a sound the voice has trees of questions: how long is it,
//! how high, and which of some tens of thousands of averages of a moment of
//! somebody's speech is it like. The answers are drawn together into a line and
//! said by a [filter](super::mlsa). It was all told how long a sound is and at
//! what pitch from the start, so it sings as well as it speaks.
//!
//! The layout of the file and what the questions mean are after Flite itself
//! (copyright 1999-2016 Language Technologies Institute, Carnegie Mellon
//! University; the licence is in `FLITE-LICENSE`, beside this); the code is
//! ours.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use applause_speech::{Bank, Phoneme, Stress};

use super::prose::Prose;
use super::smooth::{line, Known};
use super::{mlsa, Phrase, Said, Says};
use crate::bytes::Bytes;
use crate::work::Wanted;

const BEGINS: &[u8] = b"CMU_FLITE_CG_VOX";

struct Voice {
    name: String,
    rate: f32,
    /// Seconds to a frame.
    frame: f32,
    /// The thirds of sounds there are trees for, in their order.
    types: Vec<String>,
    /// The sounds it has, and the thirds of each.
    states: Vec<(String, Vec<String>)>,
    pitch: Vec<Vec<Tree>>,
    averages: Vec<Averages>,
    lengths: Vec<Lengths>,
    smooth: Option<Vec<f32>>,
    alpha: f32,
    sharper: f32,
    gain: f32,
    /// The filters that the buzz and the hiss are shared out by.
    bands: Vec<Vec<f32>>,
}

/// What a moment may be like, and how to find out which it is.
struct Averages {
    trees: Vec<Tree>,
    /// Numbers to each: an average and how much it varies, by turns.
    wide: usize,
    stored: Stored,
}

enum Stored {
    /// A share of the range each number has.
    Even {
        least: Vec<f32>,
        range: Vec<f32>,
        rows: Vec<u16>,
    },
    /// Bytes that are looked up, in tables of their own.
    Looked {
        tables: Vec<Vec<f32>>,
        /// Which number each byte is.
        which: Vec<usize>,
        rows: Vec<u8>,
    },
}

struct Lengths {
    /// For each third of a sound, the average and how much it varies.
    usual: Vec<(String, f32, f32)>,
    tree: Tree,
}

#[derive(Default)]
struct Tree {
    nodes: Vec<Node>,
    asks: Vec<Asks>,
}

struct Node {
    /// What is asked; nothing at the end.
    asks: Option<usize>,
    less: bool,
    /// Where to go on if not; if so, at the next.
    no: usize,
    text: Box<str>,
    number: Option<f32>,
}

/// A question, as a way from where one is to what is asked of it.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
struct Asks {
    /// So many thirds, sounds, syllables and words on.
    state: i8,
    /// Not out of the sound.
    within: bool,
    sound: i8,
    syllable: i8,
    word: i8,
    what: What,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
enum What {
    /// Something never heard of here, which always has the same answer.
    #[default]
    Unknown,
    StateName,
    StateLong,
    StatePlace,
    StateEdge,
    StateIndex,
    StateLeft,
    SoundPlace,
    SoundIndex,
    SoundLeft,
    PhrasePlace,
    PhrasePlaceCounted,
    SoundName,
    /// One of the eight things that are known of every sound.
    Sound(u8),
    IsPause,
    OnsetOrCoda,
    PlaceInSyllable,
    First,
    Last,
    /// Whether there is one of this kind before the vowel, or after.
    Onset(char),
    Coda(char),
    Break,
    Accented,
    Stress,
    SyllableType,
    OnsetSize,
    CodaSize,
    SyllablesIn,
    SyllablesOut,
    StressedIn,
    StressedOut,
    AccentedIn,
    AccentedOut,
    LastAccent,
    NextAccent,
    PhrasesBefore,
    Class,
    Syllables,
}

impl Asks {
    fn read(path: &str) -> Self {
        let mut out = Self::default();
        #[derive(PartialEq)]
        enum At {
            State,
            Sound,
            Syllable,
            Word,
            Phrase,
        }
        // A question about a moment begins by going to its third; one about a
        // third is there already.
        let path = path.strip_prefix("R:mcep_link.parent.").unwrap_or(path);
        let mut at = At::State;
        let mut words = path.split('.').peekable();
        let mut link = "";
        while let Some(w) = words.next() {
            let on: i8 = match w {
                "n" => 1,
                "nn" => 2,
                "p" => -1,
                "pp" => -2,
                _ => 0,
            };
            if on != 0 {
                match at {
                    At::State => {
                        out.state = on;
                        out.within = link == "segstate";
                    }
                    At::Sound => out.sound = on,
                    At::Syllable => out.syllable = on,
                    At::Word => out.word = on,
                    At::Phrase => return Self::default(),
                }
                continue;
            }
            if let Some(relation) = w.strip_prefix("R:") {
                link = relation;
                continue;
            }
            if w == "parent" {
                at = match (at, link) {
                    (At::State, "segstate") => At::Sound,
                    (At::Sound, "SylStructure") => At::Syllable,
                    (At::Syllable, "SylStructure") => At::Word,
                    (At::Word, "Phrase") => At::Phrase,
                    _ => return Self::default(),
                };
                continue;
            }
            if words.peek().is_some() {
                return Self::default();
            }
            let name = w.strip_prefix("lisp_").unwrap_or(w);
            out.what = match (&at, name) {
                (At::State, "name") => What::StateName,
                (At::State, "cg_duration") => What::StateLong,
                (At::State, "cg_state_pos") => What::StateEdge,
                (At::State, "cg_state_place") => What::StatePlace,
                (At::State, "cg_state_index") => What::StateIndex,
                (At::State, "cg_state_rindex") => What::StateLeft,
                (At::State, "cg_phone_place") => What::SoundPlace,
                (At::State, "cg_phone_index") => What::SoundIndex,
                (At::State, "cg_phone_rindex") => What::SoundLeft,
                (At::State, "cg_position_in_phrase") => What::PhrasePlace,
                (At::State, "cg_position_in_phrasep") => What::PhrasePlaceCounted,
                (At::Sound, "name") => What::SoundName,
                (At::Sound, "ph_vc") => What::Sound(0),
                (At::Sound, "ph_vlng") => What::Sound(1),
                (At::Sound, "ph_vheight") => What::Sound(2),
                (At::Sound, "ph_vfront") => What::Sound(3),
                (At::Sound, "ph_vrnd") => What::Sound(4),
                (At::Sound, "ph_ctype") => What::Sound(5),
                (At::Sound, "ph_cplace") => What::Sound(6),
                (At::Sound, "ph_cvox") => What::Sound(7),
                (At::Sound, "is_pau") => What::IsPause,
                (At::Sound, "seg_onsetcoda") => What::OnsetOrCoda,
                (At::Sound, "pos_in_syl") => What::PlaceInSyllable,
                (At::Sound, "syl_initial") => What::First,
                (At::Sound, "syl_final") => What::Last,
                (At::Sound, "onset_fric") => What::Onset('f'),
                (At::Sound, "onset_stop") => What::Onset('s'),
                (At::Sound, "onset_nasal") => What::Onset('n'),
                (At::Sound, "onset_glide") => What::Onset('r'),
                (At::Sound, "coda_fric") => What::Coda('f'),
                (At::Sound, "coda_stop") => What::Coda('s'),
                (At::Sound, "coda_nasal") => What::Coda('n'),
                (At::Sound, "coda_glide") => What::Coda('r'),
                (At::Syllable, "cg_break") => What::Break,
                (At::Syllable, "accented") => What::Accented,
                (At::Syllable, "stress") => What::Stress,
                (At::Syllable, "position_type") => What::SyllableType,
                (At::Syllable, "syl_onsetsize") => What::OnsetSize,
                (At::Syllable, "syl_codasize") => What::CodaSize,
                (At::Syllable, "syl_in") => What::SyllablesIn,
                (At::Syllable, "syl_out") => What::SyllablesOut,
                (At::Syllable, "ssyl_in") => What::StressedIn,
                (At::Syllable, "ssyl_out") => What::StressedOut,
                (At::Syllable, "asyl_in") => What::AccentedIn,
                (At::Syllable, "asyl_out") => What::AccentedOut,
                (At::Syllable, "last_accent") => What::LastAccent,
                (At::Syllable, "next_accent") => What::NextAccent,
                (At::Syllable, "sub_phrases") => What::PhrasesBefore,
                (At::Phrase, "cg_find_phrase_number") => What::PhrasesBefore,
                (At::Word, "gpos") => What::Class,
                (At::Word, "word_numsyls") => What::Syllables,
                _ => What::Unknown,
            };
        }
        out
    }
}

/// What every sound is like: whether it is a vowel; if so how long, how high,
/// how far forward and how round; if not how it is made, where, and whether
/// with the voice.
const SOUNDS: &str = "aa:+l33-000 ae:+s31-000 ah:+s22-000 ao:+l33+000 aw:+d32-000 ax:+a22-000 \
     axr:+a22-ra+ ay:+d32-000 b:-0000sl+ ch:-0000ap- d:-0000sa+ dh:-0000fd+ dx:-a000sa+ \
     eh:+s21-000 el:+s000la+ em:+s000nl+ en:+s000na+ er:+a22-r00 ey:+d21-000 f:-0000fb- \
     g:-0000sv+ hh:-0000fg- hv:-0000fg+ ih:+s11-000 iy:+l11-000 jh:-0000ap+ k:-0000sv- \
     l:-0000la+ m:-0000nl+ n:-0000na+ nx:-0000nd+ ng:-0000nv+ ow:+d23+000 oy:+d23+000 \
     p:-0000sl- r:-0000ra+ s:-0000fa- sh:-0000fp- t:-0000sa- th:-0000fd- uh:+s13+000 \
     uw:+l13+000 v:-0000fb+ w:-0000rl+ y:-0000rp+ z:-0000fa+ zh:-0000fp+";

/// What silence is like.
const NO_TRAITS: &str = "-000000-";

/// The eight letters of [`SOUNDS`] for a sound.
fn traits(name: &str) -> &'static str {
    let mut all = SOUNDS.split(' ').filter_map(|s| s.split_once(':'));
    all.find(|(n, _)| *n == name).map_or(NO_TRAITS, |(_, t)| t)
}

/// Whether every voice for American English has a sound of this name.
pub(super) fn plain(name: &str) -> bool {
    const SOME: &[&str] = &["axr", "dx", "el", "em", "en", "hv", "nx"];
    traits(name) != NO_TRAITS && !SOME.contains(&name)
}

/// What one of our sounds is called there. English is all they have.
pub(super) fn called(p: Phoneme, has: &dyn Fn(&str) -> bool) -> String {
    use Phoneme as P;
    let near = match p {
        P::IX => P::IH,
        P::AXR => P::ER,
        P::DX => P::D,
        P::E => P::EH,
        P::O => P::AO,
        p => p,
    };
    let name = |p: Phoneme| p.sound().arpa.to_lowercase();
    let ways = [name(near), name(near.nearest())];
    let found = ways.into_iter().find(|n| !n.is_empty() && has(n));
    found.unwrap_or_else(|| "pau".into())
}

enum Answer<'a> {
    Text(&'a str),
    Number(f32),
}

impl Answer<'_> {
    const NOTHING: Answer<'static> = Answer::Text("0");

    fn flag(yes: bool) -> Answer<'static> {
        Answer::Text(if yes { "1" } else { "0" })
    }

    fn count(n: usize) -> Answer<'static> {
        Answer::Number(n.min(19) as f32)
    }

    fn number(&self) -> f32 {
        match self {
            Answer::Text(t) => t.parse().unwrap_or(0.0),
            Answer::Number(n) => *n,
        }
    }
}

impl Tree {
    /// Where the answers lead.
    fn end<'a>(&self, answer: impl Fn(Asks) -> Answer<'a>) -> f32 {
        let mut at = 0;
        loop {
            let node = &self.nodes[at];
            let Some(asks) = node.asks else {
                return node.number.unwrap_or(0.0);
            };
            let answer = answer(self.asks[asks]);
            let yes = match (node.less, &answer) {
                (true, a) => a.number() < node.number.unwrap_or(0.0),
                (false, Answer::Text(t)) => **t == *node.text,
                (false, Answer::Number(n)) => node.number == Some(*n),
            };
            at = if yes { at + 1 } else { node.no };
        }
    }
}

/// What is said, in this voice's thirds of sounds, with times.
struct Told<'a> {
    voice: &'a Voice,
    prose: &'a Prose,
    /// Each sound's name, and what it is like.
    names: Vec<(String, &'static str)>,
    states: Vec<State<'a>>,
    /// The thirds of each sound.
    of_sound: Vec<Range<usize>>,
    sung: bool,
}

struct State<'a> {
    name: &'a str,
    sound: usize,
    /// When it ends, in seconds, and its moments.
    end: f32,
    frames: Range<usize>,
}

impl<'a> Told<'a> {
    fn new(voice: &'a Voice, prose: &'a Prose, sung: bool) -> Self {
        let has = |n: &str| voice.states.iter().any(|(s, _)| s == n);
        let mut states = Vec::new();
        let mut of_sound = Vec::new();
        let mut names = Vec::new();
        for (i, s) in prose.sounds.iter().enumerate() {
            let name = match s.syllable {
                None => "pau".into(),
                Some(_) => called(s.what, &has),
            };
            let its = voice.states.iter().find(|(s, _)| *s == name);
            let from = states.len();
            let its = its.map_or(&[][..], |(_, s)| s);
            states.extend(its.iter().map(|name| State {
                name,
                sound: i,
                end: 0.0,
                frames: 0..0,
            }));
            of_sound.push(from..states.len());
            let like = traits(&name);
            names.push((name, like));
        }
        Self {
            voice,
            prose,
            names,
            states,
            of_sound,
            sung,
        }
    }

    /// How long it would itself make each third, in seconds.
    fn lengths(&self) -> Vec<f32> {
        let voice = self.voice;
        let one = |i: usize| {
            let ends = voice.lengths.iter();
            let off: f32 = ends.map(|l| l.tree.end(|a| self.answer(i, 0, a))).sum();
            let off = off / voice.lengths.len().max(1) as f32;
            let usual = voice.lengths.first().map_or(&[][..], |l| &l.usual);
            let its = usual.iter().find(|(n, ..)| n == self.states[i].name);
            let (_, mean, varies) = its
                .or(usual.first())
                .map_or((&"".into(), 0.05, 0.0), |(n, m, v)| (n, *m, *v));
            let long = off * varies + mean;
            if long.is_finite() {
                long.clamp(voice.frame, 3.0)
            } else {
                0.05
            }
        };
        (0..self.states.len()).map(one).collect()
    }

    /// Say when each third ends. Each has a moment at least.
    fn set(&mut self, lengths: &[f32]) {
        let (mut end, mut frames) = (0.0, 0);
        for (s, long) in self.states.iter_mut().zip(lengths) {
            end += long;
            s.end = end;
            let to = (end / self.voice.frame).round() as usize;
            s.frames = frames..to.max(frames + 1);
            frames = s.frames.end;
        }
    }

    /// The moments of some sounds, where `moments` has those of every third.
    fn over(&self, moments: &[Range<usize>], sounds: Range<usize>) -> Range<usize> {
        let first = self.of_sound[sounds.start].start;
        let last = self.of_sound[sounds.end - 1].end - 1;
        moments[first].start..moments[last].end
    }

    fn edges(&self, phrase: usize) -> [f32; 2] {
        let its = self.prose.sounds_of(phrase);
        let end = |sound: usize| {
            let last = self.of_sound[sound].end;
            last.checked_sub(1).map_or(0.0, |s| self.states[s].end)
        };
        [end(its.start - 1), end(its.end - 1)]
    }

    fn answer(&self, state: usize, frame: usize, asks: Asks) -> Answer<'_> {
        let on = |from: usize, by: i8, most: usize| {
            let at = from.checked_add_signed(by.into());
            at.filter(|&at| at < most)
        };
        let prose = self.prose;
        let Some(at) = on(state, asks.state, self.states.len()) else {
            return Answer::NOTHING;
        };
        let its = &self.states[at];
        let here = self.states[state].sound;
        if asks.within && its.sound != here {
            return Answer::NOTHING;
        }
        let whole = self.of_sound[its.sound].clone();
        let since = |from: usize, to: usize| {
            let (from, to) = (from as f32, to.max(from + 1) as f32 - 1.0);
            [
                frame as f32 - from,
                to - frame as f32,
                (frame as f32 - from) / (to - from).max(1.0),
            ]
        };
        let in_state = since(its.frames.start, its.frames.end);
        let first = self.states[whole.start].frames.start;
        let in_sound = since(first, self.states[whole.end - 1].frames.end);
        match asks.what {
            What::StateName => return Answer::Text(its.name),
            What::StateLong => {
                // Asked of the first third of a sound from inside it, the
                // answer has always been when it ends; they learned it so.
                let began = match at.checked_sub(1) {
                    Some(before) if !(asks.within && asks.state < 0 && at == whole.start) => {
                        self.states[before].end
                    }
                    _ => 0.0,
                };
                return Answer::Number(its.end - began);
            }
            What::StateEdge => {
                let edge = if in_state[0] <= 0.0 {
                    "b"
                } else if in_state[1] > 0.0 {
                    "m"
                } else {
                    "e"
                };
                return Answer::Text(edge);
            }
            What::StateIndex => return Answer::Number(in_state[0]),
            What::StateLeft => return Answer::Number(in_state[1]),
            What::StatePlace => return Answer::Number(in_state[2]),
            What::SoundIndex => return Answer::Number(in_sound[0]),
            What::SoundLeft => return Answer::Number(in_sound[1]),
            What::SoundPlace => return Answer::Number(in_sound[2]),
            What::PhrasePlace | What::PhrasePlaceCounted => {
                let Some((_, _, phrase)) = prose.place(here) else {
                    return Answer::Number(-1.0);
                };
                let [from, to] = self.edges(phrase);
                let through = (frame as f32 * self.voice.frame - from) / (to - from).max(1e-3);
                // Speakers sink away towards the end of what they say; whoever
                // sings had better not.
                let through = match self.sung {
                    true => 0.1 + 0.5 * through,
                    false => through,
                };
                let before = match asks.what {
                    What::PhrasePlace => 0.0,
                    _ => phrase as f32,
                };
                return Answer::Number(before + through);
            }
            _ => {}
        }
        let Some(sound) = on(here, asks.sound, prose.sounds.len()) else {
            return Answer::NOTHING;
        };
        let (name, like) = &self.names[sound];
        let vowel = |s: usize| self.names[s].1.starts_with('+');
        let syllable = prose.sounds[sound].syllable;
        let its = syllable.map(|s| prose.syllables[s].sounds.clone());
        let alone = its.clone().unwrap_or(0..0);
        let is = |s: usize, kind: char| {
            let made = self.names[s].1.as_bytes()[5] as char;
            made == kind || kind == 'r' && made == 'l'
        };
        match asks.what {
            What::SoundName => return Answer::Text(name),
            What::Sound(n) => return Answer::Text(&like[n.into()..usize::from(n) + 1]),
            What::IsPause => return Answer::flag(syllable.is_none()),
            What::OnsetOrCoda => {
                let before = its.is_some_and(|its| (sound + 1..its.end).any(vowel));
                return Answer::Text(if before { "onset" } else { "coda" });
            }
            What::PlaceInSyllable => return Answer::count(sound - alone.start.min(sound)),
            What::First => return Answer::flag(sound == alone.start || alone.is_empty()),
            What::Last => return Answer::flag(sound + 1 == alone.end || alone.is_empty()),
            What::Onset(kind) => {
                let mut before = alone.take_while(|&s| !vowel(s));
                return Answer::flag(before.any(|s| is(s, kind)));
            }
            What::Coda(kind) => {
                let mut after = alone.rev().take_while(|&s| !vowel(s));
                return Answer::flag(after.any(|s| is(s, kind)));
            }
            _ => {}
        }
        let Some(syllable) = syllable.and_then(|s| on(s, asks.syllable, prose.syllables.len()))
        else {
            return Answer::NOTHING;
        };
        let its = &prose.syllables[syllable];
        let word = &prose.words[its.word];
        let phrase = prose.syllables_of(word.phrase);
        let stressed = |s: &usize| prose.syllables[*s].stress != Stress::None;
        let accented = |s: &usize| prose.syllables[*s].accent;
        match asks.what {
            What::Break => {
                let last_word = its.word + 1 == prose.words.len();
                let last = prose.phrases[word.phrase].end == its.word + 1;
                return Answer::Text(match syllable + 1 == word.syllables.end {
                    false => "0",
                    true if last_word => "4",
                    true if last => "3",
                    true => "1",
                });
            }
            What::Accented => return Answer::flag(its.accent),
            What::Stress => return Answer::flag(stressed(&syllable)),
            What::SyllableType => {
                let first = syllable == word.syllables.start;
                return Answer::Text(match (first, syllable + 1 == word.syllables.end) {
                    (true, true) => "single",
                    (true, false) => "initial",
                    (false, true) => "final",
                    (false, false) => "mid",
                });
            }
            What::OnsetSize => {
                return Answer::count(its.sounds.clone().take_while(|&s| !vowel(s)).count())
            }
            What::CodaSize => {
                let after = its.sounds.clone().rev().take_while(|&s| !vowel(s));
                return Answer::count(after.count() + 1);
            }
            What::SyllablesIn => return Answer::count(syllable - phrase.start),
            What::SyllablesOut => return Answer::count(phrase.end - 1 - syllable),
            What::StressedIn => {
                return Answer::count((phrase.start + 1..syllable).filter(stressed).count())
            }
            What::StressedOut => {
                return Answer::count((syllable + 1..phrase.end).filter(stressed).count())
            }
            What::AccentedIn => {
                return Answer::count((phrase.start..syllable).filter(accented).count())
            }
            What::AccentedOut => {
                return Answer::count((syllable + 1..phrase.end).filter(accented).count())
            }
            What::LastAccent => {
                let before = (0..=syllable).rev().position(|s| accented(&s));
                return Answer::count(before.unwrap_or(syllable + 1));
            }
            What::NextAccent => {
                let mut after = syllable + 1..prose.syllables.len();
                let left = after.len();
                return Answer::count(after.position(|s| accented(&s)).unwrap_or(left));
            }
            What::PhrasesBefore => return Answer::count(word.phrase),
            _ => {}
        }
        let Some(word) = on(its.word, asks.word, prose.words.len()) else {
            return Answer::NOTHING;
        };
        match asks.what {
            What::Class => Answer::Text(prose.words[word].class),
            What::Syllables => Answer::count(prose.words[word].syllables.len()),
            _ => Answer::NOTHING,
        }
    }
}

impl Averages {
    /// Add one of them to `to`.
    fn add(&self, row: usize, to: &mut [f32]) {
        match &self.stored {
            Stored::Even { least, range, rows } => {
                let its = rows.get(row * self.wide..(row + 1) * self.wide);
                let its = its.into_iter().flatten().zip(least.iter().zip(range));
                for (to, (v, (least, range))) in to.iter_mut().zip(its) {
                    *to += least + f32::from(*v) / 65_535.0 * range;
                }
            }
            Stored::Looked {
                tables,
                which,
                rows,
            } => {
                let its = rows.get(row * which.len()..(row + 1) * which.len());
                for (v, &n) in its.into_iter().flatten().zip(which) {
                    let found = tables.get(n).and_then(|t| t.get(usize::from(*v)));
                    if let (Some(to), Some(v)) = (to.get_mut(n), found) {
                        *to += v;
                    }
                }
            }
        }
    }
}

impl Voice {
    /// How many numbers a spectrum has.
    fn order(&self) -> usize {
        let wide = self.averages.first().map_or(0, |a| a.wide / 2);
        let spare = 2 + self.bands.len();
        wide.saturating_sub(spare) / 2
    }

    fn phrase(&self, phrase: &Phrase, wanted: &dyn Fn() -> bool) -> Option<Said> {
        let prose = Prose::of(&phrase.phones);
        let mut told = Told::new(self, &prose, !phrase.free);
        let mut lengths = told.lengths();
        told.set(&lengths);
        let natural: f32 = lengths.iter().sum::<f32>() - rests(&told, &lengths);
        let asked: f32 = phrase.phones.iter().map(|p| p.long).sum();
        let last = prose.sounds.len() - 1;
        for s in 0..=last {
            let its = &mut lengths[told.of_sound[s].clone()];
            let own: f32 = its.iter().sum();
            let long = match s.checked_sub(1).and_then(|s| phrase.phones.get(s)) {
                None => REST,
                Some(_) if phrase.free => own * asked / natural.max(1e-3),
                Some(p) => p.long.clamp(0.0, 30.0),
            };
            stretch(its, long, told.names[s].0.as_str());
        }
        // Where that puts every third of a sound.
        let (mut end, mut from) = (0.0, 0);
        let mut laid = Vec::with_capacity(lengths.len());
        for long in &lengths {
            end += long;
            let to = ((end / self.frame).round() as usize).max(from);
            laid.push(from..to);
            from = to;
        }
        let frames = self.moments(&told, &laid, phrase, wanted)?;
        let samples = mlsa::sound(&frames, wanted)?;
        let hop = frames.hop;
        let begins = |s: usize| laid.get(told.of_sound[s].start).map_or(0, |l| l.start);
        let starts = (1..=last).map(|s| (begins(s) * hop).min(samples.len()));
        let every = crate::sound::HOP / self.frame;
        let n = (frames.hz.len() as f32 / every) as usize;
        let pitch =
            (0..n).map(|i| frames.hz[((i as f32 * every) as usize).min(frames.hz.len() - 1)]);
        Some(Said {
            starts: starts.collect(),
            pitch: Some(pitch.collect()),
            samples,
        })
    }

    /// What it is like at every moment.
    fn moments(
        &self,
        told: &Told<'_>,
        laid: &[Range<usize>],
        phrase: &Phrase,
        wanted: &dyn Fn() -> bool,
    ) -> Option<mlsa::Frames> {
        let n = laid.last().map_or(0, |l| l.end);
        let wide = self.averages.first().map_or(0, |a| a.wide);
        let models = self.averages.len().max(1) as f32;
        let mut all = vec![0.0f32; n * wide];
        let mut hz = vec![0.0f32; n];
        // How much faster than usual time goes by.
        let mut faster = vec![1.0f32; n];
        for (i, (state, laid)) in told.states.iter().zip(laid).enumerate() {
            if !wanted() {
                return None;
            }
            let kind = self.types.iter().position(|t| t == state.name).unwrap_or(0);
            let own = state.frames.len();
            let mut before = None;
            for (k, f) in laid.clone().enumerate() {
                faster[f] = own as f32 / laid.len() as f32;
                // It is asked about a sound as long as it would itself make it:
                // it has never heard one held for a whole bar, and thinks that
                // whoever does that is running out of breath.
                let moment = state.frames.start + k * own / laid.len();
                if before.replace(moment) == Some(moment) {
                    all.copy_within((f - 1) * wide..f * wide, f * wide);
                    hz[f] = hz[f - 1];
                    continue;
                }
                let ask = |t: &Tree| t.end(|a| told.answer(i, moment, a));
                let trees = || self.pitch.iter().filter_map(|m| m.get(kind));
                hz[f] = trees().map(ask).sum::<f32>() / trees().count().max(1) as f32;
                let row = &mut all[f * wide..(f + 1) * wide];
                for a in &self.averages {
                    if let Some(tree) = a.trees.get(kind) {
                        a.add(ask(tree).max(0.0) as usize, row);
                    }
                }
                row.iter_mut().for_each(|v| *v /= models);
            }
        }
        let order = self.order();
        let voicing = wide - 2;
        self.melody(told, laid, phrase, &mut hz, |f| {
            all[f * wide + voicing] > 0.5
        });
        let mut spectra = vec![0.0f32; n * order];
        for c in 0..order {
            let at = |which: usize| {
                let all = &all;
                move |f: usize| {
                    let i = f * wide + 2 * (1 + which * order + c);
                    (all[i], 1.0 / (all[i + 1] * all[i + 1]).max(1e-9))
                }
            };
            let (still, moves) = (at(0), at(1));
            let moves = |f: usize| (moves(f).0 * faster[f], moves(f).1);
            let its = match &self.smooth {
                Some(window) => line(
                    n,
                    &[
                        Known {
                            weights: &[1.0],
                            at: &still,
                        },
                        Known {
                            weights: window,
                            at: &moves,
                        },
                    ],
                ),
                None => (0..n).map(|f| still(f).0).collect(),
            };
            for (f, v) in its.into_iter().enumerate() {
                spectra[f * order + c] = v;
            }
        }
        // How much of each band is buzz; the rest of it is hiss.
        let taps = self.bands.first().map_or(0, Vec::len);
        let (mut buzz, mut hiss) = (vec![0.0f32; n * taps], vec![0.0f32; n * taps]);
        for f in 0..n {
            for (b, band) in self.bands.iter().enumerate() {
                let share = all[f * wide + 2 * (1 + 2 * order + b)];
                let to = f * taps..(f + 1) * taps;
                for (k, i) in to.enumerate() {
                    buzz[i] += share * band[k];
                    hiss[i] += (1.0 - share) * band[k];
                }
            }
        }
        Some(mlsa::Frames {
            rate: self.rate,
            hop: ((self.rate * self.frame).round() as usize).max(1),
            alpha: self.alpha.into(),
            sharper: phrase.own[super::SHARPNESS].clamp(0.0, 1.0).into(),
            gain: self.gain,
            order,
            spectra,
            hz,
            taps,
            buzz,
            hiss,
        })
    }

    /// The pitch at every moment: its own drawn through the middle of every
    /// syllable, or the notes.
    fn melody(
        &self,
        told: &Told<'_>,
        laid: &[Range<usize>],
        phrase: &Phrase,
        hz: &mut [f32],
        voiced: impl Fn(usize) -> bool,
    ) {
        let prose = told.prose;
        let frames = |sounds: Range<usize>| told.over(laid, sounds);
        let guessed = hz.to_vec();
        let middle = |s: usize| {
            let its = frames(prose.syllables[s].sounds.clone());
            guessed[((its.start + its.end) / 2).min(guessed.len() - 1)]
        };
        let last = prose.syllables.len();
        for s in (0..last).filter(|_| phrase.free) {
            let its = frames(prose.syllables[s].sounds.clone());
            if its.len() < 2 {
                continue;
            }
            let edge = |f: usize| (guessed[f.max(1) - 1] + guessed[f.min(guessed.len() - 1)]) / 2.0;
            let here = middle(s);
            let (from, to) = (edge(its.start), edge(its.end));
            let before = if s > 0 { middle(s - 1) } else { from };
            let after = if s + 1 < last { middle(s + 1) } else { to };
            for (i, f) in its.clone().enumerate() {
                let x = 2.0 * i as f32 / its.len() as f32;
                hz[f] = match x < 1.0 {
                    true => through(x, [before, from, here, to]),
                    false => through(x - 1.0, [from, here, to, after]),
                };
            }
        }
        for (i, s) in prose.sounds.iter().enumerate() {
            let its = frames(i..i + 1);
            let vowel = told.names[i].1.starts_with('+');
            let notes = i.checked_sub(1).and_then(|k| phrase.hz.get(k));
            let long = its.len() as f32;
            for f in its.clone() {
                let sounds = s.syllable.is_some() && (vowel || voiced(f));
                let sung = notes.filter(|_| !phrase.free);
                let x = (f - its.start) as f32 / long;
                let own = sung.map_or(hz[f], |n| n[0] + (n[1] - n[0]) * x);
                hz[f] = if sounds { own.clamp(50.0, 1500.0) } else { 0.0 };
            }
        }
    }
}

/// How long the silences are.
fn rests(told: &Told<'_>, lengths: &[f32]) -> f32 {
    let its = told.states.iter().zip(lengths);
    let silent = its.filter(|(s, _)| told.prose.sounds[s.sound].syllable.is_none());
    silent.map(|(_, l)| l).sum()
}

/// Make the thirds of a sound so long together.
fn stretch(its: &mut [f32], long: f32, name: &str) {
    const LONGER: f32 = 1.3;
    let own: f32 = its.iter().sum::<f32>().max(1e-3);
    let by = long / own;
    // A vowel that is held is held in one place, and gets there and away as
    // ever; one that moves waits before it does.
    let hold = match name {
        "ay" | "ey" | "oy" | "aw" | "ow" => 0,
        _ => its.len() / 2,
    };
    if by <= LONGER || !traits(name).starts_with('+') || its.len() < 3 {
        its.iter_mut().for_each(|l| *l *= by);
        return;
    }
    its.iter_mut().for_each(|l| *l *= LONGER);
    its[hold] += long - own * LONGER;
}

/// The silence before and after, in seconds.
const REST: f32 = 0.06;

/// A curve through four points an equal way apart, between the middle two. E.
/// Catmull and R. Rom, "A class of local interpolating splines" (1974).
fn through(x: f32, [a, b, c, d]: [f32; 4]) -> f32 {
    let cubic = -a + 3.0 * b - 3.0 * c + d;
    let square = 2.0 * a - 5.0 * b + 4.0 * c - d;
    0.5 * (2.0 * b + x * (c - a + x * (square + x * cubic)))
}

impl Says for Voice {
    fn say(&mut self, phrase: &Phrase, wanted: &Wanted<'_>) -> Result<Option<Said>, String> {
        Ok(self.phrase(phrase, &|| wanted.still()))
    }
}

pub(crate) fn open(path: &Path) -> Result<Arc<dyn Bank>, String> {
    let data = super::file(path, BEGINS, "a Flite voice")?;
    let name = crate::file_name(path);
    let voice = read(&data).ok_or_else(|| format!("{name} is damaged, or cut short"))??;
    super::statistical(voice.name.clone(), voice.rate, voice.sharper, voice)
}

/// Nothing if the file is cut short or makes no sense; why not, if it does and
/// it is no use here.
fn read(data: &[u8]) -> Option<Result<Voice, String>> {
    let head = data.iter().position(|&b| b == 0)?;
    let mut b = Bytes::new(&data[head + 1..]);
    if b.u32()? != 1 {
        return Some(Err("this voice was made for another kind of machine".into()));
    }
    let mut features = Vec::new();
    loop {
        let (name, value) = (text(&mut b)?, text(&mut b)?);
        if name == "end_of_features" {
            break;
        }
        features.push((name, value));
        (features.len() < 1000).then_some(())?;
    }
    let said = |name: &str, usual: usize| {
        let found = features.iter().find(|(n, _)| n == name);
        let found = found.and_then(|(_, v)| v.trim().parse().ok());
        found.unwrap_or(usual)
    };
    let count = |name: &str| Some(said(name, 1)).filter(|n| (1..=64).contains(n));
    let name = text(&mut b)?;
    let types = many(&mut b, text)?;
    b.u32()?;
    let rate = b.u32()? as f32;
    // The speaker's average pitch, and how much it varies.
    let _ = (b.f32()?, b.f32()?);
    let pitch = (0..count("num_f0_models")?).map(|_| many(&mut b, tree));
    let pitch: Vec<_> = pitch.collect::<Option<_>>()?;
    let models = count("num_param_models")?;
    let trees: Vec<Vec<Tree>> = (0..models)
        .map(|_| many(&mut b, tree))
        .collect::<Option<_>>()?;
    let drawn = b.u32()? != 0;
    if drawn {
        tree(&mut b)?;
        tree(&mut b)?;
    }
    let mut vectors = Vec::new();
    for _ in 0..models {
        let (wide, _) = (b.u32()? as usize, b.u32()?);
        vectors.push((wide, many(&mut b, |b| padded(b))?));
    }
    if drawn {
        b.u32()?;
        b.u32()?;
        many(&mut b, |b| padded(b).map(|_| ()))?;
    }
    let (least, range) = (decimals(&mut b)?, decimals(&mut b)?);
    let shape = said("model_shape", 1);
    let mut averages = Vec::new();
    let mut tables = Vec::new();
    for _ in 0..models {
        tables.push(if shape > 1 {
            many(&mut b, decimals)?
        } else {
            Vec::new()
        });
    }
    for ((trees, (wide, rows)), tables) in trees.into_iter().zip(vectors).zip(tables) {
        // Some have empty ones at the end of the list.
        if rows.is_empty() {
            continue;
        }
        let most = rows.len() as f32;
        let sure = trees
            .iter()
            .flat_map(|t| &t.nodes)
            .filter(|n| n.asks.is_none());
        sure.map(|n| n.number)
            .all(|n| n.is_some_and(|n| (0.0..most).contains(&n)))
            .then_some(())?;
        (8..=1024).contains(&wide).then_some(())?;
        let stored = match shape {
            1 => {
                let one = |row: &&[u8]| row.len() == 2 * wide;
                (rows.iter().all(one) && least.len() >= wide && range.len() >= wide)
                    .then_some(())?;
                Stored::Even {
                    least: least.clone(),
                    range: range.clone(),
                    rows: rows
                        .concat()
                        .as_chunks()
                        .0
                        .iter()
                        .map(|b| u16::from_le_bytes(*b))
                        .collect(),
                }
            }
            2 | 3 => {
                let which = if shape == 2 {
                    (0..wide).collect()
                } else {
                    kept(wide)?
                };
                let long = which.len().next_multiple_of(2);
                rows.iter().all(|r| r.len() == long).then_some(())?;
                // Two to a number of two bytes, the first in the upper one.
                let turn = |r: &&[u8]| (0..which.len()).map(|i| r[i ^ 1]).collect::<Vec<u8>>();
                Stored::Looked {
                    tables,
                    rows: rows.iter().flat_map(turn).collect(),
                    which,
                }
            }
            _ => return Some(Err("this voice is stored in a way not known here".into())),
        };
        averages.push(Averages {
            trees,
            wide,
            stored,
        });
    }
    let frame = b.f32()?;
    let mut lengths = Vec::new();
    for _ in 0..count("num_dur_models")? {
        let usual = many(&mut b, |b| {
            let (mean, varies) = (b.f32()?, b.f32()?);
            Some((text(b)?, mean, varies))
        })?;
        lengths.push(Lengths {
            usual,
            tree: tree(&mut b)?,
        });
    }
    let states = many(&mut b, |b| {
        let mut all = many(b, text)?;
        (!all.is_empty()).then(|| (all.remove(0), all))
    })?;
    let smooth = b.u32()? != 0;
    let window = decimals(&mut b)?;
    b.u32()?;
    let (alpha, sharper) = (b.f32()?, b.f32()?);
    let (_, mixed, _, _) = (b.u32()?, b.u32()? != 0, b.u32()?, b.u32()?);
    let bands = many(&mut b, |b| {
        let all = padded(b)?.as_chunks().0.iter();
        Some(
            all.map(|b| f64::from_le_bytes(*b) as f32)
                .collect::<Vec<f32>>(),
        )
    })?;
    b.u32()?;
    let gain = b.f32().unwrap_or(1.0);
    let voice = Voice {
        name,
        rate,
        frame,
        types,
        states,
        pitch,
        averages,
        lengths,
        smooth: smooth.then_some(window),
        alpha,
        sharper,
        gain: if gain == 0.0 { 1.0 } else { gain },
        bands: if mixed { bands } else { Vec::new() },
    };
    let has = |n: &str| {
        voice
            .states
            .iter()
            .any(|(s, all)| s == n && !all.is_empty())
    };
    if !["aa", "iy", "s", "n", "pau"].iter().all(|n| has(n)) {
        return Some(Err(
            "this voice does not speak English, the only language known here for its kind".into(),
        ));
    }
    let same = |a: &Averages| a.wide == voice.averages[0].wide && a.wide.is_multiple_of(2);
    let taps = voice.bands.first().map_or(0, Vec::len);
    let sane = !voice.averages.is_empty()
        && voice.averages.iter().all(same)
        && voice.averages[0].wide / 2 == 2 + 2 * voice.order() + voice.bands.len()
        && voice.order() >= 2
        && (8000.0..=crate::grains::FASTEST).contains(&voice.rate)
        && (0.001..=0.05).contains(&voice.frame)
        && (0.0..0.95).contains(&voice.alpha)
        && (0.0..=1.0).contains(&voice.sharper)
        && voice.gain.abs() < 100.0
        && voice
            .smooth
            .as_ref()
            .is_none_or(|w| w.len() % 2 == 1 && w.len() < 10)
        && taps <= 512
        && voice.bands.iter().all(|b| b.len() == taps)
        && voice.states.iter().all(|(_, s)| s.len() <= 16);
    sane.then_some(Ok(voice))
}

/// The numbers that are kept where those nobody needs are left out, in order.
fn kept(wide: usize) -> Option<Vec<usize>> {
    // 57 pairs: the pitch, 25 of the spectrum, how 25 of them move, five bands,
    // and the voice.
    (wide == 114).then_some(())?;
    let still = 2..52;
    let moves = (26..51).map(|pair| 2 * pair + 1);
    let bands = (51..56).map(|pair| 2 * pair);
    Some(still.chain(moves).chain(bands).chain([112, 113]).collect())
}

fn padded<'a>(b: &mut Bytes<'a>) -> Option<&'a [u8]> {
    let n = b.u32()? as usize;
    b.take(n)
}

/// Text ends with a nought, and there may be more of them.
fn text(b: &mut Bytes<'_>) -> Option<String> {
    let all = padded(b)?;
    let end = all.iter().position(|&b| b == 0).unwrap_or(all.len());
    Some(String::from_utf8_lossy(&all[..end]).into_owned())
}

fn decimals(b: &mut Bytes<'_>) -> Option<Vec<f32>> {
    let all = padded(b)?.as_chunks().0.iter();
    Some(all.map(|b| f32::from_le_bytes(*b)).collect())
}

/// A number, and then so many of them.
fn many<'a, T>(
    b: &mut Bytes<'a>,
    mut one: impl FnMut(&mut Bytes<'a>) -> Option<T>,
) -> Option<Vec<T>> {
    let n = b.u32()? as usize;
    // Each has a length of its own to begin with.
    (n <= b.left() / 4).then_some(())?;
    (0..n).map(|_| one(b)).collect()
}

fn tree(b: &mut Bytes<'_>) -> Option<Tree> {
    const TEXT: u16 = 5;
    const DECIMAL: u16 = 3;
    const LEAF: u8 = 255;
    let n = b.u32()? as usize;
    (n > 0 && n <= b.left() / 6).then_some(())?;
    let mut nodes = Vec::with_capacity(n);
    for i in 0..n {
        let (asks, does) = (b.u8()?, b.u8()?);
        let (no, kind) = (usize::from(b.u16()?), b.u16()?);
        let (text, number) = match kind {
            TEXT => {
                let text = text(b)?;
                let number = text.trim().parse().ok();
                (text, number)
            }
            DECIMAL => (String::new(), Some(b.f32()?)),
            _ => (String::new(), Some(b.u32()? as i32 as f32)),
        };
        let end = does == LEAF;
        // Always onwards, so that there is an end to it.
        let sound = end || (does == 0 || does == 2) && no > i && no < n && i + 1 < n;
        sound.then_some(())?;
        nodes.push(Node {
            asks: (!end).then_some(asks.into()),
            less: does == 2,
            no,
            text: text.into(),
            number,
        });
    }
    let asks = many(b, |b| text(b).map(|path| Asks::read(&path)))?;
    let known = |n: &Node| n.asks.is_none_or(|a| a < asks.len());
    nodes.iter().all(known).then_some(Tree { nodes, asks })
}

#[cfg(test)]
mod tests;
