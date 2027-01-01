//! **The effects of the graph** ([`super::graph`]), each for one note, sixteen
//! samples at a time.
//!
//! There is one here only if it does something in a note that it could not do
//! after all of them: it bends the sound, so that notes together make what no
//! note has in it (drive, folder, crusher), or it stands somewhere in regard to
//! the note (ring, resonator, filter, phaser). An echo, a chorus or a reverb on
//! every note is the same echo on all of them, at sixteen times the price.
//!
//! Each has one thing that can be moved as fast as a sound goes ([`Said::main`]);
//! the rest goes from where it was to where it is in a straight line.
//!
//! What bends a sound makes overtones over half the sample rate, which come back
//! as whistles. [`bend`] and [`fold`] take the mean of the curve between one
//! sample and the next in place of the curve at each, which takes the worst of that
//! off, for half a sample's delay and no second sample rate. Who wants less still
//! has the whole synth oversampled ([`crate::oversampled`]).

use crate::synth::fast::{exp2, sin_pi, tan};
use super::graph::{self, Kind};
use crate::synth::osc::{Block, Ramp, TICK};

/// What a box is to do with sixteen samples.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Said {
    pub(crate) kind: Kind,
    /// Its first knob, before and now; and what moves it as fast as a sound does,
    /// if anything.
    pub(crate) main: [f32; 2],
    pub(crate) push: Option<Block>,
    /// The second and the third, before and now; and the mix at every sample.
    pub(crate) was: [f32; 2],
    pub(crate) now: [f32; 2],
    pub(crate) mix: Block,
    /// Turns the note makes in a sample, before and now.
    pub(crate) pace: [f32; 2],
    pub(crate) rate: f32,
    /// The first sample there is.
    pub(crate) at: usize,
}

/// What a box remembers of one channel: whatever its kind needs, by place.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Kept {
    s: [f32; 10],
    /// Of a resonator: where it writes, and how much of its line it has written.
    /// Of the others, `full` is whether it has begun.
    head: u32,
    full: u32,
}

/// How long a resonator's line is for the lowest note there is, in samples: a
/// power of two.
pub(crate) fn line(rate: f32) -> usize {
    ((rate / 20.0) as usize + 8).next_power_of_two()
}

#[inline]
fn quiet(x: f32) -> f32 {
    if x.abs() < 1e-18 {
        0.0
    } else {
        x
    }
}

/// The mean of `x / √(1 + x²)` between two places. Its integral is the root, and
/// the difference of two roots over that of the places comes to this, which has
/// nothing in it that is divided by next to nothing.
#[inline]
fn bend(a: f32, b: f32) -> f32 {
    (a + b) / ((1.0 + a * a).sqrt() + (1.0 + b * b).sqrt())
}

/// The mean of the sine of `x` half turns between two places.
#[inline]
fn fold(a: f32, b: f32) -> f32 {
    let half = (0.5 * std::f32::consts::PI * (a - b)).abs();
    let sinc = match half < 0.05 {
        true => 1.0 - half * half * (1.0 / 6.0),
        false => wave(half * std::f32::consts::FRAC_1_PI) / half,
    };
    wave(0.5 * (a + b)) * sinc
}

/// The sine of `x` half turns, however many.
#[inline]
fn wave(x: f32) -> f32 {
    let turns = x * 0.5;
    let part = turns - (turns + 0.5).floor();
    sin_pi(2.0 * part)
}

/// How much of the way a low pass of one pole at `hz` goes in a sample.
#[inline]
fn follow(hz: f32, rate: f32) -> f32 {
    1.0 - exp2(-9.064_72 * (hz / rate).min(0.49))
}

/// How much is let through by a tone knob at `v`, as [`follow`] has it: all of
/// it at the top.
#[inline]
fn tone(v: f32, rate: f32) -> f32 {
    match v >= 1.0 {
        true => 1.0,
        false => follow(300.0 * exp2(6.0 * v), rate),
    }
}

impl Said {
    fn ramp(&self, n: usize, f: impl Fn(f32) -> f32) -> Ramp {
        let a = f(self.was[n]);
        let b = match self.was[n] == self.now[n] {
            true => a,
            false => f(self.now[n]),
        };
        Ramp::new(a, b, self.at)
    }

    /// What the first knob comes to at every sample: worked out at both ends
    /// where it goes in a straight line, and everywhere where it does not.
    fn main(&self, f: impl Fn(f32, f32) -> f32) -> Block {
        let f = |v: f32, pace: f32| f(v.clamp(0.0, 1.0), pace);
        let knob = Ramp::new(self.main[0], self.main[1], self.at);
        let pace = Ramp::new(self.pace[0], self.pace[1], self.at);
        match &self.push {
            None => {
                let (a, b) = (f(self.main[0], self.pace[0]), f(self.main[1], self.pace[1]));
                let way = Ramp::new(a, b, self.at);
                std::array::from_fn(|k| way.at(k))
            }
            Some(push) => std::array::from_fn(|k| f(knob.at(k) + push[k], pace.at(k))),
        }
    }
}

/// `x` through the box. `line` is its channel's own.
pub(crate) fn run(said: &Said, x: &mut Block, kept: &mut Kept, line: &mut [f32]) {
    let dry = *x;
    match said.kind {
        Kind::None => return,
        Kind::Drive => drive(said, x, kept),
        Kind::Fold => folder(said, x, kept),
        Kind::Crush => crush(said, x, kept),
        Kind::Ring => ring(said, x, kept),
        Kind::Comb => comb(said, x, kept, line),
        Kind::Filter => filter(said, x, kept),
        Kind::Phaser => phaser(said, x, kept),
    }
    for (k, x) in x.iter_mut().enumerate() {
        *x = match k < said.at {
            true => 0.0,
            false => dry[k] + (*x - dry[k]) * said.mix[k],
        };
    }
    kept.s.iter_mut().for_each(|s| *s = quiet(*s));
}

/// What comes after all that bend: no standing still on one side of nothing,
/// which an envelope would make a thump of, and as bright as it is to be. It
/// keeps what it let through and not what it took off: that would stop a hair
/// short of where it is going, and a note that is over would never fall silent.
fn after(said: &Said, x: &mut Block, s: &mut [f32]) {
    let level = follow(8.0, said.rate);
    let bright = said.ramp(1, |v| tone(v, said.rate));
    let all = said.was[1] >= 1.0 && said.now[1] >= 1.0;
    for (k, x) in x.iter_mut().enumerate().skip(said.at) {
        s[0] = (1.0 - level) * (s[0] + (*x - s[2]));
        s[2] = *x;
        *x = s[0];
        s[1] += bright.at(k) * (*x - s[1]);
        if !all {
            *x = s[1];
        }
    }
}

fn drive(said: &Said, x: &mut Block, kept: &mut Kept) {
    let gain = said.main(|v, _| exp2(6.0 * v));
    let bias = said.ramp(0, |v| 1.2 * v);
    if std::mem::replace(&mut kept.full, 1) == 0 {
        // From where it stands when nothing comes in, for no thump.
        let g = gain[said.at];
        let still = bias.at(said.at) * g.min(4.0);
        kept.s[0] = still;
        kept.s[3] = bend(still, still) * (1.0 + 1.0 / (g * g)).sqrt();
    }
    let mut last = kept.s[0];
    for k in said.at..TICK {
        let (g, off) = (gain[k], bias.at(k));
        let to = x[k] * g + off * g.min(4.0);
        // As loud at the top of the scale whatever the drive.
        x[k] = bend(last, to) * (1.0 + 1.0 / (g * g)).sqrt();
        last = to;
    }
    kept.s[0] = last;
    after(said, x, &mut kept.s[1..4]);
}

fn folder(said: &Said, x: &mut Block, kept: &mut Kept) {
    let gain = said.main(|v, _| 0.5 * exp2(4.3 * v));
    let bias = said.ramp(0, |v| 0.5 * v);
    if std::mem::replace(&mut kept.full, 1) == 0 {
        let still = bias.at(said.at);
        (kept.s[0], kept.s[3]) = (still, fold(still, still));
    }
    let mut last = kept.s[0];
    for k in said.at..TICK {
        let to = x[k] * gain[k] + bias.at(k);
        x[k] = fold(last, to);
        last = to;
    }
    kept.s[0] = last;
    after(said, x, &mut kept.s[1..4]);
}

fn crush(said: &Said, x: &mut Block, kept: &mut Kept) {
    let pace = said.main(|v, pace| graph::steps(v) * pace);
    let size = said.ramp(0, |v| exp2(1.0 - graph::bits(v)));
    let [mut at, mut held, ..] = kept.s;
    for k in said.at..TICK {
        let size = size.at(k);
        let whole = ((x[k] / size) + 0.5).floor() * size;
        if pace[k] >= 1.0 {
            (held, x[k]) = (whole, whole);
            continue;
        }
        at += pace[k];
        if at >= 1.0 {
            at -= 1.0;
            // The step came so long ago, as a part of a sample.
            let ago = (at / pace[k]).min(1.0);
            let was = std::mem::replace(&mut held, whole);
            x[k] = was + (whole - was) * ago;
        } else {
            x[k] = held;
        }
    }
    (kept.s[0], kept.s[1]) = (at, held);
    after(said, x, &mut kept.s[2..5]);
}

fn ring(said: &Said, x: &mut Block, kept: &mut Kept) {
    let fine = said.ramp(0, |v| exp2(graph::cents(v) * (1.0 / 1_200.0)));
    let pace = said.main(|v, pace| {
        exp2(graph::ring_semis(v) * (1.0 / 12.0)) * pace
    });
    let depth = said.ramp(1, |v| v);
    let mut turns = kept.s[0];
    for k in said.at..TICK {
        turns += (pace[k] * fine.at(k)).min(0.49);
        turns -= turns.floor();
        let by = sin_pi(2.0 * turns - 1.0);
        let depth = depth.at(k);
        x[k] *= 1.0 - depth + depth * 1.2 * by;
    }
    kept.s[0] = turns;
}

/// How loud a resonator gets before it bends.
const FULL: f32 = 1.5;

fn comb(said: &Said, x: &mut Block, kept: &mut Kept, line: &mut [f32]) {
    let mask = line.len().wrapping_sub(1);
    if line.len() < 16 {
        return;
    }
    let most = (line.len() - 4) as f32;
    let bright = said.ramp(1, |v| follow(600.0 * exp2(5.0 * v), said.rate));
    let times = said.main(|v, pace| {
        let pace = pace * exp2(graph::comb_semis(v) * (1.0 / 12.0));
        let mut long = 1.0 / pace.clamp(1e-5, 0.25);
        while long > most {
            long *= 0.5;
        }
        long
    });
    let rings = said.ramp(0, graph::rings);
    // So far down in one round, for it to be a thousandth when it has rung.
    let back = |k: usize| exp2(-9.965_78 * times[k] / (rings.at(k) * said.rate));
    let back = Ramp::new(back(said.at), back(TICK - 1), said.at);
    // What the low pass in the loop is late by, at the note itself, is taken off
    // the line.
    let late = |to: f32, long: f32| {
        let w = std::f32::consts::TAU / long;
        let (sin, cos) = w.sin_cos();
        ((1.0 - to) * sin).atan2(1.0 - (1.0 - to) * cos) / w
    };
    let late = Ramp::new(
        late(bright.at(said.at), times[said.at]),
        late(bright.at(TICK - 1), times[TICK - 1]),
        said.at,
    );
    let mut low = kept.s[0];
    for k in said.at..TICK {
        let (to, back) = (bright.at(k), back.at(k));
        let long = (times[k] - late.at(k)).clamp(2.0, most);
        let whole = long as usize;
        let part = long - whole as f32;
        let read = |n: usize| match n as u32 <= kept.full && n > 0 {
            true => line[(kept.head as usize).wrapping_sub(n) & mask],
            false => 0.0,
        };
        let [a, b, c, d] = [whole - 1, whole, whole + 1, whole + 2].map(read);
        // A curve through four, not a line between two, which would dull it.
        let (c0, c1) = (b, 0.5 * (c - a));
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let c3 = 0.5 * (d - a) + 1.5 * (b - c);
        let y = ((c3 * part + c2) * part + c1) * part + c0;
        low += to * (y - low);
        let sum = x[k] * (1.0 - back).sqrt().sqrt() + low * back;
        let y = sum / (1.0 + (sum * sum) * (1.0 / (FULL * FULL))).sqrt();
        line[kept.head as usize & mask] = quiet(y);
        kept.head = (kept.head + 1) & mask as u32;
        kept.full = (kept.full + 1).min(mask as u32);
        x[k] = y;
    }
    kept.s[0] = low;
}

fn filter(said: &Said, x: &mut Block, kept: &mut Kept) {
    let g = said.main(|v, pace| {
        let pace = pace * exp2(graph::filter_octaves(v));
        tan(std::f32::consts::PI * pace.clamp(1e-5, 0.45))
    });
    let damp = said.ramp(0, |v| 1.4 * exp2(-5.0 * v));
    let shape = said.ramp(1, |v| 2.0 * v);
    let [mut a, mut b, ..] = kept.s;
    for k in said.at..TICK {
        let (g, d, shape) = (g[k], damp.at(k), shape.at(k));
        let high = (x[k] - (d + g) * a - b) / (1.0 + g * (g + d));
        let band = a + g * high;
        let low = b + g * band;
        a = band + g * high;
        b = low + g * band;
        let wide = (1.0 - (shape - 1.0).abs()).max(0.0);
        // A band as loud in its middle whatever the peak.
        x[k] = low * (1.0 - shape).max(0.0) + band * wide * (0.5 + 0.5 * d) + high * (shape - 1.0).max(0.0);
    }
    (kept.s[0], kept.s[1]) = (a, b);
}

/// How many all-passes a phaser has.
const STAGES: usize = 6;

fn phaser(said: &Said, x: &mut Block, kept: &mut Kept) {
    let spread = |v: f32| exp2(1.5 * v);
    let apart = [spread(said.was[1]), spread(said.now[1])];
    let over = |v: f32, pace: f32| pace * exp2(graph::phaser_octaves(v));
    let corner = |pace: f32| {
        let g = tan(std::f32::consts::PI * pace.clamp(1e-5, 0.45));
        (g - 1.0) / (g + 1.0)
    };
    // Three pairs: under the middle, in it and over it.
    let three = |pace: f32, apart: f32| [pace / apart, pace, pace * apart].map(corner);
    let ends = [
        three(over(said.main[0], said.pace[0]), apart[0]),
        three(over(said.main[1], said.pace[1]), apart[1]),
    ];
    let way: [Ramp; 3] = std::array::from_fn(|n| Ramp::new(ends[0][n], ends[1][n], said.at));
    let apart = Ramp::new(apart[0], apart[1], said.at);
    let centre = said.push.is_some().then(|| said.main(over));
    let back = said.ramp(0, |v| 0.88 * v);
    let (s, last) = kept.s.split_at_mut(STAGES);
    for k in said.at..TICK {
        let c = match &centre {
            None => way.map(|w| w.at(k)),
            Some(centre) => three(centre[k], apart.at(k)),
        };
        let back = back.at(k);
        let mut y = x[k] + back * last[0];
        for (n, s) in s.iter_mut().enumerate() {
            let c = c[n / 2];
            let out = c * y + *s;
            *s = y - c * out;
            y = out;
        }
        last[0] = y;
        x[k] = y * (1.0 - 0.5 * back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// A second of `x` through a box at its own knobs, at `hz`.
    fn through(kind: Kind, knobs: [f32; 3], hz: f32, x: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut kept = Kept::default();
        let mut line = vec![0.0; line(RATE)];
        let said = Said {
            kind,
            main: [knobs[0]; 2],
            push: None,
            was: [knobs[1], knobs[2]],
            now: [knobs[1], knobs[2]],
            mix: [1.0; TICK],
            pace: [hz / RATE; 2],
            rate: RATE,
            at: 0,
        };
        let mut out = Vec::new();
        for n in 0..3_000 {
            let mut x: Block = std::array::from_fn(|k| x(n * TICK + k));
            run(&said, &mut x, &mut kept, &mut line);
            out.extend(x);
        }
        out
    }

    fn sine(hz: f32) -> impl Fn(usize) -> f32 {
        move |n| (std::f64::consts::TAU * f64::from(hz) * n as f64 / f64::from(RATE)).sin() as f32
    }

    /// How much of `hz` there is in the later half.
    fn level(x: &[f32], hz: f32) -> f32 {
        let x = &x[x.len() / 2..];
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for (n, x) in x.iter().enumerate() {
            let t = std::f64::consts::TAU * f64::from(hz) * n as f64 / f64::from(RATE);
            a += f64::from(*x) * t.sin();
            b += f64::from(*x) * t.cos();
        }
        (2.0 * (a * a + b * b).sqrt() / x.len() as f64) as f32
    }

    #[test]
    fn what_bends_a_sound_hardly_whistles() {
        // A sine whose overtones past the top would come back between the
        // others.
        let hz = 1_250.0 * 1.01;
        for (kind, most) in [(Kind::Drive, 0.035), (Kind::Fold, 0.04)] {
            let out = through(kind, [0.4, 0.0, 1.0], hz, sine(hz));
            let fold = |n: f32| (n * hz % RATE).min(RATE - n * hz % RATE);
            let back: f32 = (20..60).map(|n| level(&out, fold(n as f32))).fold(0.0, f32::max);
            assert!(level(&out, 3.0 * hz) > 0.05, "{kind:?}");
            assert!(back < most, "{kind:?} {back}");
        }
    }

    #[test]
    fn what_stands_to_one_side_neither_thumps_nor_stays() {
        for kind in [Kind::Drive, Kind::Fold] {
            let still = through(kind, [0.8, 0.9, 0.5], 440.0, |_| 0.0);
            let most = still.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(most < 1e-5, "{kind:?} begins with {most}");
            let played = sine(440.0);
            let out = through(kind, [0.8, 0.9, 0.5], 440.0, |n| match n < 9_600 {
                true => played(n),
                false => 0.0,
            });
            let left = out[40_000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(left < 1e-9, "{kind:?} leaves {left}");
        }
    }

    #[test]
    fn a_resonator_is_in_tune_and_rings_as_long_as_it_says() {
        for hz in [55.0, 220.0, 880.0, 1_760.0] {
            for bright in [0.8, 1.0] {
                let click = |n: usize| if n == 0 { 1.0 } else { 0.0 };
                let out = through(Kind::Comb, [0.5, 0.75, bright], hz, click);
                let at = |cents: f32| level(&out, hz * (cents / 1_200.0).exp2());
                let best = (-40i32..=40).max_by(|a, b| at(*a as f32).total_cmp(&at(*b as f32)));
                assert!(best.unwrap().abs() <= 6, "{hz} {bright}: {best:?}");
            }
        }
    }

    #[test]
    fn a_filter_stands_over_the_note_and_a_ring_beside_it() {
        // An octave over the note, and two over that it is down by twelve an
        // octave.
        let cut = [0.25, 0.1, 0.0];
        let near = level(&through(Kind::Filter, cut, 440.0, sine(440.0)), 440.0);
        let far = level(&through(Kind::Filter, cut, 440.0, sine(3_520.0)), 3_520.0);
        assert!(near > 0.8 && far < 0.09, "{near} {far}");
        // Seven semitones up: the sum and the difference, and not the note.
        let out = through(Kind::Ring, [31.0 / 60.0, 0.5, 1.0], 440.0, sine(440.0));
        let other = 440.0 * (7.0f32 / 12.0).exp2();
        assert!(level(&out, 440.0) < 0.02);
        assert!(level(&out, 440.0 + other) > 0.5 && level(&out, other - 440.0) > 0.5);
    }

    #[test]
    fn nothing_gets_out_of_hand() {
        for kind in Kind::ALL {
            for corner in 0..8 {
                let knobs = [0, 1, 2].map(|k| f32::from(u8::from(corner >> k & 1 == 1)));
                for hz in [20.0, 440.0, 12_000.0] {
                    let saw = |n: usize| (n as f32 * hz / RATE).fract() * 2.0 - 1.0;
                    let out = through(kind, knobs, hz, saw);
                    let most = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                    assert!(most < 50.0 && most.is_finite(), "{kind:?} {knobs:?} {hz}: {most}");
                }
            }
        }
    }
}
