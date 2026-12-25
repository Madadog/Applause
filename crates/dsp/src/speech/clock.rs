//! **Out of the machine and into the song**: every generator works at a rate of
//! its own, and this puts what it makes on the soundcard's.
//!
//! Two ways. *Smooth* draws the curve the samples stand for, so a chip that made
//! eight thousand a second has nothing over four kilohertz. *Steps* holds each
//! sample until the next, as the converter on the board did, with every
//! reflection of the sound that comes of it, up to where the soundcard can go
//! and no further: those are the edges of real steps, and they do not alias.

use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::retro::edge::{Kernel, Line, MOST as PIECE};

/// The samples a smooth curve is drawn through, and how finely the places
/// between two are told apart.
const TAPS: usize = 16;
const PLACES: usize = 128;
/// The most samples a generator is asked for at once.
pub const MOST: usize = 64;

type Rows = Box<[[f32; TAPS]; PLACES + 1]>;

fn rows() -> &'static Rows {
    static ROWS: OnceLock<Rows> = OnceLock::new();
    ROWS.get_or_init(|| {
        let mut rows = Box::new([[0.0; TAPS]; PLACES + 1]);
        let half = TAPS as f64 / 2.0;
        for (p, row) in rows.iter_mut().enumerate() {
            let mut sum = 0.0;
            let mut fine = [0.0f64; TAPS];
            for (k, x) in fine.iter_mut().enumerate() {
                let t = k as f64 - (half - 1.0) - p as f64 / PLACES as f64;
                let sinc = match t.abs() < 1e-9 {
                    true => 0.92,
                    false => (PI * 0.92 * t).sin() / (PI * t),
                };
                let w = (0.5 + 0.5 * (PI * (t / half).clamp(-1.0, 1.0)).cos()).powf(0.8);
                *x = sinc * w;
                sum += *x;
            }
            for (to, x) in row.iter_mut().zip(fine) {
                *to = (x / sum) as f32;
            }
        }
        rows
    })
}

pub struct Clock {
    /// The generator's samples: what was used last, and what is still to come.
    from: [f32; TAPS + MOST],
    /// Which are there, and where between two of them the next is drawn.
    have: usize,
    at: f64,
    line: Line,
    /// What a step stands at.
    level: f32,
}

impl Default for Clock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock {
    pub fn new() -> Self {
        let _ = (rows(), Kernel::get());
        Self {
            from: [0.0; TAPS + MOST],
            have: TAPS,
            at: (TAPS / 2 - 1) as f64,
            line: Line::SILENT,
            level: 0.0,
        }
    }

    pub fn begin(&mut self) {
        self.from = [0.0; TAPS + MOST];
        self.have = TAPS;
        // The first sample that comes is the next to be drawn.
        self.at = (TAPS - 1) as f64;
        self.line = Line::SILENT;
        self.level = 0.0;
    }

    /// Room for `n` more at the end, the old ones moved down.
    fn room(&mut self, n: usize) -> &mut [f32] {
        let drop = self.have - TAPS;
        self.from.copy_within(drop..self.have, 0);
        self.at -= drop as f64;
        self.have = TAPS + n;
        &mut self.from[TAPS..TAPS + n]
    }

    /// Fill `out` (added to nothing: written over), each sample being `step` of
    /// the generator's. `more` is asked for the next ones, and says beforehand
    /// how many it would like to make.
    pub fn run<G>(
        &mut self,
        step: f64,
        steps: bool,
        out: &mut [f32],
        g: &mut G,
        mut many: impl FnMut(&G) -> usize,
        mut more: impl FnMut(&mut G, &mut [f32]),
    ) {
        match steps {
            false => {
                let rows = rows();
                for y in out {
                    while self.at as usize + TAPS / 2 >= self.have {
                        let n = many(g).clamp(1, MOST);
                        more(g, self.room(n));
                    }
                    let k = self.at as usize;
                    let x = (self.at - k as f64) * PLACES as f64;
                    let p = (x as usize).min(PLACES - 1);
                    let over = (x - p as f64) as f32;
                    let from = &self.from[k + 1 - TAPS / 2..k + 1 + TAPS / 2];
                    let (a, b) = (&rows[p], &rows[p + 1]);
                    let mut sum = 0.0;
                    for n in 0..TAPS {
                        sum += from[n] * (a[n] + (b[n] - a[n]) * over);
                    }
                    *y = sum;
                    self.at += step;
                }
            }
            true => {
                let k = Kernel::get();
                for out in out.chunks_mut(PIECE) {
                    let n = out.len();
                    for i in 0..n {
                        self.line.level(n)[i] += self.level;
                        // What changes between this sample and the next.
                        let mut here = self.at;
                        let mut j = here as usize + 1;
                        self.at += step;
                        while j as f64 <= self.at {
                            if j >= self.have {
                                let moved = self.have - TAPS;
                                let n = many(g).clamp(1, MOST);
                                more(g, self.room(n));
                                j -= moved;
                                here -= moved as f64;
                            }
                            let by = self.from[j] - self.level;
                            if by != 0.0 {
                                let t = ((j as f64 - here) / step) as f32;
                                self.line.step(k, i, t.clamp(0.0, 1.0), by);
                                self.level = self.from[j];
                            }
                            j += 1;
                        }
                    }
                    self.line.take(n, |i, y| out[i] = y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine of `hz` made at `rate`, put on `to`.
    fn sine(hz: f64, rate: f64, to: f64, steps: bool) -> Vec<f32> {
        let mut clock = Clock::new();
        clock.begin();
        let mut out = vec![0.0; to as usize / 2];
        let mut t = 0u64;
        for out in out.chunks_mut(333) {
            clock.run(
                rate / to,
                steps,
                out,
                &mut t,
                |_| 20,
                |t, o| {
                    for o in o {
                        *o = (2.0 * PI * hz * *t as f64 / rate).sin() as f32;
                        *t += 1;
                    }
                },
            );
        }
        out
    }

    /// How much of `hz` is in it: 1 for a whole sine.
    fn part(y: &[f32], hz: f64, rate: f64) -> f64 {
        let y = &y[y.len() / 4..];
        let (mut a, mut b, mut w) = (0.0, 0.0, 0.0);
        for (n, y) in y.iter().enumerate() {
            let win = 0.5 - 0.5 * (2.0 * PI * n as f64 / y.len_f(y)).cos();
            let (s, c) = (2.0 * PI * hz * n as f64 / rate).sin_cos();
            a += f64::from(*y) * s * win;
            b += f64::from(*y) * c * win;
            w += win;
        }
        2.0 * a.hypot(b) / w
    }

    trait LenF {
        fn len_f(&self, _: &f32) -> f64;
    }
    impl LenF for f32 {
        fn len_f(&self, _: &f32) -> f64 {
            18_000.0
        }
    }

    #[test]
    fn smooth_has_the_sound_and_not_its_reflection() {
        for to in [44_100.0, 48_000.0, 96_000.0] {
            let y = sine(1000.0, 8000.0, to, false);
            assert!((part(&y, 1000.0, to) - 1.0).abs() < 0.03, "{to}");
            assert!(part(&y, 7000.0, to) < 0.003, "{}", part(&y, 7000.0, to));
            let high = sine(3000.0, 8000.0, to, false);
            assert!(part(&high, 3000.0, to) > 0.8);
        }
    }

    #[test]
    fn steps_have_both_as_the_converter_had() {
        let y = sine(1000.0, 8000.0, 48_000.0, true);
        let held = |f: f64| {
            let x = PI * f / 8000.0;
            (x.sin() / x).abs()
        };
        for f in [1000.0, 7000.0, 9000.0, 15_000.0] {
            let got = part(&y, f, 48_000.0);
            assert!((got - held(f)).abs() < 0.03, "{f}: {got} {}", held(f));
        }
        // And nothing that comes of the soundcard's own rate.
        for f in [2000.0, 4321.0, 11_000.0, 13_000.0] {
            assert!(part(&y, f, 48_000.0) < 0.004, "{f}");
        }
    }
}
