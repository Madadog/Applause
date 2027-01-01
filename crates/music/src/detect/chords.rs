//! The beats, explained as a row of chords.
//!
//! Every stretch of beats inside a bar is scored against every chord, and
//! dynamic programming picks the row that explains the most for the fewest
//! changes. Scoring stretches rather than beats is what lets an arpeggio be one
//! chord: no single beat of it need hold all three notes.
//!
//! # What a score is made of
//!
//! For each beat, the share of it the chord accounts for, less what it leaves
//! out (a ninth over a triad is easily forgiven, a minor third over a major
//! chord is not), plus something for a root in the bass. Then, for the stretch:
//! something off for each chord tone nobody played, and something off for an
//! elaborate name, so `C6` has to earn it over `C`.
//!
//! A chord tone may be missing from a beat only if the beat is thin: one or two
//! notes of an arpeggio are let off until the stretch is read as a whole. A
//! beat that is a chord by itself answers for itself, or a `G` and a `D` in
//! turn would add up to a `Gmaj9` nobody played. The root alone may be
//! anywhere in the stretch, because a bass line gives it once and moves on
//! while the hands above leave it out.
//!
//! "No chord" is a candidate like the others, worth a flat amount per beat: a
//! chord that explains less than that is not named.

use applause_time::MusicalTime;

use crate::pattern::PatternNote;
use crate::theory::{Chord, ChordSpan, Key, PitchClass, Quality};

use super::evidence::{Evidence, Heard};
use super::grid::{Grid, Strength};

const QUALITIES: usize = Quality::ALL.len();
/// How many chords there are, before "no chord".
const CHORDS: usize = 12 * QUALITIES;
const NONE: usize = CHORDS;

/// What no chord is worth, per beat of evidence.
const SILENT: f32 = 0.48;
/// What a root in the bass is worth, on an ordinary beat.
const ROOT_BASS: f32 = 0.15;
/// What a root nobody plays costs, and one that only turns up after the chord
/// has started.
const ROOTLESS: f32 = 0.5;
const LATE: f32 = 0.35;
/// What a chord that belongs to the key is worth over one that does not.
const IN_KEY: f32 = 0.08;
/// A pitch class with this share of a stretch is as present as it needs to be.
const PRESENT: f32 = 0.1;

/// What a chord costs to change to, by where the change falls.
fn change(strength: Strength) -> f32 {
    match strength {
        Strength::Bar => 0.3,
        Strength::Half => 0.4,
        Strength::Beat => 0.7,
    }
}

/// How much the bass of a beat says. A bass line lands on the root with the
/// chord and then goes for a walk.
fn footing(strength: Strength) -> f32 {
    match strength {
        Strength::Bar => 3.0,
        Strength::Half => 1.0,
        Strength::Beat => 0.6,
    }
}

/// What one quality looks for.
struct Template {
    /// By semitones above the root: 1 for a chord tone, below zero for a note
    /// the chord does not explain.
    fit: [f32; 12],
    /// Chord tones that have to be there, and what their absence costs.
    needs: [(u8, f32); 5],
    /// What its name costs. Nothing for a plain triad.
    fancy: f32,
}

impl Template {
    /// What the missing chord tones above the root cost. `gone` is how much of
    /// each is missing, by semitones above the root, out of `all`.
    fn lost(&self, gone: &[f32], all: f32) -> f32 {
        if all <= 0.0 {
            return 0.0;
        }
        let mut lost = 0.0;
        for (i, cost) in &self.needs[1..] {
            lost += gone[*i as usize] * cost;
        }
        // One note of three is not most of a chord.
        let half = 0.5 * all;
        if gone[self.needs[1].0 as usize] > half && gone[self.needs[2].0 as usize] > half {
            lost += 0.25 * all;
        }
        lost
    }
}

fn template(q: Quality) -> Template {
    let tones: Vec<u8> = q.intervals().iter().map(|i| i % 12).collect();
    let (major, minor) = (tones.contains(&4), tones.contains(&3));
    let mut fit = [0.0; 12];
    for (i, f) in fit.iter_mut().enumerate() {
        let i = i as u8;
        *f = match i {
            _ if tones.contains(&i) => 1.0,
            1 => -1.1,
            2 => -0.3,
            3 | 4 => -0.9,
            5 if minor => -0.4,
            5 => -0.7,
            6 => -0.9,
            7 => -0.5,
            8 => -0.9,
            9 => -0.45,
            10 => -0.35,
            _ if major => -0.45,
            _ => -0.8,
        };
    }
    let mut needs = [(0, 0.0); 5];
    for (need, &t) in needs[1..].iter_mut().zip(&tones[1..]) {
        // A fifth is so often left out that it costs little; a chord named for
        // its altered fifth has to have it.
        let cost = match t {
            3 | 4 => 0.4,
            7 if q == Quality::Power => 0.7,
            7 if !major && !minor => 0.4,
            7 => 0.15,
            6 | 8 => 0.4,
            2 | 5 => 0.45,
            _ => 0.3,
        };
        *need = (t, cost);
    }
    let fancy = match q {
        Quality::Major | Quality::Minor => 0.0,
        Quality::Dominant7 => 0.04,
        Quality::Major7 | Quality::Minor7 => 0.05,
        Quality::Diminished | Quality::Power => 0.08,
        Quality::HalfDiminished7 | Quality::Diminished7 => 0.08,
        Quality::Sus4 => 0.1,
        Quality::Augmented | Quality::Sus2 | Quality::Dominant7Sus4 => 0.14,
        Quality::Dominant9 | Quality::Major9 | Quality::Minor9 => 0.24,
        Quality::MinorMajor7 | Quality::Major6 | Quality::Minor6 | Quality::Add9 => 0.2,
    };
    Template { fit, needs, fancy }
}

fn chord(index: usize) -> Option<Chord> {
    (index < CHORDS).then(|| {
        Chord::new(
            PitchClass((index / QUALITIES) as u8),
            Quality::ALL[index % QUALITIES],
        )
    })
}

/// The best row of chords: one answer per beat, without its bass.
///
/// With `keys`, one per bar, a chord that belongs to the key is preferred by a
/// little: enough to settle a near tie, not to overrule a note.
pub fn row(grid: &Grid, heard: &Evidence, keys: Option<&[Option<Key>]>) -> Vec<Option<Chord>> {
    let n = grid.beats.len();
    if n == 0 {
        return Vec::new();
    }
    let templates: Vec<Template> = Quality::ALL.iter().map(|q| template(*q)).collect();
    let beats: Vec<Heard> = (0..n).map(|b| heard.heard(b)).collect();

    // `best[j][c]`: the best account of the beats before `j` that ends in `c`.
    // `from[j][c]`: where its last stretch began, and the chord before it.
    let mut best = vec![f32::NEG_INFINITY; (n + 1) * (CHORDS + 1)];
    let mut from = vec![(0u32, NONE as u16); (n + 1) * (CHORDS + 1)];
    let row_of = |j: usize| j * (CHORDS + 1);
    best[..=CHORDS].fill(0.0);
    // The best of each row, for a change of chord.
    let mut top: Vec<(f32, u16)> = vec![(f32::NEG_INFINITY, NONE as u16); n + 1];
    top[0] = (0.0, NONE as u16);

    let mut fits = Vec::new();
    for (b, bar) in grid.bars.iter().enumerate() {
        let key = keys.and_then(|k| k[b]);
        let roots = roots_near(grid, &beats, b);
        let len = bar.to - bar.from;
        score_beats(
            grid,
            bar.from,
            &beats[bar.from..bar.to],
            &roots,
            &templates,
            key,
            &mut fits,
        );
        // Whole stretches of a long bar only: a 12/4 bar has no chord that
        // starts on its fifth beat and stops on its tenth.
        let longest = if len > 4 { 4 } else { len };
        let mut sum = vec![0.0f32; CHORDS];
        for i in 0..len {
            let start = bar.from + i;
            // Every stretch that ends here began earlier, so the row is whole.
            if start > 0 {
                top[start] = highest(&best[row_of(start)..=row_of(start) + CHORDS]);
            }
            let leave = top[start].0 - change(grid.beats[start].strength);
            let came = top[start].1;
            sum.fill(0.0);
            let mut pc = [0.0f32; 12];
            let (mut sure, mut thin) = (0.0, 0.0);
            let opening = beats[start];
            for j in i..len {
                let beat = &beats[bar.from + j];
                for (p, h) in pc.iter_mut().zip(&beat.pc) {
                    *p += h;
                }
                sure += beat.sure;
                if !beat.is_chord() {
                    thin += beat.sure;
                }
                for (s, f) in sum.iter_mut().zip(&fits[j * CHORDS..(j + 1) * CHORDS]) {
                    *s += f;
                }
                if j - i >= longest && !(i == 0 && j + 1 == len) {
                    continue;
                }
                let end = bar.from + j + 1;
                // How much of each pitch class is missing, twice over so that a
                // root can be added without wrapping.
                let mut missing = [0.0f32; 24];
                if sure > 0.0 {
                    for (k, m) in missing.iter_mut().enumerate() {
                        *m = (1.0 - pc[k % 12] / (PRESENT * sure)).max(0.0);
                    }
                }
                let (before, after) = best.split_at_mut(row_of(end));
                let before = &before[row_of(start)..];
                let after = &mut after[..=CHORDS];
                let back = &mut from[row_of(end)..=row_of(end) + CHORDS];
                let mut offer = |c: usize, score: f32| {
                    let (mut total, mut prev) = (before[c], c as u16);
                    if leave > total {
                        (total, prev) = (leave, came);
                    }
                    let total = total + score;
                    if total > after[c] {
                        after[c] = total;
                        back[c] = (start as u32, prev);
                    }
                };
                offer(NONE, sure * SILENT);
                for (root, _) in roots.iter().enumerate().filter(|(_, r)| **r) {
                    let late = match opening.pc[root] < PRESENT * 0.5 * opening.sure {
                        true => LATE * opening.sure,
                        false => 0.0,
                    };
                    let rootless = missing[root] * ROOTLESS * sure + late;
                    let mut gone = [0.0f32; 12];
                    for (g, m) in gone.iter_mut().zip(&missing[root..]) {
                        *g = m * thin;
                    }
                    for (q, t) in templates.iter().enumerate() {
                        let c = root * QUALITIES + q;
                        let score = sum[c] - t.fancy * sure - rootless - t.lost(&gone, thin);
                        offer(c, score);
                    }
                }
            }
        }
    }
    top[n] = highest(&best[row_of(n)..]);

    let mut out = vec![None; n];
    let (mut j, mut c) = (n, top[n].1 as usize);
    while j > 0 {
        let (i, prev) = from[row_of(j) + c];
        out[i as usize..j].fill(chord(c));
        (j, c) = (i as usize, prev as usize);
    }
    rests(grid, &beats, &mut out);
    out
}

fn highest(row: &[f32]) -> (f32, u16) {
    let mut top = (f32::NEG_INFINITY, NONE as u16);
    for (c, s) in row.iter().enumerate() {
        if *s > top.0 {
            top = (*s, c as u16);
        }
    }
    top
}

/// Which roots are worth trying in bar `b`: the pitch classes heard there or
/// next door.
fn roots_near(grid: &Grid, beats: &[Heard], b: usize) -> [bool; 12] {
    let from = grid.bars[b.saturating_sub(1)].from;
    let to = grid.bars[(b + 1).min(grid.bars.len() - 1)].to;
    let mut pc = [0.0f32; 12];
    for beat in &beats[from..to] {
        for (p, h) in pc.iter_mut().zip(&beat.pc) {
            *p += h;
        }
    }
    let floor = pc.iter().sum::<f32>() * 0.03;
    pc.map(|p| p > 0.0 && p >= floor)
}

/// What each chord makes of each beat of a bar, before anything is said about
/// the stretch.
fn score_beats(
    grid: &Grid,
    from: usize,
    beats: &[Heard],
    roots: &[bool; 12],
    templates: &[Template],
    key: Option<Key>,
    out: &mut Vec<f32>,
) {
    out.clear();
    out.resize(beats.len() * CHORDS, 0.0);
    let mut home = [0.0f32; CHORDS];
    if let Some(key) = key {
        for (c, h) in home.iter_mut().enumerate() {
            *h = match chord(c).is_some_and(|c| belongs(c, key)) {
                true => IN_KEY,
                false => 0.0,
            };
        }
    }
    for (b, (beat, out)) in beats
        .iter()
        .zip(out.as_chunks_mut::<CHORDS>().0)
        .enumerate()
    {
        if beat.sure == 0.0 {
            continue;
        }
        for root in (0..12).filter(|r| roots[*r]) {
            let mut turned = [0.0f32; 12];
            for (i, t) in turned.iter_mut().enumerate() {
                *t = beat.pc[(root + i) % 12];
            }
            let whole = beat.is_chord();
            let gone = turned.map(|t| (1.0 - t / (PRESENT * beat.sure)).max(0.0) * beat.sure);
            let foot = footing(grid.beats[from + b].strength);
            let bass = beat
                .bass
                .map(|(pc, deep)| ((pc as usize + 12 - root) % 12, deep * beat.sure));
            for (q, t) in templates.iter().enumerate() {
                let mut s = 0.0;
                for i in 0..12 {
                    s += turned[i] * t.fit[i];
                }
                if let Some((i, deep)) = bass {
                    s += match i {
                        0 => ROOT_BASS * foot * deep,
                        _ if t.fit[i] > 0.0 => 0.0,
                        // A pedal under the chord: half of what it was charged
                        // for being there is given back.
                        _ => -0.5 * t.fit[i] * turned[i] * deep,
                    };
                }
                if whole {
                    s -= t.lost(&gone, beat.sure);
                }
                let c = root * QUALITIES + q;
                out[c] = s + home[c] * beat.sure;
            }
        }
    }
}

/// Whether a chord is made of the notes of a key, the major chord on the fifth
/// of a minor key included.
pub fn belongs(chord: Chord, key: Key) -> bool {
    let leading = |p: PitchClass| key.mode.is_minor() && p.above(key.tonic) == 11;
    let dominant = chord.root.above(key.tonic) == 7;
    chord
        .tones()
        .all(|t| key.contains(t) || (dominant && leading(t)))
}

/// Where nothing has sounded for a bar or more there is no chord, whatever the
/// last one was: it is let go at the bar line after it stopped.
fn rests(grid: &Grid, beats: &[Heard], row: &mut [Option<Chord>]) {
    let mut b = 0;
    while b < beats.len() {
        if beats[b].sure > 0.0 {
            b += 1;
            continue;
        }
        let mut end = b;
        while end < beats.len() && beats[end].sure == 0.0 {
            end += 1;
        }
        let bar = grid.bars[grid.bars.partition_point(|x| x.to <= b)];
        if end - b >= bar.to - bar.from {
            let from = if b == bar.from { b } else { bar.to };
            if from < end {
                row[from..end].fill(None);
            }
        }
        b = end;
    }
}

/// The row as spans, each with the bass it stands on.
pub fn spans(grid: &Grid, heard: &Evidence, row: &[Option<Chord>]) -> Vec<ChordSpan> {
    let mut out: Vec<ChordSpan> = Vec::new();
    let mut b = 0;
    while b < row.len() {
        let mut end = b + 1;
        while end < row.len() && row[end] == row[b] {
            end += 1;
        }
        if let Some(chord) = row[b] {
            for (from, to, bass) in basses(grid, heard, b, end, chord) {
                let at = grid.beats[from].at;
                let last = &grid.beats[to - 1];
                out.push(ChordSpan {
                    at: MusicalTime(at),
                    len: MusicalTime(last.at + last.len - at),
                    chord: Chord { bass, ..chord },
                });
            }
        }
        b = end;
    }
    out
}

/// One chord, cut where its bass settles on another note: `C`, then `C/E`.
///
/// Read half a bar at a time, and only where one note has the bass to itself:
/// a walking bass passes through the third without making an inversion of it,
/// and a bass going from root to fifth and back is a pattern, not two chords.
fn basses(
    grid: &Grid,
    heard: &Evidence,
    from: usize,
    to: usize,
    chord: Chord,
) -> Vec<(usize, usize, Option<PitchClass>)> {
    let mut pieces: Vec<(usize, usize, Option<u8>)> = Vec::new();
    let mut b = from;
    while b < to {
        let mut end = b + 1;
        while end < to && grid.beats[end].strength == Strength::Beat {
            end += 1;
        }
        let mut weight = [0.0f32; 12];
        let mut first = None;
        for (beat, span) in grid.beats.iter().enumerate().take(end).skip(b) {
            let h = heard.heard(beat);
            if let Some((pc, _)) = h.bass {
                weight[pc as usize] += h.sure * span.len as f32;
                first = first.or(Some(pc));
            }
        }
        let total: f32 = weight.iter().sum();
        let steady = first.filter(|pc| weight[*pc as usize] >= total * 0.75);
        match pieces.last_mut() {
            Some(last) if steady.is_none() || steady == last.2 => last.1 = end,
            _ => pieces.push((b, end, steady)),
        }
        b = end;
    }
    let bar_len = |beat: usize| {
        let bar = grid.bars[grid.bars.partition_point(|x| x.to <= beat)];
        bar.to - bar.from
    };
    let fifth = chord.root.up(7).0;
    let many = pieces.len() > 1;
    for p in &mut pieces {
        if many && p.2 == Some(fifth) && p.1 - p.0 < bar_len(p.0) {
            p.2 = Some(chord.root.0);
        }
    }
    let mut out: Vec<(usize, usize, Option<PitchClass>)> = Vec::new();
    for (from, to, pc) in pieces {
        let bass = pc.filter(|p| *p != chord.root.0).map(PitchClass);
        match out.last_mut() {
            Some(last) if last.2 == bass => last.1 = to,
            _ => out.push((from, to, bass)),
        }
    }
    out
}

/// The row again, after spans were changed by hand: each beat takes the chord
/// that has most of it. Beats no span touches keep nothing.
pub fn resample(
    grid: &Grid,
    spans: &[ChordSpan],
    mut row: Vec<Option<Chord>>,
) -> Vec<Option<Chord>> {
    let mut first = 0;
    for (b, beat) in grid.beats.iter().enumerate() {
        let end = beat.at + beat.len;
        while first < spans.len() && spans[first].at.0 + spans[first].len.0 <= beat.at {
            first += 1;
        }
        let mut most = (beat.len / 4, None);
        for s in spans[first..].iter().take_while(|s| s.at.0 < end) {
            let over = end.min(s.at.0 + s.len.0) - beat.at.max(s.at.0);
            if over > most.0 {
                most = (
                    over,
                    Some(Chord {
                        bass: None,
                        ..s.chord
                    }),
                );
            }
        }
        row[b] = most.1;
    }
    row
}

/// Chords as somebody would hold them, high enough to be nobody's bass.
pub fn as_notes(chords: &[ChordSpan]) -> Vec<PatternNote> {
    let held = |c: &ChordSpan| {
        let c = *c;
        let mut keys: Vec<u8> = c.chord.tones().map(|t| 72 + t.0 % 12).collect();
        keys.sort_unstable();
        keys.into_iter().map(move |pitch| PatternNote { at: c.at, len: c.len, pitch, velocity: 1.0 })
    };
    let mut out: Vec<PatternNote> = chords.iter().flat_map(held).collect();
    out.sort_by_key(|n| (n.at, n.pitch));
    out
}
