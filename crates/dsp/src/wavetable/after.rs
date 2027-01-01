//! **After the oscillators**: which filter each goes to, the filters, and how
//! loud the note is.
//!
//! What has been made is one line for each side of each note of each
//! oscillator. Here those are added up for the first filter, for the second and
//! for what goes past both, and the filters are given eight channels at a time:
//! eight notes if left and right are the same, and four if they are not.

use super::filters::{self, Ask, Channel, Kind, PUSHED};
use super::kernel::{has, Desk, Stage, FILTER, MAKERS, TOGETHER};
use super::params::{FILTERS, PUSHERS};
use super::quick::{bent_rows, to, Push, Wire, LFO, NOBODY};
use super::rows::{Line, Row, Rows, Slope, GROUP, LONGEST};
use super::voice::{Set, Voice, LOUDNESS};
use crate::parts::wide::{exp2, Eight};

/// Room to work in.
pub struct Room {
    /// What goes into the first filter, the second and past them, for each side
    /// of each note.
    pub(super) buses: [[[Line; 2]; TOGETHER]; 3],
    rows: Rows,
    /// What pushes each of a filter's knobs.
    push: [Rows; PUSHED],
    /// How much louder than it was told to be something is that is pushed.
    pub(super) louder: Line,
}

impl Room {
    pub fn new() -> Box<Self> {
        Box::new(Self {
            buses: [[[Line::default(); 2]; TOGETHER]; 3],
            rows: [Row::NONE; LONGEST],
            push: [[Row::NONE; LONGEST]; PUSHED],
            louder: Line::default(),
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
        for o in (0..MAKERS).filter(|o| has(s.common.heard, *o)) {
            let wires = s.common.wires.to(to::LEVEL + o);
            if wires.is_empty() {
                continue;
            }
            let part = &s.notes[*seat as usize].parts[o];
            let level = Slope::<E>::new(part.level[0], part.level[1], s.start, s.n);
            for side in 0..sides {
                if !gather_one::<E>(s, desk, wires, (note, side), &mut room.louder) {
                    continue;
                }
                for k in first..last {
                    let level = level.at(k);
                    let to = (level + room.louder.get(k)).within(0.0, 1.0);
                    room.louder.set(k, to * to - level * level);
                }
                for (bus, used) in used.iter_mut().enumerate() {
                    let [from, till] = part.full.map(|l| l[2 * bus + side]);
                    if from == 0.0 && till == 0.0 {
                        continue;
                    }
                    let by = Slope::<E>::new(from, till, s.start, s.n);
                    let to = &mut room.buses[bus][note][side];
                    for k in first..last {
                        let x = desk.mixed[o][note][side].get::<E>(k);
                        let x = x * by.at(k) * room.louder.get(k);
                        to.set(k, to.get::<E>(k) + x);
                    }
                    *used = true;
                }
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
        if s.common.behind {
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
    let volume = s.common.wires.to(to::ALL);
    for (note, seat) in s.seats.iter().enumerate() {
        let out = voices[*seat as usize].out;
        for side in 0..sides {
            if !volume.is_empty()
                && gather_one::<E>(s, desk, volume, (note, side), &mut room.louder)
            {
                for (bus, _) in room.buses.iter_mut().zip(used).filter(|(_, used)| *used) {
                    for k in first..last {
                        let by = room.louder.get::<E>(k) * E::all(LOUDNESS);
                        let by = exp2(by.within(-20.0, 3.0));
                        bus[note][side].set(k, bus[note][side].get::<E>(k) * by);
                    }
                }
            }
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
    if s.common.follows != 0 {
        average::<E>(s, desk);
    }
}

/// What each of those comes to in this tick that moves something slower.
#[inline(always)]
pub(super) fn average<E: Eight>(s: &mut Stage<'_>, desk: &Desk) {
    let (first, last) = (s.start / 8, s.n / 8);
    let by = E::all(1.0 / (s.n - s.start) as f32);
    for from in (0..PUSHERS).filter(|k| has(s.common.follows, *k)) {
        let mut lines = [E::all(0.0); 8];
        for (note, sum) in lines.iter_mut().enumerate().take(s.seats.len()) {
            for k in first..last {
                *sum = *sum + line(s, desk, from as u8, (note, 0)).get(k);
            }
            *sum = *sum * by;
        }
        let across = E::turned(lines);
        let all = across.into_iter().fold(E::all(0.0), |all, x| all + x);
        for (mean, seat) in all.each().into_iter().zip(s.seats) {
            s.notes[*seat as usize].means[from] = mean;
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
pub(super) fn a_filter<E: Eight>(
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
        let push = std::array::from_fn(|k| has(pushed, k).then_some(&room.push[k]));
        filters::run::<E>(
            filter.kind,
            filter.paper.as_ref(),
            &asks,
            &mut held[..count],
            s.lines,
            &mut room.rows,
            push,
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

/// What `from` makes on one side of one note.
#[inline(always)]
fn line<'l>(s: &'l Stage<'_>, desk: &'l Desk, from: u8, (note, side): (usize, usize)) -> &'l Line {
    match usize::from(from) {
        by if by < MAKERS => &desk.mixed[by][note][side],
        by if by < LFO => &s.notes[s.seats[note] as usize].behind[by - FILTER],
        by => &desk.waves[by - LFO][note],
    }
}

/// The `k`th eight samples of what is at the other end of a wire, for one side of
/// one note.
#[inline(always)]
fn read<E: Eight>(
    s: &Stage<'_>,
    desk: &Desk,
    wire: &Wire,
    at: (usize, usize),
    k: usize,
) -> E {
    let mut x = line(s, desk, wire.from, at).get::<E>(k);
    if wire.bend != 1.0 {
        x = bent_rows(x, wire.bend);
    }
    if wire.and != NOBODY {
        x = x * line(s, desk, wire.and, at).get(k);
    }
    x
}

/// What some wires that all go to one side of one note come to, and whether there
/// is anything in any of them.
#[inline(always)]
pub(super) fn gather_one<E: Eight>(
    s: &Stage<'_>,
    desk: &Desk,
    wires: &[Wire],
    at: (usize, usize),
    to: &mut Line,
) -> bool {
    let mut any = false;
    for wire in wires {
        let [a, b] = s.notes[s.seats[at.0] as usize].far.of(wire.id);
        if a == 0.0 && b == 0.0 {
            continue;
        }
        let far = Slope::<E>::new(a, b, s.start, s.n);
        for k in s.start / 8..s.n / 8 {
            let x = read::<E>(s, desk, wire, at, k) * far.at(k);
            to.set(k, if any { to.get::<E>(k) + x } else { x });
        }
        any = true;
    }
    any
}

/// What pushes the knobs of filter `f`, for `count` channels from `c` on; which of
/// them there is anything for, a bit each.
#[inline(always)]
fn gather<E: Eight>(
    s: &Stage<'_>,
    desk: &Desk,
    push: &mut [Rows; PUSHED],
    f: usize,
    (c, count): (usize, usize),
    sides: usize,
) -> u8 {
    let mut used = 0;
    for wire in s.common.wires.to(to::FILTER + f) {
        let far = |l: usize| {
            let seat = s.seats[(c + l) / sides] as usize;
            s.notes[seat].far.of(wire.id)
        };
        if (0..count).all(|l| far(l) == [0.0; 2]) {
            continue;
        }
        let which = match wire.what {
            Push::Cutoff => filters::CUTOFF,
            Push::Resonance => filters::RESONANCE,
            Push::Drive => filters::DRIVE,
            Push::Character => filters::CHARACTER,
            Push::Mix => filters::MIX,
            _ => filters::LOUD,
        };
        let any = has(used, which);
        for k in s.start / 8..s.n / 8 {
            let mut lines = [E::all(0.0); 8];
            for (l, x) in lines.iter_mut().enumerate().take(count) {
                let [a, b] = far(l);
                let at = ((c + l) / sides, (c + l) % sides);
                let far = Slope::<E>::new(a, b, s.start, s.n);
                *x = read::<E>(s, desk, wire, at, k) * far.at(k);
            }
            let rows = &mut push[which][8 * k..8 * k + 8];
            for (row, x) in rows.iter_mut().zip(E::turned(lines)) {
                let x = if any { row.get::<E>() + x } else { x };
                row.set(x);
            }
        }
        used |= 1 << which;
    }
    used
}

/// Keep what a filter made for whatever it pushes in the next tick.
#[inline(always)]
pub(super) fn behind<E: Eight>(s: &mut Stage<'_>, room: &Room, f: usize, sides: usize, used: bool) {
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
