//! **What is not heard**: how much noise each band of a half packet can have in it, under
//! what else is there, and where something begins that noise must not run ahead of.
//!
//! After the second of the two models in the standard. How far noise has to be under a sound
//! goes by whether that is a tone, which hides little, or noise itself, which hides much; and
//! that by how well it could be told beforehand from the two moments before.

use std::f32::consts::TAU;

use super::split::LINES;

const SIZE: usize = 1_024;
const BINS: usize = SIZE / 2 + 1;
/// How much later the middle of the lines is than the middle of the last 1024 samples.
const LATE: usize = 304;

/// How far noise has to be under a tone, and under noise, in dB.
const UNDER_TONE: f32 = 20.0;
const UNDER_NOISE: f32 = 6.0;
/// And how much more at the bottom, which is nothing at the top.
const CARE: f32 = 14.0;

/// How far over what was before it something is that begins.
const ATTACK: f32 = 9.0;
/// How far under what was just there something is that has been cut off.
const CUT_OFF: f32 = 1_000.0;
/// Where one is listened for: pieces of a half packet.
const PIECES: usize = 6;

/// A little under half of a critical band, and what is in it.
struct Part {
    bins: std::ops::Range<usize>,
    /// How much further under noise is kept here, in dB.
    care: f32,
    /// What nobody hears by itself.
    least: f32,
    /// How much of each other part is heard in it.
    spread: Vec<(usize, f32)>,
}

fn bark(hz: f32) -> f32 {
    13.0 * (0.00076 * hz).atan() + 3.5 * (hz / 7_500.0).powi(2).atan()
}

/// What is just heard in silence, in dB, where full scale is as loud as it is ever likely to
/// be played.
fn silence(hz: f32) -> f32 {
    let k = (hz / 1_000.0).clamp(0.05, 16.0);
    3.64 * k.powf(-0.8) - 6.5 * (-0.6 * (k - 3.3).powi(2)).exp() + 0.001 * k.powi(4) - 100.0
}

/// One channel's ear.
pub struct Ear {
    window: Vec<f32>,
    parts: Vec<Part>,
    /// The last samples, as many as are needed.
    past: Vec<f32>,
    /// The spectra of the last two times, as they turn.
    last: [Vec<(f32, f32)>; 2],
    /// What was allowed in each part the time before.
    before: Vec<f32>,
    /// For attacks: what has the lows taken out, and how loud its last pieces were.
    high: [f32; 2],
    loud: f32,
    last_piece: f32,
    turns: Vec<(f32, f32)>,
}

impl Ear {
    pub fn new(rate: u32) -> Self {
        let hz = rate as f32 / SIZE as f32;
        let mut edges = vec![1];
        while *edges.last().expect("one") < BINS {
            let from = *edges.last().expect("one");
            let wide = (from + 1..BINS).find(|b| bark(*b as f32 * hz) - bark(from as f32 * hz) > 0.4);
            edges.push(wide.unwrap_or(BINS));
        }
        let middle = |k: usize| bark((edges[k] + edges[k + 1] - 1) as f32 / 2.0 * hz);
        let many = edges.len() - 1;
        let parts = (0..many).map(|k| {
            let bins = edges[k]..edges[k + 1];
            let least = bins.clone().map(|b| silence(b as f32 * hz)).fold(f32::MAX, f32::min);
            let spread: Vec<(usize, f32)> = (0..many)
                .map(|j| {
                    // Up from a sound it is hidden further than down from it.
                    let far = middle(k) - middle(j) + 0.474;
                    let db = 15.81 + 7.5 * far - 17.5 * (1.0 + far * far).sqrt();
                    (j, 10f32.powf(db / 10.0))
                })
                .filter(|(_, by)| *by > 1e-6)
                .collect();
            let all: f32 = spread.iter().map(|x| x.1).sum();
            let spread = spread.into_iter().map(|(j, by)| (j, by / all)).collect();
            // The lows are few lines, and cost next to nothing to have clean.
            let care = CARE * ((16.0 - middle(k)) / 14.0).clamp(0.0, 1.0);
            Part { care, least: 10f32.powf(least / 10.0) * bins.len() as f32, bins, spread }
        });
        let hann = |i: usize| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / SIZE as f32).cos();
        Self {
            window: (0..SIZE).map(hann).collect(),
            parts: parts.collect(),
            past: vec![0.0; SIZE + LATE],
            last: [vec![(0.0, 0.0); BINS], vec![(0.0, 0.0); BINS]],
            before: vec![f32::MAX; many],
            high: [0.0; 2],
            loud: 0.0,
            last_piece: 0.0,
            turns: (0..SIZE / 2)
                .map(|k| (-TAU * k as f32 / SIZE as f32).sin_cos())
                .map(|(s, c)| (c, s))
                .collect(),
        }
    }

    /// Whether something begins in this half packet.
    pub fn begins(&mut self, sound: &[f32]) -> bool {
        let mut found = false;
        for piece in sound.chunks_exact(LINES / PIECES) {
            let mut sum = 0.0;
            for x in piece {
                let high = x - 2.0 * self.high[0] + self.high[1];
                self.high = [*x, self.high[0]];
                sum += high * high;
            }
            found |= sum > ATTACK * self.loud && sum > 1e-5;
            // And what is cut off leaves nothing to hide noise either.
            found |= sum < self.last_piece / CUT_OFF && self.last_piece > 1e-5;
            self.last_piece = sum;
            self.loud = sum.max(0.6 * self.loud);
        }
        found
    }

    /// What nobody hears in each line, whatever else is there.
    pub fn least(rate: u32) -> [f32; LINES] {
        let hz = rate as f32 / 2.0 / LINES as f32;
        std::array::from_fn(|k| {
            let bins = SIZE as f32 / 2.0 / LINES as f32;
            10f32.powf(silence((k as f32 + 0.5) * hz) / 10.0) * bins
        })
    }

    /// How much noise there can be, and how much sound there is, line by line, at the
    /// place that the lines are of that come with this new half packet.
    pub fn hear(&mut self, sound: &[f32]) -> [(f32, f32); LINES] {
        self.past.drain(..LINES);
        self.past.extend_from_slice(sound);
        let now = self.spectrum();
        let many = self.parts.len();
        let (mut loud, mut vague) = (vec![0.0f32; many], vec![0.0f32; many]);
        for (k, part) in self.parts.iter().enumerate() {
            for b in part.bins.clone() {
                let (x, a, z) = (now[b], self.last[0][b], self.last[1][b]);
                let size = |c: (f32, f32)| (c.0 * c.0 + c.1 * c.1).sqrt();
                let (sx, sa, sz) = (size(x), size(a), size(z));
                // As far on in size and in turn as the time before.
                let guess = if sa > 1e-12 && sz > 1e-12 {
                    let by = (2.0 * sa - sz) / (sa * sa * sz);
                    let twice = (a.0 * a.0 - a.1 * a.1, 2.0 * a.0 * a.1);
                    (by * (twice.0 * z.0 + twice.1 * z.1), by * (twice.1 * z.0 - twice.0 * z.1))
                } else {
                    (0.0, 0.0)
                };
                let off = size((x.0 - guess.0, x.1 - guess.1)) / (sx + size(guess)).max(1e-12);
                loud[k] += sx * sx;
                vague[k] += sx * sx * off.min(1.0);
            }
        }
        let mut per_bin = [(0.0f32, 0.0f32); BINS];
        let mut allowed = vec![0.0f32; many];
        for (k, part) in self.parts.iter().enumerate() {
            let heard = |of: &[f32]| part.spread.iter().map(|(j, by)| of[*j] * by).sum::<f32>();
            let (all, vague) = (heard(&loud), heard(&vague));
            let tone = (-0.299 - 0.43 * (vague / all.max(1e-20)).max(1e-6).ln()).clamp(0.0, 1.0);
            let under = tone * UNDER_TONE + (1.0 - tone) * UNDER_NOISE + part.care;
            allowed[k] = all * 10f32.powf(-under / 10.0);
            // Not much more than a moment ago, or it is heard before what hides it.
            let can = allowed[k].min(4.0 * self.before[k]).max(part.least);
            let many = part.bins.len() as f32;
            per_bin[part.bins.clone()].fill((can / many, loud[k] / many));
        }
        per_bin[0] = per_bin[1];
        self.before = allowed;
        self.last.swap(0, 1);
        self.last[0] = now;
        std::array::from_fn(|line| per_bin[((line as f32 + 0.5) * (SIZE / 2) as f32 / LINES as f32) as usize])
    }

    /// The spectrum of the last 1024 samples: a sine at full scale is 1 in all its bins
    /// together, as it is in its lines.
    fn spectrum(&self) -> Vec<(f32, f32)> {
        let mut x = vec![(0.0f32, 0.0f32); SIZE];
        let bits = SIZE.trailing_zeros();
        for (i, (s, w)) in self.past.iter().zip(&self.window).enumerate() {
            x[i.reverse_bits() >> (usize::BITS - bits)] = (s * w * 3.27 / SIZE as f32, 0.0);
        }
        let mut half = 1;
        while half < SIZE {
            let step = SIZE / 2 / half;
            for from in (0..SIZE).step_by(2 * half) {
                for k in 0..half {
                    let ((c, s), (a, b)) = (self.turns[k * step], (x[from + k], x[from + k + half]));
                    let b = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                    x[from + k] = (a.0 + b.0, a.1 + b.1);
                    x[from + k + half] = (a.0 - b.0, a.1 - b.1);
                }
            }
            half *= 2;
        }
        x.truncate(BINS);
        x
    }
}

/// What can be in a short half packet beside what is there: three times as few lines hide
/// less well, and what begins hides nothing of what was before it.
pub fn short(loud: &[f32]) -> Vec<f32> {
    let many = loud.len() / 3;
    let at = |band: usize, w: usize| loud[3 * band + w];
    let mut out = vec![0.0; loud.len()];
    for band in 0..many {
        for w in 0..3 {
            let near = at(band, w)
                .max(0.03 * if band > 0 { at(band - 1, w) } else { 0.0 })
                .max(0.003 * if band + 1 < many { at(band + 1, w) } else { 0.0 });
            let before = if w > 0 { 0.1 * at(band, w - 1) } else { 0.0 };
            out[3 * band + w] = 0.12 * near.max(before) + 1e-10;
        }
    }
    out
}

