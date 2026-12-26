//! **A map as the bytes a project keeps.**
//!
//! What is kept is what differs from [`Zone::default`], so a zone is some ten
//! bytes. Each is written with its length, so that a map with more in it than
//! this knows can still be read; one that is damaged is no map at all, and
//! nothing is ever read past its end.

use super::map::{
    Group, Info, Looped, Map, Shape, Shown, Sieve, Zone, MOST_GROUPS, MOST_SOUNDS, MOST_ZONES,
};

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
