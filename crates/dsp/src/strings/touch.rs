//! **What sets a string going, and what gets in its way.**
//!
//! Two kinds. A [`Pulse`] is known beforehand: the string was held and is let
//! go, or an end of it was moved, and what that puts in the wave can be written
//! down. The others answer to how the string moves under them and have to be
//! worked out with it, sample by sample: a [`Hammer`], a [`Bow`], a [`Magnet`]
//! and a [`Wall`]. Those four push at a [`Port`](super::wave::Port), and what
//! they push with is written as the speed it would give the string by itself,
//! `F / 2Z`, so nobody need know what a string weighs.

/// Noise, the same every time for the same seed.
#[derive(Clone, Copy, Debug)]
pub struct Hiss(pub u32);

impl Hiss {
    /// Between -1 and 1.
    #[inline]
    pub fn draw(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x as i32 as f32 / 2_147_483_648.0
    }
}

/// From 0 to 1 and level at both ends, the second derivative too.
#[inline]
pub fn rise(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (6.0 * x - 15.0) + 10.0)
}

/// What is under [`hump`]: 16/35.
pub const HUMP: f32 = 16.0 / 35.0;

/// Up and down again.
#[inline]
fn hump(x: f32) -> f32 {
    match x > 0.0 && x < 1.0 {
        true => {
            let y = x * (1.0 - x) * 4.0;
            y * y * y
        }
        false => 0.0,
    }
}

/// What a pluck, or a finger coming down, puts into the wave at the bridge.
///
/// A string pulled aside at `x` and let go pushes the bridge one way until the
/// wave from the far side has come round, `1 - x` of a period later: a flat
/// pulse, with corners as round as whatever let go was soft. All that is known
/// of plucking points, the missing partials above all, is in how long it is
/// (Jaffe and Smith 1983; Välimäki and others 1996). A finger or a tangent that
/// moves the *end* of the string makes one hump instead, with every partial.
///
/// Neither pushes the bridge one way on the whole: a string held at both ends
/// has nothing that stays. So what such a pulse is on average over a period is
/// taken out of it; otherwise it would go round and round with the rest, heard
/// as a thump when the note begins and another when it is stopped.
#[derive(Clone, Copy, Default, Debug)]
pub struct Pulse {
    pub size: f32,
    /// Samples a corner takes.
    pub corner: f32,
    /// Samples from one corner to the other, or 0 for a hump.
    pub gap: f32,
    /// How much of it is scrape.
    pub hiss: f32,
    /// What it is on average, and over how many samples.
    mean: f32,
    over: f32,
    saw: bool,
    t: f32,
    on: bool,
}

impl Pulse {
    pub fn pluck(size: f32, corner: f32, gap: f32, hiss: f32) -> Self {
        Pulse {
            size,
            corner: corner.max(2.5),
            gap: gap.max(1.0),
            hiss,
            mean: 0.0,
            over: 0.0,
            saw: false,
            t: 0.0,
            on: true,
        }
    }

    /// One turn of the corner that goes round a bowed string.
    pub fn saw(size: f32, corner: f32, period: f32) -> Self {
        Pulse {
            saw: true,
            ..Self::pluck(size, corner, period, 0.0)
        }
    }

    pub fn push(size: f32, width: f32, hiss: f32) -> Self {
        Pulse {
            gap: 0.0,
            ..Self::pluck(size, width.max(5.0), 1.0, hiss)
        }
    }

    /// The same, for a wave that goes round in `period`.
    pub fn round(mut self, period: f32) -> Self {
        let area = match self.gap > 0.0 {
            _ if self.saw => 0.0,
            true => self.gap,
            false => HUMP * self.corner,
        };
        (self.mean, self.over) = (area / period, period);
        self
    }

    /// The same, so many samples from now.
    pub fn after(mut self, samples: f32) -> Self {
        self.t = -samples;
        self
    }

    #[inline]
    pub fn on(&self) -> bool {
        self.on
    }

    pub fn add(&mut self, out: &mut [f32], noise: &mut Hiss) {
        if !self.on {
            return;
        }
        let per = 1.0 / self.corner;
        for y in out {
            let x = self.t * per;
            let body = match self.gap > 0.0 {
                _ if self.saw => {
                    let up = 2.0 * (self.t - 0.5 * self.corner) / self.gap - 1.0;
                    up * (rise(x) - rise((self.t - self.gap) * per))
                }
                true if x >= 1.0 && self.t <= self.gap => 1.0,
                true => rise(x) - rise((self.t - self.gap) * per),
                false => hump(x),
            };
            let mean = match x >= 1.0 && self.t <= self.over {
                true => self.mean,
                false => self.mean * (rise(x) - rise((self.t - self.over) * per)),
            };
            *y += self.size * (body - mean);
            if self.hiss > 0.0 && x > 0.0 && x < 2.0 {
                *y += self.size * self.hiss * noise.draw() * hump(0.5 * x);
            }
            self.t += 1.0;
        }
        self.on = self.t < self.gap.max(self.over) + 2.0 * self.corner;
    }
}

/// A string held aside at one point, about to be let go: two straight pieces
/// with a corner between them, which is as round as what holds it.
///
/// What goes round in it is the slope: one way on the piece by the bridge and the
/// other on the rest, and nothing on the whole. Put into the string as one, the
/// two directions are the same, the string is at rest and nothing is heard until
/// the corner comes by. A [`Pulse`] is the same wave fed in at the bridge, which
/// takes a whole period: on the low string of a guitar that is 12 ms, in which
/// only the smaller of its two steps is heard.
#[derive(Clone, Copy, Default, Debug)]
pub struct Held {
    size: f32,
    /// Samples from the bridge to where it is held, and how wide the corner is.
    at: f32,
    corner: f32,
    /// How much of the corner is scrape.
    hiss: f32,
    /// What would stay at the bridge.
    mean: f32,
}

/// What is under [`rise`], which goes on at 1.
fn risen(x: f32) -> f32 {
    match x {
        x if x <= 0.0 => 0.0,
        x if x >= 1.0 => x - 0.5,
        x => x * x * x * (x * (x - 3.0) + 2.5),
    }
}

impl Held {
    /// `at` of the way along a string whose wave goes round in `period`.
    pub fn new(size: f32, at: f32, corner: f32, hiss: f32, period: f32) -> Self {
        let mut h = Held {
            size,
            at: 0.5 * at * period,
            corner: corner.max(2.5),
            hiss,
            mean: 0.0,
        };
        h.mean = h.under(0.5 * period) / (0.5 * period);
        h
    }

    /// The slope's, from the bridge to `away` from it.
    fn under(&self, away: f32) -> f32 {
        let x = |a: f32| (a - self.at) / self.corner + 0.5;
        self.corner * (risen(x(away)) - risen(x(0.0))) - self.mean * away
    }

    /// What goes round, `away` samples from the bridge on either side.
    #[inline]
    pub fn wave(&self, away: f32, noise: &mut Hiss) -> f32 {
        let x = (away - self.at) / self.corner + 0.5;
        let mut y = match x {
            x if x <= 0.0 => 0.0,
            x if x >= 1.0 => 1.0,
            x => rise(x),
        };
        if self.hiss > 0.0 && x > -0.5 && x < 1.5 {
            y += self.hiss * noise.draw() * hump(0.5 * (x + 0.5));
        }
        self.size * (self.mean - y)
    }

    /// How far aside it is held there, in samples times velocity.
    pub fn aside(&self, away: f32) -> f32 {
        -2.0 * self.size * self.under(away)
    }
}

/// Something heavy and more or less soft thrown at the string: a felt hammer, a
/// stick, a thumb.
///
/// Felt pushes back with a power of how far it is pressed in (Chaigne and
/// Askenfelt 1994), so a hard blow is a harder hammer and a brighter note. The
/// power law is solved for at every sample rather than stepped, so there is no
/// hammer too stiff for the sample rate.
#[derive(Clone, Copy, Default, Debug)]
pub struct Hammer {
    /// How fast it goes.
    speed: f32,
    /// Its mass over the string's `2Z`, in samples.
    mass: f32,
    stiff: f32,
    power: f32,
    /// How far it is pressed in.
    dent: f32,
    on: bool,
    t: u32,
}

impl Hammer {
    /// `contact` is how many samples it would touch something that does not
    /// give, when thrown at a `usual` speed.
    pub fn new(speed: f32, mass: f32, contact: f32, usual: f32, power: f32) -> Self {
        // A mass on a spring with a power: how far in it goes, and how stiff
        // that makes the spring. 1.34 is the integral for felt, within a tenth
        // for anything from a stick to wool.
        let dent = contact.max(2.0) * usual / (2.0 * 1.34);
        let stiff = (power + 1.0) * mass * usual * usual / (2.0 * dent.powf(power + 1.0));
        Hammer {
            speed,
            mass: mass.max(1.0),
            stiff,
            power,
            dent: 0.0,
            on: true,
            t: 0,
        }
    }

    #[inline]
    pub fn on(&self) -> bool {
        self.on
    }

    /// Push on a string that would move at `v`, and that moves `give` more for
    /// every unit it is pushed with.
    #[inline]
    pub fn push(&mut self, v: f32, give: f32) -> f32 {
        // Halfway through the sample the dent is `a - b f`.
        let a = self.dent + 0.5 * (self.speed - v);
        let b = 0.25 / self.mass + 0.5 * give;
        let mut f = 0.0;
        if a > 0.0 {
            let k = b * self.stiff;
            let mut u = a;
            for _ in 0..4 {
                let q = u.powf(self.power - 1.0);
                let next = u - (u + k * q * u - a) / (1.0 + k * self.power * q);
                u = next.max(0.0);
            }
            f = (a - u) / b;
        }
        let before = self.speed;
        self.speed -= f / self.mass;
        self.dent += 0.5 * (before + self.speed) - v - give * f;
        self.t += 1;
        // Gone when it is clear of the string and not coming back.
        if self.dent < 0.0 && self.speed <= 0.0 || self.t > 60_000 {
            self.on = false;
        }
        f
    }
}

/// Rosin's friction, standing still and moving fast (Smith and Woodhouse 2000
/// measured about these), and the speed it is halfway down at.
const STICKS: f32 = 0.8;
const SLIPS: f32 = 0.3;
const HALFWAY: f32 = 0.06;
/// How easily a string turns under the bow instead of moving: half as easily
/// as it moves, for the D string of a cello (Woodhouse and Loach 1999). The
/// turning dies at once, and takes the bow's roughest edges with it. It cannot
/// turn for ever, so what is slow gets nothing from it.
const TURNS: f32 = 0.35;

/// What a bow is doing.
#[derive(Clone, Copy, Default, Debug)]
pub struct Bowing {
    pub speed: f32,
    pub force: f32,
    /// How uneven the hair is.
    pub rough: f32,
    /// One pole's share, for how soon the string has turned as far as it will.
    pub slow: f32,
}

/// A bow on one string: its hair holds the string and lets go of it.
///
/// Friction falls as the string slips faster, so whether it holds or slips
/// depends on which it was doing (McIntyre, Schumacher and Woodhouse 1983).
/// With that curve a hyperbola, what it does next is the root of a quadratic.
#[derive(Clone, Copy, Debug)]
pub struct Bow {
    holds: bool,
    /// How long since it last let go, in samples, and whether the last was a
    /// whole period: the ear is told with this.
    pub since: f32,
    turned: f32,
    noise: Hiss,
}

impl Bow {
    pub fn new(seed: u32) -> Self {
        Bow {
            holds: true,
            since: 0.0,
            turned: 0.0,
            noise: Hiss(seed | 1),
        }
    }

    /// Push on a string that would move at `v`.
    #[inline]
    pub fn push(&mut self, v: f32, give: f32, b: &Bowing) -> f32 {
        let f = self.rub(v - TURNS * self.turned, give + TURNS, b);
        self.turned += b.slow * (f - self.turned);
        f
    }

    #[inline]
    fn rub(&mut self, v: f32, s: f32, b: &Bowing) -> f32 {
        let Bowing {
            speed,
            force,
            rough,
            ..
        } = *b;
        let off = speed - v;
        let far = off.abs();
        let force = force * (1.0 + rough * self.noise.draw());
        self.since += 1.0;
        if self.holds && far <= s * force * STICKS {
            return off / s;
        }
        let b = HALFWAY - far + s * force * SLIPS;
        let c = HALFWAY * (s * force * STICKS - far);
        let under = b * b - 4.0 * c;
        let slip = match under >= 0.0 {
            true => 0.5 * (under.sqrt() - b),
            false => -1.0,
        };
        if slip <= 0.0 {
            self.holds = true;
            return off / s;
        }
        if self.holds {
            self.holds = false;
            self.since = 0.0;
        }
        (far - slip).copysign(off) / s
    }

    pub fn holds(&self) -> bool {
        self.holds
    }
}

/// An electromagnet that follows the string and pushes it along: an e-bow.
#[derive(Clone, Copy, Default, Debug)]
pub struct Magnet {
    low: [f32; 2],
}

impl Magnet {
    /// `g` is one pole's share, for what it is too slow to follow.
    #[inline]
    pub fn push(&mut self, v: f32, size: f32, g: f32) -> f32 {
        self.low[0] += g * (v - self.low[0]);
        self.low[1] += g * (self.low[0] - self.low[1]);
        let x = self.low[0] * 2.0 - self.low[1];
        // As hard as it can whichever way the string is going, less when it
        // hardly moves.
        size * x / (size + x.abs())
    }
}

/// Something the string knocks against: a fret, a fingerboard, the curved
/// bridge of a sitar.
#[derive(Clone, Copy, Default, Debug)]
pub struct Wall {
    /// How far off it is, in samples times velocity.
    pub gap: f32,
    /// How hard it is, 0 to 1 or so.
    pub hard: f32,
    /// How much of the blow it keeps.
    pub dull: f32,
    /// How much of where it is it forgets each sample: it finds its own middle
    /// in eight swings or so.
    pub drift: f32,
    wait: u32,
    last: f32,
    /// Where the string is.
    at: f32,
}

impl Wall {
    /// Where the string is, against where it rests.
    pub fn is_at(&self) -> f32 {
        self.at
    }

    /// Nothing has touched it, and nothing has to be waited for.
    pub fn clear(&self) -> bool {
        self.wait == 0 && self.last == 0.0
    }

    /// Nobody has been looking where the string is.
    pub fn lost(&mut self) {
        if self.wait == 0 {
            self.at = 0.0;
        }
    }

    /// The string was let go: it is not to be touched for so many samples, and
    /// then it will be there. It is never on the far side of this: it would be
    /// thrown out again as if it had been shot.
    pub fn will_be(&mut self, at: f32, wait: f32) {
        (self.at, self.wait) = (at.max(-self.gap), wait as u32);
    }

    /// This is somewhere else now, or something else.
    pub fn set(&mut self, gap: f32, hard: f32, dull: f32) {
        (self.gap, self.hard, self.dull) = (gap, hard, dull);
        self.at = self.at.max(-gap);
    }

    #[inline]
    pub fn push(&mut self, v: f32, give: f32) -> f32 {
        if self.wait > 0 {
            self.wait -= 1;
            // What it was held up by goes away, but not at once.
            self.last *= 0.97;
            return self.last;
        }
        let next = self.at - self.drift * self.at + v;
        let into = -self.gap - next;
        let mut f = 0.0;
        if into > 0.0 {
            f = self.hard * into / (1.0 + self.hard * give);
            if v > 0.0 {
                f *= 1.0 - self.dull;
            }
        }
        self.at = next + give * f;
        self.last = f;
        f
    }
}

/// Something heavy fixed to the string: a bolt between the strings of a piano.
/// It is slow to follow, so the string is cut in two for its highs and not for
/// its lows, and the partials part company.
#[derive(Clone, Copy, Default, Debug)]
pub struct Bolt {
    /// Its mass over the string's `2Z`, in samples.
    pub mass: f32,
    /// What it loses, in the same.
    pub loss: f32,
    speed: f32,
}

impl Bolt {
    #[inline]
    pub fn push(&mut self, v: f32, give: f32) -> f32 {
        let f =
            (self.mass * (self.speed - v) - self.loss * v) / (1.0 + (self.mass + self.loss) * give);
        self.speed = v + give * f;
        f
    }
}
