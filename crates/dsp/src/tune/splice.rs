//! **The way it was first done**: the voice is played faster or slower, and
//! whenever that has got it half a cycle ahead or behind, a whole cycle is left
//! out or said twice.
//!
//! That is all there is to it: nothing is taken apart, so nothing is lost, and
//! everything moves with the pitch, the throat as well. What it cannot do is
//! hide a jump, and with no time to get from one note to the next the jump is
//! what is heard.

use super::singer::{Desk, Sum};
use super::tape::{read, Reader, Tape, REACH, TAPS};

/// How much of a cycle the seam takes.
const SEAM: f64 = 0.35;

#[derive(Clone, Copy, Debug, Default)]
pub struct Splice {
    /// How many samples ahead of itself the voice is being read.
    ahead: f64,
    /// Where it was read before the last seam, and how far through that it is.
    left: f64,
    seam: f64,
    long: f64,
}

/// A hop of it: the pitch at either end, in cycles a sample, of what there is
/// and of what there is to be, or nothing where it is not voiced; and how much
/// of it is wanted at either end.
#[derive(Clone, Copy, Debug)]
pub struct Stretch {
    pub from: i64,
    pub had: Option<[f64; 2]>,
    pub wants: [f64; 2],
    pub gain: [[f32; 2]; 2],
    /// Whether it is coming in, going out or staying.
    pub there: [bool; 2],
}

impl Splice {
    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// Add a hop of it to `sum`.
    pub fn run(&mut self, desk: &Desk, tapes: [&Tape; 2], s: Stretch, sum: &mut Sum) {
        let hop = desk.hop;
        // As far back and forward as it ever reads.
        let room = 3 * hop as i64;
        let base = s.from - room;
        let len = 2 * room as usize + hop + TAPS;
        let [l, r] = tapes.map(|t| t.piece(base, len));
        let most = (len - TAPS - 1) as f64;
        let at = |k: usize, ahead: f64| {
            let at = (room - (REACH - 1)) as f64 + k as f64 + ahead;
            at.clamp(0.0, most)
        };
        if s.had.is_none() && self.ahead != 0.0 && self.seam <= 0.0 {
            // Nothing to keep in step with: back to where it belongs.
            self.jump(-self.ahead, desk.hop as f64 * 0.75);
        }
        let by = 1.0 / hop as f64;
        let speed = match s.had {
            Some(had) => (s.wants[0] / had[0]).max(s.wants[1] / had[1]),
            None => 1.0,
        };
        let rows = Reader::get().at(speed);
        for k in 0..hop {
            let x = k as f64 * by;
            let mut y = match self.ahead == 0.0 {
                true => [l[room as usize + k], r[room as usize + k]],
                false => read(rows, l, r, at(k, self.ahead)),
            };
            if self.seam > 0.0 {
                let was = read(rows, l, r, at(k, self.left));
                let t = (self.seam / self.long) as f32;
                let part = t * t * (3.0 - 2.0 * t);
                y = [0, 1].map(|s| y[s] + (was[s] - y[s]) * part);
                self.seam -= 1.0;
            }
            if let Some(had) = s.had {
                let f = had[0] + (had[1] - had[0]) * x;
                let to = s.wants[0] + (s.wants[1] - s.wants[0]) * x;
                let by = to / f - 1.0;
                self.ahead += by;
                self.left += by;
                let cycle = 1.0 / f;
                if self.seam <= 0.0 && self.ahead.abs() > 0.5 * cycle {
                    // One is enough, unless it is octaves from where it was;
                    // and then a seam as long would be several cycles behind.
                    let many = (self.ahead / cycle).round();
                    let many = if many == 0.0 {
                        self.ahead.signum()
                    } else {
                        many
                    };
                    self.jump(-cycle * many, SEAM * cycle / (to / f).max(1.0));
                }
            }
            let x = x as f32;
            let fade = match s.there {
                [true, true] => 1.0,
                [false, true] => desk.rise[k],
                _ => desk.rise[hop + k],
            };
            let g = [0, 1].map(|c| (s.gain[0][c] + (s.gain[1][c] - s.gain[0][c]) * x) * fade);
            sum.add(s.from + k as i64, [y[0] * g[0], y[1] * g[1]]);
        }
    }

    fn jump(&mut self, by: f64, long: f64) {
        self.left = self.ahead;
        self.ahead += by;
        if self.ahead.abs() < 1e-9 {
            self.ahead = 0.0;
        }
        self.seam = long.max(8.0);
        self.long = self.seam;
    }
}
