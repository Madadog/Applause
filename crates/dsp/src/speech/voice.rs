//! **One voice**: it has a line to say, knows where in it it is, and keeps the
//! time and the pitch for whichever generator makes the sound.
//!
//! # Time
//!
//! A line that is spoken goes from one end to the other at the lengths it was
//! given, which the speed and the length it has to fit have been worked into
//! ([`stretch`]). In one that is sung there is a vowel that is *held*: the
//! consonants in front of it are over when it begins, it goes on until the note
//! ends, and what is left of the syllable comes after. If it is known when the
//! note ends, what is left is over by then.
//!
//! # One voice after another
//!
//! When a note follows straight on from another the same voice sings both
//! ([`Voice::sing_on`]): the mouth goes from the last sound of one to the first
//! of the next and the pitch glides. That is the difference between a singer and
//! a row of syllables.

use applause_speech::voice::OWN;
use applause_speech::{Bend, Body, Kind, Line, Now, Phone, Phoneme, Speaks};

use super::clock::{self, Clock};
use super::mouth;
use super::params::{Fit, Settings};
use super::people::way::Way;
use super::people::{flesh, People, Pose};
use super::source::Noise;
use super::throat::Throat;

/// How often a generator is told where it is: every so many seconds.
const TELL: f32 = 0.0025;
/// How long a voice that has to go is given.
const CUT: f32 = 0.006;

/// What a voice is started with.
#[derive(Clone, Copy)]
pub struct Start<'a> {
    pub phones: &'a [Phone],
    pub melody: &'a [Bend],
    /// The vowel to hold, for one that sings.
    pub hold: Option<usize>,
    pub pitch: u8,
    pub velocity: f32,
    /// Seconds the note lasts, if that is known; counted from when its vowel
    /// begins.
    pub lasts: Option<f32>,
    /// Seconds there are for what comes before the vowel.
    pub room: f32,
    /// Semitones the pitch comes from.
    pub from: Option<f32>,
    /// Which of the singers of a note this is, and of how many.
    pub singer: (usize, usize),
    /// Semitones between the key and the one its phrase is at home on, for one
    /// that speaks.
    pub moved: f32,
    /// Another note follows straight on from it.
    pub followed: bool,
    /// How many of the seconds before its time it is begun are for those who are
    /// late.
    pub early: f32,
    /// The note that comes after it, and how many seconds after the vowel
    /// begins.
    pub next: Option<(f32, u8)>,
}

/// Everything there is to know that is the same for every voice.
pub struct Frame<'a> {
    pub s: &'a Settings,
    pub sr: f32,
    /// Semitones.
    pub bend: f32,
    pub wheel: f32,
}

pub struct Voice {
    throat: Throat,
    /// Whoever sings, if it is people.
    people: People,
    clock: Clock,
    told: Told,
    /// The generator that spoke last.
    spoke: usize,
    active: bool,
    /// Which of them it is, for stealing: the higher the newer.
    pub born: u64,
    pub pitch: u8,
    /// The key is up.
    pub released: bool,
    /// Held by the pedal.
    pub kept: bool,
    /// Samples since the key came up.
    pub since: u32,
    /// The note it is singing, as the song has it.
    pub note: Option<(u64, u8)>,
    /// Which singer of its note.
    pub singer: usize,
    pan: [f32; 2],
    left: f32,
    noise: Noise,
}

/// Where the line is, and how it is said: what the generator is told.
struct Told {
    phones: Vec<Phone>,
    /// As they were before they were stretched.
    plain: Vec<f32>,
    melody: Vec<Bend>,
    key: u64,
    at: usize,
    into: f32,
    hold: Option<usize>,
    /// Seconds until what is held has to end, if that is known.
    until: f32,
    joined: bool,
    over: bool,
    speed: (f32, Fit),
    lasts: Option<f32>,
    free: bool,
    followed: bool,

    /// Semitones: where it is going, and where it is.
    target: f32,
    now: f32,
    /// Of the melody, rounded off.
    tune: f32,
    scoop: f32,
    /// Seconds since the note began.
    age: f32,
    phase: f32,
    drift: [f32; 3],
    /// This singer's own pitch and throat.
    off: f32,
    size: f32,
    own_bend: f32,
    own_wheel: f32,
    hz: f32,
    /// Loudness: where it is going and where it is.
    gain: f32,
    loud: f32,
    /// What the last sample was multiplied by.
    last: f32,
    /// What is taken off while it fades for good.
    fade: f32,
    fading: f32,
    moved: f32,
    /// Which note it is since the beginning, and the one that comes after it.
    of: u32,
    next: Option<(f32, f32)>,
}

impl Voice {
    pub fn new(n: usize) -> Self {
        let seed = 0x9e37_79b9u32.wrapping_mul(n as u32 + 1);
        Self {
            throat: Throat::new(seed),
            people: People::new(seed),
            clock: Clock::new(),
            told: Told {
                phones: Vec::with_capacity(Line::MOST),
                plain: Vec::with_capacity(Line::MOST),
                melody: Vec::with_capacity(Line::MOST_BENDS),
                key: 0,
                at: 0,
                into: 0.0,
                hold: None,
                until: f32::INFINITY,
                joined: false,
                over: true,
                speed: (1.0, Fit::Itself),
                lasts: None,
                free: true,
                followed: false,
                target: 60.0,
                now: 60.0,
                tune: 0.0,
                scoop: 0.0,
                age: 0.0,
                phase: 0.0,
                drift: [0.0; 3],
                off: 0.0,
                size: 1.0,
                own_bend: 0.0,
                own_wheel: 0.0,
                hz: 100.0,
                gain: 0.0,
                loud: 0.0,
                last: 0.0,
                fade: 1.0,
                fading: 0.0,
                moved: 0.0,
                of: 0,
                next: None,
            },
            spoke: 0,
            active: false,
            born: 0,
            pitch: 0,
            released: false,
            kept: false,
            since: 0,
            note: None,
            singer: 0,
            pan: [1.0; 2],
            left: 0.0,
            noise: Noise::new(n as u32 * 7919 + 17),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// What speaks for it may be another one now, which has to begin.
    pub fn another(&mut self) {
        self.spoke = usize::MAX;
    }

    /// On its way out for good.
    pub fn is_fading(&self) -> bool {
        self.told.fading > 0.0
    }

    /// Where its pitch is now, in semitones.
    pub fn sounding(&self) -> f32 {
        self.told.now
    }

    pub fn expression(&mut self, bend: Option<f32>, wheel: Option<f32>) {
        self.told.own_bend = bend.unwrap_or(self.told.own_bend);
        self.told.own_wheel = wheel.unwrap_or(self.told.own_wheel);
    }

    /// Begin, out of nothing.
    pub fn start(&mut self, f: &Frame<'_>, with: &Start<'_>, file: Option<&mut Box<dyn Speaks>>) {
        self.active = true;
        self.clock.begin();
        self.spoke = f.s.generator.number;
        match &f.s.way {
            Some(_) => self.people.begin(with.early),
            None => self.throat.speaks(self.spoke, file).begin(),
        }
        let t = &mut self.told;
        t.phones.clear();
        t.joined = false;
        t.loud = 0.0;
        t.age = 0.0;
        t.phase = self.noise.white() * 0.5 * f.s.scatter;
        t.drift = std::array::from_fn(|_| self.noise.white().abs());
        t.tune = 0.0;
        self.singer(f, with);
        self.take(f, with);
        let t = &mut self.told;
        t.now = with.from.unwrap_or(t.target);
        t.scoop = f.s.scoop;
    }

    /// Go on from what it is singing to another syllable, without a breath.
    pub fn sing_on(&mut self, f: &Frame<'_>, with: &Start<'_>) {
        let t = &mut self.told;
        // Where the mouth is now is where the new one starts from.
        let last = t.phones.get(t.at).copied();
        t.phones.clear();
        t.phones
            .extend(last.filter(|p| !p.what.is_pause() && !t.over));
        t.joined = true;
        self.people.comes(with.early);
        self.take(f, with);
    }

    /// Go on with the same vowel on another note.
    pub fn slide(&mut self, pitch: u8, lasts: Option<f32>, followed: bool) {
        self.slide_to(pitch, lasts, followed, 0.0, None);
    }

    /// The same, begun `early` seconds before its time, and with a note after it.
    pub fn slide_to(
        &mut self,
        pitch: u8,
        lasts: Option<f32>,
        followed: bool,
        early: f32,
        next: Option<(f32, u8)>,
    ) {
        self.people.comes(early);
        let t = &mut self.told;
        t.of = t.of.wrapping_add(1);
        t.next = next.map(|(s, n)| (s, f32::from(n)));
        t.target = f32::from(pitch);
        t.lasts = lasts;
        t.followed = followed;
        t.until = match lasts {
            Some(s) => (s - coda(t)).max(0.005),
            None => f32::INFINITY,
        };
        t.own_bend = 0.0;
        t.own_wheel = 0.0;
        self.pitch = pitch;
        self.released = false;
        self.since = 0;
    }

    /// Whether the vowel it is holding can still be carried on.
    pub fn is_holding(&self) -> bool {
        self.active && !self.told.over && self.told.hold == Some(self.told.at)
    }

    fn singer(&mut self, f: &Frame<'_>, with: &Start<'_>) {
        let (which, of) = with.singer;
        let t = &mut self.told;
        let side = match of {
            0 | 1 => 0.0,
            _ => 2.0 * which as f32 / (of - 1) as f32 - 1.0,
        };
        let turn = (side * f.s.width + 1.0) * std::f32::consts::FRAC_PI_4;
        self.pan = [turn.cos(), turn.sin()].map(|p| p * std::f32::consts::SQRT_2);
        (t.off, t.size) = (0.0, 1.0);
        if of > 1 {
            let s = f.s.scatter;
            t.off = 0.25 * s * self.noise.white();
            t.size = 1.0 + 0.08 * s * self.noise.white();
            let quiet = 1.0 / (of as f32).sqrt();
            self.pan = self.pan.map(|p| p * quiet);
        }
    }

    /// Take up a new line; what is in `phones` already is where it comes from.
    fn take(&mut self, f: &Frame<'_>, with: &Start<'_>) {
        let t = &mut self.told;
        let from = t.phones.len();
        let room = Line::MOST - from;
        t.phones.extend(with.phones.iter().take(room));
        t.melody.clear();
        let bends = with.melody.iter().take(Line::MOST_BENDS);
        t.melody.extend(bends.map(|b| Bend {
            phone: b.phone + from as u16,
            ..*b
        }));
        t.key = applause_speech::line::key(with.phones, with.melody);
        t.plain.clear();
        t.plain.extend(t.phones.iter().map(|p| p.long));
        t.at = from;
        t.into = 0.0;
        t.over = t.phones.len() == from;
        t.hold = with.hold.map(|h| h + from).filter(|h| *h < t.phones.len());
        t.until = f32::INFINITY;
        t.lasts = with.lasts;
        t.followed = with.followed;
        t.target = f32::from(with.pitch);
        t.moved = with.moved;
        t.of = t.of.wrapping_add(1);
        t.own_bend = 0.0;
        t.own_wheel = 0.0;
        t.fade = 1.0;
        t.fading = 0.0;
        t.free = t.hold.is_none() && f.s.fit == Fit::Itself;
        if let Some(h) = t.hold {
            // What comes before the vowel has so long, and no longer.
            let onset: f32 = t.phones[from..h].iter().map(|p| p.long).sum();
            let squeeze = f.s.consonants.min(with.room / onset.max(1e-3)).max(0.05);
            for p in &mut t.phones[from..h] {
                p.long = (p.long * squeeze).max(0.004);
            }
            for p in &mut t.phones[h + 1..] {
                p.long *= f.s.consonants;
            }
            if let Some(lasts) = with.lasts {
                let onset: f32 = t.phones[from..h].iter().map(|p| p.long).sum();
                let after = coda(t);
                let rings = after <= 0.0 && !with.followed;
                let tail = if rings { f.s.release } else { 0.0 };
                t.until = (onset + lasts - after + tail).max(onset);
            }
            let onset: f32 = t.phones[from..h].iter().map(|p| p.long).sum();
            t.next = with.next.map(|(s, n)| (s + onset, f32::from(n)));
        } else {
            t.next = None;
            t.speed = (0.0, Fit::Itself);
            stretch(t, f.s);
        }
        self.released = false;
        self.kept = false;
        self.since = 0;
        self.pitch = with.pitch;
        self.left = 0.0;
        self.struck(f.s, with.velocity);
    }

    /// How loud it will be, once that is known: a note whose consonants came
    /// before it did.
    pub fn struck(&mut self, s: &Settings, velocity: f32) {
        let v = s.velocity;
        self.told.gain = 1.0 - v + v * velocity * 1.25;
    }

    /// The key is up: finish the syllable, or stop.
    pub fn release(&mut self, s: &Settings) {
        if std::mem::replace(&mut self.released, true) {
            return;
        }
        self.kept = false;
        let t = &mut self.told;
        match t.hold {
            // What is written has its end worked out already.
            Some(_) if t.lasts.is_some() => {}
            // Time for the mouth to get to what is left; or to die away.
            Some(h) => {
                let left = match h + 1 < t.phones.len() {
                    true => 0.04,
                    false => s.release,
                };
                t.until = t.until.min(left);
            }
            None if s.stops => t.fading = 1.0 / (s.release * 0.4).max(CUT),
            None => {}
        }
    }

    /// Be gone, as fast as that can be done without a click.
    pub fn cut(&mut self) {
        self.told.fading = 1.0 / CUT;
        self.released = true;
        self.note = None;
    }

    pub fn silence(&mut self) {
        self.active = false;
        self.note = None;
        self.kept = false;
    }

    /// Add its sound.
    pub fn render(
        &mut self,
        f: &Frame<'_>,
        file: Option<&mut Box<dyn Speaks>>,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        if let Some(way) = &f.s.way {
            return self.live(f, way, l, r);
        }
        let speaks = self.throat.speaks(f.s.generator.number, file);
        if std::mem::replace(&mut self.spoke, f.s.generator.number) != self.spoke {
            speaks.begin();
        }
        let mut body = f.s.body;
        body.size *= self.told.size;
        let rate = speaks
            .rate(&body, &f.s.own)
            .clamp(1000.0, f.sr.min(64_000.0));
        let told = &mut self.told;
        if told.hold.is_none() {
            stretch(told, f.s);
        }
        if self.released {
            self.since = self.since.saturating_add(l.len() as u32);
        }
        let mut y = [0.0f32; 64];
        let step = f64::from(rate) / f64::from(f.sr);
        let many = ((rate * TELL) as usize).clamp(8, clock::MOST);
        let mut g = (told, speaks);
        let mut most = 0.0f32;
        for (l, r) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            let y = &mut y[..l.len()];
            self.clock.run(
                step,
                f.s.steps,
                y,
                &mut g,
                |_| many,
                |(told, speaks), out| told.next(f, &body, rate, *speaks, out),
            );
            for ((l, r), y) in l.iter_mut().zip(r).zip(y) {
                if y.abs() > 1.0 {
                    // Whatever somebody has done to a throat, it goes no
                    // further than this.
                    *y = (1.0 + (y.abs() - 1.0).tanh()).copysign(*y);
                }
                *l += *y * self.pan[0];
                *r += *y * self.pan[1];
                most = most.max(y.abs());
            }
        }
        // What rings on after the last sound is let ring.
        let told = g.0;
        if told.over || told.fade <= 0.0 {
            self.left += l.len() as f32 / f.sr;
            let gone = told.fade <= 0.0 && self.left > 0.004;
            if gone || self.left > 0.03 && most < 2e-5 || self.left > 0.5 {
                self.silence();
            }
        }
    }

    /// [`render`](Self::render), for people: they keep their own time and stand
    /// where they like.
    fn live(&mut self, f: &Frame<'_>, way: &Way, l: &mut [f32], r: &mut [f32]) {
        if std::mem::replace(&mut self.spoke, f.s.generator.number) != self.spoke {
            self.people.begin(0.0);
        }
        self.people.works_at(f.sr);
        let told = &mut self.told;
        if told.hold.is_none() {
            stretch(told, f.s);
        }
        if self.released {
            self.since = self.since.saturating_add(l.len() as u32);
        }
        let seconds = l.len() as f32 / f.sr;
        let mut most = 0.0f32;
        let mut at = 0;
        while at < l.len() {
            if self.people.is_spent() {
                let moment = self.people.moment();
                let pose = told.pose(f, moment);
                self.people.go(pose, way, &f.s.body);
                told.hz = self.people.hz();
            }
            let made = self.people.take(l.len() - at);
            let fades = told.fading / f.sr;
            let (l, r) = (&mut l[at..], &mut r[at..]);
            for ((l, r), y) in l.iter_mut().zip(r).zip(made) {
                told.fade = (told.fade - fades).max(0.0);
                for (to, y) in [l, r].into_iter().zip(y) {
                    // No further than this, whatever somebody has done to a
                    // throat.
                    let y = if y.abs() > 1.0 {
                        (1.0 + (y.abs() - 1.0).tanh()).copysign(*y)
                    } else {
                        *y
                    };
                    most = most.max(y.abs());
                    *to += y * told.fade;
                }
            }
            at += made.len();
        }
        if told.over || told.fade <= 0.0 {
            self.left += seconds;
            let late = self.people.latest();
            let gone = told.fade <= 0.0 && self.left > 0.004;
            if gone || self.left > late + 0.03 && most < 2e-5 || self.left > late + 0.5 {
                self.silence();
            }
        }
    }

    /// What its generator has to show.
    pub fn show(
        &mut self,
        number: usize,
        file: Option<&mut Box<dyn Speaks>>,
        to: &mut [f32],
    ) -> usize {
        if number >= super::people::way::PERSON && number != super::throat::FROM_FILE {
            let seen = self.people.seen();
            return super::show(&seen.frame, seen.frame.voice * seen.loud, to);
        }
        let n = self.throat.speaks(number, file).show(to);
        let t = &self.told;
        if n > 0 || t.over {
            return n;
        }
        // One that does not say: where a mouth would be for what it is on.
        let frame = mouth::frame(&Now {
            phones: &t.phones,
            melody: &t.melody,
            key: t.key,
            at: t.at,
            into: t.into,
            left: (t.phones[t.at].long - t.into).max(0.001),
            hz: [t.hz; 2],
            loud: [t.loud; 2],
            joined: t.joined,
            free: t.free,
            body: Body::default(),
            own: &[0.0; OWN],
        });
        super::show(&frame, frame.voice, to)
    }

    /// The sound it is on, which it is in its line, how far through it, and its
    /// pitch in hertz.
    pub fn place(&self) -> Option<(Phoneme, usize, f32, f32)> {
        let t = &self.told;
        let through = || (t.into / t.phones[t.at].long.max(1e-4)).min(1.0);
        (!t.over).then(|| (t.phones[t.at].what, t.at, through(), t.hz))
    }
}

/// Seconds from the end of the held vowel to the end of the syllable.
fn coda(t: &Told) -> f32 {
    let h = t.hold.map_or(t.phones.len(), |h| h + 1);
    let after = &t.phones[h.min(t.phones.len())..];
    after.iter().map(|p| p.long).sum()
}

/// Give every sound of a spoken line the length it has at this speed: the vowels
/// do most of the giving, as they do when somebody speaks faster or slower.
fn stretch(t: &mut Told, s: &Settings) {
    if t.speed == (s.speed, s.fit) {
        return;
    }
    t.speed = (s.speed, s.fit);
    let all: f32 = t.plain.iter().sum();
    let want = match (s.fit, t.lasts) {
        (Fit::Note, Some(lasts)) => lasts,
        (Fit::Beats(seconds), _) => seconds,
        _ => all / s.speed.max(0.05),
    };
    let by = (want / all.max(1e-3)).clamp(0.02, 100.0);
    let gives = |p: &Phone| matches!(p.what.kind(), Kind::Vowel | Kind::Diphthong | Kind::Pause);
    let stiff: f32 = (t.phones.iter().zip(&t.plain))
        .filter(|(p, _)| !gives(p))
        .map(|(_, l)| l)
        .sum();
    let mut other = match by > 1.0 {
        true => by.powf(0.45),
        false => by.powf(0.85),
    };
    let mut vowels = (by * all - other * stiff) / (all - stiff).max(1e-3);
    if vowels < 0.3 * by {
        (other, vowels) = (by, by);
    }
    for (p, l) in t.phones.iter_mut().zip(&t.plain) {
        p.long = l * if gives(p) { vowels } else { other };
    }
}

impl Told {
    /// The next moment of `seconds` for people, and everything moved on by it.
    fn pose(&mut self, f: &Frame<'_>, seconds: f32) -> Pose {
        let s = f.s;
        let sings = self.hold.is_some();
        let bend = self.own_bend + f.bend + s.tune;
        let rest = Pose {
            sings,
            note: self.now,
            of: self.of,
            speaks: s.pitch,
            bend,
            gain: self.gain,
            rate: s.vibrato_rate,
            wait: s.vibrato_wait,
            ..Pose::REST
        };
        if self.over || self.fade <= 0.0 {
            return rest;
        }
        let robot = (s.way.as_ref()).is_some_and(|w| w.vocoder.is_some_and(|v| v.robot));
        let mut tune = 0.0;
        if sings {
            self.now = if robot { s.pitch } else { self.target };
        } else {
            self.now = match s.by_key && !robot {
                true => self.target,
                false => s.pitch + self.moved,
            };
            let near = 1.0 - (-seconds / 0.012).exp();
            self.tune += (melody(&self.phones, &self.melody, self.at, self.into) - self.tune)
                * if self.age == 0.0 { 1.0 } else { near };
            tune = self.tune * s.expression;
        }
        let robot = if robot { 0.0 } else { 1.0 };
        self.age += seconds;

        let swell = if sings { s.attack } else { 0.004 };
        let near = 1.0 - (-seconds * 2.5 / swell.max(1e-3)).exp();
        self.loud += (self.gain - self.loud) * near;
        let last = self.hold == Some(self.at) && self.at + 1 == self.phones.len();
        let dies = match last && !self.followed {
            true => ((self.until - seconds) / s.release.max(1e-3)).clamp(0.0, 1.0),
            false => 1.0,
        };
        let now = Now {
            phones: &self.phones,
            melody: &self.melody,
            key: self.key,
            at: self.at,
            into: self.into,
            left: self.left(),
            hz: [self.hz; 2],
            loud: [self.loud; 2],
            joined: self.joined,
            free: self.free,
            body: s.body,
            own: &s.own,
        };
        let mut frame = mouth::frame(&now);
        if self.hold == Some(self.at) && self.phones[self.at].what.kind() == Kind::Nasal {
            // What is hummed is not on its way to a vowel: it is all there is.
            frame.voice *= 1.0 + 1.2 * flesh::round(self.into / 0.15);
        }
        // In a gap that is long enough there is time for a breath.
        let gap = &self.phones[self.at];
        let goes_on = self.at > 0 && self.at + 1 < self.phones.len();
        let inhales = match gap.what.is_pause() && goes_on && gap.long > 0.2 {
            true => {
                let room = (gap.long - 0.06).min(0.45);
                let x = 1.0 - (now.left - 0.03) / room;
                flesh::round(x * 3.0) * flesh::round((1.0 - x) * 5.0)
            }
            false => 0.0,
        };
        let pose = Pose {
            frame,
            inhales,
            note: self.now + tune * robot,
            speaks: s.pitch + if sings { 0.0 } else { tune * robot },
            next: self.next.map(|n| n.1),
            left: self.next.map_or(f32::INFINITY, |n| n.0),
            vibrato: s.vibrato,
            wheel: 0.7 * (f.wheel + self.own_wheel).min(1.0),
            scoop: s.scoop,
            loud: self.loud * dies,
            soft: flesh::apart(&now),
            dip: flesh::dip(&now),
            last: self.silent_in(),
            ..rest
        };
        if let Some(n) = &mut self.next {
            n.0 -= seconds;
        }
        self.on(seconds);
        pose
    }

    /// Seconds until there is a silence, if that is soon.
    fn silent_in(&self) -> f32 {
        if self.phones[self.at].what.is_pause() {
            return 0.0;
        }
        let mut sum = self.left();
        for p in &self.phones[self.at + 1..] {
            if p.what.is_pause() || sum > 0.5 {
                break;
            }
            sum += p.long;
        }
        sum
    }

    /// Seconds until the sound it is on is over.
    fn left(&self) -> f32 {
        match self.hold == Some(self.at) {
            true => self.until,
            false => self.phones[self.at].long - self.into,
        }
    }

    /// The generator's next samples, and everything moved on by as long as they
    /// last.
    fn next(
        &mut self,
        f: &Frame<'_>,
        body: &applause_speech::Body,
        rate: f32,
        speaks: &mut dyn Speaks,
        out: &mut [f32],
    ) {
        let s = f.s;
        let seconds = out.len() as f32 / rate;
        if self.over || self.fade <= 0.0 {
            if self.fade <= 0.0 {
                out.fill(0.0);
                return;
            }
            // Past the end: the throat rings with nothing going in.
            let rest = [Phone::new(Phoneme::SIL)];
            let now = Now {
                phones: &rest,
                melody: &[],
                key: self.key,
                at: 0,
                into: 0.0,
                left: 1.0,
                hz: [self.hz; 2],
                loud: [0.0; 2],
                joined: self.joined,
                free: self.free,
                body: *body,
                own: &s.own,
            };
            speaks.speak(&now, out);
            out.iter_mut().for_each(|y| *y *= self.last);
            self.fade_out(seconds, out);
            return;
        }

        // --- pitch ----------------------------------------------------------
        let sings = self.hold.is_some();
        let full = ((self.age - s.vibrato_wait) / 0.3).clamp(0.0, 1.0);
        let vibrato =
            if sings { s.vibrato * full } else { 0.0 } + 0.7 * (f.wheel + self.own_wheel).min(1.0);
        self.phase = (self.phase + s.vibrato_rate * seconds).fract();
        let shake = vibrato * (std::f32::consts::TAU * self.phase).sin();
        let mut drift = 0.0;
        for (d, hz) in self.drift.iter_mut().zip([1.3, 2.9, 4.7]) {
            *d = (*d + hz * seconds).fract();
            drift += (std::f32::consts::TAU * *d).sin();
        }
        drift *= 0.11 * s.drift;
        let from = self.hz;
        let mut tune = 0.0;
        if sings {
            let near = 1.0 - (-seconds * 3.0 / s.glide.max(1e-3)).exp();
            self.now += (self.target - self.now) * near;
            self.scoop *= (-seconds * 14.0).exp();
        } else {
            self.now = match s.by_key {
                true => self.target,
                false => s.pitch + self.moved,
            };
            self.scoop = 0.0;
            let near = 1.0 - (-seconds / 0.012).exp();
            self.tune += (melody(&self.phones, &self.melody, self.at, self.into) - self.tune)
                * if self.age == 0.0 { 1.0 } else { near };
            tune = self.tune * s.expression;
        }
        let semis = self.now
            + tune
            + self.scoop
            + shake
            + drift
            + self.off
            + self.own_bend
            + f.bend
            + s.tune;
        self.hz = crate::pitch_to_freq(semis).clamp(15.0, 5000.0);
        let from = if self.age == 0.0 { self.hz } else { from };
        self.age += seconds;

        // --- loudness ---------------------------------------------------------
        let was = self.loud;
        let swell = if sings { s.attack } else { 0.004 };
        let near = 1.0 - (-seconds * 2.5 / swell.max(1e-3)).exp();
        self.loud += (self.gain - self.loud) * near;
        // The last of a note that nothing follows.
        let last = self.hold == Some(self.at) && self.at + 1 == self.phones.len();
        let dies = |left: f32| match last && !self.followed {
            true => (left / s.release.max(1e-3)).clamp(0.0, 1.0),
            false => 1.0,
        };
        let (was, loud) = (
            was * dies(self.until),
            self.loud * dies(self.until - seconds),
        );

        let now = Now {
            phones: &self.phones,
            melody: &self.melody,
            key: self.key,
            at: self.at,
            into: self.into,
            left: self.left(),
            hz: [from, self.hz],
            loud: [was, loud],
            joined: self.joined,
            free: self.free,
            body: *body,
            own: &s.own,
        };
        speaks.speak(&now, out);
        let by = (loud - was) / out.len() as f32;
        let mut gain = was;
        for y in out.iter_mut() {
            gain += by;
            *y *= gain;
        }
        self.last = loud;
        self.fade_out(seconds, out);
        self.on(seconds);
    }

    /// `seconds` have gone by.
    fn on(&mut self, seconds: f32) {
        self.into += seconds;
        self.until -= seconds;
        while !self.over {
            let left = self.left();
            if left > 0.0 {
                break;
            }
            if self.at + 1 == self.phones.len() {
                self.over = true;
            } else {
                self.at += 1;
                self.into = (-left).min(0.01);
            }
        }
    }

    /// Less and less of it, if it has been told to go.
    fn fade_out(&mut self, seconds: f32, out: &mut [f32]) {
        if self.fading <= 0.0 {
            return;
        }
        let by = self.fading * seconds / out.len() as f32;
        for y in out {
            self.fade = (self.fade - by).max(0.0);
            *y *= self.fade;
        }
    }
}

/// Semitones of the melody `into` seconds into the sound at `at`: straight from
/// one bend to the next, in time.
pub(super) fn melody(phones: &[Phone], bends: &[Bend], at: usize, into: f32) -> f32 {
    let here = |b: &Bend| (usize::from(b.phone), b.through);
    let now = (at, into / phones[at].long.max(1e-4));
    let k = bends.partition_point(|b| here(b) <= now);
    let (a, b) = match (k.checked_sub(1).map(|k| bends[k]), bends.get(k)) {
        (None, None) => return 0.0,
        (Some(a), None) => return a.semis,
        (None, Some(b)) => return b.semis,
        (Some(a), Some(b)) => (a, *b),
    };
    // How far between the two, in seconds.
    let span = |from: (usize, f32), to: (usize, f32)| -> f32 {
        let part = |p: (usize, f32)| p.1 * phones[p.0.min(phones.len() - 1)].long;
        let between: f32 = phones[from.0..to.0].iter().map(|p| p.long).sum();
        between + part(to) - part(from)
    };
    let all = span(here(&a), here(&b));
    let x = (span(here(&a), now) / all.max(1e-4)).clamp(0.0, 1.0);
    a.semis + (b.semis - a.semis) * x
}
