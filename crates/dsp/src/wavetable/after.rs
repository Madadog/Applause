//! **After the oscillators**: which filter each goes to, the filters, and how
//! loud the note is.
//!
//! What has been made is one line for each side of each note of each
//! oscillator. Here those are added up for the first filter, for the second and
//! for what goes past both, and the filters are given eight channels at a time:
//! eight notes if left and right are the same, and four if they are not.

use super::filters::{self, Ask, Channel, Kind};
use super::kernel::{has, Desk, Stage, FILTER, MAKERS, TOGETHER};
use super::params::{FILTERS, PUSHERS};
use super::rows::{Line, Row, Rows, Slope, GROUP, LONGEST};
use super::voice::{Set, Voice};
use crate::parts::wide::Eight;

/// Room to work in.
pub struct Room {
    /// What goes into the first filter, the second and past them, for each side
    /// of each note.
    buses: [[[Line; 2]; TOGETHER]; 3],
    rows: Rows,
    push: Rows,
}

impl Room {
    pub fn new() -> Box<Self> {
        Box::new(Self {
            buses: [[[Line::default(); 2]; TOGETHER]; 3],
            rows: [Row::NONE; LONGEST],
            push: [Row::NONE; LONGEST],
        })
    }
}

/// The notes in the stage's seats from their oscillators to `sum`.
#[inline(always)]
pub fn work<E: Eight>(
    s: &mut Stage<'_>,
    desk: &Desk,
    room: &mut Room,
    voices: &mut [Voice],
    set: &Set,
    sum: &mut [Line; 2],
) {
    let sides = 1 + usize::from(s.common.wide);
    let (first, last) = (s.start / 8, s.n / 8);
    let there = set.filters.map(|f| f.kind != Kind::Off);
    let mut used = [false; 3];
    for (note, seat) in s.seats.iter().enumerate() {
        for (bus, used) in used.iter_mut().enumerate() {
            for side in 0..sides {
                let to = &mut room.buses[bus][note][side];
                let any = add_up::<E>(s, desk, (note, *seat as usize), 2 * bus + side, to);
                *used |= any;
            }
        }
    }
    // One after the other: what comes out of the first goes into the second as
    // well, as much of it as is wanted.
    let through = s
        .seats
        .iter()
        .any(|k| voices[*k as usize].series != [0.0; 2]);
    let second = through && (used[0] || there[0]);
    for f in 0..FILTERS {
        let used = used[f] || (f == 1 && second);
        if there[f] && used {
            a_filter::<E>(s, desk, room, voices, set, f, sides);
        }
        if there[f] && s.common.behind {
            behind::<E>(s, room, f, sides, used);
        }
        if f == 0 && second {
            for (note, seat) in s.seats.iter().enumerate() {
                let [a, b] = voices[*seat as usize].series;
                let by = Slope::<E>::new(a, b, s.start, s.n);
                let (one, two) = room.buses.split_at_mut(1);
                for side in 0..sides {
                    let (from, to) = (&mut one[0][note][side], &mut two[0][note][side]);
                    for k in first..last {
                        let x = from.get::<E>(k);
                        let part = x * by.at(k);
                        to.set(k, to.get::<E>(k) + part);
                        from.set(k, x - part);
                    }
                }
            }
        }
    }
    used[1] |= second;
    for (note, seat) in s.seats.iter().enumerate() {
        let out = voices[*seat as usize].out;
        for side in 0..sides {
            let by = Slope::<E>::new(out[0][side], out[1][side], s.start, s.n);
            for k in first..last {
                let mut all = E::all(0.0);
                for (bus, used) in room.buses.iter().zip(used) {
                    if used {
                        all = all + bus[note][side].get(k);
                    }
                }
                sum[side].set(k, sum[side].get::<E>(k) + all * by.at(k));
            }
        }
    }
}

/// What all the oscillators of a note put into `out`, one of the six; whether
/// that is anything.
#[inline(always)]
fn add_up<E: Eight>(
    s: &Stage<'_>,
    desk: &Desk,
    (note, place): (usize, usize),
    out: usize,
    to: &mut Line,
) -> bool {
    let mut any = false;
    for o in 0..MAKERS {
        if !has(s.common.heard, o) {
            continue;
        }
        let [from, till] = s.notes[place].parts[o].loud.map(|l| l[out]);
        if from == 0.0 && till == 0.0 {
            continue;
        }
        let by = Slope::<E>::new(from, till, s.start, s.n);
        let line = &desk.mixed[o][note][out % 2];
        for k in s.start / 8..s.n / 8 {
            let x = line.get::<E>(k) * by.at(k);
            to.set(k, if any { to.get::<E>(k) + x } else { x });
        }
        any = true;
    }
    if !any {
        to.0[s.start / 8 * 8..s.n].fill(0.0);
    }
    any
}

/// Eight lines side by side, or eight rows one after another.
#[inline(always)]
fn turn<E: Eight>(lines: [E; 8], rows: &mut [Row]) {
    for (row, x) in rows.iter_mut().zip(E::turned(lines)) {
        row.set(x);
    }
}

/// Every channel of filter `f` through it, eight at a time.
#[inline(always)]
fn a_filter<E: Eight>(
    s: &mut Stage<'_>,
    desk: &Desk,
    room: &mut Room,
    voices: &mut [Voice],
    set: &Set,
    f: usize,
    sides: usize,
) {
    let filter = &set.filters[f];
    let channels = s.seats.len() * sides;
    let at = |c: usize| (c / sides, c % sides);
    let (first, last) = (s.start / 8, s.n / 8);
    let mut c = 0;
    while c < channels {
        let count = (channels - c).min(GROUP);
        let mut asks = [Ask::default(); GROUP];
        let mut held = [Channel::default(); GROUP];
        for l in 0..count {
            let (note, side) = at(c + l);
            let v = &voices[s.seats[note] as usize];
            (asks[l], held[l]) = (v.asks[f][side], v.channels[f][side]);
        }
        for k in first..last {
            let mut lines = [E::all(0.0); 8];
            for (l, line) in lines.iter_mut().enumerate().take(count) {
                let (note, side) = at(c + l);
                *line = room.buses[f][note][side].get(k);
            }
            turn(lines, &mut room.rows[8 * k..8 * k + 8]);
        }
        let pushed = gather::<E>(s, desk, &mut room.push, f, (c, count), sides);
        filters::run::<E>(
            filter.kind,
            filter.paper.as_ref(),
            &asks,
            &mut held[..count],
            s.lines,
            &mut room.rows,
            pushed.then_some(&room.push),
            s.start,
            s.n,
        );
        for l in 0..count {
            let (note, side) = at(c + l);
            voices[s.seats[note] as usize].channels[f][side] = held[l];
        }
        for k in first..last {
            let rows = &room.rows[8 * k..8 * k + 8];
            let mut each = [E::all(0.0); 8];
            for (x, row) in each.iter_mut().zip(rows) {
                *x = row.get();
            }
            for (l, x) in E::turned(each).into_iter().enumerate().take(count) {
                let (note, side) = at(c + l);
                room.buses[f][note][side].set(k, x);
            }
        }
        c += count;
    }
}

/// By how many octaves the cutoffs of `count` channels from `c` on are pushed,
/// for each sample, and whether they are at all.
#[inline(always)]
fn gather<E: Eight>(
    s: &Stage<'_>,
    desk: &Desk,
    push: &mut Rows,
    f: usize,
    (c, count): (usize, usize),
    sides: usize,
) -> bool {
    let (first, last) = (s.start / 8, s.n / 8);
    let mut any = false;
    for by in 0..PUSHERS {
        let leads = |l: usize| {
            let seat = s.seats[(c + l) / sides] as usize;
            s.notes[seat].leads[f].map(|end| end[by])
        };
        if (0..count).all(|l| leads(l) == [0.0; 2]) {
            continue;
        }
        for k in first..last {
            let mut lines = [E::all(0.0); 8];
            for (l, x) in lines.iter_mut().enumerate().take(count) {
                let (note, side) = ((c + l) / sides, (c + l) % sides);
                let [a, b] = leads(l);
                let line = match by < MAKERS {
                    true => &desk.mixed[by][note][side],
                    false => &s.notes[s.seats[note] as usize].behind[by - FILTER],
                };
                *x = line.get::<E>(k) * Slope::<E>::new(a, b, s.start, s.n).at(k);
            }
            for (row, x) in push[8 * k..8 * k + 8].iter_mut().zip(E::turned(lines)) {
                let x = if any { row.get::<E>() + x } else { x };
                row.set(x);
            }
        }
        any = true;
    }
    any
}

/// Keep what a filter made for whatever it pushes in the next tick.
#[inline(always)]
fn behind<E: Eight>(s: &mut Stage<'_>, room: &Room, f: usize, sides: usize, used: bool) {
    for (note, seat) in s.seats.iter().enumerate() {
        let to = &mut s.notes[*seat as usize].behind[f];
        if !used {
            to.0.fill(0.0);
            continue;
        }
        for k in 0..s.n / 8 {
            if k < s.start / 8 {
                to.set(k, E::all(0.0));
                continue;
            }
            let mut x = room.buses[f][note][0].get::<E>(k);
            if sides == 2 {
                x = (x + room.buses[f][note][1].get(k)) * E::all(0.5);
            }
            to.set(k, x.within(-4.0, 4.0));
        }
    }
}
