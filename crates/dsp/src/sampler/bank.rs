//! **An instrument of a SoundFont**, as a map and what the knobs are to say.
//!
//! What the bank says of each zone (its keys, its note, its loop, its envelope,
//! its filter) has a place in a map. A SoundFont also has a second envelope and
//! two waves for every zone, and the sampler has those once, for all of it; so
//! they are what most zones say, which in nearly every instrument is what all of
//! them do. What a bank says and this does not do is said
//! ([`Import::left_out`]).
//!
//! It is to sound as it does in the SoundFont player ([`crate::soundfont`]),
//! which decides what a decibel in a bank is. The player works out for each note
//! what a bank says of its own about how hard a key is struck; here that is the
//! nearest that the knobs can say for all of them.

use std::collections::HashMap;

use applause_audio_file::soundfont::layers::{Envelope, Layer, Mod, Round, Wave};
use applause_audio_file::soundfont::sounds::nearest;
use applause_audio_file::soundfont::{Sound, SoundFont};

use super::filter::Kind as FilterKind;
use super::map::{
    Group, Info, Looped, Map, Shape, Shown, Sieve, Zone, MOST_GROUPS, MOST_SOUNDS, MOST_ZONES,
};
use super::matrix::{Dest, Source};
use super::params::{param as p, spec};
use super::sfz::{shared, Chokes};
use crate::effects::lfo::Shape as LfoShape;

/// What comes of an instrument.
#[derive(Clone, Debug, Default)]
pub struct Import {
    pub map: Map,
    /// Where the knobs should be, of those the bank says anything about.
    pub sets: Vec<(u32, f32)>,
    /// The recordings of the bank that the map plays, in its order.
    pub sounds: Vec<Sound>,
    /// What the bank says and this does not do, in words.
    pub left_out: Vec<String>,
}

/// How much of what a bank says a zone is softer by is taken: see
/// [`Layer::softer`].
const SOFTER: f32 = 0.4;

/// A pan this far out is all the way, with nothing on the other side.
const APART: f32 = 0.98;

/// A time under this is what a bank says for none.
const NO_TIME: f32 = 0.0015;

/// How hard a key is struck where only one answer can be given for all.
const TYPICAL: u8 = 100;

/// How fast the player's envelopes fall, in times `e` over the time that is
/// written: to 80 dB down, and for the second one most of the way.
const PLAYERS_FALL: f32 = 9.21;
const PLAYERS_SECOND_FALL: f32 = 4.6;
/// How fast the sampler's own fall, in the same measure: it is at nought when
/// its time is up. And how much there is under it, of that time.
const FALL: f32 = 6.0;
const UNDER_OURS: f32 = 0.164_18;

/// A layer, the recording it plays, and what how hard a key is struck does.
struct Part {
    sound: Sound,
    layer: Layer,
    touch: Touch,
}

/// How much softer, and how many octaves duller, a soft note is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Touch {
    softer: f32,
    duller: f32,
}

/// The instrument that is preset `n` of the bank's list.
pub fn instrument(font: &SoundFont, n: usize) -> Import {
    let mut import = Import::default();
    let mut parts = joined(font, font.layers(n));
    if parts.len() > MOST_ZONES {
        let over = parts.len() - MOST_ZONES;
        import
            .left_out
            .push(format!("{over} zones there is no room for"));
        parts.truncate(MOST_ZONES);
    }
    parts.iter_mut().for_each(Part::settle);
    let common = Common::of(&parts);
    let (map, mut groups) = (&mut import.map, Groups::default());
    let mut places = HashMap::new();
    for part in &mut parts {
        if places.len() >= MOST_SOUNDS && !places.contains_key(&part.sound) {
            continue;
        }
        let place = *places.entry(part.sound).or_insert_with(|| {
            map.sounds.push(info(font, part.sound));
            import.sounds.push(part.sound);
            map.sounds.len() - 1
        });
        common.iter().for_each(|c| c.suit(&mut part.layer));
        let frames = font.samples[part.layer.sample].frames;
        map.zones.push(Zone {
            // Counting up, no number comes twice.
            id: map.zones.len() as u16,
            sound: place as u16,
            group: groups.of(part),
            ..zone(&part.layer, frames)
        });
    }
    import.sets = shared(&mut groups.all);
    if let Some(common) = common {
        import.sets.extend(common.sets());
        if !common.left_out.is_empty() {
            let what = common.left_out.join(" and ");
            import
                .left_out
                .push(format!("a {what} of its own for each zone"));
        }
    }
    import.left_out.extend(unsaid(&parts));
    map.groups = groups.all;
    map.shown = match map.zones.len() {
        0 | 1 => Shown::Simple,
        _ if font.presets.get(n).is_some_and(|p| p.is_drums()) => Shown::Pads,
        _ => Shown::Zones,
    };
    map.mend();
    import
}

/// What is to be known of a recording of the bank's.
pub fn info(font: &SoundFont, sound: Sound) -> Info {
    let sample = &font.samples[sound.first()];
    Info {
        name: font.called(sound),
        rate: sample.rate,
        frames: sample.frames,
    }
}

/// The layers, with two that are the sides of one recording as one in stereo:
/// alike in all but the sample they play, and all the way out on either side.
/// Anything less sounds the same as two.
fn joined(font: &SoundFont, layers: Vec<Layer>) -> Vec<Part> {
    /// No more are looked through for the other side of one.
    const MOST: usize = 256;
    let twos = font.sounds().iter().filter_map(|s| match *s {
        Sound::Pair(left, right) => Some([(left, right), (right, left)]),
        Sound::One(_) => None,
    });
    let twos: HashMap<usize, usize> = twos.flatten().collect();
    let mut parts: Vec<Part> = Vec::with_capacity(layers.len());
    let mut waiting: HashMap<([u8; 2], [u8; 2]), Vec<usize>> = HashMap::new();
    for layer in layers {
        let part = Part {
            sound: Sound::One(layer.sample),
            touch: Touch {
                softer: 1.0,
                duller: 0.0,
            },
            layer,
        };
        if part.layer.pan.abs() < APART {
            parts.push(part);
            continue;
        }
        let all = waiting
            .entry((part.layer.keys, part.layer.velocities))
            .or_default();
        let fits = |at: &usize| sides(font, &parts[*at].layer, &part.layer);
        let said = |at: &usize| twos.get(&parts[*at].layer.sample) == Some(&part.layer.sample);
        let near = || all.iter().rev().take(MOST).copied().enumerate();
        let other = near()
            .find(|(_, at)| said(at) && fits(at))
            .or_else(|| near().find(|(_, at)| fits(at)));
        match other {
            Some((back, at)) => {
                all.remove(all.len() - 1 - back);
                let (a, b) = (parts[at].layer.sample, part.layer.sample);
                parts[at].sound = match part.layer.pan > 0.0 {
                    true => Sound::Pair(a, b),
                    false => Sound::Pair(b, a),
                };
                parts[at].layer.pan = 0.0;
            }
            None => {
                all.push(parts.len());
                parts.push(part);
            }
        }
    }
    parts
}

fn sides(font: &SoundFont, a: &Layer, b: &Layer) -> bool {
    let (one, two) = (&font.samples[a.sample], &font.samples[b.sample]);
    let same = Layer {
        sample: b.sample,
        pan: b.pan,
        mods: Vec::new(),
        ..a.clone()
    };
    a.pan * b.pan < 0.0
        && (one.rate, one.frames, one.is_packed()) == (two.rate, two.frames, two.is_packed())
        && a.mods == b.mods
        && same
            == Layer {
                mods: Vec::new(),
                ..b.clone()
            }
}

impl Part {
    /// Take what is moved by the key and by how hard it is struck for what the
    /// sampler has a place for, and the rest as it is in the middle of the zone.
    fn settle(&mut self) {
        let l = &mut self.layer;
        let key = l.fixed_key.unwrap_or(middle(l.keys));
        let velocity = TYPICAL.clamp(l.velocities[0], l.velocities[1]);
        let velocity = l.fixed_velocity.unwrap_or(velocity);
        let (volume, cutoff) = (is_to(48), is_to(8));
        // How far a note goes down from the hardest to one half as hard says
        // which of the sampler's curves is nearest.
        let half = |mods: &[Mod], to: &dyn Fn(&Mod) -> bool| {
            let at = |v: u8| {
                mods.iter()
                    .filter(|m| to(m))
                    .map(|m| m.at(key, v))
                    .sum::<f32>()
            };
            (at(127), at(64) - at(127))
        };
        // As loud as the square of how hard it is struck, unless it says so.
        let own = l.mods.iter().any(|m| m.is_usual() && volume(m));
        let (_, down) = half(&l.mods, &volume);
        let down = down * 0.1 + if own { 0.0 } else { 12.04 };
        let (at_most, less) = half(&l.mods, &cutoff);
        let fixed = f32::from(velocity) / 127.0;
        let softer = ((1.0 - gain(-down)) / 0.75).clamp(0.0, 1.0);
        if l.fixed_velocity.is_some() {
            l.hushed -= decibels(1.0 - softer * (1.0 - fixed * fixed));
        }
        self.touch = match l.fixed_velocity {
            Some(_) => Touch {
                softer: 0.0,
                duller: 0.0,
            },
            None => Touch {
                softer,
                duller: (-2.0 * less / 1_200.0).clamp(0.0, 6.0),
            },
        };
        l.cutoff *= (at_most / 1_200.0).exp2();
        l.mods.retain(|m| !(volume(m) || cutoff(m)));
        l.settle(key, velocity);
    }
}

/// Whether how hard a key is struck moves the setting of this number.
fn is_to(number: u16) -> impl Fn(&Mod) -> bool {
    move |m| m.is_touch() && m.to == number
}

fn middle([low, high]: [u8; 2]) -> u8 {
    low + (high - low) / 2
}

fn gain(decibels: f32) -> f32 {
    10f32.powf(decibels / 20.0)
}

fn decibels(gain: f32) -> f32 {
    20.0 * gain.max(1e-5).log10()
}

fn zone(l: &Layer, frames: u64) -> Zone {
    let mut zone = Zone {
        root: l.root,
        tune: l.cents,
        follow: l.scale,
        low: l.keys[0],
        high: l.keys[1],
        soft: l.velocities[0],
        hard: l.velocities[1],
        gain: -SOFTER * l.softer - l.hushed,
        pan: l.pan,
        start: l.start,
        // To the end is not a place.
        end: if l.end == frames { 0 } else { l.end },
        looped: match l.round {
            Round::Never => Looped::Off,
            Round::Always => Looped::Forward,
            Round::Held => Looped::Held,
        },
        loop_start: l.turn.0,
        loop_end: l.turn.1,
        ..Zone::default()
    };
    if let Some(key) = l.fixed_key {
        zone.tune += (f32::from(key) - f32::from(l.root)) * l.scale;
        zone.follow = 0.0;
    } else if l.scale == 100.0 {
        // The key that plays it as it is.
        (zone.root, zone.tune) = nearest(l.root, l.cents);
    }
    zone
}

/// The groups of a map: every way its zones have of getting loud and dying.
#[derive(Default)]
struct Groups {
    all: Vec<Group>,
    chokes: Chokes,
}

impl Groups {
    fn of(&mut self, part: &Part) -> u8 {
        let group = self.group(part);
        let same = self.all.iter().position(|g| *g == group);
        let n = same.unwrap_or_else(|| {
            if self.all.len() < MOST_GROUPS {
                self.all.push(group);
                return self.all.len() - 1;
            }
            let far = |n: &usize| apart(&self.all[*n], &group);
            let all = 0..self.all.len();
            all.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
        });
        n as u8
    }

    fn group(&mut self, part: &Part) -> Group {
        let l = &part.layer;
        let class = self.chokes.number(l.class.into());
        Group {
            choke: class,
            choked_by: class,
            shape: Some(shape(&l.amp, middle(l.keys))),
            sieve: (l.is_filtered() || part.touch.duller > 0.0).then(|| Sieve {
                kind: FilterKind::Low12 as u8,
                cutoff: l.cutoff,
                resonance: resonance(l.resonance),
            }),
            touch: Some(part.touch.softer),
            ..Group::default()
        }
    }
}

/// How unlike two groups are, for when there are too many to have one each.
fn apart(a: &Group, b: &Group) -> f32 {
    let (one, two) = (a.shape.unwrap_or_default(), b.shape.unwrap_or_default());
    let cutoff = |g: &Group| g.sieve.map_or(20_000.0, |s| s.cutoff);
    let choke = if a.choke == b.choke { 0.0 } else { 100.0 };
    choke
        + ratio(one.attack, two.attack)
        + ratio(one.decay, two.decay)
        + ratio(one.release, two.release)
        + 4.0 * (one.sustain - two.sustain).abs()
        + 2.0 * ratio(cutoff(a), cutoff(b))
}

/// The filter's resonance as the sampler counts it, over none, from how high
/// the bank says its peak is, as the player hears that.
fn resonance(peak: f32) -> f32 {
    let peak = gain(peak);
    let q = (peak - 0.293 / (1.0 + 6.0 * (peak - 1.0))).max(0.5);
    decibels(q * std::f32::consts::SQRT_2).max(0.0)
}

/// An envelope for the middle one of the keys it is for.
fn shape(e: &Envelope, key: u8) -> Shape {
    let keyed = |cents: f32| (cents * (60.0 - f32::from(key)) / 1_200.0).exp2();
    // Under this the player lets go of it.
    let sustain = Some(gain(-e.down)).filter(|s| *s > 1e-4).unwrap_or(0.0);
    let fall = e.decay * keyed(e.key_decay) / PLAYERS_FALL;
    Shape {
        delay: some_time(e.delay),
        attack: some_time(e.attack),
        hold: some_time(e.hold * keyed(e.key_hold)),
        // There is nothing to fall to.
        decay: match sustain >= 1.0 {
            true => Shape::default().decay,
            false => (fall * down_to(sustain) / UNDER_OURS).max(0.005),
        },
        sustain,
        release: (e.release.max(0.01) / PLAYERS_FALL / UNDER_OURS).max(0.005),
    }
}

/// A bank's note dies by as many decibels every second, down to where it stays
/// and no further, and ours nears that place ever more slowly. They sound as
/// long when there is as much under the one as under the other: how much that is
/// for a fall to `sustain`, of a fall to nothing.
fn down_to(sustain: f32) -> f32 {
    match sustain > 0.0 {
        true => 1.0 + sustain * sustain.ln() / (1.0 - sustain),
        false => 1.0,
    }
}

/// The second envelope and what it moves, in semitones and octaves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Second {
    shape: Shape,
    pitch: f32,
    cutoff: f32,
}

impl Second {
    fn of(l: &Layer) -> Self {
        if l.second_pitch == 0.0 && l.second_cutoff == 0.0 {
            return Self::default();
        }
        let e = &l.second;
        let keyed = |cents: f32| (cents * (60.0 - f32::from(middle(l.keys))) / 1_200.0).exp2();
        Self {
            shape: Shape {
                delay: 0.0,
                attack: e.attack,
                hold: e.hold * keyed(e.key_hold),
                decay: e.decay * keyed(e.key_decay) / PLAYERS_SECOND_FALL / UNDER_OURS,
                sustain: 1.0 - e.down,
                release: e.release / PLAYERS_FALL / UNDER_OURS,
            },
            pitch: l.second_pitch,
            cutoff: l.second_cutoff,
        }
    }

    /// How far it moves the pitch and the cutoff over the time that a note is
    /// heard best, which is while `amp` has it loud.
    fn over(&self, amp: &Shape) -> [f32; 2] {
        const TIMES: [f32; 8] = [0.0, 0.03, 0.07, 0.15, 0.3, 0.6, 1.0, 1.5];
        let (mut sum, mut whole) = (0.0, 1e-6);
        for two in TIMES.windows(2) {
            let t = 0.5 * (two[0] + two[1]);
            let loud = at(amp, t) * (two[1] - two[0]);
            sum += loud * at(&self.shape, t);
            whole += loud;
        }
        [self.pitch, self.cutoff].map(|by| by * sum / whole)
    }

    /// How unlike two are in how they move, and not in how far up they stay:
    /// that can be put right for each zone.
    fn far(&self, other: &Self) -> f32 {
        let falls = |s: &Self| [s.pitch, s.cutoff].map(|by| by * (1.0 - s.shape.sustain));
        let (one, two) = (falls(self), falls(other));
        let fall = (one[0] - two[0]).abs() + (one[1] - two[1]).abs();
        let moves = one.iter().chain(&two).any(|by| by.abs() > 0.05);
        let times = |s: &Shape| s.attack + s.hold + s.decay;
        fall + if moves {
            ratio(times(&self.shape), times(&other.shape))
        } else {
            0.0
        }
    }
}

/// A wave and how far it moves the pitch, the cutoff and the loudness: in
/// semitones, octaves and decibels.
#[derive(Clone, Copy, Debug)]
struct Moved {
    wave: Wave,
    by: [f32; 3],
}

impl Moved {
    fn vibrato(l: &Layer) -> Self {
        Self {
            wave: l.vibrato,
            by: [l.vibrato_pitch, 0.0, 0.0],
        }
    }

    fn wobble(l: &Layer) -> Self {
        Self {
            wave: l.wobble,
            by: [l.wobble_pitch, l.wobble_cutoff, l.wobble_volume],
        }
    }

    fn moves(&self) -> bool {
        self.by.iter().any(|by| by.abs() > 0.01)
    }

    fn far(&self, other: &Self) -> f32 {
        let by: f32 = self
            .by
            .iter()
            .zip(&other.by)
            .map(|(a, b)| (a - b).abs())
            .sum();
        let waves = ratio(self.wave.hertz, other.wave.hertz);
        by + if self.moves() && other.moves() {
            waves
        } else {
            0.0
        }
    }
}

/// How far up an envelope is after `t` seconds.
fn at(shape: &Shape, t: f32) -> f32 {
    let t = t - shape.delay;
    let held = t - shape.attack - shape.hold;
    if t < shape.attack {
        return t.max(0.0) / shape.attack;
    }
    let fallen = (held.max(0.0) / shape.decay.max(1e-3)).min(1.0);
    let end = (-FALL).exp();
    let left = ((-FALL * fallen).exp() - end) / (1.0 - end);
    shape.sustain + (1.0 - shape.sustain) * left
}

/// How many times the one is the other, either way up, as a distance.
fn ratio(a: f32, b: f32) -> f32 {
    (a.max(1e-3) / b.max(1e-3)).ln().abs()
}

/// The one of them all that is nearest to the others, and whether none is so
/// far from it as to be heard.
fn typical<T: Copy>(all: &[T], far: impl Fn(&T, &T) -> f32) -> Option<(T, bool)> {
    /// No more than these are tried.
    const MOST: usize = 128;
    let step = all.len().div_ceil(MOST).max(1);
    let total = |one: &T| all.iter().map(|other| far(one, other)).sum::<f32>();
    let one = all
        .iter()
        .step_by(step)
        .min_by(|a, b| total(a).total_cmp(&total(b)))?;
    Some((*one, all.iter().all(|other| far(one, other) < 0.25)))
}

/// What there is once for all of the zones.
struct Common {
    vibrato: Moved,
    wobble: Moved,
    second: Second,
    duller: f32,
    /// What some zones have of their own instead.
    left_out: Vec<&'static str>,
}

impl Common {
    fn of(parts: &[Part]) -> Option<Self> {
        let each = |f: fn(&Layer) -> Moved| -> Vec<Moved> {
            parts.iter().map(|part| f(&part.layer)).collect()
        };
        let seconds: Vec<Second> = parts.iter().map(|part| Second::of(&part.layer)).collect();
        let dullers: Vec<f32> = parts.iter().map(|part| part.touch.duller).collect();
        let vibrato = typical(&each(Moved::vibrato), Moved::far)?;
        let wobble = typical(&each(Moved::wobble), Moved::far)?;
        let second = typical(&seconds, Second::far)?;
        let duller = typical(&dullers, |a, b| (a - b).abs())?;
        let same = [
            (vibrato.1, "vibrato"),
            (wobble.1, "tremolo"),
            (second.1, "second envelope"),
            (duller.1, "duller soft notes"),
        ];
        Some(Self {
            vibrato: vibrato.0,
            wobble: wobble.0,
            second: second.0,
            duller: duller.0,
            left_out: same.iter().filter(|s| !s.0).map(|s| s.1).collect(),
        })
    }

    /// Put right for one zone what the second envelope for all of them does to
    /// it where that is not what its own would do.
    fn suit(&self, l: &mut Layer) {
        let amp = shape(&l.amp, middle(l.keys));
        let (own, common) = (Second::of(l).over(&amp), self.second.over(&amp));
        l.cents += 100.0 * (own[0] - common[0]);
        if l.is_filtered() {
            l.cutoff *= (own[1] - common[1]).exp2();
        }
    }

    /// Where the knobs are to be for all this.
    fn sets(&self) -> Vec<(u32, f32)> {
        let mut knobs = Knobs::default();
        // The first is the wheel's, which lets the vibrato in as far as a bank's
        // is to go. The pressure of a hand does the same.
        knobs.wire(Source::Pressure, Dest::Vibrato, 0.5);
        knobs.wire(Source::Lfo1, Dest::Pitch, self.vibrato.by[0]);
        knobs.wire(Source::Lfo2, Dest::Pitch, self.wobble.by[0]);
        knobs.wire(Source::Lfo2, Dest::Cutoff, self.wobble.by[1]);
        // That is in doublings of the loudness.
        knobs.wire(Source::Lfo2, Dest::Volume, self.wobble.by[2] / 6.02);
        knobs.wire(Source::Envelope, Dest::Pitch, self.second.pitch);
        for (n, moved) in [self.vibrato, self.wobble].iter().enumerate() {
            // The first is what the wheel lets in, whether it moves or not.
            if n == 0 || moved.moves() {
                let shape = LfoShape::Triangle as u8;
                knobs.put(p::lfo(n, p::LFO_SHAPE), shape.into());
                knobs.put(p::lfo(n, p::LFO_RATE), moved.wave.hertz);
                knobs.put(p::lfo(n, p::LFO_DELAY), some_time(moved.wave.delay));
            }
        }
        if self.second != Second::default() {
            let s = &self.second.shape;
            let times = [s.attack, s.hold, s.decay, s.sustain, s.release];
            knobs.put(p::ENV_CUTOFF, self.second.cutoff);
            for (n, value) in times.into_iter().enumerate() {
                knobs.put(p::MOD_ENV + n as u32, value);
            }
        }
        knobs.put(p::TOUCH_CUTOFF, self.duller);
        knobs.sets
    }
}

/// Where knobs are to be, and which of the wires are taken.
#[derive(Default)]
struct Knobs {
    sets: Vec<(u32, f32)>,
    wires: u32,
}

impl Knobs {
    fn put(&mut self, id: u32, value: f32) {
        if let Some(spec) = spec(id) {
            self.sets.push((id, spec.fit(value)));
        }
    }

    /// Have `from` move `to` by so much, in what `to` is counted in.
    fn wire(&mut self, from: Source, to: Dest, by: f32) {
        if by == 0.0 || self.wires + 1 >= p::SLOTS as u32 {
            return;
        }
        self.wires += 1;
        let at = p::MATRIX + 3 * self.wires;
        self.put(at, f32::from(from as u8));
        self.put(at + 1, f32::from(to as u8));
        self.put(at + 2, by / Dest::REACH[to as usize]);
    }
}

/// A time, or none for what a bank says for none.
fn some_time(t: f32) -> f32 {
    if t < NO_TIME {
        0.0
    } else {
        t
    }
}

/// What the zones say that there is no place for.
fn unsaid(parts: &[Part]) -> Vec<String> {
    let layers = || parts.iter().map(|part| &part.layer);
    let mut out = Vec::new();
    // Over fewer keys than this one time does for all of them.
    let wide = |l: &Layer| l.keys[1] - l.keys[0] >= 12;
    let keyed = |e: &Envelope| e.key_decay.abs() >= 10.0 || e.key_hold.abs() >= 10.0;
    if layers().any(|l| wide(l) && keyed(&l.amp)) {
        out.push("notes that die sooner up the keys of one zone".into());
    }
    if layers().any(|l| l.reverb > 0.0 || l.chorus > 0.0) {
        out.push("its reverb and chorus".into());
    }
    let mut moved: Vec<String> = Vec::new();
    let own = |m: &&Mod| m.amount != m.usual() && !is_the_desks(m);
    for m in layers().flat_map(|l| &l.mods).filter(own) {
        let said = format!("{} to {}", hand(m.from), setting(m.to));
        if !moved.contains(&said) && moved.len() < 20 {
            moved.push(said);
        }
    }
    out.extend(moved);
    out
}

/// Whether a controller does what it is there for on any instrument: how loud,
/// which side, and how much of an effect that is not here.
fn is_the_desks(m: &Mod) -> bool {
    matches!(
        (m.from & 0xff, m.to),
        (0x87 | 0x8b, 48) | (0x8a, 17) | (0xdb, 16) | (0xdd, 15)
    )
}

/// What a hand is called, from the number a bank has for it.
fn hand(code: u16) -> String {
    let number = code & 0x7f;
    match (code & 0x80 != 0, number) {
        (true, 1) => "wheel".into(),
        (true, n) => format!("controller {n}"),
        (false, 2) => "velocity".into(),
        (false, 3) => "key".into(),
        (false, 10 | 13) => "pressure".into(),
        (false, 14) => "bend".into(),
        _ => "something unknown".into(),
    }
}

/// What a setting is called.
fn setting(number: u16) -> &'static str {
    match number {
        0..=4 | 12 | 45 | 50 => "where the sample starts",
        5..=7 | 51 | 52 | 59 => "pitch",
        8..=11 => "filter",
        13 | 48 => "volume",
        15 | 16 => "reverb and chorus",
        17 => "pan",
        21..=24 => "vibrato",
        25..=32 => "second envelope",
        33..=40 => "envelope",
        _ => "something unknown",
    }
}
