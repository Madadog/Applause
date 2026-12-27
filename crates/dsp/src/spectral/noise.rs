//! **Noise in bands**: breath, air, the chiff of a pipe and the scrape of a
//! bow, made as a spectrum like everything else.
//!
//! Each frame is a spectrum of how much noise there is in each bin with every
//! phase drawn at random, through a transform two hops long, under a sine
//! window. Two frames overlap at each sample and their windows' squares add up
//! to one, so noise that is a new draw every frame comes out as steady as the
//! old (X. Serra and J. Smith's residual, "Spectral modeling synthesis", CMJ
//! 14:4, 1990). It is not read faster or slower with the pitch, as the
//! partials are: noise has no phase to keep.
//!
//! The spectrum is power in each bin, put together by the voice from two kinds
//! of thing: bands of their own, each with its own envelope, and the noise
//! that partials carry with them, which is K. Fitz and L. Haken's
//! *bandwidth-enhanced* partial ("On the use of time-frequency reassignment in
//! additive sound modeling", JAES 50:11, 2002): some of a partial's energy
//! spread as noise around its frequency, so a flute is breathy where its
//! partials are.

use super::kernel::inverse;
use super::rough::{chance, cos_turns, sin_turns};
use crate::fft::Fft;
use crate::parts::wide::{on_path, Eight, Path};

/// What every voice's noise shares: the transform, and the window.
pub struct Tools {
    pub fft: Fft,
    /// The sine window over two hops.
    pub window: Vec<f32>,
    pub zr: Vec<f32>,
    pub zi: Vec<f32>,
    path: Path,
}

impl Tools {
    pub fn new(hop: usize) -> Tools {
        let n = 2 * hop;
        Tools {
            fft: Fft::new(n),
            window: (0..n)
                .map(|t| (std::f64::consts::PI * (t as f64 + 0.5) / n as f64).sin() as f32)
                .collect(),
            zr: vec![0.0; n],
            zi: vec![0.0; n],
            path: Path::best(),
        }
    }
}

/// A spectrum of `power` in each bin, every phase drawn from `draws`: the left
/// channel and the right as the two parts of one, `apart` as in
/// [`Noise::frame`].
///
/// A partial of amplitude `a` has a power of a²/2; a bin of the transform with
/// its mirror makes a sine twice as loud as its value.
#[inline(always)]
fn draw<E: Eight>(power: &[f32], apart: f32, draws: &mut u32, zr: &mut [f32], zi: &mut [f32]) {
    let hop = power.len() - 1;
    let n = 2 * hop;
    let same = E::all((1.0 - apart * apart).max(0.0).sqrt());
    let apart = E::all(apart);
    for from in (1..hop).step_by(8) {
        let many = 8.min(hop - from);
        let (mut loud, mut seeds) = ([0.0f32; 8], [0u32; 8]);
        for (k, p) in power[from..from + many].iter().enumerate() {
            // Where there is nothing, nothing is drawn.
            if *p > 0.0 {
                loud[k] = 0.5 * p;
                *draws = draws.wrapping_add(2);
            }
            seeds[k] = *draws;
        }
        let mut turns = [[0.0f32; 8]; 4];
        for (k, seed) in seeds.iter().enumerate() {
            let (a, b) = (chance(*seed), chance(seed ^ 0x5bd1_e995));
            turns[0][k] = cos_turns(a);
            turns[1][k] = sin_turns(a);
            turns[2][k] = cos_turns(b);
            turns[3][k] = sin_turns(b);
        }
        let m = E::of(&loud).sqrt();
        let (lr, li) = (m * E::of(&turns[0]), m * E::of(&turns[1]));
        let (or, oi) = (m * E::of(&turns[2]), m * E::of(&turns[3]));
        let (rr, ri) = (same * lr + apart * or, same * li + apart * oi);
        let (mut up, mut down) = ([[0.0f32; 8]; 2], [[0.0f32; 8]; 2]);
        (lr - ri).put(&mut up[0]);
        (li + rr).put(&mut up[1]);
        (lr + ri).put(&mut down[0]);
        (rr - li).put(&mut down[1]);
        zr[from..from + many].copy_from_slice(&up[0][..many]);
        zi[from..from + many].copy_from_slice(&up[1][..many]);
        for k in 0..many {
            zr[n - from - k] = down[0][k];
            zi[n - from - k] = down[1][k];
        }
    }
}

/// One voice's noise: two frames, one fading as the other rises.
#[derive(Clone)]
pub struct Noise {
    hop: usize,
    /// `[left, right]` of the frame on its way out and the one on its way in,
    /// windowed.
    frames: [[Vec<f32>; 2]; 2],
    rising: usize,
    age: usize,
    /// Whether the frame on its way out has anything in it.
    sounds: [bool; 2],
    draws: u32,
}

impl Noise {
    /// Room for a hop of up to `most` samples.
    pub fn new(most: usize) -> Noise {
        let frame = || [vec![0.0; 2 * most], vec![0.0; 2 * most]];
        Noise {
            hop: most,
            frames: [frame(), frame()],
            rising: 0,
            age: 0,
            sounds: [false; 2],
            draws: 0,
        }
    }

    /// From nothing, with hops of `hop` and its own draws from `seed`.
    pub fn start(&mut self, hop: usize, seed: u32) {
        self.hop = hop;
        self.sounds = [false; 2];
        self.age = 0;
        self.draws = seed;
    }

    /// Whether either frame has anything in it.
    pub fn sounds(&self) -> bool {
        self.sounds[0] || self.sounds[1]
    }

    /// The next frame, of `power` in each bin from nothing to the top (`hop +
    /// 1` of them), `apart` from 0 (the same both sides) to 1 (unrelated). The
    /// first frame of a note is at its full height from its first sample.
    pub fn frame(&mut self, tools: &mut Tools, power: &[f32], apart: f32, first: bool) {
        let hop = self.hop;
        let n = 2 * hop;
        self.rising ^= 1;
        self.age = 0;
        let quiet = power[..=hop].iter().all(|p| *p <= 0.0);
        self.sounds[self.rising] = !quiet;
        if quiet {
            return;
        }
        let (zr, zi) = (&mut tools.zr[..n], &mut tools.zi[..n]);
        zr.fill(0.0);
        zi.fill(0.0);
        let (power, draws) = (&power[..=hop], &mut self.draws);
        on_path!(
            tools.path,
            draw(power: &[f32], apart: f32, draws: &mut u32, zr: &mut [f32], zi: &mut [f32])
        );
        inverse(&mut tools.fft, zr, zi);
        let [l, r] = &mut self.frames[self.rising];
        for t in 0..n {
            let w = match first && t < hop {
                true => 1.0,
                false => tools.window[t],
            };
            l[t] = zr[t] * w;
            r[t] = zi[t] * w;
        }
    }

    /// Add the next `l.len()` samples, which must not go past the hop.
    pub fn play(&mut self, l: &mut [f32], r: &mut [f32]) {
        let (age, n) = (self.age, l.len());
        let hop = self.hop;
        for (k, sounds) in self.sounds.into_iter().enumerate() {
            if !sounds {
                continue;
            }
            // The rising frame is in its first hop, the other in its second.
            let at = age + if k == self.rising { 0 } else { hop };
            let [fl, fr] = &self.frames[k];
            for i in 0..n {
                l[i] += fl[at + i];
                r[i] += fr[at + i];
            }
        }
        self.age += n;
    }
}
