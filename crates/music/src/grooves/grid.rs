//! Grooves as text: a drum tab, with just enough around it.
//!
//! ```text
//! # A comment.
//! groove rock/eighths "Straight Eighths"
//! genre Rock/Straight
//! tags backbeat arena
//! tempo 100 140
//! main
//!   CH |x-x-x-x-x-x-x-x-|
//!   SN |----X-------X---|
//!   BD |X-------X-X-----|
//! fill "Down the toms" : main
//!   CH |x-x-x-x---------|
//!   T1 |--------xx------|
//! ```
//!
//! **A bar is as many characters as you like.** `|xxxx|` is quarters,
//! `|xxxxxxxxxxxx|` triplets, `|x-x-x-x-x-x-x-x-|` sixteenths, and two lanes of
//! one bar need not agree. A count that does not divide the beat is an error,
//! which is how a dropped character is caught. Spaces are ignored.
//!
//! | | |
//! |---|---|
//! | `X` `x` `o` `g` | accent, normal, soft, ghost |
//! | `F` `f` | flam: an accented or a normal stroke with a grace note |
//! | `d` | drag: two grace notes |
//! | `2`..`8` | that many strokes inside the step |
//! | `r` | a buzz: four soft strokes |
//! | `=` | the stroke before it goes on ringing |
//! | `-` `.` | nothing; a bar of one `-` is a bar's rest |
//! | `%` | (as a whole bar) the bar before, again |
//!
//! A lane with fewer bars than the part goes round. `: main` after a part's
//! name starts it as a copy of that part, and its lanes replace the copy's.
//! `CH @58` gives a lane a swing of its own and `SN +30` plays it that many
//! ticks late.
//!
//! Directives, all optional: `meter 7/8`; `swing 16 58` (which notes, how
//! much); `shuffle` or `shuffle 62` (the grid is written in triplets, and
//! played so or less so). A `shared` block is a groove that is not listed, and
//! `use its/id` copies its parts into the groove that says so.

use super::{is_compound, Groove, Part, PartKind, Stroke, Swing, SwingUnit, TRIPLET};
use crate::drums::Piece;
use crate::pattern::Pattern;
use std::fmt;
use std::fmt::Write as _;

/// What is wrong with a grid, and where.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GridError {
    pub file: String,
    pub groove: String,
    /// Counted from 1.
    pub line: usize,
    pub what: String,
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{} (groove {}): {}",
            self.file, self.line, self.groove, self.what
        )
    }
}

impl std::error::Error for GridError {}

/// The two-letter names lanes go by.
pub const CODES: &[(&str, Piece)] = &[
    ("BD", Piece::Kick),
    ("BA", Piece::KickAlt),
    ("SN", Piece::Snare),
    ("SE", Piece::SnareAlt),
    ("SS", Piece::SideStick),
    ("CP", Piece::Clap),
    ("CH", Piece::HatClosed),
    ("PH", Piece::HatPedal),
    ("OH", Piece::HatOpen),
    ("RD", Piece::Ride),
    ("R2", Piece::RideAlt),
    ("RB", Piece::RideBell),
    ("CR", Piece::Crash),
    ("C2", Piece::CrashAlt),
    ("CN", Piece::China),
    ("SP", Piece::Splash),
    ("T1", Piece::TomHigh),
    ("T2", Piece::TomHighMid),
    ("T3", Piece::TomLowMid),
    ("T4", Piece::TomLow),
    ("T5", Piece::TomFloorHigh),
    ("T6", Piece::TomFloorLow),
    ("TB", Piece::Tambourine),
    ("CB", Piece::Cowbell),
    ("VS", Piece::Vibraslap),
    ("HB", Piece::BongoHigh),
    ("LB", Piece::BongoLow),
    ("MC", Piece::CongaMute),
    ("HC", Piece::CongaHigh),
    ("LC", Piece::CongaLow),
    ("TH", Piece::TimbaleHigh),
    ("TL", Piece::TimbaleLow),
    ("HA", Piece::AgogoHigh),
    ("LA", Piece::AgogoLow),
    ("CA", Piece::Cabasa),
    ("MA", Piece::Maracas),
    ("WS", Piece::WhistleShort),
    ("WL", Piece::WhistleLong),
    ("GS", Piece::GuiroShort),
    ("GL", Piece::GuiroLong),
    ("CL", Piece::Claves),
    ("HW", Piece::WoodblockHigh),
    ("LW", Piece::WoodblockLow),
    ("CM", Piece::CuicaMute),
    ("CO", Piece::CuicaOpen),
    ("TM", Piece::TriangleMute),
    ("TO", Piece::TriangleOpen),
    ("SH", Piece::Shaker),
];

const ACCENT: f32 = 0.95;
const NORMAL: f32 = 0.75;
const SOFT: f32 = 0.55;
const GHOST: f32 = 0.28;
const GRACE: f32 = 0.35;

/// How far ahead of the beat a grace note falls: about 25 ms at 110 bpm.
const GRACE_LEAD: i64 = 90;

/// A drum rings for as long as it likes, so a note's length is only what it
/// looks like in an editor: the step it is on, and no more than this.
const LONGEST: i64 = 480;

fn part_kind(word: &str) -> Option<PartKind> {
    Some(match word {
        "intro" => PartKind::Intro,
        "main" => PartKind::Main,
        "var" => PartKind::Variation,
        "fill" => PartKind::Fill,
        "break" => PartKind::Break,
        "bridge" => PartKind::Bridge,
        "build" => PartKind::Build,
        "outro" => PartKind::Outro,
        _ => return None,
    })
}

/// One drum's bars, until it is known how many the part has.
#[derive(Clone)]
struct Lane {
    piece: Piece,
    swing: Option<u8>,
    nudge: i16,
    bars: Vec<Vec<(i64, i64, f32)>>,
    line: usize,
}

struct DraftPart {
    kind: PartKind,
    name: String,
    lanes: Vec<Lane>,
    line: usize,
}

struct Draft {
    shared: bool,
    groove: Groove,
    /// Whether the file said how it swings; if not, [`infer_unit`] decides.
    swing_said: bool,
    parts: Vec<DraftPart>,
    line: usize,
}

/// Reads a file of grooves. `file` is only for the error.
pub fn parse(file: &str, text: &str) -> Result<Vec<Groove>, GridError> {
    let mut done: Vec<(bool, Groove)> = Vec::new();
    let mut now: Option<Draft> = None;
    let fail = |groove: &str, line: usize, what: String| GridError {
        file: file.into(),
        groove: if groove.is_empty() { "-" } else { groove }.into(),
        line,
        what,
    };
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let body = raw.split('#').next().unwrap_or("").trim();
        if body.is_empty() {
            continue;
        }
        let (word, rest) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let rest = rest.trim();
        if word == "groove" || word == "shared" {
            if let Some(d) = now.take() {
                let id = d.groove.id.clone();
                done.push(finish(d).map_err(|(l, w)| fail(&id, l, w))?);
            }
            let (id, name) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if id.is_empty() || done.iter().any(|(_, g)| g.id == id) {
                return Err(fail(id, line, "an id, and one not used yet".into()));
            }
            now = Some(Draft {
                shared: word == "shared",
                groove: Groove {
                    id: id.into(),
                    name: unquote(name).unwrap_or(id).into(),
                    genre: String::new(),
                    tags: vec![],
                    tempo: (90, 130),
                    meter: (4, 4),
                    swing: Swing::STRAIGHT,
                    parts: vec![],
                },
                swing_said: false,
                parts: vec![],
                line,
            });
            continue;
        }
        let Some(draft) = now.as_mut() else {
            return Err(fail("", line, format!("\"{word}\" before any groove")));
        };
        let id = draft.groove.id.clone();
        if word == "use" {
            let Some((_, from)) = done.iter().find(|(_, g)| g.id == rest) else {
                return Err(fail(&id, line, format!("nothing called {rest} above")));
            };
            if from.meter != draft.groove.meter {
                return Err(fail(&id, line, format!("{rest} is in another meter")));
            }
            draft.groove.parts.extend(from.parts.iter().cloned());
            continue;
        }
        read_line(draft, word, rest, body, line).map_err(|w| fail(&id, line, w))?;
    }
    if let Some(d) = now.take() {
        let id = d.groove.id.clone();
        done.push(finish(d).map_err(|(l, w)| fail(&id, l, w))?);
    }
    Ok(done
        .into_iter()
        .filter(|(shared, _)| !shared)
        .map(|(_, g)| g)
        .collect())
}

fn unquote(text: &str) -> Option<&str> {
    let text = text.trim();
    text.strip_prefix('"')?.strip_suffix('"')
}

fn read_line(
    draft: &mut Draft,
    word: &str,
    rest: &str,
    body: &str,
    line: usize,
) -> Result<(), String> {
    let g = &mut draft.groove;
    if body.contains('|') {
        let part = draft.parts.last_mut().ok_or("a lane before any part")?;
        let lane = read_lane(body, g.meter, line)?;
        if part
            .lanes
            .iter()
            .any(|l| l.piece == lane.piece && l.line >= part.line)
        {
            return Err(format!("{} twice in one part", lane.piece.name()));
        }
        part.lanes.retain(|l| l.piece != lane.piece);
        part.lanes.push(lane);
        return Ok(());
    }
    if let Some(kind) = part_kind(word) {
        let (name, from) = match rest.rsplit_once(':') {
            Some((n, f)) => (n.trim(), Some(f.trim())),
            None => (rest, None),
        };
        let lanes = match from {
            None => vec![],
            Some(from) => {
                let kind = part_kind(from).ok_or(format!("no part is called {from}"))?;
                let found = draft.parts.iter().rev().find(|p| p.kind == kind);
                found.ok_or(format!("no {from} above"))?.lanes.clone()
            }
        };
        if !name.is_empty() && unquote(name).is_none() {
            return Err(format!("{name} should be in quotes"));
        }
        draft.parts.push(DraftPart {
            kind,
            name: unquote(name).unwrap_or(kind.name()).into(),
            lanes,
            line,
        });
        return Ok(());
    }
    let numbers = || -> Result<Vec<f32>, String> {
        rest.split_whitespace()
            .map(|n| n.parse().map_err(|_| format!("{n} is not a number")))
            .collect()
    };
    match word {
        "genre" => g.genre = rest.into(),
        "tags" => g.tags = rest.split_whitespace().map(String::from).collect(),
        "tempo" => match numbers()?[..] {
            [lo, hi] if lo > 20.0 && hi >= lo => g.tempo = (lo as u16, hi as u16),
            _ => return Err("tempo wants a lowest and a highest".into()),
        },
        "meter" => {
            let (n, d) = rest.split_once('/').ok_or("meter wants 4/4")?;
            let (n, d) = (n.parse::<u8>(), d.parse::<u8>());
            match (n, d) {
                (Ok(n), Ok(d)) if n > 0 && matches!(d, 2 | 4 | 8 | 16) => g.meter = (n, d),
                _ => return Err(format!("{rest} is not a meter")),
            }
        }
        "swing" => match numbers()?[..] {
            [unit, amount] if (50.0..=75.0).contains(&amount) => {
                let unit = match unit as i32 {
                    8 => SwingUnit::Eighth,
                    16 => SwingUnit::Sixteenth,
                    _ => return Err("swing eighths (8) or sixteenths (16)".into()),
                };
                g.swing = Swing {
                    unit,
                    written: 50.0,
                    amount,
                };
                draft.swing_said = true;
            }
            _ => return Err("swing wants 8 or 16, and 50 to 75".into()),
        },
        "shuffle" => {
            g.swing = Swing {
                unit: SwingUnit::Eighth,
                written: TRIPLET,
                amount: numbers()?.first().copied().unwrap_or(TRIPLET),
            };
            draft.swing_said = true;
        }
        _ => return Err(format!("\"{word}\" means nothing here")),
    }
    Ok(())
}

fn read_lane(body: &str, meter: (u8, u8), line: usize) -> Result<Lane, String> {
    let (head, grid) = body.split_once('|').ok_or("a lane needs bar lines")?;
    let mut words = head.split_whitespace();
    let code = words.next().ok_or("a lane needs a drum")?;
    let piece = CODES
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, p)| *p)
        .ok_or(format!("no drum is called {code}"))?;
    let (mut swing, mut nudge) = (None, 0);
    for w in words {
        if let Some(s) = w.strip_prefix('@') {
            let s: u8 = s.parse().map_err(|_| format!("{w} is not a swing"))?;
            swing = Some(s);
        } else {
            nudge = w.parse().map_err(|_| format!("{w} is not a nudge"))?;
        }
    }
    let grid = grid
        .strip_suffix('|')
        .ok_or("a lane ends with a bar line")?;
    let bar_len = Pattern::bar(meter).0;
    let mut bars: Vec<Vec<(i64, i64, f32)>> = Vec::new();
    let mut steps: Vec<char> = Vec::with_capacity(48);
    for (n, text) in grid.split('|').enumerate() {
        steps.clear();
        steps.extend(text.chars().filter(|c| !c.is_whitespace()));
        if steps[..] == ['%'] {
            let again = bars.last().ok_or("% has no bar before it")?.clone();
            bars.push(again);
            continue;
        }
        bars.push(vec![]);
        if steps[..] == ['-'] || steps[..] == ['.'] {
            continue;
        }
        if !divides(meter, steps.len() as i64) {
            return Err(format!(
                "bar {} of {code} has {} steps, which does not fit {}/{}",
                n + 1,
                steps.len(),
                meter.0,
                meter.1
            ));
        }
        let step = bar_len / steps.len() as i64;
        for (i, &c) in steps.iter().enumerate() {
            let at = i as i64 * step;
            let len = step.min(LONGEST);
            match c {
                '-' | '.' => {}
                '=' => {
                    let last = bars.iter_mut().rev().find_map(|b| b.last_mut());
                    let last = last.ok_or("= has nothing to hold")?;
                    last.1 += step;
                }
                'X' | 'x' | 'o' | 'g' => {
                    let v = match c {
                        'X' => ACCENT,
                        'x' => NORMAL,
                        'o' => SOFT,
                        _ => GHOST,
                    };
                    bars[n].push((at, len, v));
                }
                'F' | 'f' | 'd' => {
                    let graces = if c == 'd' { 2 } else { 1 };
                    if n == 0 && i == 0 {
                        return Err(format!("{c} at the very start has nowhere to lean from"));
                    }
                    for k in (1..=graces).rev() {
                        bars[n].push((at - k * GRACE_LEAD, GRACE_LEAD, GRACE));
                    }
                    bars[n].push((at, len, if c == 'F' { ACCENT } else { NORMAL }));
                }
                '2'..='8' | 'r' => {
                    let count = c.to_digit(10).unwrap_or(4) as i64;
                    let v = if c == 'r' { 0.45 } else { 0.62 };
                    for k in 0..count {
                        // The first stroke is the one that was aimed.
                        let v = if k == 0 { v + 0.08 } else { v };
                        bars[n].push((at + k * step / count, step / count, v));
                    }
                }
                _ => return Err(format!("{c} is not a stroke")),
            }
        }
    }
    Ok(Lane {
        piece,
        swing,
        nudge,
        bars,
        line,
    })
}

/// Whether a bar may have this many characters: a whole number to the beat, or
/// to the dotted beat in a compound meter, and not just any whole number.
fn divides(meter: (u8, u8), steps: i64) -> bool {
    let beats = if is_compound(meter) {
        meter.0 as i64 / 3
    } else {
        meter.0 as i64
    };
    steps % beats == 0
        && matches!(steps / beats, 1..=6 | 8 | 12)
        && Pattern::bar(meter).0 % steps == 0
}

fn finish(draft: Draft) -> Result<(bool, Groove), (usize, String)> {
    let Draft {
        shared,
        mut groove,
        swing_said,
        parts,
        line,
    } = draft;
    let bar = groove.bar();
    let mut own = Vec::new();
    for p in parts {
        let bars = p.lanes.iter().map(|l| l.bars.len()).max().unwrap_or(0);
        if bars == 0 {
            return Err((p.line, format!("{} has no lanes", p.name)));
        }
        let mut strokes = Vec::new();
        for lane in &p.lanes {
            let n = lane.bars.len();
            if !bars.is_multiple_of(n) {
                return Err((
                    lane.line.max(p.line),
                    format!("{n} bars do not go round in {bars}"),
                ));
            }
            for b in 0..bars {
                for &(at, len, velocity) in &lane.bars[b % n] {
                    strokes.push(Stroke {
                        at: at + b as i64 * bar,
                        len: len as i32,
                        piece: lane.piece,
                        velocity,
                        swing: lane.swing,
                        nudge: lane.nudge,
                    });
                }
            }
        }
        strokes.retain(|s| s.at >= 0);
        strokes.sort_by_key(|s| (s.at, s.piece));
        strokes.shrink_to_fit();
        own.push(Part {
            kind: p.kind,
            name: p.name,
            bars: bars as u32,
            strokes,
        });
    }
    // The groove's own parts come before the ones it shares.
    own.append(&mut groove.parts);
    own.shrink_to_fit();
    groove.parts = own;
    if is_compound(groove.meter) && !swing_said {
        groove.swing = Swing {
            unit: SwingUnit::Eighth,
            written: TRIPLET,
            amount: TRIPLET,
        };
    } else if !swing_said {
        groove.swing.unit = infer_unit(&groove);
    }
    if !shared {
        if groove.parts_of(PartKind::Main).next().is_none() {
            return Err((line, "a groove needs a main".into()));
        }
        if groove.genre.is_empty() {
            return Err((line, "a groove needs a genre".into()));
        }
    }
    Ok((shared, groove))
}

/// A groove that says nothing about swing is straight, but the dial still has
/// to know what it would move: the sixteenths if the main beat is built on
/// them, the eighths if it is not.
fn infer_unit(groove: &Groove) -> SwingUnit {
    let sixteenth = PPQN_4;
    let odd = groove
        .parts_of(PartKind::Main)
        .flat_map(|p| &p.strokes)
        .filter(|s| !s.is_ghost() && s.at.rem_euclid(2 * sixteenth) == sixteenth)
        .count();
    let bars: u32 = groove.parts_of(PartKind::Main).map(|p| p.bars).sum();
    if odd as u32 >= 2 * bars.max(1) || groove.meter.1 >= 8 {
        SwingUnit::Sixteenth
    } else {
        SwingUnit::Eighth
    }
}

const PPQN_4: i64 = applause_time::PPQN / 4;

/// A drum pattern as text, for a terminal, a test or a tooltip. Every note is
/// shown on the nearest step of the coarsest grid that keeps them apart, so a
/// swung pattern reads as it was written.
pub fn draw(pattern: &Pattern) -> String {
    let name = |pitch: u8| {
        let piece = Piece::from_gm(pitch);
        let code = piece.and_then(|p| CODES.iter().find(|(_, q)| *q == p));
        code.map_or(format!("{pitch:>3}"), |(c, _)| format!(" {c}"))
    };
    draw_with(pattern, name, |v| match v {
        v if v >= 0.86 => 'X',
        v if v >= 0.65 => 'x',
        v if v >= super::GHOST => 'o',
        _ => 'g',
    })
}

/// A bass line or chord part as text: one row per pitch, highest first, with
/// held notes drawn out.
pub fn draw_pitched(pattern: &Pattern) -> String {
    let name = |p: u8| {
        let pc = crate::theory::PitchClass::of(p).sharp_name();
        format!("{:>4}", format!("{pc}{}", p as i32 / 12 - 1))
    };
    draw_with(pattern, name, |v| if v >= 0.86 { 'X' } else { 'x' })
}

fn draw_with(
    pattern: &Pattern,
    name: impl Fn(u8) -> String,
    level: impl Fn(f32) -> char,
) -> String {
    let bar = Pattern::bar(pattern.meter).0;
    let beats = (bar / super::beat(pattern.meter)).max(1);
    // Straight sixteenths, triplets, then finer: whichever misses least, with
    // the finer ones handicapped so they are only used when needed.
    let grid = [4, 3, 6, 8, 12]
        .into_iter()
        .map(|n| {
            if pattern.meter.1 == 8 && beats == pattern.meter.0 as i64 {
                n / 2
            } else {
                n
            }
        })
        .filter(|n| *n > 0 && bar % (beats * n) == 0)
        .map(|n| bar / (beats * n))
        .min_by_key(|step| {
            let miss: i64 = pattern
                .notes
                .iter()
                .map(|n| {
                    let off = n.at.0.rem_euclid(*step);
                    off.min(step - off)
                })
                .sum();
            let fine = if *step < 480 { 480 / step } else { 0 };
            miss + 40 * pattern.notes.len() as i64 * fine
        })
        .unwrap_or(480);
    let steps = (pattern.len.0 + grid - 1) / grid;
    let mut pitches: Vec<u8> = pattern.notes.iter().map(|n| n.pitch).collect();
    pitches.sort_unstable_by(|a, b| b.cmp(a));
    pitches.dedup();
    let mut out = String::new();
    for p in pitches {
        let mut row = vec!['-'; steps as usize];
        for n in pattern.notes.iter().filter(|n| n.pitch == p) {
            let at = ((n.at.0 + grid / 2) / grid).min(steps - 1);
            let end = ((n.at.0 + n.len.0 + grid / 2) / grid).min(steps);
            row[at as usize] = level(n.velocity);
            for cell in &mut row[(at as usize + 1).min(steps as usize)..end.max(at + 1) as usize] {
                *cell = '=';
            }
        }
        let _ = write!(out, "{} |", name(p));
        for (i, c) in row.into_iter().enumerate() {
            if i > 0 && (i as i64 * grid) % bar == 0 {
                out.push('|');
            }
            out.push(c);
        }
        out.push_str("|\n");
    }
    out
}
