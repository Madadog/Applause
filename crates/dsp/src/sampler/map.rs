//! **Which recording a key plays**: the zones, the groups they are in, and the
//! bytes a project keeps of them.
//!
//! A [`Zone`] is a stretch of one recording over some keys and some
//! velocities. It names its recording by its place in the project's list
//! (`PluginInstance.sounds`), and every place in it is in the recording's *own*
//! samples, so a map means the same whatever rate the project is played at.
//!
//! One zone across the keyboard is the instrument most people want, and the
//! window shows it as that ([`Shown::Simple`]); a drum kit, a sliced loop and a
//! piano of three thousand recordings are the same thing with more in it.
//!
//! What is kept is what differs from [`Zone::default`], so a zone is some ten
//! bytes. Each is written with its length, so that a map with more in it than
//! this knows can still be read; one that is damaged is no map at all, and
//! nothing is ever read past its end.

/// The most zones there are: more than any instrument this was written for.
pub const MOST_ZONES: usize = 8192;
/// The most recordings.
pub const MOST_SOUNDS: usize = 4096;
/// The most groups.
pub const MOST_GROUPS: usize = 255;

/// From here on a zone's sound is not one of the project's but one that is made
/// here: see [`super::made`].
pub const MADE: u16 = 0xff00;

/// How a window shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shown {
    /// As an instrument with one sample.
    #[default]
    Simple,
    /// The keys and the velocities, and the zones over them.
    Zones,
    /// Sixteen at a time, to be hit.
    Pads,
    /// A recording and where it is cut.
    Slices,
}

impl Shown {
    pub const ALL: [Self; 4] = [Self::Simple, Self::Zones, Self::Pads, Self::Slices];
    pub const NAMES: [&'static str; 4] = ["Simple", "Zones", "Pads", "Slices"];
}

/// What happens at the end of a loop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Looped {
    #[default]
    Off,
    Forward,
    /// There and back.
    Both,
    /// Round while the key is down, and on to the end once it is up.
    Held,
}

impl Looped {
    pub const ALL: [Self; 4] = [Self::Off, Self::Forward, Self::Both, Self::Held];
    pub const NAMES: [&'static str; 4] = ["No loop", "Forward", "There and back", "Until released"];
}

/// What is known of a recording besides its samples.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// What to call it.
    pub name: String,
    /// Samples a second, as every place in a zone counts them.
    pub rate: u32,
    /// And how many there are.
    pub frames: u64,
}

/// A stretch of a recording, and the keys that play it.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    /// Its own number, for as long as it is in the map: what a note that is
    /// sounding knows it by, and what is picked in a window.
    pub id: u16,
    pub sound: u16,
    pub group: u8,
    /// The key it was recorded at.
    pub root: u8,
    /// How far off that it was, in cents: what is added to put it right.
    pub tune: f32,
    /// How far the pitch goes with the key, in cents a key: 100 for a tune, 0
    /// for a drum.
    pub follow: f32,
    pub low: u8,
    pub high: u8,
    /// Over how many keys it comes in at either end.
    pub fade: [u8; 2],
    /// The softest and the hardest it is played at, 0 to 127, and over how many
    /// it comes in.
    pub soft: u8,
    pub hard: u8,
    pub vel_fade: [u8; 2],
    /// In dB.
    pub gain: f32,
    /// From −1 to 1.
    pub pan: f32,
    pub start: u64,
    /// Where it stops; nought is its end.
    pub end: u64,
    pub looped: Looped,
    pub loop_start: u64,
    /// The first sample after the loop; nought is where the zone ends.
    pub loop_end: u64,
    /// How much of the loop's end is mixed with what is before its beginning.
    pub cross: u64,
    /// Played backwards.
    pub back: bool,
    /// Played to its end whatever the key does.
    pub whole: bool,
    /// Which of how many taking turns; `[0, 0]` for one that always plays.
    pub turn: [u8; 2],
    /// Played when a number drawn for each note, from 0 to 1, falls in here.
    pub chance: [f32; 2],
    /// Played when a key comes up, and not when it goes down.
    pub on_release: bool,
}

impl Default for Zone {
    fn default() -> Self {
        Self {
            id: 0,
            sound: 0,
            group: 0,
            root: 60,
            tune: 0.0,
            follow: 100.0,
            low: 0,
            high: 127,
            fade: [0; 2],
            soft: 0,
            hard: 127,
            vel_fade: [0; 2],
            gain: 0.0,
            pan: 0.0,
            start: 0,
            end: 0,
            looped: Looped::Off,
            loop_start: 0,
            loop_end: 0,
            cross: 0,
            back: false,
            whole: false,
            turn: [0; 2],
            chance: [0.0, 1.0],
            on_release: false,
        }
    }
}

/// How much of a zone is heard at `at`, on its way in over `fade` at either end
/// of `low..=high`: two that share a fade are together as loud as one.
fn share(at: u8, low: u8, high: u8, fade: [u8; 2]) -> f32 {
    if at < low || at > high {
        return 0.0;
    }
    let part = |from: u8, over: u8| match from >= over {
        true => 1.0,
        false => {
            let w = f32::from(from + 1) / f32::from(over + 1);
            (w * std::f32::consts::FRAC_PI_2).sin()
        }
    };
    part(at - low, fade[0]) * part(high - at, fade[1])
}

impl Zone {
    /// How loud it is for this key at this velocity, as a gain; nought where it
    /// is not played.
    pub fn at(&self, key: u8, velocity: u8) -> f32 {
        share(key, self.low, self.high, self.fade)
            * share(velocity, self.soft, self.hard, self.vel_fade)
    }

    /// Where it stops, in a recording of `frames`.
    pub fn stops(&self, frames: u64) -> u64 {
        match self.end {
            0 => frames,
            end => end.min(frames),
        }
    }

    /// Its loop, in a recording of `frames`: where it begins and ends, if there
    /// is any of it.
    pub fn round(&self, frames: u64) -> Option<(u64, u64)> {
        let stops = self.stops(frames);
        let end = match self.loop_end {
            0 => stops,
            end => end.min(stops),
        };
        (self.looped != Looped::Off && self.loop_start + 1 < end).then_some((self.loop_start, end))
    }

    /// The longest crossfade its loop has room for.
    pub fn most_cross(&self, frames: u64) -> u64 {
        match (self.looped, self.round(frames)) {
            (Looped::Off | Looped::Both, _) | (_, None) => 0,
            (_, Some((from, to))) => (to - from).min(from),
        }
    }
}

/// How a note gets loud and dies, for a group that does it its own way: times
/// in seconds and a level from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub delay: f32,
    pub attack: f32,
    pub hold: f32,
    pub decay: f32,
    pub sustain: f32,
    pub release: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            delay: 0.0,
            attack: 0.0,
            hold: 0.0,
            decay: 1.0,
            sustain: 1.0,
            release: 0.05,
        }
    }
}

/// A group's own filter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sieve {
    /// As the filter's knob counts them, from 1.
    pub kind: u8,
    pub cutoff: f32,
    /// In dB, over what it is without.
    pub resonance: f32,
}

/// What some zones have in common.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: String,
    /// In dB.
    pub gain: f32,
    /// Which group of notes this is in, and which such group stops it; nought
    /// for none. The same number twice is a hi-hat: each stops the last.
    pub choke: u8,
    pub choked_by: u8,
    /// Stopped as a key let go of is, and not at once.
    pub gently: bool,
    pub shape: Option<Shape>,
    pub sieve: Option<Sieve>,
    /// How much softer a soft note is, 0 to 1.
    pub touch: Option<f32>,
}

/// The whole of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub shown: Shown,
    /// One for each of the project's recordings, in the same order.
    pub sounds: Vec<Info>,
    /// There is always a first, whether or not it is written down.
    pub groups: Vec<Group>,
    pub zones: Vec<Zone>,
}

impl Map {
    /// The group a zone is in.
    pub fn group(&self, n: u8) -> Group {
        self.groups.get(usize::from(n)).cloned().unwrap_or_default()
    }

    /// The same to be changed, made if it is not there.
    pub fn group_mut(&mut self, n: u8) -> &mut Group {
        let n = usize::from(n);
        if self.groups.len() <= n {
            self.groups.resize_with(n + 1, Group::default);
        }
        &mut self.groups[n]
    }

    /// A number no zone has.
    pub fn new_id(&self) -> u16 {
        let top = self.zones.iter().map(|z| z.id).max();
        match top {
            None => 0,
            Some(top) if top < u16::MAX => top + 1,
            Some(_) => (0..u16::MAX)
                .find(|n| self.zones.iter().all(|z| z.id != *n))
                .unwrap_or(0),
        }
    }

    /// Put a zone in, with a number of its own, and say which. `None` when it
    /// is full.
    pub fn add(&mut self, mut zone: Zone) -> Option<u16> {
        if self.zones.len() >= MOST_ZONES {
            return None;
        }
        zone.id = self.new_id();
        self.zones.push(zone);
        self.zones.last().map(|z| z.id)
    }

    pub fn zone(&self, id: u16) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    pub fn zone_mut(&mut self, id: u16) -> Option<&mut Zone> {
        self.zones.iter_mut().find(|z| z.id == id)
    }

    /// Whether it is one recording and no more, which is what there is a simple
    /// window for.
    pub fn is_simple(&self) -> bool {
        self.zones.len() <= 1
    }

    /// Let go of the recordings no zone plays, and say which stay, by where
    /// they were.
    pub fn tidy(&mut self) -> Vec<usize> {
        let used = |n: usize| self.zones.iter().any(|z| usize::from(z.sound) == n);
        let stay: Vec<usize> = (0..self.sounds.len()).filter(|n| used(*n)).collect();
        for z in self.zones.iter_mut().filter(|z| z.sound < MADE) {
            let now = stay.iter().position(|n| *n == usize::from(z.sound));
            z.sound = now.unwrap_or(0) as u16;
        }
        self.sounds = stay.iter().map(|n| self.sounds[*n].clone()).collect();
        stay
    }

    /// Everything put within reach: what a file says may be anything.
    pub fn mend(&mut self) {
        let tidy = |x: f32, low: f32, high: f32, rest: f32| match x.is_finite() {
            true => x.clamp(low, high),
            false => rest,
        };
        self.sounds.truncate(MOST_SOUNDS);
        self.groups.truncate(MOST_GROUPS);
        self.zones.truncate(MOST_ZONES);
        for g in &mut self.groups {
            g.gain = tidy(g.gain, -96.0, 48.0, 0.0);
            g.touch = g.touch.map(|t| tidy(t, 0.0, 1.0, 1.0));
            if let Some(s) = &mut g.shape {
                for t in [
                    &mut s.delay,
                    &mut s.attack,
                    &mut s.hold,
                    &mut s.decay,
                    &mut s.release,
                ] {
                    *t = tidy(*t, 0.0, 100.0, 0.0);
                }
                s.sustain = tidy(s.sustain, 0.0, 1.0, 1.0);
            }
            if let Some(s) = &mut g.sieve {
                s.kind = s.kind.min(super::filter::Kind::ALL.len() as u8 - 1);
                s.cutoff = tidy(s.cutoff, 10.0, 24_000.0, 24_000.0);
                s.resonance = tidy(s.resonance, 0.0, 40.0, 0.0);
            }
        }
        let mut seen = std::collections::HashSet::new();
        let mut again = Vec::new();
        for (n, z) in self.zones.iter_mut().enumerate() {
            z.root = z.root.min(127);
            z.high = z.high.min(127);
            z.low = z.low.min(z.high);
            z.hard = z.hard.min(127);
            z.soft = z.soft.min(z.hard);
            z.tune = tidy(z.tune, -9600.0, 9600.0, 0.0);
            z.follow = tidy(z.follow, -1200.0, 1200.0, 100.0);
            z.gain = tidy(z.gain, -96.0, 48.0, 0.0);
            z.pan = tidy(z.pan, -1.0, 1.0, 0.0);
            z.chance = [
                tidy(z.chance[0], 0.0, 1.0, 0.0),
                tidy(z.chance[1], 0.0, 1.0, 1.0),
            ];
            if z.turn[0] > z.turn[1] || z.turn[0] == 0 || z.turn[1] < 2 {
                z.turn = [0; 2];
            }
            if !seen.insert(z.id) {
                again.push(n);
            }
        }
        for n in again {
            self.zones[n].id = self.new_id();
        }
    }
}

// ---------------------------------------------------------------------------
// The bytes
// ---------------------------------------------------------------------------

/// What the bytes begin with, and which way of writing them it is.
const HEAD: [u8; 2] = [0x53, 1];

/// A number in as few bytes as it needs, seven bits to each.
fn put(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn put_text(out: &mut Vec<u8>, text: &str) {
    let mut end = text.len().min(120);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    put(out, end as u64);
    out.extend(&text.as_bytes()[..end]);
}

fn put_f(out: &mut Vec<u8>, x: f32) {
    out.extend(x.to_le_bytes());
}

/// Something with its length before it.
fn put_part(out: &mut Vec<u8>, part: Vec<u8>) {
    put(out, part.len() as u64);
    out.extend(part);
}

/// Bytes being read; `None` from any of them is their end.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn number(&mut self) -> Option<u64> {
        let mut n = 0u64;
        for k in 0..9 {
            let b = self.byte()?;
            n |= u64::from(b & 0x7f) << (7 * k);
            if b < 0x80 {
                return Some(n);
            }
        }
        None
    }

    fn f(&mut self) -> Option<f32> {
        let b = self.take(4)?;
        Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn text(&mut self) -> Option<String> {
        let n = self.number()?;
        let bytes = self.take(usize::try_from(n).ok()?)?;
        Some(String::from_utf8_lossy(bytes).into_owned())
    }

    fn part(&mut self) -> Option<Bytes<'a>> {
        let n = self.number()?;
        self.take(usize::try_from(n).ok()?).map(Bytes)
    }

    /// How many of something follow, if there could be so many: each is a byte
    /// at the least.
    fn count(&mut self, most: usize) -> Option<usize> {
        let n = usize::try_from(self.number()?).ok()?;
        (n <= most && n <= self.0.len()).then_some(n)
    }
}

/// The bits that say what a zone has written after it.
mod has {
    pub const GROUP: u64 = 1;
    pub const TUNE: u64 = 1 << 1;
    pub const FOLLOW: u64 = 1 << 2;
    pub const KEYS: u64 = 1 << 3;
    pub const FADE: u64 = 1 << 4;
    pub const VELS: u64 = 1 << 5;
    pub const VEL_FADE: u64 = 1 << 6;
    pub const GAIN: u64 = 1 << 7;
    pub const PAN: u64 = 1 << 8;
    pub const START: u64 = 1 << 9;
    pub const END: u64 = 1 << 10;
    pub const LOOP: u64 = 1 << 11;
    pub const CROSS: u64 = 1 << 12;
    pub const BACK: u64 = 1 << 13;
    pub const WHOLE: u64 = 1 << 14;
    pub const TURN: u64 = 1 << 15;
    pub const CHANCE: u64 = 1 << 16;
    pub const ON_RELEASE: u64 = 1 << 17;
}

impl Zone {
    fn write(&self) -> Vec<u8> {
        let d = Zone::default();
        let mut bits = 0;
        let mut on = |bit: u64, is: bool| bits |= bit * u64::from(is);
        on(has::GROUP, self.group != 0);
        on(has::TUNE, self.tune != 0.0);
        on(has::FOLLOW, self.follow != 100.0);
        on(has::KEYS, (self.low, self.high) != (d.low, d.high));
        on(has::FADE, self.fade != [0; 2]);
        on(has::VELS, (self.soft, self.hard) != (d.soft, d.hard));
        on(has::VEL_FADE, self.vel_fade != [0; 2]);
        on(has::GAIN, self.gain != 0.0);
        on(has::PAN, self.pan != 0.0);
        on(has::START, self.start != 0);
        on(has::END, self.end != 0);
        let looped = (self.looped, self.loop_start, self.loop_end);
        on(has::LOOP, looped != (Looped::Off, 0, 0));
        on(has::CROSS, self.cross != 0);
        on(has::BACK, self.back);
        on(has::WHOLE, self.whole);
        on(has::TURN, self.turn != [0; 2]);
        on(has::CHANCE, self.chance != d.chance);
        on(has::ON_RELEASE, self.on_release);
        let mut o = Vec::with_capacity(16);
        put(&mut o, bits);
        put(&mut o, self.id.into());
        put(&mut o, self.sound.into());
        o.push(self.root);
        let is = |bit: u64| bits & bit != 0;
        if is(has::GROUP) {
            o.push(self.group);
        }
        if is(has::TUNE) {
            put_f(&mut o, self.tune);
        }
        if is(has::FOLLOW) {
            put_f(&mut o, self.follow);
        }
        if is(has::KEYS) {
            o.extend([self.low, self.high]);
        }
        if is(has::FADE) {
            o.extend(self.fade);
        }
        if is(has::VELS) {
            o.extend([self.soft, self.hard]);
        }
        if is(has::VEL_FADE) {
            o.extend(self.vel_fade);
        }
        if is(has::GAIN) {
            put_f(&mut o, self.gain);
        }
        if is(has::PAN) {
            put_f(&mut o, self.pan);
        }
        if is(has::START) {
            put(&mut o, self.start);
        }
        if is(has::END) {
            put(&mut o, self.end);
        }
        if is(has::LOOP) {
            o.push(self.looped as u8);
            put(&mut o, self.loop_start);
            put(&mut o, self.loop_end);
        }
        if is(has::CROSS) {
            put(&mut o, self.cross);
        }
        if is(has::TURN) {
            o.extend(self.turn);
        }
        if is(has::CHANCE) {
            put_f(&mut o, self.chance[0]);
            put_f(&mut o, self.chance[1]);
        }
        o
    }

    fn read(b: &mut Bytes) -> Option<Self> {
        let bits = b.number()?;
        let is = |bit: u64| bits & bit != 0;
        let mut z = Zone {
            id: b.number()? as u16,
            sound: b.number()? as u16,
            root: b.byte()?,
            back: is(has::BACK),
            whole: is(has::WHOLE),
            on_release: is(has::ON_RELEASE),
            ..Zone::default()
        };
        if is(has::GROUP) {
            z.group = b.byte()?;
        }
        if is(has::TUNE) {
            z.tune = b.f()?;
        }
        if is(has::FOLLOW) {
            z.follow = b.f()?;
        }
        if is(has::KEYS) {
            (z.low, z.high) = (b.byte()?, b.byte()?);
        }
        if is(has::FADE) {
            z.fade = [b.byte()?, b.byte()?];
        }
        if is(has::VELS) {
            (z.soft, z.hard) = (b.byte()?, b.byte()?);
        }
        if is(has::VEL_FADE) {
            z.vel_fade = [b.byte()?, b.byte()?];
        }
        if is(has::GAIN) {
            z.gain = b.f()?;
        }
        if is(has::PAN) {
            z.pan = b.f()?;
        }
        if is(has::START) {
            z.start = b.number()?;
        }
        if is(has::END) {
            z.end = b.number()?;
        }
        if is(has::LOOP) {
            z.looped = Looped::ALL[usize::from(b.byte()?).min(3)];
            z.loop_start = b.number()?;
            z.loop_end = b.number()?;
        }
        if is(has::CROSS) {
            z.cross = b.number()?;
        }
        if is(has::TURN) {
            z.turn = [b.byte()?, b.byte()?];
        }
        if is(has::CHANCE) {
            z.chance = [b.f()?, b.f()?];
        }
        Some(z)
    }
}

impl Group {
    fn write(&self) -> Vec<u8> {
        let mut o = Vec::new();
        let bits = u8::from(self.gently)
            | u8::from(self.shape.is_some()) << 1
            | u8::from(self.sieve.is_some()) << 2
            | u8::from(self.touch.is_some()) << 3;
        o.push(bits);
        put_text(&mut o, &self.name);
        put_f(&mut o, self.gain);
        o.extend([self.choke, self.choked_by]);
        if let Some(s) = self.shape {
            for t in [s.delay, s.attack, s.hold, s.decay, s.sustain, s.release] {
                put_f(&mut o, t);
            }
        }
        if let Some(s) = self.sieve {
            o.push(s.kind);
            put_f(&mut o, s.cutoff);
            put_f(&mut o, s.resonance);
        }
        if let Some(t) = self.touch {
            put_f(&mut o, t);
        }
        o
    }

    fn read(b: &mut Bytes) -> Option<Self> {
        let bits = b.byte()?;
        let mut g = Group {
            gently: bits & 1 != 0,
            name: b.text()?,
            gain: b.f()?,
            choke: b.byte()?,
            choked_by: b.byte()?,
            ..Group::default()
        };
        if bits & 2 != 0 {
            g.shape = Some(Shape {
                delay: b.f()?,
                attack: b.f()?,
                hold: b.f()?,
                decay: b.f()?,
                sustain: b.f()?,
                release: b.f()?,
            });
        }
        if bits & 4 != 0 {
            g.sieve = Some(Sieve {
                kind: b.byte()?,
                cutoff: b.f()?,
                resonance: b.f()?,
            });
        }
        if bits & 8 != 0 {
            g.touch = Some(b.f()?);
        }
        Some(g)
    }
}

impl Map {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = HEAD.to_vec();
        o.push(self.shown as u8);
        put(&mut o, self.sounds.len() as u64);
        for s in &self.sounds {
            let mut part = Vec::new();
            put_text(&mut part, &s.name);
            put(&mut part, s.rate.into());
            put(&mut part, s.frames);
            put_part(&mut o, part);
        }
        put(&mut o, self.groups.len() as u64);
        for g in &self.groups {
            put_part(&mut o, g.write());
        }
        put(&mut o, self.zones.len() as u64);
        for z in &self.zones {
            put_part(&mut o, z.write());
        }
        o
    }

    /// What [`to_bytes`](Self::to_bytes) wrote, everything in it put within
    /// reach; `None` for anything else.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut b = Bytes(bytes);
        if b.take(2)? != HEAD {
            return None;
        }
        let mut map = Map {
            shown: Shown::ALL[usize::from(b.byte()?).min(3)],
            ..Map::default()
        };
        for _ in 0..b.count(MOST_SOUNDS)? {
            let mut part = b.part()?;
            map.sounds.push(Info {
                name: part.text()?,
                rate: part.number()?.min(u32::MAX.into()) as u32,
                frames: part.number()?,
            });
        }
        for _ in 0..b.count(MOST_GROUPS)? {
            map.groups.push(Group::read(&mut b.part()?)?);
        }
        for _ in 0..b.count(MOST_ZONES)? {
            map.zones.push(Zone::read(&mut b.part()?)?);
        }
        map.mend();
        Some(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Map {
        let mut map = Map {
            shown: Shown::Pads,
            sounds: vec![
                Info {
                    name: "Snare – näher".into(),
                    rate: 44_100,
                    frames: 123_456,
                },
                Info::default(),
            ],
            groups: vec![
                Group::default(),
                Group {
                    name: "hats".into(),
                    gain: -3.0,
                    choke: 1,
                    choked_by: 2,
                    gently: true,
                    shape: Some(Shape::default()),
                    sieve: Some(Sieve {
                        kind: 2,
                        cutoff: 800.0,
                        resonance: 6.0,
                    }),
                    touch: Some(0.5),
                },
            ],
            zones: Vec::new(),
        };
        map.add(Zone::default());
        map.add(Zone {
            sound: 1,
            group: 1,
            root: 38,
            tune: -12.5,
            follow: 0.0,
            low: 36,
            high: 40,
            fade: [1, 2],
            soft: 3,
            hard: 90,
            vel_fade: [4, 5],
            gain: -6.0,
            pan: 0.25,
            start: 100,
            end: 90_000,
            looped: Looped::Both,
            loop_start: 1_000,
            loop_end: 80_000,
            cross: 500,
            back: true,
            whole: true,
            turn: [2, 3],
            chance: [0.25, 0.5],
            on_release: true,
            ..Zone::default()
        });
        map.add(Zone {
            sound: MADE + 3,
            ..Zone::default()
        });
        map
    }

    #[test]
    fn what_is_written_is_read_and_a_plain_zone_is_small() {
        let map = full();
        assert_eq!(Map::from_bytes(&map.to_bytes()), Some(map));
        let empty = Map::default();
        assert_eq!(empty.to_bytes().len(), 6);
        assert_eq!(Map::from_bytes(&empty.to_bytes()), Some(empty));
        let mut kit = Map::default();
        for k in 0..100u8 {
            kit.add(Zone {
                sound: k.into(),
                root: k,
                low: k,
                high: k,
                ..Zone::default()
            });
        }
        assert!(kit.to_bytes().len() < 1_000, "{}", kit.to_bytes().len());
    }

    #[test]
    fn a_damaged_one_is_refused_or_mended_and_never_read_past() {
        let whole = full().to_bytes();
        for n in 0..whole.len() {
            assert_eq!(Map::from_bytes(&whole[..n]), None, "cut at {n}");
        }
        let mut seed = 7u32;
        for _ in 0..20_000 {
            let mut bytes = whole.clone();
            for _ in 0..3 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = (seed >> 8) as usize % bytes.len();
                bytes[at] = (seed >> 24) as u8;
            }
            if let Some(map) = Map::from_bytes(&bytes) {
                for z in &map.zones {
                    assert!(z.low <= z.high && z.high <= 127 && z.gain.is_finite());
                    let _ = (z.at(60, 100), z.round(1_000), z.most_cross(1_000));
                }
                let mut ids: Vec<u16> = map.zones.iter().map(|z| z.id).collect();
                ids.sort_unstable();
                ids.dedup();
                assert_eq!(ids.len(), map.zones.len());
            }
        }
    }

    #[test]
    fn a_zone_from_a_later_version_is_read_for_what_is_known() {
        let mut map = Map::default();
        map.add(Zone::default());
        map.add(Zone::default());
        let mut bytes = map.to_bytes();
        // The first zone, with a byte more after everything this knows.
        let at = 6;
        assert_eq!(bytes[at], 4);
        bytes[at] = 5;
        bytes.insert(at + 5, 99);
        assert_eq!(Map::from_bytes(&bytes), Some(map));
    }

    #[test]
    fn two_zones_that_share_a_fade_are_as_loud_as_one() {
        let a = Zone {
            low: 40,
            high: 60,
            fade: [0, 5],
            ..Zone::default()
        };
        let b = Zone {
            low: 56,
            high: 80,
            fade: [5, 0],
            ..Zone::default()
        };
        for key in 40..=80 {
            let power = a.at(key, 100).powi(2) + b.at(key, 100).powi(2);
            assert!((power - 1.0).abs() < 1e-5, "{key}: {power}");
        }
        assert_eq!((a.at(61, 100), b.at(55, 100)), (0.0, 0.0));
    }

    #[test]
    fn what_no_zone_plays_is_let_go_of() {
        let mut map = full();
        map.zones.remove(0);
        assert_eq!(map.tidy(), [1]);
        assert_eq!(map.zones[0].sound, 0);
        assert_eq!(map.zones[1].sound, MADE + 3);
        assert_eq!(map.sounds.len(), 1);
    }
}
