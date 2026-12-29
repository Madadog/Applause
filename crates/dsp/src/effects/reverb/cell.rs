//! **A room with six walls**, worked out from where they are.
//!
//! One line goes from every wall to every other: thirty. The walls are where
//! the first echoes come off them, so that those come when they would in the
//! room and out of the direction they would (De Sena's scattering delay
//! network). What a wall makes of what comes to it is worked out from energy,
//! as light in a room is (acoustic radiance transfer):
//!
//! * A **rough** wall forgets where the sound came from, and sends each other
//!   wall as much as that wall fills of what it sees: the *form factors*, which
//!   have a formula where walls meet square.
//! * A **smooth** wall is a mirror: what came down from the ceiling goes on to
//!   the floor, and what came straight across goes straight back, so that two
//!   bare walls flutter.
//!
//! Energy says how loud and not which way up, so there is a choice of matrix.
//! The one here is the reflection about the direction whose squares are the form
//! factors, 2vvᵀ − 1. The mirror is a reflection too, and because two walls that
//! face each other look alike from a third, it leaves v as it is. So the one can be
//! *turned* into the other, about v, and every angle on the way neither loses
//! nor gains: that is what roughness is, and what sways.

use std::f32::consts::{FRAC_PI_4, PI};

use super::tank::{Lengths, Loss, Rows, Tank, Times, Turns};
use super::{Settings, Smear};

/// Metres a second.
const SOUND: f32 = 343.0;
/// Across a side in the middle, in metres, from the smallest to the largest.
const SIDES: [f32; 2] = [2.6, 26.0];
/// The walls: left, right, floor, ceiling, front, back.
const WALLS: usize = 6;
/// Lines, a wall at a time across and where to down, with two to spare each so
/// that eight can be done at once.
const LANES: usize = 5 * WIDE;
const WIDE: usize = 8;

type Three = [f32; 3];

/// Which wall is meant by the place `slot` of wall `i`: the one it faces, and
/// then the other two pairs.
const fn faced(i: usize, slot: usize) -> usize {
    let axis = i / 2;
    match slot {
        0 => i ^ 1,
        1 | 2 => (axis + 1) % 3 * 2 + slot - 1,
        _ => (axis + 2) % 3 * 2 + slot - 3,
    }
}

/// For every lane, by where it arrives, the lane it was sent in.
const FROM: [usize; LANES] = {
    let mut from = [0; LANES];
    let mut i = 0;
    while i < WALLS {
        let mut slot = 0;
        while slot < 5 {
            let h = faced(i, slot);
            let mut back = 0;
            while faced(h, back) != i {
                back += 1;
            }
            from[slot * WIDE + i] = back * WIDE + h;
            slot += 1;
        }
        i += 1;
    }
    from
};

/// How big a room is, who is where in it, and what follows from that.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// Across, up and along, in metres.
    pub sides: Three,
    /// Where each wall is met by the first echo, how far that has come, and
    /// from which side it comes, −1 to 1.
    nodes: [Three; WALLS],
    ways: [f32; WALLS],
    pans: [f32; WALLS],
    straight: f32,
}

fn apart(a: Three, b: Three) -> f32 {
    let by = |k: usize| (a[k] - b[k]).powi(2);
    (by(0) + by(1) + by(2)).sqrt()
}

impl Cell {
    /// `size`, `shape` (0 as good as a cube, 1 a corridor) and `far`, how much
    /// of the room is between who plays and who listens: 0 to 1 each.
    pub fn new(size: f32, shape: f32, far: f32) -> Self {
        let side = SIDES[0] * (SIDES[1] / SIDES[0]).powf(size);
        let between = |a: f32, b: f32| side * a * (b / a).powf(shape);
        // No side a simple part of another, and the volume about the same.
        let sides = [between(1.09, 0.61), between(0.79, 0.53), between(1.17, 3.1)];
        // Nobody stands in the middle.
        let reach = 0.08 + 0.72 * far;
        let at = |x: f32, y: f32, z: f32| [x * sides[0], y * sides[1], z * sides[2]];
        let plays = at(0.46, 0.43, 0.47 - 0.5 * reach);
        let hears = at(0.53, 0.39, 0.47 + 0.5 * reach);
        let straight = apart(plays, hears);
        let mut cell = Self {
            sides,
            nodes: [[0.0; 3]; WALLS],
            ways: [0.0; WALLS],
            pans: [0.0; WALLS],
            straight,
        };
        for i in 0..WALLS {
            let (axis, wall) = (i / 2, (i % 2) as f32 * sides[i / 2]);
            // As if from behind the wall, where the mirror has them.
            let mut mirrored = plays;
            mirrored[axis] = 2.0 * wall - plays[axis];
            let part = (wall - hears[axis]) / (mirrored[axis] - hears[axis]);
            let node = std::array::from_fn(|k| hears[k] + part * (mirrored[k] - hears[k]));
            cell.nodes[i] = node;
            cell.ways[i] = apart(mirrored, hears);
            cell.pans[i] = (node[0] - hears[0]) / apart(node, hears).max(0.01);
        }
        cell
    }

    /// Seconds after the sound itself, how loud, and from which side, for the
    /// echo off each wall, first to last.
    pub fn first(&self) -> [(f32, f32, f32); WALLS] {
        let nearest = self.ways.iter().fold(f32::MAX, |m, w| m.min(*w));
        let mut first = std::array::from_fn(|i| {
            let way = self.ways[i];
            ((way - self.straight) / SOUND, nearest / way, self.pans[i])
        });
        first.sort_by(|a, b| a.0.total_cmp(&b.0));
        first
    }

    /// How much of what wall `i` sees each other pair of walls fills, half
    /// each: the pair it is one of (which is only one wall), and the others.
    fn sees(&self, i: usize) -> Three {
        let axis = i / 2;
        let [a, b] = [(axis + 1) % 3, (axis + 2) % 3].map(|k| self.sides[k] / self.sides[axis]);
        let across = facing(a, b);
        // What is left goes to the four at its sides, and is made to be all of
        // it, however the formulas are rounded.
        let to = |k: usize| {
            let (own, along) = (self.sides[axis], self.sides[(3 - axis - k) % 3]);
            meeting(own / along, self.sides[k] / along)
        };
        let (one, two) = (to((axis + 1) % 3), to((axis + 2) % 3));
        let rest = (1.0 - across) / (2.0 * (one + two));
        [across, one * rest, two * rest]
    }
}

/// How much of what a wall sees is the same wall across from it, `a` by `b`
/// where they are 1 apart.
fn facing(a: f32, b: f32) -> f32 {
    let (aa, bb) = (1.0 + a * a, 1.0 + b * b);
    let (ra, rb) = (aa.sqrt(), bb.sqrt());
    let sum =
        (aa * bb / (aa + b * b)).sqrt().ln() + a * rb * (a / rb).atan() + b * ra * (b / ra).atan()
            - a * a.atan()
            - b * b.atan();
    (2.0 * sum / (PI * a * b)).clamp(0.0, 1.0)
}

/// How much of what a wall sees is one that meets it square: that one is `h`
/// high and it is `w` deep, where the edge they share is 1 long.
fn meeting(h: f32, w: f32) -> f32 {
    let (hh, ww) = (h * h, w * w);
    let both = hh + ww;
    let sides =
        w * (1.0 / w).atan() + h * (1.0 / h).atan() - both.sqrt() * (1.0 / both.sqrt()).atan();
    let all = 1.0 + both;
    let ln = ((1.0 + ww) * (1.0 + hh) / all).ln()
        + ww * (ww * all / ((1.0 + ww) * both)).ln()
        + hh * (hh * all / ((1.0 + hh) * both)).ln();
    ((sides + 0.25 * ln) / (PI * w)).clamp(0.0, 1.0)
}

/// How far the walls' angles go to and fro, and how often a second.
const FAR: f32 = 1.1;
const PACE: f32 = 0.29;

pub(super) struct Walls {
    sr: f32,
    lines: Rows<LANES>,
    /// By where they arrive.
    long: Lengths<LANES>,
    write: usize,
    loss: Loss<LANES>,
    turns: Turns<WALLS>,
    rough: f32,
    /// What each wall sees, as directions: v, for its three kinds of wall.
    sees: [[f32; WIDE]; 3],
    sees_to: [[f32; WIDE]; 3],
    /// What goes to each wall, and how long it takes to get there.
    past: Rows<WALLS>,
    wait: Lengths<WALLS>,
    /// A rough wall answers with more than one echo: how much of what goes to
    /// the walls has been made into many, and how much is as it came.
    smear: Smear,
    many: [f32; 2],
    many_to: [f32; 2],
    many_by: [f32; 2],
    /// How much of the left and of the right goes to each wall.
    into: [[f32; WIDE]; 2],
    into_to: [[f32; WIDE]; 2],
    level: f32,
    level_to: f32,
    level_by: f32,
}

impl Walls {
    pub fn new(sr: f32) -> Self {
        // The longest way there is, from corner to corner of a corridor.
        let long = SIDES[1] * 3.3 / SOUND * sr + 8.0;
        Self {
            sr,
            lines: Rows::new(long),
            long: Lengths::new(),
            write: 0,
            loss: Loss::new(sr),
            turns: Turns::new(),
            rough: 0.5,
            sees: [[0.0; WIDE]; 3],
            sees_to: [[0.0; WIDE]; 3],
            past: Rows::new(2.0 * long),
            wait: Lengths::new(),
            smear: Smear::new(sr),
            many: [0.0; 2],
            many_to: [0.0; 2],
            many_by: [0.0; 2],
            into: [[0.0; WIDE]; 2],
            into_to: [[0.0; WIDE]; 2],
            level: 0.0,
            level_to: 0.0,
            level_by: 0.0,
        }
    }
}

/// Which way up every line is heard, left and right: as unlike as they can be,
/// at every wall.
const HEARD: [[f32; 5]; 2] = [[1.0, 1.0, -1.0, -1.0, 1.0], [1.0, -1.0, -1.0, 1.0, -1.0]];

impl Tank for Walls {
    fn lay(&mut self, set: &Settings, jump: bool) {
        let cell = Cell::new(set.room, set.shape, set.far);
        for i in 0..WALLS {
            for slot in 0..5 {
                let far = apart(cell.nodes[i], cell.nodes[faced(i, slot)]);
                self.long.to[slot * WIDE + i] = (far / SOUND * self.sr).round().max(8.0);
            }
            // The way on to who listens is as good as put before it.
            let late = (cell.ways[i] - cell.straight) / SOUND * self.sr;
            self.wait.to[i] = late.round().max(2.0);
            let [one, a, b] = cell.sees(i);
            let v = [one, 2.0 * a, 2.0 * b].map(|part| part.max(0.0).sqrt());
            for k in 0..3 {
                self.sees_to[k][i] = v[k];
            }
            // Each wall gets its share, more of it from the side it is on.
            let turned = if i % 3 == 1 { -1.0 } else { 1.0 };
            let lean = 0.5 * cell.pans[i];
            self.into_to[0][i] = turned * (0.5 * (1.0 - lean)).sqrt();
            self.into_to[1][i] = turned * (0.5 * (1.0 + lean)).sqrt();
        }
        if jump {
            self.long.jump();
            self.wait.jump();
            self.smear.lay(set.mode.shape(), self.sr);
            (self.sees, self.into) = (self.sees_to, self.into_to);
        }
    }

    fn time(&mut self, times: &Times) {
        for k in (0..LANES).filter(|k| k % WIDE < WALLS) {
            let long = self.long.at[k] / self.sr;
            self.loss.aim(k, long, times.decays, times.held);
        }
        self.rough = times.rough;
        let (many, one) = (2.0 * FRAC_PI_4 * (1.8 * times.rough).min(1.0)).sin_cos();
        self.many_to = [many, one];
        if times.held == 0.0 {
            let rows = (0..5).map(|slot| self.loss.kept(slot * WIDE..slot * WIDE + WALLS));
            let kept = rows.sum::<f32>() / 5.0;
            self.level_to = LEVEL * (1.0 - kept).max(1e-4).sqrt();
        }
    }

    fn jump(&mut self) {
        self.loss.arrive();
        (self.level, self.many) = (self.level_to, self.many_to);
        self.turns
            .wander(1.0, self.sr, turned(self.rough), 0.0, 0.0);
        self.turns.step();
    }

    fn is_laid(&self) -> bool {
        self.long.at == self.long.to
            && self.wait.at == self.wait.to
            && self.sees == self.sees_to
            && self.into == self.into_to
    }

    fn wander(&mut self, n: f32, depth: f32) {
        self.long.wander(n);
        self.wait.wander(n);
        self.loss.wander(n);
        self.turns
            .wander(n, self.sr, turned(self.rough), depth * FAR, PACE);
        self.level_by = (self.level_to - self.level) / n;
        self.many_by = [0, 1].map(|k| (self.many_to[k] - self.many[k]) / n);
        for (now, to) in (self.into.iter_mut().flatten()).zip(self.into_to.iter().flatten()) {
            *now += (to - *now).clamp(-0.002, 0.002);
        }
        if self.sees != self.sees_to {
            // The walls' shapes go over a step at a time, and stay directions.
            for i in 0..WALLS {
                let mut v = [0, 1, 2].map(|k| {
                    let by = self.sees_to[k][i] - self.sees[k][i];
                    self.sees[k][i] + by.clamp(-0.002, 0.002)
                });
                let near = (0..3).all(|k| (v[k] - self.sees_to[k][i]).abs() < 1e-3);
                if near {
                    v = [0, 1, 2].map(|k| self.sees_to[k][i]);
                } else {
                    let r = 1.0 / v.iter().map(|v| v * v).sum::<f32>().sqrt();
                    v = v.map(|v| v * r);
                }
                (0..3).for_each(|k| self.sees[k][i] = v[k]);
            }
        }
    }

    fn wait(&mut self, n: usize) {
        for _ in 0..n {
            self.turns.step();
        }
    }

    fn arrive(&mut self, _depth: f32) {
        self.long.arrive();
        self.wait.arrive();
        self.loss.arrive();
        self.turns.arrive();
        (self.level, self.many) = (self.level_to, self.many_to);
    }

    fn longest(&self) -> usize {
        self.smear.longest() + self.past.len() + self.lines.len()
    }

    fn empty(&mut self, empty: &mut dyn FnMut(&mut [f32])) {
        self.smear.empty(empty);
        empty(&mut self.lines.buf);
        empty(&mut self.past.buf);
        self.loss.forget();
    }

    #[inline]
    fn step(&mut self, input: [f32; 2]) -> [f32; 2] {
        let w = self.write;
        self.write = w.wrapping_add(1);
        let many = self.smear.step(w, input);
        self.many[0] += self.many_by[0];
        self.many[1] += self.many_by[1];
        for i in 0..WALLS {
            let one = input[0] * self.into[0][i] + input[1] * self.into[1][i];
            self.past
                .put(i, w, one * self.many[1] + many[i] * self.many[0]);
        }
        self.long.step();
        self.wait.step();
        self.turns.step();
        self.level += self.level_by;

        // What comes to every wall from every other.
        let mut came = [0.0; LANES];
        for slot in 0..5 {
            for i in 0..WALLS {
                let k = slot * WIDE + i;
                came[k] = self.lines.between(FROM[k], w, self.long.at[k]);
            }
        }
        let kept = self.loss.step(&came);
        let at = |slot: usize| -> &[f32; WIDE] {
            (&kept[slot * WIDE..(slot + 1) * WIDE])
                .try_into()
                .expect("eight")
        };
        let [o, a, a2, b, b2] = [at(0), at(1), at(2), at(3), at(4)];

        const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
        let mut out = [[0.0f32; WIDE]; 5];
        for i in 0..WALLS {
            // What two walls that face each other have alike, and what not. A
            // mirror swaps them and so does roughness: the second is turned
            // over whatever the wall is.
            let x = [o[i], (a[i] + a2[i]) * HALF, (b[i] + b2[i]) * HALF];
            let (da, db) = ((a2[i] - a[i]) * 0.5, (b2[i] - b[i]) * 0.5);
            // And what they have alike is turned about what the wall sees.
            let v = [self.sees[0][i], self.sees[1][i], self.sees[2][i]];
            let (cos, sin) = (self.turns.cos[i], self.turns.sin[i]);
            let along = (v[0] * x[0] + v[1] * x[1] + v[2] * x[2]) * (1.0 - cos);
            let y = [
                x[0] * cos + (v[1] * x[2] - v[2] * x[1]) * sin + v[0] * along,
                x[1] * cos + (v[2] * x[0] - v[0] * x[2]) * sin + v[1] * along,
                x[2] * cos + (v[0] * x[1] - v[1] * x[0]) * sin + v[2] * along,
            ];
            let (sa, sb) = (y[1] * HALF, y[2] * HALF);
            for (slot, y) in [y[0], sa + da, sa - da, sb + db, sb - db]
                .into_iter()
                .enumerate()
            {
                out[slot][i] = y;
            }
        }

        for i in 0..WALLS {
            let x = self.past.between(i, w, self.wait.at[i]);
            // Shared out as a rough wall would.
            let v = [
                self.sees[0][i],
                self.sees[1][i] * HALF,
                self.sees[2][i] * HALF,
            ];
            for slot in 0..5 {
                let to = super::fd(out[slot][i] + x * v[slot.div_ceil(2)]);
                self.lines.put(slot * WIDE + i, w, to);
            }
        }

        [0, 1].map(|s| {
            let mut sum = 0.0;
            for slot in 0..5 {
                let up = HEARD[s][slot];
                let row = &came[slot * WIDE..slot * WIDE + WALLS];
                sum += up * (row[0] - row[1] + row[2] + row[3] - row[4] + row[5]);
            }
            sum * self.level
        })
    }
}

/// As loud as the others.
const LEVEL: f32 = 0.25;

/// The angle of walls so rough: none for a mirror, and half a turn for one
/// that remembers nothing. Not quite none, since a perfect mirror keeps some of what
/// is in the room from ever meeting the rest.
fn turned(rough: f32) -> f32 {
    4.0 * FRAC_PI_4 * (0.02 + 0.98 * rough.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_wall_sees_is_all_there_is() {
        // A cube's are in every book: 0.1998 across and 0.2000 at each side.
        assert!((facing(1.0, 1.0) - 0.1998).abs() < 1e-3);
        assert!((meeting(1.0, 1.0) - 0.2000).abs() < 1e-3);
        for (size, shape) in [(0.0, 0.0), (0.5, 0.4), (1.0, 1.0)] {
            let cell = Cell::new(size, shape, 0.5);
            for i in 0..WALLS {
                let [a, b, c] = cell.sees(i);
                assert!((a + 2.0 * b + 2.0 * c - 1.0).abs() < 1e-4);
                // The formulas alone say the same, before they are made to.
                let axis = i / 2;
                let k = (axis + 1) % 3;
                let along = cell.sides[(axis + 2) % 3];
                let alone = meeting(cell.sides[axis] / along, cell.sides[k] / along);
                // (The wall `k` sees is `sides[axis]` high.)
                assert!((alone - b).abs() < 2e-3, "wall {i}: {alone} and {b}");
            }
        }
    }

    #[test]
    fn every_line_has_one_end_and_one_beginning() {
        let mut used = [0; LANES];
        for i in 0..WALLS {
            for slot in 0..5 {
                used[FROM[slot * WIDE + i]] += 1;
            }
        }
        assert_eq!(used.iter().sum::<i32>(), 30);
        assert!(used.iter().all(|n| *n <= 1));
    }
}
