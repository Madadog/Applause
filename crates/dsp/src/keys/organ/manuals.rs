//! **What the keys do**: nine wires under each, that touch nine bars one after
//! another, and what that adds up to on each wheel.
//!
//! A key is no more than a switch with nine contacts. Each lets one wheel
//! through to one drawbar, as it is at that moment, in the middle of its swing or
//! wherever it is: that is the click, and nobody meant it to be there. They do not
//! close together, and the slower the key goes down the further apart they
//! are; and a wire that hits a bar bounces.
//!
//! What a wheel has to give is shared by everything that asks for it: two keys
//! that want the same one do not get it twice.

use super::wheels::{folded, key, LANES, WHEELS};

/// Upper, lower, pedals.
pub const MANUALS: usize = 3;
pub const BARS: usize = 9;

/// How many semitones over the key each drawbar is: 16′, 5⅓′, 8′, 4′, 2⅔′, 2′,
/// 1⅗′, 1⅓′ and 1′.
pub const OVER: [i32; BARS] = [-12, 7, 0, 12, 19, 24, 28, 31, 36];

/// The two of the pedals: 16′ and 8′, each with some of what is over it, as they
/// are wired.
const PEDALS: [[(i32, f32); 3]; 2] = [
    [(-12, 1.0), (7, 0.30), (12, 0.12)],
    [(0, 1.0), (12, 0.35), (19, 0.16)],
];

/// The lowest wheel the manuals have: under it they go back up an octave. The
/// twelve below are the pedals'.
pub const LOWEST: i32 = 12;

/// Which wheel bar `bar` of a manual sounds at key `pitch`.
pub fn wheel(pitch: i32, bar: usize) -> usize {
    folded(pitch + OVER[bar] - key(0), LOWEST)
}

/// How loud a drawbar is that is out so far: 3 dB a step.
pub fn level(out: f32) -> f32 {
    match out {
        o if o >= 1.0 => 10f32.powf(0.05 * 3.0 * (o - 8.0)),
        o => o.max(0.0) * 10f32.powf(-0.05 * 21.0),
    }
}

/// How loud a wheel is of itself: as they were set at the works, the high ones
/// lower; and the wires to a key are thinner for the bars it would be too shrill
/// or too thick with.
fn wired(pitch: i32, bar: usize) -> f32 {
    let up = ((pitch - 36) as f32 / 60.0).clamp(0.0, 1.0);
    let tilt = (bar as f32 - 3.0) / 5.0;
    let db = -3.0 * (1.0 - up) * tilt.max(0.0) - 2.5 * up * (-tilt).max(0.0);
    10f32.powf(0.05 * db)
}

/// One way or the other, one key going.
#[derive(Clone, Copy, Debug)]
struct Going {
    manual: u8,
    pitch: u8,
    down: bool,
    /// Ticks since it began.
    since: u16,
    /// When each wire gets there, and for how long after it is off again.
    at: [u16; BARS],
    off: [[u16; 2]; BARS],
}

/// As many as there can be: every key of every manual, once.
const GOING: usize = 128 * MANUALS;

/// What counts for one drawbar of one manual on each wheel, in 65536ths.
type Counts = [[i32; WHEELS]; BARS];

pub struct Manuals {
    counts: [Counts; MANUALS],
    /// Which wires of each key touch.
    touch: [[u16; 128]; MANUALS],
    /// Which keys are to be down.
    pub down: [[bool; 128]; MANUALS],
    going: Vec<Going>,
    /// How many wires of a manual touch the last bar, which is the one the
    /// percussion listens to.
    pub last: [u32; MANUALS],
    /// Whether anything has changed since it was asked.
    pub fresh: bool,
    seed: u32,
    /// Ticks a second.
    ticks: f32,
}

impl Manuals {
    pub fn new(ticks: f32) -> Self {
        Manuals {
            counts: [[[0; WHEELS]; BARS]; MANUALS],
            touch: [[0; 128]; MANUALS],
            down: [[false; 128]; MANUALS],
            going: Vec::with_capacity(GOING),
            last: [0; MANUALS],
            fresh: true,
            seed: 1,
            ticks,
        }
    }

    /// Every key up, at once.
    pub fn clear(&mut self) {
        self.counts = [[[0; WHEELS]; BARS]; MANUALS];
        self.touch = [[0; 128]; MANUALS];
        self.down = [[false; 128]; MANUALS];
        self.going.clear();
        self.last = [0; MANUALS];
        self.fresh = true;
    }

    /// The bounces from here on are those they would be after a start.
    pub fn restart(&mut self) {
        self.seed = 1;
    }

    /// Whether any wire touches or any key moves.
    pub fn busy(&self) -> bool {
        !self.going.is_empty() || self.last.iter().any(|n| *n > 0)
    }

    pub fn any_down(&self, manual: usize) -> bool {
        self.down[manual].iter().any(|d| *d)
    }

    fn chance(&mut self) -> f32 {
        self.seed = self
            .seed
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        (self.seed >> 8) as f32 / 16_777_216.0
    }

    /// A key goes down, or up; `velocity` from 0 to 1 is how fast, and `loose`
    /// how much its wires bounce.
    pub fn go(&mut self, manual: usize, pitch: u8, down: bool, velocity: f32, loose: f32) {
        let key = usize::from(pitch);
        if self.down[manual][key] == down {
            return;
        }
        self.down[manual][key] = down;
        // From the first wire to the last: thirteen thousandths for a slow
        // finger, two for a quick one.
        let long = 0.002 + 0.011 * (1.0 - velocity.clamp(0.0, 1.0)).powi(2);
        let ticks = self.ticks;
        let mut going = Going {
            manual: manual as u8,
            pitch,
            down,
            since: 0,
            at: [0; BARS],
            off: [[0; 2]; BARS],
        };
        for bar in 0..BARS {
            // In no order in particular, but the same for one key every time.
            let place = (bar * 5 + key * 7) % BARS;
            let at = (place as f32 + 0.8 * self.chance()) / BARS as f32 * long;
            going.at[bar] = (at * ticks) as u16;
            if self.chance() < 0.75 * loose {
                let from = 0.0004 + 0.0012 * self.chance();
                let long = 0.0002 + 0.0009 * self.chance() * loose;
                let begins = ((at + from) * ticks) as u16;
                going.off[bar] = [begins, begins + (long * ticks).ceil() as u16];
            }
        }
        let same = |g: &Going| g.manual as usize == manual && g.pitch == pitch;
        match self.going.iter().position(same) {
            Some(at) => self.going[at] = going,
            None => self.going.push(going),
        }
    }

    fn wire(&mut self, manual: usize, pitch: u8, bar: usize, on: bool) {
        let bit = 1 << bar;
        let touch = &mut self.touch[manual][usize::from(pitch)];
        if (*touch & bit != 0) == on {
            return;
        }
        *touch ^= bit;
        self.fresh = true;
        let sign = if on { 1 } else { -1 };
        let mut add = |bar: usize, wheel: usize, much: f32| {
            self.counts[manual][bar][wheel] += sign * (65_536.0 * much) as i32;
        };
        let pitch = i32::from(pitch);
        if manual < 2 {
            add(bar, wheel(pitch, bar), wired(pitch, bar));
        } else if bar < 2 {
            for (over, much) in PEDALS[bar] {
                add(bar, folded(pitch + over - key(0), 0), much);
            }
        }
        if bar == BARS - 1 {
            self.last[manual] = self.last[manual].wrapping_add_signed(sign);
        }
    }

    /// On by one tick.
    pub fn tick(&mut self) {
        let mut n = 0;
        while n < self.going.len() {
            let g = &mut self.going[n];
            let now = g.since;
            g.since += 1;
            let g = *g;
            let mut done = true;
            for bar in 0..BARS {
                let off = now >= g.off[bar][0] && now < g.off[bar][1];
                let there = now >= g.at[bar];
                done &= there && now >= g.off[bar][1];
                if there {
                    self.wire(g.manual as usize, g.pitch, bar, g.down != off);
                }
            }
            if done {
                self.going.swap_remove(n);
            } else {
                n += 1;
            }
        }
    }

    /// What `manual` asks of each wheel with its drawbars as loud as `bars`;
    /// added to `out`.
    pub fn ask(&self, manual: usize, bars: &[f32; BARS], out: &mut [[f32; 8]; LANES]) {
        for (counts, much) in self.counts[manual].iter().zip(bars) {
            if *much == 0.0 {
                continue;
            }
            let by = much * (1.0 / 65_536.0);
            for (out, n) in out.as_flattened_mut().iter_mut().zip(counts) {
                *out += *n as f32 * by;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(m: &mut Manuals) {
        for _ in 0..200 {
            m.tick();
        }
    }

    #[test]
    fn each_drawbar_is_a_harmonic_of_the_key_as_near_as_the_wheels_have_it() {
        // Middle C: 16′ is the C below, 8′ is itself.
        let hz = |bar| super::super::wheels::hertz(wheel(60, bar));
        let times = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
        for (bar, times) in times.into_iter().enumerate() {
            let cents = 1200.0 * (hz(bar) / (hz(2) * times)).log2();
            println!(
                "drawbar {}: wheel {}, {cents:+.1} cents",
                bar + 1,
                wheel(60, bar) + 1
            );
            assert!(cents.abs() < 15.0);
        }
    }

    #[test]
    fn it_folds_back_at_both_ends() {
        // The lowest C of the manual: 16′ is the same as 8′.
        assert_eq!(wheel(36, 0), wheel(36, 2));
        // From F# in the third octave up, 1′ is an octave lower.
        assert_eq!(wheel(78, 8), 90);
        assert_eq!(wheel(79, 8), wheel(67, 8));
        // The top key: 1′ two octaves down, and 1⅓′ one.
        assert_eq!(wheel(96, 8), wheel(72, 8));
        assert_eq!(wheel(96, 7), wheel(84, 7));
        for pitch in 0..128 {
            for bar in 0..BARS {
                assert!((12..91).contains(&wheel(pitch, bar)));
            }
        }
    }

    #[test]
    fn what_was_put_on_is_all_taken_off_again() {
        let mut m = Manuals::new(6_000.0);
        for round in 0..20u8 {
            for k in 0..40u8 {
                m.go(usize::from(k % 3), 36 + k, round % 2 == 0, 0.5, 1.0);
                m.tick();
            }
        }
        assert!(m.busy());
        for manual in 0..3 {
            for k in 0..128 {
                m.go(manual, k, false, 0.5, 1.0);
            }
        }
        settle(&mut m);
        assert!(!m.busy());
        assert!(m
            .counts
            .as_flattened()
            .as_flattened()
            .iter()
            .all(|n| *n == 0));
        assert!(m.touch.as_flattened().iter().all(|t| *t == 0));
    }

    #[test]
    fn the_nine_do_not_touch_together_and_a_quick_finger_is_quicker() {
        let spread = |velocity: f32| {
            let mut m = Manuals::new(48_000.0);
            m.go(0, 60, true, velocity, 0.0);
            let mut times = Vec::new();
            for t in 0..2_000 {
                m.tick();
                times.resize(m.touch[0][60].count_ones() as usize, t);
            }
            assert_eq!(times.len(), 9);
            f64::from(times[8] - times[0]) / 48.0
        };
        let (slow, quick) = (spread(0.1), spread(1.0));
        println!("from the first contact to the last: {slow:.1} ms slowly, {quick:.1} ms quickly");
        assert!(slow > 3.0 * quick && quick > 0.5);
    }

    #[test]
    fn a_step_of_a_drawbar_is_three_decibels() {
        assert_eq!(level(8.0), 1.0);
        assert_eq!(level(0.0), 0.0);
        for out in 2..=8 {
            let db = 20.0 * (level(out as f32) / level(out as f32 - 1.0)).log10();
            assert!((db - 3.0).abs() < 1e-3);
        }
    }
}
