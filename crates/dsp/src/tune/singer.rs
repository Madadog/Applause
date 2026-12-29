//! **A voice put together again** at another pitch, from a [`Frame`].
//!
//! Harmonic `m` of the new pitch takes the place in the spectrum that harmonic
//! had, or whichever of the old ones was nearest to it: its colour, its phase
//! beside the pulse, and the breath to either side of it. So the formants stay
//! where they are because nothing in the spectrum has moved further than half a
//! harmonic, and the levels only have to be corrected by what the throat's
//! curve does over that distance. To move the formants is to look somewhere
//! else; to let them go with the pitch is to give each harmonic its own old
//! self again.
//!
//! Then every harmonic is turned by as many times the voice's own turn as its
//! number, so they are one pulse still, and the sum is read out at the pace that
//! gives the new pitch, wherever that goes in the meantime.

use std::f32::consts::TAU as TURN;
use std::f64::consts::TAU;

use super::frame::{back, back_alike, Frame, Way};
use super::tape::{read_all, Reader, REACH, RUN};
use crate::parts::wide::{on_path, Eight};

/// Two sides being added up, each by its place in the sound, from which they
/// are taken once nothing more will come to them.
pub struct Sum {
    sides: [Vec<f32>; 2],
    mask: usize,
}

impl Sum {
    pub fn new(at_least: usize) -> Self {
        let len = at_least.next_power_of_two();
        Self {
            sides: [vec![0.0; len], vec![0.0; len]],
            mask: len - 1,
        }
    }

    pub fn clear(&mut self) {
        self.sides.iter_mut().for_each(|s| s.fill(0.0));
    }

    #[inline]
    pub fn add(&mut self, at: i64, x: [f32; 2]) {
        let k = at as usize & self.mask;
        self.sides[0][k] += x[0];
        self.sides[1][k] += x[1];
    }

    /// [`add`](Self::add) for a stretch of them from `at` on, each side `x` times
    /// `by`.
    #[inline(always)]
    fn add_all(&mut self, at: i64, x: [&[f32]; 2], by: [&[f32]; 2]) {
        let k = at as usize & self.mask;
        for (side, (x, by)) in self.sides.iter_mut().zip(x.into_iter().zip(by)) {
            // Over the end of the ring and round again.
            let first = x.len().min(side.len() - k);
            let ((x, rest), (by, rest_by)) = (x.split_at(first), by.split_at(first));
            for ((to, x), by) in side[k..].iter_mut().zip(x).zip(by) {
                *to += x * by;
            }
            for ((to, x), by) in side.iter_mut().zip(rest).zip(rest_by) {
                *to += x * by;
            }
        }
    }

    /// What there is at `at`, and leave nothing.
    #[inline]
    pub fn take(&mut self, at: i64) -> [f32; 2] {
        let k = at as usize & self.mask;
        let x = [self.sides[0][k], self.sides[1][k]];
        self.sides[0][k] = 0.0;
        self.sides[1][k] = 0.0;
        x
    }
}

/// What shapes the throat of a voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throat {
    /// How many times higher the resonances are.
    pub formant: f32,
    /// The same again, for the low ones alone.
    pub low: f32,
    /// Whether they go with the pitch.
    pub follows: bool,
}

impl Throat {
    pub const OWN: Throat = Throat {
        formant: 1.0,
        low: 1.0,
        follows: false,
    };

    /// Where in the sound that came in to look for what is to be at `hz`, the
    /// pitch being `by` times what it was.
    #[inline]
    pub fn place(&self, hz: f32, by: f32) -> f32 {
        let mut at = hz / self.formant;
        if self.low != 1.0 {
            // All of it under 900 Hz and none over 2700.
            let x = ((hz / 900.0).max(1.0).ln() / 3f32.ln()).min(1.0);
            let part = 1.0 - x * x * (3.0 - 2.0 * x);
            at /= self.low.powf(part);
        }
        match self.follows {
            true => at / by,
            false => at,
        }
    }

    /// How many times wider it is than it was, the pitch being `by` times what
    /// that was.
    fn wide(&self, by: f32) -> f32 {
        match self.follows {
            true => self.formant * by,
            false => self.formant,
        }
    }

    pub fn is_own(&self) -> bool {
        self.formant == 1.0 && self.low == 1.0
    }
}

/// The pitch a voice is to have, in cycles a sample: a hop ago, at the moment
/// itself and a hop from now, and in straight lines between.
#[derive(Clone, Copy, Debug, Default)]
pub struct Path {
    pub before: f64,
    pub now: f64,
    pub after: f64,
}

/// How many harmonics remember what they were made from.
const KEPT: usize = 128;

/// Which of the voice's harmonics each of the new ones is made from, counted
/// from 1, and by how many radians it is still turned from how that one is.
///
/// Two harmonics either side of a resonance are half a turn apart, so to go
/// from one to the other at once is a hole in the sound; and where a new one
/// falls half way between two, a vibrato would do that all the time.
#[derive(Clone, Copy, Debug)]
struct Made {
    from: [u16; KEPT],
    off: [f32; KEPT],
}

impl Default for Made {
    fn default() -> Self {
        Self {
            from: [0; KEPT],
            off: [0.0; KEPT],
        }
    }
}

/// One voice being sung.
#[derive(Clone, Copy, Debug, Default)]
pub struct Singer {
    /// Where in its cycle it is at the moment of the next frame, in turns.
    turn: f64,
    sings: bool,
    gain: [f32; 2],
    made: Made,
}

/// Room to work in, shared by all of them.
pub struct Desk {
    pub hop: usize,
    pub rate: f32,
    /// The shorter of the two lengths a frame comes in, and the longer.
    pub ways: [Way; 2],
    pub re: Vec<f32>,
    pub im: Vec<f32>,
    /// For half of a spectrum.
    room: [Vec<f32>; 2],
    /// A rise and a fall a hop long each: any two in a row come to 1.
    pub rise: Vec<f32>,
}

impl Desk {
    pub fn new(rate: f32, look: usize, hop: usize) -> Self {
        let n = 2 * look;
        // Worked out once for everybody, and now is when there is time.
        let _ = Reader::get();
        // So that a stretch over the seam can be read in one piece.
        let room = n + 2 * REACH as usize;
        Self {
            hop,
            rate,
            ways: [Way::new(n / 2), Way::new(n)],
            re: vec![0.0; room],
            im: vec![0.0; room],
            room: [vec![0.0; n / 2 + 1], vec![0.0; n / 2 + 1]],
            rise: (0..2 * hop)
                .map(|k| (0.5 - 0.5 * (TAU * k as f64 / (2 * hop) as f64).cos()) as f32)
                .collect(),
        }
    }
}

/// How far a harmonic may be put before the breath beside it is let go: there
/// the window it was looked at through is nearly shut.
const FAR: f64 = 0.43;

/// How far from the harmonic it is made from one may be, in harmonics, before it
/// is made from another; and how many seconds it takes to come round to that.
const STAYS: f32 = 0.7;
const TURNS: f32 = 0.02;

impl Singer {
    pub fn stop(&mut self) {
        self.sings = false;
    }

    /// Where it will be at the next moment, whether or not it is heard.
    fn step(&mut self, path: &Path, hop: usize) -> f64 {
        let turn = self.turn;
        self.turn = turn + 0.5 * (path.now + path.after) * hop as f64;
        turn
    }

    /// Add this moment of it to `sum`, about sample `t`, so loud on each side.
    #[allow(clippy::too_many_arguments)]
    pub fn sing(
        &mut self,
        desk: &mut Desk,
        frame: &Frame,
        path: Path,
        throat: Throat,
        gain: [f32; 2],
        t: i64,
        sum: &mut Sum,
    ) {
        if !self.sings {
            // It sets out from where the voice is, so that one that is hardly
            // changed is hardly changed.
            self.turn = frame.turn;
            self.gain = gain;
            self.made = Made::default();
            self.sings = true;
        }
        let turn = self.step(&path, desk.hop);
        let was = std::mem::replace(&mut self.gain, gain);
        if gain == [0.0; 2] && was == [0.0; 2] {
            return;
        }
        let hop = desk.hop as f64;
        let widest = path.before.max(path.now).max(path.after) * hop;
        let whole = widest <= FAR * frame.q as f64;
        let turns = [turn, path.now];
        spread(desk, frame, turns, throat, whole, &mut self.made);
        let n = frame.n;
        let way = &mut desk.ways[usize::from(n > 4 * desk.hop)];
        match frame.one {
            true => back_alike(
                &mut way.real,
                &mut desk.room,
                &mut desk.re[..n],
                &desk.im[..n],
            ),
            false => back(&mut way.fft, &mut desk.re[..n], &mut desk.im[..n]),
        }
        let gains = [was, gain];
        on_path!(
            crate::parts::wide::Path::best(),
            lay(
                desk: &mut Desk,
                frame: &Frame,
                path: Path,
                gains: [[f32; 2]; 2],
                whole: bool,
                t: i64,
                sum: &mut Sum,
            )
        );
    }

    /// As it is, but its turn drawn gently towards the voice's own, where it
    /// goes at the same pitch and the two are heard together: by `most` turns.
    pub fn lean(&mut self, frame: &Frame, most: f64) {
        let off = frame.turn - self.turn;
        let off = off - off.round();
        self.turn += (0.3 * off).clamp(-most, most);
    }
}

/// Fill the desk with the spectrum of the new voice, which is `turn` into its
/// cycle and has `f` of them a sample.
fn spread(
    desk: &mut Desk,
    frame: &Frame,
    [turn, f]: [f64; 2],
    throat: Throat,
    whole: bool,
    made: &mut Made,
) {
    let (n, q) = (frame.n, frame.q);
    let (re, im) = (&mut desk.re[..n], &mut desk.im[..n]);
    re.fill(0.0);
    im.fill(0.0);
    let by = (f / frame.f) as f32;
    // As loud as before: a throat with fewer harmonics in it is quieter.
    let level = (by / throat.wide(by)).sqrt() / n as f32;
    let hz = f as f32 * desk.rate;
    let per = 1.0 / (frame.f as f32 * desk.rate);
    let most = ((0.485 / f) as usize).min((n / 2 - q / 2 - 1) / q);
    let last = 0.497 / frame.f as f32;
    // What reading it out will take off the top.
    let lost = Reader::get().lost(n as f64 / q as f64 * f);
    let slot = q as f32 / n as f32;
    // Harmonic by harmonic: how far each is to be turned, and back by how far
    // the one it is made from was.
    let step = |turns: f64| {
        let (s, c) = (TAU * turns.fract()).sin_cos();
        [c, s]
    };
    let (go, come) = (step(turn), step(-frame.turn));
    let (mut to, mut from, mut m) = (go, [1.0, 0.0], 0usize);
    // What is under the first harmonic is left as it is, if it stays there.
    let under = if whole { (q - 1) / 2 + 1 } else { 0 };
    for k in 0..under {
        re[k] = frame.re[k] / n as f32;
        im[k] = frame.im[k] / n as f32;
        if k > 0 {
            re[n - k] = frame.re[n - k] / n as f32;
            im[n - k] = frame.im[n - k] / n as f32;
        }
    }
    let side = if whole { q / 2 } else { 0 };
    let come_to = |m: usize| step(-frame.turn * m as f64);
    let still = (-(desk.hop as f32) / (TURNS * desk.rate)).exp();
    for h in 1..=most {
        let x = throat.place(h as f32 * hz, by) * per;
        if x > last {
            break;
        }
        let mut near = ((x + 0.5) as usize).clamp(1, frame.many);
        let mut over = [1.0, 0.0];
        if let Some(was) = made.from.get_mut(h) {
            let off = &mut made.off[h];
            *off *= still;
            let old = usize::from(*was);
            if old == 0 || old > frame.many {
                *off = 0.0;
            } else if (x - old as f32).abs() < STAYS {
                near = old;
            } else if old != near {
                let way = |m: usize| {
                    let (a, by) = (q * m, come_to(m));
                    let at = [f64::from(frame.re[a]), f64::from(frame.im[a])];
                    let at = times(at, by);
                    at[1].atan2(at[0]) as f32
                };
                let turned = *off + way(old) - way(near);
                *off = turned - (turned / TURN).round() * TURN;
            }
            *was = near as u16;
            if off.abs() > 1e-3 {
                let (s, c) = f64::from(*off).sin_cos();
                over = [c, s];
            } else {
                *off = 0.0;
            }
        }
        if m > near {
            (from, m) = (come_to(near), near);
        }
        while m < near {
            from = times(from, come);
            m += 1;
        }
        let gain = (frame.loud_at(x) - frame.had[near]).clamp(-9.0, 9.0) + lost(h as f32 * slot);
        let gain = level * gain.exp();
        let turn = times(times(to, from), over);
        let (c, s) = (gain * turn[0] as f32, gain * turn[1] as f32);
        for j in 0..=2 * side {
            // The bin half way to the next belongs to both.
            let half = match q % 2 == 0 && side > 0 && (j == 0 || j == 2 * side) {
                true => 0.5,
                false => 1.0,
            };
            let (c, s) = (c * half, s * half);
            let (a, b) = (q * near + j - side, q * h + j - side);
            re[b] += c * frame.re[a] - s * frame.im[a];
            im[b] += c * frame.im[a] + s * frame.re[a];
            let (a, b) = (n - a, n - b);
            re[b] += c * frame.re[a] + s * frame.im[a];
            im[b] += c * frame.im[a] - s * frame.re[a];
        }
        to = times(to, go);
        if h % 64 == 0 {
            // Kept from growing or shrinking by what each product rounds off.
            let long = to[0].hypot(to[1]);
            to = [to[0] / long, to[1] / long];
        }
    }
}

#[inline]
fn times(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// Read the desk out at the pace of `path`, a hop either side of `t`.
// `E` says which machine this copy is for.
#[allow(clippy::extra_unused_type_parameters)]
#[inline(always)]
fn lay<E: Eight>(
    desk: &mut Desk,
    frame: &Frame,
    path: Path,
    [was, gain]: [[f32; 2]; 2],
    whole: bool,
    t: i64,
    sum: &mut Sum,
) {
    let (n, q, hop) = (frame.n, frame.q, desk.hop);
    let window = &desk.ways[usize::from(n > 4 * hop)].window;
    // The middle is sample 0 and what is before it at the end: half of it is
    // moved so that the middle is in the middle.
    let half = n / 2;
    let sides = if frame.one { 1 } else { 2 };
    for side in [&mut desk.re, &mut desk.im].into_iter().take(sides) {
        let (a, rest) = side.split_at_mut(half);
        a.swap_with_slice(&mut rest[..half]);
        side.copy_within(0..2 * REACH as usize, n);
    }
    let per = n as f64 / q as f64;
    let rows = Reader::get().at(per * path.now);
    let (mut offs, mut at) = ([0.0f64; RUN], [0.0f64; RUN]);
    let (mut l, mut r) = ([0.0f32; RUN], [0.0f32; RUN]);
    for from in (0..2 * hop).step_by(RUN) {
        let many = RUN.min(2 * hop - from);
        // Either side of the moment the pitch goes in another straight line.
        let bend = match from < hop {
            true => path.now - path.before,
            false => path.after - path.now,
        };
        let first = from as i32 - hop as i32;
        let by = [0.5 * bend, 1.0 / hop as f64];
        let middle = half as f64 - (REACH - 1) as f64;
        for k in 0..RUN {
            let d = f64::from(first + k as i32);
            offs[k] = d * (path.now + by[0] * d * by[1]) * per;
            at[k] = middle + offs[k];
        }
        for at in &mut at[..many] {
            // Beyond either end it begins again, being so many whole periods.
            if *at < 0.0 || *at >= n as f64 {
                *at = at.rem_euclid(n as f64);
            }
        }
        let to = [&mut l[..many], &mut r[..many]];
        if frame.one {
            let [to, _] = to;
            read_all(rows, [&desk.re], &at[..many], [to]);
            r = l;
        } else {
            read_all(rows, [&desk.re, &desk.im], &at[..many], to);
        }
        // The window it was looked at through is taken off again. Without the breath
        // there is none on it: the harmonics alone go on for ever.
        let mut shape = [0.5f32; RUN];
        if whole {
            let mut near = [[0.0f32; RUN]; 3];
            for k in 0..many {
                let off = offs[k].abs() as f32;
                let whole = off as usize;
                near[0][k] = off - whole as f32;
                let two: &[f32; 2] = window[whole..whole + 2].first_chunk().unwrap();
                (near[1][k], near[2][k]) = (two[0], two[1]);
            }
            let [x, a, b] = near;
            for k in 0..RUN {
                shape[k] = (a[k] + (b[k] - a[k]) * x[k]).max(0.02);
            }
        }
        let rise: &[f32] = &desk.rise[from..from + many];
        let mut by = [[0.0f32; RUN]; 2];
        for k in 0..many {
            let w = rise[k] / shape[k];
            // From the gain it had to the one it has, over the first half.
            let x = ((from + k) as f32 / hop as f32).min(1.0);
            for s in 0..2 {
                by[s][k] = w * (was[s] + (gain[s] - was[s]) * x);
            }
        }
        let at = t + from as i64 - hop as i64;
        sum.add_all(
            at,
            [&l[..many], &r[..many]],
            [&by[0][..many], &by[1][..many]],
        );
    }
}
