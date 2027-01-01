//! **Sound into lines**: the filter bank that makes 32 bands of it, and the transform that
//! makes 18 lines of each, or three times 6 where something begins.

use std::f64::consts::PI;
use std::sync::OnceLock;

use super::tables::WINDOW;

/// Lines, and samples, of half a packet.
pub const LINES: usize = 576;
const BANDS: usize = 32;
const EACH: usize = LINES / BANDS;

/// How a half packet is cut, so that what is before an attack is not smeared over with what
/// comes after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cut {
    #[default]
    Long,
    /// From a long one to a short.
    Start,
    Short,
    Stop,
}

struct Tables {
    window: [f32; 512],
    /// Of every band, for the 64 sums of its window.
    bank: [[f32; 64]; BANDS],
    /// The transform of 36 samples into 18 for each cut but the short one, its window in it.
    long: [[[f32; 36]; EACH]; 4],
    short: [[f32; 12]; 6],
    /// What goes over between neighbouring bands, and stays.
    over: [(f32, f32); 8],
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Box<Tables>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let window = std::array::from_fn(|i| {
            let side = if i <= 256 { WINDOW[i] } else { WINDOW[512 - i] };
            let turned = i > 256 && i % 64 != 0;
            (if turned { -side } else { side }) as f32 / 65_536.0 / 32.0
        });
        let bank = std::array::from_fn(|k| {
            std::array::from_fn(|i| ((2 * k + 1) as f64 * (i as f64 - 16.0) * PI / 64.0).cos() as f32)
        });
        let line = |n: usize, i: usize, k: usize| {
            let turn = (2.0 * i as f64 + 1.0 + n as f64 / 2.0) * (2 * k + 1) as f64;
            (PI / (2 * n) as f64 * turn).cos() * 4.0 / n as f64
        };
        let sine = |n: usize, i: usize| (PI / n as f64 * (i as f64 + 0.5)).sin();
        let shape = |cut: usize, i: usize| match (cut, i) {
            (1, 18..24) | (3, 12..18) => 1.0,
            (1, 24..30) => sine(12, i - 18),
            (1, 30..) | (3, ..6) => 0.0,
            (3, 6..12) => sine(12, i - 6),
            _ => sine(36, i),
        };
        let long = std::array::from_fn(|cut| {
            std::array::from_fn(|k| {
                std::array::from_fn(|i| (line(36, i, k) * shape(cut, i)) as f32)
            })
        });
        let short = std::array::from_fn(|k| {
            std::array::from_fn(|i| (line(12, i, k) * sine(12, i)) as f32)
        });
        let over = [-0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037f64].map(|c| {
            let whole = (1.0 + c * c).sqrt();
            ((1.0 / whole) as f32, (c / whole) as f32)
        });
        Box::new(Tables { window, bank, long, short, over })
    })
}

/// One channel's way into lines.
pub struct Split {
    /// The last 512 samples, twice, so that they are always in a row.
    past: Vec<f32>,
    at: usize,
    /// Every band of the half packet before this one.
    before: [[f32; EACH]; BANDS],
}

impl Split {
    pub fn new() -> Self {
        Self { past: vec![0.0; 1_024], at: 0, before: [[0.0; EACH]; BANDS] }
    }

    /// The lines of what came the time before and this. Those of a short one are one of each
    /// of its three after the other.
    pub fn push(&mut self, sound: &[f32], cut: Cut) -> [f32; LINES] {
        let t = tables();
        let mut now = [[0.0f32; EACH]; BANDS];
        for (slot, new) in sound.chunks_exact(BANDS).enumerate() {
            for x in new {
                self.at = (self.at + 511) % 512;
                self.past[self.at] = *x;
                self.past[self.at + 512] = *x;
            }
            let past = &self.past[self.at..self.at + 512];
            let mut sums = [0.0f32; 64];
            for (past, window) in past.chunks_exact(64).zip(t.window.chunks_exact(64)) {
                for ((sum, x), w) in sums.iter_mut().zip(past).zip(window) {
                    *sum += x * w;
                }
            }
            for (k, (band, bank)) in now.iter_mut().zip(&t.bank).enumerate() {
                let x: f32 = sums.iter().zip(bank).map(|(s, c)| s * c).sum();
                // Every other band is the other way up.
                band[slot] = if k % 2 == 1 && slot % 2 == 1 { -x } else { x };
            }
        }

        let mut lines = [0.0f32; LINES];
        for ((lines, before), now) in lines.chunks_exact_mut(EACH).zip(&self.before).zip(&now) {
            let mut all = [0.0f32; 36];
            all[..EACH].copy_from_slice(before);
            all[EACH..].copy_from_slice(now);
            let sum = |x: &[f32], by: &[f32]| x.iter().zip(by).map(|(x, c)| x * c).sum::<f32>();
            if cut == Cut::Short {
                for (i, line) in lines.iter_mut().enumerate() {
                    let from = 6 + 6 * (i % 3);
                    *line = sum(&all[from..from + 12], &t.short[i / 3]);
                }
            } else {
                let long = &t.long[cut as usize];
                lines.iter_mut().zip(long).for_each(|(line, by)| *line = sum(&all, by));
            }
        }
        self.before = now;
        if cut != Cut::Short {
            for edge in (EACH..LINES).step_by(EACH) {
                for (i, (stays, goes)) in t.over.iter().enumerate() {
                    let (under, above) = (lines[edge - 1 - i], lines[edge + i]);
                    lines[edge - 1 - i] = under * stays + above * goes;
                    lines[edge + i] = above * stays - under * goes;
                }
            }
        }
        lines
    }
}
