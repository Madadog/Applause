//! **The room they play in**, when it is wanted in the instrument and not after
//! it: the first few walls, which say where in it each player sits, and the
//! ringing of all of it afterwards.
//!
//! Off, it is not there and costs nothing. On, it is the last thing before the
//! way out: everybody is in the same room, each where the seating has them.
//!
//! * **The first reflections** are a handful of echoes off the walls nearest
//!   the players, and they are what says *where*: somebody on the left is heard
//!   off the left wall first and on the left, and off the far wall later and on
//!   the right; what comes back from behind and above comes to both ears alike.
//!   So what is on the left of the players is echoed from the left, and a
//!   section spread across the room has a room spread across it.
//! * **The tail** is eight delays that feed one another (Jot and Chaigne 1991),
//!   as long as a wave takes across the room and back, each losing as much a
//!   turn as makes the whole of it die away in the time the room has, the highs
//!   sooner. The echoes go into it, so it begins when they do.
//!
//! Four sizes: a booth that only takes the dryness off, a room, a chamber, a
//! hall. It is no substitute for a reverb on a bus that several tracks share;
//! it is for an instrument that should sound as if it were somewhere the
//! moment it is put on a track.

use crate::effects::common::db2lin;

#[derive(Clone, Copy)]
pub struct Kind {
    pub name: &'static str,
    /// Milliseconds to the nearest wall and back.
    first: f32,
    /// Milliseconds across it and back, the longest way.
    across: f32,
    /// Seconds it rings, low down and at 4 kHz.
    ring: (f32, f32),
    /// dB, the echoes and the tail beside what comes straight.
    early: f32,
    tail: f32,
}

impl Kind {
    /// Seconds it rings, low down.
    pub fn ring_low(&self) -> f32 {
        self.ring.0
    }
}

pub const ROOMS: &[Kind] = &[
    Kind {
        name: "None",
        first: 1.0,
        across: 5.0,
        ring: (0.1, 0.1),
        early: -120.0,
        tail: -120.0,
    },
    Kind {
        name: "Booth",
        first: 1.7,
        across: 8.0,
        ring: (0.18, 0.09),
        early: -7.0,
        tail: -11.0,
    },
    Kind {
        name: "Room",
        first: 4.1,
        across: 19.0,
        ring: (0.45, 0.24),
        early: -8.0,
        tail: -10.0,
    },
    Kind {
        name: "Chamber",
        first: 8.3,
        across: 37.0,
        ring: (1.0, 0.5),
        early: -9.0,
        tail: -10.0,
    },
    Kind {
        name: "Hall",
        first: 15.0,
        across: 61.0,
        ring: (2.2, 0.9),
        early: -10.0,
        tail: -9.0,
    },
];

/// What can be turned on it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub kind: usize,
    /// How much of it, 0 to 1.
    pub amount: f32,
    /// 1 as it is built: how long it rings.
    pub ring: f32,
    /// How far away whoever listens is, 0 to 1: less of what comes straight.
    pub far: f32,
}

impl Shape {
    pub const NONE: Shape = Shape {
        kind: 0,
        amount: 0.0,
        ring: 1.0,
        far: 0.0,
    };
}

/// Where an echo comes from, for whoever sits on one side.
#[derive(Clone, Copy, PartialEq)]
enum Wall {
    /// The wall on the player's own side: heard on that side.
    Near,
    /// The wall on the other: heard there.
    Far,
    /// Behind, or above: heard on both.
    Behind,
}

/// So many times as long as the nearest wall's, how strong, and off what.
const ECHOES: [(f32, f32, Wall); 8] = [
    (1.0, 0.80, Wall::Near),
    (1.55, 0.62, Wall::Behind),
    (2.13, 0.60, Wall::Far),
    (2.71, 0.46, Wall::Behind),
    (3.37, 0.42, Wall::Near),
    (4.19, 0.36, Wall::Far),
    (5.23, 0.30, Wall::Behind),
    (6.41, 0.24, Wall::Near),
];

const LINES: usize = 8;
/// How long each is, as a part of the longest: no two with a common measure.
const LONG: [f32; LINES] = [0.223, 0.309, 0.424, 0.525, 0.640, 0.770, 0.871, 1.0];
const TO: [[f32; LINES]; 2] = [
    [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0],
    [-1.0, 1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0],
];

pub struct Room {
    rate: f32,
    shape: Shape,
    on: bool,
    /// What came in, both sides.
    past: Box<[[f32; 2]]>,
    at: usize,
    /// How long ago, how loud, off what.
    echo: [(usize, f32, Wall); ECHOES.len()],
    /// The highs the walls keep.
    dull: f32,
    dulled: [f32; 2],
    lines: Box<[[f32; LINES]]>,
    len: [usize; LINES],
    g: [f32; LINES],
    p: [f32; LINES],
    lost: [f32; LINES],
    /// What comes straight, the echoes, the tail: where they are going, and
    /// where they are.
    to: [f32; 3],
    now: [f32; 3],
    /// Samples since anything came in, and how many there is still some of
    /// it after.
    quiet: u32,
    rings: u32,
    empty: bool,
}

impl Room {
    pub fn new(rate: f32) -> Self {
        let rate = rate.clamp(8000.0, 400_000.0);
        // 100 ms of echoes and 62 of the longest line, with room to spare.
        let past = ((0.11 * rate) as usize).next_power_of_two();
        let lines = ((0.07 * rate) as usize).next_power_of_two();
        Room {
            rate,
            shape: Shape::NONE,
            on: false,
            past: vec![[0.0; 2]; past].into_boxed_slice(),
            at: 0,
            echo: [(1, 0.0, Wall::Behind); ECHOES.len()],
            dull: 1.0,
            dulled: [0.0; 2],
            lines: vec![[0.0; LINES]; lines].into_boxed_slice(),
            len: [1; LINES],
            g: [0.0; LINES],
            p: [0.0; LINES],
            lost: [0.0; LINES],
            to: [1.0, 0.0, 0.0],
            now: [1.0, 0.0, 0.0],
            quiet: u32::MAX,
            rings: 0,
            empty: true,
        }
    }

    pub fn set(&mut self, shape: Shape) {
        if shape == self.shape {
            return;
        }
        let kind = shape.kind.min(ROOMS.len() - 1);
        let other = kind != self.shape.kind.min(ROOMS.len() - 1);
        self.shape = shape;
        let k = ROOMS[kind];
        let amount = shape.amount.clamp(0.0, 1.0);
        let was = self.on;
        self.on = kind > 0 && amount > 0.0;
        if !self.on {
            self.clear();
            (self.to, self.now) = ([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
            return;
        }
        if other {
            // Another room is not the last one grown or shrunk.
            self.clear();
        }
        let rate = self.rate;
        let far = shape.far.clamp(0.0, 1.0);
        let ring = shape.ring.clamp(0.2, 4.0);
        for (e, (times, loud, wall)) in self.echo.iter_mut().zip(ECHOES) {
            let ago = (0.001 * k.first * times * rate) as usize;
            *e = (ago.clamp(1, self.past.len() - 1), loud, wall);
        }
        self.dull = 1.0 - (-std::f32::consts::TAU * 7000.0f32.min(0.4 * rate) / rate).exp();
        let (low, high) = (k.ring.0 * ring, k.ring.1 * ring);
        let w = std::f32::consts::TAU * 4000.0f32.min(0.4 * rate) / rate;
        let mut kept = 0.0;
        for i in 0..LINES {
            let len = ((0.001 * k.across * LONG[i] * rate) as usize).clamp(2, self.lines.len() - 1);
            self.len[i] = len;
            let gain = |ring: f32| 10f32.powf(-3.0 * len as f32 / (rate * ring.max(1e-3)));
            let (g0, gh) = (gain(low), gain(high.min(low)));
            let r = (gh / g0).powi(2).min(0.999_999);
            let b = 1.0 - r * w.cos();
            let p = ((b - (b * b - (1.0 - r) * (1.0 - r)).max(0.0).sqrt()) / (1.0 - r))
                .clamp(0.0, 0.98);
            (self.g[i], self.p[i]) = (g0 * (1.0 - p), p);
            kept += g0 * g0;
        }
        // As loud when all of it has come round, however long that takes: what
        // is put in is as much less as it is kept longer.
        let kept = kept / LINES as f32;
        let tail = db2lin(k.tail) * (1.0 - kept).max(1e-5).sqrt() * 2.0;
        // All the way up is a good deal of room, and further off is less of
        // what comes straight and of the walls that are near.
        let wet = 2.0 * amount;
        self.to = [
            db2lin(-12.0 * far),
            wet * db2lin(k.early) * (1.0 - 0.5 * far),
            wet * tail,
        ];
        if !was {
            self.now = self.to;
        }
        let longest = self.echo[ECHOES.len() - 1].0 as f32;
        self.rings = (longest + 1.3 * low * rate + 0.05 * rate) as u32;
    }

    fn clear(&mut self) {
        if !self.empty {
            self.past.fill([0.0; 2]);
            self.lines.fill([0.0; LINES]);
            self.empty = true;
        }
        (self.lost, self.dulled) = ([0.0; LINES], [0.0; 2]);
        self.quiet = u32::MAX;
    }

    /// Whether there is any of it left to hear with nothing coming in.
    pub fn rings(&self) -> bool {
        self.on && self.quiet < self.rings
    }

    /// In place.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !self.on {
            return;
        }
        let n = l.len().min(r.len());
        let loud = l.iter().chain(r.iter()).any(|x| x.abs() > 1e-7);
        if loud {
            self.quiet = 0;
        } else if self.quiet >= self.rings {
            if !self.empty {
                self.clear();
            }
            self.now = self.to;
            return;
        } else {
            self.quiet = self.quiet.saturating_add(n as u32);
        }
        self.empty = false;
        let (mask, lmask) = (self.past.len() - 1, self.lines.len() - 1);
        let (echo, len, g, p, dull) = (self.echo, self.len, self.g, self.p, self.dull);
        let (mut lost, mut dulled, mut at) = (self.lost, self.dulled, self.at);
        let mut now = self.now;
        let step: [f32; 3] = std::array::from_fn(|i| (self.to[i] - now[i]) / n.max(1) as f32);
        let each = 1.0 / (LINES as f32).sqrt();
        for (l, r) in l[..n].iter_mut().zip(r[..n].iter_mut()) {
            for i in 0..3 {
                now[i] += step[i];
            }
            self.past[at & mask] = [*l, *r];
            let (mut a, mut b) = (0.0f32, 0.0f32);
            for &(ago, loud, wall) in &echo {
                let [x, y] = self.past[at.wrapping_sub(ago) & mask];
                match wall {
                    Wall::Near => {
                        a += loud * x;
                        b += loud * y;
                    }
                    Wall::Far => {
                        a += loud * y;
                        b += loud * x;
                    }
                    Wall::Behind => {
                        let both = 0.5 * loud * (x + y);
                        a += both;
                        b += both;
                    }
                }
            }
            dulled[0] += dull * (a - dulled[0]);
            dulled[1] += dull * (b - dulled[1]);
            let [a, b] = dulled;
            let mut back = [0.0f32; LINES];
            for i in 0..LINES {
                back[i] = self.lines[at.wrapping_sub(len[i]) & lmask][i];
            }
            let (mut tl, mut tr, mut all) = (0.0f32, 0.0f32, 0.0f32);
            for i in 0..LINES {
                tl += TO[0][i] * back[i];
                tr += TO[1][i] * back[i];
                lost[i] = g[i] * back[i] + p[i] * lost[i];
                all += lost[i];
            }
            let all = all * (2.0 / LINES as f32);
            let line = &mut self.lines[at & lmask];
            for i in 0..LINES {
                // One side into every other line, so that the tail has sides.
                let into = if i % 2 == 0 { a } else { b };
                line[i] = lost[i] - all + each * into;
            }
            *l = now[0] * *l + now[1] * a + now[2] * each * tl;
            *r = now[0] * *r + now[1] * b + now[2] * each * tr;
            at = at.wrapping_add(1);
        }
        for v in lost.iter_mut().chain(&mut dulled) {
            if v.abs() < 1e-15 {
                *v = 0.0;
            }
        }
        (self.lost, self.dulled, self.at) = (lost, dulled, at);
        // Where it was going, to the last bit.
        self.now = std::array::from_fn(|i| {
            if (now[i] - self.to[i]).abs() < 1e-6 {
                self.to[i]
            } else {
                now[i]
            }
        });
    }
}
