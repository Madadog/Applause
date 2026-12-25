//! **Voices of the HMM-based speech synthesis system**: files that end in
//! `.htsvoice`, made with the HTS toolkit of the Nagoya Institute of Technology
//! (K. Tokuda and others, "Speech synthesis based on hidden Markov models",
//! 2013). Open JTalk and many a singing character have spoken with them.
//!
//! Every sound has five states, one after another, and the voice has a tree of
//! questions for how long those are, what they sound like, how high they are and
//! how much buzz is in them. The questions are asked of a [line of
//! text](labels) that says everything there is to know about a sound and its
//! surroundings. What comes out is drawn together into a line, given back the
//! liveliness that averages lack (T. Toda and K. Tokuda, "A speech parameter
//! generation algorithm considering global variance", 2007), and said by a
//! [filter](super::mlsa).
//!
//! The layout of the file is after hts_engine API (copyright 2001-2015 Nagoya
//! Institute of Technology; the licence is in `HTS-LICENSE`, beside this); the
//! code is ours. The voices that are known here speak English or Japanese, for
//! those are the two whose questions are written down.

mod labels;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use applause_speech::{Bank, Phone};

use super::smooth::{line, Known};
use super::{mlsa, Phrase, Said, Says};
use crate::work::Wanted;
use labels::Label;

struct Voice {
    rate: f32,
    hop: usize,
    /// How the scale of pitch is bent.
    alpha: f32,
    /// States to a sound.
    states: usize,
    japanese: bool,
    /// Every question there is, as the pieces of text it looks for.
    questions: Vec<Vec<Box<str>>>,
    lengths: Model,
    spectrum: Model,
    pitch: Model,
    buzz: Option<Model>,
    /// Sounds that the liveliness is not reckoned from.
    still: Vec<Box<str>>,
}

struct Model {
    /// One for each state.
    trees: Vec<Tree>,
    averages: Averages,
    /// How a thing and its movement are weighed up from the moments around.
    windows: Vec<Vec<f32>>,
    /// How much each number goes up and down over a whole sentence.
    lively: Option<(Tree, Averages)>,
}

struct Averages {
    /// Numbers to each: the averages, how much they vary, and perhaps how
    /// likely there is one at all.
    wide: usize,
    /// Where those of each tree begin, and how many there are.
    of_tree: Vec<(usize, usize)>,
    numbers: Vec<f32>,
}

#[derive(Default)]
struct Tree {
    /// Nothing but a leaf if there are none.
    nodes: Vec<Node>,
    leaf: usize,
}

struct Node {
    asks: usize,
    /// For no and for yes.
    to: [Next; 2],
}

#[derive(Clone, Copy)]
enum Next {
    Node(usize),
    Leaf(usize),
}

/// A label, and the answers it has given already.
struct Asked<'a> {
    voice: &'a Voice,
    text: &'a [u8],
    answers: RefCell<Vec<Option<bool>>>,
}

impl Asked<'_> {
    fn yes(&self, question: usize) -> bool {
        let known = self.answers.borrow()[question];
        known.unwrap_or_else(|| {
            let mut pieces = self.voice.questions[question].iter();
            let yes = pieces.any(|p| alike(self.text, p.as_bytes()));
            self.answers.borrow_mut()[question] = Some(yes);
            yes
        })
    }
}

/// Whether a text is like a pattern: `*` is anything, `?` any one letter.
fn alike(text: &[u8], like: &[u8]) -> bool {
    let (mut t, mut l) = (0, 0);
    // Where the last star was, and how far what it stands for goes.
    let mut star = None;
    while t < text.len() {
        match like.get(l) {
            Some(b'*') => {
                star = Some((l, t));
                l += 1;
            }
            Some(&c) if c == b'?' || c == text[t] => (t, l) = (t + 1, l + 1),
            _ => match &mut star {
                Some((at, upto)) => {
                    *upto += 1;
                    (t, l) = (*upto, *at + 1);
                }
                None => return false,
            },
        }
    }
    like[l..].iter().all(|&c| c == b'*')
}

impl Tree {
    fn end(&self, asked: &Asked<'_>) -> usize {
        let mut at = match self.nodes.is_empty() {
            true => Next::Leaf(self.leaf),
            false => Next::Node(0),
        };
        // In a tree no way is longer than this; in a damaged one it may be.
        for _ in 0..=self.nodes.len() {
            match at {
                Next::Leaf(leaf) => return leaf,
                Next::Node(n) => {
                    let node = &self.nodes[n];
                    at = node.to[usize::from(asked.yes(node.asks))];
                }
            }
        }
        0
    }
}

impl Model {
    fn row(&self, state: usize, asked: &Asked<'_>) -> &[f32] {
        let state = state.min(self.trees.len() - 1);
        self.averages.row(state, self.trees[state].end(asked))
    }
}

impl Averages {
    fn row(&self, tree: usize, which: usize) -> &[f32] {
        let (from, many) = self.of_tree[tree];
        // They are counted from one.
        let at = from + which.clamp(1, many) - 1;
        &self.numbers[at * self.wide..(at + 1) * self.wide]
    }
}

/// So many moments of each of some states, so that they are `long` together:
/// the more, the more that state is known to vary.
fn fit(usual: &[[f32; 2]], long: f32) -> Vec<f32> {
    let own: f32 = usual.iter().map(|u| u[0]).sum();
    let varies: f32 = usual.iter().map(|u| u[1]).sum();
    let more = long - own;
    let one = |[mean, vary]: &[f32; 2]| match more > 0.0 && varies > 0.0 {
        true => mean + more * vary / varies,
        false => mean * long / own.max(1e-3),
    };
    usual.iter().map(one).collect()
}

/// What is said, state by state.
struct Told<'a> {
    labels: Vec<Label>,
    /// For each state: what it is like, the pitch and how likely there is one,
    /// and what the buzz goes through.
    rows: Vec<[&'a [f32]; 3]>,
    /// The moments of each, and how much faster than usual they go by.
    laid: Vec<(Range<usize>, f32)>,
    lively: [Option<&'a [f32]>; 2],
    /// Which labels count for that.
    moves: Vec<bool>,
}

/// The silence before and after, in seconds.
const REST: f32 = 0.06;

impl Voice {
    fn asked<'a>(&'a self, label: &'a Label) -> Asked<'a> {
        Asked {
            voice: self,
            text: label.text.as_bytes(),
            answers: RefCell::new(vec![None; self.questions.len()]),
        }
    }

    fn tell(&self, phrase: &Phrase, wanted: &dyn Fn() -> bool) -> Option<Told<'_>> {
        let phones = &phrase.phones;
        let labels = match self.japanese {
            true => labels::japanese(phones),
            false => labels::english(phones),
        };
        let frame = self.hop as f32 / self.rate;
        let mut rows = Vec::new();
        let mut usual: Vec<Vec<[f32; 2]>> = Vec::new();
        let mut lively = [None; 2];
        for (i, label) in labels.iter().enumerate() {
            if !wanted() {
                return None;
            }
            let asked = self.asked(label);
            let long = self.lengths.row(0, &asked);
            usual.push(
                (0..self.states)
                    .map(|s| {
                        let sane = |v: f32, most| if v > 0.0 { v.min(most) } else { 0.0 };
                        [
                            sane(long[s], 400.0).max(1.0),
                            sane(long[self.states + s], 1e6),
                        ]
                    })
                    .collect(),
            );
            for s in 0..self.states {
                let buzz = self.buzz.as_ref().map_or(&[][..], |m| m.row(s, &asked));
                rows.push([
                    self.spectrum.row(s, &asked),
                    self.pitch.row(s, &asked),
                    buzz,
                ]);
            }
            if i == 0 {
                lively = [&self.spectrum, &self.pitch].map(|m| {
                    let (tree, averages) = m.lively.as_ref()?;
                    Some(averages.row(0, tree.end(&asked)))
                });
            }
        }
        // How long each of them is to be.
        let long = |span: [f32; 2]| -> f32 {
            let part = |(k, p): (usize, &Phone)| {
                let k = k as f32;
                let share = span[1].min(k + 1.0) - span[0].max(k);
                share.max(0.0) * p.long.clamp(0.0, 30.0)
            };
            phones.iter().enumerate().map(part).sum()
        };
        let natural = |u: &[[f32; 2]]| u.iter().map(|u| u[0]).sum::<f32>();
        let both = || {
            labels
                .iter()
                .zip(&usual)
                .filter_map(|(l, u)| Some((l.span?, u)))
        };
        let own: f32 = both().map(|(_, u)| natural(u)).sum();
        let asked: f32 = both().map(|(span, _)| long(span)).sum::<f32>() / frame;
        let mut laid = Vec::with_capacity(rows.len());
        let (mut end, mut from) = (0.0f32, 0);
        for (label, usual) in labels.iter().zip(&usual) {
            let want = match label.span {
                None => REST / frame,
                Some(_) if phrase.free => natural(usual) * asked / own.max(1e-3),
                Some(span) => long(span) / frame,
            };
            for (long, [mean, _]) in fit(usual, want).iter().zip(usual) {
                end += long;
                let to = (end.round() as usize).max(from);
                laid.push((from..to, mean / (to - from).max(1) as f32));
                from = to;
            }
        }
        let moves = labels.iter().map(|l| {
            let text = l.text.as_bytes();
            !self.still.iter().any(|p| alike(text, p.as_bytes()))
        });
        Some(Told {
            moves: moves.collect(),
            labels,
            rows,
            laid,
            lively,
        })
    }

    fn phrase(&self, phrase: &Phrase, wanted: &dyn Fn() -> bool) -> Option<Said> {
        let told = self.tell(phrase, wanted)?;
        let n = told.laid.last().map_or(0, |l| l.0.end);
        // Which state each moment is in.
        let mut state = vec![0usize; n];
        for (s, (its, _)) in told.laid.iter().enumerate() {
            state[its.clone()].fill(s);
        }
        let order = self.spectrum.averages.wide / 2 / self.spectrum.windows.len();
        let mut spectra = vec![0.0f32; n * order];
        let moves = |f: usize| told.moves[state[f] / self.states];
        for c in 0..order {
            if !wanted() {
                return None;
            }
            let mut its = self.drawn(&self.spectrum, &told, &state, 0, c, &|_| true);
            enliven(&mut its, told.lively[0], c, order, &|f| {
                moves(f).then(|| told.laid[state[f]].1)
            });
            for (f, v) in its.into_iter().enumerate() {
                spectra[f * order + c] = v;
            }
        }
        // Where there is a voice: the last number says how likely it is.
        let likely = |f: usize| {
            let label = &told.labels[state[f] / self.states];
            let likely = told.rows[state[f]][1].last().is_some_and(|&p| p > 0.5);
            label.span.is_some() && (likely || label.vowel && !phrase.free)
        };
        let sounds: Vec<bool> = (0..n).map(likely).collect();
        let mut hz = match phrase.free {
            true => {
                let mut its = self.drawn(&self.pitch, &told, &state, 1, 0, &|f| sounds[f]);
                enliven(&mut its, told.lively[1], 0, 1, &|f| {
                    (moves(f) && sounds[f]).then_some(1.0)
                });
                its.iter().map(|lf0| lf0.exp()).collect()
            }
            false => self.notes(&told, phrase, &state),
        };
        for (hz, sounds) in hz.iter_mut().zip(&sounds) {
            *hz = if *sounds { hz.clamp(50.0, 1500.0) } else { 0.0 };
        }
        let taps = self.buzz.as_ref().map_or(0, |m| m.averages.wide / 2);
        let (mut buzz, mut hiss) = (vec![0.0f32; n * taps], vec![0.0f32; n * taps]);
        for f in (0..n).filter(|_| taps > 0) {
            let its = f * taps..(f + 1) * taps;
            hiss[its.start + taps / 2] = 1.0;
            if hz[f] > 0.0 {
                let low = &told.rows[state[f]][2][..taps];
                buzz[its.clone()].copy_from_slice(low);
                hiss[its].iter_mut().zip(low).for_each(|(h, l)| *h -= l);
            }
        }
        let frames = mlsa::Frames {
            rate: self.rate,
            hop: self.hop,
            alpha: self.alpha.into(),
            sharper: phrase.own[super::SHARPNESS].clamp(0.0, 1.0).into(),
            gain: 1.0,
            order,
            spectra,
            hz,
            taps,
            buzz,
            hiss,
        };
        let samples = mlsa::sound(&frames, wanted)?;
        // When each of the sounds that were asked for begins.
        let mut starts = Vec::with_capacity(phrase.phones.len() + 1);
        for k in 0..=phrase.phones.len() {
            let at = told
                .labels
                .iter()
                .position(|l| l.span.is_some_and(|s| (s[0]..s[1]).contains(&(k as f32))));
            let at = at.unwrap_or(told.labels.len() - 1);
            let its = &told.laid[at * self.states].0;
            let end = told.laid[(at + 1) * self.states - 1].0.end;
            let part = told.labels[at].span.map_or(0.0, |s| {
                (k as f32 - s[0]).max(0.0) / (s[1] - s[0]).max(1e-3)
            });
            let begins = its.start as f32 + part * (end - its.start) as f32;
            starts.push(((begins * self.hop as f32) as usize).min(samples.len()));
        }
        let every = crate::sound::HOP * self.rate / self.hop as f32;
        let many = (n as f32 / every) as usize;
        let at = |i: usize| frames.hz[((i as f32 * every) as usize).min(n - 1)];
        Some(Said {
            samples,
            starts,
            pitch: Some((0..many).map(at).collect()),
        })
    }

    /// One number of a stream over time, where `there` is one.
    fn drawn(
        &self,
        model: &Model,
        told: &Told<'_>,
        state: &[usize],
        stream: usize,
        number: usize,
        there: &dyn Fn(usize) -> bool,
    ) -> Vec<f32> {
        let n = state.len();
        let many = model.windows.len();
        let wide = model.averages.wide / 2;
        let one = wide / many;
        let at: Vec<_> = model
            .windows
            .iter()
            .enumerate()
            .map(|(w, weights)| {
                let half = weights.len() / 2;
                move |f: usize| {
                    let around = f.saturating_sub(half)..(f + half + 1).min(n);
                    if !(there(f) && around.into_iter().all(there)) {
                        return (0.0, 0.0);
                    }
                    let row = told.rows[state[f]][stream];
                    let i = w * one + number;
                    // How fast it moves, and how fast that does.
                    let faster = told.laid[state[f]].1.min(4.0).powi(w as i32);
                    (row[i] * faster, 1.0 / row[wide + i].max(1e-9))
                }
            })
            .collect();
        let known: Vec<Known<'_>> = model
            .windows
            .iter()
            .zip(&at)
            .map(|(weights, at)| Known { weights, at })
            .collect();
        line(n, &known)
    }

    /// The notes, wherever they are sung.
    fn notes(&self, told: &Told<'_>, phrase: &Phrase, state: &[usize]) -> Vec<f32> {
        let one = |f: usize| {
            let label = state[f] / self.states;
            let Some(span) = told.labels[label].span else {
                return 0.0;
            };
            let first = told.laid[label * self.states].0.start;
            let end = told.laid[(label + 1) * self.states - 1].0.end;
            let through = (f - first) as f32 / (end - first).max(1) as f32;
            let at = span[0] + (span[1] - span[0]) * through;
            let hz = phrase.hz.get(at as usize);
            hz.map_or(0.0, |n| n[0] + (n[1] - n[0]) * at.fract())
        };
        (0..state.len()).map(one).collect()
    }
}

/// Stretch a line away from its middle until it moves as much as the voice is
/// known to. `counts` says how much a moment counts, if at all.
fn enliven(
    its: &mut [f32],
    lively: Option<&[f32]>,
    number: usize,
    many: usize,
    counts: &dyn Fn(usize) -> Option<f32>,
) {
    let Some(&wanted) = lively.and_then(|l| l[..many].get(number)) else {
        return;
    };
    let sum = |of: &dyn Fn(f32) -> f32| {
        let all = its.iter().enumerate();
        let (mut sum, mut weight) = (0.0f32, 0.0);
        for (f, v) in all {
            if let Some(w) = counts(f) {
                sum += w * of(*v);
                weight += w;
            }
        }
        sum / weight.max(1e-6)
    };
    let mean = sum(&|v| v);
    let varies = sum(&|v| (v - mean) * (v - mean));
    let by = (wanted / varies).sqrt();
    if !by.is_finite() {
        return;
    }
    // A few sounds are no measure of a whole sentence.
    let by = by.clamp(0.5, 3.0);
    for (f, v) in its.iter_mut().enumerate() {
        if counts(f).is_some() {
            *v = mean + (*v - mean) * by;
        }
    }
}

impl Says for Voice {
    fn say(&mut self, phrase: &Phrase, wanted: &Wanted<'_>) -> Result<Option<Said>, String> {
        Ok(self.phrase(phrase, &|| wanted.still()))
    }
}

pub(crate) fn open(path: &Path) -> Result<Arc<dyn Bank>, String> {
    /// As much as goes well with how lively they are.
    const SHARPNESS: f32 = 0.2;
    let data = super::file(path, b"[GLOBAL]", "an HTS voice")?;
    let name = crate::file_name(path);
    let voice = read(&data).ok_or_else(|| format!("{name} is damaged, or cut short"))??;
    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned());
    super::statistical(name.unwrap_or_default(), voice.rate, SHARPNESS, voice)
}

/// Nothing if the file is cut short or makes no sense; why not, if it does and
/// it is no use here.
fn read(data: &[u8]) -> Option<Result<Voice, String>> {
    const DATA: &[u8] = b"[DATA]\n";
    let head = data.windows(DATA.len()).position(|w| w == DATA)?;
    let (head, data) = (
        std::str::from_utf8(&data[..head]).ok()?,
        &data[head + DATA.len()..],
    );
    let mut all: HashMap<&str, &str> = HashMap::new();
    for l in head.lines() {
        if let Some((name, value)) = l.split_once(':') {
            all.insert(name.trim(), value.trim());
        }
    }
    let said = |name: &str| all.get(name).copied();
    let number = |name: &str| said(name)?.parse::<usize>().ok();
    let form = said("FULLCONTEXT_FORMAT")?;
    let japanese = match form {
        "HTS_TTS_JPN" => true,
        "HTS_TTS_ENG" => false,
        _ => {
            return Some(Err(format!(
                "this voice speaks neither English nor Japanese, the two known here for its \
                 kind, but {form}"
            )))
        }
    };
    let states = number("NUM_STATES").filter(|s| (1..=16).contains(s))?;
    let streams: Vec<&str> = said("STREAM_TYPE")?.split(',').collect();
    let [spectrum, pitch, rest @ ..] = &streams[..] else {
        return None;
    };
    let mut parts = Parts {
        all: &all,
        data,
        questions: Vec::new(),
        known: HashMap::new(),
    };
    let option = |stream: &str, name: &str| {
        let all = said(&format!("OPTION[{stream}]"))?;
        let mut each = all.split(',').filter_map(|o| o.split_once('='));
        each.find(|(n, _)| n.trim() == name)?
            .1
            .trim()
            .parse::<f32>()
            .ok()
    };
    if option(spectrum, "GAMMA").is_some_and(|g| g != 0.0) {
        return Some(Err(
            "this voice describes its sounds in a way not known here (line spectral pairs)".into(),
        ));
    }
    let lengths = Model {
        trees: parts.trees("DURATION_TREE", 1)?,
        averages: parts.averages("DURATION_PDF", 1, 2 * states)?,
        windows: Vec::new(),
        lively: None,
    };
    let mut model = |stream: &str, some: bool| {
        let its = |what: &str| format!("{what}[{stream}]");
        let wide = number(&its("VECTOR_LENGTH")).filter(|n| (1..=512).contains(n))?;
        let many = number(&its("NUM_WINDOWS")).filter(|n| (1..=5).contains(n))?;
        let windows = (0..many).map(|w| parts.window(&its("STREAM_WIN"), w));
        let windows = windows.collect::<Option<_>>()?;
        let mut lively = None;
        if number(&its("USE_GV")) == Some(1) {
            let tree = parts.trees(&its("GV_TREE"), 1)?.pop()?;
            lively = Some((tree, parts.averages(&its("GV_PDF"), 1, 2 * wide)?));
        }
        Some(Model {
            windows,
            trees: parts.trees(&its("STREAM_TREE"), states)?,
            averages: parts.averages(
                &its("STREAM_PDF"),
                states,
                2 * wide * many + usize::from(some),
            )?,
            lively,
        })
    };
    let spectrum_model = model(spectrum, false)?;
    let pitch_model = model(pitch, true)?;
    let buzz = match rest {
        [] => None,
        [low, ..] => Some(model(low, false)?),
    };
    let still = said("GV_OFF_CONTEXT").unwrap_or("").split(',');
    let voice = Voice {
        rate: number("SAMPLING_FREQUENCY")? as f32,
        hop: number("FRAME_PERIOD")?,
        alpha: option(spectrum, "ALPHA").unwrap_or(0.0),
        states,
        japanese,
        questions: parts.questions,
        lengths,
        spectrum: spectrum_model,
        pitch: pitch_model,
        buzz,
        still: still.map(|p| p.trim().trim_matches('"').into()).collect(),
    };
    let numbers = |m: &Model| m.averages.wide / 2 / m.windows.len();
    let sane = (8000.0..=crate::grains::FASTEST).contains(&voice.rate)
        && (0.001..=0.05).contains(&(voice.hop as f32 / voice.rate))
        && (0.0..0.95).contains(&voice.alpha)
        && numbers(&voice.spectrum) >= 2
        && numbers(&voice.pitch) == 1
        && voice
            .buzz
            .as_ref()
            .is_none_or(|b| b.windows.len() == 1 && numbers(b) % 2 == 1);
    sane.then_some(Ok(voice))
}

/// What a file is made of, by name.
struct Parts<'a> {
    all: &'a HashMap<&'a str, &'a str>,
    data: &'a [u8],
    questions: Vec<Vec<Box<str>>>,
    /// Questions by what they look for: many are in every tree there is.
    known: HashMap<Vec<Box<str>>, usize>,
}

impl<'a> Parts<'a> {
    /// The bytes of something; `which` of it, if there are several.
    fn bytes(&self, name: &str, which: usize) -> Option<&'a [u8]> {
        let place = self.all.get(name)?.split(',').nth(which)?;
        let (from, to) = place.split_once('-')?;
        let (from, to): (usize, usize) = (from.trim().parse().ok()?, to.trim().parse().ok()?);
        self.data.get(from..to.checked_add(1)?)
    }

    fn window(&self, name: &str, which: usize) -> Option<Vec<f32>> {
        let text = std::str::from_utf8(self.bytes(name, which)?).ok()?;
        let mut all = text.split_whitespace();
        let many: usize = all.next()?.parse().ok()?;
        let all: Vec<f32> = all.map_while(|t| t.parse().ok()).collect();
        let sane = all.len() == many && many % 2 == 1 && many < 10;
        (sane && all.iter().all(|v| v.abs() < 100.0)).then_some(all)
    }

    fn averages(&self, name: &str, trees: usize, wide: usize) -> Option<Averages> {
        let (words, []) = self.bytes(name, 0)?.as_chunks::<4>() else {
            return None;
        };
        let mut from = 0;
        let mut of_tree = Vec::new();
        for w in words.get(..trees)? {
            let many = u32::from_le_bytes(*w) as usize;
            (many > 0 && many <= words.len()).then_some(())?;
            of_tree.push((from, many));
            from += many;
        }
        let numbers = &words[trees..];
        (numbers.len() == from.checked_mul(wide)?).then_some(())?;
        let numbers: Vec<f32> = numbers.iter().map(|w| f32::from_le_bytes(*w)).collect();
        numbers.iter().all(|v| v.is_finite()).then_some(())?;
        Some(Averages {
            wide,
            of_tree,
            numbers,
        })
    }

    /// Questions, and then for each state a tree that asks them.
    fn trees(&mut self, name: &str, many: usize) -> Option<Vec<Tree>> {
        let text = std::str::from_utf8(self.bytes(name, 0)?).ok()?;
        let mut words = Words(text);
        let mut named: HashMap<&str, usize> = HashMap::new();
        let mut trees = Vec::new();
        while let Some(word) = words.next() {
            if word == "QS" {
                let name = words.next()?;
                (words.next()? == "{").then_some(())?;
                let mut pieces: Vec<Box<str>> = Vec::new();
                loop {
                    match words.next()? {
                        "}" => break,
                        piece => pieces.push(piece.into()),
                    }
                }
                let questions = &mut self.questions;
                let which = *self.known.entry(pieces).or_insert_with_key(|pieces| {
                    questions.push(pieces.clone());
                    questions.len() - 1
                });
                named.insert(name, which);
                continue;
            }
            // A tree for such and such labels, which are all there are, and for
            // a state: those are in their order.
            (word == "{").then_some(())?;
            while words.next()? != "}" {}
            words.next()?.starts_with('[').then_some(())?;
            trees.push(Self::tree(&mut words, &named)?);
        }
        (trees.len() >= many).then_some(trees)
    }

    fn tree(words: &mut Words<'_>, named: &HashMap<&str, usize>) -> Option<Tree> {
        let leaf = |word: &str| -> Option<usize> {
            let digits = word.len() - word.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            word[word.len() - digits..].parse().ok()
        };
        let first = words.next()?;
        if first != "{" {
            return Some(Tree {
                nodes: Vec::new(),
                leaf: leaf(first)?,
            });
        }
        let mut lines = Vec::new();
        // They are numbered downwards, but not always without a gap.
        let mut place: HashMap<i64, usize> = HashMap::new();
        loop {
            let word = words.next()?;
            if word == "}" {
                break;
            }
            place.insert(word.parse().ok()?, lines.len());
            lines.push((*named.get(words.next()?)?, [words.next()?, words.next()?]));
        }
        let next = |word: &str| match word.parse::<i64>() {
            Ok(n) if n <= 0 => place.get(&n).copied().map(Next::Node),
            _ => leaf(word).map(Next::Leaf),
        };
        let nodes = lines.into_iter().map(|(asks, [no, yes])| {
            Some(Node {
                asks,
                to: [next(no)?, next(yes)?],
            })
        });
        Some(Tree {
            nodes: nodes.collect::<Option<_>>()?,
            leaf: 0,
        })
    }
}

/// Text in pieces: brackets, what is in quotes, and words.
struct Words<'a>(&'a str);

impl<'a> Iterator for Words<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let text = self
            .0
            .trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let first = text.chars().next()?;
        let (word, rest) = match first {
            '{' | '}' => text.split_at(1),
            '"' => text[1..].split_once('"')?,
            _ => {
                let end = |c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"' | ',');
                text.split_at(text.find(end).unwrap_or(text.len()))
            }
        };
        self.0 = rest;
        Some(word)
    }
}

#[cfg(test)]
mod tests;
