//! **What a robot has for a voice**: saws or squares at the pitches it is to
//! sing, with the voice put on them after ([`Plain::wear`](super::plain::Plain)).
//!
//! They are drawn as edges between the samples, so nothing folds down; and each
//! is as loud as its pitch needs for all of them to be equally dense.

use std::f32::consts::PI;

use super::tape::Tape;
use crate::parts::wide::{on_path, Eight, Path, JUST_UNDER};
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

/// Everything that sounds, of all notes, in one row: eight go at once.
struct Voices {
    many: usize,
    /// Which saw of which note.
    of: [(usize, usize); MANY],
    turn: [f32; MANY],
    /// Cycles a sample, and by how much that is more at the end of the hop.
    f: [f32; MANY],
    rises: [f32; MANY],
    /// How loud on either side, likewise.
    gain: [[f32; MANY]; 2],
    swells: [[f32; MANY]; 2],
}

const MANY: usize = TONES * UNISON;
const EIGHTS: usize = MANY / 8;
const _: () = assert!(MANY.is_multiple_of(8));

impl Default for Voices {
    fn default() -> Self {
        // One that is not there is silent, and goes too slowly to come round.
        Self {
            many: 0,
            of: [(0, 0); MANY],
            turn: [0.0; MANY],
            f: [0.0; MANY],
            rises: [0.0; MANY],
            gain: [[0.0; MANY]; 2],
            swells: [[0.0; MANY]; 2],
        }
    }
}

/// The greatest number under a half.
const UNDER_HALF: f32 = 0.5 * JUST_UNDER;

#[inline(always)]
fn eights<E: Eight>(x: &[f32; MANY]) -> [E; EIGHTS] {
    let x = x.as_chunks::<8>().0;
    std::array::from_fn(|k| E::of(&x[k]))
}

/// A hop of all of them, into the `room`.
#[inline(always)]
fn draw<E: Eight>(all: &mut Voices, lines: &mut [Line; 2], room: &mut [Vec<f32>; 2], square: bool) {
    let kernel = Kernel::get();
    let hop = room[0].len();
    let (f, rises) = (eights::<E>(&all.f), eights::<E>(&all.rises));
    let gain = [eights::<E>(&all.gain[0]), eights::<E>(&all.gain[1])];
    let swells = [eights::<E>(&all.swells[0]), eights::<E>(&all.swells[1])];
    let mut turn = eights::<E>(&all.turn);
    let (one, half) = (E::all(1.0), E::all(0.5));
    let groups = all.many.div_ceil(8);
    for from in (0..hop).step_by(PIECE) {
        let n = PIECE.min(hop - from);
        for i in 0..n {
            let x = E::all((from + i) as f32 / hop as f32);
            let mut sums = [E::all(0.0); 2];
            for g in 0..groups {
                let by = (f[g] + rises[g] * x).within(1e-4, 0.4);
                let gains = [gain[0][g] + swells[0][g] * x, gain[1][g] + swells[1][g] * x];
                let was = turn[g];
                let level = match square {
                    false => half - was,
                    true => half.or(E::all(-0.5), was, half),
                };
                sums[0] = sums[0] + level * gains[0];
                sums[1] = sums[1] + level * gains[1];
                let now = was + by;
                turn[g] = now.or(now - one, now, one);
                let round = E::all(JUST_UNDER).any_less(now);
                let over = square && E::all(UNDER_HALF).any_less(now.where_less(was, half));
                if round || over {
                    let edges = Edges {
                        i,
                        was: was.each(),
                        by: by.each(),
                        gains: [gains[0].each(), gains[1].each()],
                        square,
                    };
                    edges.draw(kernel, lines);
                }
            }
            for (line, sum) in lines.iter_mut().zip(sums) {
                line.level(n)[i] += sum.each().iter().sum::<f32>();
            }
        }
        for (line, room) in lines.iter_mut().zip(room.iter_mut()) {
            line.take(n, |i, y| room[from + i] = y);
        }
    }
    for (to, turn) in all.turn.as_chunks_mut::<8>().0.iter_mut().zip(turn) {
        turn.put(to);
    }
}

/// Eight of them between sample `i` and the next, some of which jump there.
struct Edges {
    i: usize,
    was: [f32; 8],
    by: [f32; 8],
    gains: [[f32; 8]; 2],
    square: bool,
}

impl Edges {
    #[inline(never)]
    fn draw(&self, kernel: &Kernel, lines: &mut [Line; 2]) {
        for k in 0..8 {
            let (was, by) = (self.was[k], self.by[k]);
            let now = was + by;
            for (s, line) in lines.iter_mut().enumerate() {
                let gain = self.gains[s][k];
                if self.square && was < 0.5 && now >= 0.5 {
                    line.step(kernel, self.i, (0.5 - was) / by, -gain);
                }
                if now >= 1.0 {
                    line.step(kernel, self.i, (1.0 - was) / by, gain);
                }
            }
        }
    }
}

pub struct Buzz {
    path: Path,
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
            path: Path::best(),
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
        let many = many.clamp(1, UNISON);
        // One that is silent and was is left as it is.
        let heard = |t: usize| tones[t].gain != [0.0; 2] || self.had[t] != [0.0; 2];
        // The one kind has twice the power at half the places.
        let kind = if square { 0.5f32.sqrt() } else { 1.0 };
        let each = kind / (many as f32).sqrt();
        let mut all = Voices::default();
        for u in 0..many {
            let place = match many {
                1 => 0.0,
                _ => 2.0 * u as f32 / (many - 1) as f32 - 1.0,
            };
            let tune = 2f32.powf(0.5 * apart * place / 12.0);
            for t in (0..TONES).filter(|t| heard(*t)) {
                let (tone, had) = (&tones[t], self.had[t]);
                let lean = place * wide * if t % 2 == 0 { 1.0 } else { -1.0 };
                let side = [(1.0 - lean).min(1.0), (1.0 + lean).min(1.0)];
                let f = [tone.f[0] as f32 * tune, tone.f[1] as f32 * tune];
                // The fewer harmonics the louder each.
                let loud = each / f[1].max(1e-4).sqrt();
                let n = all.many;
                all.of[n] = (t, u);
                all.turn[n] = self.turns[t][u];
                (all.f[n], all.rises[n]) = (f[0], f[1] - f[0]);
                for s in 0..2 {
                    all.gain[s][n] = loud * side[s] * had[s];
                    all.swells[s][n] = loud * side[s] * (tone.gain[s] - had[s]);
                }
                all.many += 1;
            }
        }
        let voices = &mut all;
        let (lines, room) = (&mut self.lines, &mut self.room);
        on_path!(
            self.path,
            draw(
                voices: &mut Voices,
                lines: &mut [Line; 2],
                room: &mut [Vec<f32>; 2],
                square: bool,
            )
        );
        for ((t, u), turn) in all.of.iter().zip(&all.turn).take(all.many) {
            self.turns[*t][*u] = *turn;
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
