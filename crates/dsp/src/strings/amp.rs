//! **The amplifier**: valves one after another, the tone controls between them,
//! and the pair at the end that shakes the loudspeaker.
//!
//! What an amplifier with a lot of gain does is not one curve turned up. It is
//! several, and what happens between them:
//!
//! * Each [`Valve`] leans: it gives way on one side before the other, and the
//!   next one, which has it upside down, on the other. Pushed far enough its
//!   grid draws current and charges the capacitor before it, so that it leans
//!   further, and it takes a fiftieth of a second to come back.
//! * Before each the lows are held back, or a chord on the low strings would
//!   be all there is; after each the highs, or it would fizz.
//! * The tone controls are three knobs on one network of resistors and
//!   capacitors and lean on each other ([`Stack`]; Yeh and Smith 2006). With
//!   all three in the middle they are a hollow at 500 Hz, and they cannot be
//!   made level.
//! * The last pair is fed from a supply that gives way under a loud chord and
//!   comes back: that is the squeeze and the bloom of it. Presence and depth
//!   are in front of it because they are what is taken out of its feedback.
//!
//! The amplifiers in [`AMPS`] are of kinds, and not anybody's: how many stages
//! there are, where the lows are cut and which values the network has is read
//! off what is printed in circuit diagrams and in papers (Pakarinen and Yeh
//! 2009 for the whole; Macak and Schimmel 2010 for the grid), in round numbers.
//! The first of them, [`Plain`], is not valves: it is one curve.
//!
//! All of them run where there are eight samples for one; see [`finer`]
//! (super::finer).

use super::finer::{
    settle, settled, share, Abreast, Bend, Either, Pair, Passed, Poles, Shape, ABREAST, LOOKS,
};
use crate::effects::common::db2lin;
use crate::parts::wide::Eight;

/// One stage.
#[derive(Clone, Copy, Debug)]
pub struct Valve {
    /// In dB, with everything turned up.
    gain: f32,
    /// Under so many hertz it gives less, and how much less: all, at 1.
    under: f32,
    less: f32,
    /// Over so many hertz it gives out.
    over: f32,
    /// How far from the middle it stands.
    lean: f32,
    /// How far it can be pushed further by what it is fed.
    grab: f32,
}

/// The network of the three tone controls: ohms and farads.
#[derive(Clone, Copy, Debug)]
pub struct Stack {
    /// The treble, the bass and the middle control, and the one that feeds the
    /// last two.
    r: [f64; 4],
    /// For the treble, the bass and the middle.
    c: [f64; 3],
}

const K: f64 = 1e3;
const PICO: f64 = 1e-12;
const NANO: f64 = 1e-9;

impl Stack {
    const AMERICAN: Stack = Stack {
        r: [250.0 * K, 250.0 * K, 10.0 * K, 100.0 * K],
        c: [250.0 * PICO, 100.0 * NANO, 47.0 * NANO],
    };
    const BRITISH: Stack = Stack {
        r: [220.0 * K, 1000.0 * K, 22.0 * K, 33.0 * K],
        c: [470.0 * PICO, 22.0 * NANO, 22.0 * NANO],
    };
    const MODERN: Stack = Stack {
        r: [250.0 * K, 1000.0 * K, 25.0 * K, 47.0 * K],
        c: [500.0 * PICO, 22.0 * NANO, 22.0 * NANO],
    };
    /// Turned towards the lows by its capacitors.
    const BASS: Stack = Stack {
        r: [250.0 * K, 1000.0 * K, 50.0 * K, 56.0 * K],
        c: [470.0 * PICO, 47.0 * NANO, 33.0 * NANO],
    };

    /// The numbers of the network with its controls at `t`, `m` and `l`, each
    /// from 0 to 1, over `s` to the third power: what comes out and what goes
    /// in (Yeh and Smith, DAFx-06, equation 1).
    fn network(&self, [t, m, l]: [f64; 3]) -> ([f64; 4], [f64; 4]) {
        let [r1, r2, r3, r4] = self.r;
        let [c1, c2, c3] = self.c;
        let all = c1 * c2 * c3;
        // What the middle control does by its square and by itself.
        let mm = m - m * m;
        let b = [
            0.0,
            t * c1 * r1 + m * c3 * r3 + l * (c1 + c2) * r2 + (c1 + c2) * r3,
            t * c1 * (c2 + c3) * r1 * r4
                + mm * (c1 + c2) * c3 * r3 * r3
                + m * c1 * c3 * r1 * r3
                + l * (c1 * c2 * r1 * r2 + c1 * (c2 + c3) * r2 * r4)
                + l * m * (c1 + c2) * c3 * r2 * r3
                + c1 * c2 * r1 * r3
                + c1 * (c2 + c3) * r3 * r4,
            all * (l * m * r2 * r3 * (r1 + r4)
                + mm * r3 * r3 * (r1 + r4)
                + t * (1.0 - m) * r1 * r3 * r4
                + t * l * r1 * r2 * r4),
        ];
        let a = [
            1.0,
            c1 * (r1 + r3) + c2 * (r3 + r4) + c3 * r4 + m * c3 * r3 + l * (c1 + c2) * r2,
            m * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4)
                + mm * (c1 + c2) * c3 * r3 * r3
                + l * m * (c1 + c2) * c3 * r2 * r3
                + l * r2 * (c1 * c2 * (r1 + r4) + (c1 + c2) * c3 * r4)
                + c1 * (c2 + c3) * r4 * (r1 + r3)
                + c1 * c2 * r1 * r3
                + c2 * c3 * r3 * r4,
            all * (l * m * r2 * r3 * (r1 + r4)
                + mm * r3 * r3 * (r1 + r4)
                + (1.0 - m) * r1 * r3 * r4
                + l * r1 * r2 * r4),
        ];
        (b, a)
    }

    /// The treble, bass and middle controls and what feeds the last two, in ohms,
    /// and the three capacitors in farads.
    pub const fn of(r: [f64; 4], c: [f64; 3]) -> Stack {
        Stack { r, c }
    }

    /// How much of `hz` comes out of it, in dB, with the treble, the middle and
    /// the bass control at so much of their way.
    pub fn response(&self, at: [f32; 3], hz: f64) -> f64 {
        let (b, a) = self.network(at.map(f64::from));
        let w = std::f64::consts::TAU * hz;
        let size = |c: [f64; 4]| {
            let (re, im) = (c[0] - c[2] * w * w, c[1] * w - c[3] * w * w * w);
            re.hypot(im)
        };
        20.0 * (size(b) / size(a)).log10()
    }

    /// The same for samples, by the trapezoidal rule.
    fn samples(&self, at: [f32; 3], rate: f32) -> ([f64; 4], [f64; 3]) {
        let (b, a) = self.network(at.map(f64::from));
        let c = 2.0 * f64::from(rate);
        let turn = |p: [f64; 4]| {
            let [p0, p1, p2, p3] = [p[0], p[1] * c, p[2] * c * c, p[3] * c * c * c];
            [
                p0 + p1 + p2 + p3,
                3.0 * p0 + p1 - p2 - 3.0 * p3,
                3.0 * p0 - p1 - p2 + 3.0 * p3,
                p0 - p1 + p2 - p3,
            ]
        };
        let (b, a) = (turn(b), turn(a));
        (b.map(|x| x / a[0]), [a[1], a[2], a[3]].map(|x| x / a[0]))
    }
}

/// One kind of amplifier.
pub struct Amp {
    pub name: &'static str,
    /// The first has the gain control after it.
    valves: &'static [Valve],
    stack: Stack,
    /// In dB, from the tone controls to the last pair.
    last: f32,
    /// How far its supply gives way.
    sag: f32,
    /// What its feedback leaves to the presence and depth controls, in dB, and
    /// where they begin.
    presence: (f32, f32),
    depth: (f32, f32),
    /// How far the loudspeaker's own resistance to it, which is not the same at
    /// every frequency, is heard: less with more feedback.
    loose: f32,
    /// As loud with the gain at 0, a quarter, half, three and all of it, in dB.
    pub(super) level: [f32; 5],
}

const fn valve(gain: f32, under: f32, less: f32, over: f32, lean: f32, grab: f32) -> Valve {
    Valve {
        gain,
        under,
        less,
        over,
        lean,
        grab,
    }
}

/// **Permanent order.** The first is the one that was here before the others.
pub static AMPS: &[Amp] = &[
    Amp {
        name: "One curve",
        valves: &[],
        stack: Stack::BRITISH,
        last: 0.0,
        sag: 0.0,
        presence: (0.0, 3000.0),
        depth: (0.0, 100.0),
        loose: 0.0,
        level: [0.0; 5],
    },
    Amp {
        name: "Edge of breakup",
        valves: &[
            valve(12.0, 60.0, 0.6, 14_000.0, 0.15, 0.1),
            valve(24.0, 40.0, 0.7, 12_000.0, 0.15, 0.15),
        ],
        stack: Stack::AMERICAN,
        last: 19.0,
        sag: 0.30,
        presence: (7.0, 3200.0),
        depth: (4.0, 110.0),
        loose: 1.0,
        level: [0.5, -8.6, -13.1, -14.5, -14.9],
    },
    Amp {
        name: "Crunch",
        valves: &[
            valve(12.0, 90.0, 0.7, 12_000.0, 0.2, 0.2),
            valve(26.0, 60.0, 0.7, 10_000.0, 0.35, 0.3),
            valve(6.0, 30.0, 0.8, 11_000.0, 0.3, 0.2),
        ],
        stack: Stack::BRITISH,
        last: 20.0,
        sag: 0.26,
        presence: (9.0, 2800.0),
        depth: (5.0, 110.0),
        loose: 0.8,
        level: [-4.9, -12.3, -14.3, -15.0, -15.3],
    },
    Amp {
        name: "Hot-rodded",
        valves: &[
            valve(16.0, 140.0, 0.8, 11_000.0, 0.2, 0.2),
            valve(26.0, 120.0, 0.7, 9_000.0, 0.5, 0.4),
            valve(16.0, 60.0, 0.7, 9_000.0, 0.3, 0.3),
        ],
        stack: Stack::BRITISH,
        last: 18.0,
        sag: 0.18,
        presence: (9.0, 2800.0),
        depth: (6.0, 100.0),
        loose: 0.7,
        level: [-8.9, -13.6, -14.6, -15.2, -15.4],
    },
    Amp {
        name: "Modern, deep",
        valves: &[
            valve(16.0, 110.0, 0.7, 11_000.0, 0.15, 0.2),
            valve(28.0, 90.0, 0.8, 8_000.0, 0.3, 0.4),
            valve(22.0, 60.0, 0.8, 7_000.0, 0.9, 0.3),
            valve(16.0, 40.0, 0.8, 8_000.0, 0.2, 0.3),
        ],
        stack: Stack::MODERN,
        last: 18.0,
        sag: 0.24,
        presence: (10.0, 2600.0),
        depth: (8.0, 95.0),
        loose: 1.0,
        level: [-14.9, -15.6, -15.4, -15.8, -16.0],
    },
    Amp {
        name: "Modern, tight",
        valves: &[
            valve(18.0, 260.0, 0.85, 12_000.0, 0.15, 0.1),
            valve(28.0, 220.0, 0.8, 9_000.0, 0.3, 0.3),
            valve(22.0, 120.0, 0.8, 8_000.0, 0.6, 0.3),
            valve(20.0, 80.0, 0.8, 7_500.0, 0.2, 0.2),
        ],
        stack: Stack::MODERN,
        last: 18.0,
        sag: 0.10,
        presence: (10.0, 3000.0),
        depth: (9.0, 100.0),
        loose: 0.7,
        level: [-14.3, -15.4, -15.9, -15.4, -15.0],
    },
    Amp {
        name: "Singing",
        valves: &[
            valve(16.0, 180.0, 0.7, 9_000.0, 0.15, 0.1),
            valve(26.0, 130.0, 0.7, 6_500.0, 0.3, 0.2),
            valve(20.0, 80.0, 0.7, 5_500.0, 0.3, 0.2),
            valve(18.0, 60.0, 0.7, 5_000.0, 0.2, 0.2),
        ],
        stack: Stack::AMERICAN,
        last: 20.0,
        sag: 0.18,
        presence: (7.0, 3200.0),
        depth: (6.0, 110.0),
        loose: 0.6,
        level: [-12.4, -14.0, -14.5, -14.8, -14.8],
    },
    Amp {
        name: "Loud and clean",
        valves: &[
            valve(8.0, 40.0, 0.6, 15_000.0, 0.1, 0.1),
            valve(14.0, 30.0, 0.7, 14_000.0, 0.15, 0.2),
        ],
        stack: Stack::BRITISH,
        last: 16.0,
        sag: 0.10,
        presence: (8.0, 3000.0),
        depth: (5.0, 90.0),
        loose: 0.4,
        level: [5.3, -4.5, -11.4, -14.0, -14.7],
    },
    Amp {
        name: "Transistors",
        valves: &[
            valve(20.0, 160.0, 0.9, 14_000.0, 0.05, 0.0),
            valve(30.0, 120.0, 0.6, 10_000.0, 0.05, 0.0),
            valve(18.0, 30.0, 0.8, 9_000.0, 0.0, 0.0),
        ],
        stack: Stack::MODERN,
        last: 10.0,
        sag: 0.0,
        presence: (9.0, 3600.0),
        depth: (7.0, 90.0),
        loose: 0.1,
        level: [-9.4, -13.0, -13.8, -13.9, -14.0],
    },
    Amp {
        name: "Bass, valves",
        valves: &[
            valve(12.0, 20.0, 0.8, 9_000.0, 0.2, 0.2),
            valve(26.0, 18.0, 0.8, 7_000.0, 0.35, 0.3),
        ],
        stack: Stack::BASS,
        last: 20.0,
        sag: 0.22,
        presence: (6.0, 2000.0),
        depth: (6.0, 70.0),
        loose: 0.6,
        level: [-8.0, -12.9, -14.3, -14.7, -14.9],
    },
];

/// Where its controls stand, each from 0 to 1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Knobs {
    /// Which of [`AMPS`].
    pub kind: usize,
    pub gain: f32,
    pub bass: f32,
    pub middle: f32,
    pub treble: f32,
    pub presence: f32,
    pub depth: f32,
    /// How hard the last pair is worked.
    pub master: f32,
    /// How much of its sag it has, 1 being as it was built.
    pub sag: f32,
}

/// A stage at work.
#[derive(Clone, Copy, Default, Debug)]
struct Stage {
    gain: f32,
    under: f32,
    less: f32,
    over: f32,
    lean: f32,
    rest: f32,
    grab: f32,
    /// How quickly the grid is charged, and how slowly it is not.
    quick: f32,
    slow: f32,
    low: Pair,
    high: Pair,
    shift: Pair,
    bend: Bend,
}

impl Stage {
    fn set(&mut self, v: &Valve, db: f32, rate: f32) {
        self.gain = db2lin(db);
        self.under = share(v.under, rate);
        self.less = v.less;
        self.over = share(v.over, rate);
        self.lean = v.lean;
        self.rest = v.lean / (1.0 + v.lean * v.lean).sqrt();
        self.grab = v.grab;
        self.quick = share(160.0, rate);
        self.slow = share(8.0, rate);
    }

    fn clear(&mut self) {
        (self.low, self.high, self.shift) = Default::default();
        self.bend = Bend::at(self.lean);
    }
}

/// All the stages there are, side by side: see [`Abreast`].
struct Row<E> {
    gain: E,
    under: E,
    less: E,
    over: E,
    lean: E,
    rest: E,
    grabs: E,
    slow: E,
    now: Held<E>,
}

/// What they remember.
#[derive(Clone, Copy)]
struct Held<E> {
    low: E,
    high: E,
    shift: E,
    x: E,
    root: E,
}

impl<E: Eight> Row<E> {
    #[inline(always)]
    fn of(stages: &[Stage; VALVES]) -> Self {
        let each = |f: &dyn Fn(&Stage, usize) -> f32| {
            E::of(&std::array::from_fn(|n| f(&stages[n / 2], n % 2)))
        };
        Row {
            gain: each(&|s, _| s.gain),
            under: each(&|s, _| s.under),
            less: each(&|s, _| s.less),
            over: each(&|s, _| s.over),
            lean: each(&|s, _| s.lean),
            rest: each(&|s, _| s.rest),
            grabs: each(&|s, _| s.quick * s.grab),
            slow: each(&|s, _| s.slow),
            now: Held {
                low: each(&|s, k| s.low[k]),
                high: each(&|s, k| s.high[k]),
                shift: each(&|s, k| s.shift[k]),
                x: each(&|s, k| s.bend.x[k]),
                root: each(&|s, k| s.bend.root[k]),
            },
        }
    }

    #[inline(always)]
    fn put(self, stages: &mut [Stage; VALVES]) {
        let Held {
            low,
            high,
            shift,
            x,
            root,
        } = self.now;
        let [low, high, shift, x, root] = [low, high, shift, x, root].map(E::each);
        for (n, s) in stages.iter_mut().enumerate() {
            let of = |all: &[f32; 8]| [all[2 * n], all[2 * n + 1]];
            (s.low, s.high, s.shift) = (of(&low), of(&high), of(&shift));
            s.bend.put(of(&x), of(&root));
            settle(&mut s.shift);
        }
    }
}

impl<E: Eight> Abreast<E> for Row<E> {
    type Held = Held<E>;

    #[inline(always)]
    fn held(&mut self) -> &mut Held<E> {
        &mut self.now
    }

    #[inline(always)]
    fn step(&mut self, passed: &mut [Passed]) {
        let n = E::all(passed.len() as f32);
        let one = E::all(1.0);
        let Held {
            mut low,
            mut high,
            shift: from,
            x: mut was,
            root: mut was_root,
        } = self.now;
        let mut fed = [[0.0f32; 8]; LOOKS];
        let fed = &mut fed[..passed.len()];
        // What goes over the grid's edge charges what feeds it.
        let edge = one + from;
        let mut over = E::all(0.0);
        let keeps = one - self.under;
        for (row, fed) in passed.iter().zip(&mut *fed) {
            let x = E::of(row.first_chunk().unwrap_or(&[0.0; 8]));
            low = keeps * low + self.under * x;
            let x = self.gain * (x - self.less * low);
            over = over + (x - edge).within(0.0, 4.0);
            x.put(fed);
        }
        let more = self.grabs * over - n * self.slow * from;
        let by = more / n;
        let mut shift = self.lean - from;
        let keeps = one - self.over;
        for (row, fed) in passed.iter_mut().zip(&*fed) {
            shift = shift - by;
            // As a [`Bend`] does it; and upside down, as a valve has it.
            let x = E::of(fed) + shift;
            let root = (one + x * x).sqrt();
            let y = self.rest - (was + x) / (was_root + root);
            (was, was_root) = (x, root);
            high = keeps * high + self.over * y;
            if let Some(row) = row.last_chunk_mut() {
                high.put(row);
            }
        }
        self.now = Held {
            low: settled(low),
            high: settled(high),
            shift: from + more,
            x: was,
            root: was_root,
        };
    }
}

impl<E: Eight> Either<E> for Held<E> {
    #[inline(always)]
    fn or(self, o: &Self, some: E) -> Self {
        let of = |a: E, b: E| a.or(b, E::all(0.0), some);
        Held {
            low: of(self.low, o.low),
            high: of(self.high, o.high),
            shift: of(self.shift, o.shift),
            x: of(self.x, o.x),
            root: of(self.root, o.root),
        }
    }
}

#[inline(always)]
fn row<E: Eight>(stages: &mut [Stage; VALVES], many: usize, x: &mut [Pair]) {
    let mut all = Row::<E>::of(stages);
    all.run(many, x);
    all.put(stages);
}

/// The last pair and what feeds it.
#[derive(Clone, Copy, Default, Debug)]
struct Push {
    gain: f32,
    sag: f32,
    /// What is drawn from the supply, how far that brings it down, and what is
    /// left of it.
    drawn: Pair,
    drop: Pair,
    whole: Pair,
    quick: f32,
    slow: f32,
    bend: Bend,
}

impl Push {
    #[inline(always)]
    fn run(&mut self, x: &mut [Pair]) {
        for x in x.chunks_mut(LOOKS) {
            let n = x.len() as f32;
            let from = self.whole;
            let to = self.drop.map(|d| 1.0 - self.sag * d);
            let by = [(to[0] - from[0]) / n, (to[1] - from[1]) / n];
            let mut whole = from;
            for x in x.iter_mut() {
                for k in 0..2 {
                    whole[k] += by[k];
                    x[k] *= self.gain / whole[k];
                }
            }
            self.bend.run(x);
            let mut power = [0.0f32; 2];
            whole = from;
            for x in x.iter_mut() {
                for k in 0..2 {
                    whole[k] += by[k];
                    x[k] *= whole[k];
                    power[k] += x[k] * x[k];
                }
            }
            self.whole = to;
            for k in 0..2 {
                let by = power[k] / n - self.drawn[k];
                let share = if by > 0.0 { self.quick } else { self.slow };
                self.drawn[k] += (n * share).min(1.0) * by;
                self.drop[k] += (n * self.quick).min(1.0) * (self.drawn[k] - self.drop[k]);
            }
        }
        settle(&mut self.drawn);
        settle(&mut self.drop);
    }
}

/// The most stages one has.
const VALVES: usize = ABREAST;

/// One of [`AMPS`] but the first, at work at a rate that is high enough.
pub struct Valves {
    rate: f32,
    knobs: Option<Knobs>,
    stages: [Stage; VALVES],
    many: usize,
    b: [f64; 4],
    a: [f64; 3],
    memory: [[f64; 2]; 3],
    presence: Poles,
    depth: Poles,
    push: Push,
    level: f32,
}

impl Valves {
    /// `rate` is the high one.
    pub fn new(rate: f32) -> Self {
        Valves {
            rate,
            knobs: None,
            stages: Default::default(),
            many: 0,
            b: [0.0; 4],
            a: [0.0; 3],
            memory: Default::default(),
            presence: Poles::default(),
            depth: Poles::default(),
            push: Push::default(),
            level: 1.0,
        }
    }

    pub fn clear(&mut self) {
        self.stages.iter_mut().for_each(Stage::clear);
        self.memory = Default::default();
        self.presence.clear();
        self.depth.clear();
        (self.push.drawn, self.push.drop) = Default::default();
        self.push.whole = [1.0; 2];
        self.push.bend = Bend::default();
    }

    pub fn set(&mut self, k: Knobs) {
        if self.knobs == Some(k) {
            return;
        }
        let other = self.knobs.is_none_or(|was| was.kind != k.kind);
        self.knobs = Some(k);
        let amp = &AMPS[k.kind.min(AMPS.len() - 1)];
        let rate = self.rate;
        self.many = amp.valves.len();
        for (n, (stage, v)) in self.stages.iter_mut().zip(amp.valves).enumerate() {
            // The gain control is after the first valve, so it is the second
            // that has less to do with it turned down; some of it is a second
            // control on the same shaft further on.
            let db = v.gain
                - match n {
                    1 => 42.0 * (1.0 - k.gain),
                    2 => 10.0 * (1.0 - k.gain),
                    _ => 0.0,
                };
            stage.set(v, db, rate);
        }
        // The bass control is wound so that its middle is not half of it.
        let bass = k.bass.powf(2.5);
        (self.b, self.a) = amp.stack.samples([k.treble, k.middle, bass], rate);
        let (most, hz) = amp.presence;
        self.presence
            .set(Shape::HighShelf, hz, 0.6, most * k.presence, rate);
        let (most, hz) = amp.depth;
        self.depth.set(Shape::Bell, hz, 0.8, most * k.depth, rate);
        // What the network takes is put back before the last pair.
        let push = amp.last + 24.0 * (k.master - 0.5);
        self.push.gain = db2lin(push);
        self.push.sag = (amp.sag * k.sag).min(0.6);
        self.push.quick = share(18.0, rate);
        self.push.slow = share(2.2, rate);
        let at = 4.0 * k.gain.clamp(0.0, 1.0);
        let n = (at as usize).min(3);
        let level = amp.level[n] + (amp.level[n + 1] - amp.level[n]) * (at - n as f32);
        // Worked harder the last pair is louder, until it has no more to give.
        self.level = db2lin(level - 7.0 * (k.master - 0.5));
        if other {
            self.clear();
        }
    }

    /// (By whichever way a [`Chain`](super::rig::Chain) goes.)
    #[inline(always)]
    pub(super) fn run<E: Eight>(&mut self, x: &mut [Pair]) {
        row::<E>(&mut self.stages, self.many, x);
        self.tone(x);
        self.push.run(x);
        for x in x.iter_mut() {
            *x = x.map(|x| x * self.level);
        }
    }

    /// The network, and what is left out of the feedback. Three filters in one
    /// go: each waits for itself, and not for the others.
    #[inline(always)]
    fn tone(&mut self, x: &mut [Pair]) {
        let (b, a) = (self.b, self.a);
        let mut m = self.memory;
        let (mut depth, mut presence) = (self.depth, self.presence);
        for x in x.iter_mut() {
            let mut y = [0.0f64; 2];
            for k in 0..2 {
                let v = f64::from(x[k]);
                y[k] = b[0] * v + m[0][k];
                m[0][k] = b[1] * v - a[0] * y[k] + m[1][k];
                m[1][k] = b[2] * v - a[1] * y[k] + m[2][k];
                m[2][k] = b[3] * v - a[2] * y[k];
            }
            *x = presence.one(depth.one(y)).map(|y| y as f32);
        }
        for m in m.iter_mut().flatten() {
            if m.abs() < 1e-15 {
                *m = 0.0;
            }
        }
        depth.settle();
        presence.settle();
        (self.memory, self.depth, self.presence) = (m, depth, presence);
    }
}

/// How far the loudspeaker's resistance is heard through the amplifier of this
/// kind.
pub fn loose(kind: usize) -> f32 {
    AMPS[kind.min(AMPS.len() - 1)].loose
}

/// **One curve**, with a gain: the first amplifier there was, and what a little
/// drive is for something that is not to sound like valves.
pub struct Plain {
    gain: f32,
    level: f32,
    /// How quickly it leans, of one look at it.
    lean: f32,
    slow: Pair,
    bend: Bend,
}

impl Plain {
    /// `rate` is the high one.
    pub fn new(rate: f32) -> Self {
        Plain {
            gain: 1.0,
            level: 1.0,
            lean: share(30.6, rate / LOOKS as f32),
            slow: [0.0; 2],
            bend: Bend::default(),
        }
    }

    /// `drive` is from 0 to 1.
    pub fn set(&mut self, drive: f32) {
        self.gain = db2lin(54.0 * drive);
        // As loud, about, however hard it is driven.
        self.level = db2lin(-30.0 * drive.powf(0.75));
    }

    pub fn clear(&mut self) {
        (self.slow, self.bend) = Default::default();
    }

    #[inline(always)]
    pub(super) fn run(&mut self, x: &mut [Pair]) {
        for x in x.chunks_mut(LOOKS) {
            let n = x.len() as f32;
            let mut all = [0.0f32; 2];
            for x in x.iter_mut() {
                for k in 0..2 {
                    x[k] *= self.gain;
                    all[k] += x[k].abs();
                }
            }
            // It leans to one side when it is pushed, and takes a while.
            let mut off = self.slow;
            let mut by = [0.0f32; 2];
            for k in 0..2 {
                let to = off[k] + self.lean * (all[k] / n - off[k]);
                by[k] = (to - off[k]) / n;
                self.slow[k] = to;
            }
            for x in x.iter_mut() {
                for k in 0..2 {
                    off[k] += by[k];
                    x[k] -= 0.12 * off[k];
                }
            }
            self.bend.run(x);
            for x in x.as_flattened_mut() {
                *x *= self.level;
            }
        }
        settle(&mut self.slow);
    }
}

#[cfg(test)]
mod tests {
    use super::super::finer::under;
    use super::super::touch::Hiss;
    use super::*;
    use crate::parts::wide::{on_path, Path};

    /// One stage by itself, one thing after another.
    fn alone(s: &mut Stage, x: &mut [Pair]) {
        for x in x.chunks_mut(LOOKS) {
            let n = x.len() as f32;
            let mut low = x.to_vec();
            under(&mut low, &mut s.low, s.under);
            let from = s.shift;
            let mut by = [0.0f32; 2];
            for k in 0..2 {
                let mut over = 0.0;
                for (x, low) in x.iter_mut().zip(&low) {
                    x[k] = s.gain * (x[k] - s.less * low[k]);
                    over += (x[k] - (1.0 + from[k])).clamp(0.0, 4.0);
                }
                let more = s.quick * s.grab * over - n * s.slow * from[k];
                s.shift[k] += more;
                by[k] = more / n;
            }
            let mut shift = from.map(|from| s.lean - from);
            for x in x.iter_mut() {
                for k in 0..2 {
                    shift[k] -= by[k];
                    x[k] += shift[k];
                }
            }
            s.bend.run(x);
            for x in x.iter_mut() {
                *x = x.map(|x| s.rest - x);
            }
            under(x, &mut s.high, s.over);
        }
        settle(&mut s.shift);
    }

    /// However many there are and however the time is cut up.
    #[test]
    fn stages_side_by_side_are_stages_one_after_another_on_every_path() {
        let mut dice = Hiss(0x51AE_7003);
        for kind in 1..AMPS.len() {
            for path in Path::all() {
                let mut valves = Valves::new(384_000.0);
                valves.set(Knobs {
                    kind,
                    gain: 0.8,
                    bass: 0.5,
                    middle: 0.5,
                    treble: 0.5,
                    presence: 0.5,
                    depth: 0.5,
                    master: 0.5,
                    sag: 1.0,
                });
                let mut was = valves.stages;
                for n in [256, 31, 32, 100, 1, 64, 255, 500, 500] {
                    let size = if n == 500 { 0.0 } else { 0.5 };
                    let mut x: Vec<Pair> = (0..n)
                        .map(|_| [size * dice.draw(), size * dice.draw()])
                        .collect();
                    let mut y = x.clone();
                    let (stages, many, to) = (&mut valves.stages, valves.many, &mut x[..]);
                    on_path!(
                        path,
                        row(stages: &mut [Stage; VALVES], many: usize, to: &mut [Pair])
                    );
                    for s in &mut was[..many] {
                        alone(s, &mut y);
                    }
                    let bits = |x: &[Pair]| {
                        let x = x.as_flattened().iter();
                        x.map(|x| x.to_bits()).collect::<Vec<_>>()
                    };
                    assert_eq!(bits(&x), bits(&y), "{path:?}, {n} at once");
                }
            }
        }
    }
}
