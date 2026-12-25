//! **One voice's partials, made into sound**: frames out of the inverse
//! transform, crossfaded, read as fast as the pitch says; a bank of
//! oscillators beside them; and the noise.
//!
//! # Frames
//!
//! Every hop the voice says what each of its components is: its frequency as a
//! multiple of the pitch, and how loud it is on each side. One frame is made of
//! all of them ([`super::kernel`]) and read over two hops: rising over the
//! first while the frame before it falls, falling over the second. Each
//! component's phase is carried from frame to frame, so where two frames
//! overlap their sines are the same sine and the crossfade between them is a
//! straight line from one amplitude to the next: levels never step.
//!
//! # The pitch inside a frame
//!
//! A frame is made at the pitch the voice has when it is made, and the voice's
//! pitch goes on moving: vibrato, a bend, a glide. So a frame is not read one
//! sample a sample but as far as the pitch has gone, relative to its own, since
//! the frame began: at a fifth higher, a frame is read half as fast again. That
//! moves every partial of it with the pitch, sample by sample, and both frames
//! that sound at a moment are read at the pitch of that moment, so they stay
//! one sine. A bend within a frame is as smooth as one across many. Reading
//! between samples is [`super::warp`]'s; while the pitch stands still the
//! reading falls on whole samples and costs nothing.
//!
//! # Beginning a note
//!
//! The first frame of a note is not faded in: it is at its full height from its
//! first sample (its rising half is level). How a note begins is the voice's
//! envelope, which is applied to the samples, one by one, after all of this, so
//! an attack is as sharp as it is set however long a frame is.
//!
//! # The bank
//!
//! A note of a few components is played by oscillators alone, with no
//! transform at all; and in a low note those within the first bin or two
//! (Good, Best) are too, because they are the loudest and the least masked.
//! Both are played to the same timing, so a component passes from one to the
//! other between two frames without a seam.

use super::bank::{Bank, MOST as BANK};
use super::kernel::{inverse, unwrap, Inverse, Kernel, Ready, Spectrum};
use super::noise::{self, Noise};
use super::quality::{Quality, Setup, MOST};
use super::rough::{floor, fract};
use super::warp::Reading;
use crate::fft::Fft;

/// The longest stretch [`Engine::play`] is asked for at once.
pub const CHUNK: usize = 32;

/// What every voice of one quality shares: tables, the transforms and a place
/// to work. Voices are played one after the other, so one is enough.
pub struct Tools {
    pub setup: Setup,
    pub rate: f32,
    kernel: Kernel,
    inverse: Inverse,
    fft: Fft,
    reading: Reading,
    spectrum: Spectrum,
    zr: Vec<f32>,
    zi: Vec<f32>,
    /// Those components that go into the frame being made: their bins,
    /// phases at its middle, and amplitudes, gathered.
    gathered: [Vec<f32>; 4],
    ready: Ready,
    pub noise: noise::Tools,
}

impl Tools {
    pub fn new(quality: Quality, rate: f32) -> Tools {
        let setup = Setup::of(quality, rate);
        Tools {
            setup,
            rate,
            kernel: Kernel::new(setup.size, setup.window, setup.reach),
            inverse: Inverse::new(&setup),
            fft: Fft::new(setup.size),
            reading: Reading::new(setup.taps),
            spectrum: Spectrum::new(setup.size, setup.reach),
            zr: vec![0.0; setup.size],
            zi: vec![0.0; setup.size],
            gathered: std::array::from_fn(|_| vec![0.0; MOST]),
            ready: Ready::new(MOST),
            noise: noise::Tools::new(setup.hop),
        }
    }
}

/// A frame, once the window is divided out, and how it is being read.
#[derive(Clone)]
struct Frame {
    /// Both channels, `edge` samples either side of the middle.
    l: Vec<f32>,
    r: Vec<f32>,
    /// The pitch it was made at, in hertz.
    pitch: f32,
    /// Where it is being read, in samples from its middle.
    at: f64,
    /// The first of a note: level over its first hop.
    first: bool,
    sounds: bool,
}

/// One voice's partials. See the [module](self).
pub struct Engine {
    setup: Setup,
    edge: usize,
    /// Components that have sounded in this note.
    count: usize,
    /// What the voice says before each frame: a multiple of the pitch, and how
    /// loud on each side. For `0..count`, and nothing past it.
    pub ratio: Vec<f32>,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    /// The multiples of the last frame.
    was: Vec<f32>,
    /// Turns, at the beginning of the frame that is rising.
    phase: Vec<f32>,
    /// How loud the bank had each component at the end of the last hop.
    held: Vec<[f32; 2]>,
    frames: [Frame; 2],
    rising: usize,
    /// Samples since the rising frame began.
    age: usize,
    /// Turns of the fundamental since then.
    went: f64,
    bank: Bank,
    noise: Noise,
    started: bool,
}

impl Engine {
    /// Room for every quality at `rate`.
    pub fn new(rate: f32) -> Engine {
        let biggest = Quality::ALL
            .iter()
            .map(|q| super::kernel::edge(&Setup::of(*q, rate)))
            .max()
            .unwrap_or(0);
        let hop = Quality::ALL
            .iter()
            .map(|q| Setup::of(*q, rate).hop)
            .max()
            .unwrap_or(0);
        let frame = Frame {
            l: vec![0.0; 2 * biggest + 1],
            r: vec![0.0; 2 * biggest + 1],
            pitch: 1.0,
            at: 0.0,
            first: false,
            sounds: false,
        };
        Engine {
            setup: Setup::of(Quality::Good, rate),
            edge: biggest,
            count: 0,
            ratio: vec![0.0; MOST],
            left: vec![0.0; MOST],
            right: vec![0.0; MOST],
            was: vec![0.0; MOST],
            phase: vec![0.0; MOST],
            held: vec![[0.0; 2]; MOST],
            frames: [frame.clone(), frame],
            rising: 0,
            age: 0,
            went: 0.0,
            bank: Bank::default(),
            noise: Noise::new(hop),
            started: false,
        }
    }

    /// Begin a note at this quality, every component from the phase `phase`
    /// gives it (in turns), and the noise from `seed`.
    pub fn start(&mut self, setup: Setup, mut phase: impl FnMut(usize) -> f32, seed: u32) {
        self.setup = setup;
        self.edge = super::kernel::edge(&setup);
        self.count = 0;
        for (c, p) in self.phase.iter_mut().enumerate() {
            *p = phase(c);
        }
        self.held.fill([0.0; 2]);
        for f in &mut self.frames {
            f.sounds = false;
        }
        self.bank.clear();
        self.noise.start(setup.hop, seed);
        self.age = 0;
        self.went = 0.0;
        self.started = false;
    }

    pub fn setup(&self) -> &Setup {
        &self.setup
    }

    /// Whether a frame has to be made before the next sample.
    pub fn due(&self) -> bool {
        !self.started || self.age >= self.setup.hop
    }

    /// Samples until the next frame is due.
    pub fn left_in_hop(&self) -> usize {
        self.setup.hop - self.age
    }

    /// The phase component `c` is at now, in turns: for a voice that takes over
    /// another's partials.
    pub fn phase_of(&self, c: usize) -> f32 {
        fract(self.phase[c] + self.was[c] * self.went as f32)
    }

    /// Make the next frame of the first `count` components the voice has
    /// written, at `pitch` hertz. `reach` is the most the pitch may rise,
    /// as a multiple, before the frame after it is made: a partial that would
    /// then be over the top is left out. `noise` is the noise's power in each
    /// bin (a hop and one of them) and how far apart its sides are.
    pub fn frame(
        &mut self,
        tools: &mut Tools,
        count: usize,
        pitch: f32,
        reach: f32,
        noise: Option<(&[f32], f32)>,
    ) {
        debug_assert_eq!(tools.setup, self.setup);
        let setup = self.setup;
        let rate = tools.rate;
        let count = count.min(MOST);
        let first = !self.started;
        // Every phase on to the beginning of this frame: as far as the last
        // frame's multiple went, and where a multiple changes, so that the two
        // frames agree halfway through their crossfade.
        if self.started {
            let went = self.went as f32;
            let all = self.count.max(count);
            let (phase, was, ratio) =
                (&mut self.phase[..all], &self.was[..all], &self.ratio[..all]);
            for c in 0..all {
                phase[c] = fract(phase[c] + went * (1.5 * was[c] - 0.5 * ratio[c]));
            }
        }
        // What is no longer said is silent.
        for c in count..self.count {
            self.left[c] = 0.0;
            self.right[c] = 0.0;
            self.ratio[c] = self.was[c];
        }
        let all = self.count.max(count);
        self.count = all;

        let top = 0.47 * rate / (pitch * reach.max(1.0));
        let bins = setup.size as f32 / rate * pitch;
        let alone = count <= setup.few;
        let low = setup.crossover / bins;

        // The bank: those that leave it fade out of it, the rest fade in.
        let mut went_out = [0u16; BANK];
        let leaving = self.bank.len();
        went_out[..leaving].copy_from_slice(&self.bank.which[..leaving]);
        self.bank.clear();
        let mut banked = [false; MOST];
        for c in 0..all {
            let q = self.ratio[c];
            let loud = q < top && q > 0.0 && (self.left[c] != 0.0 || self.right[c] != 0.0);
            if !(alone || q < low) || !loud || self.bank.is_full() {
                continue;
            }
            banked[c] = true;
            let to = [self.left[c], self.right[c]];
            let from = match first {
                true => to,
                false => self.held[c],
            };
            self.bank.push(c, self.phase[c] + 0.25, q, from, to);
            self.held[c] = to;
        }
        for &c in &went_out[..leaving] {
            let c = c as usize;
            if !banked[c] && !self.bank.is_full() {
                let from = self.held[c];
                self.bank
                    .push(c, self.phase[c] + 0.25, self.was[c], from, [0.0; 2]);
                self.held[c] = [0.0; 2];
            }
        }

        // The transform: everything else that sounds.
        self.rising ^= 1;
        let k = tools.setup.reach;
        tools.spectrum.clear(setup.size, k);
        let half_turns = pitch * setup.hop as f32 / rate;
        // Those that go into the transform, gathered, with each phase at the
        // frame's middle, a hop after its beginning.
        let mut m = 0;
        let g = &mut tools.gathered;
        for c in 0..all {
            let q = self.ratio[c];
            let (l, r) = (self.left[c], self.right[c]);
            if banked[c] || q >= top || q <= 0.0 || (l == 0.0 && r == 0.0) {
                continue;
            }
            g[0][m] = q * bins;
            g[1][m] = self.phase[c] + q * half_turns;
            g[2][m] = l;
            g[3][m] = r;
            m += 1;
        }
        let any = m > 0;
        tools
            .ready
            .fill(&g[0][..m], &g[1][..m], &g[2][..m], &g[3][..m]);
        tools.spectrum.add_ready(&tools.kernel, &tools.ready);
        let frame = &mut self.frames[self.rising];
        frame.sounds = any;
        frame.pitch = pitch;
        frame.at = -(setup.hop as f64);
        frame.first = first;
        if any {
            let n = setup.size;
            let (zr, zi) = (&mut tools.zr[..n], &mut tools.zi[..n]);
            tools.spectrum.finish(zr, zi);
            inverse(&mut tools.fft, zr, zi);
            unwrap(&tools.inverse, zr, zi, &mut frame.l, &mut frame.r);
        }
        self.was[..all].copy_from_slice(&self.ratio[..all]);
        if let Some((power, apart)) = noise {
            self.noise.frame(&mut tools.noise, power, apart, first);
        } else if self.noise.sounds() {
            self.noise
                .frame(&mut tools.noise, &SILENCE[..=setup.hop], 0.0, first);
        }
        self.age = 0;
        self.went = 0.0;
        self.started = true;
    }

    /// Whether anything of the note is still to be heard from frames already
    /// made.
    pub fn sounds(&self) -> bool {
        self.frames.iter().any(|f| f.sounds) || !self.bank.is_empty() || self.noise.sounds()
    }

    /// The next `l.len()` samples (no more than [`CHUNK`], and not past the
    /// hop), the pitch going in a straight line from `from` hertz at the first
    /// to `to` at the one after the last. Partials are added to `l` and `r`,
    /// noise to `nl` and `nr`.
    #[allow(clippy::too_many_arguments)]
    pub fn play(
        &mut self,
        tools: &Tools,
        from: f32,
        to: f32,
        l: &mut [f32],
        r: &mut [f32],
        nl: &mut [f32],
        nr: &mut [f32],
    ) {
        let n = l.len();
        debug_assert!(n <= CHUNK && self.age + n <= self.setup.hop);
        let rate = tools.rate;
        let hop = self.setup.hop;
        // Turns of the fundamental before each sample.
        let mut turns = [0.0f32; CHUNK];
        let step = (to - from) / n as f32;
        let mut sum = 0.0f32;
        for (i, t) in turns[..n].iter_mut().enumerate() {
            *t = sum;
            sum += (from + step * i as f32) / rate;
        }
        let gone = sum;
        let mut ramp = [0.0f32; CHUNK];
        for (i, u) in ramp[..n].iter_mut().enumerate() {
            *u = (self.age + i) as f32 / hop as f32;
        }
        let edge = self.edge as f64;
        let span = 2 * self.edge - tools.reading.reach().1;
        let still_pitch = from == to;
        for k in 0..2 {
            let frame = &mut self.frames[k];
            if !frame.sounds {
                continue;
            }
            let rising = k == self.rising;
            let scale = (rate / frame.pitch) as f64;
            let base = frame.at + edge;
            let whole = base.floor();
            let still = still_pitch && from == frame.pitch && whole == base;
            let weight = |i: usize| match (rising, frame.first) {
                (true, false) => ramp[i],
                (true, true) => 1.0,
                (false, _) => 1.0 - ramp[i],
            };
            // A pitch that rose faster than any voice is played has read it
            // to its end: it stays there.
            let start = (whole as usize).min(span);
            if still {
                let (fl, fr) = (&frame.l[start..start + n], &frame.r[start..start + n]);
                for i in 0..n {
                    let w = weight(i);
                    l[i] += w * fl[i];
                    r[i] += w * fr[i];
                }
                frame.at += n as f64;
            } else {
                let frac = match start < span {
                    true => (base - whole) as f32,
                    false => 0.0,
                };
                let scale32 = scale as f32;
                // A pitch that rises faster than any voice is played would
                // read past the end: it is held at the end instead.
                let last = span.saturating_sub(start) as f32;
                for i in 0..n {
                    let p = (frac + turns[i] * scale32).min(last);
                    let j = floor(p);
                    let (a, b) = tools
                        .reading
                        .read(&frame.l, &frame.r, start + j as usize, p - j);
                    let w = weight(i);
                    l[i] += w * a;
                    r[i] += w * b;
                }
                frame.at += f64::from(gone) * scale;
            }
        }
        self.bank.play(&turns[..n], gone, &ramp, l, r);
        self.noise.play(nl, nr);
        self.age += n;
        self.went += f64::from(gone);
    }
}

/// No noise anywhere: for the frame after the last that had some.
static SILENCE: [f32; 4097] = [0.0; 4097];
