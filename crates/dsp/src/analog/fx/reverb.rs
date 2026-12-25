//! **A plate reverb**: a sheet of steel hung in a frame, a driver at its
//! middle and two pickups, its decay set by how near a felt damper is brought.
//! The EMT 140 of 1957 is the one everybody knows: bright, dense from its first
//! moment (a plate has no walls to come back from, so no early echoes), and
//! from about one second to five.
//!
//! It is modelled by the network Dattorro published for "the plate class"
//! ("Effect design, part 1", JAES 1997): four all-passes that smear the input,
//! then a figure of eight of two halves, each a wavering all-pass, a delay, a
//! damping pole, a second all-pass and a second delay, each half feeding the
//! other. The lengths, the coefficients and the fourteen output taps are his,
//! given there for a rate of 29 761 Hz and scaled here to whatever the rate is.
//! The decay knob sets how much each half keeps (its time in a full turn is
//! 0.36 s), the damping knob where the damping pole is, from 18 kHz down to 2.
//!
//! Qualities: **Eco** has no wavering and reads every tap where it falls;
//! **Good** is the network as published (its two all-passes waver by up to 16
//! samples of 29 761 Hz at about 1 Hz); **Best** wavers the two long delays as
//! well, with cubic reads, which takes the last ring out of a long tail.

use super::parts::{blend, flush, pc, share, sine, Line, Low, Phase, Take};
use super::{Knobs, Quality};

const DATTORRO_RATE: f32 = 29_761.0;
/// The four all-passes before the tank, and their coefficients.
const DIFFUSE: [(f32, f32); 4] = [(142.0, 0.75), (107.0, 0.75), (379.0, 0.625), (277.0, 0.625)];
/// Each half: wavering all-pass, delay, all-pass, delay.
const HALVES: [[f32; 4]; 2] = [
    [672.0, 4453.0, 1800.0, 3720.0],
    [908.0, 4217.0, 2656.0, 3163.0],
];
const DECAY_DIFFUSION_1: f32 = 0.70;
const DECAY_DIFFUSION_2: f32 = 0.50;
const EXCURSION: f32 = 16.0;
/// Seconds a half of the figure of eight takes, near enough.
const HALF_TURN: f32 = 0.3627;

/// Which line a tap reads: the half, and 1 for its first delay, 2 its second
/// all-pass, 3 its second delay.
type Tap = (usize, usize, f32, f32);
/// Dattorro's output taps, left then right: half, part, where, sign.
const LEFT: [Tap; 7] = [
    (0, 1, 266.0, 1.0),
    (0, 1, 2974.0, 1.0),
    (1, 2, 1913.0, -1.0),
    (1, 3, 1996.0, 1.0),
    (1, 1, 1990.0, -1.0),
    (0, 2, 187.0, -1.0),
    (0, 3, 1066.0, -1.0),
];
const RIGHT: [Tap; 7] = [
    (1, 1, 353.0, 1.0),
    (1, 1, 3627.0, 1.0),
    (0, 2, 1228.0, -1.0),
    (0, 3, 2673.0, 1.0),
    (0, 1, 2111.0, -1.0),
    (1, 2, 335.0, -1.0),
    (1, 3, 121.0, -1.0),
];

#[derive(Clone, Copy, Debug)]
pub(super) struct Plate {
    quality: Quality,
    rate: f32,
    scale: f32,
    pre: Line,
    bandwidth: Low,
    by_bandwidth: f32,
    diffuse: [Line; 4],
    /// Each half's four lines.
    lines: [[Line; 4]; 2],
    damp: [Low; 2],
    back: [f32; 2],
    wave: Phase,
}

impl Plate {
    pub(super) fn new(rate: f32, quality: Quality, _seed: u32, take: &mut Take) -> Self {
        let scale = rate / DATTORRO_RATE;
        let room =
            |n: f32, take: &mut Take| take.line((n * scale + 2.0 * EXCURSION * scale) as usize + 8);
        let mut diffuse = [Line::default(); 4];
        for (line, (n, _)) in diffuse.iter_mut().zip(DIFFUSE) {
            *line = room(n, take);
        }
        let mut lines = [[Line::default(); 4]; 2];
        for (half, lens) in lines.iter_mut().zip(HALVES) {
            for (line, n) in half.iter_mut().zip(lens) {
                *line = room(n, take);
            }
        }
        Plate {
            quality,
            rate,
            scale,
            pre: take.line((0.15 * rate) as usize + 8),
            bandwidth: Low::default(),
            by_bandwidth: share(14_000.0, rate),
            diffuse,
            lines,
            damp: [Low::default(); 2],
            back: [0.0; 2],
            wave: Phase::default(),
        }
    }

    pub(super) fn run(&mut self, mem: &mut [f32], k: &Knobs, l: &mut [f32], r: &mut [f32]) {
        let decay = k[0].clamp(0.2, 10.0);
        // Each half multiplies by it twice, as Dattorro's does.
        let keep = 10f32.powf(-1.5 * HALF_TURN / decay);
        let pre = (k[1].clamp(0.0, 150.0) * 0.001 * self.rate).max(1.0);
        let damp_hz = 18_000.0 * (2_000.0f32 / 18_000.0).powf(pc(k[2]).min(1.0));
        let by_damp = share(damp_hz.min(0.45 * self.rate), self.rate);
        let mix = pc(k[3]);
        let width = pc(k[4]).min(1.0);
        let s = self.scale;
        let (eco, best) = (self.quality == Quality::Eco, self.quality == Quality::Best);
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let x = 0.5 * (*l + *r);
            self.pre.push(mem, x);
            let mut v = self.pre.lin(mem, pre);
            if !eco {
                v = self.bandwidth.run(v, self.by_bandwidth);
            }
            for (line, (n, g)) in self.diffuse.iter_mut().zip(DIFFUSE) {
                v = allpass(line, mem, v, n * s, g);
            }
            let p = self.wave.step(1.0, self.rate);
            for half in 0..2 {
                let other = self.back[1 - half];
                let wobble = if eco {
                    0.0
                } else {
                    EXCURSION * s * (1.0 + sine(p + 0.25 * half as f32))
                };
                let [ap1, d1, ap2, d2] = &mut self.lines[half];
                let [n1, n2, n3, n4] = HALVES[half];
                let mut u = v + keep * other;
                u = wavering(ap1, mem, u, n1 * s + wobble, -DECAY_DIFFUSION_1, best);
                d1.push(mem, flush(u));
                let long_wobble = if best { 0.5 * wobble } else { 0.0 };
                u = read(d1, mem, n2 * s + long_wobble, best);
                u = self.damp[half].run(u, by_damp) * keep;
                u = allpass(ap2, mem, u, n3 * s, DECAY_DIFFUSION_2);
                d2.push(mem, flush(u));
                self.back[half] = read(d2, mem, n4 * s + long_wobble, best);
            }
            let tap = |taps: &[Tap; 7], mem: &[f32]| {
                taps.iter()
                    .map(|&(h, part, at, sign)| sign * self.lines[h][part].lin(mem, at * s))
                    .sum::<f32>()
            };
            let (wl, wr) = (0.6 * tap(&LEFT, mem), 0.6 * tap(&RIGHT, mem));
            let (mid, side) = (0.5 * (wl + wr), 0.5 * (wl - wr) * width);
            *l = blend(*l, mid + side, mix);
            *r = blend(*r, mid - side, mix);
        }
    }

    pub(super) fn tail(k: &Knobs) -> f32 {
        k[0].clamp(0.2, 10.0) + 0.001 * k[1].clamp(0.0, 150.0) + 0.1
    }
}

#[inline]
fn read(line: &Line, mem: &[f32], at: f32, cubic: bool) -> f32 {
    if cubic {
        line.cubic(mem, at)
    } else {
        line.lin(mem, at)
    }
}

/// Schroeder's all-pass around a line `n` samples long.
#[inline]
fn allpass(line: &mut Line, mem: &mut [f32], x: f32, n: f32, g: f32) -> f32 {
    let old = line.lin(mem, n - 1.0);
    let w = flush(x + g * old);
    line.push(mem, w);
    old - g * w
}

#[inline]
fn wavering(line: &mut Line, mem: &mut [f32], x: f32, n: f32, g: f32, cubic: bool) -> f32 {
    let old = read(line, mem, (n - 1.0).max(1.0), cubic);
    let w = flush(x + g * old);
    line.push(mem, w);
    old - g * w
}
