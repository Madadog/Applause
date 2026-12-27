//! **People**: one voice of somebody who could be real, or a whole choir of
//! them, made from nothing but arithmetic.
//!
//! The machines beside this are what there was. This is what is known by now
//! about how people do it, as far as it can be worked out while they sing: no
//! recordings, no network, nothing to open first.
//!
//! | | |
//! |---|---|
//! | [`folds`] | what the folds of the voice do to the air, from pressed to breathed |
//! | [`tract`] | four throats at once: resonances, nose, hollows, hisses |
//! | [`flesh`] | a mouth as it stands in a book becomes somebody's own |
//! | [`person`] | who that is |
//! | [`tune`] | how they get to a note, and what a corrector makes of it |
//! | [`scale`] | which notes there are in a key |
//! | [`bands`] | the vocoder: what they say, said by a synthesiser |
//! | [`up`] | for soundcards that are faster than anybody can hear |
//! | [`way`] | the settings |
//!
//! # A section is one voice
//!
//! The instrument gives a note to one [`People`], however many sing it. All of
//! them are somebody: their own throat, folds, vibrato, seat and lateness
//! ([`crowd`](crate::crowd)). What they share is the line, and where in it they
//! are. That is kept for a quarter of a second, and each reads it as late as
//! they are: so one who is late is late with everything, the consonant and the
//! slide as well as the beginning.

pub mod bands;
pub mod flesh;
pub mod folds;
pub mod person;
pub mod scale;
pub mod tract;
pub mod tune;
pub mod up;
pub mod way;

use applause_speech::Body;

use super::mouth::Frame;
use crate::crowd::{Apart, Crowd, Moment, Seats};
use crate::parts::wide::{on_path, Eight, EightWhole, Path};
use bands::Bands;
use folds::Folds;
use person::Person;
use tract::{Four, Tract, LANES, PIECE};
use tune::Tune;
use up::Twice;
use way::{Part, Way};

/// The most that sing one note.
pub const MOST: usize = 24;
const GROUPS: usize = MOST / LANES;
/// How long a moment is.
const TICK: f32 = 0.0025;
/// The most samples of one.
pub const LONGEST: usize = 160;
/// How many moments are remembered: nobody is later than that.
const KEPT: usize = 100;

/// One moment of the line, before anybody sings it.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub frame: Frame,
    pub sings: bool,
    /// Semitones: the note that is played, and which it is since the beginning;
    /// the pitch the speaker is at home at; what bends everybody alike.
    pub note: f32,
    pub of: u32,
    pub speaks: f32,
    pub bend: f32,
    /// The note after it, and the seconds until then.
    pub next: Option<f32>,
    pub left: f32,
    /// Vibrato: semitones, turns a second, seconds before it comes, and
    /// semitones of it that are there at once.
    pub vibrato: f32,
    pub rate: f32,
    pub wait: f32,
    pub wheel: f32,
    /// Semitones a first note is come at from.
    pub scoop: f32,
    /// How hard it is sung, and how loud it is just now.
    pub gain: f32,
    pub loud: f32,
    /// How far the folds are on their way apart, and what that does to the
    /// pitch.
    pub soft: f32,
    pub dip: f32,
    /// Seconds until a silence.
    pub last: f32,
    /// How much air is being drawn in, 0 to 1.
    pub inhales: f32,
}

impl Pose {
    pub const REST: Pose = Pose {
        frame: Frame::REST,
        sings: true,
        note: 60.0,
        of: 0,
        speaks: 45.0,
        bend: 0.0,
        next: None,
        left: f32::INFINITY,
        vibrato: 0.0,
        rate: 5.5,
        wait: 0.3,
        wheel: 0.0,
        scoop: 0.0,
        gain: 0.8,
        loud: 0.0,
        soft: 0.0,
        dip: 0.0,
        last: f32::INFINITY,
        inhales: 0.0,
    };
}

/// What goes into four throats.
#[derive(Clone, Copy, Debug, Default)]
struct Source {
    /// Where each is in its cycle, how long that one is and how loud, and
    /// whether it is the second of two.
    phase: Four,
    long: Four,
    loud: Four,
    odd: [bool; LANES],
    /// Cycles a sample, the shape, the gains of the voice, its breath and the
    /// hiss, at the end of the last moment.
    by: Four,
    rd: Four,
    voice: Four,
    breath: Four,
    hiss: Four,
    air: Four,
    /// The noise before.
    was: Four,
}

/// The same for the moment that is coming.
#[derive(Clone, Copy, Debug, Default)]
struct Wants {
    by: Four,
    rd: Four,
    voice: Four,
    breath: Four,
    hiss: Four,
    air: Four,
    /// How unsteady the cycles are, in length and in loudness, and how much of
    /// each is spent shut.
    shaky: Four,
    weak: Four,
    creak: Four,
}

struct Group {
    path: Path,
    tract: Tract,
    source: Source,
    wants: Wants,
    dice: [u32; LANES],
    quiet: bool,
}

/// Numbers between -1 and 1, four at once.
#[inline]
fn white(d: &mut [u32; LANES]) -> Four {
    let mut out = [0.0; LANES];
    for (d, out) in d.iter_mut().zip(&mut out) {
        *d ^= *d << 13;
        *d ^= *d >> 17;
        *d ^= *d << 5;
        *out = *d as i32 as f32 * (1.0 / 2_147_483_648.0);
    }
    out
}

/// What the folds do when they are so far through their cycle as each of `ats`
/// says, 1 being all of it, and it is as loud as `louds` says: the voice, and how
/// wide open they are. It is `mix` of the way from one of `waves` to the other.
#[inline(always)]
fn cycle<E: Eight>(
    ats: &[f32; PIECE],
    louds: &[f32; PIECE],
    waves: [&[f32]; 2],
    mix: f32,
    flow: &[f32],
    to: &mut [[f32; PIECE]; 2],
) {
    let points = (waves[0].len() - Folds::SPARE - 1) as f32;
    let [voice, open] = to;
    let ins = ats.as_chunks().0.iter().zip(louds.as_chunks().0);
    let outs = voice
        .as_chunks_mut()
        .0
        .iter_mut()
        .zip(open.as_chunks_mut().0);
    for ((at, loud), (voice, open)) in ins.zip(outs) {
        let at = E::of(at).least(E::all(1.0)) * E::all(points);
        let k = at.least(E::all(points - 1.0)).whole();
        let x = at - k.real();
        let k = k.each();
        let [one, two] = waves.map(|wave| {
            let four = |k: u32| wave[k as usize..].first_chunk().unwrap_or(&[0.0; 4]);
            let [a, b, ..] = E::fours(k.map(four));
            a + (b - a) * x
        });
        ((one + (two - one) * E::all(mix)) * E::of(loud)).put(voice);
        let last = flow.len() - 1;
        let at = (at * E::all(last as f32 / points)).whole().each();
        *open = at.map(|at| flow[(at as usize).min(last)]);
    }
}

/// A moment's worth of four of something.
type Stretch = [Four; LONGEST];

impl Group {
    fn new(seed: u32) -> Group {
        Group {
            path: Path::best(),
            tract: Tract::default(),
            source: Source::default(),
            wants: Wants::default(),
            dice: std::array::from_fn(|k| {
                seed.wrapping_add(k as u32 + 1).wrapping_mul(0x9e37_79b9) | 1
            }),
            quiet: true,
        }
    }

    fn begin(&mut self) {
        self.tract.clear();
        self.source = Source {
            long: [1.0; LANES],
            loud: [1.0; LANES],
            rd: [1.0; LANES],
            ..Source::default()
        };
        self.quiet = true;
    }

    /// `n` samples of what goes in: the voice with its breath, the hiss, and how
    /// far open the folds are. `wave` is sung instead of the first one's folds.
    fn fill(&mut self, n: usize, rate: f32, wave: Option<&[f32]>, out: [&mut Stretch; 3]) {
        let (folds, path) = (Folds::get(), self.path);
        let [voice, hiss, gate] = out;
        let (s, w) = (&mut self.source, &self.wants);
        let by = 1.0 / n as f32;
        for l in 0..LANES {
            let sounds = w.voice[l] > 1e-5 || s.voice[l] > 1e-5;
            if !sounds {
                for (v, g) in voice[..n].iter_mut().zip(&mut gate[..n]) {
                    (v[l], g[l]) = (0.0, 1.0);
                }
                // The next cycle begins when there is a voice again.
                s.phase[l] = 1.0;
                s.by[l] = w.by[l];
                continue;
            }
            if let Some(wave) = wave.filter(|_| l == 0) {
                for ((v, g), x) in voice[..n].iter_mut().zip(&mut gate[..n]).zip(wave) {
                    (v[l], g[l]) = (*x, 0.5);
                }
                continue;
            }
            let squeeze = 1.0 + 1.3 * w.creak[l];
            let level = folds.level(w.by[l].max(s.by[l]) * rate * squeeze, rate);
            for (piece, (voice, gate)) in (voice[..n].chunks_mut(PIECE))
                .zip(gate[..n].chunks_mut(PIECE))
                .enumerate()
            {
                let x = (piece * PIECE) as f32 * by;
                let rd = s.rd[l] + (w.rd[l] - s.rd[l]) * x;
                let at =
                    ((rd - folds::LEAST) / folds::APART).clamp(0.0, (folds::SHAPES - 1) as f32);
                let shape = (at as usize).min(folds::SHAPES - 2);
                let mix = at - shape as f32;
                let (a, b) = (folds.wave(level, shape), folds.wave(level, shape + 1));
                let flow = folds.flow(shape);
                let mut step = s.by[l] + (w.by[l] - s.by[l]) * x;
                let faster = (w.by[l] - s.by[l]) * by;
                let (mut phase, mut long, mut loud) = (s.phase[l], s.long[l], s.loud[l]);
                let (mut ats, mut louds) = ([0.0f32; PIECE], [0.0f32; PIECE]);
                for (at, loudness) in ats.iter_mut().zip(&mut louds).take(voice.len()) {
                    phase += step * long;
                    step += faster;
                    if phase >= 1.0 {
                        phase -= phase.floor();
                        // Another cycle, not quite like the last.
                        let d = &mut self.dice[l];
                        let mut some = || {
                            *d ^= *d << 13;
                            *d ^= *d >> 17;
                            *d ^= *d << 5;
                            *d as i32 as f32 * (1.0 / 2_147_483_648.0)
                        };
                        s.odd[l] = !s.odd[l];
                        let odd = if s.odd[l] { 1.0 } else { -1.0 };
                        let creak = w.creak[l];
                        long = 1.0 / (1.0 + w.shaky[l] * some() + 0.1 * creak * odd).max(0.3);
                        loud = (1.0 + w.weak[l] * some() - 0.2 * creak * odd).max(0.1);
                    }
                    (*at, *loudness) = (phase * squeeze, loud);
                }
                let mut made = [[0.0f32; PIECE]; 2];
                let (ats, louds, waves, to) = (&ats, &louds, [a, b], &mut made);
                on_path!(
                    path,
                    cycle(
                        ats: &[f32; PIECE],
                        louds: &[f32; PIECE],
                        waves: [&[f32]; 2],
                        mix: f32,
                        flow: &[f32],
                        to: &mut [[f32; PIECE]; 2],
                    )
                );
                let [sung, open] = &made;
                for ((v, g), (sung, open)) in voice.iter_mut().zip(gate).zip(sung.iter().zip(open))
                {
                    (v[l], g[l]) = (*sung, *open);
                }
                (s.phase[l], s.long[l], s.loud[l]) = (phase, long, loud);
            }
        }
        let go =
            |from: &Four, to: &Four| -> Four { std::array::from_fn(|l| (to[l] - from[l]) * by) };
        let step = [
            go(&s.voice, &w.voice),
            go(&s.breath, &w.breath),
            go(&s.hiss, &w.hiss),
            go(&s.air, &w.air),
        ];
        for ((v, h), g) in voice[..n].iter_mut().zip(&mut hiss[..n]).zip(&gate[..n]) {
            let (a, b) = (white(&mut self.dice), white(&mut self.dice));
            for l in 0..LANES {
                s.voice[l] += step[0][l];
                s.breath[l] += step[1][l];
                s.hiss[l] += step[2][l];
                s.air[l] += step[3][l];
                // What rushes through the folds does so while they are open, and
                // has little below a kilohertz.
                let through = 0.25 + 0.75 * g[l];
                let rush = (a[l] - 0.55 * s.was[l]) * through;
                let thin = (a[l] - s.was[l]) * through;
                s.was[l] = a[l];
                v[l] = v[l] * s.voice[l] + rush * s.breath[l];
                h[l] = b[l] * s.hiss[l] * (0.55 + 0.45 * g[l]) + thin * s.air[l];
            }
        }
        (s.by, s.rd) = (w.by, w.rd);
        (s.voice, s.breath, s.hiss, s.air) = (w.voice, w.breath, w.hiss, w.air);
    }
}

/// One note's worth of people.
pub struct People {
    /// The last moments, the newest at `head`.
    kept: Box<[Pose; KEPT]>,
    head: usize,
    groups: Vec<Group>,
    who: [Person; MOST],
    tunes: [Tune; MOST],
    /// Moments each is behind, and the seconds they are to be late with the
    /// note that is coming.
    behind: [f32; MOST],
    late: [f32; MOST],
    of: u32,
    crowd: Crowd,
    many: usize,
    /// The way it was when they were chosen.
    way: Option<Way>,
    /// The note they were chosen for.
    chosen: f32,
    seed: u32,
    /// Samples a second, and in a moment.
    rate: f32,
    long: usize,
    /// Seconds it was begun before its time, so that the middle of them is on
    /// it.
    early: f32,
    fresh: bool,
    bands: Bands,
    /// What is low of either side, which is more of it from close by.
    low: [f32; 2],
    out: Box<[[f32; 2]; LONGEST]>,
    /// What was made and not used yet, at the soundcard's rate.
    ready: Box<[[f32; 2]; 4 * LONGEST]>,
    used: usize,
    /// How many times as fast as they are the soundcard is.
    times: usize,
    twice: [Twice; 2],
    space: Box<[Stretch; 5]>,
    hz: f32,
    pub loudest: f32,
}

impl People {
    pub fn new(seed: u32) -> People {
        let _ = Folds::get();
        People {
            kept: Box::new([Pose::REST; KEPT]),
            head: 0,
            groups: (0..GROUPS as u32)
                .map(|k| Group::new(seed ^ k.wrapping_mul(0x5bd1_e995)))
                .collect(),
            who: [Person::new(person::TENOR, &Crowd::new(1, 1, Apart::MACHINE), 0); MOST],
            tunes: [Tune::default(); MOST],
            behind: [0.0; MOST],
            late: [0.0; MOST],
            of: 0,
            crowd: Crowd::new(seed, 1, Apart::MACHINE),
            many: 1,
            way: None,
            chosen: 60.0,
            seed,
            rate: 48_000.0,
            long: 128,
            early: 0.0,
            fresh: true,
            bands: Bands::new(seed),
            low: [0.0; 2],
            out: Box::new([[0.0; 2]; LONGEST]),
            ready: Box::new([[0.0; 2]; 4 * LONGEST]),
            used: 4 * LONGEST,
            times: 1,
            twice: Default::default(),
            space: Box::new([[[0.0; LANES]; LONGEST]; 5]),
            hz: 100.0,
            loudest: 0.0,
        }
    }

    /// Somebody begins, out of silence, `early` seconds before their time.
    pub fn begin(&mut self, early: f32) {
        self.groups.iter_mut().for_each(Group::begin);
        self.tunes = [Tune::default(); MOST];
        self.kept.fill(Pose::REST);
        self.early = early;
        self.fresh = true;
        self.way = None;
        self.used = 4 * LONGEST;
        self.twice.iter_mut().for_each(Twice::begin);
        self.bands.begin();
        self.low = [0.0; 2];
    }

    /// The note that comes now was begun so many seconds before its time.
    pub fn comes(&mut self, early: f32) {
        self.early = early;
    }

    /// Seconds the last of them is behind.
    pub fn latest(&self) -> f32 {
        self.behind[..self.many].iter().copied().fold(0.0, f32::max) * self.moment()
    }

    /// Seconds in a moment, at the rate it works at.
    pub fn moment(&self) -> f32 {
        self.long as f32 / self.rate
    }

    /// The pitch of the first of them, in hertz.
    pub fn hz(&self) -> f32 {
        self.hz
    }

    /// The line as the first of them has it.
    pub fn seen(&self) -> &Pose {
        self.at(self.behind[0])
    }

    fn at(&self, behind: f32) -> &Pose {
        let k = (behind.max(0.0) as usize).min(KEPT - 1);
        &self.kept[(self.head + KEPT - k) % KEPT]
    }

    /// There is to be a sample so many times a second.
    pub fn works_at(&mut self, rate: f32) {
        self.times = up::times(rate);
        let rate = rate / self.times as f32;
        self.rate = rate;
        let pieces = (rate * TICK / PIECE as f32).round().max(1.0) as usize;
        self.long = (pieces * PIECE).min(LONGEST);
    }

    /// Whether there is nothing left of what was made.
    pub fn is_spent(&self) -> bool {
        self.used >= self.long * self.times
    }

    /// What was made and not used yet, up to `n` of it.
    pub fn take(&mut self, n: usize) -> &[[f32; 2]] {
        let all = self.long * self.times;
        let from = self.used.min(all);
        self.used = (from + n).min(all);
        &self.ready[from..self.used]
    }

    /// Find out who they are.
    fn gather(&mut self, way: &Way, p: &Pose) {
        self.many = way.many();
        self.chosen = p.note;
        let apart = match self.many {
            // Alone there is nobody to be apart from.
            1 => Apart {
                late: 0.0,
                late_note: 0.0,
                size: 0.0,
                ..Apart::singers(way.loose)
            },
            _ => Apart::singers(way.loose),
        };
        // A section is the same people on every note it has; another note of the
        // chord is sung by others.
        let same = if self.many == 1 { 7 } else { self.seed };
        self.crowd = Crowd::new(same, self.many, apart);
        let alone = person::Kind {
            name: "",
            size: 1.0,
            thin: way.thin,
            middle: 60.0,
            turns: 63.0 + 4.0 * way.thin,
            age: way.age,
            ring: 1.0 - 0.6 * way.thin,
        };
        let quiet = 1.0 / (self.many as f32).sqrt();
        for k in 0..self.many {
            // Each line as often as the others, and those that sing one line not
            // side by side.
            let part = k % way.lines.len();
            let mut kind = match way.who {
                Some(kinds) => person::suited(kinds, p.note, k, self.many),
                None => alone,
            };
            if matches!(way.line(part), Part::By(n) if n < -6) && way.who.is_none() {
                // Who sings an octave under is somebody larger.
                kind.size *= 1.06;
                kind.thin *= 0.6;
            }
            // The very low men, of whom there are a few among those who sing a
            // note that has room under it.
            let deep = way.under > 0.0 && k % 4 == 2 && (41.0..60.0).contains(&p.note);
            if deep {
                kind = person::DEEP;
            }
            let mut me = Person::new(kind, &self.crowd, k);
            me.part = part;
            me.octave = if deep { -12.0 } else { 0.0 };
            let loud = match part {
                _ if deep => 1.6 * way.under,
                0 => 1.0,
                _ => way.others,
            };
            let seats = match self.many {
                n if n == way.lines.len() && n <= 3 => Seats::Across,
                2..=6 if way.who.is_none() => Seats::Sides,
                7.. => Seats::Rows(3),
                _ => Seats::Across,
            };
            me.stand(
                &self.crowd,
                k,
                seats,
                way.width,
                loud * quiet * me.habits.loud,
            );
            // Of several that hide their consonants one sings them.
            me.lips = if self.many > 2 && k % 3 != 0 {
                0.0
            } else {
                1.0
            };
            self.who[k] = me;
        }
    }

    /// The next moment of the line. What they make of it is there to
    /// [`take`](Self::take).
    pub fn go(&mut self, p: Pose, way: &Way, body: &Body) {
        let dt = self.moment();
        self.head = (self.head + 1) % KEPT;
        self.kept[self.head] = p;
        let regather = self.way.as_ref().is_none_or(|w| {
            let same = |w: &Way| (w.doubles, w.who.map(<[_]>::len), w.lines.len());
            same(w) != same(way)
                || w.who != way.who
                || w.lines != way.lines
                || (w.thin, w.age, w.width) != (way.thin, way.age, way.width)
                || (w.others, w.under, w.loose) != (way.others, way.under, way.loose)
        });
        if regather {
            self.gather(way, &p);
        }
        self.way = Some(*way);
        let fresh = std::mem::take(&mut self.fresh);
        if fresh || p.of != self.of {
            self.of = p.of;
            let m = Moment {
                which: p.of,
                gap: 0.4,
                rested: fresh,
            };
            for k in 0..self.many {
                let late = self.crowd.note(k, &self.who[k].habits, m).late;
                self.late[k] = (late - self.waits()).max(0.0);
                if fresh {
                    self.behind[k] = (self.late[k] / dt).min((KEPT - 2) as f32);
                }
            }
        }
        let groups = self.many.div_ceil(LANES);
        let mut loudest = 0.0f32;
        for k in 0..self.many {
            loudest = loudest.max(self.one(k, way, body, dt));
        }
        // Whoever is not there makes no sound.
        for k in self.many..groups * LANES {
            let w = &mut self.groups[k / LANES].wants;
            let l = k % LANES;
            (w.voice[l], w.breath[l], w.hiss[l], w.air[l]) = (0.0, 0.0, 0.0, 0.0);
        }
        self.loudest = loudest;
        self.out[..self.long].fill([0.0; 2]);
        for g in 0..groups {
            self.sound(g, way, loudest);
        }
        if let Some(v) = &way.vocoder {
            self.bands
                .run(v, way.width, self.rate, &mut self.out[..self.long]);
        }
        if way.close > 0.0 || self.low != [0.0; 2] {
            // A microphone at the lips hears more of what is under 200 Hz.
            let near = 1.0 - (-std::f32::consts::TAU * 200.0 / self.rate).exp();
            for y in &mut self.out[..self.long] {
                for (y, low) in y.iter_mut().zip(&mut self.low) {
                    *low += (*y - *low) * near;
                    *y = (1.0 - 0.3 * way.close) * *y + way.close * *low;
                }
            }
            for low in &mut self.low {
                if low.abs() < 1e-9 {
                    *low = 0.0;
                }
            }
        }
        let out = &self.out[..self.long];
        let [first, second] = &mut self.twice;
        match self.times {
            1 => self.ready[..self.long].copy_from_slice(out),
            2 => first.run(out, &mut self.ready[..2 * self.long]),
            _ => {
                let mut half = [[0.0; 2]; 2 * LONGEST];
                first.run(out, &mut half[..2 * self.long]);
                second.run(&half[..2 * self.long], &mut self.ready[..4 * self.long]);
            }
        }
        self.used = 0;
    }

    /// Seconds taken off how late everybody is, for a note that could not be
    /// begun before its time.
    fn waits(&self) -> f32 {
        early(&self.crowd.apart, self.many) - self.early
    }

    /// One singer's moment: where the throat is to be at the end of it, and what
    /// goes in. How loud.
    fn one(&mut self, k: usize, way: &Way, body: &Body, dt: f32) -> f32 {
        // Somebody who is to be later takes their time about it.
        let to = (self.late[k] / dt).min((KEPT - 2) as f32);
        self.behind[k] += (to - self.behind[k]).clamp(-0.3, 0.3);
        let p = *self.at(self.behind[k]);
        let me = self.who[k];
        let sung = self.tunes[k].next(&p, &me, &self.crowd, way, k, dt);
        let (g, l) = (k / LANES, k % LANES);
        // Whoever speaks into a vocoder does so at a pitch of their own.
        let own = match way.vocoder {
            Some(_) => p.speaks.clamp(28.0, 67.0),
            None => sung.at,
        };
        let mut q = flesh::quality(&p, &me, way, body, own);
        if way.shout > 0.0 {
            q.creak = q.creak.max(0.12 * way.shout);
        }
        let mut hz = crate::pitch_to_freq(sung.at).clamp(15.0, 4000.0);
        if k == 0 {
            self.hz = hz;
        }
        if way.vocoder.is_some() {
            if way.vocoder.is_some_and(|v| v.hose) {
                // A wave from outside is as loud on every note.
                q.loud *= crate::db_to_lin(3.2 * ((48.0 - sung.at) / 12.0).clamp(-3.0, 1.0));
            }
            self.bands.plays(hz, p.loud);
            hz = crate::pitch_to_freq(own);
        }
        hz *= 1.0 - 0.42 * q.creak;
        let s = flesh::shape(&p, &me, way, body, hz, &q, &sung);
        let group = &mut self.groups[g];
        group.tract.aim(l, &s, self.rate, self.long / PIECE);
        let f = &p.frame;
        let w = &mut group.wants;
        let dense = super::heard::dense(self.rate);
        let old = flesh::round((me.kind.age - 60.0) / 30.0);
        let child = flesh::round((14.0 - me.kind.age) / 8.0);
        // The old shake all over, five times a second.
        let tremor = 1.0 + 0.16 * old * sung.shake.clamp(-1.0, 1.0);
        // Talking is so much softer than singing that it would be lost beside it.
        let talks = if p.sings { 1.0 } else { 1.35 };
        let loud = p.loud * talks * sung.loud * tremor * (1.0 + 0.06 * sung.shake);
        let voice = f.voice * (1.0 - body.whisper) * loud * q.loud;
        w.by[l] = hz / self.rate;
        w.rd[l] = q.rd;
        w.voice[l] = voice;
        w.breath[l] = 0.32
            * dense
            * loud
            * (f.breath + f.voice * (0.02 + 0.45 * q.breath + 1.4 * body.whisper));
        w.hiss[l] = dense * f.hiss * loud;
        w.air[l] = 0.25 * way.close * dense * voice;
        w.shaky[l] = 0.003 + 0.05 * body.rough + 0.01 * old + 0.004 * child + 0.05 * way.shout;
        w.weak[l] = 0.025 + 0.35 * body.rough + 0.08 * old + 0.2 * way.shout;
        w.creak[l] = q.creak;
        loud * (f.voice + f.breath + f.hiss) * me.pan[0].max(me.pan[1])
    }

    /// One group's moment.
    fn sound(&mut self, g: usize, way: &Way, loudest: f32) {
        let group = &mut self.groups[g];
        let n = self.long;
        let silent = |w: &Wants| {
            let most = |f: &Four| f.iter().copied().fold(0.0f32, f32::max);
            most(&w.voice) + most(&w.breath) + most(&w.hiss) < 1e-5
        };
        let stops = silent(&group.wants) && loudest < 1e-5;
        if stops && group.quiet {
            group.tract.arrive();
            return;
        }
        let [voice, hiss, gate, out, front] = &mut *self.space;
        let wave = match &way.vocoder {
            Some(v) if v.hose => Some(self.bands.wave(v, self.rate, n)),
            _ => None,
        };
        group.fill(n, self.rate, wave, [voice, hiss, gate]);
        group.tract.run(
            &voice[..n],
            &hiss[..n],
            &gate[..n],
            &mut out[..n],
            &mut front[..n],
        );
        group.tract.arrive();
        if matches!(&way.vocoder, Some(v) if !v.hose) {
            self.bands.hear(out, front, n);
            group.quiet = false;
            return;
        }
        let mut pan = [[0.0f32; LANES]; 2];
        for l in 0..LANES {
            let k = g * LANES + l;
            if k < self.many {
                (pan[0][l], pan[1][l]) = (self.who[k].pan[0], self.who[k].pan[1]);
            }
        }
        let mut left = 0.0f32;
        for ((to, v), h) in self.out[..n].iter_mut().zip(&out[..n]).zip(&front[..n]) {
            let (mut a, mut b) = (0.0, 0.0);
            for l in 0..LANES {
                let y = 0.42 * v[l] + 0.5 * h[l];
                a += y * pan[0][l];
                b += y * pan[1][l];
            }
            to[0] += a;
            to[1] += b;
            left = left.max(a.abs());
        }
        group.quiet = stops && left < 1e-6;
    }
}

/// Seconds a whole section has to begin before its time for the middle of them
/// to be on it.
pub fn early(a: &Apart, many: usize) -> f32 {
    match many {
        0 | 1 => 0.0,
        _ => 1.3 * (a.late + a.late_note),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same as between two points of a table and between two tables, one
    /// after another.
    #[test]
    fn a_cycle_is_read_the_same_on_every_path() {
        let folds = Folds::get();
        for (level, shape) in [(0, 0), (5, 11), (12, folds::SHAPES - 2)] {
            let (a, b) = (folds.wave(level, shape), folds.wave(level, shape + 1));
            let flow = folds.flow(shape);
            let points = a.len() - Folds::SPARE - 1;
            // From the first of it to past its end.
            let ats: [f32; PIECE] = std::array::from_fn(|k| k as f32 * 1.03 / (PIECE - 2) as f32);
            let louds: [f32; PIECE] = std::array::from_fn(|k| 0.5 + 0.1 * k as f32);
            let mix = 0.3f32;
            for path in Path::all() {
                let mut made = [[0.0f32; PIECE]; 2];
                let (at, loud, waves, flow, to) = (&ats, &louds, [a, b], &flow[..], &mut made);
                on_path!(
                    path,
                    cycle(
                        at: &[f32; PIECE],
                        loud: &[f32; PIECE],
                        waves: [&[f32]; 2],
                        mix: f32,
                        flow: &[f32],
                        to: &mut [[f32; PIECE]; 2],
                    )
                );
                for k in 0..PIECE {
                    let at = ats[k].min(1.0) * points as f32;
                    let n = (at as usize).min(points - 1);
                    let x = at - n as f32;
                    let one = a[n] + (a[n + 1] - a[n]) * x;
                    let two = b[n] + (b[n + 1] - b[n]) * x;
                    assert_eq!(made[0][k], (one + (two - one) * mix) * louds[k], "{path:?}");
                    let at = at * ((flow.len() - 1) as f32 / points as f32);
                    assert_eq!(made[1][k], flow[at as usize], "{path:?}");
                }
            }
        }
    }
}
