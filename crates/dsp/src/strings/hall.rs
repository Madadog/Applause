//! **The ringing of a large room**, for what is held in it.
//!
//! The eight short lines of [`super::room`] have a resonance every three hertz or
//! so, and what is left after a moment is a few pitches of the room's own. A
//! real hall has so many that dozens share any one bandwidth (Schroeder's
//! three, and more). So here are sixteen lines, four times as long together,
//! and none of them quite still: each is read from a place that wanders by a
//! fraction of a millisecond, slower than a vibrato, so that no resonance
//! stays anywhere long enough to be heard as a note.
//!
//! What goes in is smeared first by a few all-passes, or the first of the tail
//! would be heard as echoes, and has less of its lowest octave, which a hall
//! has seats and a stage to swallow.

use crate::effects::common::fd;

pub const LINES: usize = 16;
/// Milliseconds, for one whose longest is 100: no two with a common measure.
const LONG: [f32; LINES] = [
    36.7, 41.3, 45.1, 49.9, 53.3, 58.7, 62.3, 66.1, 70.9, 74.3, 79.7, 83.9, 88.1, 91.7, 96.1, 100.0,
];
/// Milliseconds of the all-passes, for either side.
const SMEAR: [[f32; 4]; 2] = [[3.1, 5.3, 8.9, 13.7], [3.7, 6.1, 8.3, 14.3]];
const SMEARS: f32 = 0.6;
/// Milliseconds a line wanders to either side.
const WANDERS: f32 = 0.22;
/// Hertz under which less goes in.
const LOWEST: f32 = 110.0;

/// Which lines either side hears the other way up.
const TO: [[f32; LINES]; 2] = [
    [
        1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0,
    ],
    [
        1.0, -1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, 1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0,
    ],
];

pub struct Hall {
    rate: f32,
    lines: Box<[[f32; LINES]]>,
    smear: Box<[[[f32; 4]; 2]]>,
    at: usize,
    len: [f32; LINES],
    g: [f32; LINES],
    p: [f32; LINES],
    lost: [f32; LINES],
    /// Where each is in its wandering, as a point going round, and how far it
    /// goes a sample.
    round: [[f32; LINES]; 2],
    turn: [[f32; LINES]; 2],
    late: [[usize; 4]; 2],
    low: [f32; 2],
    keeps: f32,
}

impl Hall {
    pub fn new(rate: f32) -> Self {
        let room = |seconds: f32| ((seconds * rate) as usize).next_power_of_two();
        let samples = |ms: f32| ((0.001 * ms * rate) as usize).max(1);
        let turn = |i: usize| {
            // From one in eleven seconds to two in three.
            let hz = 0.09 + 0.58 * (i as f32 * 0.618_034).fract();
            std::f32::consts::TAU * hz / rate
        };
        let start = |i: usize| i as f32 * 2.399_963;
        Self {
            rate,
            lines: vec![[0.0; LINES]; room(0.14)].into_boxed_slice(),
            smear: vec![[[0.0; 4]; 2]; room(0.016)].into_boxed_slice(),
            at: 0,
            len: [2.0; LINES],
            g: [0.0; LINES],
            p: [0.0; LINES],
            lost: [0.0; LINES],
            round: [
                std::array::from_fn(|i| start(i).cos()),
                std::array::from_fn(|i| start(i).sin()),
            ],
            turn: [
                std::array::from_fn(|i| turn(i).cos()),
                std::array::from_fn(|i| turn(i).sin()),
            ],
            late: SMEAR.map(|side| side.map(samples)),
            low: [0.0; 2],
            keeps: 1.0 - (-std::f32::consts::TAU * LOWEST / rate).exp(),
        }
    }

    /// As long as `across`, in milliseconds, and losing in each line what
    /// `loses` says of so many samples: a gain, and a pole for the highs. What
    /// is kept in a turn, as power.
    pub fn set(&mut self, across: f32, loses: impl Fn(f32) -> (f32, f32, f32)) -> f32 {
        let mut kept = 0.0;
        for i in 0..LINES {
            self.len[i] = (0.00001 * across * LONG[i] * self.rate).max(32.0);
            let (whole, g, p) = loses(self.len[i]);
            (self.g[i], self.p[i]) = (g, p);
            kept += whole * whole;
        }
        kept / LINES as f32
    }

    pub fn clear(&mut self) {
        self.lines.fill([0.0; LINES]);
        self.smear.fill([[0.0; 4]; 2]);
        (self.lost, self.low) = ([0.0; LINES], [0.0; 2]);
    }

    /// The next sample of it, for what the walls send in on either side.
    #[inline]
    pub fn next(&mut self, into: [f32; 2]) -> [f32; 2] {
        let (mask, smask, at) = (self.lines.len() - 1, self.smear.len() - 1, self.at);
        let mut sides = into;
        for (s, x) in sides.iter_mut().enumerate() {
            self.low[s] = fd(self.low[s] + self.keeps * (*x - self.low[s]));
            *x -= 0.8 * self.low[s];
            for k in 0..4 {
                let was = self.smear[at.wrapping_sub(self.late[s][k]) & smask][s][k];
                let v = *x - SMEARS * was;
                self.smear[at & smask][s][k] = v;
                *x = was + SMEARS * v;
            }
        }
        let wander = 0.001 * WANDERS * self.rate;
        let mut back = [0.0f32; LINES];
        for i in 0..LINES {
            let [c, s] = [self.round[0][i], self.round[1][i]];
            let ago = self.len[i] + wander * s;
            let whole = ago as usize;
            let part = ago - whole as f32;
            let a = self.lines[at.wrapping_sub(whole) & mask][i];
            let b = self.lines[at.wrapping_sub(whole + 1) & mask][i];
            back[i] = a + part * (b - a);
            let [tc, ts] = [self.turn[0][i], self.turn[1][i]];
            self.round[0][i] = c * tc - s * ts;
            self.round[1][i] = s * tc + c * ts;
        }
        let (mut l, mut r, mut all) = (0.0f32, 0.0f32, 0.0f32);
        for i in 0..LINES {
            l += TO[0][i] * back[i];
            r += TO[1][i] * back[i];
            self.lost[i] = self.g[i] * back[i] + self.p[i] * self.lost[i];
            all += self.lost[i];
        }
        let all = all * (2.0 / LINES as f32);
        let each = 1.0 / (LINES as f32).sqrt();
        let line = &mut self.lines[at & mask];
        for i in 0..LINES {
            line[i] = self.lost[i] - all + each * sides[i % 2];
        }
        self.at = at.wrapping_add(1);
        [each * l, each * r]
    }

    /// After so many samples: what is as good as nothing is nothing, and the
    /// points that go round are brought back to the circle.
    pub fn tidy(&mut self) {
        for v in &mut self.lost {
            *v = if v.abs() < 1e-15 { 0.0 } else { *v };
        }
        for i in 0..LINES {
            let [c, s] = [self.round[0][i], self.round[1][i]];
            let to = 1.5 - 0.5 * (c * c + s * s);
            (self.round[0][i], self.round[1][i]) = (c * to, s * to);
        }
    }
}
