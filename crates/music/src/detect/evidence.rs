//! What is sounding in each beat, and how much it should be believed.
//!
//! A note counts for as long as it sounds. A short one squeezed between its
//! neighbours counts for less: a grace note, one turn of a trill or a passing
//! note says how a tune moves, not which chord is under it.

use crate::pattern::PatternNote;

use super::grid::Grid;

/// What the counted tracks say, beat by beat.
#[derive(Clone, Debug)]
pub struct Evidence {
    /// Weighted duration of each pitch class in each beat, in beats.
    raw: Vec<[f32; 12]>,
    /// The lowest note sounding as each beat starts, and anywhere in it.
    /// 255 where there is none.
    low_on: Vec<u8>,
    low: Vec<u8>,
}

/// One beat, ready to be read.
#[derive(Clone, Copy, Debug, Default)]
pub struct Heard {
    /// How much of each pitch class, adding up to `sure`.
    pub pc: [f32; 12],
    /// How much there is to go on, `0..=1`: nothing in a rest, less than all
    /// for one short note.
    pub sure: f32,
    /// The lowest note, as a pitch class, and how bass-like it is.
    pub bass: Option<(u8, f32)>,
}

impl Heard {
    /// Whether the beat is a chord on its own, with three notes or more.
    pub fn is_chord(&self) -> bool {
        self.pc.iter().filter(|p| **p > 0.05 * self.sure).count() >= 3
    }
}

impl Evidence {
    pub fn new(grid: &Grid) -> Self {
        let n = grid.beats.len();
        Self {
            raw: vec![[0.0; 12]; n],
            low_on: vec![255; n],
            low: vec![255; n],
        }
    }

    /// Add one track's notes, which must be in order.
    pub fn add(&mut self, grid: &Grid, notes: &[PatternNote], weight: f32) {
        let mut first = 0;
        for (i, n) in notes.iter().enumerate() {
            let (at, end) = (n.at.0, n.at.0 + n.len.0);
            while first < grid.beats.len() && grid.beats[first].at + grid.beats[first].len <= at {
                first += 1;
            }
            let Some(beat) = grid.beats.get(first) else {
                break;
            };
            let believed = plainness(notes, i, beat.at, beat.len);
            let force = weight * believed * (0.5 + 0.5 * n.velocity.clamp(0.0, 1.0));
            let pc = (n.pitch % 12) as usize;
            for (b, beat) in grid.beats.iter().enumerate().skip(first) {
                if beat.at >= end {
                    break;
                }
                let over = (end.min(beat.at + beat.len) - at.max(beat.at)) as f32;
                // Played by hand, a note starts a hair early and ends a hair
                // late. Neither makes it part of the beat next door.
                if over < beat.len as f32 / 8.0 && over < n.len.0 as f32 * 0.4 {
                    continue;
                }
                // A short stab is still a whole chord.
                let held = (over / beat.len as f32).max(0.4);
                self.raw[b][pc] += held * force;
                if believed > 0.5 {
                    self.low[b] = self.low[b].min(n.pitch);
                    if at <= beat.at + beat.len / 8 {
                        self.low_on[b] = self.low_on[b].min(n.pitch);
                    }
                }
            }
        }
    }

    /// One beat. Louder pitch classes are squeezed towards quieter ones, so a
    /// root doubled on three tracks does not drown the one third.
    pub fn heard(&self, beat: usize) -> Heard {
        let raw = &self.raw[beat];
        let total: f32 = raw.iter().sum();
        if total <= 0.0 {
            return Heard::default();
        }
        // Two notes held through the beat are all anybody needs. One alone,
        // the bass between two chords, is worth half as much.
        let sure = (total / 1.8).min(1.0);
        let mut pc = [0.0; 12];
        let mut squeezed = 0.0;
        for (out, r) in pc.iter_mut().zip(raw) {
            if *r > 0.0 {
                *out = r.powf(0.7);
                squeezed += *out;
            }
        }
        for p in &mut pc {
            *p *= sure / squeezed;
        }
        // The note under the beat, unless something far lower follows it.
        let (on, any) = (self.low_on[beat], self.low[beat]);
        let low = match on {
            255 => any,
            _ if any < 48 && any + 7 < on => any,
            on => on,
        };
        let bass = (low != 255).then(|| {
            let deep = (1.0 - (low as f32 - 60.0) / 24.0).clamp(0.5, 1.0);
            (low % 12, deep)
        });
        Heard { pc, sure, bass }
    }
}

/// The note that leads into note `i` and the one that follows it, as intervals
/// in semitones, and how long the one that follows is. Of several, the nearest
/// in pitch: a tune over held chords is still a tune.
pub fn neighbours(notes: &[PatternNote], i: usize) -> (Option<i32>, Option<(i32, i64)>) {
    const LOOK: usize = 12;
    let n = &notes[i];
    let (at, end) = (n.at.0, n.at.0 + n.len.0);
    // A gap of up to its own length still joins two notes, as staccato does.
    let gap = n.len.0.max(240);
    let mut before: Option<(i64, i32)> = None;
    for m in notes[..i].iter().rev().take(LOOK) {
        if m.at.0 >= at {
            continue;
        }
        let m_end = m.at.0 + m.len.0;
        // Still sounding well into this note: that is the chord, not the tune.
        if m_end + gap < at || m_end > at + n.len.0 / 2 {
            continue;
        }
        // The latest one to start, then the nearest.
        let step = n.pitch as i32 - m.pitch as i32;
        match before {
            Some((from, s)) if m.at.0 < from || step.abs() >= s.abs() => {}
            _ => before = Some((m.at.0, step)),
        }
    }
    let mut after: Option<(i64, i32, i64)> = None;
    for m in notes[i + 1..].iter().take(LOOK) {
        if m.at.0 <= at || m.at.0 < end - n.len.0 / 2 {
            continue;
        }
        if m.at.0 > end + gap {
            break;
        }
        let step = m.pitch as i32 - n.pitch as i32;
        match after {
            Some((from, s, _)) if m.at.0 > from || step.abs() >= s.abs() => {}
            _ => after = Some((m.at.0, step, m.len.0)),
        }
    }
    (before.map(|(_, s)| s), after.map(|(_, s, len)| (s, len)))
}

/// How much a note is a note of the harmony rather than a way between two:
/// 1 for any ordinary note, down to a tenth for a grace note.
fn plainness(notes: &[PatternNote], i: usize, beat_at: i64, beat: i64) -> f32 {
    let n = &notes[i];
    let step = |s: i32| (1..=2).contains(&s.abs());
    if n.len.0 * 4 > beat * 3 {
        // A whole beat is a note in its own right, unless a single line is
        // walking through it.
        let with = |j: Option<&PatternNote>| j.is_some_and(|m| m.at == n.at);
        if n.len.0 > beat || with(notes.get(i + 1)) || (i > 0 && with(notes.get(i - 1))) {
            return 1.0;
        }
        return match neighbours(notes, i) {
            (Some(a), Some((b, _))) if step(a) && step(b) => 0.6,
            _ => 1.0,
        };
    }
    let (into, out) = neighbours(notes, i);
    if let Some((s, len)) = out {
        if step(s) && n.len.0 * 6 <= beat && len >= n.len.0 * 2 {
            return 0.1;
        }
    }
    match (into, out) {
        (Some(a), Some((b, _))) if step(a) && step(b) => {
            let on_beat = (n.at.0 - beat_at) * 8 < beat;
            if on_beat {
                0.7
            } else {
                0.35
            }
        }
        _ => 1.0,
    }
}
