//! **A drum as it is in the world**: something that rings at very many pitches
//! at once, hit by something hard or soft, with noise where it is touched.
//!
//! The models in [`super::models`] give a drum a handful of parts. That is what
//! a drum *machine* is, and it is why the acoustic ones never sounded like
//! drums: held up against recordings, a hat had nothing below a kilohertz
//! (a real one has as much there as the whole of its own tail), a tom had no
//! skin noise after the first two milliseconds, and a crash began at its
//! loudest, where a real one takes a tenth of a second to open. This is the
//! other way about. Four things make a [`Struck`]:
//!
//! * **[`Ring`], up to 320 modes.** A skin's are where a round membrane has them,
//!   pulled down at the bottom by the air it moves; a plate's are as dense and
//!   as irregular as a cymbal's. Each rings down at its own rate.
//! * **A contact.** The stick is a short push into all of them, through two
//!   poles: a soft or slow one is a longer push and never reaches the high
//!   modes. That is why a quiet hit is a dull one, with nothing to say so.
//! * **The bloom**, on plates. Hit hard, a thin plate passes its energy up from
//!   mode to mode, and the high ones are still getting louder long after the
//!   stick has gone. Solving that is for a supercomputer; what it comes to is
//!   noise fed into the modes of each band, later the higher they are, and by
//!   more than its share when the hit is harder.
//! * **[`Wash`], eight bands of noise** with a level and a fall each: the slap of a
//!   stick, the sizzle between two hats. A snare has a second set for its wires,
//!   which the head throws about.
//!
//! A [`Spec`] is one such object written down as numbers: levels and decays at
//! octaves. Where they come from is told in [`super::specs`].
//!
//! # One object, hit again
//!
//! Hit a ride four times and it is one ride, ringing more. So a new hit on the
//! same note takes over what the last one left ringing
//! ([`Struck::take_over`]): the modes are the same modes, so the two simply
//! add up, and thirty hits cost what one does. The noise of the old hit is left
//! to finish on its own.

use super::parts::{fall, sine, Rng, Tick};
use super::voice::{soft, Live, TICK};

/// Noise is worked out eight bands at a time, which is two registers on any
/// machine, and modes sixteen at a time.
pub type Eight = [f32; 8];
const LANES: usize = 16;
type Row = [f32; LANES];
const GROUPS: usize = 20;
/// How many modes one object may ring at.
pub const MOST: usize = GROUPS * LANES;

/// Below this nothing is left (-90 dB).
const SILENCE: f32 = 3.2e-5;

/// Something that changes with pitch, given at the octaves from 62.5 Hz to
/// 16 kHz and drawn straight between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve(pub [f32; 9]);

impl Curve {
    pub const fn flat(v: f32) -> Curve {
        Curve([v; 9])
    }
    /// `octave` is how many octaves over 62.5 Hz.
    #[inline]
    fn at(&self, octave: f32) -> f32 {
        let x = octave.clamp(0.0, 7.999);
        let i = x as usize;
        self.0[i] + (self.0[i + 1] - self.0[i]) * (x - i as f32)
    }
}

/// How many octaves over 62.5 Hz.
#[inline]
fn octave(hz: f32) -> f32 {
    (hz * (1.0 / 62.5)).max(1e-3).log2()
}

/// Where the modes lie.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// A round skin, whose lowest mode is at `hz`. `air` is how far the low
    /// modes are pulled down by the air they have to move (0 is a vacuum), and
    /// `pairs` how far apart the two halves of a mode lie on a skin that is not
    /// evenly tight.
    Skin { air: f32, pairs: f32 },
    /// A plate, from `low` to `high` Hz at tune 0. `lean` crowds them towards
    /// the bottom: 1 spreads them evenly, as theory has it for a flat plate,
    /// and less than 1 spends them where an ear can tell them apart.
    Plate { low: f32, high: f32, lean: f32 },
    /// A few modes written out, as `(times hz, dB, times the decay)`, and then
    /// those of a plate if there is room for more.
    Bar {
        modes: &'static [(f32, f32, f32)],
        low: f32,
        high: f32,
    },
}

/// Eight bands of noise, at [`BANDS`].
#[derive(Clone, Copy, Debug)]
pub struct Noise {
    /// dB, at once.
    pub level: Eight,
    /// Seconds to fall 60 dB.
    pub secs: Eight,
    /// Seconds to come up.
    pub rise: f32,
    /// How much longer the tail is than the body, and its share.
    pub tail: (f32, f32),
}

impl Noise {
    pub const NONE: Noise = Noise {
        level: [-200.0; 8],
        secs: [0.01; 8],
        rise: 0.0,
        tail: (1.0, 0.0),
    };
}

/// The middles of the bands.
pub const BANDS: Eight = [
    350.0, 650.0, 1_150.0, 2_000.0, 3_500.0, 6_000.0, 9_500.0, 14_500.0,
];

/// One object and how it is hit, with every knob at rest. Levels are in dB
/// against each other: the level of an octave of it, whether that is made of
/// two modes or of eighty.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub shape: Shape,
    /// The lowest mode of a skin or a bar; nothing to a plate.
    pub hz: f32,
    pub modes: usize,
    /// Which of the world's cymbals this is: where exactly its modes are.
    pub seed: u32,
    /// What a hit leaves in the modes.
    pub ring: Curve,
    /// Seconds to fall 60 dB.
    pub secs: Curve,
    /// How uneven the modes are, in dB, and how much of that is new each hit.
    pub uneven: (f32, f32),
    /// How unevenly they die, in octaves. It is what thins a cymbal's roar out
    /// into the few pitches it is remembered by.
    pub ragged: f32,
    /// Hertz the stick reaches up to at full strength, and by what power of the
    /// strength that falls.
    pub contact: (f32, f32),
    /// How many dB more each octave loses than the whole does, when it is hit
    /// half as hard. A drum is all thump when it is tapped; a cymbal tapped is
    /// all hum.
    pub soft: Curve,
    /// Where across it the hit falls: 0 in the middle, 1 at the edge. Only a
    /// skin knows where its modes have their nodes.
    pub strike: f32,
    /// How far over its pitch a full hit stretches it, and the seconds it takes
    /// to come back.
    pub bend: (f32, f32),
    /// A second skin at this many times the pitch, with this share of the
    /// level.
    pub under: (f32, f32),
    pub bloom: Curve,
    /// Seconds for the bloom to come up at 500 Hz and at 8 kHz, and to die.
    pub open: (f32, f32, f32),
    pub slap: Noise,
    pub wires: Noise,
    /// How far the wires are thrown about by the head, `0..=1`.
    pub chatter: f32,
    /// How far apart its modes lie in the picture, `0..=1`.
    pub wide: f32,
    /// How much of the last hit's ringing the next one lets stand.
    pub keep: f32,
}

/// What the hit adds to the spec.
#[derive(Clone, Copy, Debug)]
pub struct Touch {
    /// `0..=1`.
    pub velocity: f32,
    /// A ratio on every pitch, and on every decay.
    pub tune: f32,
    pub decay: f32,
    /// dB an octave, about 1 kHz.
    pub tilt: f32,
}

impl Curve {
    fn mix(&self, to: &Curve, t: f32) -> Curve {
        Curve(std::array::from_fn(|i| between(self.0[i], to.0[i], t)))
    }
    /// The same by equal ratios, for a time.
    fn blend(&self, to: &Curve, t: f32) -> Curve {
        Curve(std::array::from_fn(|i| ratio(self.0[i], to.0[i], t)))
    }
}

/// From one level to another. What is not there at all comes up from just out
/// of hearing.
fn between(a: f32, b: f32, t: f32) -> f32 {
    let (a, b) = (a.max(-70.0), b.max(-70.0));
    a + (b - a) * t
}
fn ratio(a: f32, b: f32, t: f32) -> f32 {
    a * (b / a).powf(t)
}

impl Noise {
    fn mix(&self, to: &Noise, t: f32) -> Noise {
        Noise {
            level: std::array::from_fn(|i| between(self.level[i], to.level[i], t)),
            secs: std::array::from_fn(|i| ratio(self.secs[i], to.secs[i], t)),
            rise: self.rise + (to.rise - self.rise) * t,
            tail: (
                self.tail.0 + (to.tail.0 - self.tail.0) * t,
                self.tail.1 + (to.tail.1 - self.tail.1) * t,
            ),
        }
    }
    pub fn louder(&mut self, db: f32) {
        self.level.iter_mut().for_each(|l| *l += db);
    }
    pub fn longer(&mut self, times: f32) {
        self.secs.iter_mut().for_each(|s| *s *= times);
    }
}

impl Spec {
    /// Part of the way to another object: the same modes, struck and damped as
    /// the other's would be. How far open a pair of hats is, or how near a
    /// ride's edge the stick falls.
    pub fn mix(&self, to: &Spec, t: f32) -> Spec {
        Spec {
            ring: self.ring.mix(&to.ring, t),
            secs: self.secs.blend(&to.secs, t),
            uneven: (
                self.uneven.0 + (to.uneven.0 - self.uneven.0) * t,
                self.uneven.1,
            ),
            ragged: self.ragged + (to.ragged - self.ragged) * t,
            soft: self.soft.mix(&to.soft, t),
            bloom: self.bloom.mix(&to.bloom, t),
            open: (
                ratio(self.open.0, to.open.0, t),
                ratio(self.open.1, to.open.1, t),
                ratio(self.open.2, to.open.2, t),
            ),
            slap: self.slap.mix(&to.slap, t),
            ..*self
        }
    }
}

impl Touch {
    /// What the octave `o` is turned up or down by: the tone, and how softly it
    /// is hit.
    fn weigh(&self, soft: &Curve, o: f32) -> f32 {
        // Velocity arrives here with a quarter of it taken out, see
        // `param::VELOCITY`; this puts "half as hard" back where it was.
        let halvings = -1.47 * self.velocity.clamp(0.02, 1.0).log2();
        self.tilt * (o - 4.0) - soft.at(o) * halvings
    }
    pub const FULL: Touch = Touch {
        velocity: 1.0,
        tune: 1.0,
        decay: 1.0,
        tilt: 0.0,
    };
}

// ---------------------------------------------------------------------------

/// The zeros of the Bessel functions, in order: `(m, zero)`. A round skin's
/// modes are in this proportion, with `m` lines across it that do not move.
const ZEROS: [(u8, f32); 72] = [
    (0, 2.405),
    (1, 3.832),
    (2, 5.136),
    (0, 5.520),
    (3, 6.380),
    (1, 7.016),
    (4, 7.588),
    (2, 8.417),
    (0, 8.654),
    (5, 8.771),
    (3, 9.761),
    (6, 9.936),
    (1, 10.173),
    (4, 11.065),
    (7, 11.086),
    (2, 11.620),
    (0, 11.792),
    (8, 12.225),
    (5, 12.339),
    (3, 13.015),
    (1, 13.324),
    (9, 13.354),
    (6, 13.589),
    (4, 14.373),
    (10, 14.476),
    (2, 14.796),
    (7, 14.821),
    (0, 14.931),
    (11, 15.590),
    (5, 15.700),
    (8, 16.038),
    (3, 16.223),
    (1, 16.471),
    (12, 16.698),
    (6, 17.004),
    (9, 17.241),
    (4, 17.616),
    (13, 17.801),
    (2, 17.960),
    (0, 18.071),
    (7, 18.288),
    (10, 18.433),
    (14, 18.900),
    (5, 18.980),
    (3, 19.409),
    (8, 19.555),
    (1, 19.616),
    (11, 19.616),
    (15, 19.994),
    (6, 20.321),
    (12, 20.790),
    (9, 20.807),
    (4, 20.827),
    (16, 21.085),
    (2, 21.117),
    (0, 21.212),
    (7, 21.642),
    (13, 21.956),
    (10, 22.047),
    (17, 22.172),
    (5, 22.218),
    (3, 22.583),
    (1, 22.760),
    (8, 22.945),
    (14, 23.116),
    (18, 23.257),
    (11, 23.276),
    (6, 23.586),
    (4, 24.019),
    (9, 24.234),
    (15, 24.269),
    (2, 24.270),
];

/// `J_m(x)`, near enough: the integral that defines it, at twenty points.
fn bessel(m: u8, x: f32) -> f32 {
    const N: usize = 20;
    let mut sum = 0.0;
    for i in 0..N {
        let t = (i as f32 + 0.5) / (2 * N) as f32; // half a turn, in turns
        sum += sine(m as f32 * t - x * sine(t) / std::f32::consts::TAU + 0.25);
    }
    sum / N as f32
}

/// Every mode of one object, ringing.
#[derive(Clone, Copy)]
pub struct Ring {
    n: usize,
    /// Groups that still have something in them.
    awake: usize,
    re: [Row; GROUPS],
    im: [Row; GROUPS],
    /// A sample's turn, and a tick's, with what is lost on the way.
    cos: [Row; GROUPS],
    sin: [Row; GROUPS],
    far_cos: [Row; GROUPS],
    far_sin: [Row; GROUPS],
    /// Turns a sample, and how much is left after one.
    inc: [Row; GROUPS],
    fall: [Row; GROUPS],
    /// What the stick adds to the ringing while it is still there, and the
    /// step that the last hit would leave if it were cut off.
    thuds: [Thud; 2],
    /// The bloom of each group: a level, and what is left of its slow start.
    bloom: [f32; GROUPS],
    late: [f32; GROUPS],
    late_k: [f32; GROUPS],
    heat: f32,
    heat_k: f32,
    ticks: u8,
    /// The loudest mode of each group, as of the last time it was looked at.
    loud: [f32; GROUPS],
    /// How far over its pitch it is stretched.
    bend: f32,
    bend_k: f32,
    rate: f32,
}

impl Ring {
    const OFF: Ring = Ring {
        n: 0,
        awake: 0,
        re: [[0.0; LANES]; GROUPS],
        im: [[0.0; LANES]; GROUPS],
        cos: [[0.0; LANES]; GROUPS],
        sin: [[0.0; LANES]; GROUPS],
        far_cos: [[0.0; LANES]; GROUPS],
        far_sin: [[0.0; LANES]; GROUPS],
        inc: [[0.0; LANES]; GROUPS],
        fall: [[0.0; LANES]; GROUPS],
        thuds: [Thud::OFF; 2],
        bloom: [0.0; GROUPS],
        late: [0.0; GROUPS],
        late_k: [0.0; GROUPS],
        heat: 0.0,
        heat_k: 0.0,
        ticks: 0,
        loud: [1.0; GROUPS],
        bend: 0.0,
        bend_k: 0.0,
        rate: 1.0,
    };

    fn strike(&mut self, s: &Spec, t: &Touch, sr: f32, rng: &mut Rng) {
        // Where they are, how loud each is against its neighbours, and how long
        // it rings against them. Written over in place, then spread into lanes.
        let mut hz = [0.0f32; MOST];
        let mut gain = [1.0f32; MOST];
        let mut long = [1.0f32; MOST];
        // Whether the level is the mode's own, rather than its share of an
        // octave.
        let mut own = 0;
        let mut n = 0;
        let top = (sr * 0.46).min(19_000.0);
        let mut put = |f: f32, g: f32, l: f32, n: &mut usize| {
            if *n < s.modes.min(MOST) && f < top {
                (hz[*n], gain[*n], long[*n]) = (f, g, l);
                *n += 1;
            }
        };
        // The object's own dice, the same for every hit of it.
        let mut cast = Rng::new(s.seed);
        match s.shape {
            Shape::Skin { air, pairs } => {
                let first = ZEROS[0].1;
                // Air is mass on a skin, and the lower the mode the more of it.
                let load = |z: f32| z / (1.0 + air * first / z).sqrt();
                let edge = s.strike.clamp(0.0, 0.97);
                for (i, &(m, z)) in ZEROS.iter().enumerate() {
                    let f = s.hz * t.tune * load(z) / load(first);
                    // A mode answers as much as the skin moves where it is hit;
                    // a stick is as wide as a thumb, so no node is quite dead.
                    let here = bessel(m, z * edge).abs() * if m == 0 { 1.0 } else { 1.4 };
                    let g = here + 0.05;
                    if m == 0 {
                        put(f, g, 1.0, &mut n);
                        // The other skin moves with this one where it has to
                        // squeeze the air between them.
                        if i < 9 && s.under.1 > 0.0 {
                            put(f * s.under.0, g * s.under.1, 1.15, &mut n);
                        }
                    } else {
                        let apart = pairs * (0.4 + 0.6 * cast.unit());
                        put(f * (1.0 - apart), g * 0.75, 1.0, &mut n);
                        put(f * (1.0 + apart), g * 0.6, 0.93, &mut n);
                    }
                }
            }
            Shape::Plate { low, high, lean } => {
                let want = s.modes.min(MOST);
                let (a, b) = (low.powf(lean), high.powf(lean));
                for i in 0..want {
                    // Evenly, then shaken: modes of a real plate keep a little
                    // out of each other's way, but no more than that.
                    let at = (i as f32 + 0.5 + 0.9 * cast.white() * 0.5) / want as f32;
                    let f = (a + (b - a) * at).powf(1.0 / lean) * t.tune;
                    put(f, 1.0, 1.0, &mut n);
                }
            }
            Shape::Bar { modes, low, high } => {
                for &(ratio, db, l) in modes {
                    put(s.hz * ratio * t.tune, crate::db2lin(db), l, &mut n);
                }
                own = n;
                let want = s.modes.saturating_sub(n);
                for i in 0..want {
                    let at = (i as f32 + 0.5 + 0.45 * cast.white()) / want as f32;
                    put(low * (high / low).powf(at) * t.tune, 1.0, 1.0, &mut n);
                }
            }
        }
        self.n = n;
        if n == 0 {
            return;
        }

        // The contact. A pole's answer at each pitch is worked out exactly, so
        // that a full hit leaves what the spec says it does.
        let v = t.velocity.clamp(0.02, 1.0);
        let pole = |hz: f32| (-std::f32::consts::TAU * hz.min(0.4 * sr) / sr).exp();
        let full = pole(s.contact.0);
        let now = pole(s.contact.0 * v.powf(s.contact.1));
        // Two of them in a row: one's power, which is the two's amplitude.
        let heard =
            |p: f32, w: f32| (1.0 - p) * (1.0 - p) / (1.0 - 2.0 * p * sine(w + 0.25) + p * p);
        let mut thud = Thud {
            k: now,
            left: (10.0 / (1.0 - now)).min(0.1 * sr) as u32 + 1,
            ..Thud::OFF
        };
        let stretched = 1.0 + s.bend.0 * v * v;

        let spun = !matches!(s.shape, Shape::Skin { .. });
        // Dice of its own, so that turning one number does not throw the rest.
        let mut dies = Rng::new(s.seed ^ 0x5eed);
        let (mut from, mut to) = (own, own);
        for i in 0..n {
            let w = hz[i] / sr;
            let o = octave(hz[i]);
            // How many share its octave.
            let of = if i < own {
                1.0
            } else {
                while hz[from] * std::f32::consts::SQRT_2 < hz[i] {
                    from += 1;
                }
                while to < n && hz[to] < hz[i] * std::f32::consts::SQRT_2 {
                    to += 1;
                }
                (to.max(i + 1) - from.min(i)) as f32
            };
            let luck = s.uneven.0 * (cast.white() + cast.white())
                + s.uneven.1 * (rng.white() + rng.white());
            let db = s.ring.at(o) + t.weigh(&s.soft, o) + luck;
            let boost = (1.0 / heard(full, w)).min(6.0);
            let a = crate::db2lin(db) * gain[i] * (2.0 / of).sqrt() * boost;
            let turn = if spun { rng.unit() } else { 0.0 };
            let (g, l) = (i / LANES, i % LANES);
            self.inc[g][l] = w;
            let last = s.secs.at(o) * long[i] * t.decay;
            let last = last * 2f32.powf(s.ragged * (dies.white() + dies.white()));
            let k = fall(last.min(14.0), sr);
            self.fall[g][l] = k;
            let begins = [a * sine(turn + 0.25), a * sine(turn)];
            (self.re[g][l], self.im[g][l]) = thud.shape(l * 2 / LANES, begins, (w * stretched, k));
        }
        self.thuds[0] = thud;
        self.awake = n.div_ceil(LANES);

        // The bloom, as noise: how much each needs a sample to come to what the
        // spec says by the time it has opened.
        if s.bloom.0.iter().any(|b| *b > -100.0) {
            self.heat = 1.0;
            let die = (s.open.2 * t.decay.sqrt()).max(0.005);
            let tick = sr / TICK as f32;
            self.heat_k = (-1.0 / (die * tick)).exp();
            for g in 0..self.awake {
                let mid = self.inc[g][LANES / 2].max(1e-5) * sr;
                let o = octave(mid);
                let up = s.open.0 * (s.open.1 / s.open.0).powf((o - 3.0) / 4.0) * v.powf(-0.35);
                let up = up.clamp(0.001, die * 0.9);
                // Under an octave of modes to a group at the bottom.
                let (under, over) = (mid * 0.707, mid * 1.414);
                let many = hz[..n].iter().filter(|h| **h > under && **h < over);
                let many = many.count().max(1) as f32;
                let db = s.bloom.at(o) + t.weigh(&s.soft, o);
                let kicks = (die / 2.0 - 2.0 * die * up / (die + up) + up / 2.0) * tick;
                // White noise has a third of its peak's power.
                self.bloom[g] = crate::db2lin(db) * (2.0 / many * 3.0 / kicks).sqrt();
                self.late[g] = 1.0;
                self.late_k[g] = (-1.0 / (up * tick)).exp();
            }
        }
        if s.bend.0 > 0.0 {
            self.bend = s.bend.0 * v * v;
            self.bend_k = (-2.0 / (s.bend.1 * sr / TICK as f32)).exp();
        }
        self.tune();
    }

    fn tune(&mut self) {
        let rate = self.rate * (1.0 + self.bend);
        for g in 0..self.awake {
            for l in 0..LANES {
                let w = self.inc[g][l] * rate;
                let w = if w < 0.48 { w } else { 0.48 };
                let (k, far) = (self.fall[g][l], w * TICK as f32);
                let k4 = k * k * k * k;
                let k16 = k4 * k4 * k4 * k4;
                self.cos[g][l] = sine(w + 0.25) * k;
                self.sin[g][l] = sine(w) * k;
                self.far_cos[g][l] = sine(far + 0.25) * k16;
                self.far_sin[g][l] = sine(far) * k16;
            }
        }
    }

    /// Once a tick: follow the pitch, and let go of what has faded.
    fn tick(&mut self, rate: f32) {
        // Every eighth is often enough to see what has faded: nothing falls in
        // that time from here to where numbers are slow.
        if self.ticks.is_multiple_of(8) {
            let done = self.thuds[0].left == 0 && self.heat == 0.0;
            for g in 0..self.awake {
                let mut most = [0.0f32; LANES];
                for row in [&mut self.re[g], &mut self.im[g]] {
                    for (most, x) in most.iter_mut().zip(row) {
                        let size = x.abs();
                        *x = if size < 1e-15 { 0.0 } else { *x };
                        *most = if size > *most { size } else { *most };
                    }
                }
                let most = most.into_iter().fold(0.0, f32::max);
                self.loud[g] = if done && most < 0.2 * SILENCE {
                    0.0
                } else {
                    most
                };
            }
            // The high ones go first, and take the cost with them.
            while self.awake > 0 && self.loud[self.awake - 1] == 0.0 {
                self.awake -= 1;
            }
        }
        self.ticks = self.ticks.wrapping_add(1);
        // Every other one is often enough to follow the pitch.
        if self.awake > 0 && (self.bend != 0.0 || rate != self.rate) && self.ticks.is_multiple_of(2)
        {
            self.rate = rate;
            self.bend *= self.bend_k;
            if self.bend < 1e-4 {
                self.bend = 0.0;
            }
            self.tune();
        }
    }

    fn left(&self) -> f32 {
        if self.thuds[0].left > 0 || self.heat > 0.0 {
            return 1.0;
        }
        self.loud[..self.awake].iter().fold(0.0, |m, l| m.max(*l))
    }

    /// The next tick, half the modes to either side.
    fn sound(&mut self, dice: &mut [u32; LANES]) -> [Tick; 2] {
        if self.awake == 0 {
            return [[0.0; TICK]; 2];
        }
        if self.heat > 0.0 {
            self.warm(dice);
        }
        let mut sum = [[0.0f32; LANES]; TICK];
        for g in (0..self.awake).filter(|g| self.loud[*g] > 0.0) {
            ringing(
                (&mut self.re[g], &mut self.im[g]),
                (&self.cos[g], &self.sin[g], &self.fall[g]),
                (&self.far_cos[g], &self.far_sin[g]),
                &mut sum,
            );
        }
        let half = |row: &[f32]| {
            let x: [f32; 4] = std::array::from_fn(|i| row[i] + row[i + 4]);
            (x[0] + x[2]) + (x[1] + x[3])
        };
        let mut out = [
            std::array::from_fn(|i| half(&sum[i][..LANES / 2])),
            std::array::from_fn(|i| half(&sum[i][LANES / 2..])),
        ];
        for thud in self.thuds.iter_mut().filter(|t| t.left > 0) {
            thud.add(&mut out);
        }
        out
    }

    /// The bloom: a little more into every mode, at random. Into the half of it
    /// that is not heard at that moment, so it comes in as a change of slope
    /// and never as a step.
    fn warm(&mut self, dice: &mut [u32; LANES]) {
        // One throw for all of them, each group reading it from another place.
        let mut thrown = [0.0f32; 2 * LANES];
        for l in 0..LANES {
            let mut d = dice[l];
            d ^= d << 13;
            d ^= d >> 17;
            d ^= d << 5;
            dice[l] = d;
            thrown[l] = d as i32 as f32 * (1.0 / 2_147_483_648.0);
            thrown[l + LANES] = thrown[l];
        }
        for g in 0..self.awake {
            let warm = self.bloom[g] * (self.heat - self.late[g]).max(0.0);
            self.late[g] = (self.late[g] * self.late_k[g] - 1e-9).max(0.0);
            let thrown = &thrown[g % LANES..][..LANES];
            for (re, x) in self.re[g].iter_mut().zip(thrown) {
                *re += x * warm;
            }
        }
        self.heat *= self.heat_k;
        if self.heat < 3e-3 {
            self.heat = 0.0;
        }
    }

    /// Whether the two are the same object, tuned the same.
    fn same(&self, other: &Ring) -> bool {
        self.n == other.n && self.n > 0 && self.inc == other.inc
    }

    /// What was ringing `back` samples before the end of the last tick.
    fn rewind(&mut self, back: usize) {
        for g in 0..self.awake {
            let (mut re, mut im) = (self.re[g], self.im[g]);
            for _ in 0..back {
                for l in 0..LANES {
                    // The same turn the other way, and what it lost given back.
                    // A place with no mode in it has nothing to give back.
                    let k = match self.fall[g][l] {
                        0.0 => 0.0,
                        fall => 1.0 / (fall * fall),
                    };
                    let (c, s) = (self.cos[g][l] * k, self.sin[g][l] * k);
                    (re[l], im[l]) = (re[l] * c + im[l] * s, im[l] * c - re[l] * s);
                }
            }
            (self.re[g], self.im[g]) = (re, im);
        }
        for t in self.thuds.iter_mut().filter(|t| t.left > 0) {
            t.n -= back as f32;
            t.gain /= t.k.powi(back as i32);
        }
    }

    /// What is heard of it at this very moment, to either side: the modes, and
    /// the rest.
    fn now(&self) -> [[f32; 2]; 2] {
        let mut modes = [0.0; 2];
        for row in &self.im[..self.awake] {
            for (side, half) in modes.iter_mut().zip(row.chunks(LANES / 2)) {
                *side += half.iter().sum::<f32>();
            }
        }
        let thuds = self.thuds.iter().filter(|t| t.left > 0);
        let rest = thuds.fold([0.0; 2], |sum: [f32; 2], t| {
            std::array::from_fn(|i| sum[i] + t.gain * (t.at[i][0] + t.at[i][1] * t.n))
        });
        [modes, rest]
    }
}

/// **The contact**, as what it adds to the sound.
///
/// A stick pushes for a while, and a mode takes from that what there is of its
/// own pitch in it. Worked out sample by sample that is the dearest thing a
/// voice can do; but a push through two poles has an answer in closed form. It
/// is the mode ringing as it will once the stick has left, from the first
/// sample on, less `k^n (a + bn)`: the same `k` for every mode, so that all of
/// them together are two numbers.
#[derive(Clone, Copy)]
struct Thud {
    k: f32,
    /// `k` to the number of samples so far, and that number.
    gain: f32,
    n: f32,
    /// `a` and `b`, to either side.
    at: [[f32; 2]; 2],
    /// Samples until it is over.
    left: u32,
}

impl Thud {
    const OFF: Thud = Thud {
        k: 0.0,
        gain: 1.0,
        n: 0.0,
        at: [[0.0; 2]; 2],
        left: 0,
    };

    /// Where a mode starts that the contact would leave at `begins`, given its
    /// turns a sample and what is left of it after one; and take the contact's
    /// part in it into account.
    fn shape(&mut self, side: usize, begins: [f32; 2], (w, fall): (f32, f32)) -> (f32, f32) {
        // With z the mode's turn: 1 - k/z, and one over its square.
        let k = self.k / fall;
        let (x, y) = (1.0 - k * sine(w + 0.25), k * sine(w));
        let (re, im) = (x * x - y * y, 2.0 * x * y);
        let size = (1.0 - self.k) * (1.0 - self.k) / (re * re + im * im).max(1e-12);
        let (re, im) = (
            size * (begins[0] * re + begins[1] * im),
            size * (begins[1] * re - begins[0] * im),
        );
        self.at[side][0] -= im;
        self.at[side][1] -= re * y + im * x;
        (re, im)
    }

    fn add(&mut self, out: &mut [Tick; 2]) {
        for i in 0..TICK {
            for (out, [a, b]) in out.iter_mut().zip(self.at) {
                out[i] += self.gain * (a + b * self.n);
            }
            self.gain *= self.k;
            self.n += 1.0;
        }
        self.left = self.left.saturating_sub(TICK as u32);
    }
}

/// A tick of sixteen modes left to themselves, added to `sum`.
///
/// What is heard of a mode obeys `next = 2·cos·now - fall²·before`, which is
/// half the work of turning it, so that is how the tick is filled in; but the
/// mode itself is turned the whole tick at once from where it was, so nothing
/// the short way loses is carried on into the next.
#[inline]
fn ringing(
    (re, im): (&mut Row, &mut Row),
    (cos, sin, fall): (&Row, &Row, &Row),
    (far_cos, far_sin): (&Row, &Row),
    sum: &mut [Row; TICK],
) {
    let mut now = *im;
    let (mut next, mut k, mut q) = ([0.0f32; LANES], [0.0f32; LANES], [0.0f32; LANES]);
    for l in 0..LANES {
        next[l] = re[l] * sin[l] + im[l] * cos[l];
        k[l] = cos[l] + cos[l];
        q[l] = fall[l] * fall[l];
        (re[l], im[l]) = (
            re[l] * far_cos[l] - im[l] * far_sin[l],
            re[l] * far_sin[l] + im[l] * far_cos[l],
        );
    }
    for sum in sum {
        for l in 0..LANES {
            sum[l] += now[l];
            let after = k[l] * next[l] - q[l] * now[l];
            now[l] = next[l];
            next[l] = after;
        }
    }
}

// ---------------------------------------------------------------------------

/// **Eight bands of noise**, each its own noise so that where two overlap they
/// add up instead of cancelling.
#[derive(Clone, Copy)]
pub struct Wash {
    on: bool,
    dice: [u32; 8],
    /// Two equal filters in a row: the last two samples before them, between
    /// them and after them.
    held: [[Eight; 2]; 3],
    /// How much of its last two each adds to the next.
    back: [Eight; 2],
    unit: Eight,
    body: Eight,
    body_k: Eight,
    tail: Eight,
    tail_k: Eight,
    /// What is still to come up, and how fast.
    shut: f32,
    shut_k: f32,
    level: Eight,
}

impl Wash {
    pub const OFF: Wash = Wash {
        on: false,
        dice: [1; 8],
        held: [[[0.0; 8]; 2]; 3],
        back: [[0.0; 8]; 2],
        unit: [0.0; 8],
        body: [0.0; 8],
        body_k: [0.0; 8],
        tail: [0.0; 8],
        tail_k: [0.0; 8],
        shut: 0.0,
        shut_k: 0.0,
        level: [0.0; 8],
    };

    /// `tune` moves the bands, by less than it moves the modes: a bigger drum's
    /// noise is not that much lower.
    fn strike(&mut self, n: &Noise, soft: &Curve, t: &Touch, tune: f32, sr: f32, rng: &mut Rng) {
        let tick = sr / TICK as f32;
        for l in 0..8 {
            let hz = (BANDS[l] * tune).min(0.45 * sr);
            let db = n.level[l] + t.weigh(soft, octave(hz));
            // Where a band narrower than the gap to the next would leave a
            // hole, and a wider one a hump.
            let q = 0.9f32;
            let g = (std::f32::consts::PI * hz / sr).tan();
            let (k, over) = (g / q, 1.0 / (1.0 + g * (g + 1.0 / q)));
            self.back[0][l] = 2.0 * (1.0 - g * g) * over;
            self.back[1][l] = (k - 1.0 - g * g) * over;
            // Both filters' own gain, and that the dice are whole numbers.
            self.unit[l] = (k * over) * (k * over) / 2_147_483_648.0;
            // What two such filters let through of white noise, whose power is
            // a third and spread up to Nyquist.
            let wide = (std::f32::consts::FRAC_PI_4 * hz / q).min(0.5 * sr);
            let gain = if db < -100.0 {
                0.0
            } else {
                crate::db2lin(db) * (3.0 * 0.5 * sr / wide).sqrt()
            };
            let secs = n.secs[l] * t.decay;
            self.body[l] = gain * (1.0 - n.tail.1);
            self.tail[l] = gain * n.tail.1;
            self.body_k[l] = fall(secs, tick);
            self.tail_k[l] = fall(secs * n.tail.0, tick);
            self.dice[l] = rng.draw() | 1;
        }
        self.on = self.body.iter().any(|b| *b > 0.0);
        self.shut = if n.rise > 0.0 { 1.0 } else { 0.0 };
        self.shut_k = (-1.0 / (n.rise.max(1e-4) * tick)).exp();
        self.level = std::array::from_fn(|l| (self.body[l] + self.tail[l]) * (1.0 - self.shut));
    }

    /// One that never fades, for something else to turn up and down.
    pub fn steady(n: &Noise, sr: f32, rng: &mut Rng) -> Wash {
        let mut w = Wash::OFF;
        w.strike(n, &Curve::flat(0.0), &Touch::FULL, 1.0, sr, rng);
        (w.body_k, w.tail_k) = ([1.0; 8], [1.0; 8]);
        w
    }
    pub fn on(&self) -> bool {
        self.on
    }

    fn left(&self) -> f32 {
        if !self.on {
            return 0.0;
        }
        let most = |x: &Eight| x.iter().fold(0.0f32, |m, v| m.max(*v));
        // The gain stands for noise spread far wider than the band.
        0.2 * (most(&self.body) + most(&self.tail))
    }

    /// Add the next tick to `out`, thrown about by `shake`.
    pub fn add(&mut self, out: &mut Tick, shake: Option<&Tick>) {
        if !self.on {
            return;
        }
        if self.left() < SILENCE * 0.5 {
            *self = Wash::OFF;
            return;
        }
        self.shut = (self.shut * self.shut_k - 1e-9).max(0.0);
        let open = 1.0 - self.shut;
        let mut step = [0.0f32; 8];
        for l in 0..8 {
            // One band dies long before another, and is let go of by itself.
            let (body, tail) = (self.body[l] * self.body_k[l], self.tail[l] * self.tail_k[l]);
            self.body[l] = if body > 1e-9 { body } else { 0.0 };
            self.tail[l] = if tail > 1e-9 { tail } else { 0.0 };
            let to = (self.body[l] + self.tail[l]) * open;
            step[l] = (to - self.level[l]) * (1.0 / TICK as f32);
        }
        for h in self.held.iter_mut().flatten().flatten() {
            *h = if h.abs() < 1e-15 { 0.0 } else { *h };
        }
        let (mut level, mut dice) = (self.level, self.dice);
        let [[mut x1, mut x2], [mut y1, mut y2], [mut z1, mut z2]] = self.held;
        let ([one, two], unit) = (&self.back, &self.unit);
        for (i, o) in out.iter_mut().enumerate() {
            let (mut x, mut y, mut z) = ([0.0f32; 8], [0.0f32; 8], [0.0f32; 8]);
            for l in 0..8 {
                let mut d = dice[l];
                d ^= d << 13;
                d ^= d >> 17;
                d ^= d << 5;
                dice[l] = d;
                x[l] = d as i32 as f32 * unit[l] * level[l];
                level[l] += step[l];
                y[l] = (x[l] - x2[l]) + (one[l] * y1[l] + two[l] * y2[l]);
                z[l] = (y[l] - y2[l]) + (one[l] * z1[l] + two[l] * z2[l]);
            }
            (x2, x1, y2, y1, z2, z1) = (x1, x, y1, y, z1, z);
            let sum = (z[0] + z[2] + z[4] + z[6]) + (z[1] + z[3] + z[5] + z[7]);
            *o += sum * shake.map_or(1.0, |s| s[i]);
        }
        (self.level, self.dice) = (level, dice);
        self.held = [[x1, x2], [y1, y2], [z1, z2]];
    }
}

// ---------------------------------------------------------------------------

/// **One hit on one object**, sounding.
#[derive(Clone, Copy)]
pub struct Struck {
    pub active: bool,
    pub slot: u8,
    pub note: u8,
    pub born: u32,
    /// This note's own tuning (a per-note bend), as a ratio.
    pub tuning: f32,
    sr: f32,
    age: usize,
    ring: Ring,
    slap: Wash,
    wires: Wash,
    chatter: f32,
    /// How far the head is swinging, followed.
    swing: f32,
    wide: f32,
    keep: f32,
    dice: [u32; LANES],
    drive: f32,
    makeup: f32,
    last: [f32; 2],
    /// The tick being handed out: the modes to either side, and the noise.
    ready: [Tick; 3],
    pub level: f32,
    pub pan: f32,
    heard: [f32; 2],
    /// The gains to the left, to the right, and to the microphones: where the
    /// last tick left them, and where this one is taking them.
    out: [f32; 3],
    to: [f32; 3],
    fade: f32,
    fade_step: f32,
}

impl Struck {
    pub const OFF: Struck = Struck {
        active: false,
        slot: 0,
        note: 0,
        born: 0,
        tuning: 1.0,
        sr: 48_000.0,
        age: 0,
        ring: Ring::OFF,
        slap: Wash::OFF,
        wires: Wash::OFF,
        chatter: 0.0,
        swing: 0.0,
        wide: 0.0,
        keep: 0.0,
        dice: [1; LANES],
        drive: 0.0,
        makeup: 1.0,
        last: [0.0; 2],
        ready: [[0.0; TICK]; 3],
        level: 1.0,
        pan: 0.0,
        heard: [0.0; 2],
        out: [0.0; 3],
        to: [0.0; 3],
        fade: 1.0,
        fade_step: 0.0,
    };

    /// Hit it. Writes over whatever this was.
    pub fn strike(&mut self, s: &Spec, t: &Touch, sr: f32, seed: u32) {
        *self = Struck::OFF;
        self.active = true;
        self.sr = sr;
        let mut rng = Rng::new(seed);
        self.ring.strike(s, t, sr, &mut rng);
        let lean = t.tune.powf(0.4);
        self.slap.strike(&s.slap, &s.soft, t, lean, sr, &mut rng);
        self.wires.strike(&s.wires, &s.soft, t, lean, sr, &mut rng);
        (self.chatter, self.wide, self.keep) = (s.chatter, s.wide, s.keep);
        self.dice = std::array::from_fn(|_| rng.draw() | 1);
    }

    /// The same object was still ringing: go on from there. `false` if it is
    /// not the same object, and the old one has to be faded instead.
    pub fn take_over(&mut self, old: &mut Struck) -> bool {
        if !old.ring.same(&self.ring) || old.fading() || self.level <= 0.0 {
            return false;
        }
        let at = old.age % TICK;
        let mut ring = old.ring;
        if at > 0 {
            ring.rewind(TICK - at);
        }
        let gain = old.level / self.level;
        // What the stick takes out of the ringing it lands on, and what was left
        // of the last contact, are let go over two milliseconds.
        let [modes, rest] = ring.now();
        let cut = |i: usize| [gain * (modes[i] * (1.0 - self.keep) + rest[i]), 0.0];
        self.ring.thuds[1] = Thud {
            k: (-1.0 / (0.002 * self.sr)).exp(),
            at: [cut(0), cut(1)],
            left: (0.02 * self.sr) as u32,
            ..Thud::OFF
        };
        let gain = self.keep * gain;
        for g in 0..ring.awake {
            for l in 0..LANES {
                self.ring.re[g][l] += ring.re[g][l] * gain;
                self.ring.im[g][l] += ring.im[g][l] * gain;
            }
        }
        // Both blooms die at one rate, so they too just add up.
        let mid = ring.awake / 2;
        if ring.heat > 0.0 && self.ring.bloom[mid] > 0.0 {
            let share = gain * ring.bloom[mid] / self.ring.bloom[mid];
            self.ring.heat += ring.heat * share;
            for (late, was) in self.ring.late.iter_mut().zip(&ring.late) {
                *late += was * share;
            }
        }
        self.ring.awake = self.ring.awake.max(ring.awake);
        self.ring.loud = [1.0; GROUPS];
        self.ring.ticks = 1;
        old.ring = Ring::OFF;
        old.ready[0] = [0.0; TICK];
        old.ready[1] = [0.0; TICK];
        true
    }

    /// Distort, as [`Voice::distort`](super::voice::Voice::distort): what comes
    /// in at `into` times its level is brought to about 1.
    pub fn distort(&mut self, amount: f32, into: f32) {
        self.makeup = into;
        if amount > 0.01 {
            let drive = 10f32.powf(amount * 1.9) - 0.4;
            self.drive = drive * into;
            self.makeup = 1.0 / soft(drive, drive);
        }
    }

    /// Stop within `secs`, without a click.
    pub fn choke(&mut self, secs: f32) {
        let step = 1.0 / (secs * self.sr).max(1.0);
        self.fade_step = self.fade_step.max(step);
    }
    pub fn fading(&self) -> bool {
        self.fade_step > 0.0
    }
    /// Roughly how loud it still is, for choosing which to give up.
    pub fn loudness(&self) -> f32 {
        self.left() * self.level * self.fade
    }
    pub fn last_out(&self) -> [f32; 2] {
        self.heard
    }
    fn left(&self) -> f32 {
        let noise = self.slap.left().max(self.wires.left());
        self.ring.left().max(noise)
    }

    fn tick(&mut self, live: Live) {
        self.ring.tick(live.bend * self.tuning);
        let loud = self.level * live.gain;
        let [left, right] = super::place(self.pan + live.pan);
        let to = [loud * left, loud * right, loud];
        self.out = if self.age == 0 { to } else { self.to };
        self.to = to;
        let floor = SILENCE / (self.drive * self.makeup).max(self.makeup).max(1.0);
        if self.left() <= floor {
            self.choke(0.002);
        }
        self.sound();
    }

    fn sound(&mut self) {
        let [a, b] = self.ring.sound(&mut self.dice);
        let mut noise = [0.0f32; TICK];
        self.slap.add(&mut noise, None);
        if self.wires.on {
            // The wires lie against the lower head, and leave it once in every
            // swing: what they hiss is cut up at the drum's own pitch.
            let mut shake = [1.0f32; TICK];
            let sink = fall(0.25, self.sr);
            for i in 0..TICK {
                let x = a[i] + b[i];
                self.swing = x.abs().max(self.swing * sink);
                shake[i] += self.chatter * x / (self.swing + 1e-4);
            }
            self.wires.add(&mut noise, Some(&shake));
        }
        self.ready = [a, b, noise];
    }

    /// Add this hit to `out`, and one channel of it, wherever it is panned, to
    /// `send`.
    pub fn add(&mut self, out: [&mut [f32]; 2], send: &mut [f32], live: Live) {
        let [l, r] = out;
        let mut done = 0;
        let (near, far) = (1.0 + self.wide, 1.0 - self.wide);
        while done < l.len() && self.active {
            let from = self.age % TICK;
            if from == 0 {
                self.tick(live);
            }
            let n = (TICK - from).min(l.len() - done);
            let step: [f32; 3] = std::array::from_fn(|i| (self.to[i] - self.out[i]) / TICK as f32);
            for i in 0..n {
                let k = from + i;
                let [a, b, noise] = [0, 1, 2].map(|p| self.ready[p][k]);
                // The two halves of the modes, leaning either way.
                let mut x = [a * near + b * far, a * far + b * near];
                x = x.map(|x| x + noise);
                if self.drive == 0.0 {
                    x = x.map(|x| x * self.makeup);
                } else {
                    for (x, last) in x.iter_mut().zip(&mut self.last) {
                        let now = *x * self.drive;
                        *x = soft(*last, now) * self.makeup;
                        *last = now;
                    }
                }
                let fade = self.fade;
                if self.fade_step > 0.0 {
                    self.fade = (self.fade - self.fade_step).max(0.0);
                }
                let gain = |i: usize| (self.out[i] + step[i] * k as f32) * fade;
                self.heard = [x[0] * gain(0), x[1] * gain(1)];
                l[done + i] += self.heard[0];
                r[done + i] += self.heard[1];
                send[done + i] += (x[0] + x[1]) * 0.5 * gain(2);
            }
            self.age += n;
            done += n;
            self.active = self.fade > 0.0;
        }
    }
}
