//! **The effects at the end**: eight of the ones the DAW has anyway, in a row
//! whose order can be changed.
//!
//! Each is the whole processor, with only those of its knobs here that a sound
//! needs; what it does with them is said where it is made. One that is off is
//! not worked out at all, once what it still had in it has died away. A few
//! knobs can be moved by whatever moves the rest of the instrument
//! ([`MOVED`]): the effects are after all the notes are one, so it is the newest
//! note that moves them. They are told where to be every hundred and
//! twenty-eighth sample and go there as they do when somebody turns them, in a
//! fiftieth of a second.

use std::sync::LazyLock;

use applause_plugin::{MachineId, ParamInfo, Plugin, SongPosition};

use super::params::OFF_ON;
use crate::effects::common::{ease, Glide};
use crate::effects::{
    delay, reverb, saturator, Chorus, Compressor, Delay, Equalizer, Flanger, Machine, Reverb,
    Saturator,
};

/// The first of an effect's numbers, `n` from 0.
pub const fn unit(n: usize) -> u32 {
    1200 + 20 * n as u32
}
pub const UNITS: usize = 8;
/// Whether it is on, and which it is in the row. Its own knobs come after.
pub const ON: u32 = 0;
pub const PLACE: u32 = 1;
const FIRST: u32 = 2;
const NUMBERS: usize = 20 * UNITS;

/// How often the knobs that something moves are looked at, in samples.
pub const LOOK: usize = 128;

/// One of the knobs of an effect.
struct Knob {
    /// Its number in the effect itself.
    inner: u32,
    name: &'static str,
    /// From where to where, and where it rests.
    min: f32,
    max: f32,
    rest: f32,
    how: How,
}

#[derive(Clone, Copy)]
enum How {
    Line,
    Log,
    Pick(&'static [&'static str]),
    /// How long an echo is, as a part of a bar.
    Length,
}

const fn line(inner: u32, name: &'static str, min: f32, max: f32, rest: f32) -> Knob {
    Knob {
        inner,
        name,
        min,
        max,
        rest,
        how: How::Line,
    }
}
const fn log(inner: u32, name: &'static str, min: f32, max: f32, rest: f32) -> Knob {
    Knob {
        inner,
        name,
        min,
        max,
        rest,
        how: How::Log,
    }
}
const fn pick(inner: u32, name: &'static str, names: &'static [&'static str], rest: f32) -> Knob {
    Knob {
        inner,
        name,
        min: 0.0,
        max: names.len() as f32 - 1.0,
        rest,
        how: How::Pick(names),
    }
}

struct Unit {
    name: &'static str,
    make: fn() -> Box<dyn Plugin>,
    /// What is set once and has no knob here.
    fixed: &'static [(u32, f32)],
    knobs: &'static [Knob],
}

/// The knobs, by their places in the list below, for whoever wants one by name.
pub mod at {
    pub const DISTORTION: usize = 0;
    pub const CHORUS: usize = 1;
    pub const FLANGER: usize = 2;
    pub const PHASER: usize = 3;
    pub const EQUALIZER: usize = 4;
    pub const COMPRESSOR: usize = 5;
    pub const DELAY: usize = 6;
    pub const REVERB: usize = 7;
}
/// The `k`th of an effect's own knobs.
pub const fn own(n: usize, k: usize) -> u32 {
    unit(n) + FIRST + k as u32
}

fn units() -> &'static [Unit; UNITS] {
    static UNITS: LazyLock<[Unit; super::rack::UNITS]> = LazyLock::new(made);
    &UNITS
}

fn made() -> [Unit; UNITS] {
    static DISTORTION: [Knob; 5] = [
        pick(Saturator::CURVE, "Curve", &saturator::Curve::NAMES, 0.0),
        log(Saturator::DRIVE, "Drive", 1.0, 20.0, 3.0),
        line(Saturator::TONE, "Tone", -1.0, 1.0, 0.0),
        log(Saturator::ABOVE, "Only above", 20.0, 1_000.0, 20.0),
        line(Saturator::MIX, "Mix", 0.0, 1.0, 1.0),
    ];
    static CHORUS: [Knob; 5] = [
        log(Chorus::RATE, "Rate", 0.05, 5.0, 0.6),
        line(Chorus::DEPTH, "Depth", 0.0, 10.0, 2.5),
        pick(Chorus::VOICES, "Voices", &["None", "1", "2", "3", "4"], 2.0),
        line(Chorus::WIDTH, "Width", 0.0, 2.0, 1.0),
        line(Chorus::MIX, "Mix", 0.0, 1.0, 0.4),
    ];
    static FLANGER: [Knob; 5] = [
        log(Flanger::RATE, "Rate", 0.05, 5.0, 0.2),
        line(Flanger::DEPTH, "Depth", 0.0, 10.0, 2.0),
        log(Flanger::TIME, "Delay", 0.1, 10.0, 1.0),
        line(Flanger::FEEDBACK, "Feedback", -0.95, 0.95, 0.5),
        line(Flanger::MIX, "Mix", 0.0, 1.0, 0.5),
    ];
    static PHASER: [Knob; 6] = [
        pick(0, "Stages", &["4", "6"], 1.0),
        pick(2, "Colour", &OFF_ON, 0.0),
        log(3, "Rate", 0.05, 10.0, 0.4),
        line(4, "Depth", 0.0, 100.0, 80.0),
        line(5, "Middle", 0.0, 100.0, 50.0),
        line(6, "Mix", 0.0, 100.0, 50.0),
    ];
    static EQUALIZER: [Knob; 7] = [
        log(Equalizer::LOW_FREQ, "Low", 20.0, 1_000.0, 120.0),
        line(Equalizer::LOW_GAIN, "Low gain", -18.0, 18.0, 0.0),
        log(Equalizer::MID_FREQ, "Middle", 100.0, 10_000.0, 1_000.0),
        line(Equalizer::MID_GAIN, "Middle gain", -18.0, 18.0, 0.0),
        log(Equalizer::MID_Q, "Middle width", 0.3, 8.0, 0.8),
        log(Equalizer::HIGH_FREQ, "High", 1_000.0, 16_000.0, 6_000.0),
        line(Equalizer::HIGH_GAIN, "High gain", -18.0, 18.0, 0.0),
    ];
    static COMPRESSOR: [Knob; 6] = [
        line(Compressor::THRESHOLD, "Threshold", -48.0, 0.0, -18.0),
        log(Compressor::RATIO, "Ratio", 1.0, 20.0, 3.0),
        log(Compressor::ATTACK, "Attack", 0.1, 200.0, 10.0),
        log(Compressor::RELEASE, "Release", 5.0, 1_000.0, 120.0),
        line(Compressor::MAKEUP, "Make up", 0.0, 24.0, 4.0),
        line(Compressor::MIX, "Mix", 0.0, 1.0, 1.0),
    ];
    static DELAY: [Knob; 11] = [
        pick(Delay::SYNC, "Sync", &OFF_ON, 1.0),
        Knob {
            how: How::Length,
            ..line(Delay::DIVISION, "Length", 0.0, 0.0, 4.0)
        },
        log(Delay::TIME, "Time", 0.01, 2.0, 0.35),
        pick(Delay::PATTERN, "Pattern", &delay::Pattern::NAMES, 1.0),
        line(Delay::FEEDBACK, "Feedback", 0.0, 0.95, 0.4),
        log(Delay::LOW_CUT, "Low cut", 20.0, 2_000.0, 180.0),
        log(Delay::HIGH_CUT, "High cut", 200.0, 20_000.0, 6_000.0),
        line(Delay::SWAY, "Sway", 0.0, 1.0, 0.0),
        line(Delay::DUCK, "Duck", 0.0, 30.0, 0.0),
        line(Delay::MIX, "Mix", 0.0, 1.0, 0.25),
        // Last, though it is not the last anybody turns: a knob's number is its
        // place here, and projects know the others by theirs.
        line(Delay::MORPH, "Morph", 0.0, 1.0, 0.0),
    ];
    static REVERB: [Knob; 8] = [
        pick(Reverb::MODE, "Kind", &reverb::Mode::NAMES, 2.0),
        line(Reverb::ROOM, "Size", 0.0, 1.0, 0.6),
        log(Reverb::DECAY, "Decay", 0.1, 20.0, 2.2),
        line(Reverb::PRE_DELAY, "Pre-delay", 0.0, 250.0, 10.0),
        line(Reverb::DAMP, "Damping", 0.0, 1.0, 0.4),
        log(Reverb::LOW_CUT, "Low cut", 20.0, 1_000.0, 120.0),
        line(Reverb::WIDTH, "Width", 0.0, 1.0, 1.0),
        line(Reverb::MIX, "Mix", 0.0, 1.0, 0.25),
    ];
    fn plug<P: Plugin + 'static>(p: P) -> Box<dyn Plugin> {
        Box::new(p)
    }
    [
        Unit {
            name: "Distortion",
            make: || plug(Saturator::new()),
            // Four times over, and no louder for being driven.
            fixed: &[(Saturator::CLEAN, 1.0), (Saturator::AUTO, 1.0)],
            knobs: &DISTORTION,
        },
        Unit {
            name: "Chorus",
            make: || plug(Chorus::new()),
            fixed: &[],
            knobs: &CHORUS,
        },
        Unit {
            name: "Flanger",
            make: || plug(Flanger::new()),
            fixed: &[],
            knobs: &FLANGER,
        },
        Unit {
            name: "Phaser",
            make: || plug(Machine::new(MachineId::Phaser)),
            fixed: &[(1, 1.0)],
            knobs: &PHASER,
        },
        Unit {
            name: "Equalizer",
            make: || plug(Equalizer::new()),
            fixed: &[],
            knobs: &EQUALIZER,
        },
        Unit {
            name: "Compressor",
            make: || plug(Compressor::new()),
            fixed: &[],
            knobs: &COMPRESSOR,
        },
        Unit {
            name: "Delay",
            make: || plug(Delay::new()),
            fixed: &[],
            knobs: &DELAY,
        },
        Unit {
            name: "Reverb",
            make: || plug(Reverb::new()),
            fixed: &[],
            knobs: &REVERB,
        },
    ]
}

/// What each is called.
pub fn names() -> [&'static str; UNITS] {
    std::array::from_fn(|n| units()[n].name)
}

/// The numbers of an effect's own knobs, for whoever shows them.
pub fn knobs(n: usize) -> impl Iterator<Item = u32> {
    (0..units()[n].knobs.len()).map(move |k| own(n, k))
}

/// The knobs that something can move, by number.
pub const MOVED: [u32; 16] = [
    own(at::DISTORTION, 1),
    own(at::DISTORTION, 2),
    own(at::DISTORTION, 4),
    own(at::CHORUS, 1),
    own(at::CHORUS, 4),
    own(at::FLANGER, 2),
    own(at::FLANGER, 4),
    own(at::PHASER, 4),
    own(at::PHASER, 5),
    own(at::EQUALIZER, 2),
    own(at::EQUALIZER, 3),
    own(at::DELAY, 2),
    own(at::DELAY, 4),
    own(at::DELAY, 9),
    own(at::REVERB, 1),
    own(at::REVERB, 7),
];

/// The switch of the effect that a knob is of.
pub fn switch_of(id: u32) -> u32 {
    place_of(id).map_or(id, |(n, _)| unit(n) + ON)
}

/// What a knob is called.
pub fn name_of(id: u32) -> String {
    let Some((unit, knob)) = place_of(id) else {
        return String::new();
    };
    let u = &units()[unit];
    format!("{}: {}", u.name, u.knobs[knob].name)
}

/// Which effect's, and which of its own, a number is.
fn place_of(id: u32) -> Option<(usize, usize)> {
    let far = id.checked_sub(unit(0))?;
    let (n, k) = ((far / 20) as usize, (far % 20).checked_sub(FIRST)? as usize);
    (k < units().get(n)?.knobs.len()).then_some((n, k))
}

pub fn params() -> Vec<ParamInfo> {
    let lengths = delay::DIVISIONS.map(|(name, _)| name);
    let mut out = Vec::new();
    for (n, u) in units().iter().enumerate() {
        let called = |what: &str| format!("{}: {what}", u.name);
        let mut all = vec![
            ParamInfo::choice(unit(n) + ON, called("On"), &OFF_ON, 0.0),
            ParamInfo::stepped(
                unit(n) + PLACE,
                called("Place"),
                1.0,
                UNITS as f32,
                n as f32 + 1.0,
            ),
        ];
        for (k, knob) in u.knobs.iter().enumerate() {
            let (id, name) = (own(n, k), called(knob.name));
            all.push(match knob.how {
                How::Line => ParamInfo::new(id, name, knob.min, knob.max, knob.rest),
                How::Log => ParamInfo::new(id, name, knob.min, knob.max, knob.rest).log(),
                How::Pick(names) => ParamInfo::choice(id, name, names, knob.rest),
                How::Length => ParamInfo::choice(id, name, &lengths, knob.rest),
            });
        }
        out.extend(all.into_iter().map(|p| p.in_section(u.name)));
    }
    out
}

/// Whether a number is one of the effects'.
pub fn has(id: u32) -> bool {
    (unit(0)..unit(UNITS)).contains(&id)
}

/// An effect that is there, and how much of it.
struct Slot {
    plugin: Box<dyn Plugin>,
    on: bool,
    /// How much of it is heard, on its way from one to the other.
    open: Glide,
    /// How many samples in a row nothing has come out since it was off.
    quiet: usize,
    /// Whether there is anything in it.
    busy: bool,
}

/// Under this nothing is heard, 120 dB down.
const NOTHING: f32 = 1e-6;
/// How long a switch takes, in seconds.
const SWITCH: f32 = 0.015;

/// All of them, in their order.
pub struct Rack {
    rate: f32,
    slots: Vec<Slot>,
    order: [usize; UNITS],
    /// Every knob, by its number less the first.
    values: [f32; NUMBERS],
    /// What the moved ones come to, and whether any is moved.
    moved: [f32; MOVED.len()],
    /// How many samples of nothing there have been, in and out.
    quiet: usize,
    room: [Vec<f32>; 2],
    /// Whether anything has been through it since it was made ready.
    begun: bool,
}

impl Rack {
    pub fn new() -> Self {
        let slot = |u: &Unit| {
            let mut plugin = (u.make)();
            for (id, v) in u.fixed {
                plugin.set_param(*id, *v);
            }
            Slot {
                plugin,
                on: false,
                open: Glide::at(0.0),
                quiet: 0,
                busy: false,
            }
        };
        let mut new = Self {
            rate: 48_000.0,
            slots: units().iter().map(slot).collect(),
            order: std::array::from_fn(|n| n),
            values: [0.0; NUMBERS],
            moved: [0.0; MOVED.len()],
            quiet: 0,
            room: [Vec::new(), Vec::new()],
            begun: false,
        };
        for p in params() {
            new.turn(p.id, p.default);
        }
        new
    }

    /// Make everything ready, and empty it. Not on the audio thread.
    pub fn prepare(&mut self, rate: f32, block: usize) {
        self.rate = rate;
        let block = block.max(1);
        self.room = [vec![0.0; block], vec![0.0; block]];
        for (slot, u) in self.slots.iter_mut().zip(units()) {
            slot.plugin.prepare(rate, block);
            for (id, v) in u.fixed {
                slot.plugin.set_param(*id, *v);
            }
            slot.open = Glide::at(f32::from(u8::from(slot.on)));
            (slot.quiet, slot.busy) = (0, slot.on);
        }
        self.moved = [0.0; MOVED.len()];
        self.begun = false;
        // Nothing has been in any of them yet.
        self.quiet = usize::MAX / 2;
        for n in 0..UNITS {
            for k in 0..units()[n].knobs.len() {
                let id = own(n, k);
                self.hand_on(id, self.values[(id - unit(0)) as usize]);
            }
        }
    }

    /// Put a knob somewhere: `value` is within what it can be.
    pub fn turn(&mut self, id: u32, value: f32) {
        let far = (id - unit(0)) as usize;
        self.values[far.min(NUMBERS - 1)] = value;
        let n = far / 20;
        match far as u32 % 20 {
            ON => self.slots[n].on = value >= 0.5,
            PLACE => {
                let place = |n: usize| self.values[20 * n + PLACE as usize];
                self.order
                    .sort_unstable_by(|a, b| place(*a).total_cmp(&place(*b)).then(a.cmp(b)));
            }
            _ => self.hand_on(id, value),
        }
    }

    fn hand_on(&mut self, id: u32, value: f32) {
        if let Some((n, k)) = place_of(id) {
            let inner = units()[n].knobs[k].inner;
            self.slots[n].plugin.turn(inner, value);
        }
    }

    /// Take in how far each of the moved ones is moved, as a part of its way.
    pub fn look(&mut self, by: &[f32]) {
        for (which, by) in by.iter().enumerate().take(MOVED.len()) {
            if *by == 0.0 && self.moved[which] == 0.0 {
                continue;
            }
            self.moved[which] = *by;
            let id = MOVED[which];
            let Some((n, k)) = place_of(id) else {
                continue;
            };
            let knob = &units()[n].knobs[k];
            let value = self.values[(id - unit(0)) as usize];
            let to = match knob.how {
                How::Log => {
                    let long = (knob.max / knob.min).log2();
                    value * crate::synth::fast::exp2(by.clamp(-1.0, 1.0) * long)
                }
                _ => value + by * (knob.max - knob.min),
            };
            self.slots[n]
                .plugin
                .turn(knob.inner, to.clamp(knob.min, knob.max));
        }
    }

    pub fn song(&mut self, song: &[SongPosition]) {
        for slot in &mut self.slots {
            slot.plugin.set_song(song);
        }
    }

    /// Whether there is anything to do, now or later.
    pub fn awake(&self) -> bool {
        self.quiet < self.lasts() && self.slots.iter().any(|s| s.on || s.busy)
    }

    /// Something is about to be put in.
    pub fn wake(&mut self) {
        self.quiet = 0;
    }

    /// How long something may be in there with nothing coming out.
    fn lasts(&self) -> usize {
        let long = if self.slots[at::DELAY].on || self.slots[at::DELAY].busy {
            // The longest echo at the slowest song anybody has.
            9.0
        } else {
            0.5
        };
        (long * self.rate) as usize
    }

    /// Through all that are on. The same bits whatever the lengths of `l`.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32]) {
        if !std::mem::replace(&mut self.begun, true) {
            // Whatever is turned before an effect's first block is there at
            // once, and that block is this one, however long the song's is.
            for slot in &mut self.slots {
                slot.plugin.process(&mut [0.0], &mut [0.0], &[]);
            }
        }
        for (l, r) in l
            .chunks_mut(self.room[0].len().max(1))
            .zip(r.chunks_mut(self.room[0].len().max(1)))
        {
            self.some(l, r);
        }
    }

    fn some(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let loud = |l: &[f32], r: &[f32]| l.iter().chain(r).any(|x| x.abs() > NOTHING);
        let went_in = loud(l, r);
        for which in self.order {
            let slot = &mut self.slots[which];
            slot.open
                .go(f32::from(u8::from(slot.on)), (SWITCH * self.rate) as u32);
            if slot.on {
                (slot.busy, slot.quiet) = (true, 0);
            } else if !slot.busy {
                continue;
            }
            if slot.on && slot.open.still() {
                slot.plugin.process(l, r, &[]);
                continue;
            }
            // Being switched: what goes in is let in or shut out, and of what
            // comes out as much is heard.
            let [a, b] = &mut self.room;
            let (a, b) = (&mut a[..n], &mut b[..n]);
            let mut open = slot.open;
            for k in 0..n {
                let by = ease(open.next());
                (a[k], b[k]) = (l[k] * by, r[k] * by);
            }
            slot.plugin.process(a, b, &[]);
            for k in 0..n {
                let by = ease(slot.open.next());
                l[k] += (a[k] - l[k]) * by;
                r[k] += (b[k] - r[k]) * by;
            }
            if !slot.on {
                slot.quiet = if loud(a, b) { 0 } else { slot.quiet + n };
                let long = if which == at::DELAY { 9.0 } else { 0.5 };
                slot.busy = slot.quiet < (long * self.rate) as usize;
            }
        }
        self.quiet = match went_in || loud(l, r) {
            true => 0,
            false => self.quiet.saturating_add(n),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_knob_is_one_the_effect_has_and_goes_no_further_than_it_does() {
        for u in units() {
            let p = (u.make)();
            assert_eq!(p.latency(), 0, "{}", u.name);
            let all = p.params();
            for k in u.knobs {
                let inner = all.iter().find(|p| p.id == k.inner);
                let inner = inner.unwrap_or_else(|| panic!("{}: {}", u.name, k.name));
                println!("{} {}: {} to {}", u.name, k.name, inner.min, inner.max);
                if !matches!(k.how, How::Length) {
                    let least = if k.name == "Voices" { 1.0 } else { k.min };
                    assert!(least >= inner.min - 1e-4, "{} {}", u.name, k.name);
                    assert!(k.max <= inner.max + 1e-4, "{} {}", u.name, k.name);
                }
            }
            for (id, _) in u.fixed {
                assert!(all.iter().any(|p| p.id == *id));
            }
        }
    }

    #[test]
    fn off_it_does_nothing_and_a_switch_does_not_click() {
        let mut rack = Rack::new();
        rack.prepare(48_000.0, 256);
        let sine = |k: usize| (k as f32 * 0.02).sin() * 0.3;
        let run = |rack: &mut Rack, from: usize, n: usize| {
            let mut out = Vec::new();
            for b in 0..n {
                let mut l: Vec<f32> = (0..256).map(|k| sine(from + 256 * b + k)).collect();
                let mut r = l.clone();
                rack.run(&mut l, &mut r);
                out.extend(l);
            }
            out
        };
        let dry = run(&mut rack, 0, 8);
        assert!((0..2_048).all(|k| dry[k] == sine(k)));
        for n in 0..UNITS {
            rack.turn(unit(n) + ON, 1.0);
            let on = run(&mut rack, 2_048, 16);
            rack.turn(unit(n) + ON, 0.0);
            let off = run(&mut rack, 2_048 + 4_096, 16);
            let all: Vec<f32> = on.into_iter().chain(off).collect();
            let jump = all
                .windows(2)
                .fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            println!("{}: {jump}", names()[n]);
            // The sine itself goes six thousandths a sample.
            assert!(jump < 0.06, "{}: {jump}", names()[n]);
            assert!((all[8_000] - sine(2_048 + 8_000)).abs() < 1e-6);
        }
    }

    #[test]
    fn a_delay_here_goes_over_into_a_reverb_as_well() {
        let morph = own(at::DELAY, 10);
        assert_eq!(name_of(morph), "Delay: Morph");
        // How much of the second after a click is louder than a hundredth of
        // the loudest of it: some echoes, or a tail.
        let filled = |to: f32| {
            let mut rack = Rack::new();
            rack.turn(unit(at::DELAY) + ON, 1.0);
            rack.turn(own(at::DELAY, 9), 1.0);
            rack.turn(morph, to);
            rack.prepare(48_000.0, 256);
            let mut l = vec![0.0; 48_000];
            l[0] = 1.0;
            let mut r = l.clone();
            rack.run(&mut l, &mut r);
            let peaks: Vec<f32> = l
                .chunks(480)
                .map(|x| x.iter().fold(0.0f32, |m, x| m.max(x.abs())))
                .collect();
            let most = peaks.iter().fold(0.0f32, |m, x| m.max(*x));
            assert!(most > 1e-3, "{to}: {most}");
            peaks.iter().filter(|x| **x > most * 0.01).count()
        };
        let (echoes, reverb) = (filled(0.0), filled(1.0));
        assert!(echoes < 30 && reverb > 80, "{echoes} and {reverb}");
    }

    #[test]
    fn the_order_is_what_it_is_told() {
        let mut rack = Rack::new();
        assert_eq!(rack.order, [0, 1, 2, 3, 4, 5, 6, 7]);
        rack.turn(unit(7) + PLACE, 1.0);
        assert_eq!(rack.order, [0, 7, 1, 2, 3, 4, 5, 6]);
        rack.turn(unit(0) + PLACE, 8.0);
        assert_eq!(rack.order, [7, 1, 2, 3, 4, 5, 6, 0]);
    }
}
