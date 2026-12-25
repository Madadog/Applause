//! **The chip that spelled**: ten reflections, a chirp, and forty frames a
//! second.
//!
//! Texas Instruments' TMS5100 of 1978 (the Speak & Spell), the TMS5110 and the
//! TMS5220 (home computers and arcades) hold a lattice of ten stages, run at
//! eight thousand samples a second. Every twenty-five milliseconds there is a
//! frame of some fifty bits: how loud, what pitch, and ten reflections, each one
//! of a short list; between frames the chip slides there in eight steps. A
//! voiced cycle is a *chirp* of a few dozen samples out of a small memory, which
//! is easier on a loudspeaker than one sharp click; an unvoiced one is a coin
//! tossed every sample. See US patents 4,209,836 and 4,335,277 and the data
//! manual of the TMS5220. The lists below are in the first of them and, for the
//! later chips, were read from the silicon by D. Digshadow, S. Riddle and others
//! and published with MAME (BSD-3-Clause, F. Palazzolo, J. Burczynski, A. Giles,
//! J. Gevaryahu and Couriersud; the licence is in `MAME-LICENSE`, beside this).
//!
//! No recording and no word of any ROM is in here. What a frame should be is
//! worked out from the mouth, the way it was worked out from a recording then:
//! the spectrum, its autocorrelation, Durbin's recursion.

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::heard::{ahead, Heard};
use super::mouth::{self, Frame};

/// Its own settings.
pub mod own {
    pub const RATE: usize = 0;
    pub const FRAMES: usize = 1;
    /// 0 the list of 1978, 1 that of the later chips, 2 any number at all.
    pub const CODED: usize = 2;
    /// Whether it slides from frame to frame.
    pub const SLIDES: usize = 3;
    /// 0 the chirp of 1978, 1 the later one, 2 a click.
    pub const CHIRP: usize = 4;
    /// Whether the pitch is one of the list.
    pub const PITCH: usize = 5;
    pub const POLES: usize = 6;
    pub const BITS: usize = 7;
}

const POLES: usize = 10;
/// Where the spectrum is looked at.
const POINTS: usize = 48;

const ENERGY: [i32; 15] = [0, 1, 2, 3, 4, 6, 8, 11, 16, 23, 33, 47, 63, 85, 114];

#[rustfmt::skip]
const PITCH_OLD: [u8; 31] = [
    41, 43, 45, 47, 49, 51, 53, 55, 58, 60, 63, 66, 70, 73, 76, 79, 83, 87, 90,
    94, 99, 103, 107, 112, 118, 123, 129, 134, 140, 147, 153,
];
#[rustfmt::skip]
const PITCH_NEW: [u8; 63] = [
    15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33,
    34, 35, 36, 37, 38, 39, 40, 41, 42, 44, 46, 48, 50, 52, 53, 56, 58, 60, 62,
    65, 68, 70, 72, 76, 78, 80, 84, 86, 91, 94, 98, 101, 105, 109, 114, 118, 122,
    127, 132, 137, 142, 148, 153, 159,
];

/// The reflections there are, in 512ths.
type Lists = [&'static [i16]; POLES];

#[rustfmt::skip]
static OLD: Lists = [
    &[-501, -497, -493, -488, -480, -471, -460, -446, -427, -405, -378, -344, -305, -259, -206, -148,
      -86, -21, 45, 110, 171, 227, 277, 320, 357, 388, 413, 434, 451, 464, 474, 498],
    &[-349, -328, -305, -280, -252, -223, -192, -158, -124, -88, -51, -14, 23, 60, 97, 133,
      167, 199, 230, 259, 286, 310, 333, 354, 372, 389, 404, 417, 429, 439, 449, 506],
    &[-397, -365, -327, -282, -229, -170, -104, -36, 35, 104, 169, 228, 281, 326, 364, 396],
    &[-369, -334, -293, -245, -191, -131, -67, -1, 64, 128, 188, 243, 291, 332, 367, 397],
    &[-319, -286, -250, -211, -168, -122, -74, -25, 24, 73, 121, 167, 210, 249, 285, 318],
    &[-290, -252, -209, -163, -114, -62, -9, 44, 97, 147, 194, 238, 278, 313, 344, 371],
    &[-291, -256, -216, -174, -128, -80, -31, 19, 69, 117, 163, 206, 246, 283, 316, 345],
    &[-218, -133, -38, 59, 152, 235, 305, 361],
    &[-226, -157, -82, -3, 76, 151, 220, 280],
    &[-179, -122, -61, 1, 62, 123, 179, 231],
];

#[rustfmt::skip]
static NEW: Lists = [
    &[-501, -498, -497, -495, -493, -491, -488, -482, -478, -474, -469, -464, -459, -452, -445, -437,
      -412, -380, -339, -288, -227, -158, -81, -1, 80, 157, 226, 287, 337, 379, 411, 436],
    &[-328, -303, -274, -244, -211, -175, -138, -99, -59, -18, 24, 64, 105, 143, 180, 215,
      248, 278, 306, 331, 354, 374, 392, 408, 422, 435, 445, 455, 463, 470, 476, 506],
    &[-441, -387, -333, -279, -225, -171, -117, -63, -9, 45, 98, 152, 206, 260, 314, 368],
    &[-328, -273, -217, -161, -106, -50, 5, 61, 116, 172, 228, 283, 339, 394, 450, 506],
    &[-328, -282, -235, -189, -142, -96, -50, -3, 43, 90, 136, 182, 229, 275, 322, 368],
    &[-256, -212, -168, -123, -79, -35, 10, 54, 98, 143, 187, 232, 276, 320, 365, 409],
    &[-308, -260, -212, -164, -117, -69, -21, 27, 75, 122, 170, 218, 266, 314, 361, 409],
    &[-256, -161, -66, 29, 124, 219, 314, 409],
    &[-256, -176, -96, -15, 65, 146, 226, 307],
    &[-205, -132, -59, 14, 87, 160, 234, 307],
];

/// What is played at the beginning of every cycle: of 1978, later, and a click
/// as strong.
#[rustfmt::skip]
static CHIRPS: [&[i8]; 3] = [
    &[0, 42, -44, 50, -78, 18, 37, 20, 2, -31, -59, 2, 95, 90, 5, 15, 38, -4, -91, -91, -42, -35,
      -36, -4, 37, 43, 34, 33, 15, -1, -8, -18, -19, -17, -9, -10, -6, 0, 3, 2, 1],
    &[0, 3, 15, 40, 76, 108, 113, 80, 37, 38, 76, 68, 26, 50, 59, 19, 55, 26, 37, 31, 29],
    &[127],
];

/// How much of every frequency a chirp has, and all of it together.
struct Chirp {
    at: [f32; POINTS],
    power: f32,
}

fn chirps() -> &'static [Chirp; 3] {
    static ALL: OnceLock<[Chirp; 3]> = OnceLock::new();
    ALL.get_or_init(|| {
        CHIRPS.map(|c| Chirp {
            at: std::array::from_fn(|p| {
                let w = PI * (p as f32 + 0.5) / POINTS as f32;
                let (mut re, mut im) = (0.0, 0.0);
                for (n, y) in c.iter().enumerate() {
                    let (s, co) = (w * n as f32).sin_cos();
                    re += f32::from(*y) * co;
                    im += f32::from(*y) * s;
                }
                // What ten poles can make of it: not the holes.
                re.hypot(im).max(8.0)
            }),
            power: c.iter().map(|y| f32::from(*y).powi(2)).sum(),
        })
    })
}

/// `cos(w k)` at every point, for each lag.
fn cosines() -> &'static [[f32; POINTS]; POLES + 1] {
    static ALL: OnceLock<[[f32; POINTS]; POLES + 1]> = OnceLock::new();
    ALL.get_or_init(|| {
        std::array::from_fn(|k| {
            std::array::from_fn(|p| (PI * (p as f32 + 0.5) / POINTS as f32 * k as f32).cos())
        })
    })
}

/// What the chip is told forty times a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Told {
    energy: i32,
    /// Samples in a cycle; 0 for no voice.
    period: f32,
    k: [i32; POLES],
}

/// Durbin's recursion: the reflections of an autocorrelation, and what is left
/// of the power when they have had their share.
fn durbin(r: &[f32; POLES + 1], poles: usize) -> ([f32; POLES], f32) {
    let mut k = [0.0; POLES];
    let mut a = [0.0f32; POLES + 1];
    let mut left = 1.0f32;
    if r[0] <= 1e-18 {
        return (k, 1.0);
    }
    for m in 0..poles {
        let mut sum = r[m + 1] / r[0];
        for j in 0..m {
            sum += a[j] * r[m - j] / r[0];
        }
        let q = (-sum / left).clamp(-0.985, 0.985);
        k[m] = q;
        let was = a;
        for j in 0..m {
            a[j] = was[j] + q * was[m - 1 - j];
        }
        a[m] = q;
        left = (left * (1.0 - q * q)).max(1e-6);
    }
    (k, left)
}

fn nearest(list: &[i16], x: f32) -> i32 {
    let off = |v: &&i16| (f32::from(**v) - x).abs();
    let best = list.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
    i32::from(*best.unwrap_or(&0))
}

/// The frame that fits this mouth best.
fn analyse(f: &Frame, now: &Now<'_>, rate: f32) -> Told {
    let own = now.own;
    let hz = now.hz[1].max(20.0);
    let heard = Heard::under(f, &now.body, hz, 0.5 * rate);
    let chirp = &chirps()[(own[own::CHIRP] as usize).min(2)];
    let (mut voice, mut noise) = ([0.0f32; POINTS], [0.0f32; POINTS]);
    let wide = 0.5 * rate / POINTS as f32;
    let mut power = [0.0f32; 2];
    for p in 0..POINTS {
        let at = wide * (p as f32 + 0.5);
        voice[p] = (heard.voiced(at) / at).powi(2) * hz / (2.0 * PI * PI);
        noise[p] = heard.noisy(at).powi(2) * 2.0 / (3.0 * 22_050.0);
        power[0] += voice[p] * wide;
        power[1] += noise[p] * wide;
    }
    let mut told = Told::default();
    let voiced = power[0] > 0.6 * power[1];
    let total = power[0] + power[1];
    if total < 1e-8 {
        return told;
    }
    // Voice has the chirp in it already.
    for p in 0..POINTS {
        voice[p] += noise[p];
        if voiced {
            voice[p] *= chirp.power / chirp.at[p].powi(2);
        }
    }
    let cos = cosines();
    let mut r: [f32; POLES + 1] =
        std::array::from_fn(|k| cos[k].iter().zip(&voice).map(|(c, v)| c * v).sum());
    r[0] *= 1.0003;
    let poles = (own[own::POLES] as usize).clamp(1, POLES);
    // An unvoiced frame has only four.
    let (k, _) = durbin(&r, if voiced { poles } else { poles.min(4) });
    let lists = match own[own::CODED] as u32 {
        0 => Some(&OLD),
        1 => Some(&NEW),
        _ => None,
    };
    for n in 0..POLES {
        let x = k[n] * 512.0;
        told.k[n] = match lists {
            Some(l) if n < poles && k[n] != 0.0 => nearest(l[n], x),
            _ => x.round() as i32,
        };
    }
    // How strong it has to be driven for that loudness, now that the
    // reflections are what they are.
    let left: f32 = (told.k.iter())
        .map(|k| 1.0 - (*k as f32 / 512.0).powi(2))
        .product();
    let period = rate / hz;
    let drive = match voiced {
        true => chirp.power / period,
        false => 64.0 * 64.0,
    };
    let energy = (total * left / drive).sqrt() * 2048.0 * 8.0 * HOT;
    told.energy = match lists {
        Some(_) => {
            let list = ENERGY.map(|e| e as i16);
            nearest(&list, energy)
        }
        None => energy.min(400.0) as i32,
    };
    if voiced {
        told.period = match (own[own::PITCH] > 0.5, lists) {
            (true, Some(l)) => {
                let off = |p: &&u8| (f32::from(**p) / period).log2().abs();
                let list: &[u8] = if std::ptr::eq(l, &OLD) {
                    &PITCH_OLD
                } else {
                    &PITCH_NEW
                };
                let best = list.iter().min_by(|a, b| off(a).total_cmp(&off(b)));
                f32::from(*best.expect("there are some"))
            }
            _ => period,
        };
    }
    told
}

pub struct Chip {
    frame: Frame,
    was: Told,
    to: Told,
    is: Told,
    /// Samples into this frame.
    at: u32,
    t: f32,
    x: [i32; POLES],
    toss: u32,
    out: f32,
}

impl Chip {
    pub fn new(seed: u32) -> Self {
        let _ = (chirps(), cosines());
        Self {
            frame: Frame::REST,
            was: Told::default(),
            to: Told::default(),
            is: Told::default(),
            at: 0,
            t: 0.0,
            x: [0; POLES],
            toss: seed | 1,
            out: 0.0,
        }
    }
}

/// It is driven harder than the others, for a chip with so few bits has to be.
const HOT: f32 = 1.8;

/// How far each of the eight steps goes of what is left to go, as a shift: the
/// last one gets there.
const STEPS: [u32; 8] = [3, 3, 3, 2, 2, 1, 1, 0];

impl Speaks for Chip {
    fn rate(&self, _: &Body, own: &[f32; OWN]) -> f32 {
        own[own::RATE]
    }

    fn begin(&mut self) {
        (self.was, self.to, self.is) = Default::default();
        self.x = [0; POLES];
        self.at = 0;
        self.t = 0.0;
        self.out = 0.0;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let own = now.own;
        let rate = own[own::RATE];
        let long = (rate / own[own::FRAMES].max(1.0)).round().max(8.0) as u32;
        let step = (long / 8).max(1);
        let chirp = CHIRPS[(own[own::CHIRP] as usize).min(2)];
        let slides = own[own::SLIDES] > 0.5;
        let exact = own[own::PITCH] <= 0.5;
        let bits = own[own::BITS].clamp(2.0, 16.0);
        let half = 2f32.powf(bits - 1.0);
        for (i, out) in out.iter_mut().enumerate() {
            if self.at.is_multiple_of(step) {
                let n = self.at / step;
                if n == 0 {
                    // The next frame is where the mouth will be when this one
                    // is over.
                    self.was = self.to;
                    let later = ahead(now, i as f32 / rate + long as f32 / rate);
                    self.frame = mouth::frame(&later);
                    self.to = analyse(&self.frame, now, rate);
                    let changes = (self.was.period > 0.0) != (self.to.period > 0.0);
                    if !slides || changes || self.was.energy == 0 {
                        self.is = self.to;
                        // Out of silence it swells, at least.
                        if slides && self.was.energy == 0 {
                            self.is.energy = 0;
                        }
                    }
                }
                let shift = STEPS[(n as usize).min(7)];
                let near = |is: &mut i32, to: i32| *is += (to - *is) >> shift;
                near(&mut self.is.energy, self.to.energy);
                for (is, to) in self.is.k.iter_mut().zip(self.to.k) {
                    near(is, to);
                }
                self.is.period += (self.to.period - self.is.period) / (1 << shift) as f32;
            }
            self.at += 1;
            if self.at >= step * 8 {
                self.at = 0;
            }

            let x = if self.is.period > 0.0 {
                let k = self.t as usize;
                let y = |k: usize| chirp.get(k).map_or(0.0, |y| f32::from(*y));
                // On the sample, as it was, if the pitch is off the list too.
                let over = if exact { self.t.fract() } else { 0.0 };
                let before = k.checked_sub(1).map_or(0.0, y);
                let x = y(k) + (before - y(k)) * (1.0 - over).min(1.0) * f32::from(u8::from(exact));
                self.t += 1.0;
                if self.t >= self.is.period {
                    self.t -= self.is.period;
                    self.t = self.t.min(4.0);
                }
                x
            } else {
                for _ in 0..20 {
                    let b = self.toss ^ (self.toss >> 1) ^ (self.toss >> 3) ^ (self.toss >> 12);
                    self.toss = (self.toss >> 1) | ((b & 1) << 12);
                }
                if self.toss & 1 == 0 {
                    64.0
                } else {
                    -64.0
                }
            };
            let mut u = (self.is.energy as f32 * x / 8.0) as i32;
            for n in (0..POLES).rev() {
                u -= (self.is.k[n] * self.x[n]) >> 9;
                u = u.clamp(-8192, 8191);
                if n + 1 < POLES {
                    self.x[n + 1] = (self.x[n] + ((self.is.k[n] * u) >> 9)).clamp(-8192, 8191);
                }
            }
            self.x[0] = u;
            let y = (u as f32 / 2048.0).clamp(-1.0, 1.0);
            let y = match bits < 15.5 {
                true => (y * half).floor() / half,
                false => y,
            };
            *out = y / HOT;
        }
        // With nothing going in, the last bits go round for ever.
        if self.is.energy == 0 && self.to.energy == 0 {
            self.x.iter_mut().for_each(|x| *x -= x.signum());
        }
        self.out = self.is.energy as f32 / 114.0;
        let _ = TAU;
    }

    fn show(&self, to: &mut [f32]) -> usize {
        let n = super::show(&self.frame, self.out.min(1.0), to);
        let more = POLES.min(to.len().saturating_sub(n));
        for k in 0..more {
            to[n + k] = self.is.k[k] as f32 / 512.0;
        }
        n + more
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_go_up_and_are_as_long_as_their_bits() {
        for lists in [&OLD, &NEW] {
            for (l, bits) in lists.iter().zip([5, 5, 4, 4, 4, 4, 4, 3, 3, 3]) {
                assert_eq!(l.len(), 1 << bits);
                assert!(l.windows(2).all(|w| w[0] < w[1]));
            }
        }
    }

    #[test]
    fn reflections_are_found_again() {
        // The autocorrelation of one resonance.
        let (r, w) = (0.95f32, 0.9f32);
        let mut y = vec![0.0f32; 4000];
        let (mut a, mut b) = (0.0, 0.0);
        for (n, y) in y.iter_mut().enumerate() {
            *y = if n == 0 { 1.0 } else { 0.0 } + 2.0 * r * w.cos() * a - r * r * b;
            (b, a) = (a, *y);
        }
        let lag = |k: usize| y.iter().zip(&y[k..]).map(|(a, b)| a * b).sum::<f32>();
        let (k, _) = durbin(&std::array::from_fn(lag), POLES);
        assert!((k[1] - r * r).abs() < 0.01, "{k:?}");
        assert!(
            (k[0] + 2.0 * r * w.cos() / (1.0 + r * r)).abs() < 0.01,
            "{k:?}"
        );
        assert!(k[2..].iter().all(|k| k.abs() < 0.02), "{k:?}");
    }
}
