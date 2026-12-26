//! **The limiter**: nothing over the ceiling, between the samples either.
//!
//! It hears everything a few milliseconds before it is let out, so it is
//! already turned down when a peak arrives. How high the sound goes *between*
//! its samples is worked out in [`between`], and how far it is turned down for
//! that in [`hold`], where it also says why nothing gets past.
//!
//! What is not over the ceiling is not touched: with no gain given, the samples
//! that come out are the ones that went in, to the bit, [`Limiter::latency`]
//! samples later. The latency is the same whatever is set, because it is asked
//! for once.
//!
//! It adds no dither. The one place this program makes sixteen bits out of its
//! own (writing a WAV) dithers there, and twice is worse than once.

use std::sync::Arc;

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind, Watch};

use self::between::{heights, shave, Between, Four, CHUNK, CLIPS, MEASURES};
use self::hold::{Holds, Way};
use super::common::{Glide, Pace};
use super::level::{self, exp2, lin, log2, Line, PAD, ROUND};
use crate::LoudnessMeter;

pub mod between;
pub mod hold;
mod presets;
pub use presets::presets;

/// Readings a second told to whoever is watching.
pub const READINGS: f32 = 250.0;
/// What is in one, in order: the loudest sample in, before any gain, and out;
/// the gain of the left and of the right at its lowest; what the soft clip took
/// off; the loudness out over the last three seconds and since it was last
/// begun again, in LUFS; and the highest between the samples since then. All
/// but the loudness in dB.
pub const WIDTH: usize = 8;
/// The quietest level told, in dB.
pub const FLOOR: f32 = -90.0;

/// The longest look-ahead, in ms, which is what the latency is made of.
const LONGEST: f32 = 5.0;
/// The shortest that is used, whatever is asked for: a gain that moves faster
/// than this puts back peaks of its own between the samples.
const SHORTEST: f32 = 0.5;
/// How long going from one look-ahead or character to another takes, in
/// seconds.
const OVER: f32 = 0.03;

pub fn make() -> Box<dyn Plugin> {
    Box::new(Limiter::new())
}

/// How it goes about it: the numbers behind a name. Shares, but for the
/// milliseconds.
struct Character {
    /// How much of the look-ahead it uses.
    ahead: f32,
    /// How long it stays down after a peak, in ms. Longer than half a turn of
    /// the lowest note, and the note is not bent.
    hold: f32,
    /// How much faster than the release it lets go when that is left to it.
    quick: f32,
    /// And how much of how far down it has been on the whole it stays down.
    leans: f32,
    /// How long that takes to gather, in ms, and how many times the release to
    /// go.
    gathers: f32,
    goes: f32,
}

const CHARACTERS: [Character; 3] = [
    // Turned down gently and as a whole, and steady across a bass note.
    Character {
        ahead: 1.0,
        hold: 10.0,
        quick: 0.8,
        leans: 0.9,
        gathers: 120.0,
        goes: 8.0,
    },
    // A short dip for a drum, and what is under it is let be.
    Character {
        ahead: 0.5,
        hold: 2.0,
        quick: 0.3,
        leans: 0.6,
        gathers: 250.0,
        goes: 4.0,
    },
    // Hardly longer than the peak itself: the loudest, and the roughest.
    Character {
        ahead: 0.3,
        hold: 0.0,
        quick: 0.1,
        leans: 0.35,
        gathers: 400.0,
        goes: 2.0,
    },
];

/// What a sound this loud is turned down by, in dB: what the picture draws.
pub fn over(level: f32, gain: f32, ceiling: f32) -> f32 {
    (level + gain - ceiling).max(0.0)
}

/// What is left of something a sample later that is gone in `ms`.
fn pole(ms: f32, sr: f32) -> f64 {
    (-1.0 / (f64::from(ms) * 0.001 * f64::from(sr)).max(1.0)).exp()
}

/// One side's sound on its way through.
struct Side {
    /// With its gain, as it came.
    fed: Line,
    /// What the soft clip takes off it, at four times the rate.
    shaved: [Line; 4],
    /// Clipped, and waiting to be heard.
    held: Line,
    /// The last place before the next chunk, if it was worked out.
    last: Option<f32>,
}

impl Side {
    fn new(keep: usize) -> Self {
        Self {
            fed: Line::new(keep),
            shaved: [(); 4].map(|_| Line::new(SHAVED)),
            held: Line::new(keep),
            last: None,
        }
    }
}

/// How late the clip is done and how late it is known how high the line goes,
/// in samples.
const CLIPPED: usize = 2 * CLIPS - 1;
const KNOWN: usize = MEASURES;
/// Samples there must be before a chunk to do either.
const BEFORE: usize = Between::<MEASURES>::BEFORE;
const SHAVED: usize = Between::<CLIPS>::BEFORE;

pub struct Limiter {
    sr: f32,
    gain_db: f32,
    ceiling_db: f32,
    release_ms: f32,
    auto: bool,
    ahead_ms: f32,
    character: usize,
    link_pc: f32,
    clips: bool,
    clip_db: f32,
    difference: bool,
    matched: bool,

    /// Gain, ceiling, how much both sides are one, the clip's top as a share of
    /// the ceiling, whether it clips, whether the difference is heard, and what
    /// the result is heard at: where each is now.
    at: [Glide; 7],
    pace: Pace,
    clipper: Between<CLIPS>,
    between: Between<MEASURES>,
    longest: usize,
    sides: [Side; 2],
    /// The ceilings the sound that is waiting was measured against.
    ceilings: Line,
    holds: Holds,
    /// Samples since the clip took anything.
    whole: usize,
    four: Four,
    report: Report,
}

impl Limiter {
    pub const GAIN: u32 = 0;
    pub const CEILING: u32 = 1;
    pub const RELEASE: u32 = 10;
    pub const AUTO: u32 = 11;
    pub const AHEAD: u32 = 12;
    pub const CHARACTER: u32 = 13;
    pub const LINK: u32 = 20;
    pub const CLIP: u32 = 30;
    pub const CLIP_OVER: u32 = 31;
    pub const LISTEN: u32 = 40;
    pub const MATCH: u32 = 41;

    pub const CHARACTERS: [&'static str; 3] = ["Clean", "Punch", "Loud"];

    pub fn new() -> Self {
        let sr = 48_000.0;
        let mut out = Self {
            sr,
            gain_db: 0.0,
            ceiling_db: -1.0,
            release_ms: 100.0,
            auto: true,
            ahead_ms: LONGEST,
            character: 0,
            link_pc: 100.0,
            clips: false,
            clip_db: 3.0,
            difference: false,
            matched: false,
            at: [Glide::at(0.0); 7],
            pace: Pace::default(),
            clipper: Between::new(),
            between: Between::new(),
            longest: 1,
            sides: [(); 2].map(|_| Side::new(BEFORE)),
            ceilings: Line::new(1),
            holds: Holds::new(1, 1, 1, Way::default()),
            whole: usize::MAX / 2,
            four: Four::new(),
            report: Report::new(sr),
        };
        out.build();
        out
    }

    /// Everything that depends on the rate.
    fn build(&mut self) {
        let sr = self.sr;
        self.longest = (LONGEST * 0.001 * sr).round() as usize;
        let keep = self.longest + CLIPPED + KNOWN + CHUNK;
        self.sides = [(); 2].map(|_| Side::new(keep));
        self.ceilings = Line::new(self.longest + CHUNK);
        let hold = CHARACTERS.iter().fold(0.0f32, |m, c| m.max(c.hold));
        let hold = (hold * 0.001 * sr).ceil() as usize + 1;
        self.holds = Holds::new(self.longest, hold, (OVER * sr) as usize, self.way());
        self.whole = usize::MAX / 2;
        self.pace.prepare(sr);
        self.aim();
        self.ceilings.fill(self.at[1].now());
    }

    fn way(&self) -> Way {
        let c = &CHARACTERS[self.character];
        let long = |ms: f32| (ms * 0.001 * self.sr).round() as usize;
        let ahead = long((self.ahead_ms * c.ahead).max(SHORTEST)).min(self.longest);
        let hold = long(c.hold);
        match self.auto {
            false => Way {
                ahead,
                hold,
                back: pole(self.release_ms, self.sr),
                slow: [0.0; 2],
                leans: 0.0,
            },
            true => Way {
                ahead,
                hold,
                back: pole(self.release_ms * c.quick, self.sr),
                slow: [c.gathers, self.release_ms * c.goes].map(|ms| 1.0 - pole(ms, self.sr)),
                leans: f64::from(c.leans),
            },
        }
    }

    fn aim(&mut self) {
        let over = self.pace.over();
        let to = [
            lin(self.gain_db),
            lin(self.ceiling_db),
            self.link_pc / 100.0,
            lin(self.clip_db),
            self.clips as u8 as f32,
            self.difference as u8 as f32,
            match self.matched {
                true => lin(-self.gain_db),
                false => 1.0,
            },
        ];
        for (at, to) in self.at.iter_mut().zip(to) {
            at.go(to, over);
        }
    }

    /// Up to [`CHUNK`] samples.
    fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let whole = n + self.longest - 1 + KNOWN + CLIPPED;
        let [gain, ceiling, link, ..] = &mut self.at;
        let gains = each(gain, n);
        let ceilings = each(ceiling, n);
        let links = each(link, n);
        for (side, x) in self.sides.iter_mut().zip([&*l, &*r]) {
            for ((fed, x), g) in side.fed.more(n).iter_mut().zip(x).zip(&gains) {
                // What is not a number would never leave.
                *fed = if x.abs() < 1e9 { x * g } else { 0.0 };
            }
        }
        self.ceilings.more(n).copy_from_slice(&ceilings[..n]);
        self.clip(n, &ceilings);

        let mut over = false;
        let mut need = [[0.0f32; CHUNK + PAD]; 2];
        for (side, need) in self.sides.iter_mut().zip(&mut need) {
            over |= measure(&self.between, &mut self.four, side, &ceilings, n, need);
        }
        let heard = &self.ceilings.since(self.longest - 1 + n)[..n];
        let mut least = [0.0f32; 2];
        if over || !self.holds.rests() {
            let mut down = [[0.0f32; CHUNK]; 2];
            for i in 0..n {
                let [a, b] = [need[0][i], need[1][i]];
                let top = if a > b { a } else { b };
                let one = [a, b].map(|x| x + (top - x) * links[i]);
                [down[0][i], down[1][i]] = self.holds.step(one);
            }
            for (s, out) in [&mut *l, &mut *r].into_iter().enumerate() {
                least[s] = level::peak(&down[s][..n]);
                let held = &self.sides[s].held.since(whole - CLIPPED)[..n];
                for i in 0..n {
                    let y = held[i] * exp2(-down[s][i]);
                    let top = heard[i];
                    let y = if y > top { top } else { y };
                    out[i] = if y < -top { -top } else { y };
                }
            }
        } else {
            for (side, out) in self.sides.iter().zip([&mut *l, &mut *r]) {
                out.copy_from_slice(&side.held.since(whole - CLIPPED)[..n]);
            }
        }
        if self.report.on {
            let fed = [0, 1].map(|s| &self.sides[s].fed.since(whole)[..n]);
            let held = [0, 1].map(|s| &self.sides[s].held.since(whole - CLIPPED)[..n]);
            self.report
                .take(&self.between, self.gain_db, fed, held, [&*l, &*r], least);
        }
        self.listen(l, r, whole);
    }

    /// What is heard, if it is not just the result.
    fn listen(&mut self, l: &mut [f32], r: &mut [f32], whole: usize) {
        let n = l.len();
        let [.., difference, matched] = &mut self.at;
        if [*difference, *matched].iter().all(Glide::still)
            && (difference.now(), matched.now()) == (0.0, 1.0)
        {
            return;
        }
        let (difference, matched) = (each(difference, n), each(matched, n));
        for (side, out) in self.sides.iter().zip([l, r]) {
            let fed = &side.fed.since(whole)[..n];
            for i in 0..n {
                let taken = fed[i] - out[i];
                out[i] = (out[i] + (taken - out[i]) * difference[i]) * matched[i];
            }
        }
    }

    /// From what was fed to what is held, less what the soft clip takes.
    fn clip(&mut self, n: usize, ceilings: &[f32; CHUNK]) {
        let [_, _, _, top, clips, ..] = &mut self.at;
        let (tops, clips) = (each(top, n), each(clips, n));
        // Nothing is on its way out of the filters after this many.
        let mut going = self.whole < SHAVED;
        if clips[..n].iter().any(|c| *c > 0.0) {
            let tops: [f32; CHUNK] = std::array::from_fn(|i| tops[i] * ceilings[i]);
            let lowest = tops[..n].iter().fold(f32::MAX, |m, x| m.min(*x)) * (1.0 - ROUND);
            let mut any = false;
            let mut fours = [(); 2].map(|_| None);
            for (side, new) in self.sides.iter().zip(&mut fours) {
                let from = side.fed.since(SHAVED + n);
                if level::peak(&from[..SHAVED + n]) * self.clipper.most > lowest {
                    self.clipper.up(from, n, &mut self.four);
                    any |= shave(&mut self.four, &tops, n);
                    *new = Some(self.four.clone());
                }
            }
            if any || going {
                for (side, new) in self.sides.iter_mut().zip(&fours) {
                    for (p, line) in side.shaved.iter_mut().enumerate() {
                        match new {
                            Some(four) => line.more(n).copy_from_slice(&four.0[p][..n]),
                            None => line.more(n).fill(0.0),
                        }
                    }
                }
            }
            going |= any;
            self.whole = if any { 0 } else { self.whole.saturating_add(n) };
        } else if going {
            for line in self.sides.iter_mut().flat_map(|s| &mut s.shaved) {
                line.more(n).fill(0.0);
            }
            self.whole += n;
        }
        for side in &mut self.sides {
            let fed = side.fed.since(CLIPPED + n);
            let held = side.held.more(n);
            held.copy_from_slice(&fed[..n]);
            if going {
                let mut off = [0.0; CHUNK + PAD];
                let four = [0, 1, 2, 3].map(|p| side.shaved[p].since(SHAVED + n));
                self.clipper.down(four, n, &mut off);
                for ((x, off), much) in held.iter_mut().zip(&off).zip(&clips) {
                    *x += off * much;
                }
            }
        }
    }
}

/// The next `n` values of a glide.
fn each(at: &mut Glide, n: usize) -> [f32; CHUNK] {
    let mut out = [at.now(); CHUNK];
    if !at.still() {
        out[..n].iter_mut().for_each(|x| *x = at.next());
    }
    out
}

/// How far each sample of one side, and the line up to the next, is over the
/// ceiling, in octaves. Whether any was.
fn measure(
    between: &Between<MEASURES>,
    four: &mut Four,
    side: &mut Side,
    ceilings: &[f32; CHUNK],
    n: usize,
    need: &mut [f32; CHUNK + PAD],
) -> bool {
    /// As good as at it.
    const NEAR: f32 = 1.0 + 1e-5;
    /// And a little further down than it need be, in octaves, for the rounding.
    const SURE: f32 = 3e-4;
    let from = side.held.since(BEFORE + n + 1);
    let lowest = ceilings[..n].iter().fold(f32::MAX, |m, x| m.min(*x));
    if level::peak(&from[..BEFORE + n + 1]) * between.most <= lowest {
        side.last = None;
        return false;
    }
    let last = side.last.unwrap_or_else(|| {
        between.up(from, 1, four);
        four.0[3][0]
    });
    let from = &from[1..];
    between.up(from, n, four);
    side.last = Some(four.0[3][n - 1]);
    let mut squares = [0.0; CHUNK + PAD];
    heights(four, last, &from[MEASURES..], n, &mut squares);
    let mut any = 0.0f32;
    for i in 0..n {
        let by = squares[i] / (ceilings[i] * ceilings[i]);
        let down = 0.5 * log2(by) + SURE;
        need[i] = if by > NEAR { down } else { 0.0 };
        any += need[i];
    }
    any > 0.0
}

/// What is told to a watcher, a few hundred times a second whatever the block
/// is, and how loud it has been while it was watched.
struct Report {
    watch: Arc<Watch>,
    on: bool,
    step: usize,
    left: usize,
    /// The loudest in, in before the clip took anything, after, and out.
    peaks: [f32; 3],
    down: [f32; 2],
    meter: LoudnessMeter,
    /// The end of what came out, to work out the line through it.
    out: [Line; 2],
    four: Four,
    highest: f32,
    asked: u32,
}

impl Report {
    fn new(sr: f32) -> Self {
        let mut out = Self {
            watch: Watch::new(WIDTH),
            on: false,
            step: 1,
            left: 1,
            peaks: [0.0; 3],
            down: [0.0; 2],
            meter: LoudnessMeter::new(),
            out: [(); 2].map(|_| Line::new(BEFORE + CHUNK)),
            four: Four::new(),
            highest: 0.0,
            asked: 0,
        };
        out.prepare(sr);
        out
    }

    fn prepare(&mut self, sr: f32) {
        self.step = ((sr / READINGS) as usize).max(1);
        self.meter.prepare(sr);
        self.begin_again();
        self.begin();
    }

    fn begin_again(&mut self) {
        self.meter.reset();
        self.highest = 0.0;
        self.out.iter_mut().for_each(|line| line.fill(0.0));
    }

    fn begin(&mut self) {
        self.left = self.step;
        self.peaks = [0.0; 3];
        self.down = [0.0; 2];
    }

    /// Before a block: whether anybody is looking, and what they ask.
    fn look(&mut self) {
        let was = std::mem::replace(&mut self.on, self.watch.on());
        let asked = self.watch.asked();
        if self.on && (!was || asked != self.asked) {
            self.begin_again();
        }
        self.asked = asked;
    }

    /// How many of `n` belong to the reading being made.
    fn room(&self, n: usize) -> usize {
        match self.on {
            true => n.min(self.left),
            false => n,
        }
    }

    fn take(
        &mut self,
        between: &Between<MEASURES>,
        gain_db: f32,
        fed: [&[f32]; 2],
        held: [&[f32]; 2],
        out: [&[f32]; 2],
        down: [f32; 2],
    ) {
        let n = out[0].len();
        for (most, sides) in self.peaks.iter_mut().zip([fed, held, out]) {
            *most = sides.iter().fold(*most, |m, x| m.max(level::peak(x)));
        }
        for (d, now) in self.down.iter_mut().zip(down) {
            *d = d.max(now);
        }
        for (l, r) in out[0].iter().zip(out[1]) {
            self.meter.push(*l, *r);
        }
        for (line, out) in self.out.iter_mut().zip(out) {
            line.more(n).copy_from_slice(out);
            let from = line.since(BEFORE + n + 1);
            let most = level::peak(&from[..BEFORE + n + 1]) * between.most;
            if most * most > self.highest {
                let mut squares = [0.0; CHUNK + PAD];
                between.up(from, 1, &mut self.four);
                let last = self.four.0[3][0];
                between.up(&from[1..], n, &mut self.four);
                heights(&self.four, last, &from[1 + MEASURES..], n, &mut squares);
                self.highest = squares[..n].iter().fold(self.highest, |m, x| m.max(*x));
            }
        }
        self.left -= n;
        if self.left == 0 {
            let db = |x: f32| level::db(x).max(FLOOR);
            let [fed, held, out] = self.peaks.map(db);
            let [l, r] = self.down.map(|d| -level::DB * d);
            self.watch.tell(&[
                (fed - gain_db).max(FLOOR),
                out,
                l,
                r,
                (held - fed).min(0.0),
                self.meter.lufs_short(),
                self.meter.lufs_integrated(),
                db(self.highest.sqrt()),
            ]);
            self.begin();
        }
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Limiter {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Limiter"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.sr = sr.max(1_000.0);
        self.build();
        self.report.prepare(self.sr);
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        self.report.look();
        let n = l.len().min(r.len());
        let mut from = 0;
        while from < n {
            let to = from + self.report.room((n - from).min(CHUNK));
            self.run(&mut l[from..to], &mut r[from..to]);
            from = to;
        }
        self.pace.begun();
    }

    fn latency(&self) -> u32 {
        (self.longest - 1 + KNOWN + CLIPPED) as u32
    }

    fn params(&self) -> Vec<ParamInfo> {
        let new = |id, name: &str, min, max, value, default| {
            ParamInfo::new(id, name, min, max, value).with_default(default)
        };
        let choice = |id, name: &str, names: &[&str], value: usize, default: f32| {
            ParamInfo::choice(id, name, names, value as f32).with_default(default)
        };
        let off_on = ["Off", "On"];
        let mut out = Vec::new();
        let mut section = |name: &str, all: Vec<ParamInfo>| {
            out.extend(all.into_iter().map(|p| p.in_section(name)));
        };
        section(
            "Level",
            vec![
                new(Self::GAIN, "gain dB", -12.0, 24.0, self.gain_db, 0.0),
                new(
                    Self::CEILING,
                    "ceiling dBTP",
                    -12.0,
                    0.0,
                    self.ceiling_db,
                    -1.0,
                ),
            ],
        );
        section(
            "Time",
            vec![
                new(
                    Self::RELEASE,
                    "release ms",
                    5.0,
                    1_000.0,
                    self.release_ms,
                    100.0,
                )
                .log(),
                choice(Self::AUTO, "auto release", &off_on, self.auto as usize, 1.0),
                new(
                    Self::AHEAD,
                    "look-ahead ms",
                    0.5,
                    LONGEST,
                    self.ahead_ms,
                    LONGEST,
                )
                .log(),
                choice(
                    Self::CHARACTER,
                    "character",
                    &Self::CHARACTERS,
                    self.character,
                    0.0,
                ),
            ],
        );
        section(
            "Stereo",
            vec![new(
                Self::LINK,
                "stereo link %",
                0.0,
                100.0,
                self.link_pc,
                100.0,
            )],
        );
        section(
            "Soft clip",
            vec![
                choice(Self::CLIP, "soft clip", &off_on, self.clips as usize, 0.0),
                new(
                    Self::CLIP_OVER,
                    "clip above ceiling dB",
                    0.0,
                    12.0,
                    self.clip_db,
                    3.0,
                ),
            ],
        );
        section(
            "Listen",
            vec![
                choice(
                    Self::LISTEN,
                    "listen to",
                    &["Result", "What is taken"],
                    self.difference as usize,
                    0.0,
                ),
                choice(
                    Self::MATCH,
                    "at the level it came in",
                    &off_on,
                    self.matched as usize,
                    0.0,
                ),
            ],
        );
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        let on = value >= 0.5;
        match id {
            Self::GAIN => self.gain_db = value.clamp(-12.0, 24.0),
            Self::CEILING => self.ceiling_db = value.clamp(-12.0, 0.0),
            Self::RELEASE => self.release_ms = value.clamp(5.0, 1_000.0),
            Self::AUTO => self.auto = on,
            Self::AHEAD => self.ahead_ms = value.clamp(0.5, LONGEST),
            Self::CHARACTER => self.character = (value.max(0.0).round() as usize).min(2),
            Self::LINK => self.link_pc = value.clamp(0.0, 100.0),
            Self::CLIP => self.clips = on,
            Self::CLIP_OVER => self.clip_db = value.clamp(0.0, 12.0),
            Self::LISTEN => self.difference = on,
            Self::MATCH => self.matched = on,
            _ => return,
        }
        match id {
            Self::RELEASE | Self::AUTO | Self::AHEAD | Self::CHARACTER => {
                self.holds.go(self.way(), self.pace.over() == 0);
            }
            _ => self.aim(),
        }
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.report.watch))
    }
}
