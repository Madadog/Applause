//! **What a robot has for a voice**: saws or squares at the pitches it is to
//! sing, with the voice put on them after ([`Plain::wear`](super::plain::Plain)).
//!
//! They are drawn as edges between the samples, so nothing folds down; and each
//! is as loud as its pitch needs for all of them to be equally dense.

use std::f32::consts::PI;

use super::tape::Tape;
use crate::retro::edge::{Kernel, Line, MOST as PIECE};

/// Notes at once, and saws to a note.
pub const TONES: usize = 8;
pub const UNISON: usize = 5;

/// One note of it for a hop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone {
    /// Cycles a sample, at either end.
    pub f: [f64; 2],
    pub gain: [f32; 2],
}

pub struct Buzz {
    turns: [[f32; UNISON]; TONES],
    had: [[f32; 2]; TONES],
    lines: [Line; 2],
    pub tapes: [Tape; 2],
    room: [Vec<f32>; 2],
}

impl Buzz {
    pub fn new(look: usize, hop: usize) -> Self {
        let _ = Kernel::get();
        Self {
            turns: std::array::from_fn(|t| {
                std::array::from_fn(|u| ((t * UNISON + u) as f32 * 0.618_034).fract())
            }),
            had: [[0.0; 2]; TONES],
            lines: [Line::SILENT, Line::SILENT],
            tapes: [Tape::new(2 * look), Tape::new(2 * look)],
            room: [vec![0.0; hop], vec![0.0; hop]],
        }
    }

    /// A hop of them, from sample `at` on: `many` to a note, `apart` semitones
    /// from the lowest to the highest and spread `wide` to the sides.
    pub fn run(
        &mut self,
        at: i64,
        tones: &[Tone; TONES],
        many: usize,
        apart: f32,
        wide: f32,
        square: bool,
    ) {
        let k = Kernel::get();
        let hop = self.room[0].len();
        self.room.iter_mut().for_each(|r| r.fill(0.0));
        let many = many.clamp(1, UNISON);
        let place = |u: usize| match many {
            1 => 0.0,
            _ => 2.0 * u as f32 / (many - 1) as f32 - 1.0,
        };
        // The one kind has twice the power at half the places.
        let kind = if square { 0.5f32.sqrt() } else { 1.0 };
        let each = kind / (many as f32).sqrt();
        for from in (0..hop).step_by(PIECE) {
            let n = PIECE.min(hop - from);
            for (t, tone) in tones.iter().enumerate() {
                let had = self.had[t];
                if tone.gain == [0.0; 2] && had == [0.0; 2] {
                    continue;
                }
                let x = |i: usize| (from + i) as f32 / hop as f32;
                for u in 0..many {
                    let tune = 2f32.powf(0.5 * apart * place(u) / 12.0);
                    let lean = place(u) * wide * if t % 2 == 0 { 1.0 } else { -1.0 };
                    let side = [(1.0 - lean).min(1.0), (1.0 + lean).min(1.0)];
                    let f = [tone.f[0] as f32 * tune, tone.f[1] as f32 * tune];
                    // The fewer harmonics the louder each.
                    let loud = each / f[1].max(1e-4).sqrt();
                    let turn = &mut self.turns[t][u];
                    let mut gain = [0.0f32; 2];
                    for i in 0..n {
                        let x = x(i);
                        let by = (f[0] + (f[1] - f[0]) * x).clamp(1e-4, 0.4);
                        for s in 0..2 {
                            gain[s] = loud * side[s] * (had[s] + (tone.gain[s] - had[s]) * x);
                        }
                        let was = *turn;
                        let level = match (square, was < 0.5) {
                            (false, _) => 0.5 - was,
                            (true, up) => 0.5 - f32::from(u8::from(!up)),
                        };
                        *turn += by;
                        let half = (square && was < 0.5 && *turn >= 0.5).then(|| (0.5 - was) / by);
                        let whole = (*turn >= 1.0).then(|| (1.0 - was) / by);
                        if whole.is_some() {
                            *turn -= 1.0;
                        }
                        for (line, gain) in self.lines.iter_mut().zip(gain) {
                            line.level(n)[i] += level * gain;
                            if let Some(t) = half {
                                line.step(k, i, t, -gain);
                            }
                            if let Some(t) = whole {
                                line.step(k, i, t, gain);
                            }
                        }
                    }
                }
            }
            for (line, room) in self.lines.iter_mut().zip(&mut self.room) {
                line.take(n, |i, y| room[from + i] = y);
            }
        }
        for (t, tone) in tones.iter().enumerate() {
            self.had[t] = tone.gain;
        }
        for (tape, room) in self.tapes.iter_mut().zip(&self.room) {
            tape.write(at, room);
        }
    }

    /// By how much a frequency is to be turned up for a saw to be as dense
    /// there as everywhere.
    #[inline]
    pub fn level(hz: f32, rate: f32) -> f32 {
        std::f32::consts::SQRT_2 * PI * hz / rate
    }
}
