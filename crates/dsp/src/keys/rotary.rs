//! **A loudspeaker that turns**: a horn above for the highs and a drum below
//! for the lows, each on a motor of its own, in a wooden cabinet with two
//! microphones before it.
//!
//! It is not an effect that was thought up but a thing that stands in a room, and
//! so it is worked out from where everything is. The mouth of the horn goes round
//! a circle; at every moment it is so far from a microphone, and that far is how
//! late it is heard and how loud. Coming nearer it is heard earlier and earlier,
//! and that is the pitch going up (Smith, Serafin, Abel and Berners, on simulating
//! it so, at DAFx 2002). It is louder from in front of its mouth than from behind,
//! and its highs much more so, and that is the tone going round with it. Then each of the four walls has a picture of it, turning the other
//! way, a little later and duller.
//!
//! | | horn | drum |
//! |---|---|---|
//! | from | 800 Hz up | 800 Hz down |
//! | mouth goes round at | 18 cm | 13 cm |
//! | turns the | one way | other way |
//! | slow, fast | 0.8, 6.7 a second | 0.67, 5.7 a second |
//! | on its way for (two thirds of it) | 0.3 s up, 0.5 s down | 1.6 s up, 1.9 s down |
//!
//! The horn is plastic and is there at once. The drum is wood and a foot and a
//! half across, and is not: for some seconds the two are at speeds of their own,
//! which is the sound everybody waits for.
//!
//! It is given one side and gives two. It keeps its own time, in steps of a
//! sixth of a millisecond: where everything is is worked out at each, and between
//! them it goes in straight lines, so the size of the blocks it is asked for does
//! not matter.

use std::f64::consts::TAU;

use super::half::settle;
use super::two::Two;
use super::valve::Valve;
use crate::effects::common::FilterMode;

/// Metres a second.
const SOUND: f64 = 343.0;
/// The most samples a step has.
const MOST: usize = 32;

/// How it is set. All of it can be moved at any time, and gets there smoothly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    /// Turns a second the horn and the drum are to be at.
    pub speed: [f32; 2],
    /// How many times as long as they take of themselves to get there: going
    /// up, going down.
    pub ramp: [f32; 2],
    /// From −1, only the drum, to 1, only the horn.
    pub balance: f32,
    /// How far to its side of the front each microphone is, in degrees, and how
    /// far from the axle, in metres.
    pub angle: f32,
    pub distance: f32,
    /// How much of what the walls give back.
    pub walls: f32,
    /// How hard its amplifier is driven.
    pub drive: f32,
}

/// The speeds they are built for, slow and fast, horn and drum.
pub const SLOW: [f32; 2] = [0.8, 0.67];
pub const FAST: [f32; 2] = [6.7, 5.7];

impl Default for Set {
    fn default() -> Self {
        Set {
            speed: SLOW,
            ramp: [1.0; 2],
            balance: 0.0,
            angle: 55.0,
            distance: 0.6,
            walls: 1.0,
            drive: 0.2,
        }
    }
}

/// What makes the one a horn and the other a drum.
#[derive(Clone, Copy, Debug)]
struct Make {
    /// How far from the axle it sounds, in metres.
    out: f64,
    /// Seconds to cover two thirds of the way to a speed: up, down.
    slow: [f64; 2],
    /// Which way round.
    way: f64,
    /// Above this it is beamed.
    beam: f32,
    /// How loud it is from straight behind, under that and over it; and how much
    /// sooner it is that than halfway round.
    behind: [f32; 2],
    narrow: [f32; 2],
    /// What makes it, on the whole of a turn, about as loud as what goes in.
    loud: f32,
}

const HORN: Make = Make {
    out: 0.18,
    slow: [0.30, 0.50],
    way: 1.0,
    beam: 2_600.0,
    behind: [0.34, 0.05],
    narrow: [0.0, 1.0],
    loud: 1.3,
};
const DRUM: Make = Make {
    out: 0.13,
    slow: [1.6, 1.9],
    way: -1.0,
    beam: 260.0,
    behind: [0.88, 0.30],
    narrow: [0.0, 0.3],
    loud: 0.85,
};

/// Where the walls are from the axle: in front, behind, and to the sides.
const WALLS: [([f64; 2], f64); 4] = [
    ([1.0, 0.0], 0.26),
    ([-1.0, 0.0], 0.26),
    ([0.0, 1.0], 0.37),
    ([0.0, -1.0], 0.37),
];
/// How much a wall gives back, under where it is beamed and over it.
const BACK: [f32; 2] = [0.55, 0.38];

/// Straight there, and off each wall.
const PATHS: usize = 1 + WALLS.len();
/// For one microphone, made up to eight, and for both.
const SIDE: usize = PATHS.next_multiple_of(8);
const WAYS: usize = 2 * SIDE;

/// All the ways from one rotor to the microphones at one moment.
#[derive(Clone, Copy, Debug, Default)]
struct Ways {
    /// How many samples late.
    late: [f32; WAYS],
    /// How loud, what is under its beam and what is over it.
    loud: [[f32; WAYS]; 2],
}

/// One of the two, turning.
#[derive(Clone, Debug)]
struct Rotor {
    make: Make,
    /// In turns, and turns a second.
    at: f64,
    speed: f64,
    /// What it has said, in pairs: under its beam and over it. The first few are
    /// there again at the end, so that no read goes round.
    said: Box<[[f32; 2]]>,
    head: usize,
    low: f32,
    by: f32,
    from: Ways,
    to: Ways,
}

/// How many more there are than go round.
const AGAIN: usize = 4;

impl Rotor {
    fn new(make: Make, at: f64, rate: f64) -> Self {
        // Two metres.
        let long = ((2.0 / SOUND * rate) as usize + MOST).next_power_of_two();
        Rotor {
            make,
            at,
            speed: 0.0,
            said: vec![[0.0; 2]; long + AGAIN].into_boxed_slice(),
            head: 0,
            low: 0.0,
            by: 1.0 - (-std::f32::consts::TAU * make.beam / rate as f32).exp(),
            from: Ways::default(),
            to: Ways::default(),
        }
    }

    fn clear(&mut self) {
        self.said.fill([0.0; 2]);
        self.low = 0.0;
    }

    /// On by `seconds`, towards `speed`: exactly, however long that is.
    fn turn(&mut self, seconds: f64, speed: f64, ramp: [f32; 2]) {
        let up = usize::from(speed < self.speed);
        let slow = self.make.slow[up] * f64::from(ramp[up]);
        let left = (-seconds / slow).exp();
        let off = self.speed - speed;
        self.at += self.make.way * (speed * seconds + off * slow * (1.0 - left));
        self.at -= self.at.floor();
        self.speed = speed + off * left;
        if (self.speed - speed).abs() < 1e-5 {
            self.speed = speed;
        }
    }

    /// Where everything is now.
    fn ways(&self, s: &Eased, rate: f64) -> Ways {
        let mut ways = Ways::default();
        let far = f64::from(s.distance);
        // What nobody can hear is how long it takes to get to the nearest there
        // is, so it is left out.
        let nearest = far - self.make.out;
        let (sin, cos) = (TAU * self.at).sin_cos();
        let mouth = [self.make.out * cos, self.make.out * sin];
        for side in 0..2 {
            let angle = f64::from(if side == 0 { -s.angle } else { s.angle }).to_radians();
            let to = [angle.cos(), angle.sin()];
            let mic = to.map(|x| x * far);
            for path in 0..PATHS {
                let (mut from, mut faces, mut give) = (mouth, [cos, sin], [1.0; 2]);
                if path > 0 {
                    let (wall, off) = WALLS[path - 1];
                    let dot = |a: [f64; 2]| a[0] * wall[0] + a[1] * wall[1];
                    let (beyond, turned) = (2.0 * (off - dot(from)), 2.0 * dot(faces));
                    for k in 0..2 {
                        from[k] += beyond * wall[k];
                        faces[k] -= turned * wall[k];
                    }
                    // A wall gives nothing to who is behind it.
                    let seen = (0.5 - 0.5 * dot(to)) as f32 * s.walls;
                    give = BACK.map(|b| b * seen);
                }
                let line = [mic[0] - from[0], mic[1] - from[1]];
                let long = (line[0] * line[0] + line[1] * line[1]).sqrt().max(0.02);
                let front = ((line[0] * faces[0] + line[1] * faces[1]) / long) as f32;
                let front = 0.5 + 0.5 * front.clamp(-1.0, 1.0);
                let loud = (far / long).min(4.0) as f32;
                let way = side * SIDE + path;
                ways.late[way] = (2.0 + (long - nearest).max(0.0) / SOUND * rate) as f32;
                for k in 0..2 {
                    let (behind, narrow) = (self.make.behind[k], self.make.narrow[k]);
                    let beam = front * (1.0 - narrow + narrow * front);
                    let beam = behind + (1.0 - behind) * beam;
                    ways.loud[k][way] = loud * give[k] * beam;
                }
            }
        }
        ways
    }

    #[inline(always)]
    fn say(&mut self, x: f32) {
        self.low += self.by * (x - self.low);
        let two = [self.low, x - self.low];
        let long = self.said.len() - AGAIN;
        self.said[self.head] = two;
        if self.head < AGAIN {
            self.said[long + self.head] = two;
        }
        self.head = (self.head + 1) & (long - 1);
    }

    /// `x`, heard at both microphones, from `part` of the step on, by `on` of it
    /// a sample; added to `out`.
    fn play(&mut self, x: &[f32], out: &mut [[f32; 2]], part: f32, on: f32) {
        let round = self.said.len() - AGAIN - 1;
        let (from, to) = (self.from, self.to);
        for (i, (x, out)) in x.iter().zip(out).enumerate() {
            self.say(*x);
            let t = part + on * (i + 1) as f32;
            // How far back each way reads, and how much of each of the four there:
            // Lagrange's, through four, the oldest first.
            let mut whole = [0i32; WAYS];
            let mut w = [[0.0f32; WAYS]; 4];
            for n in 0..WAYS {
                let late = from.late[n] + t * (to.late[n] - from.late[n]);
                // SAFETY: a number, of a few samples, and never more than there are
                // in the two metres it is made long enough for.
                whole[n] = unsafe { late.to_int_unchecked() };
                let f = late - whole[n] as f32;
                let (a, b, c) = (f + 1.0, f - 1.0, f - 2.0);
                w[0][n] = a * f * b * (1.0 / 6.0);
                w[1][n] = a * f * c * -0.5;
                w[2][n] = a * b * c * 0.5;
                w[3][n] = f * b * c * (-1.0 / 6.0);
            }
            let mut heard = [[0.0f32; WAYS]; 2];
            for n in (0..PATHS).chain(SIDE..SIDE + PATHS) {
                // The newest is one behind the head.
                let at = (self.head + round - 2 - whole[n] as usize) & round;
                let four = &self.said[at..at + 4];
                for k in 0..2 {
                    heard[k][n] = (w[0][n] * four[0][k] + w[1][n] * four[1][k])
                        + (w[2][n] * four[2][k] + w[3][n] * four[3][k]);
                }
            }
            let mut sum = [0.0f32; WAYS];
            for k in 0..2 {
                for n in 0..WAYS {
                    let (g, h) = (from.loud[k][n], to.loud[k][n]);
                    sum[n] += heard[k][n] * (g + t * (h - g));
                }
            }
            for side in 0..2 {
                let s = &sum[side * SIDE..];
                out[side] += (s[0] + s[1]) + (s[2] + s[3]) + s[4];
            }
        }
    }
}

/// Where what can be moved by hand has got to.
#[derive(Clone, Copy, Debug)]
struct Eased {
    levels: [f32; 2],
    angle: f32,
    distance: f32,
    walls: f32,
    drive: f32,
}

/// A filter as steep as the crossover is: the same one twice.
#[derive(Clone, Copy, Debug)]
struct Steep([Two; 2]);

impl Steep {
    fn new(mode: FilterMode, rate: f32, hz: f32) -> Self {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        Steep([Two::new(mode, rate, hz, q, 0.0); 2])
    }

    #[inline(always)]
    fn one(&mut self, x: f32) -> f32 {
        let [a, b] = &mut self.0;
        b.one(a.one(f64::from(x))) as f32
    }
}

/// Where the one leaves off and the other begins.
pub const CROSSING: f32 = 800.0;

/// The whole of it.
#[derive(Clone, Debug)]
pub struct Rotary {
    rate: f64,
    set: Set,
    now: Eased,
    valve: Valve,
    cross: [Steep; 2],
    /// Where a horn's driver leaves off, and a woofer.
    ends: [Steep; 2],
    rotors: [Rotor; 2],
    /// Samples in a step, and how many of this one are left.
    step: usize,
    left: usize,
    /// How much of the way a hand's move has left after a step.
    ease: f32,
}

impl Rotary {
    pub fn new(rate: f32) -> Self {
        let fine = f64::from(rate);
        let step = ((rate / 6_000.0).round() as usize).clamp(2, MOST);
        let mut rotary = Rotary {
            rate: fine,
            set: Set::default(),
            now: Eased {
                levels: [1.0; 2],
                angle: 0.0,
                distance: 1.0,
                walls: 1.0,
                drive: 0.0,
            },
            valve: Valve::new(rate),
            cross: [
                Steep::new(FilterMode::HighPass, rate, CROSSING),
                Steep::new(FilterMode::LowPass, rate, CROSSING),
            ],
            ends: [
                Steep::new(FilterMode::LowPass, rate, 9_500.0f32.min(0.4 * rate)),
                Steep::new(FilterMode::HighPass, rate, 32.0),
            ],
            rotors: [Rotor::new(HORN, 0.0, fine), Rotor::new(DRUM, 0.3, fine)],
            step,
            left: 0,
            ease: (-(step as f32) / (0.025 * rate)).exp(),
        };
        rotary.arrive();
        rotary
    }

    pub fn set(&mut self, set: Set) {
        self.set = set;
    }

    fn eased(&self) -> Eased {
        let b = self.set.balance.clamp(-1.0, 1.0);
        Eased {
            levels: [(1.0 + b).min(1.0), (1.0 - b).min(1.0)],
            angle: self.set.angle.clamp(0.0, 180.0),
            distance: self.set.distance.clamp(0.3, 6.0),
            walls: self.set.walls.clamp(0.0, 1.0),
            drive: self.set.drive.clamp(0.0, 1.0),
        }
    }

    /// Everything where it is set to, the motors at their speeds, and nothing
    /// in it: where one starts from.
    pub fn arrive(&mut self) {
        self.now = self.eased();
        for (r, speed) in self.rotors.iter_mut().zip(self.set.speed) {
            r.speed = f64::from(speed);
        }
        self.clear();
    }

    /// Nothing in it. The rotors stay where they are and go on as they were.
    pub fn clear(&mut self) {
        self.valve.clear();
        self.now = self.eased();
        self.valve.set(self.now.drive);
        for s in self.cross.iter_mut().chain(&mut self.ends) {
            s.0.iter_mut().for_each(Two::clear);
        }
        for r in &mut self.rotors {
            r.clear();
            r.to = r.ways(&self.now, self.rate);
        }
        self.left = 0;
    }

    /// Put the rotors where they would be had they turned at their speeds for
    /// `seconds`. Only while nothing sounds.
    pub fn place(&mut self, seconds: f64) {
        for (r, at) in self.rotors.iter_mut().zip([0.0, 0.3]) {
            r.at = (at + r.make.way * (r.speed * seconds)).rem_euclid(1.0);
        }
    }

    /// How far round the horn and the drum are, in turns from straight ahead.
    pub fn angles(&self) -> [f32; 2] {
        self.rotors.each_ref().map(|r| r.at as f32)
    }

    /// How fast they go, in turns a second.
    pub fn speeds(&self) -> [f32; 2] {
        self.rotors.each_ref().map(|r| r.speed as f32)
    }

    fn turn(&mut self) {
        let seconds = self.step as f64 / self.rate;
        for (r, speed) in self.rotors.iter_mut().zip(self.set.speed) {
            r.turn(seconds, f64::from(speed), self.set.ramp);
        }
    }

    fn tick(&mut self) {
        self.turn();
        let to = self.eased();
        let near = |now: f32, to: f32| {
            let next = to + (now - to) * self.ease;
            if (next - to).abs() < 1e-5 {
                to
            } else {
                next
            }
        };
        let was = self.now;
        self.now = Eased {
            levels: std::array::from_fn(|k| near(was.levels[k], to.levels[k])),
            angle: near(was.angle, to.angle),
            distance: near(was.distance, to.distance),
            walls: near(was.walls, to.walls),
            drive: near(was.drive, to.drive),
        };
        if self.now.drive != was.drive {
            self.valve.set(self.now.drive);
        }
        for (r, level) in self.rotors.iter_mut().zip(self.now.levels) {
            r.from = r.to;
            r.to = r.ways(&self.now, self.rate);
            for x in r.to.loud.as_flattened_mut() {
                *x *= level * r.make.loud;
            }
            settle(std::slice::from_mut(&mut r.low));
        }
        self.valve.settle();
        for s in self.cross.iter_mut().chain(&mut self.ends) {
            s.0.iter_mut().for_each(Two::settle);
        }
    }

    /// `x` through it, to two sides.
    pub fn run(&mut self, x: &[f32], l: &mut [f32], r: &mut [f32]) {
        let mut at = 0;
        while at < x.len() {
            if self.left == 0 {
                self.tick();
                self.left = self.step;
            }
            let n = self.left.min(x.len() - at);
            let part = (self.step - self.left) as f32 / self.step as f32;
            let on = 1.0 / self.step as f32;
            let (mut horn, mut drum) = ([0.0f32; MOST], [0.0f32; MOST]);
            for k in 0..n {
                let y = self.valve.one(x[at + k]);
                let high = self.cross[0].one(y);
                let low = self.cross[1].one(y);
                horn[k] = self.ends[0].one(high);
                drum[k] = self.ends[1].one(low);
            }
            let mut out = [[0.0f32; 2]; MOST];
            self.rotors[0].play(&horn[..n], &mut out[..n], part, on);
            self.rotors[1].play(&drum[..n], &mut out[..n], part, on);
            for (k, out) in out[..n].iter().enumerate() {
                (l[at + k], r[at + k]) = (out[0], out[1]);
            }
            self.left -= n;
            at += n;
        }
    }

    /// `n` samples in which nothing is heard: only the motors run.
    pub fn idle(&mut self, n: usize) {
        let mut n = n;
        while n > 0 {
            if self.left == 0 {
                self.turn();
                self.left = self.step;
            }
            let on = self.left.min(n);
            self.left -= on;
            n -= on;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn sine(hz: f32, n: usize, level: f32) -> Vec<f32> {
        let turn = |i: usize| (f64::from(hz) * i as f64 / f64::from(RATE)).fract();
        (0..n)
            .map(|i| level * (TAU * turn(i)).sin() as f32)
            .collect()
    }

    fn at(speed: [f32; 2]) -> Set {
        Set {
            speed,
            drive: 0.0,
            ..Set::default()
        }
    }

    fn through(set: Set, x: &[f32]) -> (Rotary, Vec<f32>, Vec<f32>) {
        let mut rotary = Rotary::new(RATE);
        rotary.set(set);
        rotary.arrive();
        let (mut l, mut r) = (vec![0.0; x.len()], vec![0.0; x.len()]);
        rotary.run(x, &mut l, &mut r);
        (rotary, l, r)
    }

    /// Its frequency, every so often: from the time between two crossings.
    fn pitches(x: &[f32], every: usize) -> Vec<f64> {
        let ups: Vec<f64> = (1..x.len())
            .filter(|&n| x[n - 1] < 0.0 && x[n] >= 0.0)
            .map(|n| n as f64 - f64::from(x[n] / (x[n] - x[n - 1])))
            .collect();
        ups.windows(every + 1)
            .step_by(every)
            .map(|w| every as f64 * f64::from(RATE) / (w[every] - w[0]))
            .collect()
    }

    #[test]
    fn the_pitch_goes_up_and_down_by_as_much_as_the_mouth_moves() {
        // Far off, the mouth comes at the microphone as fast as it goes round.
        let mut set = at(FAST);
        (set.distance, set.walls) = (6.0, 0.0);
        for (hz, rotor, make) in [(2_000.0f32, 0, HORN), (600.0, 1, DRUM)] {
            set.balance = [1.0, -1.0][rotor];
            let (_, l, _) = through(set, &sine(hz, 96_000, 0.1));
            let all = pitches(&l[24_000..], (hz / 200.0) as usize * 2);
            let most = all.iter().fold(0.0f64, |m, p| m.max(*p));
            let least = all.iter().fold(1e9f64, |m, p| m.min(*p));
            let want = TAU * f64::from(FAST[rotor]) * make.out / SOUND;
            let (up, down) = (most / f64::from(hz) - 1.0, 1.0 - least / f64::from(hz));
            println!(
                "{hz} Hz: +{:.1} −{:.1} cents, the mouth's speed says {:.1}",
                1200.0 * (1.0 + up).log2(),
                -1200.0 * (1.0 - down).log2(),
                1200.0 * (1.0 + want).log2()
            );
            // A little more of the drum: what is beamed comes and goes, and is not
            // in step with what is not.
            let most = [0.1, 0.2][rotor];
            assert!((up / want - 1.0).abs() < most, "{up} {want}");
            assert!((down / want - 1.0).abs() < most, "{down} {want}");
        }
    }

    #[test]
    fn the_horn_is_there_long_before_the_drum() {
        let mut rotary = Rotary::new(RATE);
        rotary.set(at(SLOW));
        rotary.arrive();
        let mut there = [[0.0f64; 2]; 2];
        for (way, speed) in [FAST, SLOW].into_iter().enumerate() {
            rotary.set(at(speed));
            let from = [SLOW, FAST][way];
            for ms in 1..12_000 {
                rotary.idle(48);
                for (k, now) in rotary.speeds().into_iter().enumerate() {
                    let gone = (now - from[k]) / (speed[k] - from[k]);
                    if gone > 0.9 && there[way][k] == 0.0 {
                        there[way][k] = f64::from(ms) / 1000.0;
                    }
                }
            }
        }
        println!(
            "nine tenths of the way, horn and drum: up {:?} s, down {:?} s",
            there[0], there[1]
        );
        for way in 0..2 {
            for (k, make) in [HORN, DRUM].into_iter().enumerate() {
                let want = make.slow[way] * 10f64.ln();
                assert!((there[way][k] / want - 1.0).abs() < 0.02, "{there:?}");
            }
        }
    }

    #[test]
    fn it_turns_as_often_as_it_says_and_stops_where_it_is() {
        let mut rotary = Rotary::new(RATE);
        rotary.set(at(FAST));
        rotary.arrive();
        let was = rotary.angles();
        rotary.idle(480_000);
        for (k, way) in [1.0, -1.0].into_iter().enumerate() {
            let turned = (was[k] + way * FAST[k] * 10.0).rem_euclid(1.0);
            let off = (rotary.angles()[k] - turned).abs();
            assert!(off < 1e-3 || off > 0.999, "{k}: {off}");
        }
        rotary.set(at([0.0; 2]));
        rotary.idle(48_000 * 40);
        assert_eq!(rotary.speeds(), [0.0; 2]);
        let was = rotary.angles();
        rotary.idle(48_000);
        assert_eq!(rotary.angles(), was);
    }

    #[test]
    fn the_size_of_the_blocks_is_nothing_to_it() {
        let x = sine(700.0, 9_000, 0.3);
        let whole = through(at(FAST), &x);
        let mut rotary = Rotary::new(RATE);
        rotary.set(at(FAST));
        rotary.arrive();
        let (mut l, mut r) = (vec![0.0; x.len()], vec![0.0; x.len()]);
        let (mut at, mut n) = (0, 1);
        while at < x.len() {
            let to = (at + n).min(x.len());
            rotary.run(&x[at..to], &mut l[at..to], &mut r[at..to]);
            (at, n) = (to, n % 37 + 1);
        }
        assert_eq!(whole.1, l);
        assert_eq!(whole.2, r);
    }

    #[test]
    fn it_is_about_as_loud_as_what_goes_in() {
        let rms = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
        for hz in [100.0, 300.0, 1_500.0, 4_000.0] {
            for distance in [0.4, 0.6, 2.0] {
                let mut set = at(FAST);
                set.distance = distance;
                let x = sine(hz, 96_000, 0.1);
                let (_, l, r) = through(set, &x);
                let both = (0.5 * (rms(&l).powi(2) + rms(&r).powi(2))).sqrt();
                let db = 20.0 * (both / rms(&x)).log10();
                println!("{hz} Hz from {distance} m: {db:+.1} dB");
                assert!(db.abs() < 7.0);
            }
        }
    }
}
