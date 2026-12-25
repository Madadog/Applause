//! **The hand that strums and picks**: somebody at a keyboard holds a chord,
//! and this is the right hand of a guitarist playing it.
//!
//! The keys say which chord. It is put on the neck as a hand would finger it
//! ([`voice`]): the root on a low string, what is under that left out, every
//! string above it on the nearest note of the chord that four fingers reach,
//! near the nut if it can be and up the neck with a bar if not. Then the hand
//! goes over the strings: once when the chord is struck, in a pattern that
//! keeps the song's time ([`PATTERNS`]), or a stroke for each of the keys kept
//! for that ([`KEYS`]).
//!
//! A stroke is its strings one after another: sooner after each other the
//! harder it is played, the first harder than the last, an upstroke only over
//! the top ones. What comes out of here is which string is plucked when and how
//! ([`Act`]); the player and the strings do the rest, so a strummed string is
//! a string like any other.
//!
//! Nothing here keeps a string sounding by itself: once every key and the pedal
//! are up, the last thing said is [`Act::Release`] for all of them.

use super::params::{OpenStrings, NECK_STRINGS};
use super::touch::Hiss;
use super::ways::Mute;

/// What the hand does.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// There is none: every key is a note.
    #[default]
    Off,
    /// One stroke when a chord is struck.
    Struck,
    /// A pattern, as long as a chord is held.
    Pattern,
    /// A stroke for each of the keys from [`Set::keys`] up.
    Keys,
}

pub const MODES: &[&str] = &[
    "plays the keys as notes",
    "strums a chord when it is struck",
    "plays a pattern while a chord is held",
    "is played from keys of its own",
];

pub const SPEEDS: &[&str] = &["half as fast", "as written", "twice as fast"];

pub const VOICES: &[&str] = &["the keys as they are", "a full chord, as fingered"];

/// One way of going over the strings again and again.
pub struct Pattern {
    pub name: &'static str,
    /// What it is mostly played on.
    pub on: &'static str,
    /// Steps to a quarter note.
    pub grid: u8,
    /// A step each, with spaces between:
    ///
    /// | | |
    /// |---|---|
    /// | `D` `d` `'d` | down: accented, plain, soft |
    /// | `U` `u` | up |
    /// | `x` `v` | down and up with the hand on the strings: "chk" |
    /// | `s` `S` | a short one down, stopped again |
    /// | `p` `P` | down under the palm |
    /// | `B` `b` | the bass string, and the other bass |
    /// | `t` | the thumb's string: a banjo's fifth |
    /// | `1`…`6` | a string by itself, counted from the highest |
    /// | `R` `r` | all of them slowly, up and down: a harp's roll |
    /// | `T` | over and over as fast as the hand goes: a mandolin's tremolo |
    /// | `G` | the backs of the nails one after another |
    /// | `-` `z` | nothing, and a hand laid on all of them |
    ///
    /// Strings picked together are written together: `B1`.
    pub steps: &'static str,
}

macro_rules! patterns {
    ($( $on:literal { $( $name:literal, $grid:literal, $steps:literal; )* } )*) => {
        &[$($(Pattern { on: $on, name: $name, grid: $grid, steps: $steps },)*)*]
    };
}

/// **Permanent order**: the parameter is a place in this list. Add at the end.
pub const PATTERNS: &[Pattern] = patterns! {
    "Strummed" {
        "Down on every beat", 1, "D d D d";
        "Eighths, down and up", 2, "D u d u D u d u";
        "Folk: down, down up, up down up", 2, "D - d u - u d u";
        "Sixteenths with a chk", 4, "D - d u x - d u - u d u x - d u";
        "Rock eighths under the palm", 2, "p p D p p p D p";
        "Off the beat, short", 2, "- s - s - s - s";
        "Funk sixteenths", 4, "D x x u x u d x x u D x x u x u";
        "Rumba with the nails", 4, "G - - d - u D - - u d - D - d u";
        "Ballad: once a bar, slowly", 1, "R - - -";
    }
    "Bass and chord" {
        "Boom, chick", 2, "B - d - b - d -";
        "Boom, chick-a", 2, "B - d u b - d u";
        "Waltz", 1, "B d d";
    }
    "Picked" {
        "Up the strings and down", 2, "B 3 2 1 2 3 2 3";
        "Thumb and three fingers", 3, "B 3 2 1 2 3";
        "Travis: the thumb goes on", 2, "B1 - b 2 B 1 b 2";
        "Travis, fuller", 4, "B1 - - - b - 2 - B - 1 - b - 2 3";
        "Sixteenths up the chord", 4, "B 4 3 2 1 2 3 4";
        "Harp: a roll up and one down", 1, "R - r -";
    }
    "Banjo" {
        "Forward roll", 4, "2 1 t 2 1 t 2 1";
        "Forward and back", 4, "3 2 1 t 1 2 3 1";
        "The thumb in turn", 4, "3 2 t 1 4 2 t 1";
        "Clawhammer: bum, ditty", 4, "2 - - - d - t -";
    }
    "Mandolin" {
        "Tremolo, a chord to the bar", 1, "T - - -";
        "Tremolo with every beat", 1, "T T T T";
        "Chop on two and four", 1, "- s - s";
        "Jig", 3, "D u d D u d";
    }
};

/// The keys of a hand that is played from them, in semitones from its first,
/// and what each does: a pattern's word for one step, a word for it and what
/// it is.
pub const KEYS: &[(u8, &str, &str, &str)] = &[
    (0, "D", "down", "A stroke down"),
    (1, "x", "chk down", "Down with the hand on the strings: chk"),
    (2, "U", "up", "A stroke up"),
    (3, "v", "chk up", "Up with the hand on the strings"),
    (4, "B", "bass", "The bass string"),
    (5, "b", "other bass", "The other bass string"),
    (6, "z", "stop", "The hand laid on the strings: they stop"),
    (7, "4", "string 4", "The fourth string from the top"),
    (8, "S", "short", "A short stroke, stopped again"),
    (9, "3", "string 3", "The third string from the top"),
    (10, "R", "roll", "All the strings slowly, one after another"),
    (11, "2", "string 2", "The second string from the top"),
    (12, "1", "string 1", "The top string"),
    (13, "T", "tremolo", "Tremolo, until the next stroke"),
    (14, "t", "thumb", "The thumb's string"),
];

/// Everything that is set about it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Set {
    pub mode: Mode,
    /// Which of [`PATTERNS`].
    pub pattern: usize,
    /// Times as fast as it is written.
    pub speed: f32,
    /// From even steps to a triplet's.
    pub swing: f32,
    /// A whole chord as a hand fingers it, and not only the keys.
    pub full: bool,
    /// The fret the hand is at.
    pub fret: f32,
    pub accent: f32,
    /// How much sooner the strings follow each other the harder it is played.
    pub quick: f32,
    /// The first of the keys that are strokes.
    pub keys: u8,
    /// How many of the strings an upstroke goes over.
    pub up: f32,
    /// Seconds from one string to the next, played neither hard nor softly.
    pub gap: f32,
    /// Which way a chord that is struck is strummed: the instrument's strokes.
    pub stroke: u8,
    pub human: f32,
    pub frets: f32,
}

impl Default for Set {
    fn default() -> Self {
        Set {
            mode: Mode::Off,
            pattern: 0,
            speed: 1.0,
            swing: 0.0,
            full: true,
            fret: 0.0,
            accent: 0.5,
            quick: 0.6,
            keys: 72,
            up: 0.65,
            gap: 0.018,
            stroke: 0,
            human: 0.2,
            frets: 19.0,
        }
    }
}

/// Every string of a neck.
pub const ALL: u8 = 255;

/// What the hand does to a string.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Pluck {
        string: u8,
        pitch: f32,
        velocity: f32,
        /// Times as hard as one string by itself would be struck.
        loud: f32,
        down: bool,
        mute: Mute,
        /// Again and again until something else is done to it.
        tremolo: bool,
        /// The first string of a stroke.
        first: bool,
    },
    /// The fingers let go of a string, or of [`ALL`].
    Release(u8),
}

/// A chord on the neck: what each string sounds, or nothing.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Voicing {
    pub sounds: [Option<f32>; NECK_STRINGS],
    /// Which note of the scale the chord is on, if it is one that is known.
    pub root: Option<u8>,
}

impl Voicing {
    /// The strings that sound, lowest across the neck first.
    fn strings(&self, n: usize) -> ([u8; NECK_STRINGS], usize) {
        let mut out = [0u8; NECK_STRINGS];
        let mut m = 0;
        for i in (0..n).filter(|i| self.sounds[*i].is_some()) {
            out[m] = i as u8;
            m += 1;
        }
        (out, m)
    }
}

/// The chords that are known, as semitones over their root, the likeliest
/// first: of two that fit the same keys the first is it.
const CHORDS: &[&[u8]] = &[
    &[0, 4, 7],
    &[0, 3, 7],
    &[0, 4, 7, 10],
    &[0, 4, 7, 11],
    &[0, 3, 7, 10],
    &[0, 5, 7],
    &[0, 2, 7],
    &[0, 4, 7, 9],
    &[0, 3, 7, 9],
    &[0, 3, 6],
    &[0, 4, 8],
    &[0, 3, 6, 10],
    &[0, 3, 6, 9],
    &[0, 2, 4, 7],
    &[0, 2, 3, 7],
    &[0, 2, 4, 7, 10],
    &[0, 2, 4, 7, 11],
    &[0, 2, 3, 7, 10],
    &[0, 5, 7, 10],
    &[0, 3, 7, 11],
    &[0, 7],
    &[0, 4, 10],
    &[0, 3, 10],
    &[0, 4, 11],
    &[0, 4],
    &[0, 3],
];

/// The root of the chord these keys are, lowest first: whichever of them makes
/// a chord that is known, the lowest key before the others.
pub fn root(keys: &[f32]) -> Option<u8> {
    let has = keys.iter().fold(0u16, |a, k| a | 1 << class(*k));
    let low = class(*keys.first()?);
    let mut best: Option<(usize, u8)> = None;
    for r in (0..12u8).filter(|r| has >> r & 1 == 1) {
        let over = (0..12).fold(0u16, |a, k| a | (has >> ((r + k) % 12) & 1) << k);
        let known = |c: &&[u8]| c.iter().fold(0u16, |a, k| a | 1 << k) == over;
        if let Some(n) = CHORDS.iter().position(|c| known(&c)) {
            // Whatever is in the bass is the root if it can be.
            let n = if r == low { n } else { n + CHORDS.len() };
            if best.is_none_or(|b| n < b.0) {
                best = Some((n, r));
            }
        }
    }
    best.map(|b| b.1)
}

fn class(pitch: f32) -> u8 {
    (pitch.round() as i32).rem_euclid(12) as u8
}

/// How many frets four fingers lie over, and on a small neck.
const SPAN: f32 = 3.0;
const SMALL: f32 = 4.0;

/// The keys, lowest first, on the neck as a hand fingers that chord, with the
/// hand at `fret` or as little above it as it has to be.
pub fn voice(keys: &[f32], open: &OpenStrings, frets: f32, fret: f32) -> Voicing {
    let mut v = Voicing::default();
    if keys.is_empty() {
        return v;
    }
    let has = keys.iter().fold(0u16, |a, k| a | 1 << class(*k));
    let count = has.count_ones();
    if count < 3 {
        // A note or two are no chord to finger: they are what they are.
        return lay(keys, open, frets, fret);
    }
    let chord = root(keys);
    v.root = chord;
    let first = chord.unwrap_or(class(keys[0]));
    // A key far under the others is the bass, whatever the chord.
    let bass = match keys {
        [low, next, _, ..] if next - low >= 6.5 => class(*low),
        _ => first,
    };
    let third = [3u8, 4].map(|k| (first + k) % 12);
    let fifth = (first + 7) % 12;
    let fifth = if has >> fifth & 1 == 1 { fifth } else { 255 };
    let (from, n) = (open.drones, open.n);
    // The thumb's string of a banjo is short and is never stopped.
    let short = n - from >= 5 && open.open[from] > open.open[from + 1];
    let neck = from + usize::from(short);
    let strings = n - neck;
    // Up to here the low strings may be left out to have the root under.
    let leave = strings.saturating_sub(4);
    let mut best = (f32::INFINITY, [None; NECK_STRINGS]);
    let top = (frets - SPAN).max(0.0);
    let want = fret.clamp(0.0, top);
    for step in 0..12 {
        let at = want + step as f32;
        if at > top && step > 0 {
            break;
        }
        // Beside open strings nobody reaches far, but on a small neck.
        let span = |at: f32| if strings <= 5 && at < 0.5 { SMALL } else { SPAN };
        // Where string `i` can sound note `c` under this hand, if it can.
        let reach = |i: usize, c: u8| {
            let up = (f32::from(c) - open.open[i]).rem_euclid(12.0);
            let up = if up > 11.99 { 0.0 } else { up };
            let f = match at {
                a if a < 0.5 => up,
                a => up + 12.0 * ((a - up) / 12.0).ceil(),
            };
            (f <= at + span(at) && f <= frets).then_some(f)
        };
        // What a string costs the hand: nothing open or under the bar, a
        // finger otherwise, and a little for every fret it has to stretch.
        let barred = at > 0.5;
        let far = |f: f32| match f {
            f if f < 0.5 || (barred && f < at + 0.5) => 0.0,
            f => 1.0 + 0.3 * (f - at.max(1.0)).max(0.0),
        };
        let mut on = [None::<(f32, u8)>; NECK_STRINGS];
        if short && has >> class(open.open[from]) & 1 == 1 {
            on[from] = Some((0.0, class(open.open[from])));
        }
        let mut cost = step as f32 + if barred { 2.5 } else { 0.0 };
        // The root, on the lowest string that has it.
        let mut lowest = neck;
        if strings >= 5 {
            let under = (neck..=neck + leave).find_map(|i| reach(i, bass).map(|f| (i, f)));
            match under {
                Some((i, f)) => {
                    on[i] = Some((f, bass));
                    cost += far(f);
                    lowest = i + 1;
                    if i > neck {
                        cost += 0.4 * (i - neck) as f32;
                    }
                }
                None => cost += 12.0,
            }
        }
        for i in lowest..n {
            let tones = (0..12u8).filter(|c| has >> c & 1 == 1);
            // The third right over the root is thick, and thicker open over
            // a root that is stopped.
            let muddy = |c: u8| third.contains(&c) && i == lowest && lowest > neck && count > 2;
            let under = on[lowest.saturating_sub(1)].map_or(0.0, |o| o.0);
            let thick = |f: f32| if f < 0.5 && under > 0.5 { 3.5 } else { 1.5 };
            let weigh = |c: u8, f: f32| far(f) + if muddy(c) { thick(f) } else { 0.0 };
            let all = tones.filter_map(|c| reach(i, c).map(|f| (weigh(c, f), f, c)));
            match all.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))) {
                Some((w, f, c)) => {
                    on[i] = Some((f, c));
                    cost += w;
                }
                // A string in the middle that nothing fits has to be muted
                // under a finger, and the top one is missed.
                None => cost += if i + 1 == n { 5.0 } else { 9.0 },
            }
        }
        // Every note of the chord, if a string can be spared for it: one
        // that doubles another, or has a note the chord can better do
        // without. The root is missed most, then the third, the fifth least.
        let missed = |c: u8| match c {
            c if c == first => 12.0,
            c if third.contains(&c) => 9.0,
            c if c == fifth && count > 3 => 0.5,
            _ => 8.0,
        };
        for _ in 0..4 {
            let mut moved = false;
            for c in (0..12u8).filter(|c| has >> c & 1 == 1) {
                let times = |c: u8| on.iter().flatten().filter(|o| o.1 == c).count();
                if times(c) > 0 {
                    continue;
                }
                let swap = (neck..n)
                    .rev()
                    .filter(|i| !(strings >= 5 && *i + 1 == lowest))
                    .filter_map(|i| {
                        let (was, had) = on[i]?;
                        let lost = if times(had) > 1 { 0.0 } else { missed(had) };
                        let f = reach(i, c)?;
                        let worth = lost + far(f) - far(was);
                        (worth < missed(c)).then_some((worth, i, f))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, i, f)) = swap {
                    cost += far(f) - far(on[i].map_or(0.0, |o| o.0));
                    on[i] = Some((f, c));
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        for c in (0..12u8).filter(|c| has >> c & 1 == 1) {
            if !on.iter().flatten().any(|o| o.1 == c) {
                cost += missed(c);
            }
        }
        // Four fingers, one of them the bar if there is one.
        let fingers = on.iter().flatten().filter(|o| far(o.0) > 0.0).count();
        let free = if barred { 3 } else { 4 };
        cost += 4.0 * fingers.saturating_sub(free) as f32;
        if cost < best.0 {
            let mut sounds = [None; NECK_STRINGS];
            for i in neck..n {
                sounds[i] = on[i].map(|(f, _)| open.open[i] + f);
            }
            // The short string is open whatever the chord, and belongs in a
            // strum only if the chord has its note.
            if short && has >> class(open.open[from]) & 1 == 1 {
                sounds[from] = Some(open.open[from]);
            }
            best = (cost, sounds);
        }
    }
    v.sounds = best.1;
    v
}

/// The keys themselves, lowest first, each on a string of its own: the lowest
/// on the lowest it fits, as near the hand as may be.
pub fn lay(keys: &[f32], open: &OpenStrings, frets: f32, fret: f32) -> Voicing {
    let mut v = Voicing {
        sounds: [None; NECK_STRINGS],
        root: root(keys),
    };
    let (from, n) = (open.drones, open.n);
    let m = n - from;
    let mut order = [0usize; NECK_STRINGS];
    for (k, o) in order[..m].iter_mut().enumerate() {
        *o = from + k;
    }
    order[..m].sort_unstable_by(|a, b| open.open[*a].total_cmp(&open.open[*b]));
    // More keys than strings: the lowest, and the highest.
    let mut notes = [0.0f32; NECK_STRINGS];
    let count = keys.len().min(m);
    for (k, note) in notes[..count].iter_mut().enumerate() {
        *note = match k {
            0 => keys[0],
            k => keys[keys.len() - count + k],
        };
    }
    let cost = |i: usize, pitch: f32| match pitch - open.open[i] {
        f if f < -0.01 => 80.0 - f,
        f if f > frets => 80.0 + f,
        f if f < 0.01 => 0.3,
        f => 0.12 * f + 0.25 * (f - fret.max(1.0)).abs(),
    };
    let mut took = [[0u8; NECK_STRINGS + 1]; NECK_STRINGS];
    let mut least = [0.0f32; NECK_STRINGS + 1];
    for (k, note) in notes[..count].iter().enumerate() {
        let mut next = [f32::INFINITY; NECK_STRINGS + 1];
        for j in k + 1..=m {
            let here = least[j - 1] + cost(order[j - 1], *note);
            (next[j], took[k][j]) = match here < next[j - 1] {
                true => (here, j as u8),
                false => (next[j - 1], took[k][j - 1]),
            };
        }
        least = next;
    }
    let mut j = m;
    for k in (0..count).rev() {
        let at = usize::from(took[k][j]).max(1);
        let i = order[at - 1];
        // What no string has is left out, not played somewhere else.
        if (-0.01..=frets).contains(&(notes[k] - open.open[i])) {
            v.sounds[i] = Some(notes[k]);
        }
        j = at - 1;
    }
    v
}

/// One step of a pattern.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Rest,
    Down,
    Up,
    /// With the hand on the strings.
    DeadDown,
    DeadUp,
    /// Down, and stopped again.
    Short,
    Palm,
    /// Strings by themselves: see [`Step::picks`].
    Pick,
    Damp,
    Tremolo,
    RollUp,
    RollDown,
    Nails,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Step {
    kind: Kind,
    /// 2 with an accent, 1 as it comes, 0 softly.
    level: u8,
    /// Bit 0 the bass, 1 the other bass, 2 the thumb's string, and from 3 on
    /// the strings from the top.
    picks: u16,
}

impl Step {
    const REST: Step = Step {
        kind: Kind::Rest,
        level: 1,
        picks: 0,
    };

    fn read(word: &str) -> Step {
        let mut s = Step::REST;
        for c in word.chars() {
            (s.kind, s.level) = match c {
                'D' => (Kind::Down, 2),
                'd' => (Kind::Down, 1),
                'U' => (Kind::Up, 2),
                'u' => (Kind::Up, 1),
                'x' => (Kind::DeadDown, 1),
                'v' => (Kind::DeadUp, 1),
                'S' => (Kind::Short, 2),
                's' => (Kind::Short, 1),
                'P' => (Kind::Palm, 2),
                'p' => (Kind::Palm, 1),
                'z' => (Kind::Damp, 1),
                'T' => (Kind::Tremolo, 1),
                'R' => (Kind::RollUp, 1),
                'r' => (Kind::RollDown, 1),
                'G' => (Kind::Nails, 2),
                'B' | 'b' | 't' | '1'..='9' => {
                    s.picks |= match c {
                        'B' => 1,
                        'b' => 2,
                        't' => 4,
                        c => 8 << (c as u8 - b'1'),
                    };
                    (Kind::Pick, 1)
                }
                _ => continue,
            };
        }
        if word.starts_with('\'') {
            s.level = 0;
        }
        s
    }
}

/// Where the song is from one sample on.
#[derive(Clone, Copy, Debug)]
struct Lap {
    from: u64,
    beat: f64,
    /// Quarter notes a sample; none if it stands.
    pace: f64,
    bar: f64,
    /// Quarter notes to the bar.
    long: f64,
}

/// What is still to be done, and when.
#[derive(Clone, Copy, Debug)]
struct Due {
    at: u64,
    string: u8,
    velocity: f32,
    loud: f32,
    down: bool,
    mute: Mute,
    tremolo: bool,
    first: bool,
    /// Not a pluck: the strings are let go of.
    release: bool,
    /// The string as it is, whatever the fingers hold.
    open: bool,
}

const DUE: usize = 96;
const LAPS: usize = 8;
/// Seconds after a stroke in which a key that comes late is part of its chord.
const LATE: f64 = 0.06;
/// Seconds after its time that a step is still played for a chord that has
/// only just been put down.
const MISSED: f64 = 0.09;

pub struct Hand {
    set: Set,
    open: OpenStrings,
    rate: f64,
    /// How hard each key of the chord went down; nothing for one that is not
    /// of it.
    down: [f32; 128],
    /// Where each sounds, which may be another key's place.
    pitch: [f32; 128],
    /// The keys a finger is on, and how many: with the pedal down a chord
    /// outlives them.
    fingers: u128,
    held: usize,
    pedal: bool,
    /// The chord there is, and whether anything holds it.
    chord: Voicing,
    there: bool,
    /// How hard it was put down.
    hard: f32,
    /// What each string was last plucked at by a stroke, if it still sounds.
    rings: [Option<f32>; NECK_STRINGS],
    due: [Due; DUE],
    waiting: usize,
    /// The last stroke: when, what, how hard and in how long a step, for a
    /// key that comes late.
    last: Option<(u64, Step, f32, f64)>,
    went_down: bool,
    /// A chord was struck at this moment: its stroke begins once every key
    /// of that moment is known.
    struck: Option<u64>,
    now: u64,
    laps: [Lap; LAPS],
    told: usize,
    /// Quarter notes a sample when nobody says.
    pace: f64,
    /// The song moves, and where the pattern has got to in steps of it.
    moving: bool,
    done: f64,
    /// Where it is by its own count, when the song stands: so many steps at
    /// a sample, and so many more with each sample after.
    own: f64,
    own_at: u64,
    own_pace: f64,
    dice: Hiss,
}

impl Hand {
    pub fn new() -> Self {
        Hand {
            set: Set::default(),
            open: OpenStrings::default(),
            rate: 48_000.0,
            down: [0.0; 128],
            pitch: [0.0; 128],
            fingers: 0,
            held: 0,
            pedal: false,
            chord: Voicing::default(),
            there: false,
            hard: 0.7,
            rings: [None; NECK_STRINGS],
            due: [Due {
                at: 0,
                string: 0,
                velocity: 0.0,
                loud: 1.0,
                down: true,
                mute: Mute::Open,
                tremolo: false,
                first: false,
                release: false,
                open: false,
            }; DUE],
            waiting: 0,
            last: None,
            went_down: false,
            struck: None,
            now: 0,
            laps: [Lap {
                from: 0,
                beat: 0.0,
                pace: 0.0,
                bar: 0.0,
                long: 4.0,
            }; LAPS],
            told: 0,
            pace: 2.0 / 48_000.0,
            moving: false,
            done: 0.0,
            own: 0.0,
            own_at: 0,
            own_pace: 0.0,
            dice: Hiss(0x5712_4d21),
        }
    }

    pub fn on(&self) -> bool {
        self.set.mode != Mode::Off
    }

    /// Whether a key is one that says what the hand does, and not a note.
    pub fn stroke_key(&self, key: u8) -> bool {
        self.set.mode == Mode::Keys && key >= self.set.keys
    }

    /// Begin again at another rate, with nothing held.
    pub fn prepare(&mut self, rate: f64) {
        self.rate = rate;
        self.pace = 2.0 / rate;
        self.now = 0;
        self.told = 0;
        self.moving = false;
        self.forget();
    }

    /// Nothing is held and nothing is to come. Nobody is told: whoever calls
    /// this has stopped the strings.
    pub fn forget(&mut self) {
        self.down = [0.0; 128];
        (self.fingers, self.held, self.pedal, self.there) = (0, 0, false, false);
        self.chord = Voicing::default();
        self.rings = [None; NECK_STRINGS];
        (self.waiting, self.last, self.struck) = (0, None, None);
    }

    /// How it is set from now on. Whether the strings it has going have to be
    /// stopped by whoever asks: it is another hand, or none.
    pub fn become_a(&mut self, set: Set, open: &OpenStrings) -> bool {
        let other = set.mode != self.set.mode || *open != self.open;
        let moved = set.full != self.set.full || set.fret != self.set.fret;
        (self.set, self.open) = (set, *open);
        if other {
            let was = self.rings.iter().any(Option::is_some) || self.waiting > 0;
            self.forget();
            return was;
        }
        if moved && self.there {
            self.chord = self.voiced();
        }
        false
    }

    /// Where the song is over the samples to come, the first of them at
    /// `from`: see [`Plugin::set_song`](applause_plugin::Plugin::set_song).
    pub fn song(&mut self, from: u64, song: &[applause_plugin::SongPosition]) {
        self.told = 0;
        for s in song.iter().take(LAPS) {
            let (beats, note) = (f64::from(s.meter.0.max(1)), f64::from(s.meter.1.max(1)));
            let tempo = s.tempo.clamp(10.0, 1000.0);
            self.pace = tempo / (60.0 * self.rate);
            self.laps[self.told] = Lap {
                from: from + u64::from(s.frame),
                beat: s.beat,
                pace: if s.playing { self.pace } else { 0.0 },
                bar: s.bar_start,
                long: beats * 4.0 / note,
            };
            self.told += 1;
        }
    }

    /// The keys that are down, lowest first, where they sound.
    fn keys(&self) -> ([f32; 24], usize) {
        let mut out = [0.0f32; 24];
        let mut n = 0;
        for k in (0..128).filter(|k| self.down[*k] > 0.0) {
            if n < out.len() {
                out[n] = self.pitch[k];
                n += 1;
            }
        }
        out[..n].sort_unstable_by(f32::total_cmp);
        (out, n)
    }

    fn voiced(&self) -> Voicing {
        let (keys, n) = self.keys();
        let s = &self.set;
        match s.full {
            true => voice(&keys[..n], &self.open, s.frets, s.fret),
            false => lay(&keys[..n], &self.open, s.frets, s.fret),
        }
    }

    /// A key goes down at `at`, to sound at `pitch`.
    pub fn key_on(
        &mut self,
        at: u64,
        key: u8,
        pitch: f32,
        velocity: f32,
        out: &mut impl FnMut(u64, Act),
    ) {
        self.run(at, out);
        if self.stroke_key(key) {
            let which = key - self.set.keys;
            if let Some((_, word, ..)) = KEYS.iter().find(|k| k.0 == which) {
                let step = Step {
                    level: 1,
                    ..Step::read(word)
                };
                let long = match step.kind {
                    Kind::RollUp | Kind::RollDown => 0.9 - 0.6 * f64::from(velocity),
                    _ => 0.25,
                };
                self.stroke(at, step, velocity, long, None, out);
            }
            return;
        }
        let k = usize::from(key.min(127));
        let began = !self.there;
        if self.held == 0 {
            // What the pedal kept is over: this is the next chord.
            self.down = [0.0; 128];
            self.hard = velocity;
        }
        if self.fingers >> k & 1 == 0 {
            self.fingers |= 1 << k;
            self.held += 1;
        }
        (self.down[k], self.pitch[k]) = (velocity.max(1e-3), pitch);
        self.hard += (velocity - self.hard) / self.held as f32;
        self.there = true;
        let late = self.fingered(at, out);
        match self.set.mode {
            Mode::Struck if !late => self.struck = Some(at),
            Mode::Pattern if began => self.struck = Some(at),
            _ => {}
        }
    }

    /// The chord that was struck a moment ago is all there.
    fn strike(&mut self, out: &mut impl FnMut(u64, Act)) {
        let Some(at) = self.struck.take().filter(|_| self.there) else {
            return;
        };
        match self.set.mode {
            Mode::Struck => {
                let kind = match self.way(at) {
                    true => Kind::Down,
                    false => Kind::Up,
                };
                let step = Step {
                    kind,
                    level: 1,
                    picks: 0,
                };
                self.stroke(at, step, self.hard, 0.25, None, out);
            }
            Mode::Pattern => self.begun(at, out),
            _ => {}
        }
    }

    pub fn key_off(&mut self, at: u64, key: u8, out: &mut impl FnMut(u64, Act)) {
        self.run(at, out);
        let k = usize::from(key.min(127));
        if self.fingers >> k & 1 == 0 {
            return;
        }
        self.fingers &= !(1 << k);
        self.held -= 1;
        if self.pedal {
            // The pedal has the chord: it stays as it is until the next.
            return;
        }
        // A finger off a chord that is still held leaves the strings as they
        // were, for hands come off keys one after another.
        self.down[k] = 0.0;
        if self.held == 0 {
            self.end(at, out);
        }
    }

    /// The pedal that keeps a chord while the hands look for the next.
    pub fn pedal(&mut self, at: u64, down: bool, out: &mut impl FnMut(u64, Act)) {
        self.run(at, out);
        let was = std::mem::replace(&mut self.pedal, down);
        if was && !down {
            // Only what fingers are still on is the chord now.
            for k in 0..128 {
                if self.fingers >> k & 1 == 0 {
                    self.down[k] = 0.0;
                }
            }
            if self.held == 0 && self.there {
                self.end(at, out);
            }
        }
    }

    /// Nothing holds a chord any more.
    fn end(&mut self, at: u64, out: &mut impl FnMut(u64, Act)) {
        // A key that went down and came up at one moment was struck: a
        // pattern has only time for its first step.
        if self.struck.is_some() {
            let tapped = self.set.mode == Mode::Pattern && !self.moving;
            self.strike(out);
            if tapped {
                let step = self.step(0, 0.0);
                self.stroke(at, step, self.hard, 0.25, None, out);
            }
        }
        self.there = false;
        self.chord = Voicing::default();
        self.rings = [None; NECK_STRINGS];
        (self.waiting, self.last) = (0, None);
        out(at, Act::Release(ALL));
    }

    fn since(&self, then: u64, now: u64) -> f64 {
        now.saturating_sub(then) as f64 / self.rate
    }

    /// The fingers go where the keys now say: strings that sound something
    /// else are let go of. If the last stroke was only just, this key was
    /// meant to be in it, and what it changes is struck as part of that:
    /// whether it was.
    fn fingered(&mut self, at: u64, out: &mut impl FnMut(u64, Act)) -> bool {
        let to = self.voiced();
        for i in 0..self.open.n {
            if self.rings[i].is_some() && to.sounds[i] != self.rings[i] {
                self.rings[i] = None;
                out(at, Act::Release(i as u8));
            }
        }
        self.chord = to;
        match self.last.filter(|l| self.since(l.0, at) < LATE) {
            Some((began, step, hard, long)) => {
                self.stroke(began, step, hard, long, Some(at), out);
                true
            }
            None => false,
        }
    }

    /// Which way a chord that is struck is strummed.
    fn way(&mut self, at: u64) -> bool {
        let quick = self.last.is_some_and(|l| self.since(l.0, at) < 0.17);
        match self.set.stroke {
            0 => true,
            1 => false,
            3 => !(quick && self.went_down),
            // Down on the beat and up between, as an arm that keeps time goes.
            _ if self.moving => {
                let eighths = self.beat(at) * 2.0;
                (eighths.round() as i64) % 2 == 0
            }
            _ => !self.went_down,
        }
    }

    /// Where the song is at a sample that is not behind the last lap.
    fn beat(&self, at: u64) -> f64 {
        let laps = &self.laps[..self.told];
        match laps.iter().rev().find(|l| l.from <= at) {
            Some(l) => l.beat + (at - l.from) as f64 * l.pace,
            None => 0.0,
        }
    }

    fn pattern(&self) -> &'static Pattern {
        &PATTERNS[self.set.pattern.min(PATTERNS.len() - 1)]
    }

    /// Steps to a quarter note.
    fn grid(&self) -> f64 {
        f64::from(self.pattern().grid) * f64::from(self.set.speed)
    }

    /// How far after its place step `j` is played, in steps.
    fn swung(&self, j: i64) -> f64 {
        match j.rem_euclid(2) {
            1 => f64::from(self.set.swing) / 3.0,
            _ => 0.0,
        }
    }

    /// Step `j` of a bar that has `bar` steps.
    fn step(&self, j: i64, bar: f64) -> Step {
        let p = self.pattern();
        let count = p.steps.split_whitespace().count().max(1) as i64;
        let whole = bar.round();
        let j = match (bar - whole).abs() < 1e-6 && whole >= 1.0 {
            true => j.rem_euclid(whole as i64),
            false => j,
        };
        let word = p.steps.split_whitespace().nth(j.rem_euclid(count) as usize);
        word.map_or(Step::REST, Step::read)
    }

    /// A chord has been put down where there was none: the pattern begins, by
    /// itself if the song stands, and with the step that was only just missed
    /// if it moves.
    fn begun(&mut self, at: u64, out: &mut impl FnMut(u64, Act)) {
        if !self.moving {
            (self.own, self.own_at, self.done) = (0.0, at, -1e-6);
            self.own_pace = self.pace * self.grid();
            return;
        }
        let Some(l) = self.laps[..self.told].iter().rev().find(|l| l.from <= at).copied() else {
            return;
        };
        let grid = self.grid();
        let q = (l.beat + (at - l.from) as f64 * l.pace - l.bar) * grid;
        let j = q.floor() as i64;
        for j in [j, j - 1] {
            let since = q - (j as f64 + self.swung(j));
            let seconds = since / (grid * l.pace * self.rate).max(1e-9);
            if (0.0..0.45).contains(&since) && seconds < MISSED {
                let step = self.step(j, l.long * grid);
                if step.kind != Kind::Rest {
                    let long = 1.0 / (grid * l.pace * self.rate).max(1e-9);
                    self.stroke(at, step, self.hard, long, None, out);
                }
                return;
            }
        }
    }

    /// Everything that is due before `to`.
    pub fn run(&mut self, to: u64, out: &mut impl FnMut(u64, Act)) {
        if to <= self.now {
            return;
        }
        if self.struck.is_some_and(|at| to > at) {
            self.strike(out);
        }
        if self.set.mode != Mode::Pattern {
            self.moving = self.told > 0 && self.laps[self.told - 1].pace > 0.0;
            self.flush(to, out);
            self.now = to;
            return;
        }
        // One lap after another, and by its own count where nobody says.
        let mut from = self.now;
        let mut n = 0;
        while from < to {
            while n + 1 < self.told && self.laps[n + 1].from <= from {
                n += 1;
            }
            let lap = (self.told > 0).then(|| self.laps[n]).filter(|l| l.pace > 0.0);
            let until = match self.laps[..self.told].get(n + 1) {
                Some(next) if next.from > from => next.from.min(to),
                _ => to,
            };
            let grid = self.grid();
            let moving = lap.is_some();
            if moving != self.moving {
                self.moving = moving;
                if !moving {
                    // By itself again, from the top.
                    (self.own, self.own_at, self.own_pace) = (0.0, from, self.pace * grid);
                    self.done = -1e-6;
                }
            }
            let (q, pace, bar) = match lap {
                Some(l) => {
                    let beat = l.beat + from.saturating_sub(l.from) as f64 * l.pace;
                    ((beat - l.bar) * grid, l.pace * grid, l.long * grid)
                }
                None => {
                    let here = self.own + from.saturating_sub(self.own_at) as f64 * self.own_pace;
                    if self.own_pace != self.pace * grid {
                        // Another tempo, or another pattern: on from here.
                        (self.own, self.own_at, self.own_pace) = (here, from, self.pace * grid);
                    }
                    (here, self.own_pace, 0.0)
                }
            };
            if moving && (q - self.done).abs() > 1e-3 {
                // It has jumped or started: from here, and what is exactly
                // here is still to be played.
                self.done = q - 1e-6;
            }
            let end = q + (until - from) as f64 * pace;
            let mut j = (self.done - 0.34).ceil() as i64;
            let mut reached = end;
            while (j as f64) < end {
                let when = j as f64 + self.swung(j);
                if when >= self.done && when < end {
                    let at = from + ((when - q) / pace - 1e-6).ceil().max(0.0) as u64;
                    if at >= until {
                        // Its sample is the next block's first.
                        reached = reached.min(when);
                        j += 1;
                        continue;
                    }
                    self.flush(at, out);
                    if self.there {
                        let step = self.step(j, bar);
                        let long = 1.0 / (pace * self.rate).max(1e-9);
                        self.stroke(at, step, self.hard, long, None, out);
                    }
                }
                j += 1;
            }
            self.done = reached;
            from = until;
        }
        self.flush(to, out);
        self.now = to;
    }

    /// What was waiting for a moment before `to`.
    fn flush(&mut self, to: u64, out: &mut impl FnMut(u64, Act)) {
        while self.waiting > 0 && self.due[0].at < to {
            let d = self.due[0];
            self.due.copy_within(1..self.waiting, 0);
            self.waiting -= 1;
            self.act(d, out);
        }
    }

    fn act(&mut self, d: Due, out: &mut impl FnMut(u64, Act)) {
        if d.release {
            self.rings = [None; NECK_STRINGS];
            out(d.at, Act::Release(ALL));
            return;
        }
        let i = usize::from(d.string);
        // Where the fingers are by now, which may not be where they were when
        // the stroke began.
        let dead = d.mute == Mute::Dead;
        let pitch = match self.chord.sounds[i] {
            Some(p) if !d.open => p,
            _ if d.open => self.open.open[i],
            _ if dead => self.open.open[i] + self.set.fret,
            _ => return,
        };
        self.rings[i] = (!dead).then_some(pitch);
        out(
            d.at,
            Act::Pluck {
                string: d.string,
                pitch,
                velocity: d.velocity,
                loud: d.loud,
                down: d.down,
                mute: d.mute,
                tremolo: d.tremolo,
                first: d.first,
            },
        );
    }

    fn wait(&mut self, d: Due) {
        if self.waiting == DUE {
            return;
        }
        let place = self.due[..self.waiting].partition_point(|o| o.at <= d.at);
        self.due.copy_within(place..self.waiting, place + 1);
        self.due[place] = d;
        self.waiting += 1;
    }

    /// One step: over the strings from `at` on, as hard as `velocity`, in a
    /// step that is `long` seconds. Or the same once more at `again`, because
    /// the chord has changed since: what has been struck and still sounds as
    /// it should is left alone.
    fn stroke(
        &mut self,
        at: u64,
        step: Step,
        velocity: f32,
        long: f64,
        again: Option<u64>,
        out: &mut impl FnMut(u64, Act),
    ) {
        if step.kind == Kind::Rest || !self.there {
            return;
        }
        let s = self.set;
        let (rate, n, from) = (self.rate, self.open.n, self.open.drones);
        let (sound, m) = self.chord.strings(n);
        let sound = &sound[..m];
        let hard = match step.level {
            2 => velocity * (1.0 + 0.3 * s.accent),
            1 => velocity * (1.0 - 0.15 * s.accent),
            _ => velocity * (1.0 - 0.45 * s.accent),
        };
        let hard = hard.clamp(0.02, 1.0);
        let uneven = 1.0 + 0.25 * self.dice.draw() * s.human;
        let gap = f64::from(s.gap * 2f32.powf(3.2 * s.quick * (0.5 - hard)) * uneven);
        let samples = |seconds: f64| (seconds.max(0.0) * rate) as u64;
        let mut plan = Due {
            at,
            string: 0,
            velocity: hard,
            loud: 1.0,
            down: true,
            mute: Mute::Open,
            tremolo: false,
            first: again.is_none(),
            release: false,
            open: false,
        };
        // Which strings, in the order they are struck, and how far apart.
        let mut order = [0u8; NECK_STRINGS];
        let mut count = m;
        order[..m].copy_from_slice(sound);
        let mut apart = gap;
        // A banjo's thumb is on its short string, which nothing stops.
        let mut thumbs = false;
        match step.kind {
            Kind::Rest => return,
            Kind::Damp => {
                self.waiting = 0;
                self.rings = [None; NECK_STRINGS];
                self.last = None;
                out(at, Act::Release(ALL));
                return;
            }
            Kind::Pick => {
                count = 0;
                let top = |k: usize| sound[m.saturating_sub(k + 1).min(m.saturating_sub(1))];
                let low = sound.first().copied().unwrap_or(0);
                // The other bass: the fifth, if a low string has it.
                let fifth = self.chord.root.map(|r| (r + 7) % 12);
                let has = |i: &&u8| self.chord.sounds[usize::from(**i)].map(class) == fifth;
                let other = sound.iter().skip(1).take(2).find(has);
                let other = other.or(sound.get(1)).copied().unwrap_or(low);
                let short = n - from >= 2 && self.open.open[from] > self.open.open[from + 1];
                let thumb = if short { from as u8 } else { low };
                for bit in 0..12 {
                    if step.picks >> bit & 1 == 0 || (m == 0 && !(bit == 2 && short)) {
                        continue;
                    }
                    let string = match bit {
                        0 => low,
                        1 => other,
                        2 => thumb,
                        k => top(k - 3),
                    };
                    if !order[..count].contains(&string) {
                        order[count] = string;
                        count += 1;
                    }
                    thumbs |= bit == 2 && short;
                }
                apart = 0.004;
            }
            Kind::Up | Kind::RollDown => {
                order[..m].reverse();
                plan.down = false;
                if step.kind == Kind::Up && m > 2 {
                    count = ((m as f32 * s.up).round() as usize).clamp(2, m);
                }
            }
            Kind::DeadDown | Kind::DeadUp => {
                // The hand is on all of them, the ones the chord leaves out too.
                count = 0;
                for i in from..n {
                    order[count] = i as u8;
                    count += 1;
                }
                if step.kind == Kind::DeadUp {
                    order[..count].reverse();
                    plan.down = false;
                }
                plan.mute = Mute::Dead;
                apart *= 0.6;
            }
            Kind::Palm => plan.mute = Mute::Palm,
            Kind::Tremolo => plan.tremolo = true,
            _ => {}
        }
        if count == 0 {
            return;
        }
        match step.kind {
            Kind::RollUp | Kind::RollDown => apart = 0.85 * long / count as f64,
            // No stroke takes longer than most of its step.
            _ => apart = apart.min(0.6 * long / count as f64),
        }
        if step.kind != Kind::Pick {
            plan.loud = (count as f32).powf(-0.25);
        }
        // What was still to come of the stroke before is not played once this
        // one has begun.
        self.waiting = 0;
        let now = again.unwrap_or(at);
        let passes: &[(f64, f32)] = match step.kind {
            Kind::Nails => &[(0.0, 0.45), (0.045, 0.55), (0.09, 0.65), (0.135, 1.0)],
            _ => &[(0.0, 1.0)],
        };
        for (pass, (after, share)) in passes.iter().enumerate() {
            let back = pass % 2 == 1;
            for k in 0..count {
                let string = order[if back { count - 1 - k } else { k }];
                let softer = 1.0 - 0.03 * k as f32;
                let chance = 1.0 + 0.1 * self.dice.draw() * s.human;
                let due = at + samples(after + apart * k as f64);
                let d = Due {
                    at: due.max(now),
                    string,
                    velocity: (hard * share * softer * chance).clamp(0.02, 1.0),
                    down: plan.down ^ back,
                    first: plan.first && k == 0 && pass == 0,
                    open: thumbs && usize::from(string) == from,
                    ..plan
                };
                // Struck already, and still as it should be.
                let rings = self.rings[usize::from(string)];
                let same = rings.is_some() && rings == self.chord.sounds[usize::from(string)];
                if again.is_some() && due <= now && (same || plan.mute == Mute::Dead) {
                    continue;
                }
                match d.at <= now {
                    true => self.act(d, out),
                    false => self.wait(d),
                }
            }
        }
        if step.kind == Kind::Short {
            let stop = Due {
                at: (at + samples((0.45 * long).clamp(0.05, 0.25))).max(now),
                release: true,
                ..plan
            };
            self.wait(stop);
        }
        if again.is_none() {
            self.went_down = plan.down;
            self.last = Some((at, step, velocity, long));
        }
    }

    /// Nothing happens until `to`: it is not played.
    pub fn skip(&mut self, to: u64) {
        self.now = to;
    }

    /// The block is over, and what was said of the song with it.
    pub fn heard(&mut self) {
        self.told = 0;
    }
}

impl Default for Hand {
    fn default() -> Self {
        Self::new()
    }
}

/// The frets of a voicing, for whoever reads tests: `x32010`.
#[cfg(test)]
pub fn frets(v: &Voicing, open: &OpenStrings) -> String {
    (0..open.n)
        .map(|i| match v.sounds[i] {
            Some(p) => format!("{}", (p - open.open[i]).round() as i32),
            None => "x".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn neck(strings: &[f32]) -> OpenStrings {
        let mut o = OpenStrings::default();
        o.open[..strings.len()].copy_from_slice(strings);
        o.n = strings.len();
        o
    }

    const GUITAR: &[f32] = &[40.0, 45.0, 50.0, 55.0, 59.0, 64.0];
    const UKULELE: &[f32] = &[67.0, 60.0, 64.0, 69.0];
    const MANDOLIN: &[f32] = &[55.0, 62.0, 69.0, 76.0];
    const BANJO: &[f32] = &[67.0, 50.0, 55.0, 59.0, 62.0];

    fn fingered(strings: &[f32], keys: &[f32], fret: f32) -> String {
        let open = neck(strings);
        frets(&voice(keys, &open, 19.0, fret), &open)
    }

    #[test]
    fn a_guitar_s_chords_are_fingered_as_everybody_fingers_them() {
        let chords: &[(&str, &[f32], &str)] = &[
            ("C", &[60.0, 64.0, 67.0], "x 3 2 0 1 0"),
            ("G", &[55.0, 59.0, 62.0], "3 2 0 0 0 3"),
            ("D", &[62.0, 66.0, 69.0], "x x 0 2 3 2"),
            ("A", &[57.0, 61.0, 64.0], "x 0 2 2 2 0"),
            ("E", &[52.0, 56.0, 59.0], "0 2 2 1 0 0"),
            ("Am", &[57.0, 60.0, 64.0], "x 0 2 2 1 0"),
            ("Em", &[52.0, 55.0, 59.0], "0 2 2 0 0 0"),
            ("Dm", &[62.0, 65.0, 69.0], "x x 0 2 3 1"),
            ("F", &[53.0, 57.0, 60.0], "1 3 3 2 1 1"),
            ("Bm", &[59.0, 62.0, 66.0], "x 2 4 4 3 2"),
            ("Bb", &[58.0, 62.0, 65.0], "x 1 3 3 3 1"),
            ("G7", &[55.0, 59.0, 62.0, 65.0], "3 2 0 0 0 1"),
            ("C7", &[60.0, 64.0, 67.0, 70.0], "x 3 2 3 1 0"),
            ("Am7", &[57.0, 60.0, 64.0, 67.0], "x 0 2 0 1 0"),
            ("Dsus4", &[62.0, 67.0, 69.0], "x x 0 2 3 3"),
            // An inversion on the keys is the same chord on the neck.
            ("C, E under", &[52.0, 55.0, 60.0], "x 3 2 0 1 0"),
            ("C, G under", &[55.0, 60.0, 64.0], "x 3 2 0 1 0"),
        ];
        for (name, keys, as_fingered) in chords {
            assert_eq!(fingered(GUITAR, keys, 0.0), *as_fingered, "{name}");
        }
        // Further up the neck it is a bar.
        assert_eq!(fingered(GUITAR, &[60.0, 64.0, 67.0], 3.0), "x 3 5 5 5 3");
        assert_eq!(fingered(GUITAR, &[57.0, 60.0, 64.0], 5.0), "5 7 7 5 5 5");
        // A key far below the rest is the bass, whatever the chord.
        assert_eq!(fingered(GUITAR, &[43.0, 60.0, 64.0, 67.0], 0.0), "3 3 2 0 1 0");
    }

    #[test]
    fn small_necks_are_fingered_too_and_a_banjo_s_short_string_is_left_open() {
        assert_eq!(fingered(UKULELE, &[60.0, 64.0, 67.0], 0.0), "0 0 0 3");
        assert_eq!(fingered(UKULELE, &[57.0, 60.0, 64.0], 0.0), "2 0 0 0");
        assert_eq!(fingered(UKULELE, &[53.0, 57.0, 60.0], 0.0), "2 0 1 0");
        assert_eq!(fingered(UKULELE, &[55.0, 59.0, 62.0], 0.0), "0 2 3 2");
        assert_eq!(fingered(MANDOLIN, &[55.0, 59.0, 62.0], 0.0), "0 0 2 3");
        assert_eq!(fingered(MANDOLIN, &[60.0, 64.0, 67.0], 0.0), "0 2 3 0");
        assert_eq!(fingered(MANDOLIN, &[62.0, 66.0, 69.0], 0.0), "2 0 0 2");
        assert_eq!(fingered(BANJO, &[55.0, 59.0, 62.0], 0.0), "0 0 0 0 0");
        assert_eq!(fingered(BANJO, &[60.0, 64.0, 67.0], 0.0), "0 2 0 1 2");
        assert_eq!(fingered(BANJO, &[57.0, 60.0, 64.0], 0.0), "x 2 2 1 2");
        assert_eq!(fingered(BANJO, &[62.0, 66.0, 69.0], 0.0), "x 0 2 3 4");
    }

    #[test]
    fn every_chord_there_is_a_name_for_gets_every_note_it_has_on_any_neck() {
        let necks: &[&[f32]] = &[
            GUITAR,
            UKULELE,
            MANDOLIN,
            BANJO,
            &[38.0, 45.0, 50.0, 55.0, 57.0, 62.0],
            &[35.0, 40.0, 45.0, 50.0, 55.0, 59.0, 64.0],
            &[48.0, 53.0, 57.0, 62.0],
        ];
        for (which, strings) in necks.iter().enumerate() {
            let open = neck(strings);
            for chord in &CHORDS[..13] {
                for r in 0..12u8 {
                    let keys: Vec<f32> = chord.iter().map(|k| f32::from(48 + r + k)).collect();
                    for fret in [0.0, 5.0] {
                        let v = voice(&keys, &open, 19.0, fret);
                        let said = frets(&v, &open);
                        let has = |c: u8| v.sounds.iter().flatten().any(|p| class(*p) == c);
                        let sounding = v.sounds.iter().flatten().count();
                        assert!(sounding >= 3, "{strings:?} {keys:?}: {said}");
                        // A chord of four may have to do without its fifth,
                        // as it does under anybody's fingers. On a neck that
                        // is tuned to a chord of its own more may be missing,
                        // and four strings cannot always reach four notes.
                        let missing = chord
                            .iter()
                            .filter(|k| !has((r + **k) % 12))
                            .filter(|k| **k != 7 || chord.len() < 4)
                            .count();
                        let hard = which >= 4 || (chord.len() > 3 && strings.len() < 6);
                        assert!(missing == 0 || hard, "{strings:?} {keys:?}: {said}");
                        assert!(has(r), "{strings:?} {keys:?}: {said}");
                        for (i, p) in v.sounds.iter().enumerate() {
                            if let Some(p) = p {
                                let f = p - open.open[i];
                                assert!((0.0..=19.0).contains(&f), "{said}");
                                assert!(keys.iter().any(|k| class(*k) == class(*p)), "{said}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_root_is_the_bass_if_it_can_be_and_otherwise_what_makes_a_chord() {
        assert_eq!(root(&[60.0, 64.0, 67.0]), Some(0));
        assert_eq!(root(&[52.0, 55.0, 60.0]), Some(0));
        // C with a sixth, or A minor with a seventh: whichever is under.
        assert_eq!(root(&[60.0, 64.0, 67.0, 69.0]), Some(0));
        assert_eq!(root(&[57.0, 60.0, 64.0, 67.0]), Some(9));
        assert_eq!(root(&[60.0, 61.0, 62.0]), None);
        assert_eq!(root(&[]), None);
    }

    /// Everything a hand does over some seconds, with keys going down and up.
    fn acts(set: Set, strings: &[f32], keys: &[(f64, u8, f32)], seconds: f64) -> Vec<(f64, Act)> {
        let mut h = Hand::new();
        h.prepare(48_000.0);
        h.become_a(set, &neck(strings));
        let mut out = Vec::new();
        let mut keys = keys.to_vec();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut put = |at: u64, act: Act| out.push((at as f64 / 48_000.0, act));
        for (at, key, velocity) in keys {
            let at = (at * 48_000.0) as u64;
            match velocity > 0.0 {
                true => h.key_on(at, key, f32::from(key), velocity, &mut put),
                false => h.key_off(at, key, &mut put),
            }
        }
        h.run((seconds * 48_000.0) as u64, &mut put);
        out
    }

    fn plucks(acts: &[(f64, Act)]) -> Vec<(f64, u8, f32, bool)> {
        let all = acts.iter().filter_map(|(at, a)| match a {
            Act::Pluck {
                string,
                velocity,
                down,
                ..
            } => Some((*at, *string, *velocity, *down)),
            _ => None,
        });
        all.collect()
    }

    fn chord(at: f64, keys: &[u8], velocity: f32, long: f64) -> Vec<(f64, u8, f32)> {
        let on = keys.iter().map(|k| (at, *k, velocity));
        on.chain(keys.iter().map(|k| (at + long, *k, 0.0))).collect()
    }

    #[test]
    fn a_struck_chord_is_strummed_sooner_the_harder_it_is_struck() {
        let set = Set {
            mode: Mode::Struck,
            human: 0.0,
            ..Set::default()
        };
        let spread = |velocity: f32| {
            let a = acts(set, GUITAR, &chord(0.1, &[60, 64, 67], velocity, 1.0), 2.0);
            let p = plucks(&a);
            // C: five strings, the lowest first, each softer than the last.
            let strings: Vec<u8> = p.iter().map(|p| p.1).collect();
            assert_eq!(strings, [1, 2, 3, 4, 5], "{a:?}");
            assert!(p.windows(2).all(|w| w[1].0 > w[0].0 && w[1].2 < w[0].2));
            // And once the keys are up the hand is off every string.
            assert_eq!(a.last().unwrap().1, Act::Release(ALL));
            p[4].0 - p[0].0
        };
        let (soft, hard) = (spread(0.25), spread(1.0));
        assert!(soft > 2.0 * hard, "{soft} {hard}");
        assert!((0.015..0.06).contains(&hard) && soft < 0.2, "{soft} {hard}");
    }

    #[test]
    fn keys_that_come_a_moment_late_are_part_of_the_stroke() {
        let set = Set {
            mode: Mode::Struck,
            human: 0.0,
            ..Set::default()
        };
        // A hand puts a chord down over a few hundredths of a second.
        let keys = [(0.1, 60, 0.8), (0.112, 64, 0.8), (0.125, 67, 0.8), (1.0, 60, 0.0), (1.0, 64, 0.0), (1.0, 67, 0.0)];
        let a = acts(set, GUITAR, &keys, 2.0);
        // What sounds in the end is the chord, each string once it is right.
        let mut sounds = [None; 6];
        for (_, act) in &a {
            match act {
                Act::Pluck { string, pitch, .. } => sounds[usize::from(*string)] = Some(*pitch),
                Act::Release(ALL) => break,
                Act::Release(s) => sounds[usize::from(*s)] = None,
            }
        }
        assert_eq!(sounds, [None, Some(48.0), Some(52.0), Some(55.0), Some(60.0), Some(64.0)]);
        // And it is one stroke: nothing begins after it should be over.
        assert!(plucks(&a).iter().all(|p| p.0 < 0.3), "{a:?}");
        assert!(plucks(&a).len() <= 8, "{a:?}");
    }

    #[test]
    fn a_pattern_keeps_its_own_time_when_the_song_stands_and_stops_with_the_chord() {
        let set = Set {
            mode: Mode::Pattern,
            pattern: 1,
            human: 0.0,
            ..Set::default()
        };
        // Eighths at 120: a stroke every quarter of a second, down and up.
        let a = acts(set, GUITAR, &chord(0.5, &[52, 55, 59], 0.8, 1.9), 4.0);
        let firsts: Vec<(f64, bool)> = a
            .iter()
            .filter_map(|(at, act)| match act {
                Act::Pluck { first: true, down, .. } => Some((*at, *down)),
                _ => None,
            })
            .collect();
        assert_eq!(firsts.len(), 8, "{firsts:?}");
        for (n, (at, down)) in firsts.iter().enumerate() {
            assert!((at - (0.5 + 0.25 * n as f64)).abs() < 1e-3, "{firsts:?}");
            assert_eq!(*down, n % 2 == 0);
        }
        assert_eq!(a.last().unwrap(), &(2.4, Act::Release(ALL)));
    }

    fn song(at: u32, beat: f64, tempo: f64, playing: bool) -> applause_plugin::SongPosition {
        applause_plugin::SongPosition {
            frame: at,
            playing,
            recording: false,
            sample: 0,
            beat,
            tempo,
            meter: (4, 4),
            bar: (beat / 4.0).floor() as i32,
            bar_start: 4.0 * (beat / 4.0).floor(),
            looping: None,
        }
    }

    #[test]
    fn with_the_song_it_is_on_the_song_s_beat_through_a_change_of_tempo_and_a_stop() {
        let set = Set {
            mode: Mode::Pattern,
            pattern: 0,
            human: 0.0,
            ..Set::default()
        };
        for block in [64usize, 480, 4096] {
            let mut h = Hand::new();
            h.prepare(48_000.0);
            h.become_a(set, &neck(GUITAR));
            let mut out = Vec::new();
            let mut put = |at: u64, act: Act| out.push((at, act));
            // The song is at beat 0.9 when the chord goes down: the next
            // stroke is on beat 1, then every beat; after two seconds it is
            // half as fast, and after four it stops.
            let (mut now, mut beat) = (0u64, 0.9f64);
            let mut firsts = Vec::new();
            while now < 6 * 48_000 {
                let seconds = now as f64 / 48_000.0;
                let tempo = if seconds < 2.0 { 120.0 } else { 60.0 };
                let playing = seconds < 4.0;
                h.song(now, &[song(0, beat, tempo, playing)]);
                if now == 0 {
                    for k in [52, 55, 59] {
                        h.key_on(0, k, f32::from(k), 0.8, &mut put);
                    }
                }
                let n = block.min((6 * 48_000 - now) as usize) as u64;
                h.run(now + n, &mut put);
                h.heard();
                if playing {
                    beat += n as f64 * tempo / (60.0 * 48_000.0);
                }
                now += n;
            }
            for (at, act) in &out {
                if matches!(act, Act::Pluck { first: true, .. }) {
                    firsts.push(*at as f64 / 48_000.0);
                }
            }
            // Blocks do not end where the tempo changes, so it is as near as a
            // block is long.
            let near = block as f64 / 48_000.0 + 1e-3;
            let want = [0.05, 0.55, 1.05, 1.55];
            for (got, want) in firsts.iter().zip(want) {
                assert!((got - want).abs() < 2e-3, "{block}: {firsts:?}");
            }
            assert!(firsts.len() >= 6, "{block}: {firsts:?}");
            // At 60 a beat is a second.
            let slow: Vec<f64> = firsts.iter().copied().filter(|t| (2.0..3.99).contains(t)).collect();
            assert_eq!(slow.len(), 2, "{block}: {firsts:?}");
            assert!((slow[1] - slow[0] - 1.0).abs() < near, "{block}: {firsts:?}");
            // Stopped, it goes on by itself from there, a beat at a time.
            let after: Vec<f64> = firsts.iter().copied().filter(|t| *t >= 4.0).collect();
            assert!((1..=3).contains(&after.len()), "{block}: {firsts:?}");
            assert!(after[0] - 4.0 < near, "{block}: {firsts:?}");
        }
    }

    #[test]
    fn what_it_does_and_when_is_the_same_however_the_time_is_cut_up() {
        let set = Set {
            mode: Mode::Pattern,
            pattern: 3,
            swing: 0.4,
            ..Set::default()
        };
        let play = |block: u64| {
            let mut h = Hand::new();
            h.prepare(44_100.0);
            h.become_a(set, &neck(GUITAR));
            let mut out = Vec::new();
            let mut put = |at: u64, act: Act| out.push((at, act));
            let mut now = 0;
            while now < 200_000 {
                if now <= 777 && 777 < now + block {
                    for k in [52, 55, 59] {
                        h.key_on(777, k, f32::from(k), 0.8, &mut put);
                    }
                }
                if now <= 150_001 && 150_001 < now + block {
                    for k in [52, 55, 59] {
                        h.key_off(150_001, k, &mut put);
                    }
                }
                h.run(now + block, &mut put);
                h.heard();
                now += block;
            }
            out
        };
        let whole = play(200_000);
        assert!(whole.len() > 40);
        for block in [1, 61, 256, 4096] {
            assert_eq!(play(block), whole, "blocks of {block}");
        }
    }

    #[test]
    fn every_pattern_is_made_of_steps_there_are_and_plays_something() {
        for (n, p) in PATTERNS.iter().enumerate() {
            assert!(p.grid >= 1 && !p.name.is_empty());
            for word in p.steps.split_whitespace() {
                let known = word.chars().all(|c| "DdUuxvSsPpzTRrGBbt123456-'".contains(c));
                assert!(known, "{}: {word}", p.name);
                assert_eq!(Step::read(word).kind == Kind::Rest, word == "-", "{word}");
            }
            for strings in [GUITAR, UKULELE, MANDOLIN, BANJO] {
                let set = Set {
                    mode: Mode::Pattern,
                    pattern: n,
                    ..Set::default()
                };
                let a = acts(set, strings, &chord(0.0, &[60, 64, 67], 0.7, 4.0), 5.0);
                assert!(plucks(&a).len() >= 2, "{}", p.name);
                assert!(plucks(&a).iter().all(|p| usize::from(p.1) < strings.len()));
                assert_eq!(a.last().unwrap().1, Act::Release(ALL), "{}", p.name);
            }
        }
        let names: std::collections::BTreeSet<_> = PATTERNS.iter().map(|p| p.name).collect();
        assert_eq!(names.len(), PATTERNS.len());
    }

    #[test]
    fn keys_of_its_own_are_strokes_and_the_pedal_keeps_the_chord() {
        let set = Set {
            mode: Mode::Keys,
            human: 0.0,
            ..Set::default()
        };
        let mut h = Hand::new();
        h.prepare(48_000.0);
        h.become_a(set, &neck(GUITAR));
        let out = std::cell::RefCell::new(Vec::new());
        let mut put = |at: u64, act: Act| out.borrow_mut().push((at, act));
        for k in [48, 52, 55] {
            h.key_on(0, k, f32::from(k), 0.7, &mut put);
        }
        h.run(1000, &mut put);
        assert!(out.borrow().is_empty(), "a chord is fingered and nothing sounds");
        // Down, the top string, the bass.
        h.key_on(2000, 72, 72.0, 0.9, &mut put);
        h.run(20_000, &mut put);
        assert_eq!(plucks_of(&out.borrow()), [1, 2, 3, 4, 5]);
        out.borrow_mut().clear();
        h.key_on(21_000, 84, 84.0, 0.9, &mut put);
        h.key_on(22_000, 76, 76.0, 0.9, &mut put);
        assert_eq!(plucks_of(&out.borrow()), [5, 1]);
        // The pedal goes down and the hands come off: it is still there.
        h.pedal(23_000, true, &mut put);
        for k in [48, 52, 55] {
            h.key_off(24_000, k, &mut put);
        }
        out.borrow_mut().clear();
        h.key_on(25_000, 74, 74.0, 0.9, &mut put);
        h.run(40_000, &mut put);
        assert!(plucks_of(&out.borrow()).len() >= 2);
        assert!(!out.borrow().iter().any(|o| o.1 == Act::Release(ALL)));
        h.pedal(41_000, false, &mut put);
        assert_eq!(out.borrow().last().unwrap().1, Act::Release(ALL));

        fn plucks_of(out: &[(u64, Act)]) -> Vec<u8> {
            let all = out.iter().filter_map(|o| match o.1 {
                Act::Pluck { string, .. } => Some(string),
                _ => None,
            });
            all.collect()
        }
    }
}
