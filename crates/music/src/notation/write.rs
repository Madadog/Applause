//! One bar of one staff, written out: voices, values, rests, ties, beams and
//! accidentals. Still without a single coordinate: that is
//! [`engrave`](super::engrave)'s.

use std::ops::Range;
use std::sync::Arc;

use super::clef::Clef;
use super::kit::{self, KitMap, Shape};
use super::metre::{Metre, Value, WHOLE};
use super::read::{ReadNote, Tuplet};
use super::spell::{signed, Spelled};
use super::voice::{self, Span};
use super::NoteRef;

/// Everything that decides how a bar is written. Two that are equal are written
/// the same, which is what lets an edit cost one bar and not the song.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Contents {
    pub at: i64,
    pub len: i64,
    pub metre: Arc<Metre>,
    pub fifths: i8,
    pub clef: Clef,
    /// The notes sounding in it, in order.
    pub notes: Vec<ReadNote>,
    pub tuplets: Vec<Tuplet>,
    /// The letters the bar before bent, and how: what a reader still has in
    /// mind.
    pub before: Vec<(i16, i8)>,
}

/// An accidental in front of a note.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sign {
    pub alter: i8,
    /// Not needed by the rules, only by a reader who remembers the last bar.
    pub courtesy: bool,
}

/// One notehead.
#[derive(Clone, PartialEq, Debug)]
pub struct Head {
    pub id: NoteRef,
    pub pitch: u8,
    pub name: Spelled,
    /// 0 on the bottom line, 8 on the top one.
    pub pos: i16,
    pub shape: Shape,
    pub sign: Option<Sign>,
    pub tied_in: bool,
    pub tied_out: bool,
    /// Where the head is, and the left of its accidental, from the column: the
    /// engraver's to fill in.
    pub dx: f32,
    pub sign_dx: f32,
}

/// A chord, a single note or a rest.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    /// From the start of the bar.
    pub at: i64,
    /// How long it takes, which in a tuplet is less than its value says.
    pub len: i64,
    pub value: Value,
    /// Lowest first; none is a rest.
    pub heads: Vec<Head>,
    /// Small notes before it, in the order played.
    pub graces: Vec<Head>,
    pub down: bool,
    pub short: bool,
    pub accent: bool,
    /// A rest for the whole bar, whatever its length.
    pub whole_bar: bool,
    /// Counted but not drawn: a rest another voice already shows, or one
    /// nobody needs.
    pub hidden: bool,
    /// How far the whole chord stands to the right of its column, clear of the
    /// other voice.
    pub dx: f32,
}

impl Item {
    pub fn is_rest(&self) -> bool {
        self.heads.is_empty()
    }

    pub fn end(&self) -> i64 {
        self.at + self.len
    }
}

/// A run of items under one tuplet number.
#[derive(Clone, PartialEq, Debug)]
pub struct Bracket {
    pub items: Range<usize>,
    pub n: u8,
    pub m: u8,
    /// The beam already shows which notes it means.
    pub beamed: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Voice {
    pub items: Vec<Item>,
    /// Which runs of items share a beam.
    pub beams: Vec<Range<usize>>,
    pub brackets: Vec<Bracket>,
}

/// One bar of one staff. One voice, or the upper and then the lower.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Written {
    pub voices: Vec<Voice>,
}

impl Written {
    /// Whether nothing is played in it.
    pub fn is_empty(&self) -> bool {
        self.voices
            .iter()
            .all(|v| v.items.iter().all(Item::is_rest))
    }
}

pub(super) fn write(c: &Contents, kit: Option<&KitMap>) -> Written {
    let place = |n: &ReadNote| kit.map(|k| kit::place(k[n.pitch as usize & 127]));
    let mut spans: Vec<Span> = (c.notes.iter().enumerate())
        .filter(|(_, n)| !n.grace)
        .map(|(i, n)| Span {
            from: (n.at - c.at).max(0),
            to: (n.end - c.at).min(c.len),
            step: n.name.step,
            i: i as u32,
            under: place(n).is_some_and(|p| p.foot),
        })
        .filter(|s| s.to > s.from)
        .collect();
    spans.sort_by_key(|s| (s.from, -s.step));
    let two = match kit {
        Some(_) => {
            fill_to_the_beat(&mut spans, c);
            spans.iter().any(|s| s.under) && spans.iter().any(|s| !s.under)
        }
        None => voice::part(&mut spans),
    };
    let mut voices = Vec::with_capacity(2);
    for under in [false, true] {
        if under && !two {
            break;
        }
        let mine: Vec<Span> = spans
            .iter()
            .filter(|s| !two || s.under == under)
            .copied()
            .collect();
        voices.push(voice(&mine, c, kit, two.then_some(under)));
    }
    graces(&mut voices, c, kit);
    if let [upper, lower] = &mut voices[..] {
        share_rests(upper, lower, kit.is_some());
    }
    if kit.is_none() {
        signs(&mut voices, c);
    }
    Written { voices }
}

/// A drum is written up to the next one played by the same limbs, or to the end
/// of its beat: how long it rings is the drum's business.
fn fill_to_the_beat(spans: &mut [Span], c: &Contents) {
    for i in 0..spans.len() {
        let s = spans[i];
        let next = (spans[i + 1..].iter())
            .find(|t| t.under == s.under && t.from > s.from)
            .map_or(c.len, |t| t.from);
        let beat = c.metre.beat_at(s.from);
        spans[i].to = next.min(beat.at + beat.len).min(c.len);
    }
}

/// Write one voice: its chords where they are, and rests between.
fn voice(spans: &[Span], c: &Contents, kit: Option<&KitMap>, under: Option<bool>) -> Voice {
    let mut out = Voice::default();
    if spans.is_empty() {
        out.items.push(Item {
            len: c.len,
            whole_bar: true,
            ..rest(0, Value::WHOLE)
        });
        return out;
    }
    // Where each chord starts and ends in this voice: one length for all its
    // notes, and no further than the next.
    let mut chords: Vec<(i64, i64, Range<usize>)> = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        match chords.last_mut() {
            Some((from, to, r)) if *from == s.from => {
                *to = (*to).max(s.to);
                r.end = i + 1;
            }
            last => {
                if let Some((_, to, _)) = last {
                    *to = (*to).min(s.from);
                }
                chords.push((s.from, s.to, i..i + 1));
            }
        }
    }
    // A tuplet is this voice's only if something in it needs it: two against
    // three are two plain eighths.
    let tuplets: Vec<Tuplet> = (c.tuplets.iter())
        .map(|t| Tuplet {
            at: t.at - c.at,
            ..*t
        })
        .filter(|t| {
            let inside = |x: i64| x > t.at && x < t.at + t.len && (x - t.at) * 4 % t.len != 0;
            chords.iter().any(|(a, b, _)| inside(*a) || inside(*b))
        })
        .collect();

    let mut at = 0;
    for (from, to, r) in &chords {
        for p in pieces(c, &tuplets, at, *from, true) {
            out.items.push(p);
        }
        let parts = pieces(c, &tuplets, *from, *to, false);
        let last = parts.len().saturating_sub(1);
        for (k, mut item) in parts.into_iter().enumerate() {
            item.heads = (spans[r.clone()].iter())
                .map(|s| {
                    let n = &c.notes[s.i as usize];
                    let mut h = head(n, c.clef, kit);
                    h.tied_in = k > 0 || n.at < c.at;
                    h.tied_out = k < last || (n.end > c.at + c.len && *to == c.len);
                    h
                })
                .collect();
            item.heads.sort_by_key(|h| (h.pos, h.name.alter));
            item.short =
                k == 0 && last == 0 && spans[r.clone()].iter().all(|s| c.notes[s.i as usize].short);
            item.accent = k == 0
                && (spans[r.clone()].iter().map(|s| &c.notes[s.i as usize])).any(|n| n.accent && n.at >= c.at);
            out.items.push(item);
        }
        at = *to;
    }
    for p in pieces(c, &tuplets, at, c.len, true) {
        out.items.push(p);
    }
    out.beams = beams(&out.items, &c.metre);
    for t in &tuplets {
        let inside = |i: &Item| i.at >= t.at && i.at < t.at + t.len;
        let Some(first) = out.items.iter().position(inside) else {
            continue;
        };
        let n = out.items[first..].iter().take_while(|i| inside(i)).count();
        let items = first..first + n;
        // Six even notes are a sextuplet; anything else in six is two threes
        // written as one.
        let six = t.n == 3 && n == 6;
        out.brackets.push(Bracket {
            beamed: out.beams.contains(&items),
            items,
            n: if six { 6 } else { t.n },
            m: if six { 4 } else { t.m },
        });
    }
    stems(&mut out, under);
    out
}

fn rest(at: i64, value: Value) -> Item {
    Item {
        at,
        len: value.ticks(),
        value,
        heads: Vec::new(),
        graces: Vec::new(),
        down: false,
        short: false,
        accent: false,
        whole_bar: false,
        hidden: false,
        dx: 0.0,
    }
}

fn head(n: &ReadNote, clef: Clef, kit: Option<&KitMap>) -> Head {
    let place = kit.map(|k| kit::place(k[n.pitch as usize & 127]));
    Head {
        id: n.id,
        pitch: n.pitch,
        name: n.name,
        pos: place.map_or(clef.pos(n.name.step), |p| p.pos),
        shape: place.map_or(Shape::Round, |p| p.shape),
        sign: None,
        tied_in: false,
        tied_out: false,
        dx: 0.0,
        sign_dx: 0.0,
    }
}

/// `from..to` as empty items of the right values, cut where a tuplet begins or
/// ends.
fn pieces(c: &Contents, tuplets: &[Tuplet], from: i64, to: i64, rest_: bool) -> Vec<Item> {
    let mut out = Vec::new();
    let mut at = from;
    while at < to {
        let here = tuplets.iter().find(|t| t.at <= at && at < t.at + t.len);
        match here {
            Some(t) => {
                // A bar of its own, as long as its notes are written.
                let m = Metre::new(t.n, t.denom);
                let end = to.min(t.at + t.len);
                // To the nearest hundred-and-twenty-eighth, since a seventh of a
                // beat is not a whole number of ticks.
                const FINE: i64 = WHOLE / 128;
                let up = |x: i64| {
                    let scaled = (x - t.at) * m.len;
                    (scaled + t.len * FINE / 2).div_euclid(t.len * FINE) * FINE
                };
                let back = |a: i64| t.at + a * t.len / m.len;
                for (a, v) in m.split(up(at), up(end), rest_) {
                    out.push(Item {
                        at: back(a),
                        len: back(a + v.ticks()) - back(a),
                        ..rest(0, v)
                    });
                }
                at = end;
            }
            None => {
                let next = tuplets.iter().map(|t| t.at).find(|t| *t > at);
                let end = next.map_or(to, |t| t.min(to));
                out.extend((c.metre.split(at, end, rest_).into_iter()).map(|(a, v)| rest(a, v)));
                at = end;
            }
        }
    }
    out
}

/// Join what has tails, a beat at a time, and plain eighths over more: half of
/// 4/4, all of 3/4.
fn beams(items: &[Item], metre: &Metre) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut windows: Vec<(i64, i64)> = Vec::new();
    if metre.denom <= 4 {
        let wide = match metre.beats.len() {
            2 | 3 => metre.len,
            n if n % 2 == 0 => WHOLE / 2,
            _ => WHOLE / 4,
        };
        let plain = |from: i64| {
            let mut at = from;
            let inside = items.iter().filter(|i| i.at >= from && i.at < from + wide);
            for i in inside {
                if i.at != at || i.is_rest() || i.value != Value::plain(3) || i.len != WHOLE / 8 {
                    return false;
                }
                at = i.end();
            }
            at == from + wide
        };
        let mut at = 0;
        while at < metre.len {
            if plain(at) {
                windows.push((at, at + wide));
            } else {
                let beats = metre.beats.iter().map(|b| (b.at, b.at + b.len));
                windows.extend(beats.filter(|(a, _)| *a >= at && *a < at + wide));
            }
            at += wide;
        }
    } else {
        windows.extend(metre.beats.iter().map(|b| (b.at, b.at + b.len)));
    }
    let mut i = 0;
    for (from, to) in windows {
        while i < items.len() && items[i].at < from {
            i += 1;
        }
        let mut run = i;
        while i < items.len() && items[i].at < to {
            let item = &items[i];
            let joins = !item.is_rest() && item.value.tails() > 0 && item.end() <= to;
            if !joins {
                if i - run >= 2 {
                    out.push(run..i);
                }
                run = i + 1;
            }
            i += 1;
        }
        if i > run && i - run >= 2 {
            out.push(run..i);
        }
    }
    out
}

/// Away from the farther end of the chord, the same for everything on a beam,
/// and by voice where there are two.
fn stems(v: &mut Voice, under: Option<bool>) {
    let down = |items: &[Item]| {
        let pos = || items.iter().flat_map(|i| &i.heads).map(|h| h.pos);
        let (low, high) = (pos().min().unwrap_or(0), pos().max().unwrap_or(0));
        high - 4 >= 4 - low
    };
    for i in 0..v.items.len() {
        v.items[i].down = under.unwrap_or_else(|| down(&v.items[i..i + 1]));
    }
    for b in &v.beams {
        let d = under.unwrap_or_else(|| down(&v.items[b.clone()]));
        v.items[b.clone()].iter_mut().for_each(|i| i.down = d);
    }
}

/// Hang each grace note on what it leads to.
fn graces(voices: &mut [Voice], c: &Contents, kit: Option<&KitMap>) {
    for n in c.notes.iter().filter(|n| n.grace && n.at >= c.at) {
        let h = head(n, c.clef, kit);
        let lead = (voices.iter_mut().flat_map(|v| &mut v.items))
            .filter(|i| i.at == n.at - c.at && !i.is_rest())
            .min_by_key(|i| i.heads.iter().map(|g| (g.pos - h.pos).abs()).min());
        if let Some(item) = lead {
            item.graces.push(h);
        }
    }
}

/// Two voices that rest together rest once. And under somebody's hands, a
/// drummer's feet need no rests at all.
fn share_rests(upper: &mut Voice, lower: &mut Voice, drums: bool) {
    for r in lower.items.iter_mut().filter(|i| i.is_rest()) {
        let twin = (upper.items.iter()).any(|u| u.is_rest() && u.at == r.at && u.len == r.len);
        r.hidden = drums || twin;
    }
}

/// Put accidentals where the key and the bar so far do not already say it.
fn signs(voices: &mut [Voice], c: &Contents) {
    let mut heads: Vec<(i64, bool, &mut Head)> = Vec::new();
    for item in voices.iter_mut().flat_map(|v| &mut v.items) {
        let at = item.at;
        heads.extend(item.graces.iter_mut().map(|h| (at, false, h)));
        heads.extend(item.heads.iter_mut().map(|h| (at, true, h)));
    }
    heads.sort_by_key(|(at, main, _)| (*at, *main));
    let mut said: Vec<(i16, i8)> = Vec::new();
    for (_, _, h) in heads {
        if h.tied_in {
            continue;
        }
        let (step, alter) = (h.name.step, h.name.alter);
        let known = said.iter().rposition(|(s, _)| *s == step);
        let stands = known.map_or(signed(step, c.fifths), |i| said[i].1);
        let before = c.before.iter().find(|(s, _)| *s == step);
        if alter != stands {
            h.sign = Some(Sign {
                alter,
                courtesy: false,
            });
            said.push((step, alter));
        } else if known.is_none() && before.is_some_and(|(_, a)| *a != alter) {
            h.sign = Some(Sign {
                alter,
                courtesy: true,
            });
            said.push((step, alter));
        }
    }
}
