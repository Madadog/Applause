//! The bars, explained as a row of keys.
//!
//! A key is more than its seven notes: C major and A minor have the same ones.
//! What tells them apart is where the music rests, so each bar is scored both
//! for its notes and for what its chords *do* in the key: a tonic, a dominant
//! that resolves, the first chord and the last.
//!
//! As with chords, changing costs something, and here it costs a good deal:
//! one borrowed chord or one secondary dominant is not a modulation, and a
//! final chorus up a tone is.

use applause_time::MusicalTime;

use crate::theory::{Chord, Key, KeySpan, Mode, PitchClass, Quality};

use super::evidence::Evidence;
use super::grid::Grid;

/// The modes worth telling apart. The other scales are ways of playing these.
const MODES: [Mode; 4] = [Mode::Major, Mode::Minor, Mode::Dorian, Mode::Mixolydian];
const KEYS: usize = 12 * MODES.len();

/// What a change of key costs, in bars that fit. A relative key, one with the
/// same notes, costs more: the verse leaning on its sixth chord is still in the
/// key.
const CHANGE: f32 = 2.2;
const RELATIVE: f32 = 4.0;
/// What a mode has to earn over plain major and minor, each bar.
const MODAL: f32 = 0.1;
/// What starting every fourth bar on the tonic is worth: songs go round, and
/// they go round to somewhere.
const ROUND: f32 = 0.2;

fn key(index: usize) -> Key {
    Key::new(
        PitchClass((index / MODES.len()) as u8),
        MODES[index % MODES.len()],
    )
}

/// How each pitch class sits in a mode, by semitones above the tonic.
fn profile(mode: Mode) -> [f32; 12] {
    let mut out = [-1.0f32; 12];
    for s in mode.steps() {
        out[*s as usize] = 1.0;
    }
    for (i, more) in [
        (0, 0.15),
        (7, 0.08),
        (if mode.is_minor() { 3 } else { 4 }, 0.1),
    ] {
        out[i] += more;
    }
    match mode {
        // The raised leading note is in every minor piece, the raised sixth on
        // the way to it in many.
        Mode::Minor => {
            out[11] = 0.3;
            out[9] = -0.4;
        }
        Mode::Dorian => {
            out[11] = -0.2;
            out[8] = -0.6;
        }
        // The flat seventh of a blues, or of a chord borrowed for a bar.
        Mode::Major => out[10] = -0.5,
        _ => {
            out[11] = -0.5;
            out[3] = -0.5;
        }
    }
    out
}

/// What kind of third and seventh a chord has: all a key cares about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Major,
    Dominant,
    Minor,
    Diminished,
    Open,
}

fn kind(q: Quality) -> Kind {
    match q {
        Quality::Major
        | Quality::Major7
        | Quality::Major6
        | Quality::Major9
        | Quality::Add9
        | Quality::Augmented => Kind::Major,
        Quality::Dominant7 | Quality::Dominant9 | Quality::Dominant7Sus4 => Kind::Dominant,
        Quality::Minor
        | Quality::Minor7
        | Quality::MinorMajor7
        | Quality::Minor6
        | Quality::Minor9 => Kind::Minor,
        Quality::Diminished | Quality::HalfDiminished7 | Quality::Diminished7 => Kind::Diminished,
        Quality::Sus2 | Quality::Sus4 | Quality::Power => Kind::Open,
    }
}

/// Whether a chord is the tonic of a key. A power chord may be.
fn is_home(chord: Chord, key: Key) -> bool {
    chord.root == key.tonic
        && match kind(chord.quality) {
            Kind::Major | Kind::Dominant => !key.mode.is_minor(),
            Kind::Minor => key.mode.is_minor(),
            Kind::Open => true,
            Kind::Diminished => false,
        }
}

/// What a chord is worth to a key, for each bar of it.
fn function(chord: Chord, key: Key) -> f32 {
    use Kind as K;
    if is_home(chord, key) {
        return match kind(chord.quality) {
            K::Open => 0.4,
            _ => 0.5,
        };
    }
    let kind = kind(chord.quality);
    let major = matches!(kind, K::Major | K::Dominant | K::Open);
    let minor = matches!(kind, K::Minor | K::Open);
    let dim = kind == K::Diminished;
    match (key.mode, chord.root.above(key.tonic)) {
        (Mode::Major, 7) if major => 0.3,
        (Mode::Major, 5) if major => 0.2,
        (Mode::Major, 2 | 9) if minor => 0.12,
        (Mode::Major, 4) if minor => 0.05,
        (Mode::Major, 11) if dim => 0.15,
        (Mode::Minor, 7) if major => 0.35,
        (Mode::Minor, 5) if minor => 0.2,
        (Mode::Minor, 8 | 10) if major => 0.12,
        (Mode::Minor, 3) if major => 0.1,
        (Mode::Minor, 7) if minor => 0.1,
        (Mode::Minor, 2 | 11) if dim => 0.2,
        (Mode::Dorian, 5) if major => 0.35,
        (Mode::Dorian, 2 | 7) if minor => 0.1,
        (Mode::Dorian, 3 | 10) if major => 0.1,
        (Mode::Mixolydian, 10) if major => 0.35,
        (Mode::Mixolydian, 5) if major => 0.2,
        (Mode::Mixolydian, 2 | 7 | 9) if minor => 0.12,
        (Mode::Mixolydian, 7) if major => 0.25,
        _ => 0.0,
    }
}

/// What one chord leading to the next says about a key.
fn cadence(a: Chord, b: Chord, key: Key) -> f32 {
    if !is_home(b, key) {
        return 0.0;
    }
    let from = kind(a.quality);
    let major = matches!(from, Kind::Major | Kind::Dominant);
    match (a.root.above(key.tonic), key.mode) {
        // Onto a dominant seventh is a blues or a row of fifths, not an arrival.
        (7, _) if major && kind(b.quality) == Kind::Dominant => 0.25,
        (7, _) if major => 0.6,
        (11, _) if from == Kind::Diminished => 0.5,
        (5, Mode::Dorian) if major => 0.3,
        (5, _) => 0.15,
        (10, Mode::Mixolydian | Mode::Minor) if major => 0.25,
        _ => 0.0,
    }
}

/// The best row of keys: one per bar, `None` before anything is heard.
///
/// Keys given by hand have no part in it. They are laid over the answer, in
/// [`spans`]: weighed against the rest they would change it, and a correction to
/// two bars that renames the six before them is not a correction to two bars.
pub fn row(grid: &Grid, heard: &Evidence, chords: &[Option<Chord>]) -> Vec<Option<Key>> {
    let bars = grid.bars.len();
    let profiles: Vec<[f32; 12]> = MODES.iter().map(|m| profile(*m)).collect();
    // What each quality is worth on each degree of each mode, worked out once.
    let mut table = vec![f32::NAN; Quality::ALL.len() * MODES.len() * 12];
    let mut worth = |q: Quality, mode: usize, above: u8| {
        let at = (q as usize * MODES.len() + mode) * 12 + above as usize;
        if table[at].is_nan() {
            table[at] = function(Chord::new(PitchClass(above), q), key(mode));
        }
        table[at]
    };
    let mut scores = vec![[0.0f32; KEYS]; bars];
    let mut any = false;
    // What the song starts and ends on says where home is.
    let first = chords.iter().flatten().next().copied();
    let last = chords.iter().flatten().next_back().copied();
    let first_at = chords.iter().position(Option::is_some);
    let last_at = chords.iter().rposition(Option::is_some);
    let mut before: Option<Chord> = None;
    let first_bar = first_at.map(|b| grid.bars.partition_point(|x| x.to <= b));
    for (i, (bar, score)) in grid.bars.iter().zip(&mut scores).enumerate() {
        let round = first_bar.is_some_and(|f| i > f && (i - f) % 4 == 0);
        let beats = (bar.to - bar.from) as f32;
        let mut pc = [0.0f32; 12];
        for b in bar.from..bar.to {
            for (p, h) in pc.iter_mut().zip(&heard.heard(b).pc) {
                *p += h / beats;
            }
        }
        let sounding = pc.iter().any(|p| *p > 0.0);
        any |= sounding;
        for (k, s) in score.iter_mut().enumerate() {
            let (tonic, mode) = (k / MODES.len(), k % MODES.len());
            for i in 0..12 {
                *s += pc[(tonic + i) % 12] * profiles[mode][i];
            }
            if sounding && mode >= 2 {
                *s -= MODAL;
            }
        }
        let mut b = bar.from;
        while b < bar.to {
            let mut end = b + 1;
            while end < bar.to && chords[end] == chords[b] {
                end += 1;
            }
            if let Some(chord) = chords[b] {
                let share = (end - b) as f32 / beats;
                let came = before.filter(|a| *a != chord);
                let opens = first == Some(chord) && first_at == Some(b);
                let closes = last == Some(chord) && last_at.is_some_and(|l| (b..end).contains(&l));
                let comes_round = round && b == bar.from;
                for (k, s) in score.iter_mut().enumerate() {
                    let above = chord.root.above(PitchClass((k / MODES.len()) as u8));
                    *s += worth(chord.quality, k % MODES.len(), above) * share;
                }
                // Only a key with this root for its tonic can be arrived at.
                let at = chord.root.0 as usize * MODES.len();
                for (k, s) in score.iter_mut().enumerate().skip(at).take(MODES.len()) {
                    let key = key(k);
                    if !is_home(chord, key) {
                        continue;
                    }
                    *s += came.map_or(0.0, |a| cadence(a, chord, key));
                    *s += if opens { 0.5 } else { 0.0 };
                    *s += if closes { 0.8 } else { 0.0 };
                    *s += if comes_round { ROUND } else { 0.0 };
                }
                before = Some(chord);
            }
            b = end;
        }
    }
    if !any {
        return vec![None; bars];
    }

    let group: [i32; KEYS] = std::array::from_fn(|k| key(k).fifths());
    let mut total = [0.0f32; KEYS];
    let mut from = vec![[0u8; KEYS]; bars];
    for (b, score) in scores.iter().enumerate() {
        if b == 0 {
            total = *score;
            continue;
        }
        let was = total;
        let best_of = |but: Option<i32>| {
            (0..KEYS)
                .filter(|k| Some(group[*k]) != but)
                .fold(None, |m, k| match m {
                    Some(m) if was[m] >= was[k] => Some(m),
                    _ => Some(k),
                })
                .unwrap_or(0)
        };
        // The best row, the best that is not a relative of it, and for each key
        // its own relatives: whatever is worth leaving is one of these.
        let top = best_of(None);
        let other = best_of(Some(group[top]));
        for k in 0..KEYS {
            let (mut best, mut prev) = (was[k], k);
            let mut from_here = |p: usize, cost: f32| {
                if was[p] - cost > best {
                    (best, prev) = (was[p] - cost, p);
                }
            };
            from_here(if group[top] == group[k] { other } else { top }, CHANGE);
            for p in (0..KEYS).filter(|p| group[*p] == group[k]) {
                from_here(p, RELATIVE);
            }
            total[k] = best + score[k];
            from[b][k] = prev as u8;
        }
    }
    let mut k = (0..KEYS).fold(0, |m, k| if total[k] > total[m] { k } else { m });
    let mut out = vec![None; bars];
    for b in (0..bars).rev() {
        out[b] = Some(key(k));
        k = from[b][k] as usize;
    }
    out
}

fn bar_range(grid: &Grid, bar: &super::grid::Bar) -> (i64, i64) {
    let last = &grid.beats[bar.to - 1];
    (grid.beats[bar.from].at, last.at + last.len)
}

/// The row as spans, with the keys given by hand laid over it exactly where
/// they were put.
pub fn spans(grid: &Grid, row: &[Option<Key>], pins: &[KeySpan]) -> Vec<KeySpan> {
    let mut out: Vec<KeySpan> = Vec::new();
    for (bar, key) in grid.bars.iter().zip(row) {
        let Some(key) = *key else { continue };
        let (at, end) = bar_range(grid, bar);
        match out.last_mut() {
            Some(last) if last.key == key => last.len = MusicalTime(end) - last.at,
            _ => out.push(KeySpan {
                at: MusicalTime(at),
                len: MusicalTime(end - at),
                key,
            }),
        }
    }
    for pin in pins {
        let end = pin.at + pin.len;
        let mut cut = Vec::with_capacity(out.len() + 2);
        for s in &out {
            let s_end = s.at + s.len;
            if s_end <= pin.at || s.at >= end {
                cut.push(*s);
                continue;
            }
            if s.at < pin.at {
                cut.push(KeySpan {
                    len: pin.at - s.at,
                    ..*s
                });
            }
            if s_end > end {
                cut.push(KeySpan {
                    at: end,
                    len: s_end - end,
                    ..*s
                });
            }
        }
        cut.push(*pin);
        cut.sort_by_key(|s| s.at);
        out = cut;
    }
    out
}
