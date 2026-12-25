//! Makes `data/english.bin` out of the CMU Pronouncing Dictionary
//! (<https://github.com/cmusphinx/cmudict>, whose licence is beside it):
//!
//! ```text
//! cargo run --release -p applause-speech --example pack_dictionary -- cmudict.dict crates/speech/data/english.bin
//! ```
//!
//! What is written is not the dictionary but what can be learned from it, and
//! what cannot. Every letter of every word is paired with the sounds it stands
//! for (an alignment, by expectation and maximisation). From the pairs a tree
//! grows for each letter: what it usually says, then what it says before such a
//! letter, then after such another, as long as that mends more than it costs.
//! Such trees were first used for this by Daelemans and van den Bosch,
//! "Language-independent data-oriented grapheme-to-phoneme conversion" (1997).
//! Then every word is said by the trees, and the ones they get wrong are written
//! down whole.
//!
//! So every word of the dictionary is said just as it has it, and a word it has
//! not got is said by rules that were learned from all of those.
//!
//! With `--held-out` it learns from nine words in ten instead and reports how
//! many of the tenth it gets right. The layout of the file is described where
//! it is read: `english.rs`.

use std::collections::{BTreeMap, HashMap};

use applause_speech::english::{self, Reader, LETTERS};
use applause_speech::syllable;
use applause_speech::text::Spelled;
use applause_speech::{Phone, Stress};

/// A letter's share of a word: none, one, or two sounds. Symbols, not phonemes:
/// a vowel with its stress is one symbol.
type Chunk = Vec<u8>;

fn letter(c: u8) -> Option<u8> {
    LETTERS.iter().position(|l| *l == c).map(|k| k as u8 + 1)
}

struct Entry {
    word: String,
    letters: Vec<u8>,
    sounds: Vec<u8>,
}

fn read(path: &str) -> Vec<Entry> {
    let text = std::fs::read_to_string(path).expect("the dictionary");
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let mut parts = line.split_whitespace();
        let Some(word) = parts.next() else { continue };
        // The first way of saying a word is the one that counts.
        if word.contains('(') {
            continue;
        }
        let Some(letters) = word.bytes().map(letter).collect::<Option<Vec<u8>>>() else {
            continue;
        };
        let sounds: Vec<u8> = parts.map(|p| english::symbol(p).expect(p)).collect();
        if letters.len() <= english::LONGEST_WORD {
            out.entry(word.to_string()).or_insert(Entry {
                word: word.into(),
                letters,
                sounds,
            });
        }
    }
    out.into_values().collect()
}

/// The likeliest way to share out a word's sounds among its letters.
fn align(e: &Entry, odds: &HashMap<(u8, Chunk), f64>) -> Option<Vec<Chunk>> {
    let (n, m) = (e.letters.len(), e.sounds.len());
    let at = |i: usize, j: usize| i * (m + 1) + j;
    let mut best = vec![f64::NEG_INFINITY; (n + 1) * (m + 1)];
    let mut from = vec![0usize; (n + 1) * (m + 1)];
    best[0] = 0.0;
    for i in 0..n {
        for j in 0..=m {
            if best[at(i, j)] == f64::NEG_INFINITY {
                continue;
            }
            for take in 0..=2.min(m - j) {
                let chunk = e.sounds[j..j + take].to_vec();
                let odds = odds.get(&(e.letters[i], chunk)).copied().unwrap_or(1e-7);
                let score = best[at(i, j)] + odds.ln();
                if score > best[at(i + 1, j + take)] {
                    best[at(i + 1, j + take)] = score;
                    from[at(i + 1, j + take)] = take;
                }
            }
        }
    }
    if best[at(n, m)] == f64::NEG_INFINITY {
        return None;
    }
    let mut out = vec![Vec::new(); n];
    let mut j = m;
    for i in (0..n).rev() {
        let take = from[at(i + 1, j)];
        out[i] = e.sounds[j - take..j].to_vec();
        j -= take;
    }
    Some(out)
}

fn aligned(entries: &[&Entry]) -> Vec<(Vec<u8>, Vec<Chunk>)> {
    // To begin with, a letter says nothing, or one sound, or (seldom) two.
    let mut odds: HashMap<(u8, Chunk), f64> = HashMap::new();
    for e in entries {
        let (n, m) = (e.letters.len() as f64, e.sounds.len() as f64);
        for (i, l) in e.letters.iter().enumerate() {
            for (j, s) in e.sounds.iter().enumerate() {
                let off = (i as f64 / n - j as f64 / m).abs();
                *odds.entry((*l, vec![*s])).or_default() += (-8.0 * off).exp();
            }
            *odds.entry((*l, vec![])).or_default() += 0.5;
        }
    }
    let mut out = Vec::new();
    for _ in 0..12 {
        let mut total: HashMap<u8, f64> = HashMap::new();
        for ((l, _), n) in &odds {
            *total.entry(*l).or_default() += n;
        }
        for ((l, _), n) in &mut odds {
            *n /= total[l];
        }
        out = entries
            .iter()
            .filter_map(|e| align(e, &odds).map(|a| (e.letters.clone(), a)))
            .collect();
        odds.clear();
        for (letters, chunks) in &out {
            for (l, c) in letters.iter().zip(chunks) {
                *odds.entry((*l, c.clone())).or_default() += 1.0;
            }
        }
    }
    // Pairings seen hardly ever are mistakes, or abbreviations: not to be
    // learned from.
    out.retain(|(letters, chunks)| {
        (letters.iter().zip(chunks)).all(|(l, c)| odds[&(*l, c.clone())] >= 4.0)
    });
    out
}

/// A word's letters, what each says by number, and whether the word had been
/// leaned on before it.
type Learned = (Vec<u8>, Vec<usize>, Vec<u8>);

struct Node {
    letter: u8,
    chunk: usize,
    kids: Vec<Node>,
}

/// Grow the tree under a set of places in words, all alike as far as `depth`.
/// `over` is what the node above says, and so what this one says unless it is
/// worth a node.
fn grow(
    at: &[(u32, u16)],
    words: &[Learned],
    depth: usize,
    letter: u8,
    chunk: usize,
    worth: usize,
) -> Node {
    let mut node = Node {
        letter,
        chunk,
        kids: Vec::new(),
    };
    if depth == english::LOOKS.len() {
        return node;
    }
    let look = english::LOOKS[depth];
    let mut by: BTreeMap<u8, Vec<(u32, u16)>> = BTreeMap::new();
    for &(w, i) in at {
        let word = &words[w as usize];
        let lean = word.2[i as usize];
        by.entry(english::at(&word.0, i as usize, look, lean))
            .or_default()
            .push((w, i));
    }
    for (letter, at) in by {
        let mut count: BTreeMap<usize, usize> = BTreeMap::new();
        for &(w, i) in &at {
            *count.entry(words[w as usize].1[i as usize]).or_default() += 1;
        }
        let right = count.get(&chunk).copied().unwrap_or(0);
        if right == at.len() {
            continue;
        }
        let (&said, &most) = count.iter().max_by_key(|(_, n)| **n).expect("not empty");
        let said = if most > right { said } else { chunk };
        let kid = grow(&at, words, depth + 1, letter, said, worth);
        // A node that says what the one above says is only there for what is
        // under it.
        if !kid.kids.is_empty() || (said != chunk && most - right >= worth) {
            node.kids.push(kid);
        }
    }
    node
}

struct Bits {
    bytes: Vec<u8>,
    used: usize,
}

impl Bits {
    fn put(&mut self, value: u32, bits: usize) {
        for b in (0..bits).rev() {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let last = self.bytes.last_mut().expect("pushed");
            *last |= ((value >> b & 1) as u8) << (7 - self.used % 8);
            self.used += 1;
        }
    }
}

/// Lengths of a Huffman code for these counts, none over fifteen.
fn lengths(counts: &[u64]) -> Vec<u8> {
    let mut counts = counts.to_vec();
    loop {
        let mut heap: Vec<(u64, Vec<usize>)> = (counts.iter().enumerate())
            .filter(|(_, n)| **n > 0)
            .map(|(k, n)| (*n, vec![k]))
            .collect();
        let mut out = vec![0u8; counts.len()];
        while heap.len() > 1 {
            heap.sort_by_key(|h| std::cmp::Reverse(h.0));
            let (a, b) = (heap.pop().expect("two"), heap.pop().expect("two"));
            let both: Vec<usize> = a.1.into_iter().chain(b.1).collect();
            for k in &both {
                out[*k] += 1;
            }
            heap.push((a.0 + b.0, both));
        }
        if out.iter().all(|l| *l <= 15) {
            return out;
        }
        for n in &mut counts {
            *n = n.div_ceil(2);
        }
    }
}

/// Words in order, in blocks, after how many there are, how many bytes they
/// take and where the blocks begin.
fn write_down(out: &mut Vec<u8>, words: &[(Vec<u8>, Vec<u8>)], codes: &[(u32, u8)]) {
    let mut blocks = Vec::new();
    let mut bits = Bits {
        bytes: Vec::new(),
        used: 0,
    };
    for block in words.chunks(english::BLOCK) {
        while !bits.used.is_multiple_of(8) {
            bits.put(0, 1);
        }
        blocks.push(bits.bytes.len());
        let mut last: &[u8] = &[];
        for (letters, sounds) in block {
            let same = (last.iter().zip(letters))
                .take_while(|(a, b)| a == b)
                .count()
                .min(15);
            bits.put(same as u32, 4);
            for l in &letters[same..] {
                bits.put(u32::from(*l), 5);
            }
            bits.put(0, 5);
            for s in sounds.iter().chain([&0]) {
                let (code, long) = codes[*s as usize];
                bits.put(code, long as usize);
            }
            last = letters;
        }
    }
    out.extend((words.len() as u32).to_le_bytes());
    out.extend((bits.bytes.len() as u32).to_le_bytes());
    for b in &blocks {
        out.extend(&(*b as u32).to_le_bytes()[..3]);
    }
    out.extend(&bits.bytes);
}

/// The first syllable, and the first two, of every word that has more, as most
/// of the words that begin so say them: those the trees would have wrong.
fn beginnings(words: &[&Entry], trees: &Reader) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut heard: BTreeMap<Vec<u8>, BTreeMap<Vec<u8>, usize>> = BTreeMap::new();
    for e in words {
        if e.word.contains(['\'', '-', '.']) {
            continue;
        }
        let mut sounds: Vec<Spelled> = (e.sounds.iter())
            .map(|s| {
                let (what, stress) = english::sound(*s);
                Spelled {
                    what,
                    stress,
                    ..Spelled::NONE
                }
            })
            .collect();
        syllable::divide(&mut sounds);
        let starts: Vec<usize> = (1..sounds.len())
            .filter(|k| sounds[*k].begins & Phone::SYLLABLE != 0)
            .collect();
        let hyphens = syllable::hyphens(&e.word, &sounds);
        if hyphens.len() != starts.len() {
            continue;
        }
        for (h, s) in hyphens.iter().zip(&starts).take(2) {
            *heard
                .entry(e.letters[..*h].to_vec())
                .or_default()
                .entry(e.sounds[..*s].to_vec())
                .or_default() += 1;
        }
    }
    let spelled = |sounds: &[u8]| -> Vec<Spelled> {
        let one = |s: &u8| {
            let (what, stress) = english::sound(*s);
            Spelled {
                what,
                stress,
                ..Spelled::NONE
            }
        };
        sounds.iter().map(one).collect()
    };
    (heard.into_iter())
        .filter_map(|(letters, ways)| {
            let all: usize = ways.values().sum();
            // One that is leaned on, of two as common: it is what will be sung.
            let (way, _) = ways.into_iter().max_by_key(|(w, n)| {
                let leaned = w.iter().any(|s| english::sound(*s).1 == Stress::First);
                n * 4 + usize::from(leaned)
            })?;
            let guess = trees.beginning(&letters);
            let right = syllable::alike(&spelled(&guess), &spelled(&way));
            (all >= 3 && !right).then_some((letters, way))
        })
        .collect()
}

/// The whole file. `learn` is what the trees are grown from and `keep` what must
/// come out right whatever they say.
fn pack(learn: &[&Entry], keep: &[&Entry], worth: usize) -> Vec<u8> {
    let aligned = aligned(learn);
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut number: HashMap<Chunk, usize> = HashMap::new();
    let words: Vec<Learned> = aligned
        .into_iter()
        .map(|(letters, said)| {
            let mut lean = 0;
            let leans = (said.iter())
                .map(|c| {
                    let before = lean;
                    lean = c.iter().fold(lean, |l, s| english::leaned(l, *s));
                    before
                })
                .collect();
            let said = said
                .into_iter()
                .map(|c| {
                    *number.entry(c.clone()).or_insert_with(|| {
                        chunks.push(c);
                        chunks.len() - 1
                    })
                })
                .collect();
            (letters, said, leans)
        })
        .collect();
    assert!(chunks.len() <= 1024, "{} chunks", chunks.len());

    let mut places: Vec<(u32, u16)> = Vec::new();
    for (w, (letters, ..)) in words.iter().enumerate() {
        places.extend((0..letters.len()).map(|i| (w as u32, i as u16)));
    }
    let root = grow(&places, &words, 0, 0, usize::MAX, worth);

    // Breadth first, so that a node's children are in a row.
    let mut nodes: Vec<(u8, usize, usize, usize)> = Vec::new();
    let mut row: Vec<&Node> = vec![&root];
    let mut next = 1;
    while !row.is_empty() {
        let mut under = Vec::new();
        for n in row {
            nodes.push((n.letter, n.chunk, n.kids.len(), next));
            next += n.kids.len();
            under.extend(&n.kids);
        }
        row = under;
    }
    assert!(nodes.len() < 1 << 20);

    let mut out: Vec<u8> = Vec::new();
    let word = |out: &mut Vec<u8>, v: usize| out.extend((v as u32).to_le_bytes());
    word(&mut out, chunks.len());
    for c in &chunks {
        out.push(c.first().copied().unwrap_or(0));
        out.push(c.get(1).copied().unwrap_or(0));
    }
    word(&mut out, nodes.len());
    for &(letter, chunk, kids, first) in &nodes {
        let chunk = if chunk == usize::MAX { 0 } else { chunk };
        let n = (letter as u64) << 35 | (kids as u64) << 30 | (chunk as u64) << 20 | first as u64;
        out.extend(&n.to_le_bytes()[..5]);
    }
    let trees = out.len();

    // No exceptions yet, to see which there are.
    let mut bare = out.clone();
    bare.extend([0u8; english::SYMBOLS + 1 + 16]);
    let bare: &'static [u8] = Box::leak(bare.into_boxed_slice());
    let trees_only = Reader::new(bare);
    let mut wrong: Vec<(Vec<u8>, Vec<u8>)> = (keep.iter())
        .filter(|e| trees_only.said(&e.letters) != e.sounds)
        .map(|e| (e.letters.clone(), e.sounds.clone()))
        .collect();
    wrong.sort();
    let begin = beginnings(keep, &trees_only);

    let mut counts = vec![0u64; english::SYMBOLS + 1];
    for (_, sounds) in wrong.iter().chain(&begin) {
        counts[0] += 1;
        for s in sounds {
            counts[*s as usize] += 1;
        }
    }
    let lengths = lengths(&counts);
    let codes = english::codes(&lengths);
    out.extend(&lengths);
    for list in [&wrong, &begin] {
        write_down(&mut out, list, &codes);
    }
    eprintln!(
        "{} chunks, {} nodes in {} bytes; {} of {} words written down, {} beginnings, {} bytes in all",
        chunks.len(),
        nodes.len(),
        trees,
        wrong.len(),
        keep.len(),
        begin.len(),
        out.len()
    );
    out
}

/// How many of these it says right: with their stresses, and without.
fn score(bytes: &[u8], test: &[&Entry]) -> (f64, f64, f64) {
    let reader = Reader::new(Box::leak(bytes.to_vec().into_boxed_slice()));
    let (mut exact, mut plain, mut wrong, mut sounds) = (0, 0, 0, 0);
    let bare = |s: &[u8]| -> Vec<&str> { s.iter().map(|s| english::sound(*s).0.name()).collect() };
    for e in test {
        let said = reader.said(&e.letters);
        exact += usize::from(said == e.sounds);
        let (a, b) = (bare(&said), bare(&e.sounds));
        plain += usize::from(a == b);
        wrong += distance(&a, &b);
        sounds += b.len();
    }
    let n = test.len() as f64;
    (
        exact as f64 / n,
        plain as f64 / n,
        wrong as f64 / sounds as f64,
    )
}

fn distance(a: &[&str], b: &[&str]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut last = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let here = last + usize::from(x != y);
            last = row[j + 1];
            row[j + 1] = here.min(last + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let held_out = args.iter().any(|a| a == "--held-out");
    let worth = (args.iter())
        .find_map(|a| a.strip_prefix("--worth="))
        .map_or(2, |v| v.parse().expect("a number"));
    let paths: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let entries = read(paths[0]);
    let all: Vec<&Entry> = entries.iter().collect();
    if held_out {
        // Every tenth, by a hash of it, so that a word's relations are as
        // likely to be on one side as on the other.
        let tenth = |e: &&Entry| {
            let h = (e.word.bytes()).fold(7u32, |h, b| {
                h.wrapping_mul(31).wrapping_add(u32::from(b)) ^ h >> 11
            });
            h % 10 == 0
        };
        let (test, learn): (Vec<&Entry>, Vec<&Entry>) = all.into_iter().partition(tenth);
        let bytes = pack(&learn, &[], worth);
        let (exact, plain, wrong) = score(&bytes, &test);
        println!(
            "{} words it never saw: {:.1} % right, {:.1} % but for the stress, {:.1} % of sounds wrong",
            test.len(),
            exact * 100.0,
            plain * 100.0,
            wrong * 100.0
        );
        return;
    }
    let bytes = pack(&all, &all, worth);
    let (exact, ..) = score(&bytes, &all);
    assert_eq!(exact, 1.0, "every word must come back as it went in");
    if let Some(to) = paths.get(1) {
        std::fs::write(to, &bytes).expect("written");
    }
}
