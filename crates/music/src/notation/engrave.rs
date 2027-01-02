//! From a written bar to ink: glyphs, lines and curves, in staff spaces.
//!
//! Two steps, because they change for different reasons. [`shape`] works out
//! what a chord looks like on its own: which heads stand aside for a second,
//! how its accidentals stack, how wide it is. That holds until a note is
//! edited. [`ink`] takes the shapes and the place of each column and draws
//! stems, beams and ties between them, which changes with every zoom.
//!
//! The origin is the bar's left edge on the top line; y runs down, so the
//! bottom line is at 4. Glyphs are named by their SMuFL code points, and the
//! numbers about them are the font's own (see `studio/assets`).

use super::clef::Clef;
use super::kit::Shape;
use super::metre::WHOLE;
use super::space::Col;
use super::spell::Spelled;
use super::write::{Head, Item, Sign, Voice, Written};
use super::NoteRef;

/// How thick things are, in staff spaces.
pub const STEM: f32 = 0.12;
pub const LEDGER: f32 = 0.16;
pub const BEAM: f32 = 0.5;
const BEAM_STEP: f32 = 0.75;
/// How far a ledger line shows on either side of its head.
const LEDGER_OVER: f32 = 0.35;
/// How long a stem is.
const STEM_LEN: f32 = 3.5;
/// How big a grace note is.
const SMALL: f32 = 0.65;
/// From one grace note to the next.
const GRACE_STEP: f32 = 1.35;

/// Who a mark belongs to, which is what decides its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Of {
    /// Stems, beams, rests, signatures.
    Music,
    Note(NoteRef),
    /// Helpful and not essential: a courtesy accidental.
    Aside(NoteRef),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ink {
    /// A glyph at its origin, `size` times as big as the staff would have it.
    Glyph {
        code: char,
        x: f32,
        y: f32,
        size: f32,
    },
    Line {
        a: [f32; 2],
        b: [f32; 2],
        w: f32,
    },
    /// A beam: between these left and right edges, this far down from them.
    Beam {
        a: [f32; 2],
        b: [f32; 2],
        h: f32,
    },
    /// A tie, bowed by `bow` (up if negative).
    Tie {
        a: [f32; 2],
        b: [f32; 2],
        bow: f32,
    },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub ink: Ink,
    pub of: Of,
}

/// Where a notehead came to be: what a click finds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct HeadAt {
    pub id: NoteRef,
    pub pitch: u8,
    pub name: Spelled,
    pub pos: i16,
    /// The middle of it.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// When it is written, from the start of the bar, and for how long.
    pub at: i64,
    pub len: i64,
    /// It only carries on a note from before.
    pub tied_in: bool,
}

/// A written bar with every chord's own shape worked out.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Shaped {
    pub written: Written,
    pub cols: Vec<Col>,
}

pub fn y_of(pos: i16) -> f32 {
    (8 - pos) as f32 * 0.5
}

fn head_glyph(shape: Shape, log: u8) -> (char, f32) {
    match (shape, log) {
        (Shape::Round, 0) => ('\u{E0A2}', 1.688),
        (Shape::Round, 1) => ('\u{E0A3}', 1.18),
        (Shape::Round, _) => ('\u{E0A4}', 1.18),
        (Shape::Cross, 0) => ('\u{E0A7}', 1.508),
        (Shape::Cross, 1) => ('\u{E0A8}', 1.336),
        (Shape::Cross, _) => ('\u{E0A9}', 1.16),
        (Shape::Ringed, _) => ('\u{E0B3}', 0.996),
        (Shape::Diamond, 0 | 1) => ('\u{E0D9}', 1.004),
        (Shape::Diamond, _) => ('\u{E0DB}', 1.0),
        (Shape::Triangle, 0 | 1) => ('\u{E0BD}', 1.172),
        (Shape::Triangle, _) => ('\u{E0BE}', 1.172),
    }
}

/// Where a stem leaves a head, up from its middle.
fn stem_from(shape: Shape) -> f32 {
    match shape {
        Shape::Round => 0.168,
        Shape::Cross => 0.44,
        _ => 0.0,
    }
}

/// An accidental: its glyph, how wide it is, and how far up and down it
/// reaches, in staff positions.
fn sign_glyph(alter: i8) -> (char, f32, f32, f32) {
    match alter {
        -2 => ('\u{E264}', 1.65, 3.5, 1.4),
        -1 => ('\u{E260}', 0.9, 3.5, 1.4),
        1 => ('\u{E262}', 1.0, 2.8, 2.8),
        2 => ('\u{E263}', 1.0, 1.0, 1.0),
        _ => ('\u{E261}', 0.67, 2.7, 2.7),
    }
}

const PAREN: f32 = 0.58;

fn sign_width(s: Sign) -> f32 {
    sign_glyph(s.alter).1 + if s.courtesy { PAREN * 2.0 } else { 0.0 }
}

fn rest_glyph(log: u8) -> (char, f32) {
    match log {
        0 => ('\u{E4E3}', 1.13),
        1 => ('\u{E4E4}', 1.13),
        2 => ('\u{E4E5}', 1.08),
        3 => ('\u{E4E6}', 1.0),
        4 => ('\u{E4E7}', 1.28),
        5 => ('\u{E4E8}', 1.45),
        _ => ('\u{E4E9}', 1.7),
    }
}

fn width(item: &Item) -> f32 {
    item.heads
        .iter()
        .map(|h| head_glyph(h.shape, item.value.log).1)
        .fold(0.0, f32::max)
}

/// Work out each chord's shape and what room it needs.
pub fn shape(mut written: Written) -> Shaped {
    let mut times: Vec<i64> = written
        .voices
        .iter()
        .flat_map(|v| &v.items)
        .filter(|i| !i.hidden && !i.whole_bar)
        .map(|i| i.at)
        .collect();
    times.sort_unstable();
    times.dedup();
    for item in written.voices.iter_mut().flat_map(|v| &mut v.items) {
        seconds(item);
    }
    let cols = times
        .into_iter()
        .map(|at| {
            aside(&mut written.voices, at);
            let flagged = written.voices.iter().any(|v| {
                let beamed = |i: usize| v.beams.iter().any(|b| b.contains(&i));
                (v.items.iter().enumerate())
                    .any(|(i, x)| x.at == at && x.value.tails() > 0 && !beamed(i))
            });
            let mut here: Vec<&mut Item> = (written.voices.iter_mut())
                .flat_map(|v| &mut v.items)
                .filter(|i| i.at == at && !i.hidden)
                .collect();
            let signs = stack(&mut here);
            let mut col = Col {
                at,
                left: signs,
                right: 0.0,
            };
            for item in &here {
                let (left, right) = reach(item, flagged && item.value.tails() > 0);
                col.left = col.left.max(left + signs);
                col.right = col.right.max(right);
            }
            col
        })
        .collect();
    Shaped { written, cols }
}

/// Two heads a step apart cannot both stand on the same side of a stem: every
/// other one goes to the far side.
fn seconds(item: &mut Item) {
    let w = width(item) - STEM;
    let n = item.heads.len();
    let order: Vec<usize> = match item.down {
        false => (0..n).collect(),
        true => (0..n).rev().collect(),
    };
    let mut last: Option<(i16, i8, bool)> = None;
    for i in order {
        let h = &mut item.heads[i];
        let touches = |(pos, alter, crossed): (i16, i8, bool)| {
            let near = (h.pos - pos).abs();
            !crossed && (near == 1 || (near == 0 && h.name.alter != alter))
        };
        let crossed = last.is_some_and(touches);
        h.dx = match (crossed, item.down) {
            (false, _) => 0.0,
            (true, false) => w,
            (true, true) => -w,
        };
        last = Some((h.pos, h.name.alter, crossed));
    }
}

/// Where two voices strike together, see that their heads do not collide: the
/// lower one steps to the right.
fn aside(voices: &mut [Voice], at: i64) {
    let [upper, lower] = voices else { return };
    let find = |v: &Voice| v.items.iter().position(|i| i.at == at && !i.is_rest());
    let (Some(u), Some(l)) = (find(upper), find(lower)) else {
        return;
    };
    let (up, down) = (&upper.items[u], &lower.items[l]);
    let least = up.heads.iter().map(|h| h.pos).min().unwrap_or(0);
    let most = down.heads.iter().map(|h| h.pos).max().unwrap_or(0);
    if least - most >= 2 {
        return;
    }
    // One head may be both voices', if it looks the same in both.
    let same = least == most
        && up.value.log.min(2) == down.value.log.min(2)
        && up.value.dots == down.value.dots
        && up.heads[0].name.alter == down.heads[down.heads.len() - 1].name.alter;
    if !same {
        lower.items[l].dx = width(up) + if least == most + 1 { -STEM } else { 0.15 };
    }
}

/// Stand a column's accidentals to the left of its heads, each as near as it
/// can be without touching another. Returns how far they reach.
fn stack(items: &mut [&mut Item]) -> f32 {
    let mut left = 0.0f32;
    let mut signs: Vec<(i16, Sign, &mut f32)> = Vec::new();
    for item in items.iter_mut() {
        let dx = item.dx;
        for h in &mut item.heads {
            left = left.max(-(h.dx + dx));
            if let Some(s) = h.sign {
                signs.push((h.pos, s, &mut h.sign_dx));
            }
        }
    }
    if signs.is_empty() {
        return left;
    }
    // Top, bottom, next from the top...: the outer ones nearest the chord.
    signs.sort_by_key(|(pos, ..)| -pos);
    let n = signs.len();
    let order = (0..n).map(|i| if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 });
    let mut rows: Vec<(f32, Vec<(f32, f32)>)> = Vec::new();
    let mut row_of = vec![0; n];
    for i in order {
        let (pos, sign, _) = &signs[i];
        let (_, _, up, down) = sign_glyph(sign.alter);
        let (low, high) = (*pos as f32 - down, *pos as f32 + up);
        let free = |row: &(f32, Vec<(f32, f32)>)| {
            row.1.iter().all(|(a, b)| high + 0.2 < *a || low - 0.2 > *b)
        };
        let r = rows.iter().position(free).unwrap_or(rows.len());
        if r == rows.len() {
            rows.push((0.0, Vec::new()));
        }
        rows[r].0 = rows[r].0.max(sign_width(*sign));
        rows[r].1.push((low, high));
        row_of[i] = r;
    }
    let mut at = left + 0.25;
    let edges: Vec<f32> = (rows.iter())
        .map(|(w, _)| {
            let edge = at;
            at += w + 0.15;
            edge
        })
        .collect();
    for (i, (_, sign, dx)) in signs.into_iter().enumerate() {
        *dx = -(edges[row_of[i]] + sign_width(sign));
    }
    at - 0.15
}

/// How far an item reaches to the left of its heads (its grace notes) and to
/// the right of its column.
fn reach(item: &Item, flagged: bool) -> (f32, f32) {
    let dots = item.value.dots as f32 * 0.6;
    if item.is_rest() {
        return (0.0, rest_glyph(item.value.log).1 + dots);
    }
    let heads = (item.heads.iter())
        .map(|h| h.dx + head_glyph(h.shape, item.value.log).1)
        .fold(0.0, f32::max);
    // A flag hangs to the right of its stem.
    let flag = match flagged && !item.down {
        true => width(item) + 0.95,
        false => 0.0,
    };
    let graces: f32 = (item.graces.iter())
        .map(|g| GRACE_STEP + g.sign.map_or(0.0, |s| sign_width(s) * SMALL + 0.1))
        .sum();
    let graces = if graces > 0.0 { graces + 0.3 } else { 0.0 };
    (graces, item.dx + (heads + dots).max(flag))
}

/// What is around the bar being drawn.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around {
    /// Where its right bar line is.
    pub width: f32,
    /// What comes before the first column: a change of clef or signature.
    pub lead: f32,
    /// Where the next bar's first column stands, if it is on the same line of
    /// music: how far a tie over the bar line has to reach.
    pub next: Option<f32>,
    /// This is the first bar of a line, so a tie into it comes from nowhere.
    pub opens: bool,
}

/// Draw one staff's bar. `x` is where each of its columns stands.
pub fn ink(s: &Shaped, x: &[f32], around: Around, marks: &mut Vec<Mark>, heads: &mut Vec<HeadAt>) {
    let place = |at: i64| {
        let i = s.cols.partition_point(|c| c.at < at);
        x.get(i).copied().unwrap_or(around.lead)
    };
    let voices = &s.written.voices;
    for (v, voice) in voices.iter().enumerate() {
        let two = (voices.len() == 2).then_some(v == 1);
        let mut pen = Pen { marks, heads };
        let mut beamed = vec![false; voice.items.len()];
        let mut tips = vec![0.0f32; voice.items.len()];
        for b in &voice.beams {
            beamed[b.clone()].iter_mut().for_each(|b| *b = true);
            pen.beam(&voice.items[b.clone()], &place, &mut tips[b.clone()]);
        }
        for (i, item) in voice.items.iter().enumerate() {
            if item.hidden {
                continue;
            }
            if item.is_rest() {
                let others = voices.get(1 - v.min(1)).filter(|_| two.is_some());
                let at = match item.whole_bar {
                    true => (around.lead + around.width) * 0.5 - 0.56,
                    false => place(item.at),
                };
                pen.rest(item, at, two, others);
                continue;
            }
            let at = place(item.at) + item.dx;
            if !beamed[i] {
                tips[i] = pen.stem(item, at);
            }
            pen.chord(item, at);
            pen.graces(item, at);
            if item.short {
                pen.staccato(item, at);
            }
            if item.accent {
                pen.accent(item, at);
            }
            let next = voice.items.get(i + 1).map(|n| place(n.at) + n.dx);
            let end = next.or(around.next).unwrap_or(around.width - 0.2);
            let lands = next.is_some() || around.next.is_some();
            pen.ties(item, at, end, lands, two);
            if i == 0 && around.opens {
                pen.ties_in(item, at, two);
            }
        }
        for b in &voice.brackets {
            pen.bracket(b, voice, &place, &tips);
        }
    }
}

struct Pen<'a> {
    marks: &'a mut Vec<Mark>,
    heads: &'a mut Vec<HeadAt>,
}

/// The highest and lowest heads' middles.
fn ends(item: &Item) -> (f32, f32) {
    let low = item.heads.first().map_or(4, |h| h.pos);
    let high = item.heads.last().map_or(4, |h| h.pos);
    (y_of(high), y_of(low))
}

/// Where a chord's stem is.
fn stem_x(item: &Item, at: f32) -> f32 {
    match item.down {
        true => at + STEM * 0.5,
        false => at + width(item) - STEM * 0.5,
    }
}

impl Pen<'_> {
    fn put(&mut self, ink: Ink, of: Of) {
        self.marks.push(Mark { ink, of });
    }

    fn glyph(&mut self, code: char, x: f32, y: f32, size: f32, of: Of) {
        self.put(Ink::Glyph { code, x, y, size }, of);
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], w: f32) {
        self.put(Ink::Line { a, b, w }, Of::Music);
    }

    /// Heads, ledger lines, accidentals and dots.
    fn chord(&mut self, item: &Item, at: f32) {
        let log = item.value.log;
        let (mut over, mut under) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
        let (mut top, mut bottom) = (8, 0);
        let mut right = 0.0f32;
        for h in &item.heads {
            let (_, w) = head_glyph(h.shape, log);
            let x = at + h.dx;
            right = right.max(x + w);
            if h.pos >= 10 {
                over = (over.0.min(x), over.1.max(x + w));
                top = top.max(h.pos);
            }
            if h.pos <= -2 {
                under = (under.0.min(x), under.1.max(x + w));
                bottom = bottom.min(h.pos);
            }
        }
        // A ledger line is as wide as the heads beyond it ask for, which is
        // the main column's unless a head steps aside out there.
        for (range, pos) in (10..=top).step_by(2).map(|p| (over, p)).chain(
            (bottom..=-2)
                .rev()
                .filter(|p| p % 2 == 0)
                .map(|p| (under, p)),
        ) {
            let y = y_of(pos);
            let (a, b) = (range.0 - LEDGER_OVER, range.1 + LEDGER_OVER);
            self.line([a, y], [b, y], LEDGER);
        }
        let mut dots: Vec<i16> = Vec::new();
        for h in &item.heads {
            let (code, w) = head_glyph(h.shape, log);
            let (x, y) = (at + h.dx, y_of(h.pos));
            let of = Of::Note(h.id);
            self.glyph(code, x, y, 1.0, of);
            self.heads.push(HeadAt {
                id: h.id,
                pitch: h.pitch,
                name: h.name,
                pos: h.pos,
                x: x + w * 0.5,
                y,
                w,
                at: item.at,
                len: item.len,
                tied_in: h.tied_in,
            });
            if let Some(s) = h.sign {
                self.sign(s, at - item.dx + h.sign_dx, y, 1.0, h.id);
            }
            if item.value.dots > 0 {
                // In a space, and each in its own.
                let mut pos = h.pos + (h.pos + 1) % 2;
                if dots.contains(&pos) {
                    pos -= 2;
                }
                dots.push(pos);
                for k in 0..item.value.dots {
                    let x = right + 0.3 + k as f32 * 0.6;
                    self.glyph('\u{E1E7}', x, y_of(pos), 1.0, of);
                }
            }
        }
    }

    fn sign(&mut self, s: Sign, x: f32, y: f32, size: f32, id: NoteRef) {
        let (code, w, ..) = sign_glyph(s.alter);
        match s.courtesy {
            false => self.glyph(code, x, y, size, Of::Note(id)),
            true => {
                let of = Of::Aside(id);
                self.glyph('\u{E26A}', x - 0.05, y, size, of);
                self.glyph(code, x + PAREN * size, y, size, of);
                self.glyph('\u{E26B}', x + (PAREN + w) * size, y, size, of);
            }
        }
    }

    /// The stem of a chord on no beam, with its flags. Returns where it ends.
    fn stem(&mut self, item: &Item, at: f32) -> f32 {
        let (high, low) = ends(item);
        if item.value.log == 0 {
            return if item.down { low } else { high };
        }
        let x = stem_x(item, at);
        let more = item.value.tails().saturating_sub(2) as f32 * BEAM_STEP;
        let from = |h: Option<&Head>| h.map_or(0.0, |h| stem_from(h.shape));
        // Long enough to reach the middle of the staff from outside it.
        let (root, tip) = match item.down {
            false => (
                low - from(item.heads.first()),
                (high - STEM_LEN - more).min(2.0),
            ),
            true => (
                high + from(item.heads.last()),
                (low + STEM_LEN + more).max(2.0),
            ),
        };
        self.line([x, root], [x, tip], STEM);
        let (up, down) = match item.value.tails() {
            0 => return tip,
            1 => ('\u{E240}', '\u{E241}'),
            2 => ('\u{E242}', '\u{E243}'),
            3 => ('\u{E244}', '\u{E245}'),
            _ => ('\u{E246}', '\u{E247}'),
        };
        let code = if item.down { down } else { up };
        // The longer flags hang from inside the stem's end.
        let lift = match (item.value.tails(), item.down) {
            (3, false) => 0.376,
            (4.., false) => 1.172,
            (3, true) => -0.448,
            (4.., true) => -1.244,
            _ => 0.0,
        };
        self.glyph(code, x - STEM * 0.5, tip + lift, 1.0, Of::Music);
        tip
    }

    /// A beam and the stems that hang from it. `tips` is told where each stem
    /// ends.
    fn beam(&mut self, items: &[Item], place: &dyn Fn(i64) -> f32, tips: &mut [f32]) {
        let down = items[0].down;
        // Work as if every stem went up: y mirrored for the other way.
        let side = if down { -1.0 } else { 1.0 };
        let xs: Vec<f32> = items
            .iter()
            .map(|i| stem_x(i, place(i.at) + i.dx))
            .collect();
        let outer: Vec<f32> = (items.iter())
            .map(|i| if down { -ends(i).1 } else { ends(i).0 })
            .collect();
        let n = items.len();
        let run = (xs[n - 1] - xs[0]).max(0.1);
        let rise = outer[n - 1] - outer[0];
        let inner = outer.iter().copied().fold(f32::MAX, f32::min);
        // As the notes go, but less; and level if one in the middle sticks out
        // past both ends.
        let slope = match inner < outer[0].min(outer[n - 1]) - 0.01 {
            true => 0.0,
            false => {
                let most = (run * 0.12).min(1.25);
                (rise * 0.5).clamp(-most, most) / run
            }
        };
        let tails = items.iter().map(|i| i.value.tails()).max().unwrap_or(1);
        let long = STEM_LEN - 0.25 + tails.saturating_sub(2) as f32 * BEAM_STEP;
        let middle = if down { -2.0 } else { 2.0 };
        let mut start = f32::MAX;
        for i in 0..n {
            let along = slope * (xs[i] - xs[0]);
            start = start.min(outer[i] - long - along).min(middle - along);
        }
        let y = |x: f32| start + slope * (x - xs[0]);
        for (i, item) in items.iter().enumerate() {
            let (high, low) = ends(item);
            let (root, shape) = match down {
                false => (low, item.heads.first()),
                true => (high, item.heads.last()),
            };
            let root = root - side * shape.map_or(0.0, |h| stem_from(h.shape));
            let tip = side * y(xs[i]);
            tips[i] = tip;
            self.line([xs[i], root], [xs[i], tip + side * 0.1], STEM);
        }
        let edge = STEM * 0.5;
        let mut bar = |a: f32, b: f32, level: u8| {
            let drop = level as f32 * BEAM_STEP;
            let at = |x: f32| [x, side * (y(x) + drop)];
            let (a, b) = (at(a - edge), at(b + edge));
            self.put(
                Ink::Beam {
                    a,
                    b,
                    h: side * BEAM,
                },
                Of::Music,
            );
        };
        bar(xs[0], xs[n - 1], 0);
        for level in 1..tails {
            let has = |i: usize| items[i].value.tails() > level;
            let mut i = 0;
            while i < n {
                if !has(i) {
                    i += 1;
                    continue;
                }
                let mut j = i;
                // From the third beam on, a gap at every eighth keeps count.
                while j + 1 < n && has(j + 1) && (level < 2 || items[j + 1].at % (WHOLE / 8) != 0) {
                    j += 1;
                }
                if j > i {
                    bar(xs[i], xs[j], level);
                } else {
                    // Alone: a stub, toward the note it makes a whole with.
                    let before = i > 0 && items[i - 1].value.dots > 0;
                    let after = i + 1 < n && items[i + 1].value.dots > 0;
                    let even = items[i].at % (items[i].len * 2) == 0;
                    let left = i == n - 1 || (i > 0 && (before || (!after && !even)));
                    match left {
                        true => bar(xs[i] - 1.1, xs[i], level),
                        false => bar(xs[i], xs[i] + 1.1, level),
                    }
                }
                i = j + 1;
            }
        }
    }

    fn rest(&mut self, item: &Item, at: f32, two: Option<bool>, other: Option<&Voice>) {
        let log = if item.whole_bar { 0 } else { item.value.log };
        let (code, w) = rest_glyph(log);
        let mut pos: i16 = if log == 0 { 6 } else { 4 };
        if let Some(under) = two {
            // Clear of what the other voice is doing meanwhile, if it is doing
            // anything.
            let near = (other.into_iter().flat_map(|v| &v.items))
                .filter(|i| i.at < item.end() && i.end() > item.at)
                .flat_map(|i| &i.heads)
                .map(|h| h.pos);
            let shift = match under {
                false => near.max().map(|p| (p + 4 - 4).max(4)),
                true => near.min().map(|p| (p - 4 - 4).min(-4)),
            };
            // By whole spaces, so that it keeps its place among the lines.
            pos += shift.map_or(0, |s| (s + s.rem_euclid(2)).clamp(-8, 8));
        }
        let y = y_of(pos);
        if log <= 1 && !(0..=8).contains(&pos) {
            // These hang from a line or sit on one, so they bring their own.
            self.line([at - 0.3, y], [at + w + 0.3, y], LEDGER);
        }
        self.glyph(code, at, y, 1.0, Of::Music);
        for k in 0..item.value.dots {
            let x = at + w + 0.25 + k as f32 * 0.6;
            self.glyph('\u{E1E7}', x, y - 0.5, 1.0, Of::Music);
        }
    }

    fn graces(&mut self, item: &Item, at: f32) {
        if item.graces.is_empty() {
            return;
        }
        let signs = (item.heads.iter()).map(|h| h.sign_dx).fold(0.0, f32::min);
        let mut x = at + signs - 0.25;
        let n = item.graces.len();
        for (i, g) in item.graces.iter().enumerate().rev() {
            x -= GRACE_STEP;
            let y = y_of(g.pos);
            let (code, w) = head_glyph(g.shape, 2);
            self.glyph(code, x, y, SMALL, Of::Note(g.id));
            self.heads.push(HeadAt {
                id: g.id,
                pitch: g.pitch,
                name: g.name,
                pos: g.pos,
                x: x + w * SMALL * 0.5,
                y,
                w: w * SMALL,
                at: item.at,
                len: 0,
                tied_in: false,
            });
            let stem = x + (w - STEM) * SMALL;
            let tip = y - STEM_LEN * SMALL;
            self.line([stem, y - 0.1], [stem, tip], STEM * 0.8);
            let code = if n == 1 { '\u{E240}' } else { '\u{E242}' };
            self.glyph(code, stem, tip, SMALL, Of::Music);
            if n == 1 {
                // The stroke that says it takes no time.
                self.line([stem - 0.5, tip + 1.3], [stem + 0.75, tip + 0.35], 0.1);
            }
            for pos in (10..=g.pos)
                .step_by(2)
                .chain((g.pos..=-2).filter(|p| p % 2 == 0))
            {
                let y = y_of(pos);
                self.line([x - 0.2, y], [x + w * SMALL + 0.2, y], LEDGER * 0.8);
            }
            if let Some(s) = g.sign {
                x -= sign_width(s) * SMALL + 0.1;
                self.sign(s, x, y, SMALL, g.id);
            }
            let _ = i;
        }
    }

    /// A dot over or under the chord, on the side its stem is not.
    fn staccato(&mut self, item: &Item, at: f32) {
        let pos = match item.down {
            true => item.heads.last().map_or(8, |h| h.pos) + 2,
            false => item.heads.first().map_or(0, |h| h.pos) - 2,
        };
        // Not on a line.
        let off = (0..=8).contains(&pos) && pos % 2 == 0;
        let pos = pos
            + if off {
                if item.down {
                    1
                } else {
                    -1
                }
            } else {
                0
            };
        let x = at + width(item) * 0.5 - 0.2;
        self.glyph('\u{E1E7}', x, y_of(pos), 0.95, Of::Music);
    }

    /// Outside the staff, on the side the stem is not, and past a dot that is there.
    fn accent(&mut self, item: &Item, at: f32) {
        let x = at + width(item) * 0.5 - 0.68;
        let dot = if item.short { 0.9 } else { 0.0 };
        let (high, low) = ends(item);
        let (code, y) = match item.down {
            true => ('\u{E4A0}', (high - 0.9 - dot).min(-0.5)),
            false => ('\u{E4A1}', (low + 0.9 + dot).max(4.5)),
        };
        self.glyph(code, x, y, 1.0, Of::Music);
    }

    /// Which way a tie bows: away from the stem, the outer ones of a chord
    /// outwards, and by voice where there are two.
    fn bow(item: &Item, i: usize, two: Option<bool>) -> f32 {
        let n = item.heads.len();
        match two {
            Some(false) => -1.0,
            Some(true) => 1.0,
            None if n == 1 => {
                if item.down {
                    -1.0
                } else {
                    1.0
                }
            }
            None => {
                if i * 2 >= n {
                    -1.0
                } else {
                    1.0
                }
            }
        }
    }

    /// Ties from this chord to where its notes go on. `lands` if there is a
    /// head there to meet.
    fn ties(&mut self, item: &Item, at: f32, end: f32, lands: bool, two: Option<bool>) {
        for (i, h) in item.heads.iter().enumerate().filter(|(_, h)| h.tied_out) {
            let side = Self::bow(item, i, two);
            let (_, w) = head_glyph(h.shape, item.value.log);
            let from = at + h.dx;
            // From the top of one head to the top of the next, or where they
            // are too near for that, from side to side.
            let (a, b, y) = match end - from - w > 1.6 && item.heads.len() == 1 {
                true => (
                    from + w * 0.65,
                    end + if lands { w * 0.35 } else { 0.0 },
                    0.72,
                ),
                false => (from + w + 0.1, end - if lands { 0.1 } else { 0.0 }, 0.3),
            };
            self.tie(h, a, b.max(a + 0.8), y, side);
        }
    }

    fn ties_in(&mut self, item: &Item, at: f32, two: Option<bool>) {
        for (i, h) in item.heads.iter().enumerate().filter(|(_, h)| h.tied_in) {
            let side = Self::bow(item, i, two);
            self.tie(h, at - 1.6, at - 0.1, 0.3, side);
        }
    }

    fn tie(&mut self, h: &Head, a: f32, b: f32, off: f32, side: f32) {
        let y = y_of(h.pos) + side * off;
        let bow = side * (0.35 + (b - a) * 0.05).min(1.1);
        self.put(
            Ink::Tie {
                a: [a, y],
                b: [b, y],
                bow,
            },
            Of::Music,
        );
    }

    /// The number over a tuplet, with a bracket unless a beam says as much.
    fn bracket(
        &mut self,
        b: &super::write::Bracket,
        voice: &Voice,
        place: &dyn Fn(i64) -> f32,
        tips: &[f32],
    ) {
        let items = &voice.items[b.items.clone()];
        let (Some(first), Some(last)) = (items.first(), items.last()) else {
            return;
        };
        let downs = items.iter().filter(|i| !i.is_rest() && i.down).count();
        let sounding = items.iter().filter(|i| !i.is_rest()).count();
        let down = downs * 2 > sounding;
        let side = if down { 1.0 } else { -1.0 };
        let mut edge = if down { 4.0f32 } else { 0.0 };
        for (item, tip) in items.iter().zip(&tips[b.items.clone()]) {
            if item.is_rest() {
                continue;
            }
            let (high, low) = ends(item);
            let far = match down {
                true => low.max(*tip) + 0.2,
                false => high.min(*tip) - 0.2,
            };
            edge = if down { edge.max(far) } else { edge.min(far) };
        }
        let w = |i: &Item| if i.is_rest() { 1.1 } else { width(i) };
        let (a, z) = (
            place(first.at) + first.dx,
            place(last.at) + last.dx + w(last),
        );
        let (code, wide) = (
            char::from_u32(0xE880 + b.n as u32).unwrap_or('\u{E883}'),
            1.2 * 0.85,
        );
        let mid = match b.beamed {
            // Over the beam's middle, which the stems are to one side of.
            true => (stem_x(first, a) + stem_x(last, place(last.at) + last.dx)) * 0.5,
            false => (a + z) * 0.5,
        };
        let line = edge + side * 0.75;
        // A digit stands on its baseline.
        let y = match b.beamed {
            true => edge + side * 0.35 + if down { 1.3 } else { 0.0 },
            false => line + 0.62,
        };
        self.glyph(code, mid - wide * 0.5, y, 0.85, Of::Music);
        if !b.beamed {
            let hook = line - side * 0.6;
            let gap = wide * 0.5 + 0.3;
            self.line([a, hook], [a, line], 0.12);
            self.line([a, line], [mid - gap, line], 0.12);
            self.line([mid + gap, line], [z, line], 0.12);
            self.line([z, line], [z, hook], 0.12);
        }
    }
}

// -- what stands at the start of a line ----------------------------------

/// Where a clef's sharps and flats go.
fn signature(clef: Clef, sharps: bool) -> [i16; 7] {
    const SHARPS: [i16; 7] = [8, 5, 9, 6, 3, 7, 4];
    const FLATS: [i16; 7] = [4, 7, 3, 6, 2, 5, 1];
    let (base, down) = match (clef, sharps) {
        // Up in the treble's places the first of them would be off the staff.
        (Clef::Tenor, true) => return [2, 6, 3, 7, 4, 8, 5],
        (Clef::Tenor, false) => (FLATS, -1),
        (_, true) => (SHARPS, 0),
        (_, false) => (FLATS, 0),
    };
    let down = match clef {
        Clef::Bass | Clef::BassLow => 2,
        Clef::Alto => 1,
        _ => down,
    };
    base.map(|p| p - down)
}

/// Draw a clef at `x`. Returns its width with the space after it.
pub fn clef(which: Clef, x: f32, marks: &mut Vec<Mark>) -> f32 {
    let (code, pos, w) = match which {
        Clef::Treble => ('\u{E050}', 2, 2.68),
        Clef::TrebleLow => ('\u{E052}', 2, 2.68),
        Clef::TrebleHigh => ('\u{E053}', 2, 2.68),
        Clef::Alto => ('\u{E05C}', 4, 2.8),
        Clef::Tenor => ('\u{E05C}', 6, 2.8),
        Clef::Bass => ('\u{E062}', 6, 2.74),
        Clef::BassLow => ('\u{E064}', 6, 2.74),
        Clef::Percussion => ('\u{E069}', 4, 1.53),
    };
    let mut pen = Pen {
        marks,
        heads: &mut Vec::new(),
    };
    pen.glyph(code, x, y_of(pos), 1.0, Of::Music);
    w + 0.6
}

/// How wide a key signature is, with naturals for what it takes away.
pub fn key_width(fifths: i8, was: Option<i8>, which: Clef) -> f32 {
    if which == Clef::Percussion {
        return 0.0;
    }
    let naturals = was.filter(|_| fifths == 0).map_or(0, |w| w.abs());
    let signs = fifths.abs() as f32 * if fifths > 0 { 1.0 } else { 0.9 };
    let w = signs + naturals as f32 * 0.75;
    if w > 0.0 {
        w + 0.6
    } else {
        0.0
    }
}

/// Draw a key signature at `x`.
pub fn key(fifths: i8, was: Option<i8>, which: Clef, x: f32, marks: &mut Vec<Mark>) -> f32 {
    let wide = key_width(fifths, was, which);
    if wide == 0.0 {
        return 0.0;
    }
    let mut pen = Pen {
        marks,
        heads: &mut Vec::new(),
    };
    let mut at = x;
    let mut row = |pen: &mut Pen, n: i8, alter: i8, step: f32| {
        for pos in signature(which, n > 0)
            .iter()
            .take(n.unsigned_abs() as usize)
        {
            pen.glyph(sign_glyph(alter).0, at, y_of(*pos), 1.0, Of::Music);
            at += step;
        }
    };
    if let Some(was) = was.filter(|_| fifths == 0) {
        row(&mut pen, was, 0, 0.75);
    }
    row(
        &mut pen,
        fifths,
        fifths.signum(),
        if fifths > 0 { 1.0 } else { 0.9 },
    );
    wide
}

/// How wide a time signature is.
pub fn time_width(numer: u8, denom: u8) -> f32 {
    let digits = numer.to_string().len().max(denom.to_string().len());
    digits as f32 * 1.75 + 0.7
}

/// How wide the digits of a time signature are.
const WIDE: [f32; 10] = [1.88, 1.34, 1.78, 1.68, 1.88, 1.61, 1.74, 1.76, 1.74, 1.74];

/// Draw several bars of rest as one: a thick line from `a` to `b` along the
/// middle of the staff, and over it, if `count` is wanted, how many they are.
pub fn long_rest(a: f32, b: f32, count: Option<usize>, marks: &mut Vec<Mark>) {
    let mut pen = Pen {
        marks,
        heads: &mut Vec::new(),
    };
    for x in [a, b] {
        pen.line([x, 1.0], [x, 3.0], 0.16);
    }
    pen.put(
        Ink::Beam {
            a: [a, 1.6],
            b: [b, 1.6],
            h: 0.8,
        },
        Of::Music,
    );
    let text = count.map_or(String::new(), |n| n.to_string());
    let digits = text.bytes().map(|b| (b - b'0') as usize);
    let wide: f32 = digits.clone().map(|d| WIDE[d]).sum();
    let mut at = (a + b - wide) * 0.5;
    for d in digits {
        let code = char::from_u32(0xE080 + d as u32).unwrap_or('\u{E080}');
        pen.glyph(code, at, -1.6, 1.0, Of::Music);
        at += WIDE[d];
    }
}

/// Draw a time signature at `x`.
pub fn time(numer: u8, denom: u8, x: f32, marks: &mut Vec<Mark>) -> f32 {
    let room = time_width(numer, denom) - 0.7;
    let mut pen = Pen {
        marks,
        heads: &mut Vec::new(),
    };
    for (n, y) in [(numer, 1.0), (denom, 3.0)] {
        let text = n.to_string();
        let digits = text.bytes().map(|b| (b - b'0') as usize);
        let wide: f32 = digits.clone().map(|d| WIDE[d]).sum();
        let mut at = x + (room - wide) * 0.5;
        for d in digits {
            let code = char::from_u32(0xE080 + d as u32).unwrap_or('\u{E080}');
            pen.glyph(code, at, y, 1.0, Of::Music);
            at += WIDE[d];
        }
    }
    room + 0.7
}
