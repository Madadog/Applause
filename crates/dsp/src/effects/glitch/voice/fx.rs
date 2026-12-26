//! **What is done to the sound of a slice**, rather than to where on the tape it
//! is read: crushed, swept, rung, cut, thrown to one side; and then the tone,
//! the shape and the side that every slice has.

use super::{bent, repeats, Voice};
use crate::effects::common::{ease, fd};
use crate::effects::glitch::treat::Kind;
use crate::effects::glitch::TICK;

/// The trapezoidal state-variable filter, both sides at once.
#[derive(Clone, Copy, Default)]
pub(super) struct Svf {
    pub memory: [[f32; 2]; 2],
}

/// What is let through by one: low, high or a band.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Pass {
    Low,
    High,
    Band,
}

impl Svf {
    #[inline]
    pub fn step(&mut self, x: [f32; 2], g: f32, k: f32, pass: Pass) -> [f32; 2] {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let (a2, a3) = (g * a1, g * g * a1);
        let [band, low] = &mut self.memory;
        let mut out = [0.0; 2];
        for s in 0..2 {
            let v3 = x[s] - low[s];
            let v1 = a1 * band[s] + a2 * v3;
            let v2 = low[s] + a2 * band[s] + a3 * v3;
            band[s] = fd(2.0 * v1 - band[s]);
            low[s] = fd(2.0 * v2 - low[s]);
            out[s] = match pass {
                Pass::Low => v2,
                Pass::High => x[s] - k * v1 - v2,
                Pass::Band => k * v1,
            };
        }
        out
    }
}

/// The tone knob, as it is from one sample to the next: a low pass and a high
/// pass in a row, one of which is always wide open.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::effects::glitch) struct Tone {
    /// Whether it is, or could be, anywhere but in the middle.
    pub on: bool,
    /// Each one's corner when it was last aimed, what that grows by each
    /// sample, and how many samples ago it was.
    pub g: [f32; 2],
    pub step: [f32; 2],
    pub since: usize,
}

impl Tone {
    /// As it is `n` samples on.
    pub fn after(self, n: usize) -> Self {
        Tone {
            since: self.since + n,
            ..self
        }
    }
}

/// Where the two filters of a tone knob at `t` are, from −1 to 1: the low pass
/// comes down from the top to the left of the middle, and the high pass up from
/// the bottom to the right.
pub fn tone_hz(t: f32) -> [f32; 2] {
    [
        20_000.0 * (8.0 * t.min(0.0)).exp2(),
        20.0 * (8.6 * t.max(0.0)).exp2(),
    ]
}

/// The filter's own measure of a corner at `hz`.
pub(in crate::effects::glitch) fn corner(hz: f32, rate: f32) -> f32 {
    (std::f32::consts::PI * hz.clamp(10.0, 0.45 * rate) / rate).tan()
}

/// The ring a comb rings in.
pub(super) struct Ring {
    pub all: Vec<[f32; 2]>,
    pub mask: usize,
    pub at: usize,
    /// How much of it is this slice's.
    pub filled: usize,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Crush {
    pub phase: f32,
    pub step: f32,
    pub levels: f32,
    pub held: [f32; 2],
}

impl Voice {
    pub(super) fn prepare_fx(&mut self) {
        let s = self.set;
        self.crush = Crush {
            phase: 1.0,
            step: 1.0,
            ..Crush::default()
        };
        let mut side = s.pan;
        match s.kind {
            Kind::Crush => {
                let top = 24_000f32.min(self.rate * 0.5);
                let hz = top * (s.rate / top).min(1.0).powf(s.amount);
                // At none of it nothing is left out.
                let hz = if s.amount < 0.01 { self.rate } else { hz };
                self.crush.step = (hz / self.rate).min(1.0);
                self.crush.levels = (15.0 + (s.bits - 16.0) * s.amount).exp2();
            }
            Kind::Filter => {
                let q = 0.707 * (4.5 * s.resonance).exp2();
                self.k = 1.0 / q;
                self.makeup = (self.k * 0.707).powf(0.4);
                self.pass = [Pass::Low, Pass::High, Pass::Band][s.filter.min(2)];
                if self.pass == Pass::Band {
                    self.makeup = 1.0;
                }
                self.filter = Svf::default();
            }
            Kind::Comb => {
                let most = self.ring.all.len() - 1;
                let long = ((s.comb * 0.001 * self.rate) as usize).clamp(1, most);
                let back = s.comb_feedback * s.amount.sqrt();
                self.comb = (long, back, (1.0 - back * back).sqrt());
                (self.ring.at, self.ring.filled) = (0, 0);
            }
            Kind::Pan => side += (2.0 * s.amount - 1.0) * s.pan_width,
            _ => {}
        }
        self.tone = [Svf::default(); 2];
        self.toned = false;
        self.run = 0;
        let side = side.clamp(-1.0, 1.0);
        self.sides = match side == 0.0 {
            true => [1.0; 2],
            false => {
                let turn = (side + 1.0) * std::f32::consts::FRAC_PI_4;
                [turn.cos(), turn.sin()].map(|g| g * std::f32::consts::SQRT_2)
            }
        };
    }

    /// The sweep's corner `u` samples in.
    pub(super) fn g_at(&self, u: i64) -> f32 {
        let s = &self.set;
        if s.kind != Kind::Filter {
            return 0.0;
        }
        let along = (u.max(0) as f32 / s.len as f32).min(1.0);
        let by = 2.0 * s.amount - 1.0;
        let down = match by > 0.0 {
            true => 1.0 - along,
            false => along,
        };
        // A high pass opens the other way.
        let way = if s.filter == 1 { 1.0 } else { -1.0 };
        let hz = s.filter_freq * (way * by.abs() * s.sweep * down).exp2();
        corner(hz.max(20.0), self.rate)
    }

    pub(super) fn treat(&mut self, out: &mut [[f32; 2]]) {
        match self.set.kind {
            Kind::Crush => {
                /// Added and taken away again, it leaves a whole number.
                const WHOLE: f32 = 12_582_912.0;
                let c = &mut self.crush;
                for x in out {
                    c.phase += c.step;
                    if c.phase >= 1.0 {
                        c.phase -= 1.0;
                        c.held = x.map(|x| {
                            let x = (x * c.levels).clamp(-4e6, 4e6);
                            ((x + WHOLE) - WHOLE) / c.levels
                        });
                    }
                    *x = c.held;
                }
            }
            Kind::Filter => {
                for x in out {
                    self.g += self.g_by;
                    let y = self.filter.step(*x, self.g, self.k, self.pass);
                    *x = [y[0] * self.makeup, y[1] * self.makeup];
                }
            }
            Kind::Comb => {
                let (long, back, level) = self.comb;
                let ring = &mut self.ring;
                for x in out {
                    let was = match ring.filled >= long {
                        true => ring.all[(ring.at + ring.all.len() - long) & ring.mask],
                        false => [0.0; 2],
                    };
                    let y = [0, 1].map(|s| fd(x[s] + was[s] * back));
                    ring.all[ring.at] = y;
                    ring.at = (ring.at + 1) & ring.mask;
                    ring.filled += 1;
                    *x = y.map(|y| y * level);
                }
            }
            _ => {}
        }
    }

    pub(super) fn tone(&mut self, tone: Tone, out: &mut [[f32; 2]]) {
        /// Samples it takes them to be all there, if there was a sound without
        /// them.
        const COMING: f32 = 64.0;
        if !std::mem::replace(&mut self.toned, true) {
            self.untoned = self.run;
            // As if the low pass had been hearing this all along.
            self.tone[0].memory = [[0.0; 2], out.first().copied().unwrap_or_default()];
        }
        let [a, b] = &mut self.tone;
        for (k, x) in out.iter_mut().enumerate() {
            let on = (tone.since + k + 1).min(TICK as usize) as f32;
            let [low, high] = [0, 1].map(|k| tone.g[k] + tone.step[k] * on);
            let y = a.step(*x, low, std::f32::consts::SQRT_2, Pass::Low);
            let y = b.step(y, high, std::f32::consts::SQRT_2, Pass::High);
            let since = (self.run + k as i64 + 1 - self.untoned) as f32 / COMING;
            *x = match self.untoned > 0 && since < 1.0 {
                true => [0, 1].map(|s| x[s] + (y[s] - x[s]) * ease(since)),
                false => y,
            };
        }
    }

    /// Everything about it that is only how loud it is, and on which side.
    pub(super) fn weigh(&mut self, out: &mut [[f32; 2]]) {
        let s = self.set;
        if self.is_tape() {
            for x in out.iter_mut() {
                self.level += self.level_by;
                *x = x.map(|x| x * self.level);
            }
        }
        let cut = matches!(s.kind, Kind::Gate | Kind::Silence);
        let plain = self.is_plain();
        let shaped = !plain && (s.fade_in > 0.0 || s.fade_out > 0.0 || s.length < 1.0);
        if cut || shaped {
            for (k, x) in out.iter_mut().enumerate() {
                let u = self.u + k as i64;
                let mut gain = if cut { self.open(u) } else { 1.0 };
                if shaped {
                    gain *= self.shape(u);
                }
                *x = x.map(|x| x * gain);
            }
        }
        if self.sides != [1.0; 2] && !plain {
            for x in out {
                *x = [x[0] * self.sides[0], x[1] * self.sides[1]];
            }
        }
    }

    /// How far a gate is open `u` samples in, or what is left of a slice that
    /// is silenced.
    fn open(&self, u: i64) -> f32 {
        let s = &self.set;
        let len = s.len as f32;
        let closed = |past: f32, over: f32| match over > 0.0 {
            true => 1.0 - ease((past / over).clamp(0.0, 1.0)),
            false => (past < 0.0) as u8 as f32,
        };
        if s.kind == Kind::Silence {
            let at = ((1.0 - s.amount) * len).round();
            return match at < 48.0 {
                true => 0.0,
                false => closed(u as f32 - at, (s.smooth as f32).min(at)),
            };
        }
        if u < 0 {
            return 1.0;
        }
        let gates = repeats(s.amount, s.gates);
        let one = len / gates as f32;
        let which = (u as f32 / one).floor();
        let into = u as f32 - which * one;
        let over = (s.smooth as f32).min(one * 0.5 * s.duty.min(1.0 - s.duty));
        let shut = closed(into - s.duty * one, over);
        // The next is open again by the time it begins.
        match which as usize + 1 < gates && over > 0.0 {
            true => shut.max(1.0 - closed(into - (one - over), over)),
            false => shut,
        }
    }

    /// How loud the slice is `u` samples in, by its own shape.
    fn shape(&self, u: i64) -> f32 {
        let s = &self.set;
        let (u, len) = (u.max(0) as f32, s.len as f32);
        let end = len * s.length;
        let mut gain = 1.0;
        let rise = s.fade_in * end;
        if u < rise {
            gain = bent(u / rise, s.curve);
        }
        let fall = s.fade_out * end;
        if fall > 0.0 && u > end - fall {
            gain *= bent(((end - u) / fall).max(0.0), s.curve);
        } else if s.length < 1.0 && u > end {
            let over = (s.smooth as f32).min(0.5 * (len - end));
            gain *= match over > 0.0 {
                true => 1.0 - ease(((u - end) / over).min(1.0)),
                false => 0.0,
            };
        }
        gain
    }
}
