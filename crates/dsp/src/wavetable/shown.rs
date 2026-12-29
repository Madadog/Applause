//! **What an oscillator looks like**, for whoever draws it: the frames of a
//! table, and one turn of whatever a module makes with its knobs where they are.
//! It is worked out the way the sound is, for one turn and without a pitch.

use std::sync::Arc;

use super::bent;
use super::board::{board, dest};
use super::own::waves::{centre, fit, from_harmonics, highest};
use super::own::{self, Own, LONG};
use super::params::{knob, moving_of, osc, Module, SLOTS, X};
use super::pluck;
use super::rows::index;
use super::table::basics;
use super::tables;
use super::warps::{self, Kind};
use crate::parts::bank::{Bank, Partials};
use crate::parts::wide::{Eight, Loops};
use crate::synth::fast::chance;

/// How many points of a turn are worked out.
pub const POINTS: usize = 128;

/// A table to look at: one that is there anyway, or somebody's own.
#[derive(Clone)]
pub enum Table {
    Built(&'static Bank),
    Own(Arc<own::Table>),
}

impl Table {
    /// The one oscillator `n` has, `v` being where its knob is.
    pub fn of(own: &Own, n: usize, v: f32) -> Self {
        match (tables::bank(tables::at(v)), &own.tables[n]) {
            (Some(bank), _) => Self::Built(bank),
            (None, Some(table)) => Self::Own(Arc::clone(table)),
            (None, None) => Self::Built(basics()),
        }
    }

    pub fn frames(&self) -> usize {
        match self {
            Self::Built(bank) => bank.frames(),
            Self::Own(table) => table.long,
        }
    }

    /// One frame, a turn of it in [`POINTS`].
    pub fn frame(&self, at: usize) -> Vec<f32> {
        match self {
            Self::Built(bank) => {
                let along = at as f32 / (bank.frames() - 1).max(1) as f32;
                let turn = |k: usize| bank.drawn(along, k as f32 / POINTS as f32);
                (0..POINTS).map(turn).collect()
            }
            Self::Own(table) => {
                let wave = table.wave(at);
                wave.iter().step_by(LONG / POINTS).copied().collect()
            }
        }
    }

    /// The wave `along` from the first frame to the last.
    fn wave(&self, along: f32) -> Vec<f32> {
        match self {
            Self::Built(bank) => {
                let turn = |k: usize| bank.drawn(along, k as f32 / LONG as f32);
                (0..LONG).map(turn).collect()
            }
            Self::Own(table) => {
                let place = along.clamp(0.0, 1.0) * (table.long - 1) as f32;
                let (first, part) = (place as usize, place.fract());
                let mut a = table.wave(first);
                if part > 0.001 {
                    let b = table.wave(first + 1);
                    a.iter_mut().zip(b).for_each(|(a, b)| *a += (b - *a) * part);
                }
                a
            }
        }
    }

    fn partials(&self, along: f32) -> Partials {
        let at = (along.clamp(0.0, 1.0) * (self.frames() - 1) as f32).round() as usize;
        match self {
            Self::Built(bank) => bank.partials(at).to_vec(),
            Self::Own(table) => table.frame(at),
        }
    }
}

/// Which of the knobs that move is the one a module's waves are shown one behind
/// another for, by its place among them.
pub fn front(m: Module) -> usize {
    match m {
        // The first is where its formant is, and it may have none.
        Module::Harmonics => 1,
        _ => 0,
    }
}

/// One turn of a module in [`POINTS`]. `x` is where the knobs that can be moved
/// are, in the order of [`super::params::moving_of`]; `at` where any other is.
pub fn turn(m: Module, x: &[f32; X], at: &dyn Fn(u32) -> f32, table: &Table) -> Vec<f32> {
    turn_in(POINTS, m, x, at, table)
}

/// How much lower many harmonics are drawn than they are, to stay in the picture.
const LOWER: f32 = 0.8;
/// How many waves there are in a table that is made of a module.
const BAKED: usize = 64;

/// A table of what oscillator `n` plays, the knobs being where `at` says: what
/// [`front`] makes of it from one end to the other, with the rest as they are, warps
/// included. And what to put which knobs at for that to be what is played, so that
/// there are two warps to be had again: whatever moved that knob goes through the
/// table. Nothing for one that is never the same twice.
pub fn baked(n: usize, at: &dyn Fn(u32) -> f32, own: &Own) -> Option<(own::Table, Sets)> {
    let own_at = |what: u32| at(osc(n, what));
    let m = Module::at(own_at(knob::MODULE));
    if matches!(m, Module::Noise | Module::Cloud) {
        return None;
    }
    let from = Table::of(own, n, own_at(knob::TABLE));
    let front = front(m);
    let mut x = [0.0; X];
    for (x, what) in x.iter_mut().zip(moving_of(m)) {
        *x = own_at(*what);
    }
    let stands = x[front];
    let long = match m {
        Module::Table => from.frames().clamp(1, own::FRAMES),
        _ => BAKED,
    };
    let mut waves: Vec<Vec<f32>> = Vec::with_capacity(long);
    for k in 0..long {
        x[front] = k as f32 / (long - 1).max(1) as f32;
        waves.push(turn_in(LONG, m, &x, &own_at, &from));
        centre(&mut waves[k]);
        if m == Module::Harmonics {
            waves[k].iter_mut().for_each(|y| *y /= LOWER);
        }
    }
    // A table goes no higher than one: the rest of it is for the level, which is
    // squared, and as far as that goes. A wave that is higher still is softer than it
    // was, and the others are not for its sake.
    let level = own_at(knob::LEVEL);
    let highest = waves.iter().map(|w| highest(w)).fold(1.0, f32::max);
    let most = highest.min(1.0 / (level * level).max(1e-3));
    let one = |mut wave: Vec<f32>| {
        wave.iter_mut().for_each(|y| *y /= most);
        fit(&mut wave);
        own::Wave::of(&wave)
    };
    let name = match (m, &from) {
        (Module::Table, Table::Own(table)) => table.name.clone(),
        (Module::Table, _) => tables::LIST[tables::at(own_at(knob::TABLE))].name.into(),
        _ => Module::NAMES[m as usize].into(),
    };
    let table = own::Table::new(&name, waves.into_iter().map(one).collect());
    let mut sets = vec![
        (osc(n, knob::MODULE), Module::Table as u8 as f32),
        (osc(n, knob::TABLE), tables::OWN as f32),
        (osc(n, knob::POSITION), stands.clamp(0.0, 1.0)),
    ];
    for what in [knob::WARP_A, knob::AMOUNT_A, knob::WARP_B, knob::AMOUNT_B] {
        sets.push((osc(n, what), 0.0));
    }
    if most > 1.0 {
        sets.push((osc(n, knob::LEVEL), (level * most.sqrt()).min(1.0)));
    }
    let (was, is) = (dest::own(n, m) + front, dest::own(n, Module::Table));
    for slot in 0..SLOTS as u32 {
        let to = board().dest(slot);
        if was != is && at(to) as usize == was {
            sets.push((to, is as f32));
        }
    }
    Some((table, sets))
}

/// What to put which knobs at.
pub type Sets = Vec<(u32, f32)>;

/// One turn of a module in so many points.
fn turn_in(
    points: usize,
    m: Module,
    x: &[f32; X],
    at: &dyn Fn(u32) -> f32,
    table: &Table,
) -> Vec<f32> {
    let round = |of: &dyn Fn(f32) -> f32| -> Vec<f32> {
        (0..points).map(|k| of(k as f32 / points as f32)).collect()
    };
    // Between one sample of a wave and the next.
    let read = |wave: &[f32], x: f32| {
        let at = x * LONG as f32;
        let (first, part) = (at as usize % LONG, at.fract());
        wave[first] + (wave[(first + 1) % LONG] - wave[first]) * part
    };
    match m {
        Module::Table => {
            let warps = [at(knob::WARP_A), at(knob::WARP_B)].map(Kind::at);
            let wave = match warps.iter().any(|w| w.spectral()) {
                true => {
                    let from = table.partials(x[0]);
                    let mut room = vec![[0.0; 2]; 1024];
                    let mut out = vec![[0.0; 2]; own::HARMONICS];
                    warps::both(warps, [x[1], x[2]], &from, &mut room, &mut out);
                    from_harmonics(&out)
                }
                false => table.wave(x[0]),
            };
            round(&|x_| warped(warps, [x[1], x[2]], x_, &|x| read(&wave, x)))
        }
        // As it is where the grains are from: it is never the same twice.
        Module::Cloud => {
            let wave = table.wave(x[0]);
            round(&|x| read(&wave, x))
        }
        Module::Analog => {
            let shape = x[0] * 3.0;
            let much = (shape - 2.0).clamp(0.0, 1.0);
            let bank = basics();
            let read =
                |x_: f32| bank.drawn(shape.min(2.0) * 0.5, x_) - much * bank.drawn(1.0, x_ + x[1]);
            let sync = if x[2] == 0.0 { Kind::Off } else { Kind::Sync };
            round(&|x_| warped([sync, Kind::Off], [x[2], 0.0], x_, &read))
        }
        Module::Stack => {
            let ratio = |c: u32, f: u32| at(c).max(0.5) + at(f);
            let one = ratio(knob::COARSE_1, knob::FINE_1);
            let two = ratio(knob::COARSE_2, knob::FINE_2);
            let turns = |a: f32| index(Loops::all(a)).each()[0];
            let (d1, d2, back) = (turns(x[0]), turns(x[1]), x[2] * x[2] * 0.5);
            let wiring = at(knob::WIRING) as u32;
            let sine = |x: f32| (std::f32::consts::TAU * x).sin();
            let mut last = 0.0;
            // Once round for what is fed back to be there.
            let mut one_turn = || {
                round_mut(points, &mut |x: f32| {
                    let y2 = sine(two * x + back * last);
                    last = y2;
                    let first = if wiring == 1 { 0.0 } else { y2 * d2 };
                    let second = if wiring == 0 { 0.0 } else { y2 * d2 };
                    sine(x + second + d1 * sine(one * x + first))
                })
            };
            one_turn();
            one_turn()
        }
        Module::Bent => round(&|x_| bent::drawn(at(knob::FIRST) as usize, x_, x[0], x[1])),
        Module::Harmonics => {
            let levels = super::harmonics::drawn(x);
            // Those that are no harmonics any more are drawn where they were at
            // the start of a note.
            let apart = x[3] + 1.0;
            round(&|x_| {
                let each = levels.iter().enumerate();
                let one = |(k, y): (usize, &f32)| {
                    y * (std::f32::consts::TAU * x_ * (1.0 + k as f32 * apart)).sin()
                };
                LOWER * each.map(one).sum::<f32>()
            })
        }
        Module::Noise => noise(at(knob::KIND) as u32, x),
        Module::Pluck => {
            let all = pluck::drawn(x, at(knob::PLUCK), at(knob::PICK));
            all.iter().step_by(LONG / points).copied().collect()
        }
    }
}

fn round_mut(points: usize, of: &mut dyn FnMut(f32) -> f32) -> Vec<f32> {
    (0..points).map(|k| of(k as f32 / points as f32)).collect()
}

/// `read` at `x`, with the warps of the way round there are.
fn warped(warps: [Kind; 2], by: [f32; 2], x: f32, read: &dyn Fn(f32) -> f32) -> f32 {
    let (mut x, mut loud) = (x, 1.0);
    for (kind, by) in warps.into_iter().zip(by) {
        if kind.turns() {
            let (to, gain) = warps::drawn(kind, x, by.clamp(-1.0, 1.0));
            (x, loud) = (to, loud * gain);
        }
    }
    read(x) * loud
}

/// What a noise is like: the same every time, or it would flicker.
fn noise(kind: u32, x: &[f32; X]) -> Vec<f32> {
    let white = |k: usize| chance(0x9e37 ^ (k as u32).wrapping_mul(0x85eb_ca6b));
    let raw: Vec<f32> = match kind {
        1 => {
            let long = (28.0 * (2.0 - 4.0 * x[2]).exp2()).clamp(1.0, 64.0);
            (0..POINTS)
                .map(|k| white((k as f32 / long) as usize))
                .collect()
        }
        2 => {
            let often = 0.01 + 0.4 * x[2] * x[2];
            let spark = |k: usize| white(k + 999).abs() < often;
            (0..POINTS)
                .map(|k| if spark(k) { white(k) } else { 0.0 })
                .collect()
        }
        3 => {
            let (by, mut held) = (3.4 + 0.595 * x[2], 0.4);
            let mut all = Vec::with_capacity(POINTS);
            for _ in 0..POINTS / 4 {
                let was = held;
                held = by * held * (1.0 - held);
                all.extend((0..4).map(|k| (was + (held - was) * k as f32 / 4.0 - 0.6) * 2.4));
            }
            all
        }
        _ => (0..POINTS).map(white).collect(),
    };
    // Darker is smoother, and with a focus there is a note in it.
    let keep = ((0.5 - x[0]).max(0.0) * 2.0).powf(0.3) * 0.96;
    let mut low = 0.0;
    let focus = (x[1] * 1.2).min(1.0);
    let smooth = raw.iter().enumerate().map(|(k, y)| {
        low = y + keep * (low - y);
        let note = (std::f32::consts::TAU * 6.0 * k as f32 / POINTS as f32).sin();
        let rough = low * (1.0 + 2.0 * keep);
        0.8 * (rough + (note * (0.6 + 0.4 * y) - rough) * focus)
    });
    smooth.collect()
}

#[cfg(test)]
mod tests {
    use super::super::params;
    use super::*;

    #[test]
    fn every_module_has_a_picture_that_stays_in_its_frame() {
        let table = Table::of(&Own::default(), 0, 6.0);
        assert!(table.frames() > 1 && table.frame(3).len() == POINTS);
        for m in Module::ALL {
            let rest = |what: u32| params::info(params::osc(0, what)).unwrap().default;
            let mut x = [0.0; X];
            for (x, what) in x.iter_mut().zip(params::moving_of(m)) {
                *x = rest(*what);
            }
            let look = turn(m, &x, &rest, &table);
            let most = look.iter().fold(0.0f32, |a, b| a.max(b.abs()));
            assert_eq!(look.len(), POINTS);
            assert!((0.2..1.6).contains(&most), "{m:?}: {most}");
            for far in [0.0, 1.0] {
                let look = turn(m, &[far; X], &rest, &table);
                assert!(look.iter().all(|x| x.abs() < 4.0), "{m:?} at {far}");
            }
        }
    }

    #[test]
    fn a_table_that_is_made_of_a_module_is_what_the_module_plays() {
        let own = Own::default();
        let to = board().dest(4);
        for m in Module::ALL {
            let sets = [
                (osc(1, knob::MODULE), m as u8 as f32),
                (osc(1, knob::WARP_A), Kind::Bend as u8 as f32),
                (osc(1, knob::AMOUNT_A), 0.4),
                (to, (dest::own(1, m) + front(m)) as f32),
            ];
            let at = |id: u32| {
                let set = sets.iter().find(|s| s.0 == id);
                set.map_or_else(|| params::info(id).map_or(0.0, |i| i.default), |s| s.1)
            };
            let Some((table, new)) = baked(1, &at, &own) else {
                assert!(matches!(m, Module::Noise | Module::Cloud));
                continue;
            };
            let now = |id: u32| new.iter().find(|s| s.0 == id).map_or(at(id), |s| s.1);
            assert_eq!(now(osc(1, knob::MODULE)), 0.0);
            assert_eq!(now(osc(1, knob::WARP_A)), 0.0);
            assert_eq!(now(to) as usize, dest::own(1, Module::Table), "{m:?}");
            // As it looked, but for how loud it is and what does not move.
            let mut x = [0.0; X];
            for (x, what) in x.iter_mut().zip(moving_of(m)) {
                *x = at(osc(1, *what));
            }
            let from = Table::of(&own, 1, at(osc(1, knob::TABLE)));
            let was = turn(m, &x, &|what| at(osc(1, what)), &from);
            let table = Table::Own(Arc::new(table));
            let x = [now(osc(1, knob::POSITION)), 0.0, 0.0, 0.0, 0.0, 0.0];
            let is = turn(Module::Table, &x, &|_| 0.0, &table);
            let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
            let mean = was.iter().sum::<f32>() / was.len() as f32;
            let was: Vec<f32> = was.iter().map(|y| y - mean).collect();
            let alike = dot(&was, &is) / (dot(&was, &was) * dot(&is, &is)).sqrt();
            assert!(alike > 0.97, "{m:?}: {alike}");
        }
    }

    #[test]
    fn what_is_drawn_of_a_table_is_what_is_in_it() {
        let mut own = Own::default();
        own.tables[1] = Some(Arc::new(own::Table::new(
            "One",
            vec![own::Wave::sine(), own::Wave::of(&own::waves::plain(3))],
        )));
        let table = Table::of(&own, 1, tables::OWN as f32);
        assert_eq!(table.frames(), 2);
        let look = turn(Module::Table, &[0.0; X], &|_| 0.0, &table);
        assert!((look[POINTS / 4] - 1.0).abs() < 0.01 && look[0].abs() < 0.01);
        let look = turn(
            Module::Table,
            &[1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            &|_| 0.0,
            &table,
        );
        assert!(look[POINTS / 8] > 0.6 && look[POINTS / 2 - 2] > 0.6);
    }
}
