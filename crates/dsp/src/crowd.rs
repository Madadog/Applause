//! **Several people doing the same thing**: how late each of them is, how far
//! out of tune, how they shake, and where they sit.
//!
//! Nothing in here makes a sound or knows what does. A section of violins, a
//! choir and four takes of one guitar ask the same questions: what is this
//! person like ([`Crowd::person`]), what did they do with this note
//! ([`Crowd::note`]), what do they do while they hold it ([`Holding`]), and
//! where are they heard from ([`Crowd::seat`]).
//!
//! # Where the numbers come from
//!
//! [`Apart`] holds how far people are from each other, as standard deviations,
//! and [`Apart::players`] and [`Apart::singers`] set them all with one number: 0
//! is a machine, 0.5 what has been measured on professionals, 1 is amateurs.
//!
//! * **Together.** Between two players of a string quartet notes begin 24 and
//!   28 ms apart at 157 beats a minute (Wing, Endo, Bradbury and Vorberg, *J. R.
//!   Soc. Interface* 11, 2014); in a string trio at 79 it is 49, and over all
//!   the trios measured 24 to 73 (Rasch 1979, as given by Wing, Endo, Yates and
//!   Bradbury, *Frontiers in Psychology* 5, 2014). One of two people has the
//!   difference divided by the root of two, and the faster they play the closer
//!   they are. Who leads is ahead by 5 to 10 ms (Rasch 1988, as given by Hove,
//!   Keller and Krumhansl 2007).
//! * **After a rest** nobody has a beat to go by, only a breath or a nod. It is
//!   the first note that singers who cannot see each other get wrong (D'Amario,
//!   Daffern and Bailes, *Frontiers in Psychology* 9, 2018); how much further
//!   apart it is here, is a guess.
//! * **In tune.** In a section of six and of nine violins the means of one note
//!   are 4.6 to 15.5 cents apart, mostly about 9 (Ioannou and Kob, *ISMA* 2019,
//!   tables 4 and 5). Choirs are wider: 16 to 30 cents with their vibrato in it
//!   (Cuesta and others 2018; Ternström's overview of 2003 has 20 to 30).
//!   Listeners liked none or 5 and put up with 14 (Ternström, *J. Voice* 7,
//!   1993).
//! * **They listen.** Part of what a note was out by is gone in some tenths of a
//!   second, and while it is held it wanders: slowly, and with a little flutter
//!   on top, which singers have more of for want of a fingerboard.
//! * **Vibrato.** Four soloists measured shook 6.6 times a second, 63 cents
//!   across; others give 30 cents as usual and 10 to 60 as what there is.
//!   Everybody has a rate of their own that moves by some hundredths from one
//!   turn to the next, and nobody's follows anybody else's.
//!
//! What no paper was found for is marked so below.
//!
//! # The same every time
//!
//! What somebody does with a note is worked out from who they are, the
//! [`Crowd::seed`] and which note it is, and from nothing else: not from how
//! many samples were asked for at once, nor from anybody who came before.

/// The most that can be told apart from each other. What they do is not limited
/// by it: two of a kind would only sit on one chair.
pub const MOST: usize = 64;

/// How far apart people are: standard deviations, and what makes them differ.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Apart {
    /// Seconds late: always, and from one note to the next.
    pub late: f32,
    pub late_note: f32,
    /// How many times as far apart they are after a rest.
    pub rested: f32,
    /// Seconds more or less that they hold a note.
    pub lets_go: f32,
    /// Semitones out of tune: always, and from one note to the next.
    pub off: f32,
    pub off_note: f32,
    /// How much of that is heard and put right while they hold it, from 0 to 1,
    /// and in how many seconds.
    pub mends: f32,
    pub mending: f32,
    /// Semitones they wander by while they hold: slowly, and quickly.
    pub wander: f32,
    pub flutter: f32,
    /// Parts of the rate of a vibrato: from one to another, and from one turn to
    /// the next.
    pub rate: f32,
    pub rate_turn: f32,
    /// Octaves, in the sense of twice as much: how deep it is, how long it waits
    /// and how slowly a note begins.
    pub depth: f32,
    pub wait: f32,
    pub begins: f32,
    /// dB louder: always, from one note to the next, and while they hold.
    pub loud: f32,
    pub loud_note: f32,
    pub swell: f32,
    /// How bright they are; what that means is for whoever makes the sound.
    pub bright: f32,
    /// Parts by which one throat, or one violin, is larger than another.
    pub size: f32,
    /// How much their vibratos have nothing to do with each other: 1 is people.
    pub strangers: f32,
}

impl Apart {
    /// Nobody differs from anybody.
    pub const MACHINE: Apart = Apart {
        late: 0.0,
        late_note: 0.0,
        rested: 1.0,
        lets_go: 0.0,
        off: 0.0,
        off_note: 0.0,
        mends: 0.0,
        mending: 0.4,
        wander: 0.0,
        flutter: 0.0,
        rate: 0.0,
        rate_turn: 0.0,
        depth: 0.0,
        wait: 0.0,
        begins: 0.0,
        loud: 0.0,
        loud_note: 0.0,
        swell: 0.0,
        bright: 0.0,
        size: 0.0,
        strangers: 0.0,
    };

    /// Professionals with instruments.
    const PLAYERS: Apart = Apart {
        late: 0.008,
        late_note: 0.015,
        rested: 1.7,
        // No figure found: people agree less about an end than a beginning.
        lets_go: 0.025,
        off: 0.045,
        off_note: 0.075,
        mends: 0.55,
        mending: 0.35,
        wander: 0.03,
        flutter: 0.008,
        rate: 0.07,
        rate_turn: 0.05,
        // Nor for these: two players in three are within a third of each other
        // in depth, and about as much in how soon it comes.
        depth: 0.4,
        wait: 0.5,
        begins: 0.35,
        loud: 1.2,
        loud_note: 1.0,
        swell: 0.5,
        bright: 1.0,
        size: 0.025,
        strangers: 1.0,
    };

    /// Professionals without.
    const SINGERS: Apart = Apart {
        late_note: 0.018,
        off: 0.06,
        off_note: 0.10,
        mends: 0.6,
        mending: 0.30,
        wander: 0.06,
        flutter: 0.03,
        rate: 0.08,
        rate_turn: 0.06,
        // Throats differ by some 15 % between the shortest and the longest of
        // one kind of voice.
        size: 0.04,
        ..Apart::PLAYERS
    };

    /// How players of one part differ: `loose` is 0 for a machine, 0.5 for the
    /// professionals that were measured and 1 for amateurs.
    pub fn players(loose: f32) -> Apart {
        Apart::PLAYERS.times(loose)
    }

    /// The same for singers.
    pub fn singers(loose: f32) -> Apart {
        Apart::SINGERS.times(loose)
    }

    fn times(self, loose: f32) -> Apart {
        let x = loose.clamp(0.0, 1.0);
        // Straight to what was measured, and then further: two and a half times
        // as far apart are people who meet on Thursdays.
        let f = 2.0 * x + 1.0 * (x - 0.5).max(0.0);
        // What somebody is like does not go on growing as their skill goes.
        let g = f.min(1.4);
        Apart {
            late: self.late * f,
            late_note: self.late_note * f,
            rested: 1.0 + (self.rested - 1.0) * f.min(1.0),
            lets_go: self.lets_go * f,
            off: self.off * f,
            off_note: self.off_note * f,
            // Who cannot play in tune does not hear it either.
            mends: self.mends * if x > 0.5 { 1.5 - x } else { 1.0 },
            mending: self.mending,
            wander: self.wander * f,
            flutter: self.flutter * f,
            rate: self.rate * g,
            rate_turn: self.rate_turn * g,
            depth: self.depth * g,
            wait: self.wait * g,
            begins: self.begins * g,
            loud: self.loud * g,
            loud_note: self.loud_note * g,
            swell: self.swell * g,
            bright: self.bright * g,
            size: self.size * g,
            // Two people who shake together are a miracle, however good.
            strangers: (10.0 * x).min(1.0),
        }
    }

    /// The same people, so many times as far out of tune.
    pub fn in_tune(self, times: f32) -> Apart {
        Apart {
            off: self.off * times,
            off_note: self.off_note * times,
            wander: self.wander * times,
            flutter: self.flutter * times,
            ..self
        }
    }

    /// Semitones the means of two people's notes are apart, as a standard
    /// deviation from what was meant: as they begin.
    pub fn out_of_tune(&self) -> f32 {
        self.off.hypot(self.off_note)
    }
}

impl Default for Apart {
    fn default() -> Self {
        Apart::players(0.5)
    }
}

/// What somebody is always like.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Person {
    /// Seconds behind the beat, never before it: who leads is at 0 or near.
    pub late: f32,
    /// Semitones.
    pub off: f32,
    /// Times the usual rate, depth and wait of a vibrato.
    pub rate: f32,
    pub depth: f32,
    pub wait: f32,
    /// How loud, 1 being as loud as anybody.
    pub loud: f32,
    /// About -2 to 2: duller, or brighter.
    pub bright: f32,
    /// Times as long as anybody takes to begin a note.
    pub begins: f32,
    /// How large their instrument or their throat is, 1 being the usual.
    pub size: f32,
}

impl Person {
    /// Somebody with no peculiarities.
    pub const NOBODY: Person = Person {
        late: 0.0,
        off: 0.0,
        rate: 1.0,
        depth: 1.0,
        wait: 1.0,
        loud: 1.0,
        bright: 0.0,
        begins: 1.0,
        size: 1.0,
    };
}

/// Which note it is, and what came before it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Moment {
    /// A number no other note that begins at another time has: how many began
    /// before it, or where it is in the song. Notes of one chord may share it.
    pub which: u32,
    /// Seconds since the note before began.
    pub gap: f32,
    /// There was silence before it.
    pub rested: bool,
}

/// What somebody does with one note, habits and all.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Turn {
    /// Seconds after the beat that they begin, never before it; and that they
    /// hold on for when it ends, never less than nothing.
    pub late: f32,
    pub lets_go: f32,
    /// Semitones out of tune as it begins, habit and all; and how much of it is
    /// left once they have heard it.
    pub off: f32,
    pub mended: f32,
    pub loud: f32,
    pub bright: f32,
    /// Times as long to begin, and times as long before the vibrato comes.
    pub begins: f32,
    pub wait: f32,
    /// Where in its turn the vibrato starts, from 0 to 1.
    pub phase: f32,
    /// For whatever wanders from here on.
    pub seed: u32,
}

impl Turn {
    /// A note as it is written.
    pub const PLAIN: Turn = Turn {
        late: 0.0,
        lets_go: 0.0,
        off: 0.0,
        mended: 0.0,
        loud: 1.0,
        bright: 0.0,
        begins: 1.0,
        wait: 1.0,
        phase: 0.0,
        seed: 1,
    };
}

/// An ensemble: who they are, how many, and how far apart.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Crowd {
    /// Another number is other people.
    pub seed: u32,
    pub count: usize,
    pub apart: Apart,
}

/// Numbers that have nothing to do with each other, from numbers that do.
fn scramble(mut x: u32) -> u32 {
    x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
    x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

/// The dice of one person and one note.
struct Dice(u32);

impl Dice {
    /// Between 0 and 1.
    fn even(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9);
        (scramble(self.0) >> 8) as f32 / (1 << 24) as f32
    }

    /// As people are: mostly near 0, two in three within 1, and nobody further
    /// than two and a half.
    fn bell(&mut self) -> f32 {
        let (a, b) = (self.even().max(1e-6), self.even());
        let x = (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos();
        x.clamp(-2.5, 2.5)
    }
}

/// `x` octaves more.
fn times(x: f32) -> f32 {
    2f32.powf(x)
}

fn louder(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// How much later than the first of them the middle of them is, in standard
/// deviations: what would be before that is on the beat.
const BEHIND: f32 = 1.3;

impl Crowd {
    pub fn new(seed: u32, count: usize, apart: Apart) -> Crowd {
        Crowd {
            seed,
            count: count.clamp(1, MOST),
            apart,
        }
    }

    fn dice(&self, who: usize, which: u32) -> Dice {
        let of = scramble(self.seed ^ 0xC0_1D_BE_EF).wrapping_add(who as u32 * 0x0100_0193);
        Dice(scramble(of) ^ scramble(which.wrapping_mul(0x9E37_79B1) ^ 0x5bd1_e995))
    }

    /// What `who` is like. The first leads: they are hardly late, and less out
    /// of tune, for it is them the others go by.
    pub fn person(&self, who: usize) -> Person {
        let a = &self.apart;
        let mut d = self.dice(who, u32::MAX);
        let leads = if who == 0 { 0.4 } else { 1.0 };
        Person {
            late: a.late * leads * (BEHIND + d.bell()).max(0.0),
            off: a.off * leads * d.bell(),
            rate: (1.0 + a.rate * d.bell()).max(0.5),
            depth: times(a.depth * d.bell()),
            wait: times(a.wait * d.bell()),
            loud: louder(a.loud * d.bell()),
            bright: a.bright * d.bell(),
            begins: times(0.7 * a.begins * d.bell()),
            size: 1.0 + a.size * d.bell(),
        }
    }

    /// Something about what `who` has in their hands, as many things as are
    /// wanted: about -2 to 2, and not any less for how well they play.
    pub fn trait_of(&self, who: usize, what: u32) -> f32 {
        self.dice(who, 0xFFFF_0000 | what).bell()
    }

    /// The same about `who` and not about what they hold: the better they are
    /// together the less there is of it, and nobody in a machine has any.
    pub fn habit_of(&self, who: usize, what: u32) -> f32 {
        self.apart.bright * self.trait_of(who, what)
    }

    /// What `p`, who is `who`, does with a note.
    pub fn note(&self, who: usize, p: &Person, m: Moment) -> Turn {
        let a = &self.apart;
        let mut d = self.dice(who, m.which);
        let leads = if who == 0 { 0.4 } else { 1.0 };
        // In quick notes there is a beat to hold on to, and no time to be far
        // from it; after a rest there is neither.
        let apart = match m.rested {
            true => a.rested,
            false => (0.55 + 0.9 * m.gap.max(0.0)).min(1.0),
        };
        let late = p.late * apart + a.late_note * apart * leads * (BEHIND + d.bell()).max(0.0);
        let off = p.off + a.off_note * leads * d.bell();
        Turn {
            late,
            // As late as they began, and then some: they hold it as long as it
            // is, about.
            lets_go: (0.6 * late + a.lets_go * apart * (0.6 + d.bell())).max(0.0),
            off,
            mended: off * (1.0 - a.mends),
            loud: p.loud * louder(a.loud_note * d.bell()),
            bright: p.bright + 0.4 * a.bright * d.bell(),
            begins: p.begins * times(0.7 * a.begins * d.bell()),
            wait: p.wait * times(0.6 * a.wait * d.bell()),
            phase: d.even() * a.strangers,
            seed: scramble(d.0) | 1,
        }
    }
}

/// What a note somebody holds is doing just now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sway {
    /// Semitones out of tune, without the vibrato.
    pub off: f32,
    /// Where the vibrato is in its turn, from 0 to 1, and how deep, 1 being as
    /// deep as this person's usually is.
    pub turn: f32,
    pub deep: f32,
    /// How loud, about 1.
    pub loud: f32,
}

impl Sway {
    /// Nobody sways.
    pub const STILL: Sway = Sway {
        off: 0.0,
        turn: 0.0,
        deep: 1.0,
        loud: 1.0,
    };
}

/// A note that somebody holds: it is put right, it wanders, it shakes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Holding {
    off: f32,
    mended: f32,
    slow: f32,
    quick: f32,
    swell: f32,
    turn: f32,
    /// How much faster and deeper than usual this turn of the vibrato is.
    haste: f32,
    deep: f32,
    dice: u32,
}

impl Default for Holding {
    fn default() -> Self {
        Holding {
            off: 0.0,
            mended: 0.0,
            slow: 0.0,
            quick: 0.0,
            swell: 0.0,
            turn: 0.0,
            haste: 0.0,
            deep: 0.0,
            dice: 1,
        }
    }
}

impl Holding {
    /// They begin a note of their own.
    pub fn begin(t: &Turn) -> Holding {
        Holding {
            off: t.off,
            mended: t.mended,
            turn: t.phase,
            dice: t.seed,
            ..Holding::default()
        }
    }

    /// They go on to another without stopping: the hand goes on shaking as it
    /// was, and where they had wandered to is where they are.
    pub fn go_on(&mut self, t: &Turn) {
        let was = *self;
        *self = Holding {
            turn: was.turn,
            haste: was.haste,
            deep: was.deep,
            slow: 0.5 * was.slow,
            swell: was.swell,
            ..Holding::begin(t)
        };
    }

    fn bell(&mut self) -> f32 {
        let mut d = Dice(self.dice);
        let x = d.bell();
        self.dice = d.0;
        x
    }

    /// `dt` seconds later, some hundredths of a second at the most, with a
    /// vibrato of `rate` turns a second: the person's, not everybody's.
    pub fn go(&mut self, dt: f32, rate: f32, a: &Apart) -> Sway {
        self.off += (self.mended - self.off) * (dt / a.mending.max(0.02)).min(1.0);
        // Pulled back as they are pushed, so that nobody is ever lost: about a
        // second for the slow one, a thirtieth for the quick.
        let (x, y, z) = (self.bell(), self.bell(), self.bell());
        let go = |v: f32, over: f32, by: f32, x: f32| {
            let k = (dt / over).min(1.0);
            v - k * v + by * (2.0 * k).sqrt() * x
        };
        self.slow = go(self.slow, 0.9, a.wander, x);
        self.quick = go(self.quick, 0.03, a.flutter, y);
        self.swell = go(self.swell, 0.6, a.swell, z);
        self.turn += dt * rate * (1.0 + self.haste);
        if self.turn >= 1.0 {
            self.turn -= self.turn.floor();
            self.haste = (a.rate_turn * self.bell()).max(-0.5);
            self.deep = 2.0 * a.rate_turn * self.bell();
        }
        Sway {
            off: self.off + self.slow + self.quick,
            turn: self.turn,
            deep: 1.0 + self.deep,
            loud: louder(self.swell),
        }
    }
}

/// How they sit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seats {
    /// Side by side, from the left to the right, in a shallow arc.
    Across,
    /// Every second one all the way over on the left, and the others on the
    /// right: two takes of one part, or four.
    Sides,
    /// Two to a desk, one desk behind another.
    Desks,
    /// Standing in so many rows, each behind a gap of the one before.
    Rows(u8),
}

/// Where somebody sits: across, from -1 on the left to 1, and how many metres
/// behind the front.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Seat {
    pub across: f32,
    pub back: f32,
}

/// From where it is listened to, to whoever is in front: some rows into the
/// hall, or where the microphones hang.
const NEAR: f32 = 5.0;
/// Metres a second.
const SOUND: f32 = 343.0;

impl Seat {
    /// How loud on the left and on the right, `width` being 1 for all of it.
    ///
    /// The two always add up to 2, and a side hears nobody earlier than the
    /// other does, so both together are what anybody would have been who sat in
    /// the middle: folding it to one loses nobody and colours nobody. All the
    /// way over there is nothing at all on the other side.
    pub fn sides(&self, width: f32) -> [f32; 2] {
        let x = (self.across * width).clamp(-1.0, 1.0);
        [1.0 - x, 1.0 + x]
    }

    /// Seconds longer it takes to be heard than from the front row.
    pub fn late(&self) -> f32 {
        self.back / SOUND
    }

    /// How loud for being further away.
    pub fn loud(&self) -> f32 {
        NEAR / (NEAR + self.back)
    }

    /// dB of the highs, above about 3 kHz, that stay in the coats of the people
    /// in front. A guess: no figure was found.
    pub fn dull(&self) -> f32 {
        -0.8 * self.back
    }

    /// The same seat in a room so many times as deep.
    pub fn deep(self, times: f32) -> Seat {
        Seat {
            back: self.back * times,
            ..self
        }
    }
}

impl Crowd {
    /// Where `who` sits. From the left in the order of their numbers, but for
    /// [`Seats::Sides`]; nobody is exactly where a ruler would put them.
    pub fn seat(&self, who: usize, how: Seats) -> Seat {
        let n = self.count;
        let who = who.min(n - 1);
        let mut d = self.dice(who, 0xFFFE_0000);
        let (a, b) = (d.even() - 0.5, d.even() - 0.5);
        let at = |k: usize, of: usize| match of {
            0 | 1 => 0.0,
            _ => 2.0 * k as f32 / (of - 1) as f32 - 1.0,
        };
        match how {
            _ if n == 1 => Seat::default(),
            Seats::Sides => Seat {
                across: if who.is_multiple_of(2) { -1.0 } else { 1.0 },
                back: 0.0,
            },
            Seats::Across => {
                let x = at(who, n);
                let free = 0.5 / n as f32;
                Seat {
                    // The ends stay where they are.
                    across: x + free * a * (1.0 - x.abs()).min(0.5),
                    back: 0.8 * (1.0 - x * x) + 0.3 * (b + 0.5),
                }
            }
            Seats::Desks => {
                // Outside and inside, closer to each other than to the next
                // desk; and the desks go back from the middle as they go over.
                let desks = n.div_ceil(2);
                let (desk, inside) = (who / 2, !who.is_multiple_of(2));
                let other = if inside {
                    who - 1
                } else {
                    (who + 1).min(n - 1)
                };
                let x = 0.5 * (at(who, n) + at(other, n));
                let apart = 0.35 * (at(who, n) - at(other, n));
                let middle = 0.5 * (desks - 1) as f32;
                let row = (desk as f32 - middle).abs();
                // The more there are the more sit beside each other, or the
                // last would be in the next room.
                let next = (3.0 / middle.max(0.5)).min(1.3);
                Seat {
                    across: (x + apart + 0.05 * a / n as f32).clamp(-1.0, 1.0),
                    back: next * row + 0.3 * (b + 0.5),
                }
            }
            Seats::Rows(rows) => {
                let rows = usize::from(rows).clamp(1, n);
                let row = who % rows;
                let long = (n - row).div_ceil(rows);
                let x = at(who / rows, long);
                // A row stands in the gaps of the one before.
                let shift = match long {
                    1 => 0.0,
                    _ => 0.5 * at(row, rows) / long as f32,
                };
                Seat {
                    across: (x * (1.0 - 0.5 / long as f32) + shift + 0.3 * a / n as f32)
                        .clamp(-1.0, 1.0),
                    back: 0.9 * row as f32 + 0.2 * (b + 0.5),
                }
            }
        }
    }

    /// An order to ask them in in which any few that come after each other are
    /// spread over the whole width: who is the `n`th.
    pub fn spread(&self, n: usize) -> usize {
        // Half way, a quarter, three quarters: those there is nobody for are
        // passed over.
        let all = self.count.next_power_of_two();
        let bits = all.trailing_zeros();
        let place = |k: usize| match bits {
            0 => 0,
            _ => (k as u32).reverse_bits() as usize >> (32 - bits),
        };
        (0..all)
            .map(place)
            .filter(|k| *k < self.count)
            .nth(n % self.count)
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The standard deviation, and the mean.
    fn spread(x: &[f32]) -> (f32, f32) {
        let mean = x.iter().sum::<f32>() / x.len() as f32;
        let of = x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / x.len() as f32;
        (of.sqrt(), mean)
    }

    /// A run of so many notes, half a second each: what each of them did.
    fn run(c: &Crowd, notes: u32, gap: f32, rested: bool) -> Vec<Vec<Turn>> {
        (0..c.count)
            .map(|who| {
                let p = c.person(who);
                (0..notes)
                    .map(|which| Moment { which, gap, rested })
                    .map(|m| c.note(who, &p, m))
                    .collect()
            })
            .collect()
    }

    /// How far two of them are apart, over every two.
    fn between(c: &Crowd, turns: &[Vec<Turn>], of: fn(&Turn) -> f32) -> f32 {
        let mut all = Vec::new();
        for a in 1..c.count {
            for b in a + 1..c.count {
                let two = turns[a].iter().zip(&turns[b]);
                all.extend(two.map(|(x, y)| of(x) - of(y)));
            }
        }
        (all.iter().map(|x| x * x).sum::<f32>() / all.len() as f32).sqrt()
    }

    #[test]
    fn professionals_are_as_far_apart_as_those_who_were_measured() {
        let c = Crowd::new(7, 16, Apart::players(0.5));
        // A quartet at 157 beats a minute, in crotchets: 24 to 28 ms.
        let quick = 1000.0 * between(&c, &run(&c, 400, 60.0 / 157.0, false), |t| t.late);
        assert!((18.0..28.0).contains(&quick), "{quick}");
        // A trio at 79: 24 to 73, and 49 in the middle of that. The first note
        // after a rest is further than any in a run.
        let slow = 1000.0 * between(&c, &run(&c, 400, 60.0 / 79.0, false), |t| t.late);
        let first = 1000.0 * between(&c, &run(&c, 400, 2.0, true), |t| t.late);
        assert!((22.0..49.0).contains(&slow), "{slow}");
        assert!(first > 1.5 * slow, "{first} after a rest, {slow} in a run");
        // Violins: 4.6 to 15.5 cents from what they all meant.
        let turns = run(&c, 400, 0.5, false);
        let off: Vec<f32> = turns.iter().flatten().map(|t| 100.0 * t.off).collect();
        let (cents, mean) = spread(&off);
        assert!((6.0..11.0).contains(&cents), "{cents}");
        assert!(mean.abs() < 4.0, "{mean}");
    }

    #[test]
    fn a_machine_is_a_machine_and_amateurs_are_further_apart() {
        let far = |loose: f32| {
            let c = Crowd::new(3, 12, Apart::players(loose));
            let turns = run(&c, 200, 0.5, false);
            (
                between(&c, &turns, |t| t.late),
                between(&c, &turns, |t| t.off),
            )
        };
        assert_eq!(far(0.0), (0.0, 0.0));
        let c = Crowd::new(3, 4, Apart::players(0.0));
        let same = c.person(2);
        assert_eq!(same, Person::NOBODY);
        let turns = run(&c, 3, 0.5, false);
        assert!(turns
            .iter()
            .flatten()
            .all(|t| t.phase == 0.0 && t.loud == 1.0));
        let ((a, x), (b, y)) = (far(0.5), far(1.0));
        assert!(b > 2.0 * a && y > 2.0 * x, "{a} {b}, {x} {y}");
    }

    #[test]
    fn the_same_people_play_the_same_song_the_same_and_others_do_not() {
        let c = |seed| Crowd::new(seed, 8, Apart::players(0.5));
        assert_eq!(run(&c(1), 20, 0.4, false), run(&c(1), 20, 0.4, false));
        assert_ne!(run(&c(1), 20, 0.4, false), run(&c(2), 20, 0.4, false));
        // And it does not matter who else is there.
        let more = Crowd::new(1, 24, Apart::players(0.5));
        assert_eq!(c(1).person(5), more.person(5));
    }

    #[test]
    fn nobody_is_before_the_beat_and_the_first_leads() {
        let c = Crowd::new(11, 12, Apart::singers(0.5));
        let turns = run(&c, 300, 0.5, false);
        assert!(turns
            .iter()
            .flatten()
            .all(|t| t.late >= 0.0 && t.lets_go >= 0.0));
        let late = |who: usize| spread(&turns[who].iter().map(|t| t.late).collect::<Vec<_>>()).1;
        let others = (1..12).map(late).sum::<f32>() / 11.0;
        let ahead = 1000.0 * (others - late(0));
        assert!((5.0..25.0).contains(&ahead), "{ahead}");
        // Nobody has to wait long for the last of them.
        let most = turns.iter().flatten().fold(0.0f32, |m, t| m.max(t.late));
        assert!(most < 0.12, "{most}");
    }

    /// The length of the mean of so many pointers: 1 if they all agree.
    fn agree(turns: impl Iterator<Item = f32>) -> f32 {
        let (mut x, mut y, mut n) = (0.0, 0.0, 0.0);
        for t in turns {
            let a = std::f32::consts::TAU * t;
            (x, y, n) = (x + a.cos(), y + a.sin(), n + 1.0);
        }
        f32::hypot(x, y) / n
    }

    #[test]
    fn no_two_shake_together() {
        let c = Crowd::new(5, 16, Apart::players(0.5));
        let people: Vec<_> = (0..16).map(|k| c.person(k)).collect();
        let (mut most, mut sum, mut n) = (0.0f32, 0.0, 0.0);
        for which in 0..20 {
            let m = Moment {
                which,
                gap: 2.0,
                rested: false,
            };
            let mut all: Vec<_> = (0..16)
                .map(|k| Holding::begin(&c.note(k, &people[k], m)))
                .collect();
            for _ in 0..1500 {
                let at =
                    |(h, p): (&mut Holding, &Person)| h.go(1.0 / 750.0, 5.8 * p.rate, &c.apart);
                let now: Vec<f32> = all
                    .iter_mut()
                    .zip(&people)
                    .map(at)
                    .map(|s| s.turn)
                    .collect();
                let a = agree(now.into_iter());
                (most, sum, n) = (most.max(a), sum + a, n + 1.0);
            }
        }
        // Sixteen that point anywhere at all come to 0.22 on the average.
        let mean = sum / n;
        assert!((0.15..0.30).contains(&mean), "{mean}");
        assert!(most < 0.75, "{most}");
    }

    #[test]
    fn a_held_unison_is_pulled_together_and_goes_on_moving() {
        let c = Crowd::new(9, 16, Apart::players(0.5));
        let (mut first, mut later, mut moved) = (Vec::new(), Vec::new(), Vec::new());
        for which in 0..40 {
            for k in 0..16 {
                let m = Moment {
                    which,
                    gap: 3.0,
                    rested: false,
                };
                let mut h = Holding::begin(&c.note(k, &c.person(k), m));
                let mut off =
                    |n: usize| (0..n).fold(0.0, |_, _| h.go(1.0 / 750.0, 5.8, &c.apart).off);
                first.push(off(1));
                later.push(off(1500));
                moved.push(off(750) - later[later.len() - 1]);
            }
        }
        let (a, b, c) = (spread(&first).0, spread(&later).0, spread(&moved).0);
        assert!(b < 0.75 * a, "{a}, then {b}");
        assert!((0.01..0.08).contains(&c), "{c}");
    }

    #[test]
    fn both_sides_together_are_the_same_whoever_sits_where() {
        let all = [Seats::Across, Seats::Sides, Seats::Desks, Seats::Rows(3)];
        for how in all {
            for n in 1..=24 {
                let c = Crowd::new(n as u32, n, Apart::default());
                let seats: Vec<_> = (0..n).map(|k| c.seat(k, how)).collect();
                let mut middle = 0.0;
                for s in &seats {
                    let [l, r] = s.sides(0.8);
                    assert!((l + r - 2.0).abs() < 1e-6 && l >= 0.0 && r >= 0.0);
                    assert!((-1.0..=1.0).contains(&s.across), "{how:?} {n}: {s:?}");
                    assert!((0.0..8.0).contains(&s.back), "{how:?} {n}: {s:?}");
                    middle += s.across / n as f32;
                }
                let odd = how == Seats::Sides && n % 2 == 1;
                assert!(odd || middle.abs() < 0.15, "{how:?} {n}: {middle}");
                for (a, s) in seats.iter().enumerate() {
                    let twice = seats[..a].iter().any(|o| o == s);
                    assert!(!twice || how == Seats::Sides, "{how:?} {n}");
                }
            }
        }
        // Two takes have nothing of each other.
        let c = Crowd::new(1, 4, Apart::default());
        let sides = [0, 1, 2, 3].map(|k| c.seat(k, Seats::Sides).sides(1.0));
        assert_eq!(sides, [[2.0, 0.0], [0.0, 2.0], [2.0, 0.0], [0.0, 2.0]]);
    }

    #[test]
    fn any_few_of_them_in_turn_are_spread_out() {
        for n in 1..=24 {
            let c = Crowd::new(1, n, Apart::default());
            let mut order: Vec<_> = (0..n).map(|k| c.spread(k)).collect();
            if n >= 8 {
                for four in order.windows(4) {
                    let (lo, hi) = (four.iter().min().unwrap(), four.iter().max().unwrap());
                    assert!(hi - lo >= n / 3, "{n}: {four:?}");
                }
            }
            order.sort_unstable();
            assert_eq!(order, (0..n).collect::<Vec<_>>());
        }
    }
}
