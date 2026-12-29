//! **How a preset plays the samples**: one [`Layer`] for each sample a key can
//! set off, with everything that is said of it in seconds, hertz and decibels.
//!
//! In the file that is said in four places. An instrument has zones, and so has
//! the preset that plays the instrument, and the first zone of either may be for
//! all the others. What an instrument's zone says goes before what its first
//! says, and what the preset says is added to that.

use super::{u16_at, Preset, SoundFont, Zones};

/// The most layers a preset is given: twice what a sampler has room for, since
/// two of them may be one in stereo.
const MOST_LAYERS: usize = 16_384;
/// The most settings that move by themselves are read of one zone.
const MOST_MODS: usize = 64;

/// The numbers of the settings, which the format calls generators.
pub mod number {
    pub const START: usize = 0;
    pub const END: usize = 1;
    pub const TURN_START: usize = 2;
    pub const TURN_END: usize = 3;
    pub const START_COARSE: usize = 4;
    pub const WOBBLE_PITCH: usize = 5;
    pub const VIBRATO_PITCH: usize = 6;
    pub const SECOND_PITCH: usize = 7;
    pub const CUTOFF: usize = 8;
    pub const RESONANCE: usize = 9;
    pub const WOBBLE_CUTOFF: usize = 10;
    pub const SECOND_CUTOFF: usize = 11;
    pub const END_COARSE: usize = 12;
    pub const WOBBLE_VOLUME: usize = 13;
    pub const CHORUS: usize = 15;
    pub const REVERB: usize = 16;
    pub const PAN: usize = 17;
    pub const WOBBLE: usize = 21;
    pub const WOBBLE_HERTZ: usize = 22;
    pub const VIBRATO: usize = 23;
    pub const VIBRATO_HERTZ: usize = 24;
    pub const SECOND: usize = 25;
    pub const SECOND_SIX: usize = 31;
    pub const AMP: usize = 33;
    pub const AMP_SIX: usize = 39;
    pub const INSTRUMENT: usize = 41;
    pub const KEYS: usize = 43;
    pub const VELOCITIES: usize = 44;
    pub const TURN_START_COARSE: usize = 45;
    pub const FIXED_KEY: usize = 46;
    pub const FIXED_VELOCITY: usize = 47;
    pub const ATTENUATION: usize = 48;
    pub const TURN_END_COARSE: usize = 50;
    pub const COARSE: usize = 51;
    pub const FINE: usize = 52;
    pub const SAMPLE: usize = 53;
    pub const ROUND: usize = 54;
    pub const SCALE: usize = 56;
    pub const CLASS: usize = 57;
    pub const ROOT: usize = 58;
    pub const COUNT: usize = 61;
}
use number as n;

/// What moves something, and by how much: the format's modulators.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mod {
    /// Which hand it is, and along which curve, as the file codes it.
    pub from: u16,
    /// The number of the setting it moves.
    pub to: u16,
    pub amount: i32,
    /// What it is multiplied by, coded in the same way; nought for nothing.
    pub times: u16,
}

/// Those every player is to have unless the file says otherwise: from, to,
/// times and amount.
const USUAL: [(u16, u16, u16, i32); 9] = [
    (0x0502, 48, 0, 960),
    (0x0102, 8, 0, -2400),
    (0x0102, 8, 0x0d02, -2400),
    (0x000d, 6, 0, 50),
    (0x0081, 6, 0, 50),
    (0x0587, 48, 0, 960),
    (0x028a, 17, 0, 500),
    (0x00db, 16, 0, 200),
    (0x00dd, 15, 0, 200),
];

impl Mod {
    pub(super) fn read(row: &[u8; 10]) -> Self {
        Self {
            from: u16_at(row, 0),
            to: u16_at(row, 2),
            amount: i32::from(u16_at(row, 4) as i16),
            times: u16_at(row, 6),
        }
    }

    /// Whether it is the same thing moved by the same: one of the two counts.
    fn is_as(&self, other: &Self) -> bool {
        (self.from, self.to, self.times) == (other.from, other.to, other.times)
    }

    /// Whether a note alone decides it: the key and how hard it is struck, and
    /// no wheel, pedal or controller.
    pub fn is_the_notes(&self) -> bool {
        hand(self.from, 0, 0).is_some() && hand(self.times, 0, 0).is_some()
    }

    /// Whether how hard a key is struck is all there is to it.
    pub fn is_touch(&self) -> bool {
        self.from & 0xff == VELOCITY && self.times == 0
    }

    /// How far it moves its setting for a key struck at `velocity`, in what the
    /// setting is counted in; nothing if that is not the note's to say.
    pub fn at(&self, key: u8, velocity: u8) -> f32 {
        let hands = hand(self.from, key, velocity).zip(hand(self.times, key, velocity));
        hands.map_or(0.0, |(from, times)| self.amount as f32 * from * times)
    }

    /// Whether it is one every player is to have, and so stands in its place.
    pub fn is_usual(&self) -> bool {
        self.usual() != 0
    }

    /// How much every player is to have of this one if the file is silent.
    pub fn usual(&self) -> i32 {
        let same = |u: &&(u16, u16, u16, i32)| (u.0, u.1, u.2) == (self.from, self.to, self.times);
        USUAL.iter().find(same).map_or(0, |u| u.3)
    }
}

/// The hands a note has itself, as the file numbers them.
const VELOCITY: u16 = 2;
const KEY: u16 = 3;

/// Where one of them is, from 0 to 1 or from −1, along the curve it is coded
/// with. Nothing for the others.
fn hand(code: u16, key: u8, velocity: u8) -> Option<f32> {
    let at = match code & 0xff {
        0 => return Some(1.0),
        VELOCITY => f32::from(velocity) / 127.0,
        KEY => f32::from(key) / 127.0,
        _ => return None,
    };
    let at = if code & 0x100 != 0 { 1.0 - at } else { at };
    // Loudness as it is heard: 96 dB along the whole of it.
    let bent = |left: f32| (-40.0 / 96.0 * left.max(1e-6).log10()).clamp(0.0, 1.0);
    let at = match code >> 10 {
        0 => at,
        1 => bent(1.0 - at),
        2 => 1.0 - bent(at),
        3 => f32::from(u8::from(at >= 0.5)),
        _ => return None,
    };
    Some(if code & 0x200 != 0 {
        2.0 * at - 1.0
    } else {
        at
    })
}

/// How something rises and falls, in seconds; and how many cents longer its
/// hold and its fall are for each key under middle C.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    pub delay: f32,
    pub attack: f32,
    pub hold: f32,
    pub decay: f32,
    /// How far down it stays: in dB for how loud a note is, and as a share of
    /// all the way for the second envelope.
    pub down: f32,
    pub release: f32,
    pub key_hold: f32,
    pub key_decay: f32,
}

/// Something going round: after how long, and how often a second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    pub delay: f32,
    pub hertz: f32,
}

/// When a layer goes round its loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    Never,
    Always,
    /// Until the key is let go of, and then on to the end.
    Held,
}

/// A sample over some keys, as a preset plays it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Which of [`SoundFont::samples`].
    pub sample: usize,
    /// The lowest and the highest.
    pub keys: [u8; 2],
    pub velocities: [u8; 2],
    /// The key it sounds at as it is, less the cents that are added.
    pub root: u8,
    pub cents: f32,
    /// How far the pitch goes from one key to the next, in cents.
    pub scale: f32,
    /// What is played of the sample, and the first after that.
    pub start: u64,
    pub end: u64,
    pub round: Round,
    pub turn: (u64, u64),
    /// How much softer it is, in dB as the file counts them. The first machines
    /// to play these took four tenths of what is written, and the banks are made
    /// to be heard so.
    pub softer: f32,
    /// How much softer still, in dB as they are: what is moved is counted so.
    pub hushed: f32,
    /// From −1 on the left to 1.
    pub pan: f32,
    pub amp: Envelope,
    /// The low-pass filter: its cutoff in Hz and its resonance in dB.
    pub cutoff: f32,
    pub resonance: f32,
    /// The envelope that moves the pitch, in semitones, and the filter, in
    /// octaves.
    pub second: Envelope,
    pub second_pitch: f32,
    pub second_cutoff: f32,
    pub vibrato: Wave,
    pub vibrato_pitch: f32,
    /// The wave that moves the pitch, the filter and how loud it is, in dB.
    pub wobble: Wave,
    pub wobble_pitch: f32,
    pub wobble_cutoff: f32,
    pub wobble_volume: f32,
    /// Shares of it sent to a chorus and to a reverb, from 0 to 1.
    pub chorus: f32,
    pub reverb: f32,
    /// A note of a class stops the others of it; nought is none.
    pub class: u16,
    /// Played as if this were the key, or the velocity, whatever is struck.
    pub fixed_key: Option<u8>,
    pub fixed_velocity: Option<u8>,
    /// What the file says is moved, and by what.
    pub mods: Vec<Mod>,
}

impl Layer {
    /// Whether the filter does anything.
    pub fn is_filtered(&self) -> bool {
        // Where it stands when nobody says.
        self.cutoff < 19_900.0 || self.wobble_cutoff != 0.0 || self.second_cutoff != 0.0
    }

    /// Move a setting by so much, counted as the file counts it. Whether it is
    /// one that can be moved.
    fn push(&mut self, number: usize, by: f32) -> bool {
        let times = (by / 1_200.0).exp2();
        let part = |e: &mut Envelope, at: usize, whole: f32| match at {
            0 => e.delay *= times,
            1 => e.attack *= times,
            2 => e.hold *= times,
            3 => e.decay *= times,
            4 => e.down = (e.down + by * whole / 1_000.0).clamp(0.0, whole),
            _ => e.release *= times,
        };
        match number {
            n::WOBBLE_PITCH => self.wobble_pitch += by / 100.0,
            n::VIBRATO_PITCH => self.vibrato_pitch += by / 100.0,
            n::SECOND_PITCH => self.second_pitch += by / 100.0,
            n::CUTOFF => self.cutoff *= times,
            n::RESONANCE => self.resonance = (self.resonance + by * 0.1).clamp(0.0, 96.0),
            n::WOBBLE_CUTOFF => self.wobble_cutoff += by / 1_200.0,
            n::SECOND_CUTOFF => self.second_cutoff += by / 1_200.0,
            n::WOBBLE_VOLUME => self.wobble_volume += by * 0.1,
            n::CHORUS => self.chorus = (self.chorus + by * 0.001).clamp(0.0, 1.0),
            n::REVERB => self.reverb = (self.reverb + by * 0.001).clamp(0.0, 1.0),
            n::PAN => self.pan = (self.pan + by / 500.0).clamp(-1.0, 1.0),
            n::SECOND..n::SECOND_SIX => part(&mut self.second, number - n::SECOND, 1.0),
            n::AMP..n::AMP_SIX => part(&mut self.amp, number - n::AMP, 100.0),
            n::ATTENUATION => self.hushed += by * 0.1,
            n::COARSE => self.cents += by * 100.0,
            n::FINE => self.cents += by,
            _ => return false,
        }
        true
    }

    /// Do what is moved by the note alone as it is for this key at this
    /// velocity, for somebody who has one place for it and not one for each
    /// note. What is left in [`mods`](Self::mods) is what this cannot do.
    pub fn settle(&mut self, key: u8, velocity: u8) {
        let mods = std::mem::take(&mut self.mods);
        // Of nothing, it is only there to have none of what is usual.
        for m in mods.into_iter().filter(|m| m.amount != 0) {
            if !(m.is_the_notes() && self.push(m.to.into(), m.at(key, velocity))) {
                self.mods.push(m);
            }
        }
    }
}

/// How much more may be looked at: a real bank never comes near it, and a
/// damaged one could otherwise keep anybody busy for hours.
pub(super) struct Budget(usize);

impl Default for Budget {
    fn default() -> Self {
        Self(1 << 20)
    }
}

impl Budget {
    fn spend(&mut self) -> bool {
        self.0 = self.0.saturating_sub(1);
        self.0 > 0
    }
}

/// What one zone says, over what the first says for all of them.
struct Zone {
    values: [i32; n::COUNT],
    keys: [u8; 2],
    velocities: [u8; 2],
    /// The instrument or the sample it is for.
    of: usize,
    mods: Vec<Mod>,
}

impl Zones {
    /// Which instrument or sample the zone is for, which is said last of all.
    fn of(&self, zone: usize, what: usize) -> Option<usize> {
        let (settings, _) = self.runs.get(zone)?;
        let mut said = self.settings[settings.clone()].iter().rev();
        let last = said.find(|s| usize::from(s.0) == what)?;
        Some(usize::from(u16::from_le_bytes(last.1)))
    }

    /// The zones of `run`, each with the one that is for all of them: `None` for
    /// one that is for nothing.
    fn each(
        &self,
        run: &super::Run,
        what: usize,
    ) -> impl Iterator<Item = Option<(Option<usize>, usize)>> + '_ {
        let run = run.start..run.end.min(self.runs.len());
        let first = run.clone().next();
        let all = first.filter(|z| self.of(*z, what).is_none());
        run.map(move |z| self.of(z, what).map(|_| (all, z)))
    }

    fn zone(&self, (all, own): (Option<usize>, usize), what: usize, rest: [i32; n::COUNT]) -> Zone {
        let mut zone = Zone {
            values: rest,
            keys: [0, 127],
            velocities: [0, 127],
            of: self.of(own, what).unwrap_or(usize::MAX),
            mods: Vec::new(),
        };
        for (settings, mods) in all.into_iter().chain([own]).map(|z| &self.runs[z]) {
            for (number, two) in &self.settings[settings.clone()] {
                match usize::from(*number) {
                    n::KEYS => zone.keys = *two,
                    n::VELOCITIES => zone.velocities = *two,
                    number if number < n::COUNT => {
                        zone.values[number] = i16::from_le_bytes(*two).into();
                    }
                    _ => {}
                }
            }
            for m in self.mods[mods.clone()].iter().take(MOST_MODS) {
                match zone.mods.iter_mut().find(|had| had.is_as(m)) {
                    Some(had) => *had = *m,
                    None => zone.mods.push(*m),
                }
            }
        }
        zone
    }
}

/// Where an instrument's settings rest.
fn rests() -> [i32; n::COUNT] {
    // The shortest time there is.
    const NONE: i32 = -12_000;
    let mut rest = [0; n::COUNT];
    for at in [n::SECOND, n::AMP] {
        rest[at..at + 6].fill(NONE);
        rest[at + 4] = 0;
    }
    rest[n::WOBBLE] = NONE;
    rest[n::VIBRATO] = NONE;
    rest[n::CUTOFF] = 13_500;
    rest[n::SCALE] = 100;
    rest[n::ROOT] = -1;
    rest[n::FIXED_KEY] = -1;
    rest[n::FIXED_VELOCITY] = -1;
    rest
}

/// What only an instrument may say.
const INSTRUMENTS_OWN: [usize; 13] = [
    n::START,
    n::END,
    n::TURN_START,
    n::TURN_END,
    n::START_COARSE,
    n::END_COARSE,
    n::TURN_START_COARSE,
    n::TURN_END_COARSE,
    n::FIXED_KEY,
    n::FIXED_VELOCITY,
    n::ROUND,
    n::CLASS,
    n::ROOT,
];

/// 1200 of these are twice as long.
fn seconds(times: i32) -> f32 {
    (times.clamp(-32_768, 8_000) as f32 / 1_200.0).exp2()
}

fn hertz(cents: i32) -> f32 {
    8.176 * (cents.clamp(-16_000, 13_500) as f32 / 1_200.0).exp2()
}

fn a_key(value: i32) -> Option<u8> {
    u8::try_from(value).ok().filter(|k| *k < 128)
}

/// The keys, or the velocities, that are in both.
fn both(a: [u8; 2], b: [u8; 2]) -> Option<[u8; 2]> {
    let (low, high) = (a[0].max(b[0]), a[1].min(b[1]).min(127));
    (low <= high).then_some([low, high])
}

impl SoundFont {
    /// Whether anything in it says what moves what. Few banks do.
    pub fn has_mods(&self) -> bool {
        let zones = [&self.preset_zones, &self.instrument_zones];
        let mut runs = zones.into_iter().flat_map(|z| &z.runs);
        runs.any(|(_, mods)| !mods.is_empty())
    }

    /// Everything the preset at `n` of the list plays.
    pub fn layers(&self, n: usize) -> Vec<Layer> {
        let mut layers = Vec::new();
        if let Some(preset) = self.presets.get(n) {
            self.each_layer(preset, &mut Budget::default(), |layer| {
                layers.push(layer);
                layers.len() < MOST_LAYERS
            });
        }
        layers
    }

    /// Whether it plays anything.
    pub(super) fn plays(&self, preset: &Preset, budget: &mut Budget) -> bool {
        let mut any = false;
        self.each_layer(preset, budget, |_| {
            any = true;
            false
        });
        any
    }

    fn each_layer(
        &self,
        preset: &Preset,
        budget: &mut Budget,
        mut take: impl FnMut(Layer) -> bool,
    ) {
        let (outer, inner) = (&self.preset_zones, &self.instrument_zones);
        for zone in outer.each(&preset.zones, n::INSTRUMENT) {
            if !budget.spend() {
                return;
            }
            let Some(zone) = zone else { continue };
            let over = outer.zone(zone, n::INSTRUMENT, [0; n::COUNT]);
            let Some(instrument) = self.instruments.get(over.of) else {
                continue;
            };
            for zone in inner.each(&instrument.zones, n::SAMPLE) {
                if !budget.spend() {
                    return;
                }
                let Some(zone) = zone else { continue };
                let own = inner.zone(zone, n::SAMPLE, rests());
                if self.layer(&own, &over).is_some_and(|layer| !take(layer)) {
                    return;
                }
            }
        }
    }

    /// Every zone of every instrument, for what they say of the samples.
    pub(super) fn each_zone(&self, mut take: impl FnMut(&Layer)) {
        let nothing = Zone {
            values: [0; n::COUNT],
            keys: [0, 127],
            velocities: [0, 127],
            of: 0,
            mods: Vec::new(),
        };
        let mut budget = Budget::default();
        for instrument in &self.instruments {
            let inner = &self.instrument_zones;
            for zone in inner.each(&instrument.zones, n::SAMPLE) {
                if !budget.spend() {
                    return;
                }
                let Some(zone) = zone else { continue };
                let own = inner.zone(zone, n::SAMPLE, rests());
                if let Some(layer) = self.layer(&own, &nothing) {
                    take(&layer);
                }
            }
        }
    }

    /// An instrument's zone, as a preset's plays it.
    fn layer(&self, own: &Zone, over: &Zone) -> Option<Layer> {
        let sample = self.samples.get(own.of)?;
        let keys = both(own.keys, over.keys)?;
        let velocities = both(own.velocities, over.velocities)?;
        let v = |number: usize| match INSTRUMENTS_OWN.contains(&number) {
            true => own.values[number],
            false => own.values[number] + over.values[number],
        };
        // A place is said in single samples and in steps of 32768.
        let far = |fine: usize, coarse: usize| i64::from(v(fine)) + 32_768 * i64::from(v(coarse));
        let within = |at: i64| at.clamp(0, sample.frames as i64);
        let start = within(far(n::START, n::START_COARSE));
        let end = within(sample.frames as i64 + far(n::END, n::END_COARSE));
        if end < start + 2 {
            return None;
        }
        let turn = (
            sample.said.turn.0 + far(n::TURN_START, n::TURN_START_COARSE),
            sample.said.turn.1 + far(n::TURN_END, n::TURN_END_COARSE),
        );
        let goes = start <= turn.0 && turn.0 + 2 <= turn.1 && turn.1 <= end;
        let envelope = |at: usize| Envelope {
            delay: seconds(v(at)),
            attack: seconds(v(at + 1)),
            hold: seconds(v(at + 2)),
            decay: seconds(v(at + 3)),
            down: v(at + 4).clamp(0, if at == n::AMP { 1_440 } else { 1_000 }) as f32
                * if at == n::AMP { 0.1 } else { 0.001 },
            release: seconds(v(at + 5)),
            key_hold: v(at + 6) as f32,
            key_decay: v(at + 7) as f32,
        };
        let wave = |at: usize| Wave {
            delay: seconds(v(at)),
            hertz: hertz(v(at + 1)),
        };
        Some(Layer {
            sample: own.of,
            keys,
            velocities,
            root: a_key(v(n::ROOT)).unwrap_or(sample.said.root),
            cents: (v(n::COARSE) * 100 + v(n::FINE) + sample.said.cents) as f32,
            scale: v(n::SCALE).clamp(0, 1_200) as f32,
            start: start as u64,
            end: end as u64,
            round: match v(n::ROUND) & 3 {
                1 if goes => Round::Always,
                3 if goes => Round::Held,
                _ => Round::Never,
            },
            turn: match goes {
                true => (turn.0 as u64, turn.1 as u64),
                false => (0, 0),
            },
            softer: v(n::ATTENUATION).clamp(0, 1_440) as f32 * 0.1,
            hushed: 0.0,
            pan: (v(n::PAN) as f32 / 500.0).clamp(-1.0, 1.0),
            amp: envelope(n::AMP),
            cutoff: hertz(v(n::CUTOFF)),
            resonance: v(n::RESONANCE).clamp(0, 960) as f32 * 0.1,
            second: envelope(n::SECOND),
            second_pitch: v(n::SECOND_PITCH) as f32 / 100.0,
            second_cutoff: v(n::SECOND_CUTOFF) as f32 / 1_200.0,
            vibrato: wave(n::VIBRATO),
            vibrato_pitch: v(n::VIBRATO_PITCH) as f32 / 100.0,
            wobble: wave(n::WOBBLE),
            wobble_pitch: v(n::WOBBLE_PITCH) as f32 / 100.0,
            wobble_cutoff: v(n::WOBBLE_CUTOFF) as f32 / 1_200.0,
            wobble_volume: v(n::WOBBLE_VOLUME) as f32 * 0.1,
            chorus: v(n::CHORUS).clamp(0, 1_000) as f32 * 0.001,
            reverb: v(n::REVERB).clamp(0, 1_000) as f32 * 0.001,
            class: v(n::CLASS).clamp(0, i32::from(u16::MAX)) as u16,
            fixed_key: a_key(v(n::FIXED_KEY)),
            fixed_velocity: a_key(v(n::FIXED_VELOCITY)),
            mods: together(own, over),
        })
    }
}

/// What moves things in an instrument's zone, with what the preset adds to it.
fn together(own: &Zone, over: &Zone) -> Vec<Mod> {
    let mut all = own.mods.clone();
    for m in &over.mods {
        match all.iter_mut().find(|had| had.is_as(m)) {
            Some(had) => had.amount += m.amount,
            None => all.push(Mod {
                amount: m.usual() + m.amount,
                ..*m
            }),
        }
    }
    all
}
