//! **A recording played at another speed than its pitch**, as it goes.
//!
//! Where the song has got to in the recording ([`Voice::at`](super::voice)) goes at
//! its own speed, and what is heard is read from near there at the speed of its pitch.
//! The two drift apart, so every now and then the reading goes on from somewhere else,
//! with a fade from the one to the other. All of the art is in where and when:
//!
//! * **Where** the recording goes on most like it would have, which is looked for some
//!   milliseconds either side: a wave is joined on to the same place in another wave.
//! * **What is struck** is heard once, at its time and whole. It is found a little ahead
//!   of the reading. The reading never runs into a hit before its time, but goes back and
//!   over what is before it; and when its time comes it begins on it, at once.
//!
//! At its own speed and its own pitch nothing drifts, nothing is joined, and a note is the
//! recording to the last bit.
//!
//! Every place here is counted from where the song is, in the recording's samples.

use super::play::Ready;
use super::seam::STEP;

/// How long a hit's own beginning is left alone after it, in seconds, and how long before
/// it the reading begins.
const STRUCK: f32 = 0.035;
const BEFORE: f32 = 0.002;
/// How long the fade into a hit takes, and the shortest and longest of the others.
const QUICK: f32 = 0.002;
const FADES: (f32, f32) = (0.004, 0.025);
/// How far either side a like place is looked for, and how much of it has to be alike.
const AROUND: f32 = 0.012;
const LONG: f32 = 0.02;
/// Nearer than this to where it should be, it stays as it is.
const NEAR: f64 = 0.5;

/// How often a second it is looked at whether something is struck.
const FRAMES: f32 = 750.0;
/// How many of those go by between one hit and the next, at least.
const APART: u32 = 30;
/// Those a hit has to be louder than, and by how much (in power).
const PAST: usize = 20;
const LOUDER: f32 = 4.0;
/// Softer than this is not a hit (the mean of the squares).
const FLOOR: f32 = 1e-7;
/// The most of them looked at in a step.
const AT_ONCE: usize = 12;
/// The most hits that are known beforehand.
const KNOWN: usize = 4;

/// Room for what is compared.
const ROOM: usize = 768;

/// Where the reading is, and what is known of what comes.
#[derive(Clone, Copy, Debug)]
pub struct Laid {
    on: bool,
    /// Where what is heard is read, and what is fading away.
    heads: [f64; 2],
    /// How much of the first there is, and how much more in a step.
    fade: (f32, f32),
    /// How alike the two are, from 0 to 1.
    like: f32,
    /// Seconds until the next join, if there has to be one.
    left: f32,
    /// What is struck, in order.
    hits: [f64; KNOWN],
    found: usize,
    /// The last one that was heard: nothing goes back to before its beginning is over.
    last: f64,
    /// How far it has been listened to, and how loud it was there: all of it, and what is
    /// high.
    seen: f64,
    past: [[f32; 2]; PAST],
    frames: u32,
    quiet: u32,
}

/// What a step is to be made of: where each of the two is read, and how loud it is at both
/// ends.
pub struct Joined {
    pub heads: [f64; 2],
    pub gains: [[f32; 2]; 2],
}

/// How fast it goes, a sample of output: in the recording, and in what is heard.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    pub along: f64,
    pub pitch: f64,
    /// The recording's samples in a second of it, and the output's.
    pub own: f32,
    pub rate: f32,
    /// Seconds from one join to the next.
    pub grain: f32,
}

impl Laid {
    pub const NONE: Self = Self {
        on: false,
        heads: [0.0; 2],
        fade: (1.0, 0.0),
        like: 1.0,
        left: 0.0,
        hits: [0.0; KNOWN],
        found: 0,
        last: 0.0,
        seen: 0.0,
        past: [[0.0; 2]; PAST],
        frames: 0,
        quiet: 0,
    };

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// On, from where the note is, with its first join a part of a grain `later`, so that
    /// those of a chord are not all at once; or off, and by how far the note is to move to be where it
    /// was heard.
    pub fn turn(&mut self, on: bool, later: f32) -> f64 {
        let was = std::mem::replace(self, Self { on, left: later, ..Self::NONE });
        match was.on && !on {
            true => was.heads[0],
            false => {
                if was.on {
                    *self = was;
                }
                0.0
            }
        }
    }

    /// What the next [`STEP`] samples are read from. `of` gives what the recording is at
    /// some samples from where the song is, `stop` is how far it is to its end.
    pub fn join(&mut self, pace: &Pace, of: &impl Fn(i64, usize, &mut [f32]), stop: Option<f64>) -> Joined {
        let (pitch, along) = (pace.pitch, pace.along);
        let step = STEP as f64;
        // In the recording's samples, for as long as a grain is heard.
        let travel = f64::from(pace.grain * pace.rate) * pitch;
        self.listen(pace, of, travel.max(0.0) + self.heads[0].max(0.0));

        let before = f64::from(BEFORE * pace.own);
        let now = self.hits[..self.found].iter().copied().find(|h| h - before < along * step);
        if let Some(hit) = now {
            // Its time has come. If the reading is there as well, it is heard already.
            self.found -= 1;
            self.hits.rotate_left(1);
            if (self.heads[0]).abs() > NEAR.max(along.max(pitch) * 2.0) || self.fade.0 < 1.0 {
                self.go_to((hit - before).min(0.0).max(-before), QUICK, 0.0, pace);
            }
            self.left = STRUCK.max(pace.grain);
            self.last = hit;
        } else if self.fade.0 >= 1.0 {
            let wall = self.hits[..self.found].first().map(|h| h - before);
            let wall = [wall, stop].into_iter().flatten().fold(f64::INFINITY, f64::min);
            let fade = (pace.grain * 0.4).clamp(FADES.0, FADES.1);
            // Between two hits near each other there may not be room for that.
            let first = self.last + f64::from(STRUCK * pace.own);
            let out = f64::from(pace.rate) * pitch;
            let fade = fade.min(((wall - first) / (3.0 * out)) as f32).max(FADES.0);
            let over = f64::from(fade) * out;
            let runs = self.heads[0] + over + pitch * step >= wall;
            let drift = pace.grain * pace.rate * (pitch - along) as f32;
            let strays = self.left <= 0.0
                && (self.heads[0].abs() > NEAR.max(f64::from(drift.abs()) * 0.5) || drift.abs() > 1.0);
            if runs && along < pitch || strays {
                // It is to be where the song is when half of it has been heard, and not to
                // come to the hit.
                let to = -0.5 * f64::from(drift);
                let to = to.min(wall - travel.max(2.0 * over));
                let (to, like) = self.like(pace, of, to, [first, wall - 2.0 * over]);
                if (to - self.heads[0]).abs() > NEAR {
                    self.go_to(to, fade, like, pace);
                }
                self.left = pace.grain;
            }
        }

        let from = self.fade.0;
        self.fade.0 = (from + self.fade.1).min(1.0);
        let heads = self.heads;
        let gains = [self.gains(from), self.gains(self.fade.0)];
        let (by, on) = ((pitch - along) * step, along * step);
        self.heads[0] += by;
        self.heads[1] += by;
        self.hits[..self.found].iter_mut().for_each(|h| *h -= on);
        self.seen -= on;
        self.last -= on;
        self.left -= STEP as f32 / pace.rate;
        Joined {
            heads,
            gains: [0, 1].map(|c| [gains[0][c], gains[1][c]]),
        }
    }

    fn go_to(&mut self, to: f64, fade: f32, like: f32, pace: &Pace) {
        self.heads = [to, self.heads[0]];
        self.fade = (0.0, STEP as f32 / (fade * pace.rate).max(STEP as f32));
        self.like = like;
    }

    /// How loud each of the two is, `w` of the way from one to the other: as loud together
    /// as either, however alike they are.
    fn gains(&self, w: f32) -> [f32; 2] {
        if w >= 1.0 {
            return [1.0, 0.0];
        }
        let a = w * w * (3.0 - 2.0 * w);
        let b = 1.0 - a;
        let both = (a * a + b * b + 2.0 * a * b * self.like).sqrt();
        [a / both, b / both]
    }

    /// The place near `to` that is most like what would come next, between two others, and
    /// how alike they are.
    fn like(
        &self,
        pace: &Pace,
        of: &impl Fn(i64, usize, &mut [f32]),
        to: f64,
        [least, most]: [f64; 2],
    ) -> (f64, f32) {
        // First of every few samples, and then of each.
        let around = (AROUND * pace.own) as i64;
        let alike = (LONG * pace.own) as usize;
        let every = (alike + 2 * around as usize).div_ceil(ROOM - 16).max((pace.own / 12_000.0) as usize);
        let long = (alike / every).max(8);
        let wide = (2 * around as usize / every).max(2);
        let (mut next, mut there) = ([0.0f32; ROOM], [0.0f32; ROOM]);
        let head = self.heads[0].round() as i64;
        let first = to.min(most - around as f64).max(least).round() as i64;
        let first = first.min(to.max(least).round() as i64) - around;
        let first = first.max(least.max(-1e9) as i64);
        of(head, every, &mut next[..long]);
        of(first, every, &mut there[..long + wide]);
        let (k, _) = best(&next[..long], &there[..long + wide], 0.02);
        let coarse = first + (k * every) as i64;
        let past = self.heads[0] - head as f64;
        let wide = 2 * every + 2;
        let long = alike.min(ROOM - wide);
        of(head, 1, &mut next[..long]);
        of(coarse - every as i64 - 1, 1, &mut there[..long + wide]);
        let (k, like) = best(&next[..long], &there[..long + wide], 0.0);
        // Between the samples, where the top of the curve through the three about it is.
        let sum = |k: usize| dot(&next[..long], &there[k..k + long]);
        let between = match k > 0 && k < wide {
            true => {
                let (a, b, c) = (sum(k - 1), sum(k), sum(k + 1));
                let bend = a - 2.0 * b + c;
                if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 }
            }
            false => 0.0,
        };
        let at = coarse - every as i64 - 1 + k as i64;
        (at as f64 + f64::from(between) + past, like)
    }

    /// Find what is struck up to `far` from where the song is.
    fn listen(&mut self, pace: &Pace, of: &impl Fn(i64, usize, &mut [f32]), far: f64) {
        let long = ((pace.own / FRAMES) as usize).clamp(8, ROOM - 1);
        if self.frames == 0 {
            self.seen = 0.0;
        }
        // Something that was passed over in one go was not heard.
        self.seen = self.seen.max(-(long as f64));
        for _ in 0..AT_ONCE {
            if self.seen >= far || self.found == KNOWN {
                return;
            }
            let mut x = [0.0f32; ROOM];
            let from = self.seen.round() as i64;
            of(from - 1, 1, &mut x[..long + 1]);
            let (mut all, mut high) = (0.0, 0.0);
            for w in x[..long + 1].windows(2) {
                all += w[1] * w[1];
                high += (w[1] - w[0]) * (w[1] - w[0]);
            }
            let is = [all / long as f32, high / long as f32];
            let most = |c: usize| self.past.iter().map(|p| p[c]).fold(0.0, f32::max);
            let struck = (0..2).any(|c| is[c] > FLOOR && is[c] > LOUDER * most(c));
            self.quiet = self.quiet.saturating_sub(1);
            if struck && self.quiet == 0 && self.frames > 0 {
                self.hits[self.found] = self.seen;
                self.found += 1;
                self.quiet = APART;
            }
            self.past[self.frames as usize % PAST] = is;
            self.frames = self.frames.wrapping_add(1).max(1);
            self.seen += long as f64;
        }
    }
}

/// Where in `there` it is most like `next`, and how alike: 1 is the same, 0 nothing to do
/// with it, or the other way up. One further from the middle has to be better by up to
/// `near`.
fn best(next: &[f32], there: &[f32], near: f32) -> (usize, f32) {
    let n = next.len();
    let own: f32 = next.iter().map(|x| x * x).sum();
    let places = there.len() - n;
    let mut loud: f32 = there[..n].iter().map(|x| x * x).sum();
    let middle = places / 2;
    let mut best = (middle, f32::MIN);
    for k in 0..=places {
        let sum = dot(next, &there[k..k + n]);
        let far = k.abs_diff(middle) as f32 / places.max(1) as f32;
        let like = sum / (own * loud.max(0.0)).sqrt().max(1e-9) - near * far;
        if like > best.1 {
            best = (k, like);
        }
        if k < places {
            loud += there[k + n] * there[k + n] - there[k] * there[k];
        }
    }
    (best.0, best.1.clamp(0.0, 1.0))
}

/// In eight sums side by side, which can be done at once.
#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0.0f32; 8];
    let (a8, b8) = (a.chunks_exact(8), b.chunks_exact(8));
    let rest: f32 = a8.remainder().iter().zip(b8.remainder()).map(|(x, y)| x * y).sum();
    for (a, b) in a8.zip(b8) {
        for k in 0..8 {
            sums[k] += a[k] * b[k];
        }
    }
    sums.iter().sum::<f32>() + rest
}

/// Both sides of `ready` together, `every` so many samples, from `from` on; round its loop
/// if `round`, and `gone` if it has been round before.
pub fn heard(ready: &Ready, round: bool, gone: bool, from: i64, every: usize, out: &mut [f32]) {
    let stereo = ready.levels.stereo();
    let sides = ready.levels.both(0);
    let long = sides[0].len() as i64;
    let until = from + (out.len() * every) as i64;
    let seam = ready.seam.as_deref().filter(|_| round);
    let plain = seam.is_none_or(|s| until <= s.from && (!gone || from >= s.to - s.long));
    if plain && from >= 0 && until <= long {
        let side = |c: usize| &sides[c][from as usize..until as usize];
        match stereo {
            true => {
                let (l, r) = (side(0).iter().step_by(every), side(1).iter().step_by(every));
                out.iter_mut().zip(l.zip(r)).for_each(|(o, (l, r))| *o = 0.5 * (l + r));
            }
            false => out.iter_mut().zip(side(0).iter().step_by(every)).for_each(|(o, x)| *o = *x),
        }
        return;
    }
    for (k, o) in out.iter_mut().enumerate() {
        let at = from + (k * every) as i64;
        let (sides, at) = match seam {
            Some(s) => s.sample(at, gone, sides),
            None => (sides, at),
        };
        let one = |c: usize| usize::try_from(at).ok().and_then(|i| sides[c].get(i)).copied().unwrap_or(0.0);
        *o = match stereo {
            true => 0.5 * (one(0) + one(1)),
            false => one(0),
        };
    }
}
