//! Where everything on the page is: which staves there are, how wide each bar
//! is, and the two ways between a time and a place on the screen.
//!
//! There are two ways to lay a score out. **Running** is one line of music
//! that scrolls against the same clock as the arrangement: a bar is as wide as
//! it is up there, unless its notes need more room, so from a moderate zoom on
//! the two agree bar for bar. **Pages** breaks it into lines as wide as the
//! window, one under another.
//!
//! What is kept between frames is each bar on show, measured and inked, and
//! how the song breaks into lines. Both are made again only for bars that came
//! out different ([`Score::bar`] hands back the same `Arc` if not), so a frame
//! costs what is on screen and an edit costs the bar it was in.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use applause_edit::score::engrave::{self, Around, HeadAt, Mark, Shaped};
use applause_edit::score::space::{self, Col};
use applause_edit::score::{Bar, Clef, NoteRef, Score, Want};
use applause_model::document::Document;
use applause_model::ids::TrackId;
use egui::Color32;

use crate::theme;

/// Half a notehead: from a column's left edge to its middle.
pub const HALF_HEAD: f32 = 0.59;
/// What the clef stands in from the start of a line, and what is left after
/// the signature.
const CLEF_IN: f32 = 0.7;
const CLEF_W: f32 = 3.5;

/// One staff of the score.
#[derive(Clone, Debug)]
pub struct Staff {
    pub track: TrackId,
    /// Which of its part's staves it is: 1 is the left hand's.
    pub index: usize,
    pub clef: Clef,
    /// Its top line, down from the top of the system, in staff spaces.
    pub y: f32,
}

/// The staves of one track.
#[derive(Clone, Debug)]
pub struct Group {
    pub track: TrackId,
    pub name: String,
    pub colour: Option<Color32>,
    pub staves: Range<usize>,
    /// The middle of the line of words under them, down from the top of the
    /// system, if there are any.
    pub words: Option<f32>,
    /// The middle of the line its dynamics are in: under its staff, or between its
    /// two.
    pub loud: Option<f32>,
    /// The tablature under those.
    pub tab: Option<Strings>,
}

/// The lines of a tablature, a string to each.
#[derive(Clone, Debug)]
pub struct Strings {
    /// The highest line, down from the top of the system, in staff spaces.
    pub y: f32,
    /// What each string is tuned to, the one by the thumb first, which is the
    /// lowest line.
    pub names: Vec<&'static str>,
    pub capo: u8,
}

/// From one line of a tablature to the next: room for a number on each.
const STRING_H: f32 = 1.5;
/// Half a number of two digits.
const WIDE: f32 = 1.1;

impl Strings {
    /// The line of a string, down from the top of the system.
    pub fn line(&self, string: usize) -> f32 {
        self.y + (self.names.len() - 1).saturating_sub(string) as f32 * STRING_H
    }

    pub fn bottom(&self) -> f32 {
        self.line(0)
    }
}

/// How tall a line of words is and how big its letters are, in staff spaces.
pub const WORDS_H: f32 = 2.0;
pub const LETTERS: f32 = 1.75;

/// How tall a line of dynamics is, in staff spaces.
pub const LOUD_H: f32 = 2.2;

/// What is written at one moment of a bar, for one track to sing or to play
/// by.
#[derive(Clone, PartialEq, Debug)]
pub struct Word {
    pub group: usize,
    /// From the start of the bar.
    pub at: i64,
    /// One syllable for a chord that has the same one on every note.
    pub text: String,
    pub notes: Vec<NoteRef>,
}

/// About how wide a word is, in staff spaces. The spacing has to know before
/// there is a font to ask, and a little out does no harm.
fn wide(text: &str) -> f32 {
    let each = text.chars().map(|c| match c {
        'i' | 'l' | 'j' | 'I' | '\'' | '.' | ',' | '!' | ':' | ';' | '|' => 0.27,
        'f' | 't' | 'r' | '-' | ' ' | '(' | ')' => 0.38,
        'm' | 'w' | 'M' | 'W' | '@' => 0.88,
        c if c.is_uppercase() => 0.68,
        _ => 0.56,
    });
    each.sum::<f32>() * LETTERS
}

/// The staves of a system, top to bottom.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub staves: Vec<Staff>,
    pub groups: Vec<Group>,
    /// In staff spaces, with what hangs below the last staff.
    pub height: f32,
}

impl Frame {
    /// `over` is the room wanted above the first staff, for what is written
    /// there.
    pub fn new(score: &mut Score, want: &[Want], doc: &Document, over: f32) -> Self {
        let mut f = Frame::default();
        let mut y = over;
        let mut hangs: Option<f32> = None;
        for w in want {
            // Read first, for what its signs need.
            let (loud, bows) = match score.part(w.track).is_some() {
                true => (score.signs(w.track)).map_or((false, false), |s| {
                    (!s.levels.is_empty() || !s.hairpins.is_empty(), !s.slurs.is_empty())
                }),
                false => (false, false),
            };
            let bow = if bows { 0.9 } else { 0.0 };
            let mut loud_at = None;
            let (Some(t), Some(part)) = (doc.track(w.track), score.part(w.track)) else {
                continue;
            };
            let from = f.staves.len();
            let numbers = if part.has_tuplets() { 1.0 } else { 0.0 };
            // The hands' stems stand well above a drum staff, and the feet's
            // hang well below it.
            let (hands, feet) = if part.is_drums() {
                (4.4, 3.4)
            } else {
                (2.3, 2.3)
            };
            for (index, clef) in part.clefs().iter().enumerate() {
                let (low, high) = part.range(index);
                // A stem, a beam or a tuplet's number above the highest note.
                let above = ((high - 8) as f32 * 0.5 + 2.0).max(hands) + numbers + bow;
                let below = ((-low) as f32 * 0.5 + 2.0).max(feet) + numbers + bow;
                y += match hangs {
                    None => above,
                    // Two hands stand nearer than two players.
                    Some(h) => (h + above).max(if index > 0 { 5.0 } else { 6.2 }),
                };
                f.staves.push(Staff {
                    track: w.track,
                    index,
                    clef: *clef,
                    y,
                });
                y += 4.0;
                hangs = Some(below);
                if loud && index == 0 {
                    loud_at = Some(y + below + LOUD_H * 0.5 - 0.6);
                    hangs = Some(below + LOUD_H - 0.6);
                }
            }
            let words = score.words(w.track).map(|_| {
                let below = hangs.get_or_insert(0.0);
                *below += WORDS_H;
                y + *below - WORDS_H * 0.5
            });
            let tab = score.neck(w.track).map(|neck| {
                // Clear of a stem down from the lowest note, or of the words, and
                // with room for the capo.
                let y = y + hangs.unwrap_or(0.0) + 2.2;
                let names = (0..neck.strings()).map(|s| neck.name(s)).collect();
                Strings { y, names, capo: neck.capo }
            });
            if let Some(tab) = &tab {
                y = tab.bottom();
                hangs = Some(1.2);
            }
            f.groups.push(Group {
                loud: loud_at,
                tab,
                words,
                track: w.track,
                name: t.name.clone(),
                colour: t.colour.map(theme::rgb),
                staves: from..f.staves.len(),
            });
        }
        f.height = y + hangs.unwrap_or(1.5);
        f
    }

    /// How far down a system a track reaches: the last line of its last staff,
    /// or of its tablature.
    pub fn foot(&self, g: &Group) -> f32 {
        match &g.tab {
            Some(tab) => tab.bottom(),
            None => self.staves[g.staves.end - 1].y + 4.0,
        }
    }

    /// Whether a place down a system is in a tablature, where there is nothing
    /// to write a note on.
    pub fn in_tab(&self, y: f32) -> bool {
        let tabs = self.groups.iter().filter_map(|g| g.tab.as_ref());
        tabs.into_iter().any(|t| (t.y - 1.0..t.bottom() + 1.0).contains(&y))
    }

    /// The staff nearest to a place down a system, in staff spaces.
    pub fn nearest(&self, y: f32) -> Option<usize> {
        let far = |s: &Staff| (s.y + 2.0 - y).abs();
        (0..self.staves.len())
            .min_by(|a, b| far(&self.staves[*a]).total_cmp(&far(&self.staves[*b])))
    }

    /// How wide the clefs and the key signature are at the start of a line.
    pub fn head(&self, fifths: i8) -> f32 {
        let key = (self.staves.iter())
            .map(|s| engrave::key_width(fifths, None, s.clef))
            .fold(0.0, f32::max);
        CLEF_IN + CLEF_W + key
    }

    /// The clef and key signature of one staff.
    pub fn signature(&self, staff: usize, fifths: i8) -> Vec<Mark> {
        let mut marks = Vec::new();
        let clef = self.staves[staff].clef;
        engrave::clef(clef, CLEF_IN, &mut marks);
        engrave::key(fifths, None, clef, CLEF_IN + CLEF_W, &mut marks);
        marks
    }
}

/// A bar with every staff's columns brought together.
#[derive(Debug)]
struct Measured {
    staves: Vec<Arc<Shaped>>,
    cols: Vec<Col>,
    words: Vec<Word>,
    /// A time signature, and a change of key, that stand in it.
    time: Option<(u8, u8)>,
    key: Option<(i8, i8)>,
    key_w: f32,
    lead: f32,
    /// What the double line at the end of the piece takes.
    tail: f32,
    /// How many bars of rest it stands for: 1 for a bar as any other.
    rests: usize,
}

/// How wide several bars of rest written as one are.
const REST_W: f32 = 13.0;

/// How wide a final bar line is, with the thin one before it.
const END_W: f32 = 0.8;

impl Measured {
    fn least(&self, opens: bool) -> f32 {
        let own = match self.rests {
            1 => space::least(&self.cols, self.lead(opens)).max(4.0),
            _ => self.lead(opens) + REST_W,
        };
        own + self.tail
    }

    /// What comes before its first note. A line that starts here has the new
    /// key in its own signature.
    fn lead(&self, opens: bool) -> f32 {
        self.lead - if opens { self.key_w } else { 0.0 }
    }

    /// Where its first note would stand, in from the bar line.
    fn first(&self, opens: bool) -> f32 {
        self.lead(opens) + space::PAD.0 + self.cols.first().map_or(0.0, |c| c.left)
    }
}

/// One staff's bar, ready to draw.
#[derive(Debug, Default)]
pub struct Inked {
    pub marks: Vec<Mark>,
    pub heads: Vec<HeadAt>,
}

/// A bar drawn to a width. Everything in it is in staff spaces from its left
/// bar line.
#[derive(Debug)]
pub struct Laid {
    made_of: Arc<Measured>,
    next: Option<f32>,
    pub w: f32,
    pub staves: Vec<Inked>,
    /// Times from the start of the bar, and where the middle of a note there
    /// is. In order of both, from 0 to the bar's end.
    knots: Vec<(i64, f32)>,
}

/// A bar where it stands on the screen.
#[derive(Clone, Debug)]
pub struct Placed {
    pub bar: usize,
    /// Its left bar line, in points from the left of the canvas.
    pub x: f32,
    pub laid: Arc<Laid>,
}

impl Placed {
    /// How many bars of rest it stands for, or 1.
    pub fn bars(&self) -> usize {
        self.laid.made_of.rests
    }
}

/// One line of music.
#[derive(Clone, Debug, Default)]
pub struct Line {
    /// The top of the system, in points from the top of the canvas.
    pub y: f32,
    /// Where the staves begin, with the clef, in points.
    pub x: f32,
    pub bars: Vec<Placed>,
}

impl Line {
    /// Where a time is, in points, if it is on this line.
    pub fn x_of(&self, at: i64, bars: &[Bar], sp: f32) -> Option<f32> {
        let p = (self.bars.iter()).find(|p| {
            let b = &bars[p.bar];
            (b.at..b.end()).contains(&at)
        })?;
        Some(p.x + p.laid.x_of(at - bars[p.bar].at) * sp)
    }

    /// The bar a place is in, or the nearest to it.
    pub fn bar_at(&self, x: f32) -> Option<&Placed> {
        let i = self.bars.partition_point(|p| p.x <= x);
        self.bars.get(i.max(1) - 1)
    }

    /// The time at a place, in points.
    pub fn tick_at(&self, x: f32, bars: &[Bar], sp: f32) -> Option<i64> {
        let p = self.bar_at(x)?;
        Some(bars[p.bar].at + p.laid.tick_at((x - p.x) / sp))
    }

    /// The right end of its last bar.
    pub fn end(&self, sp: f32) -> f32 {
        self.bars.last().map_or(self.x, |p| p.x + p.laid.w * sp)
    }
}

impl Laid {
    pub fn words(&self) -> &[Word] {
        &self.made_of.words
    }

    pub fn x_of(&self, at: i64) -> f32 {
        let i = self.knots.partition_point(|k| k.0 <= at).max(1);
        match (self.knots.get(i - 1), self.knots.get(i)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (at - a.0) as f32 / (b.0 - a.0).max(1) as f32,
            (Some(a), None) => a.1,
            _ => 0.0,
        }
    }

    pub fn tick_at(&self, x: f32) -> i64 {
        let i = self.knots.partition_point(|k| k.1 <= x).max(1);
        match (self.knots.get(i - 1), self.knots.get(i)) {
            (Some(a), Some(b)) => {
                let t = ((x - a.1) / (b.1 - a.1).max(0.01)).clamp(0.0, 1.0);
                a.0 + ((b.0 - a.0) as f32 * t) as i64
            }
            (Some(a), None) => (a.0 - 1).max(0),
            _ => 0,
        }
    }

    /// The time of the column of notes at `x`, if one is there.
    pub fn column_at(&self, x: f32) -> Option<i64> {
        (self.made_of.cols.iter().map(|c| c.at))
            .map(|at| (at, (self.x_of(at) - x).abs()))
            .filter(|(_, d)| *d < HALF_HEAD * 1.5)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(at, _)| at)
    }
}

/// Bars measured and inked, kept between frames.
#[derive(Default)]
pub struct Plan {
    /// The score these are of, and the staves they are on.
    shape: Vec<(TrackId, usize, Clef)>,
    measured: BTreeMap<usize, (u64, Arc<Measured>)>,
    laid: BTreeMap<(usize, bool), Arc<Laid>>,
    breaks: Breaks,
    /// How many bars have been inked: what a test counts.
    pub inked: usize,
    /// Where bars of rest in a row are written as one, as a player's part has
    /// them: how many, by the first of them. Empty for a score, which shows
    /// what the others are at meanwhile.
    rests: BTreeMap<usize, usize>,
}

#[derive(Default)]
struct Breaks {
    stamp: u64,
    room: f32,
    bars: usize,
    rough: Vec<f32>,
    lines: Vec<Range<usize>>,
}

impl Plan {
    /// Forget what was kept if the staves are not the ones it was of.
    pub fn on(&mut self, frame: &Frame) {
        let shape = || (frame.staves.iter()).map(|s| (s.track, s.index, s.clef));
        if !self.shape.iter().copied().eq(shape()) {
            self.shape = shape().collect();
            self.measured.clear();
            self.laid.clear();
            self.breaks = Breaks::default();
        }
    }

    /// Write bars of rest in a row as one from now on. What changes in the
    /// middle of them parts them: a marker, the tempo, the meter or the key.
    pub fn gather(&mut self, score: &mut Score, frame: &Frame, markers: &[i64]) {
        self.rests.clear();
        let mut first: Option<usize> = None;
        for i in 0..score.music() {
            let silent = frame.staves.iter().all(|s| {
                let b = score.bar(s.track, s.index, i);
                let mut items = b.written.voices.iter().flat_map(|v| &v.items);
                items.all(|n| n.heads.is_empty() && n.graces.is_empty())
            });
            let b = &score.bars()[i];
            let goes_on = first.is_some()
                && !b.new_metre
                && b.was.is_none()
                && score.bars()[i - 1].bpm == b.bpm
                && !markers.iter().any(|m| (b.at..b.end()).contains(m));
            match first.filter(|_| silent && goes_on) {
                Some(f) => *self.rests.entry(f).or_insert(1) += 1,
                None => first = silent.then_some(i),
            }
        }
    }

    /// Whether a bar is one of a row of rests, and not the one it is written at.
    fn within(&self, bar: usize) -> bool {
        let before = self.rests.range(..bar).next_back();
        before.is_some_and(|(at, n)| at + n > bar)
    }

    fn measure(&mut self, score: &mut Score, frame: &Frame, bar: usize) -> Arc<Measured> {
        let stamp = score.stamp();
        if let Some((of, m)) = self.measured.get(&bar) {
            if *of == stamp {
                return m.clone();
            }
        }
        let staves: Vec<Arc<Shaped>> = (frame.staves.iter())
            .map(|s| score.bar(s.track, s.index, bar))
            .collect();
        let mut cols = Vec::new();
        for s in &staves {
            space::merge(&mut cols, &s.cols);
        }
        let words = written(score, frame, &staves);
        for w in &words {
            let half = wide(&w.text) * 0.5;
            if let Some(c) = cols.iter_mut().find(|c| c.at == w.at) {
                c.left = c.left.max(half - HALF_HEAD);
                c.right = c.right.max(half + HALF_HEAD);
            }
        }
        // A number of two digits is wider than the note it is under.
        for g in frame.groups.iter().filter(|g| g.tab.is_some()) {
            let voices = (staves[g.staves.clone()].iter()).flat_map(|s| &s.written.voices);
            for item in voices.flat_map(|v| &v.items) {
                let mut heads = item.heads.iter().filter(|h| !h.tied_in);
                let wide = heads.any(|h| score.place(g.track, h.id).is_some_and(|p| p.fret > 9));
                if let Some(c) = cols.iter_mut().find(|c| wide && c.at == item.at) {
                    c.left = c.left.max(WIDE - HALF_HEAD);
                    c.right = c.right.max(WIDE + HALF_HEAD);
                }
            }
        }
        let b = &score.bars()[bar];
        let time = b.new_metre.then(|| (b.metre.numer, b.metre.denom));
        let key = b.was.map(|was| (b.fifths, was));
        let rests = self.rests.get(&bar).copied().unwrap_or(1);
        let tail = if bar + rests == score.music() { END_W } else { 0.0 };
        if let Some((of, m)) = self.measured.get_mut(&bar) {
            let same = m.time == time
                && m.key == key
                && m.tail == tail
                && m.rests == rests
                && m.words == words
                && m.cols == cols
                && (m.staves.iter().zip(&staves)).all(|(a, b)| Arc::ptr_eq(a, b));
            if same {
                *of = stamp;
                return m.clone();
            }
        }
        let key_w = key.map_or(0.0, |(to, was)| {
            let wide = |s: &Staff| engrave::key_width(to, Some(was), s.clef);
            0.4 + frame.staves.iter().map(wide).fold(0.0, f32::max)
        });
        let time_w = time.map_or(0.0, |(n, d)| 0.4 + engrave::time_width(n, d));
        let m = Arc::new(Measured {
            staves,
            cols,
            words,
            time,
            key,
            key_w,
            lead: key_w + time_w,
            tail,
            rests,
        });
        self.measured.insert(bar, (stamp, m.clone()));
        m
    }

    fn lay(
        &mut self,
        (bar, opens): (usize, bool),
        m: Arc<Measured>,
        frame: &Frame,
        len: i64,
        (w, next): (f32, Option<f32>),
        clock: bool,
    ) -> Arc<Laid> {
        if let Some(l) = self.laid.get(&(bar, opens)) {
            if Arc::ptr_eq(&l.made_of, &m) && l.w == w && l.next == next {
                return l.clone();
            }
        }
        self.inked += 1;
        let lead = m.lead(opens);
        let x = space::set(&m.cols, len, lead, w - m.tail, clock);
        let around = Around {
            width: w,
            lead,
            next,
            opens,
        };
        let mut own = Vec::new();
        let staves = (m.staves.iter().zip(&frame.staves))
            .map(|(s, staff)| {
                let mut i = Inked::default();
                let mut at = 0.4;
                if let Some((to, was)) = m.key.filter(|_| !opens) {
                    engrave::key(to, Some(was), staff.clef, at, &mut i.marks);
                    at = m.key_w + 0.4;
                }
                if let Some((n, d)) = m.time {
                    engrave::time(n, d, at, &mut i.marks);
                }
                if m.rests > 1 {
                    let over = staff.index == 0;
                    let (a, b) = (lead + 1.2, w - m.tail - 1.2);
                    engrave::long_rest(a, b, over.then_some(m.rests), &mut i.marks);
                    return i;
                }
                // The columns of the whole system that this staff has.
                own.clear();
                let mut k = 0;
                for c in &s.cols {
                    while m.cols[k].at < c.at {
                        k += 1;
                    }
                    own.push(x[k]);
                }
                engrave::ink(s, &own, around, &mut i.marks, &mut i.heads);
                i
            })
            .collect();
        let mut knots: Vec<(i64, f32)> = (m.cols.iter().zip(&x))
            .map(|(c, x)| (c.at, x + HALF_HEAD))
            .collect();
        if knots.first().is_none_or(|k| k.0 > 0) {
            knots.insert(0, (0, lead + space::PAD.0 + HALF_HEAD));
        }
        // The last note lasts until the first of the next bar.
        let end = next.map_or(w, |n| n + HALF_HEAD);
        knots.push((len, end.max(knots[knots.len() - 1].1 + 0.01)));
        let laid = Arc::new(Laid {
            made_of: m,
            next,
            w,
            staves,
            knots,
        });
        self.laid.insert((bar, opens), laid.clone());
        laid
    }

    /// Keep no more than a few screens of bars.
    fn forget(&mut self, shown: Range<usize>) {
        if self.laid.len() > shown.len() * 4 + 64 {
            let n = shown.len() + 8;
            let keep = shown.start.saturating_sub(n)..shown.end + n;
            self.laid.retain(|(b, _), _| keep.contains(b));
            self.measured.retain(|b, _| keep.contains(b));
        }
    }

    /// One endless line, from where `origin` is at the left edge to past
    /// `room` points. `clock` is how many points a tick is on the timeline.
    pub fn running(
        &mut self,
        score: &mut Score,
        frame: &Frame,
        origin: i64,
        clock: f64,
        room: f32,
        sp: f32,
    ) -> Line {
        let first = applause_edit::score::metre::bar_at(score.bars(), origin);
        let count = score.bars().len();
        let mut line = Line::default();
        if count == 0 || frame.staves.is_empty() {
            return line;
        }
        let wide = |m: &Measured, b: &Bar| {
            let w = (b.len as f64 * clock) as f32 / sp;
            w.max(m.least(false))
        };
        let mut m = self.measure(score, frame, first);
        let mut w = wide(&m, &score.bars()[first]);
        let b = &score.bars()[first];
        let mut x = -((origin - b.at) as f32 / b.len as f32) * w * sp;
        let mut bar = first;
        while x < room {
            let len = score.bars()[bar].len;
            let next = (bar + 1 < count).then(|| self.measure(score, frame, bar + 1));
            let reach = next.as_ref().map(|n| w + n.first(false));
            let laid = self.lay((bar, false), m, frame, len, (w, reach), true);
            line.bars.push(Placed { bar, x, laid });
            x += w * sp;
            let Some(n) = next else {
                break;
            };
            bar += 1;
            w = wide(&n, &score.bars()[bar]);
            m = n;
        }
        self.forget(first..bar + 1);
        line
    }

    /// Break the song into lines `room` staff spaces wide, its blank bars at
    /// the end left off but for those in `more`.
    pub fn lines(
        &mut self,
        score: &mut Score,
        frame: &Frame,
        room: f32,
        more: usize,
    ) -> &[Range<usize>] {
        let bars = (score.music() + more).clamp(1, score.bars().len().max(1));
        let b = &self.breaks;
        if b.stamp != score.stamp() || b.room != room || b.bars != bars {
            let mut rough = Vec::with_capacity(bars);
            let mut starts = Vec::new();
            let tracks: Vec<TrackId> = frame.groups.iter().map(|g| g.track).collect();
            let sung = sung(score, &tracks);
            for i in 0..bars.min(score.bars().len()) {
                starts.clear();
                for t in &tracks {
                    score.starts(*t, i, &mut starts);
                }
                starts.sort_unstable();
                starts.dedup();
                let b = &score.bars()[i];
                let key = b.was.map_or(0.0, |_| b.fifths.abs() as f32 + 1.0);
                let time = if b.new_metre { 2.5 } else { 0.0 };
                let words = sung.get(&i).copied().unwrap_or(0.0);
                let notes = match (self.within(i), self.rests.contains_key(&i)) {
                    (true, _) => 0.0,
                    (_, true) => REST_W,
                    _ => space::rough(&starts, b.len).max(words),
                };
                rough.push(notes + key + time);
            }
            let head = (score.bars().iter())
                .map(|b| frame.head(b.fifths))
                .fold(0.0, f32::max);
            self.breaks = Breaks {
                stamp: score.stamp(),
                room,
                bars,
                lines: space::lines(&rough, head, room),
                rough,
            };
        }
        &self.breaks.lines
    }

    /// Which of the lines a bar is on.
    pub fn line_of(&self, bar: usize) -> Option<usize> {
        self.breaks.lines.iter().position(|l| l.contains(&bar))
    }

    /// Lay out one of the lines [`lines`](Self::lines) broke the song into,
    /// its staves starting at `x` points and `room` staff spaces wide.
    pub fn line(
        &mut self,
        score: &mut Score,
        frame: &Frame,
        n: usize,
        (x, y): (f32, f32),
        sp: f32,
    ) -> Line {
        let Some(bars) = self.breaks.lines.get(n).cloned() else {
            return Line::default();
        };
        let last = n + 1 == self.breaks.lines.len();
        let mut line = Line {
            y,
            x,
            bars: Vec::with_capacity(bars.len()),
        };
        let head = frame.head(score.bars()[bars.start].fifths);
        let room = self.breaks.room - head;
        let shown: Vec<usize> = bars.clone().filter(|b| !self.within(*b)).collect();
        let measured: Vec<Arc<Measured>> = (shown.iter())
            .map(|b| self.measure(score, frame, *b))
            .collect();
        let least: Vec<f32> = (measured.iter().enumerate())
            .map(|(i, m)| m.least(i == 0))
            .collect();
        let rough: Vec<f32> = shown.iter().map(|b| self.breaks.rough[*b]).collect();
        let widths = share(&least, &rough, room, last);
        let mut at = x + head * sp;
        for (i, bar) in shown.into_iter().enumerate() {
            let w = widths[i];
            let next = measured.get(i + 1).map(|n| w + n.first(false));
            let len = score.bars()[bar].len;
            let key = (bar, i == 0);
            let laid = self.lay(key, measured[i].clone(), frame, len, (w, next), false);
            line.bars.push(Placed { bar, x: at, laid });
            at += w * sp;
        }
        self.forget(bars);
        line
    }
}

/// What is written on the notes of a bar, each track's in order of time.
fn written(score: &Score, frame: &Frame, staves: &[Arc<Shaped>]) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for (group, g) in frame.groups.iter().enumerate() {
        let Some(words) = score.words(g.track) else {
            continue;
        };
        let from = out.len();
        let voices = (staves[g.staves.clone()].iter()).flat_map(|s| &s.written.voices);
        for item in voices.flat_map(|v| &v.items) {
            // Not again where a note is tied over.
            let struck = item.heads.iter().filter(|h| !h.tied_in);
            for h in item.graces.iter().chain(struck) {
                let Some(text) = words.of.get(&h.id) else {
                    continue;
                };
                match out[from..].iter_mut().find(|w| w.at == item.at) {
                    Some(w) => {
                        w.notes.push(h.id);
                        if !w.text.split(' ').any(|t| t == text) && w.text != *text {
                            w.text = format!("{} {text}", w.text);
                        }
                    }
                    None => out.push(Word {
                        group,
                        at: item.at,
                        text: text.clone(),
                        notes: vec![h.id],
                    }),
                }
            }
        }
    }
    out
}

/// How much room the words of each bar that has any take, in the track that
/// needs the most.
fn sung(score: &Score, tracks: &[TrackId]) -> BTreeMap<usize, f32> {
    let mut out = BTreeMap::new();
    for words in tracks.iter().filter_map(|t| score.words(*t)) {
        let mut own: BTreeMap<usize, f32> = BTreeMap::new();
        let mut last = None;
        for (at, id) in &words.at {
            if last.replace(*at) != Some(*at) {
                let bar = applause_edit::score::metre::bar_at(score.bars(), at.0);
                *own.entry(bar).or_default() += wide(&words.of[id]) + 0.7;
            }
        }
        for (bar, w) in own {
            let most: &mut f32 = out.entry(bar).or_default();
            *most = most.max(w);
        }
    }
    out
}

/// Share a line out between its bars: each what it needs, and then what it
/// would like. A last line that would have to be stretched a lot is left
/// short.
fn share(least: &[f32], rough: &[f32], room: f32, last: bool) -> Vec<f32> {
    let want: Vec<f32> = least.iter().zip(rough).map(|(a, b)| a.max(*b)).collect();
    let total: f32 = want.iter().sum();
    if last && total < room * 0.75 {
        return want;
    }
    if total <= room {
        let k = room / total.max(0.01);
        return want.iter().map(|w| w * k).collect();
    }
    let need: f32 = least.iter().sum();
    if need >= room {
        let k = room / need.max(0.01);
        return least.iter().map(|w| w * k).collect();
    }
    let k = (room - need) / (total - need).max(0.01);
    (least.iter().zip(&want))
        .map(|(a, b)| a + (b - a) * k)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_filled_whatever_its_bars_would_like() {
        for (least, rough) in [
            (vec![5.0, 9.0, 4.0], vec![12.0, 12.0, 12.0]),
            (vec![20.0, 18.0, 15.0], vec![22.0, 22.0, 22.0]),
            (vec![12.0, 12.0, 12.0], vec![15.0, 20.0, 13.0]),
        ] {
            let w = share(&least, &rough, 45.0, false);
            assert!((w.iter().sum::<f32>() - 45.0).abs() < 0.01, "{w:?}");
        }
        let short = share(&[5.0], &[12.0], 45.0, true);
        assert_eq!(short, [12.0], "the last line is not pulled wide");
    }

    #[test]
    fn a_place_and_a_time_are_each_others_inverse() {
        let laid = Laid {
            made_of: Arc::new(Measured {
                staves: Vec::new(),
                cols: Vec::new(),
                words: Vec::new(),
                time: None,
                key: None,
                key_w: 0.0,
                lead: 0.0,
                tail: 0.0,
                rests: 1,
            }),
            next: None,
            w: 40.0,
            staves: Vec::new(),
            knots: vec![(0, 1.5), (960, 12.0), (1920, 14.0), (7680, 40.0)],
        };
        for at in [0, 500, 960, 1500, 1920, 5000, 7600] {
            assert!((laid.tick_at(laid.x_of(at)) - at).abs() <= 2, "{at}");
        }
        assert_eq!(laid.tick_at(-3.0), 0);
        assert!(laid.tick_at(90.0) < 7680, "never into the next bar");
    }
}
