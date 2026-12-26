//! **The vibrato**: a line of eighteen coils and condensers that a sound walks
//! along, and a wheel that listens to it at one place after another.
//!
//! Each section of the line holds it up by a twentieth of a millisecond. The
//! scanner goes out along it and back, seven times a second, and so hears it later
//! and later and then earlier and earlier: that is the vibrato, and how far along
//! it goes is how deep. Mixed with what has not been down the line it is the
//! chorus.
//!
//! The line is worked out as what it is, eighteen currents and eighteen voltages,
//! each half a step after the other, so that it does all that such a line does:
//! nothing much gets through above 7 kHz, and the highest of what does is later
//! than the rest. The scanner has nine plates and fades from one to the next.

use std::f32::consts::PI;

/// Henries and farads of a section.
const COIL: f64 = 0.5;
const CONDENSER: f64 = 0.004e-6;
pub const SECTIONS: usize = 18;
/// Where the line ends: a little under what would let nothing come back.
const END: f64 = 0.85;

/// Turns a second.
pub const TURNS: f64 = 6.86;

/// What the lever is at.
pub const DEPTHS: &[&str] = &["V1", "C1", "V2", "C2", "V3", "C3"];

/// How many sections the scanner goes along, and how much of what it is mixed
/// from comes from there.
fn depth(kind: usize) -> [f32; 2] {
    let along = [6.0, 12.0, 18.0][(kind / 2).min(2)];
    [along, if kind.is_multiple_of(2) { 1.0 } else { 0.5 }]
}

#[derive(Clone, Debug)]
pub struct Scanner {
    /// A step over the coil, over the condenser, and what the ends take.
    coil: f32,
    condenser: f32,
    ends: f32,
    into: f32,
    amps: [f32; 24],
    volts: [f32; 24],
    /// How far it goes and how much of it there is, now and to be.
    now: [f32; 2],
    to: [f32; 2],
    ease: f32,
}

impl Scanner {
    pub fn new(rate: f32) -> Self {
        let step = 1.0 / f64::from(rate);
        let wave = (COIL / CONDENSER).sqrt() * END;
        let leak = step / (CONDENSER * wave);
        Scanner {
            // Volts, and amperes times the line's own resistance.
            coil: (step / COIL * wave) as f32,
            condenser: (step / (CONDENSER * wave)) as f32,
            ends: (1.0 / (1.0 + leak)) as f32,
            into: (leak * 2.0) as f32,
            amps: [0.0; 24],
            volts: [0.0; 24],
            now: depth(4),
            to: depth(4),
            ease: 1.0 - (-1.0 / (0.004 * rate)).exp(),
        }
    }

    pub fn set(&mut self, kind: usize) {
        self.to = depth(kind);
    }

    pub fn clear(&mut self) {
        (self.amps, self.volts) = ([0.0; 24], [0.0; 24]);
        self.now = self.to;
    }

    pub fn settle(&mut self) {
        crate::keys::half::settle(&mut self.amps);
        crate::keys::half::settle(&mut self.volts);
    }

    /// `x` through it, with the scanner at `turn` of its round and on by `step`
    /// of one a sample; where that leaves it.
    pub fn run(&mut self, x: &mut [f32], turn: f32, step: f32) -> f32 {
        let mut turn = turn;
        for x in x {
            // Into the first condenser, and from each to the next. The last
            // voltage of all is nothing, always: what is before it is an end.
            let was = self.volts;
            let mut amps = self.amps;
            for k in 0..16 {
                amps[k] += self.coil * (was[k] - was[k + 1]);
            }
            amps[16] += self.coil * (was[16] - was[17]);
            amps[17] += self.coil * (was[17] - was[18]);
            let mut volts = was;
            for k in 1..17 {
                volts[k] += self.condenser * (amps[k - 1] - amps[k]);
            }
            volts[17] += self.condenser * (amps[16] - amps[17]);
            volts[0] = (was[0] + self.into * *x - self.condenser * amps[0]) * self.ends;
            volts[18] = (was[18] + self.condenser * amps[17]) * self.ends;
            (self.amps, self.volts) = (amps, volts);

            for k in 0..2 {
                self.now[k] += self.ease * (self.to[k] - self.now[k]);
            }
            turn += step;
            turn -= turn.floor();
            // Out along nine plates and back over the same.
            let plate = 8.0 * (1.0 - (2.0 * turn - 1.0).abs());
            let whole = plate.floor();
            let part = plate - whole;
            // They overlap: at most of its way it hears but one.
            let part = (0.5 + 1.25 * (part - 0.5)).clamp(0.0, 1.0);
            let part = 0.5 - 0.5 * (PI * part).cos();
            let along = (whole + part) * self.now[0] * (1.0 / 8.0);
            let at = (along as usize).min(SECTIONS - 1);
            let f = along - at as f32;
            let wet = volts[at] + f * (volts[at + 1] - volts[at]);
            *x = volts[0] + self.now[1] * (wet - volts[0]);
        }
        turn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    #[test]
    fn a_section_holds_it_up_by_what_its_coil_and_its_condenser_say() {
        let rate = 48_000.0;
        let mut s = Scanner::new(rate as f32);
        // The scanner held at the first plate and at the last.
        let phase = |s: &mut Scanner, turn: f32, hz: f64| {
            s.set(4);
            s.clear();
            let mut x: Vec<f32> = (0..48_000)
                .map(|n| (TAU * hz * f64::from(n) / rate).sin() as f32)
                .collect();
            s.run(&mut x, turn, 0.0);
            let (mut a, mut b) = (0.0, 0.0);
            for (n, x) in x.iter().enumerate().skip(24_000) {
                let t = TAU * hz * n as f64 / rate;
                a += f64::from(*x) * t.sin();
                b += f64::from(*x) * t.cos();
            }
            (b.atan2(a), a.hypot(b) / 12_000.0)
        };
        let (first, loud) = phase(&mut s, 0.0, 400.0);
        let (last, still) = phase(&mut s, 0.5, 400.0);
        let late = (first - last).rem_euclid(TAU) / TAU / 400.0;
        let want = 18.0 * (COIL * CONDENSER).sqrt();
        println!(
            "{:.0} µs along, {:.0} by the parts; {loud:.2} in, {still:.2} out",
            late * 1e6,
            want * 1e6
        );
        assert!((late / want - 1.0).abs() < 0.08, "{late} {want}");
        assert!((loud - 1.0).abs() < 0.25 && (still - 1.0).abs() < 0.25);
        let (_, high) = phase(&mut s, 0.5, 9_000.0);
        assert!(high < 0.03, "{high}");
    }
}
