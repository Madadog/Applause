//! **The works**: what makes the noise in a machine, thirteen ways.
//!
//! Every one of them goes round. What it does on its way round is divided into
//! so many *steps* (a tooth, a blade, a cylinder that fires), and no two steps
//! of a real machine are the same: each is a little early or late and a little
//! strong or weak, always in the same way, because it is the same tooth. That
//! is what is heard as a machine and not as a tone, and it is what *wear* turns
//! up ([`Round`]).
//!
//! A works gives two things: what is heard of it through the air, and how it
//! pushes what it is bolted to, for the [housing](super::housing) to ring.
//!
//! | works | what is worked out |
//! |---|---|
//! | Motor | the pull of the poles going by, brushes sparking at every one, a rotor that is out of balance |
//! | Engine | cylinders that fire one after another into a pipe with an open end, which is a delay that comes back upside down |
//! | Gears | teeth that meet, knock over their play, and one that is broken; two wheels, so that the same two meet again only after a long time |
//! | Turbine | blades that chop the wind they make, and the high whistle of the wheels behind |
//! | Steam | a jet of noise through a valve that chuffs, whistles and spits |
//! | Press | a weight that falls, thumps, bounces and lets its air out |
//! | Ratchet | a pawl over teeth, and a chain that hangs from it |
//! | Squeal | something that sticks and slips: a mass on a spring, dragged by a belt whose grip is less the faster it slides |
//! | Saw | teeth through metal, sparks, and the blade ringing |
//! | Current | the hum of a core twice a cycle, and an arc that strikes near the top of each |
//! | Siren | a disc with holes in front of an air pipe, and another disc |
//! | Relays | a row of contacts in a pattern, each bouncing as it shuts |
//! | Pump | two valves, the breath between them and the water in it |

use super::sums::{exp, fall, flaw, turned, Blows, Chance, Pulse, Two};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Kind {
    #[default]
    None,
    Motor,
    Engine,
    Gears,
    Turbine,
    Steam,
    Press,
    Ratchet,
    Squeal,
    Saw,
    Current,
    Siren,
    Relays,
    Pump,
}

/// What stands between the two rows of holes of a siren: how many times as many
/// the second has. The first is no second row.
pub const ROWS: [(&str, f32); 9] = [
    ("none", 0.0),
    ("9:8", 9.0 / 8.0),
    ("6:5", 6.0 / 5.0),
    ("5:4", 5.0 / 4.0),
    ("4:3", 4.0 / 3.0),
    ("7:5", 7.0 / 5.0),
    ("3:2", 3.0 / 2.0),
    ("5:3", 5.0 / 3.0),
    ("2:1", 2.0),
];

/// Which of [`ROWS`] a knob from 0 to 1 is at.
pub fn row(x: f32) -> usize {
    ((x * ROWS.len() as f32) as usize).min(ROWS.len() - 1)
}

/// The knob that says how many steps there are, from the fewest to the most.
fn count(x: f32, least: u32, most: u32) -> u32 {
    least + ((most - least) as f32 * x).round() as u32
}

impl Kind {
    pub const ALL: [Kind; 14] = [
        Kind::None,
        Kind::Motor,
        Kind::Engine,
        Kind::Gears,
        Kind::Turbine,
        Kind::Steam,
        Kind::Press,
        Kind::Ratchet,
        Kind::Squeal,
        Kind::Saw,
        Kind::Current,
        Kind::Siren,
        Kind::Relays,
        Kind::Pump,
    ];

    pub fn at(value: f32) -> Kind {
        Kind::ALL[(value.max(0.0) as usize).min(Kind::ALL.len() - 1)]
    }

    pub const fn name(self) -> &'static str {
        match self {
            Kind::None => "None",
            Kind::Motor => "Motor",
            Kind::Engine => "Engine",
            Kind::Gears => "Gears",
            Kind::Turbine => "Turbine",
            Kind::Steam => "Steam",
            Kind::Press => "Press",
            Kind::Ratchet => "Ratchet",
            Kind::Squeal => "Squeal",
            Kind::Saw => "Saw",
            Kind::Current => "Current",
            Kind::Siren => "Siren",
            Kind::Relays => "Relays",
            Kind::Pump => "Pump",
        }
    }

    /// What its four knobs are.
    pub const fn knobs(self) -> [&'static str; 4] {
        match self {
            Kind::None => ["", "", "", ""],
            Kind::Motor => ["poles", "brushes", "whine", "imbalance"],
            Kind::Engine => ["cylinders", "lope", "pipe", "rasp"],
            Kind::Gears => ["teeth", "play", "broken tooth", "whine"],
            Kind::Turbine => ["blades", "wind", "chop", "whistle"],
            Kind::Steam => ["pressure", "whistle", "chuff", "spit"],
            Kind::Press => ["weight", "bounce", "air", "clatter"],
            Kind::Ratchet => ["clicks", "pawl", "slack", "chain"],
            Kind::Squeal => ["grip", "rust", "chatter", "sway"],
            Kind::Saw => ["teeth", "bite", "sparks", "ringing"],
            Kind::Current => ["buzz", "arc", "loose core", "flicker"],
            Kind::Siren => ["holes", "second row", "horn", "air"],
            Kind::Relays => ["contacts", "busy", "bounce", "coil"],
            Kind::Pump => ["stroke", "valves", "leak", "water"],
        }
    }

    /// Whether it is blows with nothing between them. Those are as hard while it
    /// gets up to its speed as after it, and the first is on the beat.
    pub fn strikes(self) -> bool {
        matches!(
            self,
            Kind::Press | Kind::Ratchet | Kind::Relays | Kind::Pump
        )
    }

    /// What makes them about as loud as one another.
    pub fn loud(self) -> f32 {
        match self {
            Kind::Engine => 0.5,
            Kind::Motor | Kind::Saw => 0.7,
            Kind::Steam => 1.5,
            Kind::Squeal | Kind::Siren | Kind::Relays => 1.7,
            Kind::Ratchet => 1.2,
            _ => 1.0,
        }
    }

    /// How many steps there are in a turn, with the first knob at `x` (0 to 1).
    pub fn steps(self, x: f32) -> u32 {
        match self {
            Kind::None | Kind::Press | Kind::Squeal | Kind::Pump => 1,
            Kind::Motor => 2 * count(x, 1, 12),
            Kind::Engine => count(x, 1, 12),
            Kind::Gears => count(x, 6, 48),
            Kind::Turbine => count(x, 2, 24),
            Kind::Steam => 4,
            Kind::Ratchet => count(x, 3, 32),
            Kind::Saw => count(x, 4, 60),
            Kind::Current => 2,
            Kind::Siren => 8,
            Kind::Relays => count(x, 2, 16),
        }
    }

    /// What knob `k` (0 to 1) says, where that is not a share.
    pub fn says(self, k: usize, x: f32) -> Option<String> {
        match (self, k) {
            (
                Kind::Motor
                | Kind::Engine
                | Kind::Gears
                | Kind::Turbine
                | Kind::Ratchet
                | Kind::Saw
                | Kind::Relays,
                0,
            ) => Some(self.steps(x).to_string()),
            (Kind::Engine, 2) => Some(format!("× {:.2}", pipe(x))),
            (Kind::Siren, 1) => Some(ROWS[row(x)].0.into()),
            _ => None,
        }
    }
}

/// How many times the key's pitch an engine's pipe is tuned to.
fn pipe(x: f32) -> f32 {
    (4.0 * x - 2.0).exp2()
}

/// Where a works is on its way round.
#[derive(Clone, Copy, Debug, Default)]
struct Round {
    /// Through the step it is in.
    at: f32,
    step: u32,
    steps: u32,
    /// Counts on past a turn: the wheel that this one's teeth meet has another
    /// number of them.
    all: u32,
    /// How much longer this step is than it should be, and the next one later.
    long: f32,
    late: f32,
    was: f32,
    strong: f32,
}

/// How uneven the steps are: how late one can be, in steps, and how strong.
type Uneven = [f32; 2];

impl Round {
    /// As far on as `at` through the first step.
    fn start(&mut self, at: f32, seed: u32, uneven: Uneven, chance: &mut Chance) {
        *self = Round {
            at,
            steps: self.steps.max(1),
            long: 1.0,
            was: 1.0,
            strong: 1.0,
            ..Round::default()
        };
        self.strong = self.strength(seed, uneven, chance);
        self.was = self.strong;
        self.lengthen(seed, uneven, chance);
    }

    fn strength(&self, seed: u32, uneven: Uneven, chance: &mut Chance) -> f32 {
        let own = 0.6 * flaw(seed, self.step);
        let met = 0.25 * flaw(!seed, self.all % (self.steps + self.steps / 2 + 1));
        (1.0 + uneven[1] * (own + met + 0.25 * chance.next())).max(0.05)
    }

    /// The step is as long as it is late to the next one, and not as it was late
    /// to begin: so a turn is as long as a turn is.
    fn lengthen(&mut self, seed: u32, uneven: Uneven, chance: &mut Chance) {
        let next = (self.step + 1) % self.steps;
        let late = uneven[0] * (0.7 * flaw(seed ^ 0x55AA, next) + 0.3 * chance.next());
        self.long = 1.0 / (1.0 + late - self.late).max(0.2);
        self.late = late;
    }

    /// One sample on. How many samples ago a new step began, if one did.
    #[inline(always)]
    fn on(&mut self, by: f32, seed: u32, uneven: Uneven, chance: &mut Chance) -> Option<f32> {
        let by = by * self.long;
        self.at += by;
        if self.at < 1.0 {
            return None;
        }
        self.at = (self.at - 1.0).min(0.999);
        let since = (self.at / by.max(1e-9)).min(1.0);
        self.step += 1;
        self.all = self.all.wrapping_add(1);
        if self.step >= self.steps {
            self.step = 0;
        }
        self.was = self.strong;
        self.strong = self.strength(seed, uneven, chance);
        self.lengthen(seed, uneven, chance);
        Some(since)
    }

    /// How strong it is here: it goes over from one to the next, while there is
    /// little to hear of either.
    #[inline(always)]
    fn strength_here(&self) -> f32 {
        let t = (4.0 * self.at).min(1.0);
        self.was + (self.strong - self.was) * t * t * (3.0 - 2.0 * t)
    }

    /// How far round the whole of it, 0 to 1.
    fn turn(&self) -> f32 {
        (self.step as f32 + self.at) / self.steps.max(1) as f32
    }
}

/// What a works is told now and then.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Told {
    pub rate: f32,
    /// Its knobs, 0 to 1.
    pub knobs: [f32; 4],
    /// The key's pitch through its gear, in hertz.
    pub tone: f32,
    /// Steps a second.
    pub steps: f32,
    /// How fast the shaft goes of how fast it is to go, 0 to 1 and a little over.
    pub run: f32,
    pub load: f32,
    pub wear: f32,
    /// Which one of its kind it is.
    pub seed: u32,
    /// It goes round once and no further.
    pub once: bool,
}

/// How many samples are worked out at a time, at most.
pub const TICK: usize = 32;

/// How long the pipe can be: down to so many hertz.
const DEEPEST: f32 = 16.0;

/// A bubble, or anything else that sings for a moment.
#[derive(Clone, Copy, Debug, Default)]
struct Drop {
    at: f32,
    by: f32,
    up: f32,
    loud: f32,
}

#[derive(Clone, Debug)]
pub struct Works {
    pub kind: Kind,
    told: Told,
    round: Round,
    uneven: Uneven,
    chance: Chance,
    blows: Blows,
    pulse: Pulse,
    other: Pulse,
    a: Two,
    b: Two,
    c: Two,
    pipe: Box<[f32]>,
    mouth: usize,
    back: f32,
    /// What is still falling or being waited for, whatever it is here.
    level: [f32; 4],
    turns: [f32; 4],
    /// Seconds since the last step began.
    since: f32,
    waits: [f32; 6],
    drops: [Drop; 4],
    /// The mass that is dragged: where it is and how fast.
    mass: [f32; 2],
    /// What a pipe loses of the highs, or how sharp a squeal is.
    flat: f32,
    /// What follows from what it was told, whatever that is here.
    aims: [f32; 4],
    over: bool,
}

impl Works {
    pub fn new(rate: f32) -> Self {
        Works {
            kind: Kind::None,
            told: Told::default(),
            round: Round::default(),
            uneven: [0.0; 2],
            chance: Chance::new(1),
            blows: Blows::default(),
            pulse: Pulse::default(),
            other: Pulse::default(),
            a: Two::default(),
            b: Two::default(),
            c: Two::default(),
            pipe: vec![0.0; (rate / (2.0 * DEEPEST)) as usize + 4].into(),
            mouth: 0,
            back: 0.0,
            level: [0.0; 4],
            turns: [0.0; 4],
            since: 0.0,
            waits: [-1.0; 6],
            drops: [Drop::default(); 4],
            mass: [0.0; 2],
            flat: 1.0,
            aims: [0.0; 4],
            over: false,
        }
    }

    /// How far round it is, 0 to 1.
    pub fn turn(&self) -> f32 {
        self.round.turn()
    }

    /// How many steps there are in a turn of it.
    pub fn steps(&self) -> u32 {
        self.round.steps
    }

    /// Whether it has been round, if it was to go round once.
    pub fn over(&self) -> bool {
        self.over || self.kind == Kind::None
    }

    /// Set going from the beginning. `kept` is whether it was going already: what
    /// still sounds in it goes on.
    pub fn start(&mut self, kind: Kind, told: &Told, chance: u32, kept: bool) {
        let same = kept && kind == self.kind;
        self.kind = kind;
        self.chance = Chance::new(chance);
        if !same {
            self.blows.clear();
            for f in [&mut self.a, &mut self.b, &mut self.c] {
                f.clear();
            }
            self.pipe.fill(0.0);
            (self.back, self.level, self.turns) = (0.0, [0.0; 4], [0.0; 4]);
            self.drops = [Drop::default(); 4];
            self.mass = [0.0, 1e-3];
        }
        self.waits = [-1.0; 6];
        self.over = false;
        self.round.steps = kind.steps(told.knobs[0]);
        self.tell(told);
        // A smooth pulse is at its top half way through a step, and is to be
        // heard as soon as the key is down.
        let first = match kind {
            Kind::Motor | Kind::Engine | Kind::Gears | Kind::Turbine | Kind::Saw => {
                0.5 - self.pulse.begins()
            }
            _ => 0.0,
        };
        self.round
            .start(first, told.seed, self.uneven, &mut self.chance);
        self.since = 0.0;
        if kind != Kind::None {
            self.step(0.0);
        }
    }

    /// What it is told changes: everything that need not be worked out for every
    /// sample.
    pub fn tell(&mut self, told: &Told) {
        self.told = *told;
        for f in [&mut self.a, &mut self.b, &mut self.c] {
            f.calm();
        }
        for x in &mut self.level {
            if x.abs() < 1e-12 {
                *x = 0.0;
            }
        }
        let t = &self.told;
        let [a, b, c, d] = t.knobs;
        let (rate, load, wear) = (t.rate, t.load, t.wear);
        self.round.steps = self.kind.steps(a);
        if self.round.step >= self.round.steps {
            self.round.step = 0;
        }
        let hz = t.steps.max(0.01);
        self.uneven = [0.10 * wear, 0.7 * wear];
        match self.kind {
            Kind::None => {}
            Kind::Motor => {
                self.uneven = [0.05 * wear, 0.5 * wear];
                self.pulse = Pulse::new(0.6 + 220.0 * c * c * c * (0.3 + load), 0.0012, hz, rate);
                self.other = Pulse::new(30.0, 0.0004, hz, rate);
                self.a.set(2_600.0 + 3_000.0 * t.run, 0.8, rate);
            }
            Kind::Engine => {
                self.uneven = [0.28 * b * (0.3 + wear), 0.15 + 0.9 * b * (0.4 + wear)];
                let sharp = 6.0 + 260.0 * load * load;
                self.pulse = Pulse::new(sharp, 0.0035 - 0.0028 * load, hz, rate);
                self.other = Pulse::new(0.1 * sharp, 0.010, hz, rate);
                self.a.set(900.0 + 5_500.0 * load, 0.5, rate);
                self.b.set(28.0, 0.7, rate);
                self.flat = 1.0 - (-std::f32::consts::TAU * (1_800.0 + 11_000.0 * d) / rate).exp();
            }
            Kind::Gears => {
                self.pulse = Pulse::new(
                    2.0 + 260.0 * (1.0 - d).powi(2) * (0.2 + load),
                    0.0009,
                    hz,
                    rate,
                );
                self.blows.set(0.003 + 0.004 * b, rate);
            }
            Kind::Turbine => {
                self.uneven = [0.04 * wear, 0.5 * wear];
                self.pulse = Pulse::new(0.5 + 90.0 * c * c, 0.002, hz, rate);
                let mid = (350.0 + 1_500.0 * t.run * (0.5 + load)).min(6_000.0);
                self.a.set(mid, 0.6, rate);
                self.b.set(3.1 * mid, 0.7, rate);
            }
            Kind::Steam => {
                let mid = match b > 0.0 {
                    true => 2.0 * t.tone,
                    false => 1_800.0,
                };
                self.a.set(mid, 0.6 + 45.0 * b * b, rate);
                self.b.set(900.0 + 5_500.0 * a, 0.6, rate);
                self.level[1] = fall(0.05 + 0.45 / (1.0 + 0.3 * hz), rate);
                self.uneven = [0.08 * wear, 0.6 * wear];
            }
            Kind::Press => {
                self.blows.set(0.004 + 0.010 * (1.0 - a), rate);
                self.a.set(1_300.0 + 2_500.0 * (1.0 - a), 0.6, rate);
                self.uneven = [0.05 * wear, 0.5 * wear];
            }
            Kind::Ratchet => {
                self.blows.set(0.001 + 0.004 * (1.0 - b), rate);
                self.a.set(1_200.0 + 6_000.0 * b, 0.9, rate);
                self.uneven = [0.75 * c * (0.4 + 0.6 * wear), 0.3 + 0.7 * c];
            }
            Kind::Squeal => {
                self.b.set(7_500.0, 0.6, rate);
                let slow = 0.15 * d * turned(self.round.at);
                let wander = 0.02 * (wear + b) * self.level[1];
                // What drags it holds it back as well: by so much, measured.
                let grips = (0.1 + 0.6 * a * (0.4 + load)).min(0.75);
                let back = 1.0 - 0.2 * grips * grips;
                let hz = (t.tone * (1.0 + slow + wander) / back).clamp(10.0, 0.21 * rate);
                let turn = std::f32::consts::TAU * hz / rate;
                let grips = turn * grips;
                self.flat = -3.0 - 90.0 * a * a * (3_000.0 / hz).min(1.0).powi(2);
                self.aims = [turn.sin(), turn.cos(), 1.0 - 0.02 * turn, grips];
            }
            Kind::Saw => {
                self.pulse = Pulse::new(1.0 + 160.0 * b * (0.3 + load), 0.0005, hz, rate);
                self.a.set(1_500.0 + 4_500.0 * b, 0.6, rate);
                self.b.set(3.02 * t.tone.max(80.0), 6.0 + 70.0 * d, rate);
                self.c.set(5.43 * t.tone.max(80.0), 6.0 + 70.0 * d, rate);
                self.blows.set(0.0008, rate);
            }
            Kind::Current => {
                self.uneven = [0.0, 0.25 * wear];
                self.pulse = Pulse::new(1.0 + 400.0 * a * a * a, 0.0002, hz, rate);
                self.a.set(3_800.0, 0.7, rate);
                self.blows.set(0.002, rate);
            }
            Kind::Siren => {
                self.uneven = [0.0, 0.25 * wear];
                self.a.set(850.0, 1.0 + 2.5 * c, rate);
                self.b.set(2_300.0, 1.0 + 2.5 * c, rate);
                self.c.set(1_600.0, 0.6, rate);
            }
            Kind::Relays => {
                self.blows.set(0.0016, rate);
                self.a.set(3_200.0, 1.2, rate);
                self.uneven = [0.12 * wear, 0.3 + 0.5 * wear];
            }
            Kind::Pump => {
                self.uneven = [0.08 * wear, 0.4 * wear];
                self.blows.set(0.004, rate);
                self.b.set(5_000.0, 0.6, rate);
                let (split, at) = (0.2 + 0.6 * a, self.round.at);
                // In is higher and thinner than out.
                let (u, mid) = match at < split {
                    true => (at / split, 1_100.0),
                    false => ((at - split) / (1.0 - split), 480.0),
                };
                let shape = 4.0 * u * (1.0 - u);
                self.a.set(mid * (0.6 + 0.8 * shape), 1.4, rate);
                self.aims[0] = shape * (0.5 + 0.7 * load) * self.round.strong;
            }
        }
    }

    /// What is struck as a step begins, `since` samples ago.
    fn step(&mut self, since: f32) {
        self.since = since / self.told.rate;
        let t = self.told;
        let [a, b, c, _] = t.knobs;
        let ms = 0.001 * t.rate;
        let hard = self.round.strong * (0.6 + 0.6 * t.load);
        match self.kind {
            Kind::Gears => {
                let next = self.round.step == 0;
                if next && c > 0.0 {
                    self.blows.strike(2.6 * c * hard, 0.9 * ms, since);
                }
                // It knocks across its play and comes back.
                let play = b * b * (0.4 + 0.6 * self.chance.part());
                if play > 0.001 {
                    let back = -0.35 * t.rate / t.steps.max(0.1) * self.chance.part();
                    let brief = 0.35 * ms + 0.4 * ms * self.chance.part();
                    self.blows.strike(0.8 * play * hard, brief, back + since);
                }
            }
            Kind::Steam => {
                self.level[0] =
                    self.level[0].max(hard * if self.round.step == 0 { 1.25 } else { 1.0 })
            }
            Kind::Press => {
                let long = (0.1 + 3.2 * a * a.sqrt()) * ms * (1.6 - 1.2 * t.load);
                self.blows.strike(hard * (1.6 - 0.4 * a), long, since);
                self.level[0] = hard * 3.0;
                self.turns[0] = 0.0;
                // Each bounce comes sooner than the one before.
                let mut gap = (0.03 + 0.11 * b).min(0.45 / t.steps.max(0.1));
                let mut when = 0.0;
                for w in &mut self.waits {
                    when += gap;
                    *w = if b > 0.02 { when } else { -1.0 };
                    gap *= 0.45 + 0.35 * b;
                }
            }
            Kind::Ratchet => {
                let long = ms * (0.9 - 0.82 * b);
                self.blows.strike(1.6 * hard, long, since);
                // The pawl falls to the bottom of the tooth.
                let falls = t.rate * (0.18 / t.steps.max(0.1)).min(0.012);
                self.blows.strike(-0.7 * hard, 1.5 * long, since - falls);
            }
            Kind::Relays => {
                let k = self.round.step;
                let on = flaw(t.seed ^ 0xC0_17AC, k) * 0.5 + 0.5 < b;
                self.level[1] = f32::from(on);
                if on {
                    // Pulling in is louder than dropping out.
                    let which = flaw(t.seed ^ 0xBE11, k);
                    let much = hard * if which > 0.0 { 1.5 } else { 0.85 };
                    self.blows
                        .strike(much, ms * (0.09 + 0.08 * (1.0 + which)), since);
                    let mut gap = 0.0015 + 0.004 * c;
                    let mut when = 0.0;
                    for (n, w) in self.waits.iter_mut().enumerate() {
                        when += gap * (0.8 + 0.4 * self.chance.part());
                        *w = if (n as f32) < 6.0 * c { when } else { -1.0 };
                        gap *= 0.72;
                    }
                }
            }
            Kind::Pump => {
                self.blows.strike(1.7 * b * hard, 0.8 * ms, since);
                self.waits[0] = if t.steps > 0.0 {
                    (0.2 + 0.6 * a) / t.steps
                } else {
                    -1.0
                };
            }
            Kind::Current => {
                // Where on its way to the top the arc strikes.
                self.level[2] = 0.12 + 0.2 * self.chance.part() * (1.0 - 0.6 * b);
                self.level[3] = f32::from(self.chance.part() < b * (0.4 + 0.9 * t.load));
                if c > 0.0 {
                    let much = c * c * self.chance.part() * hard;
                    let from = 0.3 * t.rate / t.steps.max(1.0) * self.chance.part();
                    self.blows.strike(0.9 * much, 0.6 * ms, since - from);
                }
            }
            _ => {}
        }
    }

    /// One sample round, and the step that begins there, if one does.
    #[inline(always)]
    fn on(&mut self, by: f32) {
        let next = self
            .round
            .on(by, self.told.seed, self.uneven, &mut self.chance);
        self.since += 1.0 / self.told.rate;
        if let Some(since) = next {
            if self.told.once && self.round.step == 0 {
                self.over = true;
            }
            if !self.over {
                self.step(since);
            }
        }
    }

    /// `air.len()` samples, added to what is there. `by` is how much of a step
    /// goes by in the first of them, and how much more in each after it.
    pub fn play(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        match self.kind {
            Kind::None => {}
            Kind::Motor => self.motor(by, air, push),
            Kind::Engine => self.engine(by, air, push),
            Kind::Gears => self.gears(by, air, push),
            Kind::Turbine => self.turbine(by, air, push),
            Kind::Steam => self.steam(by, air, push),
            Kind::Press => self.press(by, air, push),
            Kind::Ratchet => self.ratchet(by, air, push),
            Kind::Squeal => self.squeal(by, air, push),
            Kind::Saw => self.saw(by, air, push),
            Kind::Current => self.current(by, air, push),
            Kind::Siren => self.siren(by, air, push),
            Kind::Relays => self.relays(by, air, push),
            Kind::Pump => self.pump(by, air, push),
        }
    }

    /// How loud what goes round once is, so that it is over when it has been.
    #[inline(always)]
    fn whole(&self) -> f32 {
        match (self.told.once, self.over) {
            (false, _) => 1.0,
            (true, true) => 0.0,
            // It fades over the last twentieth of the way.
            (true, false) => (20.0 * (1.0 - self.round.turn())).min(1.0),
        }
    }

    fn motor(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, brushes, whine, lean] = self.told.knobs;
        let load = self.told.load;
        let sparks = brushes * brushes * (0.5 + load);
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            let at = self.round.at;
            let strong = self.round.strength_here() * self.whole();
            let round = 1.0 + 0.7 * lean * turned(self.round.turn());
            let pull = self.pulse.sound(at);
            let hum = turned(at) * (1.0 - 0.6 * whine) + 0.9 * pull;
            let [_, spark, over] = self.a.next(self.chance.next());
            let sparks = sparks * self.other.at(at) * strong * (spark + 0.5 * over);
            let x = round * strong * 0.5 * hum;
            *a += x + 2.2 * sparks;
            *p += 0.35 * x + 0.8 * sparks;
        }
    }

    fn engine(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, _, tuned, rasp] = self.told.knobs;
        let rate = self.told.rate;
        // Shut where the valve is and open at the other end: it comes back
        // upside down, so it sings at half of one over the way there and back.
        let hz = (self.told.tone * pipe(tuned)).clamp(DEEPEST, 0.2 * rate);
        let long = (rate / (2.0 * hz) - 1.0).min(self.pipe.len() as f32 - 3.0);
        let whole = long as usize;
        let part = long - whole as f32;
        let size = self.pipe.len();
        let hot = 0.15 + 0.7 * self.told.load;
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            let at = self.round.at;
            let strong = self.round.strength_here() * self.whole();
            let fires = self.pulse.sound(at);
            let burns = self.other.at(at);
            let [_, noise, _] = self.a.next(self.chance.next());
            let blows = strong * (fires + hot * 2.4 * burns * noise);
            let read = |back: usize| self.pipe[(self.mouth + size - back) % size];
            let back = read(whole + 1) * (1.0 - part) + read(whole + 2) * part;
            self.back += self.flat * (back - self.back);
            let x = 0.55 * blows - 0.80 * self.back;
            // What is loud goes faster than what is not, and gets steep.
            let bent = x / (1.0 + rasp * x.abs());
            self.pipe[self.mouth] = bent;
            self.mouth = (self.mouth + 1) % size;
            let steep = bent - back;
            let out = 0.9 * bent + rasp * 1.6 * steep.max(0.0) * steep.abs();
            let [_, _, out] = self.b.next(out);
            *a += out;
            *p += 0.5 * strong * fires;
        }
    }

    fn gears(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, play, _, whine] = self.told.knobs;
        let grind = 0.25 * play * (0.3 + self.told.load);
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            let at = self.round.at;
            let strong = self.round.strength_here() * self.whole();
            let meets = self.pulse.sound(at);
            let sings = whine * turned(at);
            let [push, scrape] = self.blows.next(&mut self.chance);
            let grit = grind * self.pulse.at(at) * self.chance.next();
            let x = strong * (0.45 * (1.0 - 0.7 * whine) * meets + 0.6 * sings + grit);
            *a += x + 0.8 * push + 0.7 * scrape;
            *p += 0.7 * x + 2.2 * push;
        }
    }

    fn turbine(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, wind, chop, whistle] = self.told.knobs;
        let rate = self.told.rate;
        // The wheels behind have other numbers of blades.
        let whistles = [5.83, 8.21, 13.7].map(|x| {
            let hz = x * self.told.steps;
            let much = ((0.42 * rate - hz) / (0.1 * rate)).clamp(0.0, 1.0);
            (x, much)
        });
        let whistle = 0.4 * whistle * whistle * self.told.run;
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            let at = self.round.at;
            let strong = self.round.strength_here() * self.whole();
            let blade = self.pulse.at(at);
            let passes = self.pulse.sound(at);
            let x = self.chance.next();
            let [low, mid, _] = self.a.next(x);
            let [_, high, _] = self.b.next(x);
            let chopped = 1.0 - chop + 2.2 * chop * blade;
            let air_now = wind * strong * chopped * (1.4 * low + 0.9 * mid + 0.35 * high);
            // A slow wander, so that they do not stand still against each other.
            self.level[0] += 2e-4 * (x - self.level[0]);
            let mut sings = 0.0;
            for (k, (step, much)) in whistles.iter().enumerate() {
                let turn = &mut self.turns[k];
                *turn += step * by_now * (1.0 + 0.5 * self.level[0]);
                *turn -= turn.floor();
                sings += much * turned(*turn);
            }
            by_now += by[1];
            let tone = 0.35 * strong * passes * (0.35 + 0.65 * chop);
            let sings = whistle * sings * self.whole();
            *a += air_now + tone + sings;
            *p += 0.3 * air_now + 0.6 * tone + 0.15 * sings;
        }
    }

    fn steam(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [pressure, whistle, chuff, spit] = self.told.knobs;
        let rate = self.told.rate;
        let open = 0.3 + 0.9 * pressure;
        let rises = 1.0 - (-1.0 / (0.004 * rate)).exp();
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            self.level[0] *= self.level[1];
            self.level[2] += rises * (self.level[0] - self.level[2]);
            // Now and then there is water in it.
            if self.chance.next() > 1.0 - 60.0 * spit * spit / rate {
                self.level[3] = 1.0;
            }
            self.level[3] *= 1.0 - 90.0 / rate;
            let spits = self.level[3];
            let valve = (1.0 - chuff + 1.3 * chuff * self.level[2]) * self.whole();
            let x = self.chance.next();
            let [_, sings, _] = self.a.next(x + 0.4 * spits * x);
            let [low, mid, high] = self.b.next(x);
            let roars = 0.35 * low + mid + (0.2 + 0.5 * pressure) * high;
            let q = 1.0 + 7.0 * whistle * whistle;
            let jet = (1.0 - 0.85 * whistle) * roars * 0.8 + whistle * q * 0.9 * sings;
            let y =
                open * valve * jet * (1.0 - 0.6 * spit * spits) + 0.8 * spits * spit * x * valve;
            *a += y;
            *p += 0.3 * y;
        }
    }

    fn press(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [weight, bounce, air_out, clatter] = self.told.knobs;
        let rate = self.told.rate;
        let ms = 0.001 * rate;
        let thump = 85.0 - 45.0 * weight;
        let dies = fall(0.12 + 0.5 * weight, rate);
        // One that strikes so often that it is a tone has no time to thump.
        let slow = (1.0 - self.told.steps / 50.0).clamp(0.0, 1.0);
        let settle = 1.0 / rate;
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            if !self.over {
                for k in 0..self.waits.len() {
                    if self.waits[k] >= 0.0 && self.since >= self.waits[k] {
                        self.waits[k] = -1.0;
                        let much = (0.35 + 0.35 * bounce).powi(k as i32 + 1);
                        self.blows
                            .strike(1.3 * much, (0.12 + 1.8 * weight * weight) * ms, 0.0);
                    }
                }
                // Whatever is loose on it goes on a little longer.
                let shakes = clatter * exp(-self.since * 9.0);
                if self.chance.next() > 1.0 - 220.0 * shakes / rate {
                    let much = 0.9 * shakes * self.chance.part();
                    self.blows.strike(much, 0.12 * ms, 0.0);
                }
            }
            let falls = self.level[0] * slow;
            self.level[0] *= dies;
            self.turns[0] += settle * thump * (1.0 + 1.6 * exp(-self.since * 45.0));
            self.turns[0] -= self.turns[0].floor();
            let low = 0.5 * falls * weight.sqrt() * turned(self.turns[0]);
            let [push, scrape] = self.blows.next(&mut self.chance);
            // The air goes out of it once it is down.
            let t = self.round.at;
            let vents = if (0.22..0.92).contains(&t) {
                let u = (t - 0.22) / 0.7;
                (12.0 * u).min(1.0) * (1.0 - u) * (1.0 - u)
            } else {
                0.0
            };
            let [_, mid, high] = self.a.next(self.chance.next());
            let hiss = 0.6 * air_out * air_out * vents * (0.7 * mid + 0.5 * high);
            *a += low + 1.1 * push + 0.9 * scrape + hiss;
            *p += 3.4 * push + 0.1 * low + 0.12 * hiss;
        }
    }

    fn ratchet(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, pawl, _, chain] = self.told.knobs;
        let rate = self.told.rate;
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            // Links that swing against each other, more just after a tooth.
            let shakes = chain * chain * (0.25 + exp(-self.since * 25.0)) * self.told.run;
            if !self.over && self.chance.next() > 1.0 - 420.0 * shakes / rate {
                let much = 0.7 * chain * self.chance.part().powi(2);
                let long = 0.001 * rate * (0.12 + 0.3 * self.chance.part());
                self.blows.strike(much, long, 0.0);
            }
            let [push, scrape] = self.blows.next(&mut self.chance);
            let [_, ticks, _] = self.a.next(scrape + 0.6 * push);
            *a += 0.7 * push + (0.8 + 1.5 * pawl) * ticks;
            *p += 3.0 * push;
        }
    }

    fn squeal(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [grip, rust, chatter, _] = self.told.knobs;
        let rate = self.told.rate;
        let wear = self.told.wear;
        // The mass goes round a circle by itself, and loses a little.
        let [s, c, kept, grips] = self.aims;
        let slips = 14.0 + 40.0 * wear;
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            let x = self.chance.next();
            self.level[1] += (30.0 / rate) * (12.0 * x - self.level[1]);
            // It lets go altogether, so many times a second.
            self.turns[0] += slips * (1.0 + 0.6 * self.level[1]) / rate;
            if self.turns[0] >= 1.0 {
                self.turns[0] = 0.0;
                self.level[2] = self.chance.part();
            }
            let held = 1.0 - chatter * self.level[2] * (1.0 - self.turns[0]);
            self.level[0] += (90.0 / rate) * (held - self.level[0]);
            // Faster than it slides, grip is less the faster it slides.
            let belt = 0.75 + 0.9 * rust * x;
            let slides = 1.6 * (belt - self.mass[1]);
            let drags = 1.648 * slides * exp(-0.5 * slides * slides);
            let v = self.mass[1] + grips * self.level[0] * drags;
            let (m, v) = (c * self.mass[0] + s * v, c * v - s * self.mass[0]);
            self.mass = [kept * m, kept * v];
            // While it sticks there is a tooth in the wave, and that is what bites.
            let sticks = exp(self.flat * slides * slides);
            let [low, _, _] = self.b.next(sticks - 0.3);
            let much = self.whole() * self.told.run;
            let grit = 0.25 * rust * x * drags;
            let y = much * (0.55 * self.mass[1] + (0.35 + 0.9 * grip) * low + grit);
            *a += y;
            *p += 0.35 * y;
        }
    }

    fn saw(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, bite, sparks, rings] = self.told.knobs;
        let rate = self.told.rate;
        let load = 0.4 + self.told.load;
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            let at = self.round.at;
            let whole = self.whole();
            let strong = self.round.strength_here() * whole;
            let tooth = self.pulse.at(at);
            let x = self.chance.next();
            let [_, mid, high] = self.a.next(x);
            let cuts = strong * load * (0.25 + 1.5 * tooth) * (mid + 0.5 * bite * high);
            let teeth = strong * self.pulse.sound(at);
            if self.chance.next() > 1.0 - 900.0 * sparks * sparks * whole * self.told.run / rate {
                let much = self.chance.part().powi(3);
                self.blows.strike(much, 4.0, 0.0);
            }
            let [push, scrape] = self.blows.next(&mut self.chance);
            let hits = 0.5 * teeth + cuts;
            let [_, one, _] = self.b.next(hits);
            let [_, two, _] = self.c.next(hits);
            let sings = rings * (3.0 * one + 2.0 * two);
            *a += 0.35 * teeth + 0.7 * cuts + sings + 0.5 * push + 1.6 * scrape;
            *p += 0.25 * teeth + 0.4 * cuts + 0.5 * push;
        }
    }

    fn current(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [buzz, arc, _, flicker] = self.told.knobs;
        let rate = self.told.rate;
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            let at = self.round.at;
            let whole = self.whole();
            let strong = self.round.strength_here() * whole;
            // It goes off and comes back.
            if self.chance.next() > 1.0 - 9.0 / rate {
                self.turns[1] = f32::from(self.chance.part() < 0.7 * flicker * flicker);
            }
            self.level[0] += (500.0 / rate) * (1.0 - self.turns[1] - self.level[0]);
            let on = self.level[0];
            let hum = 0.55 * turned(at) + 0.3 * turned((2.0 * at).fract());
            let core = hum * (1.0 - 0.7 * buzz) + 0.7 * buzz * self.pulse.sound(at);
            // It strikes on the way up, burns while there is enough, and goes
            // out on the way down.
            let burns = at > self.level[2] && at < 0.93 - self.level[2];
            let to = f32::from(burns) * self.level[3];
            self.level[1] += (if to > self.level[1] { 0.5 } else { 0.03 }) * (to - self.level[1]);
            let x = self.chance.next();
            let [_, mid, high] = self.a.next(x);
            let crackle = if x * x * x > 0.35 { 1.8 } else { 0.7 };
            let arcs = whole * arc * self.level[1] * crackle * (mid + 0.7 * high);
            let [push, scrape] = self.blows.next(&mut self.chance);
            *a += on * (strong * 0.6 * core + 1.1 * arcs) + 0.5 * push + 0.6 * scrape;
            *p += on * (strong * 0.4 * core + 0.3 * arcs) + 1.8 * push;
        }
    }

    fn siren(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [holes, second, horn, wind] = self.told.knobs;
        let rate = self.told.rate;
        let ratio = ROWS[row(second)].1;
        // Holes that open at once are as good as a square; no steeper than what
        // would not fold back.
        let steep = |hz: f32| {
            let n = (0.45 * rate / hz.max(1.0)).max(1.5);
            let most = std::f32::consts::FRAC_PI_2 / (8.0 / n).sinh();
            (0.4 + 12.0 * holes * holes).min(most)
        };
        let one = steep(self.told.steps);
        let two = steep(self.told.steps * ratio);
        let tanh = |x: f32| {
            let e = exp(-2.0 * x.abs());
            ((1.0 - e) / (1.0 + e)).copysign(x)
        };
        let loud = |g: f32| 0.75 / (tanh(0.75 * g) + 0.15);
        let louds = [loud(one), loud(two)];
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            let strong = self.round.strength_here() * self.whole();
            let row = tanh(one * turned(self.round.at)) * louds[0];
            let mut x = row;
            if ratio > 0.0 {
                self.turns[0] += by_now * ratio;
                self.turns[0] -= self.turns[0].floor();
                x = 0.62 * (row + tanh(two * turned(self.turns[0])) * louds[1]);
            }
            by_now += by[1];
            let [low, mid, _] = self.c.next(self.chance.next());
            let blown = wind * (0.55 + 0.45 * x) * (low + 0.8 * mid);
            let x = strong * (0.5 * x + 0.7 * blown);
            // A horn is loud where it is loud, and its throat bends the rest.
            let [_, throat, _] = self.a.next(x);
            let [_, mouth, _] = self.b.next(x);
            let horned = 2.4 * throat + 2.0 * mouth;
            let horned = horned / (1.0 + 0.5 * horned.abs());
            let y = x + horn * (horned - 0.75 * x);
            *a += y;
            *p += 0.25 * y;
        }
    }

    fn relays(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, _, _, coil] = self.told.knobs;
        let rate = self.told.rate;
        let hum = (self.told.tone / rate).min(0.4);
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            if !self.over {
                for k in 0..self.waits.len() {
                    if self.waits[k] >= 0.0 && self.since >= self.waits[k] {
                        self.waits[k] = -1.0;
                        let much = 0.7 * 0.62f32.powi(k as i32);
                        self.blows.strike(much, 0.000_15 * rate, 0.0);
                    }
                }
            }
            let [push, scrape] = self.blows.next(&mut self.chance);
            let [_, ticks, high] = self.a.next(scrape + 0.8 * push);
            self.turns[0] += hum;
            self.turns[0] -= self.turns[0].floor();
            let on = self.level[1] * self.whole() * self.told.run;
            self.level[0] += (400.0 / rate) * (on - self.level[0]);
            let t = self.turns[0];
            let hums = 0.45 * coil * self.level[0] * (turned(t) + 0.4 * turned((3.0 * t).fract()));
            *a += 1.7 * ticks + 0.5 * high + hums;
            *p += 2.6 * push + 0.3 * hums;
        }
    }

    fn pump(&mut self, by: [f32; 2], air: &mut [f32], push: &mut [f32]) {
        let [_, valves, leak, water] = self.told.knobs;
        let rate = self.told.rate;
        let flows = self.aims[0];
        let quick = 1.0 - (-1.0 / (0.004 * rate)).exp();
        let mut by_now = by[0];
        for (a, p) in air.iter_mut().zip(push) {
            self.on(by_now);
            by_now += by[1];
            let whole = self.whole();
            if !self.over && self.waits[0] >= 0.0 && self.since >= self.waits[0] {
                self.waits[0] = -1.0;
                self.blows.strike(1.1 * valves, 0.0014 * rate, 0.0);
            }
            self.level[0] += quick * (flows * whole - self.level[0]);
            let flow = self.level[0];
            // A bubble sings higher as it comes up.
            if !self.over && self.chance.next() > 1.0 - 70.0 * water * flow / rate {
                let hz = 260.0 + 1_300.0 * self.chance.part().powi(2);
                let quietest = (0..4).min_by(|&a, &b| {
                    let loud = |k: usize| self.drops[k].loud;
                    loud(a).total_cmp(&loud(b))
                });
                self.drops[quietest.unwrap_or(0)] = Drop {
                    at: 0.0,
                    by: hz / rate,
                    up: 1.0 + (3.0 + 9.0 * self.chance.part()) / rate,
                    loud: 0.3 + 0.7 * self.chance.part(),
                };
            }
            let mut sings = 0.0;
            for d in &mut self.drops {
                if d.loud > 1e-4 {
                    sings += d.loud * turned(d.at);
                    d.at += d.by;
                    d.at -= d.at.floor();
                    d.by = (d.by * d.up).min(0.2);
                    d.loud *= 1.0 - 38.0 / rate;
                }
            }
            let x = self.chance.next();
            let [_, breath, _] = self.a.next(x);
            let [_, _, thin] = self.b.next(x);
            let [push, scrape] = self.blows.next(&mut self.chance);
            let leaks = 0.4 * leak * leak * thin * whole * (0.3 + flow);
            *a += 1.5 * flow * breath + leaks + 0.6 * water * sings + 0.8 * push + 0.5 * scrape;
            *p += 0.4 * flow * breath + 2.6 * push + 0.15 * water * sings;
        }
    }
}
