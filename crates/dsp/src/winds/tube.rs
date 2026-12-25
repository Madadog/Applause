//! **A column of air, and what sets it going**: a reed, somebody's lips, or a
//! breath across an edge.
//!
//! The air in a tube is a wave that goes to the far end and comes back. What
//! comes back depends on the tube:
//!
//! * **Shut at the mouth and open at the end** ([`Bore::Closed`]), a wave comes
//!   back upside down: only the odd partials fit, and it sounds an octave lower
//!   than it is long. A clarinet.
//! * **A cone** ([`Bore::Cone`]) has all of them. A cone that a mouth can be put
//!   to has its tip cut off, and is two tubes side by side as far as the reed
//!   can tell: a short one, as long as what was cut off, and the rest (Scavone
//!   2002; Kergomard and others 2016). The short one is what gives an oboe, a
//!   bassoon and a saxophone each their own colour, the same for every note: it
//!   is [`Make::cone`], as the pitch the missing tip would have.
//! * **Open at both ends** ([`Bore::Open`]) it comes back the right way up. A
//!   flute.
//! * **Brass** ([`Bore::Flared`]) is made to have a whole series too, by its
//!   mouthpiece and its bell, and is played far up in it.
//! * **A vessel** ([`Bore::Vessel`]) is no tube at all: one note, and hardly
//!   any partials. An ocarina.
//!
//! At the open end what is low turns back and what is high goes out
//! ([`Make::cutoff`]), so what is heard is what does not come back.
//!
//! # What blows
//!
//! * **A reed** ([`Blown::Reed`]) is a door that the player's breath pushes
//!   shut. How much gets past it is by how far it is open and by the root of
//!   the difference in pressure (Wilson and Beavers 1974; Guillemain, Kergomard
//!   and Voinier 2005), and that is all there is to it: how loud and how bright
//!   it is, and that it hardly speaks when it is hardly blown, comes of itself.
//! * **Lips** ([`Blown::Lips`]) are the same door, but heavy: they swing at the
//!   pitch the player means, and the tube agrees or does not. So here they are
//!   told their pitch, and the tube is as many turns long as the note is up its
//!   series. In a long narrow tube a loud wave overtakes itself and arrives with
//!   a steep front, which is why brass blares when it is loud (Hirschberg and
//!   others 1996): [`Make::brassy`].
//! * **An edge** ([`Blown::Edge`]) with a jet of air across it that the tube
//!   pushes to and fro, in and out of the hole (Verge, Hirschberg and Caussé
//!   1997). It is let in on one side a little more than on the other, or there
//!   would be no even partials: [`Make::edge`].
//!
//! # In tune
//!
//! A reed takes its time, a filter makes things late, and either would make the
//! note flat, by more the higher it is. How late each is is known, and the tube
//! is that much shorter. And a player hears what comes out and has a mouth to
//! mend it with: [`Make::hold`] is how firmly the reed is held to the note that
//! was meant, as a push at its pitch. It is what keeps a cone from jumping to
//! its octave, as a real beginner's does.

use super::air::{bent, turning, waves, Line, Tap, Two, SOONEST};
use crate::strings::touch::Hiss;

/// What sets it going.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blown {
    Reed,
    Lips,
    Edge,
}

/// What the tube is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bore {
    Closed,
    Cone,
    Open,
    Flared,
    Vessel,
}

impl Bore {
    /// Only every other partial fits.
    pub fn odd(self) -> bool {
        self == Bore::Closed
    }
}

/// An instrument, without anybody to blow it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Make {
    pub blown: Blown,
    pub bore: Bore,
    /// How far the mouth lets the reed, the lips or the jet open, from 0 to 1.
    pub opening: f32,
    /// Hz: where a reed would sing by itself.
    pub stiff: f32,
    /// How firmly the note is held to its pitch, from 0 to 1.
    pub hold: f32,
    /// How far to one side of the edge the jet goes, 0 being evenly.
    pub edge: f32,
    /// Hz: the pitch of the tip that a cone has not got.
    pub cone: f32,
    /// How much of a wave is left when it has been there and back.
    pub keeps: f32,
    /// Hz: what is above this goes out at the end and does not come back.
    pub cutoff: f32,
    /// How far a loud wave gets ahead of itself: 1 is a trombone's.
    pub brassy: f32,
}

/// What somebody does with it at one moment.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Blow {
    pub hz: f32,
    /// Which partial of the tube it is.
    pub partial: u32,
    /// How much of a breath there is: from none to all of it.
    pub breath: f32,
    /// How hard it is, from as softly as it will speak to as hard as it bears.
    pub hard: f32,
    /// Times as brassy as it is made.
    pub brassy: f32,
    /// How much of the breath is only air: in the tube, with the note.
    pub air: f32,
    /// Air with no note at all: how loud.
    pub whisper: f32,
    /// The octave that comes before the note does.
    pub chiff: f32,
    /// Something else that shakes the breath, a voice or a throat: how much,
    /// and at what pitch.
    pub growl: f32,
    pub growl_hz: f32,
    /// How firmly the pitch is held, times what is usual: more, at the start.
    pub grip: f32,
    /// Nobody blows and nothing is to ring.
    pub damp: bool,
}

impl Blow {
    pub const NONE: Blow = Blow {
        hz: 220.0,
        partial: 1,
        breath: 0.0,
        hard: 0.5,
        brassy: 1.0,
        air: 0.0,
        whisper: 0.0,
        chiff: 0.0,
        growl: 0.0,
        growl_hz: 90.0,
        grip: 1.0,
        damp: false,
    };
}

/// The lowest pitch there is a tube for, in Hz: the lowest key there is, and a
/// tone for bending it.
const LOWEST: f32 = 7.2;
/// Of what is blown harder and what more softly, for a reed: how hard against
/// what would shut it.
const SOFT: f32 = 0.34;
const HARD: f32 = 0.70;
/// Seconds of the tube over which a loud wave gets ahead of itself, at most.
const STEEP: f32 = 0.0008;

/// What goes smoothly from one moment to the next.
const G: usize = 0;
const Z: usize = 1;
const AIR: usize = 2;
const WHISPER: usize = 3;
const KEEPS: usize = 4;
const AHEAD: usize = 5;
const HOLDS: usize = 6;
const GROWL: usize = 7;
const SMOOTH: usize = 8;

/// See the [module](self).
pub struct Pipe {
    rate: f32,
    make: Make,
    line: Line,
    tip: Line,
    far: Tap,
    near: Tap,
    /// What comes back from the far end, and from the tip.
    wall: Two,
    other: Two,
    bell: Two,
    reed: Two,
    walled: f32,
    phase: u32,
    turn: u32,
    growl: u32,
    growls: u32,
    now: [f32; SMOOTH],
    step: [f32; SMOOTH],
    chiff: f32,
    /// What was, a sample ago.
    p: f32,
    u: f32,
    /// The steady part of what is blown, which goes round for ever if it is
    /// let, and how fast it is found.
    steady: f32,
    finds: f32,
    steep: Line,
    dull: f32,
    noise: Hiss,
    odd: bool,
    begun: bool,
}

impl Pipe {
    /// For `rate` samples a second.
    pub fn new(rate: f32, seed: u32) -> Self {
        let _ = waves();
        Pipe {
            rate,
            make: Make {
                blown: Blown::Reed,
                bore: Bore::Closed,
                opening: 0.5,
                stiff: 2500.0,
                hold: 1.0,
                edge: 0.3,
                cone: 600.0,
                keeps: 0.95,
                cutoff: 1500.0,
                brassy: 0.0,
            },
            line: Line::new((rate / LOWEST) as usize),
            tip: Line::new((0.5 * rate / LOWEST) as usize),
            far: Tap::new(),
            near: Tap::new(),
            wall: Two::OPEN,
            other: Two::OPEN,
            bell: Two::OPEN,
            reed: Two::OPEN,
            walled: 0.0,
            phase: 0,
            turn: 0,
            growl: 0,
            growls: 0,
            now: [0.0; SMOOTH],
            step: [0.0; SMOOTH],
            chiff: 0.0,
            p: 0.0,
            u: 0.0,
            steady: 0.0,
            finds: 0.0,
            steep: Line::new((2.5 * STEEP * rate) as usize + 8),
            dull: 0.0,
            noise: Hiss(seed | 1),
            odd: true,
            begun: false,
        }
    }

    pub fn is(&self) -> &Make {
        &self.make
    }

    /// Be this one from now on. What is in the tube goes on in the new one.
    pub fn become_a(&mut self, make: Make) {
        if (make.blown, make.bore) != (self.make.blown, self.make.bore) {
            self.clear();
        }
        self.walled = 0.0;
        self.odd = make.bore.odd();
        self.make = make;
    }

    /// Nothing in it moves.
    pub fn clear(&mut self) {
        self.line.clear();
        self.tip.clear();
        self.steep.clear();
        for f in [
            &mut self.wall,
            &mut self.other,
            &mut self.bell,
            &mut self.reed,
        ] {
            f.clear();
        }
        self.now = [0.0; SMOOTH];
        self.step = [0.0; SMOOTH];
        (self.p, self.u, self.steady, self.dull) = (0.0, 0.0, 0.0, 0.0);
        (self.phase, self.growl) = (0, 0);
        self.begun = false;
    }

    /// Be there in `samples`. `over`, if it is another note, is how many
    /// samples the old one takes to go.
    pub fn aim(&mut self, b: &Blow, samples: f32, over: Option<f32>) {
        let m = self.make;
        let hz = b.hz.clamp(LOWEST, 0.2 * self.rate);
        self.turn = turning(hz, self.rate);
        self.growls = turning(b.growl_hz, self.rate);
        self.chiff = b.chiff;

        // What the end lets out. A hole or a bell that is wide open for a low
        // note is no larger for a high one, but a player shuts others.
        let above = match m.bore {
            Bore::Vessel => 1.7,
            Bore::Flared => 1.0,
            _ => 2.5,
        };
        let edge = match m.bore {
            Bore::Vessel => above * hz,
            _ => m.cutoff.max(above * hz),
        };
        if (edge - self.walled).abs() > 0.002 * edge {
            self.walled = edge;
            self.wall.low(edge, 0.7, self.rate);
            self.other.low(edge, 0.7, self.rate);
            self.bell.low(m.cutoff.max(0.6 * hz), 0.7, self.rate);
            self.reed.low(m.stiff.max(4.0 * hz), 0.5, self.rate);
        }
        let period = self.rate / hz;
        let late = self.wall.late(hz, self.rate) + 1.0;
        let hard = b.hard.clamp(0.0, 1.3);
        let n = b.partial.max(1) as f32;
        let mut to = self.now;
        let lossy = if b.damp { 0.8 } else { 1.0 };
        let (far, near);
        match m.blown {
            Blown::Reed => {
                let z = 0.1 + 0.5 * m.opening;
                // The reed itself is behind, by as long as it takes to swing.
                let lazy = if self.odd { 2.8 } else { 1.1 };
                let swing = std::f32::consts::PI * m.stiff.max(4.0 * hz);
                let t = period - lazy * z / swing * self.rate;
                (far, near) = match self.odd {
                    true => (0.5 * t - late, SOONEST),
                    false => {
                        let part = (0.5 * self.rate / m.cone / t).min(0.45);
                        (((1.0 - part) * t - late), (part * t - late))
                    }
                };
                to[G] = b.breath * (SOFT + (HARD - SOFT) * hard);
                to[Z] = z;
                to[KEEPS] = m.keeps * lossy;
                let push = if self.odd { 0.22 } else { 0.8 };
                to[HOLDS] = push * m.hold * b.grip;
                to[AIR] = 0.5 * b.air;
            }
            Blown::Lips | Blown::Edge => {
                // How much earlier a wave is for having no steady part.
                let slow = (hz / n / 6.0).min(12.0);
                self.finds = 1.0 - (-std::f32::consts::TAU * slow / self.rate).exp();
                let early = (slow / hz).atan() / std::f32::consts::TAU * period;
                far = match self.odd {
                    true => 0.5 * n * period - late,
                    false => n * period - late + early,
                };
                near = SOONEST;
                to[KEEPS] = m.keeps.powf(n.sqrt()) * lossy;
                to[HOLDS] = 0.0;
                if m.blown == Blown::Lips {
                    to[G] = b.breath;
                    to[Z] = 0.35 * 7f32.powf(hard) * (0.4 + 1.2 * m.opening) * b.breath.sqrt();
                    let loud = 10f32.powf(1.1 * (hard - 1.0));
                    let ahead = m.brassy * b.brassy * loud * 0.0004;
                    to[AHEAD] = ahead.min(0.8 * STEEP) * self.rate;
                    to[AIR] = 0.5 * b.air;
                } else {
                    // High notes are played with a thin jet that hardly has to
                    // move.
                    let high = (440.0 / hz).powf(0.35).min(1.6);
                    to[G] = b.breath.sqrt();
                    to[Z] = b.breath * (0.35 + 2.4 * hard) * (0.4 + 1.2 * m.opening) * high;
                    to[AIR] = b.air;
                }
            }
        }
        to[WHISPER] = b.whisper;
        to[GROWL] = b.growl;
        let far = far.clamp(SOONEST, self.line.longest());
        let near = near.clamp(SOONEST, self.tip.longest());
        match over {
            _ if !self.begun => {
                // The breath comes and goes; the rest is as it is.
                let (g, w) = (self.now[G], self.now[WHISPER]);
                self.now = to;
                (self.now[G], self.now[WHISPER]) = (g, w);
                self.far.put(far);
                self.near.put(near);
                self.begun = true;
            }
            Some(over) => {
                self.far.jump(far, over);
                self.near.jump(near, over);
            }
            None => {
                self.far.walk(far, samples);
                self.near.walk(near, samples);
            }
        }
        for ((step, to), now) in self.step.iter_mut().zip(to).zip(self.now) {
            *step = (to - now) / samples;
        }
    }

    /// Where in its turn the note is, and how fast it goes.
    #[cfg(test)]
    pub fn turned(&self) -> (u32, u32) {
        (self.phase, self.turn)
    }

    /// The next of what is heard of it, up to when it is told something else.
    pub fn run(&mut self, out: &mut [f32]) {
        match (self.make.blown, self.odd) {
            (Blown::Reed, true) => self.reeds::<true>(out),
            (Blown::Reed, false) => self.reeds::<false>(out),
            (Blown::Lips, _) => self.lips(out),
            (Blown::Edge, _) => self.edge(out),
        }
    }

    #[inline]
    fn moves(&mut self) -> [f32; SMOOTH] {
        for (now, step) in self.now.iter_mut().zip(self.step) {
            *now += step;
        }
        self.phase = self.phase.wrapping_add(self.turn);
        self.growl = self.growl.wrapping_add(self.growls);
        self.now
    }

    /// What gets past a door that is `open`, with `a` more on this side of it
    /// than on the other, into a tube that pushes back by `z` for each of it.
    #[inline]
    fn past(open: f32, a: f32, z: f32) -> f32 {
        let back = z * open;
        let u = 0.5 * open * ((back * back + 4.0 * a.abs()).sqrt() - back);
        u.copysign(a)
    }

    fn reeds<const ODD: bool>(&mut self, out: &mut [f32]) {
        let w = waves();
        for y in out {
            let v = self.moves();
            let hum = 1.0 + v[GROWL] * w.sine.at(self.growl);
            let g = v[G] * hum;
            let noise = self.noise.draw();
            let raw = self.far.read(&self.line);
            let low = self.wall.run(raw);
            let long = -v[KEEPS] * low;
            let (z, back, short, push) = if ODD {
                (1.0, 2.0 * long, 0.0, w.cosine.at(self.phase))
            } else {
                let raw = self.near.read(&self.tip);
                let short = -v[KEEPS] * self.other.run(raw);
                (0.5, long + short, short, w.beat.at(self.phase))
            };
            let back = back + v[AIR] * noise * self.u;
            let door = 1.0 - self.reed.run(g - self.p) - v[HOLDS] * push;
            let u = Self::past(v[Z] * door.max(0.0), g - back, z) + v[WHISPER] * noise;
            let p = z * u + back;
            self.line.push(p - long);
            if !ODD {
                self.tip.push(p - short);
            }
            (self.p, self.u) = (p, u);
            *y = 2.0 * (raw - low);
        }
    }

    fn lips(&mut self, out: &mut [f32]) {
        /// How far the lips stand open when they are still, against how far
        /// they swing.
        const APART: f32 = 0.2;
        let w = waves();
        let wait = STEEP * self.rate;
        let soft = 1.0 - (-std::f32::consts::TAU * 9000.0 / self.rate).exp();
        for y in out {
            let v = self.moves();
            let g = v[G] * (1.0 + v[GROWL] * w.sine.at(self.growl));
            let noise = self.noise.draw();
            let long = self.back(v[KEEPS]);
            let door = (w.sine.at(self.phase) + APART).max(0.0) * (1.0 / (1.0 + APART));
            let back = 2.0 * long + v[AIR] * noise * self.u;
            let u = Self::past(v[Z] * door, g - back, 1.0) + v[WHISPER] * noise;
            self.u = u;
            let x = u + back - long;
            self.line.push(x);
            // The louder it is just there, the sooner it is at the bell.
            self.steep.push(x);
            let there = self.steep.ago(wait);
            let d = wait - (v[AHEAD] * there).clamp(-wait, 0.95 * wait - SOONEST);
            self.dull += soft * (self.steep.ago(d) - self.dull);
            *y = self.dull - self.bell.run(self.dull);
        }
    }

    fn edge(&mut self, out: &mut [f32]) {
        let w = waves();
        let aside = self.make.edge;
        let still = bent(aside);
        let vessel = self.make.bore == Bore::Vessel;
        for y in out {
            let v = self.moves();
            let g = v[G] * (1.0 + v[GROWL] * w.sine.at(self.growl));
            let noise = self.noise.draw();
            let long = self.back(v[KEEPS]);
            let early = self.chiff
                * w.sine
                    .at(self.phase.wrapping_mul(if self.odd { 3 } else { 2 }));
            let jet = v[Z] * w.sine.at(self.phase) + early + aside + v[AIR] * noise;
            let x = (bent(jet) - still) * g + v[WHISPER] * noise + long;
            self.line.push(x);
            let low = self.bell.run(x);
            *y = match vessel {
                true => 0.25 * low,
                false => 0.35 * (x - low),
            };
        }
    }

    /// What comes back to lips, or to an edge.
    #[inline]
    fn back(&mut self, keeps: f32) -> f32 {
        let low = self.wall.run(self.far.read(&self.line));
        if self.odd {
            return -keeps * low;
        }
        self.steady += self.finds * (low - self.steady);
        keeps * (low - self.steady)
    }
}

/// Which way a note is had: up which partial, and how long the tube is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Fingered {
    pub partial: u32,
    /// The pitch, in semitones, that the tube would have by itself.
    pub tube: f32,
}

/// The highest partial anybody plays.
pub const HIGHEST: u32 = 16;

/// How `pitch` is had on a tube whose lowest note is `lowest` and that holes,
/// valves or a slide can bring up by `span` semitones: with the lowest partial
/// that will do.
pub fn fingered(pitch: f32, lowest: f32, span: f32, odd: bool) -> Fingered {
    let step = if odd { 2 } else { 1 };
    let above = |n: u32| 12.0 * (n as f32).log2();
    let all = (1..=HIGHEST).step_by(step);
    let partial = match span < 0.5 {
        // Nothing to make it longer with: whichever is nearest.
        true => all.min_by(|a, b| {
            let off = |n: &u32| (pitch - lowest - above(*n)).abs();
            off(a).total_cmp(&off(b))
        }),
        false => {
            let reaches = |n: &u32| pitch - above(*n) <= lowest + span + 0.5;
            all.clone().find(reaches).or(all.last())
        }
    };
    let partial = partial.unwrap_or(1);
    Fingered {
        partial,
        tube: pitch - above(partial),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trumpet_and_a_clarinet_are_fingered_as_they_are() {
        // B flat, with three valves: written C is the open second partial, the
        // E above it the first two valves of the third.
        let trumpet = |p: f32| fingered(p, 40.0, 6.0, false);
        assert_eq!(trumpet(58.0).partial, 2);
        assert_eq!(trumpet(58.0).tube, 46.0);
        assert_eq!(trumpet(52.0).partial, 2);
        assert_eq!(trumpet(65.0).partial, 3);
        assert_eq!(trumpet(70.0).partial, 4);
        assert_eq!(trumpet(46.0).partial, 1);
        // A clarinet goes up a twelfth and not an octave.
        let clarinet = |p: f32| fingered(p, 50.0, 18.0, true);
        assert_eq!(clarinet(68.0).partial, 1);
        assert_eq!(clarinet(69.0).partial, 3);
        assert!((clarinet(69.0).tube - 49.98).abs() < 0.01);
        assert_eq!(clarinet(90.0).partial, 5);
        // With nothing to shorten it there is only the series.
        assert_eq!(fingered(64.1, 36.0, 0.0, false).partial, 5);
    }
}
