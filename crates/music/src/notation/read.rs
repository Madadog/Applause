//! Reading a performance: where each played note is *written*.
//!
//! People do not play sixteenth notes; they play near them. Reading is
//! deciding, a beat at a time, which grid the player had in mind, and moving
//! every note to its place on it, in the score only. Nothing here goes back to
//! the document.
//!
//! The grid is chosen by cost: how far the notes are from it, in units of how
//! far people usually are, plus what it costs a reader to be shown it. Straight
//! eighths are nearly free, triplets have to be meant, thirty-seconds have to
//! be proved, and a quintuplet has to be unmistakable.
//!
//! # Where notes end
//!
//! Nobody plays a quarter note a quarter long either, so an ending is read more
//! loosely than a beginning: a small gap before the next note is articulation
//! and a small overlap is legato, and neither is written. But a note that is
//! *exactly* on the grid, both ends, was put there by a person with a mouse or
//! by this score, and is taken at its word.

use applause_time::MusicalTime;

use super::metre::{bar_at, Bar, WHOLE};
use super::spell::{pitch_of, spell, Spelled};
use super::NoteRef;
use crate::theory::ChordSpan;

/// One note, as it was played.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Played {
    pub id: NoteRef,
    pub at: MusicalTime,
    pub len: MusicalTime,
    pub pitch: u8,
    /// The string somebody put it on, for its tablature.
    pub string: Option<u8>,
}

/// One note, as it is written: on the grid, named, and on a staff.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ReadNote {
    pub id: NoteRef,
    pub pitch: u8,
    pub at: i64,
    pub end: i64,
    pub name: Spelled,
    /// Too quick to have a place of its own: written small, before `at`.
    pub grace: bool,
    /// Cut short, so written with a dot over it rather than with a rest after.
    pub short: bool,
    /// Struck harder than those around it.
    pub accent: bool,
    /// On the lower staff of two.
    pub lower: bool,
}

/// `n` notes in the time of `m`, over part of a bar.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Tuplet {
    pub at: i64,
    pub len: i64,
    pub n: u8,
    pub m: u8,
    /// What each of the `n` is written as: 8 for an eighth.
    pub denom: u8,
}

/// Off-beats played late on purpose, and written straight.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Swing {
    /// What is swung: two of these to a pair. An eighth or a sixteenth.
    pub unit: i64,
    /// Where in the pair the second one falls: 0.5 is straight, 0.67 a triplet.
    pub ratio: f32,
}

impl Swing {
    /// Where a moment would be if the part were played straight.
    fn straighten(self, at: i64) -> i64 {
        self.bend(at, self.ratio, 0.5)
    }

    /// Where to play what is written straight.
    pub fn play(self, at: i64) -> i64 {
        self.bend(at, 0.5, self.ratio)
    }

    fn bend(self, at: i64, from: f32, to: f32) -> i64 {
        let pair = self.unit * 2;
        let start = at.div_euclid(pair) * pair;
        let f = (at - start) as f32 / pair as f32;
        let g = match f <= from {
            true => f / from * to,
            false => to + (f - from) / (1.0 - from) * (1.0 - to),
        };
        start + (g * pair as f32).round() as i64
    }
}

/// How often a part swings, and how often it plainly does not: counted for
/// each part alone, then added up for the score, because a drummer's swing is
/// also the pianist's.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Feel {
    /// Eighths, then sixteenths.
    swung: [u32; 2],
    even: [u32; 2],
    triple: [u32; 2],
    ratio: [f32; 2],
}

impl Feel {
    pub fn add(&mut self, other: &Feel) {
        for i in 0..2 {
            self.swung[i] += other.swung[i];
            self.even[i] += other.even[i];
            self.triple[i] += other.triple[i];
            self.ratio[i] += other.ratio[i];
        }
    }

    /// What it comes to.
    pub fn swing(&self) -> Option<Swing> {
        (0..2).find_map(|i| {
            let n = self.swung[i];
            (n >= 4 && n >= self.even[i] * 4 && n >= self.triple[i] * 3).then(|| Swing {
                unit: WHOLE / [8, 16][i],
                ratio: self.ratio[i] / n as f32,
            })
        })
    }
}

/// Listen for swing in one part. Only where the beat divides in two.
pub fn feel(notes: &[Played], bars: &[Bar]) -> Feel {
    let mut out = Feel::default();
    for (i, unit) in [(0, WHOLE / 8), (1, WHOLE / 16)] {
        let pair = unit * 2;
        let mut n = 0;
        while n < notes.len() {
            let at = notes[n].at.0;
            let start = at.div_euclid(pair) * pair;
            let end = n + notes[n..].partition_point(|x| x.at.0 < start + pair);
            let bar = &bars[bar_at(bars, at)];
            let simple = bar.metre.denom <= 4 && (bar.at % pair) == 0;
            if simple {
                let (mut off, mut busy, mut triple) = (None, false, false);
                for x in &notes[n..end] {
                    let f = (x.at.0 - start) as f32 / pair as f32;
                    match f {
                        _ if (0.28..0.40).contains(&f) => triple = true,
                        _ if (0.42..0.72).contains(&f) => off = Some(f),
                        _ if (0.12..0.88).contains(&f) => busy = true,
                        _ => {}
                    }
                }
                match off {
                    _ if triple => out.triple[i] += 1,
                    _ if busy => {}
                    Some(f) if f < 0.55 => out.even[i] += 1,
                    Some(f) if f > 0.58 => {
                        out.swung[i] += 1;
                        out.ratio[i] += f;
                    }
                    _ => {}
                }
            }
            n = end;
        }
    }
    out
}

/// What a reading needs besides the notes.
#[derive(Clone, Copy)]
pub struct Ask<'a> {
    pub bars: &'a [Bar],
    pub chords: &'a [ChordSpan],
    pub swing: Option<Swing>,
    /// The fastest note to write: 4 a sixteenth, 5 a thirty-second.
    pub finest: u8,
    /// A drum's length means nothing, so it is not read.
    pub drums: bool,
}

/// A performance, read.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Reading {
    /// In order of where they are written; a chord from the top down, and grace
    /// notes before what they lead to.
    pub notes: Vec<ReadNote>,
    pub tuplets: Vec<Tuplet>,
}

/// Notes struck together.
struct Cluster {
    notes: std::ops::Range<usize>,
    /// Where they were struck, on the straight timeline.
    at: i64,
    /// The longest of them.
    len: i64,
    slot: i64,
    grace: bool,
}

/// How a beat is divided.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Div {
    /// Into how many.
    n: u8,
    tuplet: bool,
}

const WHOLE_BEAT: Div = Div {
    n: 1,
    tuplet: false,
};

/// What it costs to show a reader a division, where the beat divides in two...
const IN_TWO: [(Div, f32); 8] = {
    const fn d(n: u8, tuplet: bool) -> Div {
        Div { n, tuplet }
    }
    [
        (d(1, false), 0.0),
        (d(2, false), 0.5),
        (d(4, false), 1.5),
        (d(3, true), 3.0),
        (d(6, true), 5.0),
        (d(8, false), 6.0),
        (d(5, true), 9.0),
        (d(7, true), 11.0),
    ]
};
/// ...and where it divides in three. Nothing there needs a bracket: two or four
/// against three are dotted notes.
const IN_THREE: [(Div, f32); 4] = {
    const fn d(n: u8) -> Div {
        Div { n, tuplet: false }
    }
    [(d(1), 0.0), (d(3), 0.5), (d(6), 1.5), (d(12), 6.0)]
};

/// A beat that something starts in.
struct Busy {
    at: i64,
    len: i64,
    bar: usize,
    three: bool,
    clusters: std::ops::Range<usize>,
    div: Div,
}

/// Read `notes`, which are in order of position.
pub fn read(notes: &[Played], ask: &Ask) -> Reading {
    if notes.is_empty() || ask.bars.is_empty() {
        return Reading::default();
    }
    let straight = |t: i64| ask.swing.map_or(t, |s| s.straighten(t));
    let mut clusters = cluster(notes, ask, straight);
    let mut beats = beats(&clusters, ask);
    let finest = WHOLE >> ask.finest;
    for pass in 0..2 {
        for i in 0..beats.len() {
            let mut lean = 0.0;
            if pass == 1 {
                // Triplets come in runs, so a neighbour's count for something.
                let near = |j: usize| {
                    let gap = (beats[j].at - beats[i].at).abs();
                    beats[j].div.tuplet && gap <= beats[i].len * 2
                };
                let before = i > 0 && near(i - 1);
                let after = i + 1 < beats.len() && near(i + 1);
                if !before && !after {
                    continue;
                }
                lean = if before && after { 2.5 } else { 1.5 };
            }
            let b = &beats[i];
            let loose = ask.bars[b.bar].loose;
            beats[i].div = divide(b, &clusters[b.clusters.clone()], finest, loose, lean);
        }
    }
    for b in &mut beats {
        let held = &clusters[b.clusters.clone()];
        if third_long(b, held, notes) {
            b.div = Div { n: 3, tuplet: true };
        }
        let n = b.div.n as i64;
        for c in &mut clusters[b.clusters.clone()] {
            let k = ((c.at - b.at) * n + b.len / 2).div_euclid(b.len);
            c.slot = b.at + k * b.len / n;
        }
    }
    graces(&mut clusters, notes, finest);
    let tuplets = tuplets(&beats, &clusters, ask);
    let mut out = write_down(notes, &clusters, &tuplets, ask, straight);
    // (Grace notes stay in the order they were played.)
    out.sort_by_key(|n| (n.at, !n.grace, if n.grace { 0 } else { 127 - n.pitch }));
    name(&mut out, ask);
    Reading {
        notes: out,
        tuplets,
    }
}

fn cluster(notes: &[Played], ask: &Ask, straight: impl Fn(i64) -> i64) -> Vec<Cluster> {
    let mut out: Vec<Cluster> = Vec::new();
    let mut bar = 0;
    let mut i = 0;
    while i < notes.len() {
        let first = notes[i].at.0;
        while bar + 1 < ask.bars.len() && ask.bars[bar + 1].at <= first {
            bar += 1;
        }
        let loose = ask.bars[bar].loose;
        let mut end = i + 1;
        let mut held = notes[i].len.0;
        while let Some(n) = notes.get(end) {
            let (gap, spread) = (n.at.0 - notes[end - 1].at.0, n.at.0 - first);
            // A chord rolled slowly is still a chord, if its notes ring on.
            let rolled = gap <= loose && spread <= loose * 3 && held > loose * 5;
            // One flicked off just before a note that stays is an ornament,
            // however close it is.
            let before = notes[end - 1].len.0;
            let flicked = end == i + 1 && before <= gap && n.len.0 > before * 4;
            if spread > loose && !rolled || flicked {
                break;
            }
            held = held.min(n.len.0);
            end += 1;
        }
        let last = notes[end - 1].at.0;
        let len = notes[i..end].iter().map(|n| n.len.0).max().unwrap_or(0);
        out.push(Cluster {
            notes: i..end,
            at: straight((first + last) / 2),
            len,
            slot: 0,
            grace: false,
        });
        i = end;
    }
    out
}

/// The beats the clusters start in.
fn beats(clusters: &[Cluster], ask: &Ask) -> Vec<Busy> {
    let mut out: Vec<Busy> = Vec::new();
    let mut bar = 0;
    for (i, c) in clusters.iter().enumerate() {
        while bar + 1 < ask.bars.len() && ask.bars[bar + 1].at <= c.at {
            bar += 1;
        }
        let b = &ask.bars[bar];
        let mut beat = b.metre.beat_at(c.at - b.at);
        // Past the last bar there is: count on in the same beats.
        if c.at >= b.at + b.len {
            beat.at += (c.at - b.at - beat.at).div_euclid(beat.len) * beat.len;
        }
        let at = b.at + beat.at;
        match out.last_mut() {
            Some(last) if last.at == at => last.clusters.end = i + 1,
            _ => out.push(Busy {
                at,
                len: beat.len,
                bar,
                three: beat.three,
                clusters: i..i + 1,
                div: WHOLE_BEAT,
            }),
        }
    }
    out
}

/// The cheapest division of one beat. `lean` is how much less a triplet costs
/// here than usual.
fn divide(b: &Busy, clusters: &[Cluster], finest: i64, loose: i64, lean: f32) -> Div {
    let len = b.len as f32;
    let usual = (loose as f32 * 0.66 / len).max(0.033);
    let cost = |(d, shown): (Div, f32)| -> f32 {
        // What its notes are written as, which a tuplet's are longer than.
        let value = match (d.tuplet, d.n) {
            (true, 3) => b.len / 2,
            (true, _) => b.len / 4,
            (false, n) => b.len / n as i64,
        };
        if value < finest {
            return f32::MAX;
        }
        let mut cost = shown - if d.tuplet && d.n % 3 == 0 { lean } else { 0.0 };
        let mut last: Option<(i64, &Cluster)> = None;
        for c in clusters {
            let f = (c.at - b.at) as f32 / len * d.n as f32;
            let k = f.round();
            let miss = (f - k) / d.n as f32 / usual;
            cost += miss * miss;
            if let Some((_, before)) = last.filter(|(slot, _)| *slot == k as i64) {
                // Two in one place: a grace note, or the wrong grid.
                cost += match before.len < finest {
                    true => 3.5,
                    false => 14.0,
                };
            }
            last = Some((k as i64, c));
        }
        cost
    };
    let all: &[(Div, f32)] = if b.three { &IN_THREE } else { &IN_TWO };
    let best = all.iter().min_by(|x, y| cost(**x).total_cmp(&cost(**y)));
    best.map_or(WHOLE_BEAT, |(d, _)| *d)
}

/// Whether a beat with nothing but a note on it is a triplet all the same: the
/// note is exactly a third or two thirds of it long.
fn third_long(b: &Busy, clusters: &[Cluster], notes: &[Played]) -> bool {
    !b.three
        && b.div == WHOLE_BEAT
        && clusters.iter().any(|c| {
            notes[c.notes.clone()].iter().any(|n| {
                let end = n.at.0 + n.len.0 - b.at;
                n.at.0 == b.at && end < b.len && end * 3 % b.len == 0
            })
        })
}

/// Two clusters in one place: the first is a grace note if it was quick, and
/// otherwise the same chord.
fn graces(clusters: &mut [Cluster], notes: &[Played], finest: i64) {
    for i in 1..clusters.len() {
        let (before, here) = clusters.split_at_mut(i);
        let (c, next) = (&mut before[i - 1], &here[0]);
        let gap = notes[next.notes.start].at.0 - notes[c.notes.start].at.0;
        if c.slot == next.slot && c.len < finest * 3 / 4 && c.len <= gap * 2 {
            c.grace = true;
        }
    }
}

fn tuplets(beats: &[Busy], clusters: &[Cluster], ask: &Ask) -> Vec<Tuplet> {
    let mut out: Vec<Tuplet> = Vec::new();
    let mut skip = false;
    for (i, b) in beats.iter().enumerate() {
        if std::mem::take(&mut skip) || !b.div.tuplet {
            continue;
        }
        // Three quarters in the time of two: nothing but the second and third
        // of them starts inside the two beats.
        let inside = |b: &Busy, from: i64| -> Vec<i64> {
            (clusters[b.clusters.clone()].iter())
                .map(|c| (c.slot - from) * 3 / b.len)
                .collect()
        };
        if let Some(next) = beats.get(i + 1) {
            let bar = &ask.bars[b.bar];
            let strong = bar.metre.level(b.at - bar.at) <= 1 && bar.metre.denom <= 4;
            let pair = next.div.tuplet && next.at == b.at + b.len && next.bar == b.bar;
            if strong && pair {
                let (first, second) = (inside(b, b.at), inside(next, b.at));
                let long = matches!(first[..], [2] | [0, 2]) && matches!(second[..], [4]);
                let even = (clusters[b.clusters.clone()].iter())
                    .chain(&clusters[next.clusters.clone()])
                    .all(|c| (c.slot - b.at) * 3 % b.len == 0);
                if long && even {
                    out.push(Tuplet {
                        at: b.at,
                        len: b.len * 2,
                        n: 3,
                        m: 2,
                        denom: (WHOLE / b.len) as u8,
                    });
                    skip = true;
                    continue;
                }
            }
        }
        let (n, m) = match b.div.n {
            5 => (5, 4),
            7 => (7, 4),
            _ => (3, 2),
        };
        out.push(Tuplet {
            at: b.at,
            len: b.len,
            n,
            m,
            denom: (WHOLE * m as i64 / b.len) as u8,
        });
    }
    out
}

/// Where each note goes, and for how long.
fn write_down(
    notes: &[Played],
    clusters: &[Cluster],
    tuplets: &[Tuplet],
    ask: &Ask,
    straight: impl Fn(i64) -> i64,
) -> Vec<ReadNote> {
    let finest = WHOLE >> ask.finest;
    let mut slots: Vec<i64> = Vec::with_capacity(clusters.len());
    slots.extend(clusters.iter().filter(|c| !c.grace).map(|c| c.slot));
    slots.dedup();
    let mut out = Vec::with_capacity(notes.len());
    // The last note of each pitch, which another of it ends.
    let mut ringing: [Option<usize>; 128] = [None; 128];
    let (mut bar, mut slot) = (0, 0);
    for c in clusters {
        while bar + 1 < ask.bars.len() && ask.bars[bar + 1].at <= c.slot {
            bar += 1;
        }
        while slot + 1 < slots.len() && slots[slot] < c.slot {
            slot += 1;
        }
        let here = &ask.bars[bar];
        let first = out.len();
        let mut exact = true;
        for n in &notes[c.notes.clone()] {
            let end = straight(n.at.0 + n.len.0);
            let there = (straight(n.at.0) - c.slot).abs() <= NEAR;
            let clean = there && on_grid(end - here.at) && n.len.0 + NEAR >= finest;
            let (end, short) = match () {
                _ if c.grace => (c.slot, false),
                _ if clean => (tidy(end - here.at) + here.at, false),
                _ if ask.drums => (end.max(c.slot + finest), false),
                _ => {
                    exact = false;
                    ending(c.slot, end, &slots[slot..], here, tuplets, finest)
                }
            };
            let pitch = n.pitch.min(127);
            if !c.grace {
                if let Some(last) = ringing[pitch as usize].replace(out.len()) {
                    let last: &mut ReadNote = &mut out[last];
                    if last.at < c.slot {
                        last.end = last.end.min(c.slot);
                    }
                }
            }
            out.push(ReadNote {
                id: n.id,
                pitch,
                at: c.slot,
                end,
                name: Spelled::default(),
                grace: c.grace,
                short,
                accent: false,
                lower: false,
            });
        }
        // Fingers leave a chord one by one; it is written with one length.
        if !exact && !c.grace {
            let ends = out[first..].iter().map(|n| n.end);
            let (least, most) = (ends.clone().min().unwrap_or(0), ends.max().unwrap_or(0));
            let beat = here.metre.beat_at(c.slot - here.at).len;
            if most - least <= beat / 2 {
                let short = out[first..].iter().all(|n| n.short);
                for n in &mut out[first..] {
                    n.end = most;
                    n.short = short;
                }
            }
        }
    }
    out
}

/// What rounding, and straightening a swing, may have done to a clean position.
const NEAR: i64 = 2;

/// The nearest thirty-second, or third of one of the things a triplet divides.
fn tidy(t: i64) -> i64 {
    let to = |unit: i64| (t + unit / 2).div_euclid(unit) * unit;
    let (a, b) = (to(WHOLE / 32), to(WHOLE / 48));
    if (a - t).abs() <= (b - t).abs() {
        a
    } else {
        b
    }
}

fn on_grid(t: i64) -> bool {
    (tidy(t) - t).abs() <= NEAR
}

/// Read where a loosely played note ends: `end`, the next note, or a place
/// between that can be written without fuss. Whether it was cut short comes
/// with it. `slots` are the starts from the note's own on.
fn ending(
    at: i64,
    end: i64,
    slots: &[i64],
    bar: &Bar,
    tuplets: &[Tuplet],
    finest: i64,
) -> (i64, bool) {
    let later = &slots[slots.partition_point(|s| *s <= at)..];
    let i = later.partition_point(|s| *s < end);
    let (passed, next) = (i.checked_sub(1).map(|i| later[i]), later.get(i).copied());
    // Legato: it hangs a little over the note after it.
    if let Some(p) = passed {
        if end - p <= (bar.loose * 3 / 2).max((p - at) / 5) {
            return (p, false);
        }
    }
    let beat = bar.metre.beat_at(at - bar.at);
    let long = (end - at).max(1);
    if let Some(n) = next {
        let room = n - at;
        let near = n - end <= (WHOLE / 16).min(room / 2).max(room * 7 / 20);
        if near || room <= beat.len {
            return (n, !near && long * 2 < room);
        }
    }
    if let Some(t) = tuplets.iter().find(|t| t.at <= at && at < t.at + t.len) {
        // Inside a tuplet the only places are its own.
        let unit = t.len / t.n as i64;
        let k = ((end - t.at) + unit / 2) / unit;
        if end < t.at + t.len {
            return ((t.at + k * unit).max(at + unit), false);
        }
    }
    let beat_end = bar.at + beat.at + beat.len;
    if end <= beat_end + bar.loose {
        let room = beat_end - at;
        return match long * 5 < room * 2 && room > finest {
            true => (beat_end, true),
            false => (beat_end, false),
        };
    }
    // Some beats long: to the eighth, and to the beat if it is near one.
    let half = if beat.three {
        beat.len / 3
    } else {
        beat.len / 2
    };
    let from = beat_end;
    let eighth = from + ((end - from) + half / 2).div_euclid(half) * half;
    let whole = from + ((end - from) + beat.len / 2).div_euclid(beat.len) * beat.len;
    let near = (whole - end).abs() * 10 <= beat.len * 3;
    (if near { whole } else { eighth }.max(beat_end), false)
}

/// Name every note, from its bar's key and the chord it sounds in.
fn name(notes: &mut [ReadNote], ask: &Ask) {
    if ask.drums {
        return;
    }
    let (mut bar, mut chord) = (0, 0);
    for i in 0..notes.len() {
        let n = notes[i];
        while bar + 1 < ask.bars.len() && ask.bars[bar + 1].at <= n.at {
            bar += 1;
        }
        while ask
            .chords
            .get(chord)
            .is_some_and(|c| c.at.0 + c.len.0 <= n.at)
        {
            chord += 1;
        }
        let b = &ask.bars[bar];
        let sounding = ask.chords.get(chord).filter(|c| c.at.0 <= n.at);
        let plain = spell(n.pitch, b.fifths, b.key, sounding.map(|c| c.chord), 0);
        notes[i].name = plain;
        if super::spell::in_key(plain.step, b.fifths) == n.pitch as i32 {
            continue;
        }
        let leads = (notes[i + 1..].iter().take(8))
            .filter(|m| m.at > n.at && m.at <= n.at + WHOLE / 2)
            .find(|m| m.pitch.abs_diff(n.pitch) == 1)
            .map_or(0, |m| (m.pitch as i32 - n.pitch as i32) as i8);
        if leads != 0 {
            notes[i].name = spell(n.pitch, b.fifths, b.key, sounding.map(|c| c.chord), leads);
        }
    }
    let mut from = 0;
    while from < notes.len() {
        let at = notes[from].at;
        let to = from + notes[from..].partition_point(|n| n.at == at);
        part_twins(&mut notes[from..to]);
        from = to;
    }
}

/// Two notes of a chord a semitone apart, G flat and G, want two places on the
/// staff rather than one with two signs: the altered one takes its other name,
/// if the chord leaves that place free.
fn part_twins(chord: &mut [ReadNote]) {
    for i in 0..chord.len() {
        let (pitch, name) = (chord[i].pitch as i32, chord[i].name);
        let twin = |n: &ReadNote| n.name.step == name.step && n.name.alter != name.alter;
        if name.alter == 0 || chord[i].grace || !chord.iter().any(twin) {
            continue;
        }
        let step = name.step + name.alter.signum() as i16;
        let alter = (pitch - pitch_of(step, 0)) as i8;
        if alter.abs() <= 1 && chord.iter().all(|n| n.name.step != step) {
            chord[i].name = Spelled { step, alter };
        }
    }
}
