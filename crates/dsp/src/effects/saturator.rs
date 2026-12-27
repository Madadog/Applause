//! **The saturator**: the sound bent through a curve, which is what adds
//! overtones to it.
//!
//! Bent as it comes, a loud high sound makes overtones that do not fit under
//! half the sample rate and fold back down as notes nobody played. [`Saturator
//! ::CLEAN`] does the bending at four times the rate instead, between two sets
//! of half-band filters, the dry sound going along so that the two can be
//! mixed. That has no latency to report, only a little phase at the very top.

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind};

use super::common::*;

/// The curves. All of them leave what is quiet as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    /// What it always was.
    Soft,
    /// Gives way sooner and never quite stops.
    Tape,
    /// One side before the other: even overtones as well as odd.
    Tube,
    /// Straight, and then flat.
    Clip,
    /// Over the top it comes back down.
    Fold,
}

impl Curve {
    pub const ALL: [Self; 5] = [Self::Soft, Self::Tape, Self::Tube, Self::Clip, Self::Fold];
    pub const NAMES: [&'static str; 5] = ["Soft", "Tape", "Tube", "Clip", "Fold"];

    pub fn at(v: f32) -> Self {
        Self::ALL[(v.max(0.0) as usize).min(4)]
    }

    /// The curve itself.
    #[inline]
    pub fn bend(self, x: f32) -> f32 {
        match self {
            Curve::Soft => x.tanh(),
            Curve::Tape => x / (1.0 + x * x).sqrt(),
            Curve::Tube => {
                // `tanh` about a point up its slope, moved back to nothing.
                const AT: f32 = 0.4;
                const UP: f32 = 0.379_948_96;
                ((x + AT).tanh() - UP) / (1.0 - UP * UP)
            }
            Curve::Clip => {
                // A cubic that is level where it stops.
                let x = x.clamp(-1.5, 1.5);
                x - x * x * x * (4.0 / 27.0)
            }
            Curve::Fold => x.sin(),
        }
    }
}

/// What is done about the loudness a drive adds: as much off as a middling
/// sound has gained.
pub fn give_back(curve: Curve, drive: f32) -> f32 {
    const MIDDLING: f32 = 0.25;
    let x = MIDDLING * drive;
    let out = 0.5 * (curve.bend(x) - curve.bend(-x));
    (MIDDLING / out.abs().max(0.05)).min(2.0)
}

/// The coefficients of a half-band filter made of all-passes: `N` of them, for
/// a transition `wide` of the higher rate. The classic elliptic design, as in
/// Laurent de Soras's HIIR.
fn half_band<const N: usize>(wide: f64) -> [f32; N] {
    use std::f64::consts::PI;
    let k = ((1.0 - wide * 2.0) * PI / 4.0).tan().powi(2);
    let root = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - root) / (1.0 + root);
    let e4 = e.powi(4);
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (N * 2 + 1) as f64;
    std::array::from_fn(|n| {
        let c = (n + 1) as f64;
        let sign = |i: i32| if i % 2 == 0 { 1.0 } else { -1.0 };
        let num: f64 = (0..12)
            .map(|i| {
                let turn = f64::from(2 * i + 1) * c * PI / order;
                sign(i) * q.powi(i * (i + 1)) * turn.sin()
            })
            .sum();
        let den: f64 = (1..12)
            .map(|i| sign(i) * q.powi(i * i) * (f64::from(2 * i) * c * PI / order).cos())
            .sum();
        let w = (num * q.powf(0.25) / (den + 0.5)).powi(2);
        let x = ((1.0 - w * k) * (1.0 - w / k)).sqrt() / (1.0 + w);
        ((1.0 - x) / (1.0 + x)) as f32
    })
}

/// Half of a filter that changes the rate by two: two chains of all-passes,
/// for both sides of the sound at once.
#[derive(Clone, Copy)]
struct Half<const N: usize> {
    c: [f32; N],
    x: [[f32; 2]; N],
    y: [[f32; 2]; N],
}

impl<const N: usize> Half<N> {
    fn new(wide: f64) -> Self {
        Self {
            c: half_band(wide),
            x: [[0.0; 2]; N],
            y: [[0.0; 2]; N],
        }
    }

    /// One sample down each chain: the even coefficients are the first's.
    #[inline]
    fn chains(&mut self, mut pair: [[f32; 2]; 2]) -> [[f32; 2]; 2] {
        for n in 0..N {
            let v = &mut pair[n & 1];
            for s in 0..2 {
                let y = self.c[n] * (v[s] - self.y[n][s]) + self.x[n][s];
                self.x[n][s] = v[s];
                self.y[n][s] = fd(y);
                v[s] = y;
            }
        }
        pair
    }

    /// One sample into two.
    #[inline]
    fn up(&mut self, x: [f32; 2]) -> [[f32; 2]; 2] {
        self.chains([x, x])
    }

    /// Two into one.
    #[inline]
    fn down(&mut self, [a, b]: [[f32; 2]; 2]) -> [f32; 2] {
        let [a, b] = self.chains([b, a]);
        [0, 1].map(|s| 0.5 * (a[s] + b[s]))
    }
}

/// Up to four times the rate and back.
#[derive(Clone, Copy)]
struct Over {
    up: (Half<8>, Half<4>),
    down: (Half<4>, Half<8>),
}

impl Over {
    fn new() -> Self {
        let (near, far) = (Half::new(0.03), Half::new(0.14));
        Self {
            up: (near, far),
            down: (far, near),
        }
    }

    #[inline]
    fn run(&mut self, x: [f32; 2], mut f: impl FnMut([f32; 2]) -> [f32; 2]) -> [f32; 2] {
        let twice = self.up.0.up(x);
        let back = twice.map(|x| {
            let four = self.up.1.up(x).map(&mut f);
            self.down.0.down(four)
        });
        self.down.1.down(back)
    }
}

pub struct Saturator {
    sr: f32,
    drive: f32,
    mix: f32,
    out_db: f32,
    curve: Curve,
    /// The curve it was, while it fades into the one it is.
    curve_was: Curve,
    curve_fade: Glide,
    clean: bool,
    tone: f32,
    /// Everything under this is left alone, in Hz.
    above: f32,
    auto: bool,
    /// Drive, mix, gain after, tone, how far over to the clean way it is, and
    /// what the bent part alone is turned down by.
    at: [Glide; 6],
    pace: Pace,
    over: Over,
    split: [f32; 2],
    split_hz: Glide,
    tilt: [f32; 2],
    still: [f32; 2],
    /// For how many samples nothing has gone in and nothing come out.
    empty: usize,
}

/// Samples until there is nothing left in the filters of [`Over`].
const LAST: usize = 2_048;

impl Saturator {
    pub const DRIVE: u32 = 0;
    pub const MIX: u32 = 1;
    pub const OUTPUT: u32 = 2;
    pub const CURVE: u32 = 3;
    pub const CLEAN: u32 = 4;
    pub const TONE: u32 = 5;
    pub const ABOVE: u32 = 6;
    pub const AUTO: u32 = 7;

    pub fn new() -> Self {
        let mut s = Self {
            sr: 48_000.0,
            drive: 2.0,
            mix: 1.0,
            out_db: 0.0,
            curve: Curve::Soft,
            curve_was: Curve::Soft,
            curve_fade: Glide::at(1.0),
            clean: false,
            tone: 0.0,
            above: 20.0,
            auto: false,
            at: [Glide::at(0.0); 6],
            pace: Pace::default(),
            over: Over::new(),
            split: [0.0; 2],
            split_hz: Glide::at(20.0),
            tilt: [0.0; 2],
            still: [0.0; 2],
            empty: 0,
        };
        s.aim();
        s
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        let auto = match self.auto {
            true => give_back(self.curve, self.drive),
            false => 1.0,
        };
        let to = [
            self.drive,
            self.mix,
            db2lin(self.out_db),
            self.tone,
            self.clean as u8 as f32,
            auto,
        ];
        for (at, to) in self.at.iter_mut().zip(to) {
            at.go(to, over);
        }
        self.split_hz.go(self.above, over);
        if self.curve != self.curve_was && self.curve_fade.still() && over == 0 {
            self.curve_was = self.curve;
        }
    }

    fn is_plain(&self) -> bool {
        self.curve == Curve::Soft
            && self.curve_was == Curve::Soft
            && !self.clean
            && !self.auto
            && self.tone == 0.0
            && self.split_hz.still()
            && self.split_hz.now() <= 20.0
            && self.at.iter().all(Glide::still)
    }

    /// Whether there is nothing left in it, and with nothing going in there
    /// will be nothing.
    fn is_empty(&self) -> bool {
        self.empty > LAST
            && [self.split, self.tilt, self.still] == [[0.0; 2]; 3]
            && self.curve_was == self.curve
            && self.curve_fade.still()
            && self.split_hz.still()
            && self.at.iter().all(Glide::still)
    }

    fn run_plain(&self, l: &mut [f32], r: &mut [f32]) {
        let [drive, mix, out, ..] = self.at.map(|g| g.now());
        let (dry, wet) = (1.0 - mix, mix);
        for s in l.iter_mut().chain(r.iter_mut()) {
            *s = (dry * *s + wet * (*s * drive).tanh()) * out;
        }
    }

    fn run_full(&mut self, l: &mut [f32], r: &mut [f32]) {
        use std::f32::consts::TAU;
        let pole = |hz: f32| 1.0 - (-TAU * hz / self.sr).exp();
        // Where the tone tips about, and what is too slow to be sound.
        let (pivot, rest) = (pole(900.0), pole(5.0));
        let uneven = self.curve == Curve::Tube || self.curve_was == Curve::Tube;
        for (l, r) in l.iter_mut().zip(r.iter_mut()) {
            let [drive, mix, out, tone, clean, auto] = self.at.each_mut().map(Glide::next);
            let x = [*l, *r];
            // The bottom goes round it, if it is asked to.
            let hz = self.split_hz.next();
            let mut low = [0.0; 2];
            if hz > 20.0 {
                let p = pole(hz) * ((hz - 20.0) / 20.0).min(1.0);
                for s in 0..2 {
                    self.split[s] = fd(self.split[s] + (x[s] - self.split[s]) * p);
                    low[s] = self.split[s] * ((hz - 20.0) / 20.0).min(1.0);
                }
            } else {
                self.split = [0.0; 2];
            }
            let top = [x[0] - low[0], x[1] - low[1]];

            let fade = match self.curve_fade.still() {
                true => 1.0,
                false => ease(self.curve_fade.next()),
            };
            let (is, was) = (self.curve, self.curve_was);
            let bend = |x: [f32; 2]| {
                x.map(|x| {
                    let mut y = is.bend(x * drive);
                    if fade < 1.0 {
                        let before = was.bend(x * drive);
                        y = before + (y - before) * fade;
                    }
                    (1.0 - mix) * x + mix * auto * y
                })
            };
            let mut y = [0.0; 2];
            if clean < 1.0 {
                y = bend(top);
            }
            if clean > 0.0 {
                let over = self.over.run(top, bend);
                let f = ease(clean);
                y = [0, 1].map(|s| y[s] + (over[s] - y[s]) * f);
            }
            if fade >= 1.0 {
                self.curve_was = self.curve;
            }

            for s in 0..2 {
                if uneven {
                    self.still[s] = fd(self.still[s] + (y[s] - self.still[s]) * rest);
                    y[s] -= self.still[s];
                }
                // Up to 6 dB more of one end and less of the other.
                self.tilt[s] = fd(self.tilt[s] + (y[s] - self.tilt[s]) * pivot);
                if tone != 0.0 {
                    let (down, up) = (db2lin(-6.0 * tone), db2lin(6.0 * tone));
                    y[s] = self.tilt[s] * down + (y[s] - self.tilt[s]) * up;
                }
            }
            *l = (y[0] + low[0]) * out;
            *r = (y[1] + low[1]) * out;
        }
        if !uneven {
            self.still = [0.0; 2];
        }
    }
}

impl Default for Saturator {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Saturator {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }
    fn name(&self) -> &str {
        "Saturator"
    }
    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(1.0);
        self.pace.prepare(self.sr);
        self.over = Over::new();
        (self.split, self.tilt, self.still) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        self.empty = 0;
        self.curve_fade = Glide::at(1.0);
        self.curve_was = self.curve;
        self.aim();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        let silent = is_silent(l) && is_silent(r);
        if silent && self.is_empty() {
            l.fill(0.0);
            r.fill(0.0);
        } else {
            match self.is_plain() {
                true => self.run_plain(l, r),
                false => self.run_full(l, r),
            }
            self.empty = match silent && is_silent(l) && is_silent(r) {
                true => self.empty.saturating_add(n),
                false => 0,
            };
        }
        self.pace.begun();
    }
    fn params(&self) -> Vec<ParamInfo> {
        let on = |v: bool| v as u8 as f32;
        vec![
            ParamInfo::new(Self::DRIVE, "drive", 1.0, 20.0, self.drive).log(),
            ParamInfo::new(Self::MIX, "mix", 0.0, 1.0, self.mix),
            ParamInfo::new(Self::OUTPUT, "output dB", -24.0, 24.0, self.out_db),
            ParamInfo::choice(Self::CURVE, "curve", &Curve::NAMES, self.curve as u8 as f32),
            ParamInfo::choice(Self::CLEAN, "oversampling", &["Off", "4x"], on(self.clean)),
            ParamInfo::new(Self::TONE, "tone", -1.0, 1.0, self.tone),
            ParamInfo::new(Self::ABOVE, "only above", 20.0, 1_000.0, self.above).log(),
            ParamInfo::choice(Self::AUTO, "auto gain", &["Off", "On"], on(self.auto)),
        ]
    }
    lands_as_it_did!(Self::OUTPUT);
    fn turn(&mut self, id: u32, value: f32) {
        match id {
            Self::DRIVE => self.drive = value.clamp(0.1, 50.0),
            Self::MIX => self.mix = value.clamp(0.0, 1.0),
            Self::OUTPUT => self.out_db = value.clamp(-24.0, 24.0),
            Self::CURVE => {
                let to = Curve::at(value);
                if to != self.curve {
                    self.curve_was = self.curve;
                    self.curve = to;
                    self.curve_fade = Glide::at(0.0);
                    self.curve_fade.go(1.0, self.pace.over());
                }
            }
            Self::CLEAN => self.clean = value >= 0.5,
            Self::TONE => self.tone = value.clamp(-1.0, 1.0),
            Self::ABOVE => self.above = value.clamp(20.0, 1_000.0),
            Self::AUTO => self.auto = value >= 0.5,
            _ => return,
        }
        self.aim();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_that_is_empty_rests_and_is_not_heard_to() {
        for curve in 0..5 {
            for more in [false, true] {
                let make = || {
                    let mut s = Saturator::new();
                    s.set_param(Saturator::CURVE, curve as f32);
                    if more {
                        s.set_param(Saturator::CLEAN, 1.0);
                        s.set_param(Saturator::TONE, 0.5);
                        s.set_param(Saturator::ABOVE, 200.0);
                    }
                    s.prepare(48_000.0, 512);
                    s
                };
                let of = format!("curve {curve}, more: {more}");
                resting_is_not_heard(&of, make, 4, |s| s.empty = 0, Saturator::is_empty);
            }
        }
    }
}
