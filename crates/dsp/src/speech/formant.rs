//! **The formant voice, and the tube**: a source of voice and one of noise,
//! through a throat.
//!
//! The throat of the first is a row of resonances, after D. H. Klatt, "Software
//! for a cascade/parallel formant synthesizer", JASA 67 (1980), and what became
//! of it at MIT and then in a grey box that read the weather. The voice and the
//! breath go through the resonances one after another, so the loudness of each
//! takes care of itself; a hiss is made at the front of the mouth and has its
//! own, side by side. Klatt's program ran at ten thousand samples a second with
//! five resonances and a new set of numbers every five milliseconds. Those are
//! the settings here: at a higher rate there are more of them, a kilohertz
//! apart, up to the top.
//!
//! The throat of the second is a *pipe* of short pieces, each of one width, with
//! a wave going up and one coming back and a part of each thrown back wherever
//! the width changes (J. L. Kelly and C. C. Lochbaum, "Speech synthesis", 1962,
//! on the machine that sang "Daisy Bell" the year before). What the widths are
//! is worked out from where the resonances should be (H. Wakita, "Direct
//! estimation of the vocal tract shape by inverse filtering", 1973). A pipe of
//! seventeen and a half centimetres in twenty pieces takes a wave a
//! twenty-thousandth of a second for each, there and back; a bigger throat is
//! the same pipe with a slower clock.

use applause_speech::{voice::OWN, Body, Now, Speaks};

use super::heard::{self, dense};
use super::mouth::{self, Frame, Hiss, FORMANTS, PEAKS};
use super::source::{Glottis, Noise, Notch, Ring};

/// The formant voice's own settings, by place in [`Now::own`].
pub mod own {
    /// Samples a second.
    pub const RATE: usize = 0;
    /// New numbers so many times a second; 0 for all the time.
    pub const FRAMES: usize = 1;
    /// How the voice sounds where it comes out: 0 a throat, 1 a train of plain
    /// pulses through a filter, as in 1980.
    pub const PULSE: usize = 2;
    /// The ring at three kilohertz that carries a singer over an orchestra.
    pub const RING: usize = 3;
}

/// The tube's.
pub mod tube {
    /// Pieces of pipe.
    pub const PIECES: usize = 0;
    /// How much is lost in the walls.
    pub const WALLS: usize = 1;
    /// How much is lost through the folds while they are open.
    pub const FOLDS: usize = 2;
    /// Seconds the tongue takes.
    pub const TONGUE: usize = 3;
}

/// What a voice goes through.
pub trait Throat: Send {
    /// Samples a second.
    fn rate(body: &Body, own: &[f32; OWN]) -> f32;
    /// How often it is given new numbers, how much of the source is plain
    /// pulses, and how much ring there is.
    fn ways(own: &[f32; OWN]) -> (f32, f32, f32);
    /// The resonances for the next `n` samples.
    fn tune(&mut self, rings: &[(f32, f32)], rate: f32, own: &[f32; OWN], n: usize);
    fn run(&mut self, x: f32, gate: f32) -> f32;
    fn clear(&mut self);
    fn settle(&mut self);
}

/// Resonances one after another.
#[derive(Default)]
pub struct Row {
    rings: [Ring; heard::MOST_RINGS],
    many: usize,
}

impl Throat for Row {
    fn rate(_: &Body, own: &[f32; OWN]) -> f32 {
        own[own::RATE]
    }

    fn ways(own: &[f32; OWN]) -> (f32, f32, f32) {
        (own[own::FRAMES], own[own::PULSE], own[own::RING])
    }

    fn tune(&mut self, rings: &[(f32, f32)], rate: f32, _: &[f32; OWN], _: usize) {
        for (r, (hz, wide)) in self.rings.iter_mut().zip(rings) {
            r.tune(*hz, *wide, rate);
        }
        self.many = rings.len();
        self.rings[self.many..].iter_mut().for_each(Ring::clear);
    }

    #[inline]
    fn run(&mut self, x: f32, _: f32) -> f32 {
        self.rings[..self.many].iter_mut().fold(x, |x, r| r.run(x))
    }

    fn clear(&mut self) {
        self.rings.iter_mut().for_each(Ring::clear);
    }

    fn settle(&mut self) {
        self.rings.iter_mut().for_each(Ring::settle);
    }
}

/// The most pieces of pipe.
pub const PIECES: usize = 2 * heard::MOST_RINGS;

/// A pipe of pieces.
pub struct Pipe {
    n: usize,
    /// How much is thrown back between each piece and the next: now, what is
    /// added every sample, and where it is going.
    k: [f32; PIECES],
    step: [f32; PIECES],
    to: [f32; PIECES],
    gain: [f32; 2],
    /// The wave that comes back.
    back: [f32; PIECES],
    walls: f32,
    folds: f32,
    fresh: bool,
}

impl Default for Pipe {
    fn default() -> Self {
        Self {
            n: 0,
            k: [0.0; PIECES],
            step: [0.0; PIECES],
            to: [0.0; PIECES],
            gain: [0.0; 2],
            back: [0.0; PIECES],
            walls: 1.0,
            folds: 0.0,
            fresh: true,
        }
    }
}

/// What is thrown back between the pieces of a pipe with these resonances, lips
/// first; and how loud it has to be fed for a steady push to come out as it went
/// in.
pub fn reflections(rings: &[(f32, f32)], rate: f32) -> ([f32; PIECES], usize, f32) {
    // In doubles: twenty of them multiplied out are small differences of large
    // numbers.
    let mut a = [0.0f64; PIECES + 1];
    a[0] = 1.0;
    let n = (2 * rings.len()).min(PIECES);
    let mut gain = 1.0;
    for (m, (hz, wide)) in rings.iter().take(n / 2).enumerate() {
        let (g, b, c) = super::source::ring(*hz, *wide, rate);
        gain *= g;
        for k in (1..=2 * m + 2).rev() {
            let two = if k >= 2 { a[k - 2] } else { 0.0 };
            a[k] -= f64::from(b) * a[k - 1] + f64::from(c) * two;
        }
    }
    // From the other end, a piece at a time.
    let mut out = [0.0; PIECES];
    for m in (1..=n).rev() {
        // Not a number, if it ever came to that, is a pipe of one width.
        let k = if a[m].is_finite() {
            a[m].clamp(-0.9995, 0.9995)
        } else {
            0.0
        };
        out[m - 1] = k as f32;
        let was = a;
        let d = 1.0 / (1.0 - k * k);
        for j in 1..m {
            a[j] = (was[j] - k * was[m - j]) * d;
        }
    }
    (out, n, gain)
}

/// How wide the throat is from the lips to the folds, for something to draw:
/// 1 for a pipe of one width.
pub fn shape(f: [f32; FORMANTS]) -> [f32; 20] {
    let rest = [3500.0, 4500.0, 5500.0, 6500.0, 7500.0, 8500.0, 9500.0];
    let rings: [(f32, f32); 10] = std::array::from_fn(|k| match k {
        k if k < FORMANTS => (f[k], 200.0),
        k => (rest[k - FORMANTS], 200.0),
    });
    let (k, ..) = reflections(&rings, 20_000.0);
    let mut area = 1.0f32;
    let mut out = [0.0; 20];
    for (n, out) in out.iter_mut().enumerate() {
        area *= (1.0 - k[n]) / (1.0 + k[n]);
        *out = area.clamp(0.01, 100.0);
    }
    let mean = (out.iter().map(|a| a.ln()).sum::<f32>() / 20.0).exp();
    out.map(|a| (a / mean).clamp(0.02, 20.0).sqrt())
}

impl Throat for Pipe {
    fn rate(body: &Body, own: &[f32; OWN]) -> f32 {
        let pieces = 2.0 * (own[tube::PIECES] * 0.5).round();
        1000.0 * pieces.clamp(8.0, PIECES as f32) / body.size.clamp(0.4, 2.5)
    }

    fn ways(_: &[f32; OWN]) -> (f32, f32, f32) {
        (0.0, 0.0, 0.0)
    }

    fn tune(&mut self, rings: &[(f32, f32)], rate: f32, own: &[f32; OWN], n: usize) {
        let (to, many, gain) = reflections(rings, rate);
        let seconds = n as f32 / rate;
        let near = match self.fresh || self.n != many {
            true => 1.0,
            false => 1.0 - (-seconds / own[tube::TONGUE].max(1e-4)).exp(),
        };
        if self.fresh || self.n != many {
            self.k = to;
            self.gain[0] = gain;
        }
        self.n = many;
        for k in 0..PIECES {
            // A pipe changes by its widths, which is by this.
            let wide = |k: f32| ((1.0 + k) / (1.0 - k)).ln();
            let back = |w: f32| (0.5 * w).tanh();
            self.to[k] = match near < 0.999 {
                true => back(wide(self.to[k]) + (wide(to[k]) - wide(self.to[k])) * near),
                false => to[k],
            };
            self.step[k] = (self.to[k] - self.k[k]) / n as f32;
        }
        // Loudness goes with the widths.
        let near = if self.fresh { 1.0 } else { near };
        self.gain[1] = (gain - self.gain[0]) * near / n as f32;
        self.walls = 1.0 - 0.06 * own[tube::WALLS];
        self.folds = 0.12 * own[tube::FOLDS];
        self.fresh = false;
    }

    #[inline]
    fn run(&mut self, x: f32, gate: f32) -> f32 {
        self.gain[0] += self.gain[1];
        let mut up = x * self.gain[0];
        let n = self.n;
        // What comes back to open folds is partly gone.
        let open = 1.0 - self.folds * gate;
        for m in (0..n).rev() {
            self.k[m] += self.step[m];
            let k = self.k[m];
            let back = self.back[m] * self.walls;
            up -= k * back;
            if m + 1 < n {
                let b = back + k * up;
                self.back[m + 1] = if m + 2 == n { b * open } else { b };
            }
        }
        self.back[0] = up;
        up
    }

    fn clear(&mut self) {
        self.back = [0.0; PIECES];
        self.fresh = true;
    }

    fn settle(&mut self) {
        // Where it was told to be, whatever the rounding.
        self.k = self.to;
        if self.back.iter().map(|b| b.abs()).sum::<f32>() < 1e-12 {
            self.back = [0.0; PIECES];
        }
    }
}

/// The formant voice, and the tube.
pub type Formant = Mouth<Row>;
pub type Tube = Mouth<Pipe>;

pub struct Mouth<T> {
    throat: T,
    glottis: Glottis,
    noise: Noise,
    nose: (Notch, Ring),
    dull: [f32; 2],
    hiss: [Ring; PEAKS],
    frame: Frame,
    /// Gains where the last piece ended.
    voice: f32,
    breath: f32,
    fric: f32,
    /// Seconds until the numbers change.
    due: f32,
    last_hiss: Hiss,
    pulse: [f32; 2],
    t: f32,
}

impl<T: Throat + Default> Mouth<T> {
    pub fn new(seed: u32) -> Self {
        Self {
            throat: T::default(),
            glottis: Glottis::new(seed),
            noise: Noise::new(seed ^ 0x5bd1_e995),
            nose: Default::default(),
            dull: [0.0; 2],
            hiss: Default::default(),
            frame: Frame::REST,
            voice: 0.0,
            breath: 0.0,
            fric: 0.0,
            due: 0.0,
            last_hiss: Frame::REST.noise,
            pulse: [0.0; 2],
            t: 0.0,
        }
    }

    /// The next `n` samples are to come out of this mouth.
    fn look(&mut self, now: &Now<'_>, rate: f32, n: usize) {
        let was = self.frame;
        self.frame = mouth::frame(now);
        // The flesh takes a moment too.
        let f = &mut self.frame;
        let near = 1.0 - (-(n as f32) / rate / 0.004).exp();
        f.dull = was.dull + (f.dull - was.dull) * near;
        f.nose = was.nose + (f.nose - was.nose) * near;
        for k in 0..FORMANTS {
            f.b[k] = was.b[k] + (f.b[k] - was.b[k]) * near;
        }
        let f = &self.frame;
        let (zero, pole) = heard::nose(f, &now.body);
        self.nose.0.tune(zero, 100.0, rate);
        self.nose.1.tune(pole, 100.0, rate);
        let noise = if f.hiss > 0.0 {
            f.noise
        } else {
            self.last_hiss
        };
        self.last_hiss = noise;
        let peaks = heard::peaks(&noise, &now.body, 0.47 * rate);
        for (r, (hz, wide, loud)) in self.hiss.iter_mut().zip(peaks) {
            r.tune_band(hz, wide, rate);
            r.a *= loud;
        }
    }
}

impl<T: Throat + Default> Speaks for Mouth<T> {
    fn rate(&self, body: &Body, own: &[f32; OWN]) -> f32 {
        T::rate(body, own)
    }

    fn begin(&mut self) {
        self.glottis.begin();
        self.nose.0.clear();
        self.nose.1.clear();
        self.throat.clear();
        self.hiss.iter_mut().for_each(Ring::clear);
        self.dull = [0.0; 2];
        (self.voice, self.breath, self.fric) = (0.0, 0.0, 0.0);
        self.due = 0.0;
        self.pulse = [0.0; 2];
        self.frame = Frame::REST;
    }

    fn speak(&mut self, now: &Now<'_>, out: &mut [f32]) {
        let rate = self.rate(&now.body, now.own);
        let (frames, plain, ring) = T::ways(now.own);
        let n = out.len();
        self.due -= n as f32 / rate;
        if self.due <= 0.0 {
            self.look(now, rate, n);
            let every = if frames >= 1.0 { 1.0 / frames } else { 0.0 };
            self.due = (self.due + every).max(0.0);
        }
        let (rings, many) = heard::resonances(&self.frame, &now.body, ring, 0.49 * rate);
        self.throat.tune(&rings[..many], rate, now.own, n);
        let f = self.frame;
        let body = &now.body;

        let mut v = [0.0; applause_speech::voice::MOST];
        let mut gate = [0.0; applause_speech::voice::MOST];
        let (v, gate) = (&mut v[..n], &mut gate[..n]);
        let [voice, breath, hiss] = heard::through(&f, body);
        if voice > 1e-4 || self.voice > 1e-4 {
            self.glottis.run(rate, now.hz, body, v, gate);
        } else {
            gate.fill(1.0);
        }
        if plain > 0.0 {
            self.pulses(now.hz[0], plain, rate, v);
        }
        // A shut mouth lets the bass through.
        let dull = (heard::dull(&f) / rate).min(0.45);
        let dull = 1.0 - (-2.0 * std::f32::consts::PI * dull).exp();
        let by = 1.0 / n as f32;
        let step = [
            (voice - self.voice) * by,
            (breath - self.breath) * by,
            (hiss - self.fric) * by,
        ];
        let nose = f.nose > 0.001;
        let white = dense(rate);
        for k in 0..n {
            self.voice += step[0];
            self.breath += step[1];
            self.fric += step[2];
            let mut x = v[k] * self.voice;
            self.dull[0] += (x - self.dull[0]) * dull;
            self.dull[1] += (self.dull[0] - self.dull[1]) * dull;
            x = if f.dull > 0.0 { self.dull[1] } else { x };
            x += self.noise.white() * white * self.breath * gate[k] * 0.32;
            if nose {
                x = self.nose.1.run(self.nose.0.run(x));
            }
            let y = self.throat.run(x, gate[k]);
            let air = self.noise.white() * white * self.fric;
            let mut h = air * self.last_hiss.flat * 1.6;
            for r in &mut self.hiss {
                h += r.run(air);
            }
            out[k] = 0.42 * y + 0.5 * h;
        }
        (self.voice, self.breath, self.fric) = (voice, breath, hiss);
        self.throat.settle();
        self.hiss.iter_mut().for_each(Ring::settle);
        self.nose.1.settle();
    }

    fn show(&self, to: &mut [f32]) -> usize {
        super::show(&self.frame, self.voice, to)
    }
}

impl<T> Mouth<T> {
    /// Klatt's own source: an impulse through a resonance at nothing hertz. It
    /// falls on a whole sample, as his did.
    fn pulses(&mut self, hz: f32, share: f32, rate: f32, v: &mut [f32]) {
        let period = rate / hz.max(10.0);
        let g = 1.0 - (-2.0 * std::f32::consts::PI * 110.0 / rate).exp();
        let mut last = self.pulse[1];
        for v in v {
            self.t += 1.0;
            let mut x = 0.0;
            if self.t >= period.round() {
                self.t = 0.0;
                x = 0.35 * rate / 110.0;
            }
            self.pulse[0] += (x - self.pulse[0]) * g;
            self.pulse[1] += (self.pulse[0] - self.pulse[1]) * g;
            let flow = self.pulse[1] - last;
            last = self.pulse[1];
            *v += (flow * 4.0 - *v) * share;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_rings_where_the_resonances_are() {
        let rings = [
            (700.0, 60.0),
            (1200.0, 70.0),
            (2500.0, 120.0),
            (3500.0, 200.0),
        ];
        let (k, n, gain) = reflections(&rings, 8000.0);
        assert_eq!(n, 8);
        let mut pipe = Pipe::default();
        let own = [0.0; OWN];
        pipe.tune(&rings, 8000.0, &own, 1);
        let mut row = Row::default();
        row.tune(&rings, 8000.0, &own, 1);
        assert!(k[..n].iter().all(|k| k.abs() < 1.0) && gain > 0.0);
        // A pipe without losses is the same filter as the row.
        for i in 0..2000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let (a, b) = (pipe.run(x, 0.0), row.run(x, 0.0));
            pipe.step = [0.0; PIECES];
            pipe.gain[1] = 0.0;
            assert!((a - b).abs() < 1e-3, "{i}: {a} {b}");
        }
    }

    #[test]
    fn a_throat_is_wide_where_the_vowel_has_it() {
        // Open in front and narrow behind for "ah", the other way for "ee".
        let front = |s: &[f32; 20]| s[2..8].iter().sum::<f32>();
        let behind = |s: &[f32; 20]| s[11..18].iter().sum::<f32>();
        let (ah, ee) = (
            shape([730.0, 1090.0, 2440.0]),
            shape([270.0, 2290.0, 3010.0]),
        );
        assert!(front(&ah) > 1.3 * behind(&ah), "{ah:?}");
        assert!(behind(&ee) > 1.3 * front(&ee), "{ee:?}");
    }
}
