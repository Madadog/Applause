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

use super::over::RUN;
use super::parts::{blended, flush, mix_gains, pc, share, sine, Line, Low, Phase, Take};
use super::{Knobs, Quality};
use crate::parts::wide::Eight;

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

    // `E` says which machine this copy is for.
    #[allow(clippy::extra_unused_type_parameters)]
    #[inline(always)]
    pub(super) fn run<E: Eight>(
        &mut self,
        mem: &mut [f32],
        k: &Knobs,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let decay = k[0].clamp(0.2, 10.0);
        // Each half multiplies by it twice, as Dattorro's does.
        let keep = 10f32.powf(-1.5 * HALF_TURN / decay);
        let pre = (k[1].clamp(0.0, 150.0) * 0.001 * self.rate).max(1.0);
        let damp_hz = 18_000.0 * (2_000.0f32 / 18_000.0).powf(pc(k[2]).min(1.0));
        let by_damp = share(damp_hz.min(0.45 * self.rate), self.rate);
        let mix = mix_gains(pc(k[3]));
        let width = pc(k[4]).min(1.0);
        let s = self.scale;
        let (eco, best) = (self.quality == Quality::Eco, self.quality == Quality::Best);
        // No line is read nearer to its beginning than the second of the
        // all-passes is long: for as many samples as that, everything that comes
        // out of a line went into it before any of them, and each step of the
        // network can be done for all of them before the next.
        let long = ((DIFFUSE[1].0 * s) as usize)
            .saturating_sub(2)
            .clamp(1, RUN);
        for (l, r) in l.chunks_mut(long).zip(r.chunks_mut(long)) {
            let n = l.len();
            let mut wets = [[0.0f32; RUN]; 2];
            for (wet, taps) in wets.iter_mut().zip([&LEFT, &RIGHT]) {
                for &(h, part, at, sign) in taps {
                    let mut tap = [0.0f32; RUN];
                    self.lines[h][part]
                        .ahead(1)
                        .steady(mem, at * s, &mut tap[..n]);
                    for (wet, tap) in wet.iter_mut().zip(&tap) {
                        *wet += sign * tap;
                    }
                }
            }

            let mut room = [0.0f32; RUN];
            let v = &mut room[..n];
            for ((v, l), r) in v.iter_mut().zip(l.iter()).zip(r.iter()) {
                *v = 0.5 * (*l + *r);
            }
            // This one can be as short as a sample.
            for v in v.iter_mut() {
                self.pre.push(mem, *v);
                *v = self.pre.lin(mem, pre);
            }
            if !eco {
                for v in v.iter_mut() {
                    *v = self.bandwidth.run(*v, self.by_bandwidth);
                }
            }
            for (line, (n, g)) in self.diffuse.iter_mut().zip(DIFFUSE) {
                allpass(line, mem, v, n * s, g);
            }
            let mut p = [0.0f32; RUN];
            for p in &mut p[..n] {
                *p = self.wave.step(1.0, self.rate);
            }
            let mut wobbles = [[0.0f32; RUN]; 2];
            if !eco {
                for (half, wobble) in wobbles.iter_mut().enumerate() {
                    for (wobble, p) in wobble.iter_mut().zip(&p) {
                        *wobble = EXCURSION * s * (1.0 + sine(p + 0.25 * half as f32));
                    }
                }
            }
            // What each half gives the other, which is far down its last line.
            let mut backs = [[0.0f32; RUN]; 2];
            for half in 0..2 {
                let at = HALVES[half][3] * s;
                self.last_of(
                    mem,
                    half,
                    3,
                    at,
                    &wobbles[half],
                    best,
                    &mut backs[half][..n],
                );
            }
            for half in 0..2 {
                // The first half hears what the second gave a sample ago.
                let mut other = [0.0f32; RUN];
                match half {
                    0 => {
                        other[0] = self.back[1];
                        other[1..].copy_from_slice(&backs[1][..RUN - 1]);
                    }
                    _ => other = backs[0],
                }
                let wobble = &wobbles[half];
                let [n1, n2, n3, _] = HALVES[half];
                let mut room = [0.0f32; RUN];
                let u = &mut room[..n];
                for ((u, v), other) in u.iter_mut().zip(v.iter()).zip(&other) {
                    *u = v + keep * other;
                }
                let ap1 = &mut self.lines[half][0];
                match eco {
                    true => allpass(ap1, mem, u, n1 * s, -DECAY_DIFFUSION_1),
                    false => {
                        let mut at = [0.0f32; RUN];
                        for (at, wobble) in at.iter_mut().zip(wobble) {
                            *at = (n1 * s + wobble - 1.0).max(1.0);
                        }
                        let mut old = [0.0f32; RUN];
                        moving(ap1, mem, &at, best, &mut old[..n]);
                        around(ap1, mem, u, &old, -DECAY_DIFFUSION_1);
                    }
                }
                let mut next = [0.0f32; RUN];
                self.last_of(mem, half, 1, n2 * s, wobble, best, &mut next[..n]);
                for u in u.iter_mut() {
                    *u = flush(*u);
                }
                self.lines[half][1].push_all(mem, u);
                for (u, next) in u.iter_mut().zip(&next) {
                    *u = self.damp[half].run(*next, by_damp) * keep;
                }
                allpass(&mut self.lines[half][2], mem, u, n3 * s, DECAY_DIFFUSION_2);
                for u in u.iter_mut() {
                    *u = flush(*u);
                }
                self.lines[half][3].push_all(mem, u);
            }
            self.back = backs.map(|b| b[n - 1]);

            let [mut wl, mut wr] = wets;
            for (l, r) in wl.iter_mut().zip(&mut wr) {
                let (a, b) = (0.6 * *l, 0.6 * *r);
                let (mid, side) = (0.5 * (a + b), 0.5 * (a - b) * width);
                (*l, *r) = (mid + side, mid - side);
            }
            blended(l, &wl[..n], mix);
            blended(r, &wr[..n], mix);
        }
    }

    /// What is read `at` samples down a long line, as each of the next samples has
    /// just gone in. At Best it wavers half as far as the first all-pass does.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn last_of(
        &self,
        mem: &[f32],
        half: usize,
        part: usize,
        at: f32,
        wobble: &[f32; RUN],
        best: bool,
        to: &mut [f32],
    ) {
        let line = self.lines[half][part].ahead(1);
        match best {
            true => {
                let mut places = [0.0f32; RUN];
                for (place, wobble) in places.iter_mut().zip(wobble) {
                    *place = at + 0.5 * wobble;
                }
                moving(&line, mem, &places, true, to);
            }
            false => line.steady(mem, at, to),
        }
    }

    pub(super) fn tail(k: &Knobs) -> f32 {
        k[0].clamp(0.2, 10.0) + 0.001 * k[1].clamp(0.0, 150.0) + 0.1
    }
}

/// What `line` gives at each of these places, before each of the next samples is
/// pushed: they are all further down than there are samples.
#[inline(always)]
fn moving(line: &Line, mem: &[f32], at: &[f32; RUN], cubic: bool, to: &mut [f32]) {
    let n = to.len();
    let line = line.ahead(n - 1);
    let read = match cubic {
        true => line.cubics(mem, at, n),
        false => line.lins(mem, at, n),
    };
    to.copy_from_slice(&read[..n]);
}

/// Schroeder's all-pass around a line `n` samples long, which is more than there
/// are in `x`.
#[inline(always)]
fn allpass(line: &mut Line, mem: &mut [f32], x: &mut [f32], n: f32, g: f32) {
    let mut old = [0.0f32; RUN];
    line.steady(mem, n - 1.0, &mut old[..x.len()]);
    around(line, mem, x, &old, g);
}

/// The same, with what the line gives already read.
#[inline(always)]
fn around(line: &mut Line, mem: &mut [f32], x: &mut [f32], old: &[f32; RUN], g: f32) {
    let mut into = [0.0f32; RUN];
    for ((x, old), w) in x.iter_mut().zip(old).zip(&mut into) {
        *w = flush(*x + g * old);
        *x = old - g * *w;
    }
    line.push_all(mem, &into[..x.len()]);
}
