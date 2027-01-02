//! Which clef a part is written in, and which hand plays what.

use serde::{Deserialize, Serialize};

use super::read::ReadNote;

/// One staff's clef.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Clef {
    #[default]
    Treble,
    /// Sounding an octave below what is written: a guitar, a tenor.
    TrebleLow,
    /// Sounding an octave above.
    TrebleHigh,
    Alto,
    Tenor,
    Bass,
    /// Sounding an octave below what is written: a bass guitar, a double bass.
    BassLow,
    Percussion,
}

impl Clef {
    /// The step on the bottom line.
    pub const fn bottom(self) -> i16 {
        match self {
            Clef::Treble => 37,
            Clef::TrebleLow => 30,
            Clef::TrebleHigh => 44,
            Clef::Alto => 31,
            Clef::Tenor => 29,
            Clef::Bass => 25,
            Clef::BassLow => 18,
            // Never asked: a drum sits where its piece says.
            Clef::Percussion => 37,
        }
    }

    /// Where a step sits: 0 on the bottom line, 1 in the space over it, 8 on
    /// the top line.
    pub const fn pos(self, step: i16) -> i16 {
        step - self.bottom()
    }
}

/// How a part is set: one staff or two, or whichever suits its notes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub enum Setting {
    #[default]
    Auto,
    /// Two staves, a hand on each.
    Grand,
    One(Clef),
}

impl Setting {
    /// Everything a person may choose, with what it is called.
    pub const ALL: [(Setting, &'static str); 10] = [
        (Setting::Auto, "Automatic"),
        (Setting::One(Clef::Treble), "Treble"),
        (Setting::One(Clef::Bass), "Bass"),
        (Setting::Grand, "Grand staff"),
        (Setting::One(Clef::Alto), "Alto"),
        (Setting::One(Clef::Tenor), "Tenor"),
        (Setting::One(Clef::TrebleLow), "Treble, octave down"),
        (Setting::One(Clef::TrebleHigh), "Treble, octave up"),
        (Setting::One(Clef::BassLow), "Bass, octave down"),
        (Setting::One(Clef::Percussion), "Percussion"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(s, _)| *s == self)
            .map_or("Automatic", |(_, n)| n)
    }
}

/// The clefs for a part's notes: one, or the two of a grand staff.
pub fn clefs(setting: Setting, pitches: &mut [u8]) -> Vec<Clef> {
    match setting {
        Setting::One(c) => return vec![c],
        Setting::Grand => return vec![Clef::Treble, Clef::Bass],
        Setting::Auto => {}
    }
    if pitches.is_empty() {
        return vec![Clef::Treble];
    }
    // All but the odd note at either end.
    pitches.sort_unstable();
    let at = |share: f32| pitches[((pitches.len() - 1) as f32 * share) as usize];
    let (low, middle, high) = (at(0.05), at(0.5), at(0.95));
    let one = match (low, high) {
        _ if high <= 45 || (high <= 52 && middle < 40) => Clef::BassLow,
        _ if high <= 64 => Clef::Bass,
        _ if low >= 79 => Clef::TrebleHigh,
        _ if low >= 55 => Clef::Treble,
        // A fourth below middle C to a fourth above the staff: one staff will
        // do, read by its middle.
        _ if low >= 52 && high <= 76 => Clef::Treble,
        _ if low >= 36 && high <= 67 && middle < 57 => Clef::Bass,
        _ => return vec![Clef::Treble, Clef::Bass],
    };
    vec![one]
}

/// Lowest and highest place the hands may part, and where they do if nothing
/// speaks against it: middle C.
const SPLIT: std::ops::RangeInclusive<i32> = 50..=70;
const MIDDLE: i32 = 60;

/// Share a part's notes between two staves: everything from the split up is
/// the right hand's. The split is one pitch for a whole bar, so that a line is
/// not torn in two, and moves from bar to bar only as far as it has to: the
/// cheapest path through every bar's choices, where it costs to write ledger
/// lines between the staves, to part notes close together, and to move.
///
/// `bar_of` gives the bar each note starts in, and the notes are in order.
pub fn hands(notes: &mut [ReadNote], bar_of: impl Fn(&ReadNote) -> usize, bars: usize) {
    const N: usize = (*SPLIT.end() - *SPLIT.start() + 1) as usize;
    let mut cost = vec![[0.0f32; N]; bars];
    let mut i = 0;
    while i < notes.len() {
        let bar = bar_of(&notes[i]);
        let row = &mut cost[bar.min(bars - 1)];
        let end = i + notes[i..].partition_point(|n| n.at == notes[i].at);
        let chord = &notes[i..end];
        for (k, c) in row.iter_mut().enumerate() {
            let split = *SPLIT.start() + k as i32;
            let (mut under, mut over) = (0, 127);
            let (mut low, mut high) = (127, 0);
            for n in chord {
                let p = n.pitch as i32;
                if p >= split {
                    // Below the treble staff, or above the bass one.
                    *c += (57 - p).max(0) as f32 * 0.6;
                    over = over.min(p);
                    high = high.max(p);
                } else {
                    *c += (p - 63).max(0) as f32 * 0.6;
                    under = under.max(p);
                    low = low.min(p);
                }
            }
            // No hand reaches much past an octave.
            *c += ((high - over - 14).max(0) + (under - low - 14).max(0)) as f32 * 0.5;
            // Two notes under one hand look like one hand's.
            if under > 0 && over < 127 {
                *c += (5 - (over - under)).max(0) as f32 * 0.8;
            }
        }
        i = end;
    }
    let home = |k: usize| (*SPLIT.start() + k as i32 - MIDDLE).abs() as f32 * 0.25;
    let mut best = [0.0f32; N];
    let mut from: Vec<[u8; N]> = Vec::with_capacity(bars);
    for row in &cost {
        let mut next = [f32::MAX; N];
        let mut back = [0u8; N];
        for k in 0..N {
            for (j, so_far) in best.iter().enumerate() {
                let c = so_far + (k as f32 - j as f32).abs() * 0.7;
                if c < next[k] {
                    next[k] = c;
                    back[k] = j as u8;
                }
            }
            next[k] += row[k] + home(k);
        }
        best = next;
        from.push(back);
    }
    let mut k = (0..N)
        .min_by(|a, b| best[*a].total_cmp(&best[*b]))
        .unwrap_or(0);
    let mut split = vec![MIDDLE; bars];
    for (bar, back) in from.iter().enumerate().rev() {
        split[bar] = *SPLIT.start() + k as i32;
        k = back[k] as usize;
    }
    for n in notes.iter_mut() {
        let bar = bar_of(n).min(bars - 1);
        n.lower = (n.pitch as i32) < split[bar];
    }
    // A grace note is in the hand that plays what it leads to.
    for i in (0..notes.len())
        .filter(|i| notes[*i].grace)
        .collect::<Vec<_>>()
    {
        let n = notes[i];
        let lead = (notes[i + 1..].iter())
            .take_while(|m| m.at == n.at)
            .filter(|m| !m.grace)
            .min_by_key(|m| m.pitch.abs_diff(n.pitch));
        if let Some(lower) = lead.map(|m| m.lower) {
            notes[i].lower = lower;
        }
    }
}
