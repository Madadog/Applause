//! **One machine**: a shaft, two works on it, and the housing round them.
//!
//! The shaft is what a key turns. It takes its time to run up and to run down,
//! and with a heavy *flywheel* its speed does so too and not only how loud it
//! is, so that a note winds itself up to its pitch and sinks away from it. Both
//! works are geared to it, so whatever it does (surge, slow down under the
//! wheel) they do together.

use super::housing::{Built, Ringing};
use super::params::{param as p, BEATS, BY_ITSELF, BY_KEY, BY_SONG, ONCE};
use super::sums::{fall, scatter, turned, Chance};
use super::works::{Kind, Told, Works, TICK};
use crate::keys::knobs::Values;

/// What is the same for every machine there is.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub rate: f32,
    /// Quarter notes a second.
    pub beats: f32,
    /// The bender, in semitones, and the wheel.
    pub bend: f32,
    pub wheel: f32,
}

/// Something that goes straight to where it is going until the next tick.
#[derive(Clone, Copy, Debug, Default)]
struct Slope {
    now: f32,
    by: f32,
}

impl Slope {
    fn to(&mut self, to: f32) {
        self.by = (to - self.now) / TICK as f32;
    }

    #[inline(always)]
    fn next(&mut self) -> f32 {
        self.now += self.by;
        self.now
    }
}

#[derive(Clone, Debug)]
pub struct Voice {
    pub key: u8,
    pub velocity: f32,
    /// The key is down, and the pedal holds it if it is not.
    pub down: bool,
    pub held: bool,
    pub sounds: bool,
    /// Which one of those struck since there was silence.
    pub age: u32,
    /// Semitones that this note alone is off its key, and what its own wheel
    /// is at.
    pub tune: f32,
    pub own: f32,
    /// How hard its own key is pressed, which does the same.
    pub pressed: f32,
    /// The key it is at now, which may be on its way to another.
    at: f32,
    works: [Works; 2],
    steps: [Slope; 2],
    /// What each works comes out at, left and right, and into the housing.
    loud: [[Slope; 3]; 2],
    pub ringing: Ringing,
    /// 0 is standing still and 1 is full speed.
    pub run: f32,
    /// The same of what strikes, which is there at once.
    full: f32,
    surge: f32,
    chance: Chance,
    wander: f32,
    last: [f32; 2],
    gap: [f32; 2],
    joins: bool,
    fresh: bool,
}

impl Voice {
    pub fn new(rate: f32) -> Self {
        Voice {
            key: 60,
            velocity: 0.0,
            down: false,
            held: false,
            sounds: false,
            age: 0,
            tune: 0.0,
            own: 0.0,
            pressed: 0.0,
            at: 60.0,
            works: [Works::new(rate), Works::new(rate)],
            steps: [Slope::default(); 2],
            loud: [[Slope::default(); 3]; 2],
            ringing: Ringing::new(),
            run: 0.0,
            full: 0.0,
            surge: 0.0,
            chance: Chance::new(1),
            wander: 0.0,
            last: [0.0; 2],
            gap: [0.0; 2],
            joins: false,
            fresh: false,
        }
    }

    pub fn stop(&mut self) {
        (self.sounds, self.down, self.held) = (false, false, false);
        (self.run, self.full) = (0.0, 0.0);
        (self.last, self.gap) = ([0.0; 2], [0.0; 2]);
    }

    /// Turned by a hand, or by the pedal.
    pub fn driven(&self) -> bool {
        self.down || self.held
    }

    /// How far round each works is.
    pub fn turns(&self) -> [f32; 2] {
        [self.works[0].turn(), self.works[1].turn()]
    }

    /// How many turns each makes a second.
    pub fn a_second(&self, rate: f32) -> [f32; 2] {
        let turns = |n: usize| self.steps[n].now * rate / self.works[n].steps().max(1) as f32;
        [turns(0), turns(1)]
    }

    /// Set going. `again` is whether it is the same machine that was sounding
    /// already, which is so of every note where there is only one: what rings goes on
    /// ringing, and what is still turning is not stopped first.
    pub fn start(&mut self, key: u8, velocity: f32, age: u32, v: &Values, now: &Now) {
        let again = self.sounds && (self.key == key || v.pick(p::KEYS) == 1);
        self.joins = self.sounds;
        let seed = scatter(u32::from(key) ^ (age << 8));
        if !again {
            self.ringing.still(seed);
            self.run = 0.0;
            self.loud = [[Slope::default(); 3]; 2];
        }
        (self.key, self.velocity, self.age) = (key, velocity, age);
        (self.down, self.held, self.sounds) = (true, false, true);
        (self.tune, self.own, self.pressed) = (0.0, 0.0, 0.0);
        if !again {
            self.at = f32::from(key);
        }
        (self.surge, self.wander) = (0.0, 0.0);
        self.chance = Chance::new(seed ^ 0xA5A5);
        self.begin(seed, again, v, now);
    }

    /// Both works from where they begin.
    fn begin(&mut self, seed: u32, kept: bool, v: &Values, now: &Now) {
        for n in 0..2 {
            let told = self.told(n, v, now);
            let kind = Kind::at(v.get([p::FIRST, p::SECOND][n] + p::KIND));
            self.works[n].start(kind, &told, scatter(seed ^ (n as u32 + 1)), kept);
        }
        self.fresh = true;
        self.tick(v, now);
    }

    /// What it is bent by is where it is, for a note that goes on from it: one
    /// that was bent up to the next has got there.
    pub fn settle(&mut self) {
        self.at += std::mem::take(&mut self.tune);
    }

    /// The one machine there is goes over to another key; `strikes` is whether
    /// it begins its turn again.
    pub fn change(&mut self, key: u8, velocity: f32, age: u32, v: &Values, now: &Now) {
        (self.key, self.velocity) = (key, velocity);
        (self.tune, self.own, self.pressed) = (0.0, 0.0, 0.0);
        self.down = true;
        if v.pick(p::TURNS) != BY_KEY {
            self.age = age;
            self.joins = true;
            self.begin(scatter(u32::from(key) ^ (age << 8)), true, v, now);
        }
    }

    /// How many times faster than it is told to the shaft turns.
    fn speed(&self, v: &Values, now: &Now) -> f32 {
        let fly = v.part(p::FLYWHEEL);
        let runs = 1.0 - fly * (1.0 - self.run);
        let wheel = now.wheel.max(self.own).max(self.pressed);
        let more = match v.pick(p::WHEEL) {
            1 => wheel,
            _ => 0.0,
        };
        let surge = match v.pick(p::WHEEL) {
            2 => (v.part(p::SURGE) + wheel).min(1.0),
            _ => v.part(p::SURGE),
        };
        let wander = 0.05 * v.part(p::WEAR) * self.wander;
        runs * (more + surge * turned(self.surge) + wander).exp2()
    }

    fn told(&self, n: usize, v: &Values, now: &Now) -> Told {
        let base = [p::FIRST, p::SECOND][n];
        let kind = Kind::at(v.get(base + p::KIND));
        let knobs = [0, 1, 2, 3].map(|k| v.part(base + p::KNOB + k));
        let speed = self.speed(v, now);
        let by = v.pick(p::TURNS);
        let gear = v.get(base + p::GEAR);
        let hz = crate::pitch_to_freq(self.at + self.tune + now.bend + 0.01 * v.get(p::TUNE));
        let tone = hz * speed * if by == BY_KEY { gear } else { 1.0 };
        let steps = kind.steps(knobs[0]) as f32;
        let turns = match by {
            BY_SONG => now.beats / BEATS[v.pick(p::BEATS).min(BEATS.len() - 1)].1,
            _ => v.get(p::SPEED),
        };
        let steps = match (by, kind) {
            // What squeals goes round slowly while it does.
            (BY_KEY, Kind::Squeal) => turns * gear * speed,
            (BY_KEY, _) => tone,
            _ => turns * gear * speed * steps,
        };
        let touch = v.part(p::TOUCH_LOAD) * (self.velocity - 0.6);
        let wheel = match v.pick(p::WHEEL) {
            0 => 0.7 * now.wheel.max(self.own).max(self.pressed),
            _ => 0.0,
        };
        // It labours while it gets up to its speed.
        let labours = 0.35 * v.part(p::FLYWHEEL) * (1.0 - self.run) * f32::from(self.driven());
        Told {
            rate: now.rate,
            knobs,
            tone,
            steps: steps.min(0.35 * now.rate),
            run: self.run,
            load: (v.part(p::LOAD) + touch + wheel + labours).clamp(0.0, 1.0),
            wear: v.part(p::WEAR),
            seed: scatter(u32::from(self.key) + 128 * n as u32 + 1),
            once: by == ONCE,
        }
    }

    /// What is done every [`TICK`] samples, before them.
    pub fn tick(&mut self, v: &Values, now: &Now) {
        let each = TICK as f32 / now.rate;
        let once = v.pick(p::TURNS) == ONCE;
        if self.driven() {
            let quick = 1.0 - (-4.0 * each / v.get(p::RUN_UP)).exp();
            self.run += quick * (1.0 - self.run) + 0.02 * each / v.get(p::RUN_UP);
            self.run = self.run.min(1.0);
            self.full = 1.0;
        } else {
            let secs = v.get(p::RUN_DOWN);
            let slower = (-5.0 * each / secs).exp();
            for run in [&mut self.run, &mut self.full] {
                *run = (*run * slower - 0.004 * each / secs).max(0.0);
                if *run < 1e-4 {
                    *run = 0.0;
                }
            }
        }
        let to = f32::from(self.key);
        if self.at != to {
            let quick = 1.0 - (-4.0 * each / v.get(p::CHANGE)).exp();
            self.at += quick * (to - self.at);
            if (self.at - to).abs() < 0.002 {
                self.at = to;
            }
        }
        self.surge += v.get(p::SURGE_RATE) * each;
        self.surge -= self.surge.floor();
        self.wander += (3.0 * each).min(1.0) * (8.0 * self.chance.next() - self.wander);

        let touch = v.part(p::TOUCH);
        let level = 1.0 - touch + touch * self.velocity * self.velocity.sqrt();
        let mix = v.part(p::MIX);
        let (bare, inside) = ((1.0 - mix).sqrt(), mix.sqrt());
        let driven = self.driven();
        for n in 0..2 {
            let base = [p::FIRST, p::SECOND][n];
            let told = self.told(n, v, now);
            let works = &mut self.works[n];
            // One kind for another, while it is running.
            let kind = Kind::at(v.get(base + p::KIND));
            if works.kind != kind && !self.fresh {
                works.start(kind, &told, scatter(self.age ^ 0x33), false);
                self.joins = true;
            } else {
                works.tell(&told);
            }
            let by = told.steps / now.rate;
            if self.fresh {
                self.steps[n].now = by;
            }
            self.steps[n].to(by);
            let much = v.part(base + p::LEVEL);
            let run = if kind.strikes() { self.full } else { self.run };
            let much = much * much * level * run * kind.loud();
            let pan = 0.01 * v.get(base + p::PAN);
            let sides = [
                bare * much * (1.0 - pan).min(1.0),
                bare * much * (1.0 + pan).min(1.0),
                inside * much,
            ];
            for (slope, to) in self.loud[n].iter_mut().zip(sides) {
                if self.fresh && (self.joins || kind.strikes()) {
                    // As it was: what was heard last is faded out beside it.
                    slope.now = to;
                }
                // Not so soon that a jump of a knob is a click.
                let to = if self.fresh || !driven {
                    to
                } else {
                    slope.now + 0.3 * (to - slope.now)
                };
                slope.to(to);
            }
        }
        self.fresh = false;

        let follows = v.part(p::FOLLOW) * (self.at + self.tune + now.bend - 60.0);
        self.ringing.build(Built {
            which: v.pick(p::HOUSING),
            hz: crate::pitch_to_freq(60.0 + follows + v.get(p::HOUSING_TUNE)),
            secs: v.get(p::RING),
            dull: v.part(p::DULL),
            place: v.part(p::PLACE),
            width: v.part(p::WIDTH),
            rate: now.rate,
        });
        self.ringing.look();
        let stands = self.run == 0.0 && self.full == 0.0 && !self.driven();
        let over = once && self.works.iter().all(Works::over);
        if (stands || over) && self.ringing.moves < 2e-5 {
            let left = self.gap[0].abs() + self.gap[1].abs() + self.last[0].abs();
            if left + self.last[1].abs() < 2e-5 {
                self.stop();
            }
        }
    }

    /// At most to the end of the tick, added to `l` and `r`.
    pub fn play(&mut self, v: &Values, now: &Now, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut push = [0.0f32; TICK];
        let mut own = [[0.0f32; TICK]; 2];
        for (k, works) in self.works.iter_mut().enumerate() {
            let steps = &mut self.steps[k];
            let loud = &mut self.loud[k];
            let silent = loud.iter().all(|s| s.now == 0.0 && s.by == 0.0);
            if works.kind == Kind::None || (silent && self.run == 0.0) {
                continue;
            }
            let (mut air, mut pushes) = ([0.0f32; TICK], [0.0f32; TICK]);
            works.play([steps.now, steps.by], &mut air[..n], &mut pushes[..n]);
            // One at a time, as the works did: a product is rounded otherwise, and
            // how often would be for the blocks to say.
            (0..n).for_each(|_| _ = steps.next());
            for i in 0..n {
                own[0][i] += loud[0].next() * air[i];
                own[1][i] += loud[1].next() * air[i];
                push[i] += loud[2].next() * pushes[i];
            }
        }
        let rattle = match v.pick(p::WHEEL) {
            3 => (v.part(p::RATTLE) + now.wheel.max(self.own).max(self.pressed)).min(1.0),
            _ => v.part(p::RATTLE),
        };
        let [a, b] = &mut own;
        self.ringing
            .play(&push[..n], rattle, 1.0, [&mut a[..n], &mut b[..n]]);
        if std::mem::take(&mut self.joins) {
            // What it was doing goes over into what it does without a step.
            for (side, own) in own.iter().enumerate() {
                self.gap[side] += self.last[side] - own[0];
            }
        }
        let dies = fall(0.012, now.rate);
        for (side, to) in [l, r].into_iter().enumerate() {
            for (to, x) in to.iter_mut().zip(&own[side][..n]) {
                *to += x + self.gap[side];
                self.gap[side] *= dies;
            }
            self.last[side] = own[side][n - 1] + self.gap[side];
        }
    }

    pub fn plainly(&mut self) {
        self.ringing.plainly();
    }
}

const _: () = assert!(BY_KEY == 0 && BY_ITSELF == 1);
