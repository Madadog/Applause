//! **What an oscillator looks like**, for whoever draws it: the frames of a
//! table, and one turn of whatever a module makes with its knobs where they are.
//! It is worked out the way the sound is, for one turn and without a pitch.

use std::sync::Arc;

use super::bent;
use super::own::waves::from_harmonics;
use super::own::{self, Own, LONG};
use super::params::{knob, Module, X};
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

/// One turn of a module in [`POINTS`]. `x` is where the knobs that can be moved
/// are, in the order of [`super::params::moving_of`]; `at` where any other is.
pub fn turn(m: Module, x: &[f32; X], at: &dyn Fn(u32) -> f32, table: &Table) -> Vec<f32> {
    let round = |of: &dyn Fn(f32) -> f32| -> Vec<f32> {
        (0..POINTS).map(|k| of(k as f32 / POINTS as f32)).collect()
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
            let read = |x: f32| wave[((x * LONG as f32) as usize).min(LONG - 1)];
            round(&|x_| warped(warps, [x[1], x[2]], x_, &read))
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
                round_mut(&mut |x: f32| {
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
                0.8 * each.map(one).sum::<f32>()
            })
        }
        Module::Noise => noise(at(knob::KIND) as u32, x),
        Module::Pluck => {
            let all = pluck::drawn(x, at(knob::PLUCK), at(knob::PICK));
            all.iter().step_by(LONG / POINTS).copied().collect()
        }
    }
}

fn round_mut(of: &mut dyn FnMut(f32) -> f32) -> Vec<f32> {
    (0..POINTS).map(|k| of(k as f32 / POINTS as f32)).collect()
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
