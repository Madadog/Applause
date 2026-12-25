//! **Somebody more, made of somebody who plays**: what makes eight players
//! sound like sixteen without their playing it.
//!
//! What a player plays is kept for a fifth of a second and heard again, later
//! by as much as another would have been late, and at that other's own pitch. It
//! is known how far the one who played was out of tune at every moment, and how
//! they shook; that is taken out, by reading a little faster or slower, and the
//! other's own put in. So the two begin apart, drift apart, and shake each in
//! their own time, which is what tells two people from one: a chorus, which
//! shakes everybody together, cannot do that.
//!
//! The delay is the sum of all the differences in pitch, so a steady one would
//! run away with it. Whoever is behind plays a little sharp and whoever is
//! ahead a little flat, until they are where they should be: a few cents.
//!
//! It costs a tenth of what a player does. What it cannot do is another bow
//! stroke: the noise and the bite of the beginning are the same twice. And two
//! notes of one player go to the same other, with the same shake.

use super::course::TICK;
use crate::crowd::{Apart, Holding, Person, Turn};
use crate::effects::common::{biquad_coeffs, Biquad, FilterMode};

/// Seconds kept.
const KEPT: f32 = 0.17;
/// Samples after which the pitch is worked out again.
const EVERY: usize = 32;
/// Semitones a second of lateness is made up with, and at the most.
const PULL: f32 = 5.0;
const MOST: f32 = 0.25;
/// Quieter than this nobody hears it being moved.
const SILENT: f32 = 1e-5;
/// Notes that can be on their way at once.
const SOON: usize = 6;

/// What is known of the one who plays, for every sample.
pub struct Played<'a> {
    /// Which sample the first of these is, since the beginning.
    pub from: u64,
    pub sound: &'a [f32],
    /// Semitones away from where the note is written, by ear and by shaking, and
    /// how deep the shaking is just then, in semitones.
    pub bent: &'a [[f32; 2]],
    /// Whether the shaking only goes up, and how fast it usually is.
    pub up: bool,
    pub rate: f32,
}

/// What there was before a note, as far as whoever plays it says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Before {
    /// Nobody says: it is by whether anything of it is still heard.
    Heard,
    /// Another, which this one goes on from.
    Another,
    /// Nothing, for a while: the instrument was put down.
    Nothing,
}

pub struct Beside {
    rate: f32,
    sound: Box<[f32]>,
    bent: Box<[f32]>,
    at: usize,
    /// Samples ago that is heard now, and that should be.
    ago: f32,
    to: f32,
    /// Samples more or less of that with every sample.
    by: f32,
    /// Notes that are to begin, and when.
    soon: [Option<(u64, Turn, f32, Before)>; SOON],
    person: Person,
    holding: Holding,
    tone: [Biquad; 2],
    /// How loud it was lately.
    loud: f32,
}

impl Beside {
    pub fn new(rate: f32) -> Self {
        let room = ((KEPT * rate) as usize + 8).next_power_of_two();
        Beside {
            rate,
            sound: vec![0.0; room].into_boxed_slice(),
            bent: vec![0.0; room].into_boxed_slice(),
            at: 0,
            ago: 0.02 * rate,
            to: 0.02 * rate,
            by: 0.0,
            soon: [None; SOON],
            person: Person::NOBODY,
            holding: Holding::default(),
            tone: Default::default(),
            loud: 0.0,
        }
    }

    /// Be `p`, whose instrument is another: `a` and `b`, some -2 to 2, say how.
    pub fn become_a(&mut self, p: Person, a: f32, b: f32) {
        self.person = p;
        let hz = |f: f32, x: f32| f * 2f32.powf(0.35 * x);
        let hill = |f: f32, db: f32| biquad_coeffs(FilterMode::Peak, self.rate, f, 0.9, db);
        self.tone[0].set(hill(hz(650.0, b), 1.8 * a));
        self.tone[1].set(hill(hz(2600.0, a), 1.6 * b + 0.6 * p.bright));
    }

    /// The one who plays begins a note at `when`, `late` seconds after the beat,
    /// and this one makes `turn` of it.
    pub fn begin(&mut self, when: u64, turn: &Turn, late: f32, before: Before) {
        let free = self.soon.iter().position(Option::is_none);
        if free.is_none() {
            // More than anybody plays: the first is as good as begun.
            self.soon.rotate_left(1);
        }
        self.soon[free.unwrap_or(SOON - 1)] = Some((when, *turn, late, before));
    }

    fn begins(&mut self, turn: &Turn, late: f32, before: Before) {
        // Never with them: two that begin as one are one.
        let after = (turn.late - 0.5 * late).clamp(0.009, 0.1);
        self.to = after * self.rate;
        let silent = match before {
            Before::Heard => self.loud < SILENT,
            Before::Another => false,
            Before::Nothing => true,
        };
        match silent {
            true => {
                (self.ago, self.by) = (self.to, 0.0);
                self.holding = Holding::begin(turn);
            }
            false => self.holding.go_on(turn),
        }
    }

    pub fn clear(&mut self) {
        self.forget();
        self.soon = [None; SOON];
    }

    fn forget(&mut self) {
        self.sound.fill(0.0);
        self.bent.fill(0.0);
        self.tone.iter_mut().for_each(Biquad::reset);
        self.loud = 0.0;
    }

    /// Samples `which` of what is played, from now on.
    fn keep(&mut self, p: &Played, which: std::ops::Range<usize>) {
        let mask = self.sound.len() - 1;
        let both = p.sound[which.clone()].iter().zip(&p.bent[which]);
        for (k, (x, b)) in both.enumerate() {
            self.sound[(self.at + k) & mask] = *x;
            self.bent[(self.at + k) & mask] = b[0];
        }
    }

    /// What this one plays, up to [`TICK`] samples of it, in place of `out`.
    pub fn run(&mut self, p: &Played, apart: &Apart, out: &mut [f32]) {
        let mask = self.sound.len() - 1;
        let n = out.len().min(TICK);
        self.keep(p, 0..n);
        let mut k = 0;
        while k < n {
            let now = p.from + k as u64;
            while let Some((_, turn, late, before)) = self.soon[0].filter(|s| s.0 <= now) {
                self.soon[0] = None;
                self.soon.rotate_left(1);
                if before == Before::Nothing {
                    // All that was before this, and nothing from here on.
                    self.forget();
                    self.keep(p, k..n);
                }
                self.begins(&turn, late, before);
            }
            let every = EVERY as u64;
            if now.is_multiple_of(every) {
                self.steer(p, p.bent[k][1], apart);
            }
            let mut m = (n - k).min((every - now % every) as usize);
            if let Some((when, ..)) = self.soon[0] {
                m = m.min((when - now) as usize);
            }
            for y in &mut out[k..k + m] {
                // Between the second and the third of four.
                self.ago += self.by;
                let whole = self.ago as usize;
                let part = self.ago - whole as f32;
                let x = |back: usize| self.sound[self.at.wrapping_sub(whole + back) & mask];
                let (a, b, c, d) = (x(0), x(1), x(2), x(3));
                let t = part;
                // From `b`, one sample ago, towards the older `c`.
                let (c1, c2, c3) = (
                    0.5 * (c - a),
                    a - 2.5 * b + 2.0 * c - 0.5 * d,
                    0.5 * (d - a) + 1.5 * (b - c),
                );
                *y = ((c3 * t + c2) * t + c1) * t + b;
                self.at += 1;
            }
            k += m;
        }
        // It went on as it was read.
        let out = &mut out[..n];
        let mut none = [0.0f32; TICK];
        for t in &mut self.tone {
            t.process(out, &mut none[..n]);
        }
        let peak = out.iter().fold(0.0f32, |m, y| m.max(y.abs()));
        let fall = 1.0 - n as f32 / (0.05 * self.rate);
        self.loud = peak.max(self.loud * fall.max(0.0));
    }

    /// How fast to read from here on.
    fn steer(&mut self, p: &Played, deep: f32, apart: &Apart) {
        let mask = self.sound.len() - 1;
        let dt = EVERY as f32 / self.rate;
        let sway = self.holding.go(dt, p.rate * self.person.rate, apart);
        let turn = std::f32::consts::TAU * sway.turn;
        let deep = deep * self.person.depth * sway.deep;
        let shake = match p.up {
            true => deep * (1.0 - turn.cos()),
            false => deep * turn.sin(),
        };
        let was = self.bent[self.at.wrapping_sub(self.ago as usize + 1) & mask];
        let behind = (self.ago - self.to) / self.rate;
        let own = sway.off + shake + (PULL * behind).clamp(-MOST, MOST);
        // Read `r` times as fast and it is later by 1 - r with every sample.
        let x = (own - was) * std::f32::consts::LN_2 / 12.0;
        let by = -(x + 0.5 * x * x);
        let most = self.sound.len() as f32 - 8.0 - 2.0 * TICK as f32;
        let to = (self.ago + by * EVERY as f32).clamp(2.0, most);
        self.by = (to - self.ago) / EVERY as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crowd::{Crowd, Moment};

    const RATE: f32 = 48_000.0;

    /// A sine that shakes, as it is played and as it is heard again.
    fn heard(seconds: f32, hz: f32, loose: f32) -> (Vec<f32>, Vec<f32>) {
        let n = (seconds * RATE) as usize;
        let c = Crowd::new(3, 2, Apart::players(loose));
        let m = Moment {
            which: 0,
            gap: 1.0,
            rested: true,
        };
        let (p, q) = (c.person(0), c.person(1));
        let turn = c.note(1, &q, m);
        let mut b = Beside::new(RATE);
        b.become_a(q, 0.0, 0.0);
        b.begin(0, &turn, c.note(0, &p, m).late, Before::Heard);
        let (mut x, mut y) = (vec![0.0; n], vec![0.0; n]);
        let (mut phase, mut t) = (0.0f64, 0usize);
        for (x, y) in x.chunks_mut(TICK).zip(y.chunks_mut(TICK)) {
            let mut bent = [[0.0f32, 0.3]; TICK];
            for (x, b) in x.iter_mut().zip(&mut bent) {
                b[0] = 0.3 * (std::f32::consts::TAU * 6.0 * t as f32 / RATE).sin() + 0.06;
                phase += f64::from(hz * 2f32.powf(b[0] / 12.0) / RATE);
                *x = (std::f64::consts::TAU * phase).sin() as f32;
                t += 1;
            }
            let p = Played {
                from: (t - x.len()) as u64,
                sound: x,
                bent: &bent[..x.len()],
                up: false,
                rate: 6.0,
            };
            b.run(&p, &c.apart, y);
        }
        (x, y)
    }

    /// The pitch over short stretches, in semitones from `hz`, by how long so
    /// many zeros take.
    fn pitches(x: &[f32], hz: f32) -> Vec<f32> {
        let mut at = Vec::new();
        for k in 1..x.len() {
            if x[k - 1] < 0.0 && x[k] >= 0.0 {
                at.push(k as f32 - x[k] / (x[k] - x[k - 1]));
            }
        }
        let over = at.windows(9).step_by(4).map(|w| (w[8] - w[0]) / 8.0);
        over.map(|p| 12.0 * (RATE / p / hz).log2()).collect()
    }

    #[test]
    fn it_shakes_in_its_own_time_and_not_with_whom_it_was_made_of() {
        let (x, y) = heard(8.0, 880.0, 0.5);
        let from = 12_000;
        let (a, b) = (pitches(&x[from..], 880.0), pitches(&y[from..], 880.0));
        let n = a.len().min(b.len());
        let about = |x: &[f32]| {
            let mean = x.iter().sum::<f32>() / x.len() as f32;
            let of: Vec<f32> = x.iter().map(|v| v - mean).collect();
            let size = of.iter().map(|v| v * v).sum::<f32>().sqrt();
            (of, size, mean)
        };
        let ((da, sa, _), (db, sb, mean)) = (about(&a[..n]), about(&b[..n]));
        let alike = da.iter().zip(&db).map(|(x, y)| x * y).sum::<f32>() / (sa * sb);
        assert!(alike.abs() < 0.35, "they shake together: {alike}");
        // As deep, for a person, and not further out than one is.
        assert!((0.4..2.0).contains(&(sb / sa)), "{}", sb / sa);
        assert!(mean.abs() < 0.2, "{mean}");
    }

    #[test]
    fn it_is_late_and_never_runs_away() {
        let (x, y) = heard(12.0, 220.0, 1.0);
        let begins = |x: &[f32]| x.iter().position(|v| v.abs() > 0.05).unwrap();
        let late = (begins(&y) - begins(&x)) as f32 / RATE;
        assert!((0.008..0.11).contains(&late), "{late}");
        let end = y.len() - 4800;
        let loud = y[end..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.8..1.3).contains(&loud), "{loud}");
    }
}
