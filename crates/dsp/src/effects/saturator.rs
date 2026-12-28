//! **The saturator**: the sound bent through a curve, which is what adds
//! overtones to it.
//!
//! Bent as it comes, a loud high sound makes overtones that do not fit under
//! half the sample rate and fold back down as notes nobody played. [`Saturator
//! ::CLEAN`] puts it [`Through`] the curve instead, which leaves nothing of them
//! to hear. That is four samples late and says so ([`Plugin::latency`]), and
//! everything that goes round the curve waits as long, so that the two can be
//! mixed.

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind};

use super::common::*;
use crate::parts::curve::{Cubic, Leaning, Root, Sine, Tanh, Through, Wait, LATE};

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
            Curve::Tube => ((x + AT).tanh() - UP) / (1.0 - UP * UP),
            Curve::Clip => {
                // A cubic that is level where it stops.
                let x = x.clamp(-1.5, 1.5);
                x - x * x * x * (4.0 / 27.0)
            }
            Curve::Fold => x.sin(),
        }
    }

    /// The same for one side of a sound, with nothing folded back and [`LATE`].
    fn bend_clean(self, through: &mut Through, x: &mut [f32]) {
        match self {
            Curve::Soft => through.run(Tanh, x),
            Curve::Tape => through.run(Root, x),
            Curve::Tube => {
                through.run(Leaning(Tanh, AT), x);
                x.iter_mut().for_each(|x| *x *= 1.0 / (1.0 - UP * UP));
            }
            Curve::Clip => through.run(Cubic, x),
            Curve::Fold => through.run(Sine, x),
        }
    }
}

/// The tube is `tanh` about a point up its slope, moved back to nothing: where
/// that point is, and how high.
const AT: f32 = 0.4;
const UP: f32 = 0.379_948_96;

/// What is done about the loudness a drive adds: as much off as a middling
/// sound has gained.
pub fn give_back(curve: Curve, drive: f32) -> f32 {
    const MIDDLING: f32 = 0.25;
    let x = MIDDLING * drive;
    let out = 0.5 * (curve.bend(x) - curve.bend(-x));
    (MIDDLING / out.abs().max(0.05)).min(2.0)
}

/// What bends without folding back, and what keeps the rest beside it.
#[derive(Clone, Default)]
struct Clean {
    through: [Through; 2],
    /// Through the curve it was, while that fades out.
    before: [Through; 2],
    /// The sound as it came, and what goes round it all.
    top: [Wait; 2],
    low: [Wait; 2],
}

/// Samples at once.
const CHUNK: usize = 32;
type Sides = [[f32; CHUNK]; 2];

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
    way: Clean,
    /// Whether it is late: whether it was to be clean before its first block.
    late: bool,
    begun: bool,
    split: [f32; 2],
    split_hz: Glide,
    tilt: [f32; 2],
    still: [f32; 2],
    /// For how many samples nothing has gone in and nothing come out.
    empty: usize,
}

/// Samples until there is nothing left in [`Clean`].
const LAST: usize = 64;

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
            way: Clean::default(),
            late: false,
            begun: false,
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
            && !self.late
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
        for (l, r) in l.chunks_mut(CHUNK).zip(r.chunks_mut(CHUNK)) {
            self.some(l, r);
        }
    }

    fn some(&mut self, l: &mut [f32], r: &mut [f32]) {
        use std::f32::consts::TAU;
        let n = l.len();
        let pole = |hz: f32| 1.0 - (-TAU * hz / self.sr).exp();
        // Where the tone tips about, and what is too slow to be sound.
        let (pivot, rest) = (pole(900.0), pole(5.0));
        let uneven = self.curve == Curve::Tube || self.curve_was == Curve::Tube;

        let mut at = [[0.0; 6]; CHUNK];
        let mut fades = [1.0; CHUNK];
        let (mut low, mut top): (Sides, Sides) = ([[0.0; CHUNK]; 2], [[0.0; CHUNK]; 2]);
        for i in 0..n {
            at[i] = self.at.each_mut().map(Glide::next);
            if !self.curve_fade.still() {
                fades[i] = ease(self.curve_fade.next());
            }
            let x = [l[i], r[i]];
            // The bottom goes round it, if it is asked to.
            let hz = self.split_hz.next();
            if hz > 20.0 {
                let p = pole(hz) * ((hz - 20.0) / 20.0).min(1.0);
                for s in 0..2 {
                    self.split[s] = fd(self.split[s] + (x[s] - self.split[s]) * p);
                    low[s][i] = self.split[s] * ((hz - 20.0) / 20.0).min(1.0);
                }
            } else {
                self.split = [0.0; 2];
            }
            for s in 0..2 {
                top[s][i] = x[s] - low[s][i];
            }
        }

        let (is, was) = (self.curve, self.curve_was);
        let fading = fades[0] < 1.0;
        // What is bent clean, and beside it the sound as it was that long ago.
        let mut bent = top;
        let (mut top_was, mut low_was) = (top, low);
        let cleans = self.late || at[..n].iter().any(|at| at[4] > 0.0);
        if cleans {
            let way = &mut self.way;
            for s in 0..2 {
                way.top[s].run(&mut top_was[s][..n]);
                way.low[s].run(&mut low_was[s][..n]);
                for (x, at) in bent[s].iter_mut().zip(&at) {
                    *x *= at[0];
                }
                let mut before = bent[s];
                is.bend_clean(&mut way.through[s], &mut bent[s][..n]);
                if fading {
                    was.bend_clean(&mut way.before[s], &mut before[..n]);
                    let fades = fades[..n].iter().take_while(|fade| **fade < 1.0);
                    for ((x, was), fade) in bent[s].iter_mut().zip(&before).zip(fades) {
                        *x = was + (*x - was) * fade;
                    }
                }
            }
        }
        if self.late {
            (top, low) = (top_was, low_was);
        }

        for i in 0..n {
            let [drive, mix, out, tone, clean, auto] = at[i];
            let fade = fades[i];
            let bend = |x: f32| {
                let mut y = is.bend(x * drive);
                if fade < 1.0 {
                    let before = was.bend(x * drive);
                    y = before + (y - before) * fade;
                }
                (1.0 - mix) * x + mix * auto * y
            };
            let mut y = [0.0; 2];
            let mut low = [low[0][i], low[1][i]];
            if clean < 1.0 {
                y = [0, 1].map(|s| bend(top[s][i]));
            }
            if clean > 0.0 {
                let f = ease(clean);
                for s in 0..2 {
                    let over = (1.0 - mix) * top_was[s][i] + mix * auto * bent[s][i];
                    y[s] += (over - y[s]) * f;
                    low[s] += (low_was[s][i] - low[s]) * f;
                }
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
            l[i] = (y[0] + low[0]) * out;
            r[i] = (y[1] + low[1]) * out;
        }
        if fades[n - 1] >= 1.0 {
            self.curve_was = self.curve;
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
        self.way = Clean::default();
        (self.late, self.begun) = (self.clean, false);
        (self.split, self.tilt, self.still) = ([0.0; 2], [0.0; 2], [0.0; 2]);
        self.empty = 0;
        self.curve_fade = Glide::at(1.0);
        self.curve_was = self.curve;
        self.aim();
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        self.begun = true;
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
    /// What it is late by was told when it was made; after that it stays, and
    /// the clean way turned on in the middle is late by itself.
    fn settled(&self) -> Option<u32> {
        Some(Self::CLEAN)
    }
    fn latency(&self) -> u32 {
        match self.late {
            true => LATE as u32,
            false => 0,
        }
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
                    self.way.before = self.way.through.clone();
                    self.curve = to;
                    self.curve_fade = Glide::at(0.0);
                    self.curve_fade.go(1.0, self.pace.over());
                }
            }
            Self::CLEAN => {
                self.clean = value >= 0.5;
                if !self.begun {
                    self.late = self.clean;
                } else if !self.late && self.at[4].now() == 0.0 {
                    // Nothing of when it was last bent like this.
                    self.way = Clean::default();
                }
            }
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
