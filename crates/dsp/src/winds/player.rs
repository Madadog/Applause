//! **Whoever plays it**: one person with one instrument, who has one breath and
//! can play one note with it. How many there are and which of them plays what is
//! [`ensemble`](super::ensemble)'s business.
//!
//! * **A note begins** with the tongue, which lets the breath go all at once, or
//!   it goes on from the one before: other fingers, the same breath. Nothing
//!   that was in the tube is thrown away, either way.
//! * **Keys that are held** are remembered: when the last one comes up the one
//!   before it is played again, as anybody expects who has played a line on a
//!   keyboard.
//! * **The breath** is moved along a little at a time, some fifteen hundred
//!   times a second, and with it everything a mouth, a tongue and a hand do:
//!   vibrato, a rolled R, a fall, a wah.
//!
//! How hard a note is struck is how hard it is blown. That makes it louder, and
//! it makes it brighter, and the two can be told apart ([`Settings::dynamics`],
//! [`Settings::touch`]).

use std::collections::VecDeque;

use applause_plugin::{NoteEvent, NoteExpr, Watch};

use super::bell::{Bell, Shape, HARMON, MUTES, PLUNGER, STEM};
use super::noises::{self, Noises};
use super::params::{Does, Moves, Overlap, Settings, PLAYERS};
use super::tube::abreast::{self, Blows, ABREAST};
use super::tube::{fingered, Blow, Blown, Bore, Fingered, Pipe, HIGHEST};
use super::ways::{Again, Begin, Hand, Into, Length, Manner, Out, Shake, Sound, Swell};
use crate::analog::osc::Down;
use crate::crowd::{Apart, Holding, Sway, Turn};
use crate::parts::wide::Path;
use crate::strings::touch::{rise, Hiss};
use crate::MAX_BLOCK;

/// Samples after which it is thought about what to do next.
pub(super) const TICK: usize = 32;
/// Keys that are remembered.
const HELD: usize = 16;
/// What somebody has been told and not done yet.
const ORDERS: usize = 256;
/// Notes that can begin before anybody asks which have.
const BEGUN: usize = 6;
/// As many more than one each player can be heard as.
pub(super) const MORE: usize = 2;
/// How many numbers a reading has, for who watches: see [`Told`].
pub const TOLD: usize = 9;
/// Seconds after a note in which another can still go on from it.
const STILL: f32 = 0.2;
/// Quieter than this is nothing.
const SILENT: f32 = 2e-6;
/// Seconds that somebody blows for at the least, and again as many for what
/// takes longer to come.
const LEAST: f32 = 0.02;

/// What the instrument says of somebody who plays, or of its key switches.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Told {
    Note {
        /// Whose it is, 0 for the first player there is.
        who: usize,
        /// Semitones, as it sounds.
        pitch: f32,
        loud: f32,
        /// How much breath there is, from 0 to 1, and how hard it is.
        breath: f32,
        hard: f32,
        /// Which partial it is of a tube of what pitch.
        partial: u32,
        tube: f32,
        /// How far open the hand over the bell is.
        hand: f32,
    },
    /// The way of playing the last key switch chose, if any has.
    Way(Option<usize>),
}

impl Told {
    pub fn read(r: &[f32]) -> Option<Told> {
        let [kind, who, pitch, loud, breath, hard, partial, tube, hand] =
            *r.first_chunk::<TOLD>()?;
        Some(match kind as i32 {
            1 => Told::Note {
                who: who as usize,
                pitch,
                loud,
                breath,
                hard,
                partial: partial as u32,
                tube,
                hand,
            },
            _ => Told::Way((who >= 0.0).then_some(who as usize)),
        })
    }
}

/// A note about to begin.
#[derive(Clone, Copy, Debug)]
pub(super) struct Press {
    pub key: u8,
    pub pitch: f32,
    pub velocity: f32,
    pub m: Manner,
    /// Samples it lasts, if anybody knows.
    pub lasts: Option<u32>,
    /// Where the player's own finger or lip has it, for this note alone:
    /// semitones, and as much as a wheel turned from 0 to 1.
    pub bend: f32,
    pub wheel: f32,
    /// How hard its own key is pressed.
    pub pressure: f32,
    /// What this player makes of it, being who they are, and what those make of
    /// it who are made of this one.
    pub turn: Turn,
    pub others: [Turn; MORE],
}

impl Press {
    pub const NONE: Press = Press {
        key: 0,
        pitch: 60.0,
        velocity: 0.0,
        m: Manner {
            begin: Begin::Usual,
            length: Length::Usual,
            sound: Sound::Tone,
            again: Again::Once,
            half: false,
            into: Into::There,
            out: Out::Stop,
            swell: Swell::Even,
            accent: false,
            soft: false,
            ghost: false,
            vibrato: None,
            shake: Shake::Usual,
            mute: None,
            hand: Hand::Usual,
            growl: false,
            sing: false,
            subtone: false,
            breathy: false,
            brassy: false,
            split: false,
            harmonic: false,
            crack: false,
        },
        lasts: None,
        bend: 0.0,
        wheel: 0.0,
        pressure: 0.0,
        turn: Turn::PLAIN,
        others: [Turn::PLAIN; MORE],
    };

    /// Something is done to this note and to no other.
    pub fn hear(&mut self, which: NoteExpr, value: f32) {
        match which {
            NoteExpr::Tuning => self.bend = value,
            NoteExpr::Modulation => self.wheel = value.clamp(0.0, 1.0),
            NoteExpr::Pressure => self.pressure = value.clamp(0.0, 1.0),
        }
    }
}

/// A note that has begun, for those who are made of whoever plays it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Begun {
    pub at: u64,
    /// Seconds after the beat that whoever plays it was.
    pub late: f32,
    pub others: [Turn; MORE],
    /// There was nothing before it: whoever plays had put it down.
    pub fresh: bool,
}

/// What a player is told to do, when its time comes.
#[derive(Clone, Copy, Debug)]
pub(super) enum Order {
    Press(Press),
    Lift(u8),
    /// Anything that is not a note.
    Hear(NoteEvent),
    /// Put it down.
    LeaveOff,
}

/// Who somebody is, and how far from anybody else.
#[derive(Clone, Copy, Debug)]
pub(super) struct Among {
    pub apart: Apart,
    /// Times the usual rate and depth of the vibrato.
    pub rate: f32,
    pub depth: f32,
}

/// The way from one pitch to another.
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f32,
    t: f32,
    over: f32,
    /// What it goes through: everything, every semitone, or what the tube has.
    by: By,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum By {
    Itself,
    Semitones,
    Partials,
}

/// The note that is being played.
#[derive(Clone, Copy, Debug)]
struct Note {
    p: Press,
    /// Its key is down; or it is up and the pedal is.
    on: bool,
    kept: bool,
    /// Somebody blows.
    blown: bool,
    /// And is to stop.
    over: bool,
    glide: Option<Glide>,
    /// Seconds since it began, since the tongue last let go, since the pitch
    /// last changed, and since it was stopped.
    age: f32,
    tongued: f32,
    since: f32,
    gone: f32,
    /// How much breath there is.
    breath: f32,
    /// Seconds in which it comes.
    comes: f32,
    /// Seconds to the next stroke of the tongue, or of a trill.
    again: f32,
    above: bool,
    /// Where a step on the way was last.
    step: f32,
    had: Fingered,
    /// Where a rolled R and a growl are in their turn.
    rolls: f32,
    wanders: f32,
    /// How loud the breath alone is.
    whisper: f32,
}

impl Note {
    const NONE: Note = Note {
        p: Press::NONE,
        on: false,
        kept: false,
        blown: false,
        over: false,
        glide: None,
        age: 0.0,
        tongued: 0.0,
        since: 0.0,
        gone: 0.0,
        breath: 0.0,
        comes: 0.01,
        again: 0.0,
        above: false,
        step: 60.0,
        had: Fingered {
            partial: 1,
            tube: 60.0,
        },
        rolls: 0.0,
        wanders: 0.0,
        whisper: 0.0,
    };
}

/// What the player's hands and feet are doing that is not a note.
#[derive(Clone, Copy, Debug)]
struct Wheels {
    /// -1 to 1.
    bend: f32,
    wheel: f32,
    pressure: f32,
    louder: f32,
    /// A breath controller, if there is one: it says how hard to blow.
    breath: Option<f32>,
    pedal: bool,
}

impl Wheels {
    const REST: Wheels = Wheels {
        bend: 0.0,
        wheel: 0.0,
        pressure: 0.0,
        louder: 1.0,
        breath: None,
        pedal: false,
    };
}

pub(super) struct Player {
    s: Settings,
    among: Among,
    holding: Holding,
    sway: Sway,
    rate: f64,
    now: u64,
    /// How many steps are worked out for one that is heard.
    times: usize,
    pipe: Pipe,
    down: Down,
    wide: Box<[f32]>,
    /// What is heard of the last that was played, and see [`heard`](Self::heard).
    heard: Box<[f32]>,
    bends: Box<[[f32; 2]]>,
    plays: bool,
    bell: Bell,
    noises: Noises,
    note: Note,
    /// Keys that are down, in the order they went.
    held: [Press; HELD],
    n: usize,
    orders: VecDeque<(u64, Order)>,
    /// What has begun since anybody asked.
    begun: [Option<Begun>; BEGUN],
    w: Wheels,
    dice: Hiss,
    nth: u32,
    /// How loud it is, and how much louder with every sample.
    loud: f32,
    louder: f32,
    hand: f32,
    hard: f32,
    /// The pitch is another altogether, and is gone to in so many seconds.
    jumps: Option<f32>,
    quiet: u32,
    asleep: bool,
    bent: f32,
    deep: f32,
    pitch: f32,
}

/// As good as any to begin with.
const DICE: u32 = 0x5EED_A1B7;

fn times(rate: f64) -> usize {
    match rate {
        r if r < 35_000.0 => 4,
        r if r < 70_000.0 => 2,
        _ => 1,
    }
}

/// The most samples that are played at a time.
pub const PART: usize = 256;

/// All of `players` play the next `n` samples, from `begun` on: see
/// [`Player::heard`]. They think at the same moments, and those that are told
/// nothing in between and blow in the same way do so [together](abreast).
pub(super) fn play(path: Path, players: &mut [Player], begun: u64, n: usize) {
    players.iter_mut().for_each(|p| p.start(begun, n));
    let end = begun + n as u64;
    let mut now = begun;
    while now < end {
        let next = (now + TICK as u64 - now % TICK as u64).min(end);
        let (at, all) = ((now - begun) as usize, (next - now) as usize);
        // Whoever would go all of the way at once waits for the others, and the
        // rest get there by themselves.
        let mut waits = [false; PLAYERS];
        for (p, waits) in players.iter_mut().zip(&mut waits) {
            while p.plays && p.now < next {
                let n = p.think(next);
                let at = (p.now - begun) as usize;
                p.bends[at..at + n].fill([p.bent, p.deep]);
                p.now += n as u64;
                if n == all {
                    *waits = !p.asleep;
                } else if !p.asleep {
                    abreast::run(path, &mut one(p.tube(n)));
                    if p.goes_out(at, n) {
                        p.noises.add(&mut p.heard[at..at + n]);
                    }
                    p.is_out(at, n);
                }
            }
        }
        let mut left = waits;
        while let Some(first) = left.iter().position(|w| *w) {
            let way = players[first].pipe.way();
            let mut some = [const { None }; ABREAST];
            let mut places = some.iter_mut();
            for (p, left) in players.iter_mut().zip(&mut left) {
                if *left && p.pipe.way() == way {
                    let Some(place) = places.next() else { break };
                    *place = Some(p.tube(all));
                    *left = false;
                }
            }
            abreast::run(path, &mut some);
        }
        let mut breathes = [false; PLAYERS];
        let waited = players.iter_mut().zip(waits).zip(&mut breathes);
        for ((p, _), breathes) in waited.filter(|p| p.0 .1) {
            *breathes = p.goes_out(at, all);
        }
        let mut breath = (players.iter_mut().zip(breathes))
            .filter(|p| p.1)
            .map(|(p, _)| (&mut p.noises, &mut p.heard[at..at + all]))
            .fuse();
        loop {
            let mut some = std::array::from_fn(|_| breath.next());
            if some[0].is_none() {
                break;
            }
            noises::breathe(path, &mut some);
        }
        drop(breath);
        for (p, _) in players.iter_mut().zip(waits).filter(|p| p.1) {
            p.is_out(at, all);
        }
        now = next;
    }
}

fn one(blows: Blows) -> [Option<Blows>; ABREAST] {
    let mut one = [const { None }; ABREAST];
    one[0] = Some(blows);
    one
}

impl Player {
    /// Somebody with nothing in their hands: see [`prepare`](Self::prepare).
    pub fn new(nth: u32) -> Self {
        let seed = DICE ^ nth.wrapping_mul(0x9E37_79B9);
        Player {
            s: Settings::read(&Default::default()),
            among: Among {
                apart: Apart::MACHINE,
                rate: 1.0,
                depth: 1.0,
            },
            holding: Holding::default(),
            sway: Sway::STILL,
            rate: 48_000.0,
            now: 0,
            times: 1,
            pipe: Pipe::new(1000.0, seed),
            down: Down::new(1),
            wide: Box::default(),
            heard: Box::default(),
            bends: Box::default(),
            plays: false,
            bell: Bell::new(48_000.0),
            noises: Noises::new(48_000.0, seed),
            note: Note::NONE,
            held: [Press::NONE; HELD],
            n: 0,
            orders: VecDeque::with_capacity(ORDERS),
            begun: [None; BEGUN],
            w: Wheels::REST,
            dice: Hiss(seed | 1),
            nth,
            loud: 0.0,
            louder: 0.0,
            hand: 1.0,
            hard: 0.0,
            jumps: None,
            quiet: u32::MAX,
            asleep: true,
            bent: 0.0,
            deep: 0.0,
            pitch: 60.0,
        }
    }

    /// Room for everything there will ever be, at this rate.
    pub fn prepare(&mut self, rate: f64) {
        self.rate = rate;
        self.times = times(rate);
        let seed = DICE ^ self.nth.wrapping_mul(0x9E37_79B9);
        self.pipe = Pipe::new((rate * self.times as f64) as f32, seed);
        self.down = Down::new(self.times);
        self.wide = vec![0.0; 4 * TICK.min(MAX_BLOCK)].into_boxed_slice();
        self.heard = vec![0.0; PART].into_boxed_slice();
        self.bends = vec![[0.0; 2]; PART].into_boxed_slice();
        self.plays = false;
        self.bell = Bell::new(rate as f32);
        self.noises = Noises::new(rate as f32, seed.rotate_left(7));
        self.dice = Hiss(seed.rotate_left(13) | 1);
        self.pipe.become_a(self.s.make);
        self.note = Note::NONE;
        self.n = 0;
        self.orders.clear();
        self.begun = [None; BEGUN];
        self.w = Wheels::REST;
        self.quiet = u32::MAX;
        self.asleep = true;
        self.loud = 0.0;
        self.louder = 0.0;
        (self.bent, self.deep) = (0.0, 0.0);
    }

    /// Have this instrument from now on, and be this one of several.
    pub fn become_a(&mut self, s: Settings, among: Among) {
        self.among = among;
        if s.make != self.s.make {
            self.pipe.become_a(s.make);
        }
        self.s = s;
    }

    /// Something to do, at `at` and after what was said before.
    pub fn order(&mut self, at: u64, what: Order) {
        let note = |o: &Order| matches!(o, Order::Press(_));
        // The note before this one is played before it, however late that is.
        let before = self.orders.iter().rev().find(|o| note(&o.1));
        let at = at.max(before.map_or(0, |o| o.0));
        if note(&what) {
            // Who begins a note has let go of the last by then.
            let late = self.orders.iter_mut().rev();
            let late = late.take_while(|(t, o)| *t > at && !note(o));
            late.for_each(|(t, _)| *t = at);
        }
        let at = at.max(self.orders.back().map_or(0, |o| o.0));
        // Too much at once: the oldest is done at once and not forgotten.
        if self.orders.len() == ORDERS {
            if let Some((_, o)) = self.orders.pop_front() {
                self.heed(o);
            }
        }
        self.orders.push_back((at, what));
    }

    /// If the note of `from` is still to begin at `at`, `p` is played instead of
    /// it. What waits here may be long begun by then: a block is told of all at
    /// once, before any of it is played.
    pub fn instead(&mut self, from: u8, p: Press, at: u64) -> bool {
        let waits = self.orders.iter_mut().rev().find_map(|(t, o)| match o {
            Order::Press(q) if q.key == from && *t > at => Some(q),
            _ => None,
        });
        match waits {
            Some(q) => {
                *q = Press {
                    turn: q.turn,
                    others: q.others,
                    ..p
                };
                true
            }
            None => false,
        }
    }

    /// Everything that has begun since this was asked last, in its order.
    pub fn begun(&mut self) -> impl Iterator<Item = Begun> + '_ {
        self.begun.iter_mut().map_while(Option::take)
    }

    /// Whether anything is blown, or a key of theirs is down.
    #[cfg(test)]
    pub fn blows(&self) -> bool {
        self.note.blown || self.n > 0 || self.note.on || self.note.kept
    }

    /// Where the pitch is that they mean to play, and what comes of it.
    #[cfg(test)]
    pub fn pitches(&self) -> (f32, f32) {
        (self.note.p.pitch, self.pitch)
    }

    // -- what they are told ---------------------------------------------------

    fn heed(&mut self, o: Order) {
        match o {
            Order::Press(p) => {
                self.forget(p.key);
                if self.n == HELD {
                    self.held.rotate_left(1);
                    self.n -= 1;
                }
                self.held[self.n] = p;
                self.n += 1;
                let begun = Begun {
                    at: self.now,
                    late: p.turn.late,
                    others: p.others,
                    fresh: self.asleep,
                };
                let free = self.begun.iter().position(Option::is_none);
                if free.is_none() {
                    // More than anybody plays: the first is as good as over.
                    self.begun.rotate_left(1);
                }
                self.begun[free.unwrap_or(BEGUN - 1)] = Some(begun);
                self.begin(p);
            }
            Order::Lift(key) => self.lift(key),
            Order::Hear(e) => self.event(&e),
            Order::LeaveOff => self.put_down(),
        }
    }

    fn forget(&mut self, key: u8) {
        if let Some(i) = self.held[..self.n].iter().position(|p| p.key == key) {
            self.held[i..self.n].rotate_left(1);
            self.n -= 1;
        }
    }

    /// How far down a pitch is on the instrument, in octaves from a middle one:
    /// what is low takes longer.
    fn low(&self, pitch: f32) -> f32 {
        ((60.0 - pitch) / 12.0).clamp(-2.0, 3.0)
    }

    fn begin(&mut self, p: Press) {
        let s = self.s;
        let was = self.note;
        let blows = was.blown && (was.on || was.kept);
        let still = was.breath > 0.1 && (was.blown || was.gone < STILL);
        let tone = |m: &Manner| m.sound == Sound::Tone;
        let slurred = tone(&p.m)
            && tone(&was.p.m)
            && match p.m.begin {
                Begin::Slur => still,
                Begin::Tongue | Begin::Breath => false,
                Begin::Usual => s.overlap == Overlap::Slur && blows,
            };
        let before = if was.breath > 0.02 { was.step } else { p.pitch };
        let far = (p.pitch - before).abs();
        let mut n = Note {
            p,
            on: true,
            blown: true,
            step: p.pitch,
            breath: was.breath,
            rolls: was.rolls,
            wanders: was.wanders,
            ..Note::NONE
        };
        let low = self.low(p.pitch);
        if slurred {
            // The breath goes on, and dips as the fingers change or the lips
            // look for another partial.
            let dip = match s.moves {
                Moves::Holes | Moves::Keys => 0.93,
                Moves::Valves => 0.85,
                Moves::Slide | Moves::Nothing => 0.7,
            };
            n.breath = was.breath * dip;
            n.comes = 0.02;
            n.tongued = was.tongued;
            n.since = was.since;
            self.holding.go_on(&p.turn);
        } else {
            // The tongue is quick, but the air has to be got going.
            let soft = 1.0 + 1.2 * (0.6 - p.velocity).max(0.0);
            let how = match p.m.begin {
                Begin::Breath => 6.0,
                _ if p.m.accent => 0.6,
                _ => 1.0,
            };
            n.comes = s.attack * p.turn.begins * soft * how * 1.25f32.powf(low.max(-1.0));
            // What still sounds is stopped by the tongue, and not altogether.
            n.breath = was.breath.min(0.3);
            match was.breath > 0.05 && was.blown {
                true => self.holding.go_on(&p.turn),
                false => self.holding = Holding::begin(&p.turn),
            }
            if p.m.begin != Begin::Breath && p.m.sound != Sound::Keys {
                let hz = if s.make.blown == Blown::Lips {
                    900.0
                } else {
                    2600.0
                };
                let loud = 0.22 * s.tongue * (0.3 + 0.7 * p.velocity);
                self.noises.knock(loud, hz, 0.006);
            }
        }
        // Whatever moves to make it another note is heard.
        if far > 0.1 || p.m.sound == Sound::Keys || was.breath <= 0.02 {
            self.clap(&p, far);
        }
        self.jumps = Some(match slurred {
            true => s.slur,
            false => 0.004,
        });
        let quick = |over: f32| match p.lasts {
            Some(l) => over.min(0.6 * l as f32 / self.rate as f32),
            None => over,
        };
        let by = match (s.moves, s.make.blown) {
            (Moves::Slide | Moves::Holes, _) => By::Itself,
            _ => By::Semitones,
        };
        n.glide = match p.m.into {
            Into::There if slurred && s.moves == Moves::Slide && far > 0.1 => {
                // As far as the arm has to go, which is no way at all to a note
                // of another partial.
                let (a, b) = (was.had.tube, self.finger(p.pitch, 0.0).tube);
                let arm = (a - b).abs();
                (arm > 0.3).then_some(Glide {
                    from: p.pitch + (a - b).clamp(-7.0, 7.0),
                    t: 0.0,
                    over: quick(0.035 + 0.006 * arm),
                    by: By::Itself,
                })
            }
            Into::There | Into::Bend => None,
            Into::Scoop => Some(Glide {
                from: p.pitch - 1.6,
                t: 0.0,
                over: quick(0.13),
                by: By::Itself,
            }),
            Into::Plop => Some(Glide {
                from: p.pitch + 8.0,
                t: 0.0,
                over: quick(0.12),
                by,
            }),
            Into::Rip => Some(Glide {
                from: p.pitch - 12.0,
                t: 0.0,
                over: quick(0.16),
                by: match s.make.blown {
                    Blown::Lips => By::Partials,
                    _ => by,
                },
            }),
            Into::Slide => {
                let from = if far > 0.1 { before } else { p.pitch - 3.0 };
                Some(Glide {
                    from,
                    t: 0.0,
                    over: quick(s.slide * (0.7 + 0.1 * (p.pitch - from).abs())),
                    by,
                })
            }
        };
        match p.m.sound {
            Sound::Tone | Sound::Air => {}
            Sound::Slap => {
                n.blown = false;
                n.breath = 0.0;
                n.whisper = 0.9 * (0.3 + 0.7 * p.velocity);
                self.noises.knock(0.25 * p.velocity, 1800.0, 0.004);
            }
            Sound::Keys => {
                n.blown = false;
                n.breath = 0.0;
                n.whisper = 0.12 * p.velocity;
            }
        }
        self.note = n;
        self.asleep = false;
        self.quiet = 0;
    }

    /// The noise of the works, going `far`.
    fn clap(&mut self, p: &Press, far: f32) {
        let s = &self.s;
        let only = p.m.sound == Sound::Keys;
        let much = if only { 1.2 } else { s.clicks };
        let (loud, hz, over) = match s.moves {
            Moves::Keys => (0.10, 1400.0, 0.006),
            Moves::Valves => (0.08, 700.0, 0.009),
            Moves::Holes => (0.05, 900.0, 0.004),
            Moves::Slide | Moves::Nothing if only => (0.05, 600.0, 0.006),
            _ => return,
        };
        let more = (0.5 + 0.08 * far).min(1.2) * (0.6 + 0.4 * p.velocity);
        // Larger works are lower.
        let hz = hz * 2f32.powf(-0.4 * self.low(self.s.lowest));
        self.noises.knock(much * loud * more, hz, over);
        if only {
            self.noises.knock(much * loud * more, 0.4 * hz, 2.0 * over);
        }
    }

    fn lift(&mut self, key: u8) {
        self.forget(key);
        if self.note.p.key != key || !self.note.on {
            return;
        }
        self.note.on = false;
        if self.w.pedal {
            self.note.kept = true;
            return;
        }
        self.go_back();
    }

    /// Nothing holds the note any longer: back to the one that is still held, if
    /// one is.
    fn go_back(&mut self) {
        match self.n {
            0 => self.stop(),
            n => {
                let mut p = self.held[n - 1];
                p.m.into = Into::There;
                p.m.swell = Swell::Even;
                self.begin(p);
            }
        }
    }

    /// No more breath: as soon as there has been any, for a key that is only
    /// touched is a short note and not none.
    fn stop(&mut self) {
        let n = &mut self.note;
        n.over = true;
        (n.on, n.kept) = (false, false);
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::PitchBend { value, .. } => self.w.bend = f32::from(value) / 8192.0,
            NoteEvent::ChannelPressure { value, .. } => {
                self.w.pressure = f32::from(value) / 127.0;
            }
            NoteEvent::Cc {
                controller, value, ..
            } => {
                let v = f32::from(value) / 127.0;
                match controller {
                    1 => self.w.wheel = v,
                    2 => self.w.breath = Some(v),
                    11 => self.w.louder = v,
                    64 => {
                        self.w.pedal = value >= 64;
                        if !self.w.pedal && self.note.kept {
                            self.go_back();
                        }
                    }
                    _ => {}
                }
            }
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                // One that is held and not heard is gone back to as it is.
                let held = self.held[..self.n].iter_mut();
                let all = held.chain([&mut self.note.p]);
                all.filter(|p| p.key == pitch)
                    .for_each(|p| p.hear(which, value));
            }
            _ => {}
        }
    }

    // -- what they do, a little at a time -------------------------------------

    fn finger(&self, pitch: f32, over: f32) -> Fingered {
        let s = &self.s;
        fingered(pitch, s.tube - over, s.span, s.make.bore.odd())
    }

    /// How much of it whatever does `what` comes to.
    fn does(&self, what: Does) -> f32 {
        let one = |does: Does, v: f32| if does == what { v } else { 0.0 };
        let wheel = self.w.wheel.max(self.note.p.wheel);
        let pressure = self.w.pressure.max(self.note.p.pressure);
        one(self.s.wheel, wheel).max(one(self.s.pressure, pressure))
    }

    /// How hard it is blown, from 0 to 1, and how much louder than its key was
    /// struck, in dB.
    fn blowing(&self) -> (f32, f32) {
        let n = &self.note;
        let m = &n.p.m;
        let struck = match self.w.breath {
            // Whoever blows into a controller says it themselves.
            Some(b) => b * (0.75 + 0.25 * n.p.velocity),
            None => n.p.velocity,
        };
        let mut hard = struck;
        if m.accent {
            hard = 0.25 + 0.85 * hard;
        }
        if m.soft {
            hard *= 0.5;
        }
        if m.ghost {
            hard = 0.12;
        }
        let long = n.p.lasts.map_or(1.6, |l| l as f32 / self.rate as f32);
        let on = (n.age / long.max(0.05)).min(1.0);
        hard *= match m.swell {
            Swell::Even => 1.0,
            Swell::Louder => 0.12 + 0.95 * on * on.sqrt(),
            Swell::Softer => 1.05 - 0.95 * on,
            Swell::Struck => {
                let down = 0.35 + 0.65 * (-n.age / 0.07).exp();
                let up = if m.length == Length::Full {
                    on * on
                } else {
                    0.0
                };
                down + (1.0 - down) * up
            }
        };
        let more = 0.45 * self.does(Does::Louder);
        hard += more * (1.1 - hard).max(0.0);
        (hard, 20.0 * self.w.louder.max(1e-3).log10())
    }

    /// `dt` seconds later.
    fn move_on(&mut self, dt: f32) {
        let s = self.s;
        let m = self.note.p.m;
        self.sway = self.holding.go(
            dt,
            s.vibrato_rate * self.among.rate * self.shaking().1,
            &self.among.apart,
        );
        let n = &mut self.note;
        n.age += dt;
        n.tongued += dt;
        n.since += dt;
        if !n.blown {
            n.gone += dt;
        }
        if n.over && n.blown && n.age > LEAST + n.comes.min(LEAST) {
            (n.blown, n.gone) = (false, 0.0);
        }
        if m.length == Length::Short && n.blown {
            let long = n.p.lasts.map_or(1.0, |l| l as f32 / self.rate as f32);
            if n.age > s.short.min(0.55 * long).max(0.03) {
                (n.blown, n.gone) = (false, 0.0);
            }
        }

        // -- the breath
        let (hard, over) = self.blowing();
        let n = &mut self.note;
        let falls = n.p.m.out != Out::Stop && !n.blown;
        let ends = match (falls, m.length) {
            (true, _) => 0.45,
            (_, Length::Short) => s.release.min(0.03),
            _ => s.release,
        };
        n.breath = match n.blown {
            true => (n.breath + dt / n.comes.max(0.001)).min(1.0),
            // To nothing, and not merely nearly.
            false => (n.breath - dt / ends.max(0.003) * (0.25 + 1.2 * n.breath)).max(0.0),
        };
        let mut breath = n.breath;
        let mut tongued = (-n.tongued / 0.03).exp();
        let mut shakes = 0.0;
        match m.again {
            Again::Tongued if n.blown => {
                n.again += dt * s.repeat * (1.0 + 0.1 * self.dice.draw() * s.human);
                if n.again >= 1.0 {
                    n.again -= 1.0;
                    let loud = 0.14 * s.tongue * (0.3 + 0.7 * n.p.velocity);
                    self.noises.knock(loud, 2200.0, 0.005);
                }
                // Struck, and shut off before the next.
                let t = n.again;
                breath *= rise((t / 0.16).min(1.0))
                    * (1.0 - 0.9 * rise(((t - 0.72) / 0.2).clamp(0.0, 1.0)));
                tongued = tongued.max(0.6 * (-t * 6.0).exp());
            }
            Again::Trill | Again::Shake if n.blown => {
                let quick = if m.again == Again::Shake { 0.85 } else { 1.0 };
                n.again += 2.0 * dt * s.trill * quick * (1.0 + 0.12 * self.dice.draw() * s.human);
                if n.again >= 1.0 {
                    n.again -= 1.0;
                    n.above = !n.above;
                    self.jumps = Some(s.slur.min(0.02));
                    let p = n.p;
                    if m.again == Again::Trill {
                        self.clap(&p, 0.0);
                    }
                }
            }
            _ => {}
        }
        let rolls = if m.again == Again::Flutter { 0.75 } else { 0.0 };
        let rolls = f32::max(rolls, s.flutter.max(self.does(Does::Flutter)) * 0.75);
        if rolls > 0.0 {
            let n = &mut self.note;
            n.rolls = (n.rolls + dt * 24.0 * (1.0 + 0.3 * self.dice.draw())).fract();
            let t = (std::f32::consts::TAU * n.rolls).sin();
            breath *= 1.0 - rolls * (0.5 + 0.5 * mostly_shut(t));
            shakes = 0.12 * rolls;
        }

        // -- the pitch
        let mut pitch = self.goes(dt);
        let n = self.note;
        let deep = self.shaking().0;
        let grown =
            rise(((n.since - s.vibrato_wait * n.p.turn.wait) / s.vibrato_grow).clamp(0.0, 1.0));
        let by_hand = self.does(Does::Vibrato);
        let much =
            (deep * grown).max(by_hand * s.vibrato.max(0.3)) * self.among.depth * self.sway.deep;
        let turn = (std::f32::consts::TAU * self.sway.turn).sin();
        let part = match s.vibrato > 0.0 {
            true => (much / s.vibrato).min(2.5),
            false => (grown * deep.signum()).max(by_hand),
        };
        self.deep = much;
        let shake = much * turn;
        let off = self.sway.off;
        let begins = -s.below * (-n.tongued / 0.035).exp() * (1.3 - 0.6 * hard);
        let sharp = s.sharp * (hard - 0.6) * 1.6;
        pitch += shake + off + begins + sharp + n.p.bend + self.w.bend * s.bend_range;
        pitch -= 2.0 * self.does(Does::Bend);
        self.bent = shake + off;
        self.pitch = pitch;

        // -- how hard, how loud
        let swings = s.vibrato_loud * part * turn;
        let hard = hard * crate::db2lin(0.5 * swings);
        self.hard = hard;
        let mut blown = (0.6 + (hard - 0.6) * s.touch + s.blows).clamp(0.0, 1.25);
        blown += 0.25
            * tongued
            * if m.begin == Begin::Breath {
                0.0
            } else {
                0.4 + s.tongue
            };
        let mut air = s.air * (1.0 + 0.5 * shakes + 1.5 * tongued * s.tongue);
        air += 0.5 * self.does(Does::Air) + if m.breathy { 0.35 } else { 0.0 };
        let mut hiss = s.hiss + 0.5 * self.does(Does::Air) + if m.breathy { 0.3 } else { 0.0 };
        let sub = s.subtone.max(if m.subtone { 0.8 } else { 0.0 });
        let mut tone = 2.0 * n.p.turn.bright;
        if sub > 0.0 {
            blown *= 1.0 - 0.7 * sub;
            air += 0.35 * sub;
            hiss += 0.25 * sub;
            tone -= 11.0 * sub;
        }
        if m.ghost {
            tone -= 6.0;
            air += 0.2;
        }
        let octaves = (n.p.pitch - 0.5 * (s.lowest + s.highest)) / 12.0;
        let level = s.dynamics * (hard.min(1.1) - 1.0) + s.balance * octaves + over;
        let level = crate::db2lin(level) * n.p.turn.loud * self.sway.loud;

        // -- a voice in it
        self.note.wanders += dt * (6.0 * self.dice.draw() - 2.0 * self.note.wanders);
        let hz = 440.0 * 2f32.powf((pitch - 69.0) / 12.0);
        let rough = s.growl.max(self.does(Does::Growl));
        let rough = if m.growl { rough.max(0.75) } else { rough };
        let (growl, growl_hz) = if m.split {
            (0.95, hz * 0.2764)
        } else if m.sing {
            (0.55, hz * 1.5 * (1.0 + 0.01 * self.note.wanders))
        } else {
            let low = (hz / 4.3).clamp(48.0, 125.0);
            (0.7 * rough, low * (1.0 + 0.25 * self.note.wanders))
        };

        // -- what has no pitch, or has not found it yet
        let alone = m.sound != Sound::Tone;
        let whisper = match m.sound {
            Sound::Tone => 0.0,
            Sound::Air => 0.5 * breath * (0.2 + 0.8 * hard),
            Sound::Slap | Sound::Keys => {
                let w = self.note.whisper;
                self.note.whisper = if w > 0.01 {
                    w * (-dt / 0.0012).exp()
                } else {
                    0.0
                };
                w
            }
        };
        let had = self.finger(pitch - shake - off - begins, 0.0);
        let had = match (self.jumps, s.moves) {
            // On its way along the slide it stays in the partial it is in for as
            // long as that reaches.
            (None, _) => self.stays(had, pitch - shake - off - begins),
            _ => had,
        };
        self.note.had = had;
        let mut partial = had.partial;
        if m.harmonic {
            let up = if s.make.bore.odd() { 3 } else { 2 };
            partial = (partial * up).min(HIGHEST);
            air += 0.12;
        }
        // A long tube takes many turns to get going, and whoever plays one gets
        // hold of it.
        let low = self.low(n.p.pitch).max(0.0);
        let b = Blow {
            hz,
            partial,
            breath: if alone { 0.0 } else { breath },
            hard: blown,
            brassy: 1.0 + 2.0 * self.does(Does::Brassy) + if m.brassy { 2.5 } else { 0.0 },
            air,
            whisper: 0.35 * whisper,
            chiff: 1.6 * s.chiff * tongued,
            growl,
            growl_hz,
            grip: 1.0 + (0.7 + 0.7 * low) * (-self.note.tongued / (0.05 + 0.025 * low)).exp(),
            damp: !self.note.blown && !alone,
        };
        let per = self.times as f32;
        let over = self.jumps.take().map(|t| t * self.rate as f32 * per);
        self.pipe.aim(&b, TICK as f32 * per, over);
        self.louder = (level - self.loud) / TICK as f32;

        // -- the way out
        self.hand = self.hand_is(dt);
        self.bell.set(Shape {
            tone: s.bell.tone + tone,
            mute: self.mute(),
            hand: self.hand,
            ..s.bell
        });
        let past = hiss * (0.15 + 0.85 * hard) * if alone { whisper } else { breath };
        self.noises.step = (0.03 * past - self.noises.hiss) / TICK as f32;
    }

    /// Which of [`MUTES`] is in the bell.
    fn mute(&self) -> usize {
        let (s, m) = (&self.s, &self.note.p.m);
        // Nobody puts a mute in a flute because a trumpet beside it has one.
        if s.make.blown != Blown::Lips || s.make.bore != Bore::Flared {
            return 0;
        }
        let mute = m.mute.unwrap_or(s.bell.mute).min(MUTES.len() - 1);
        match m.hand {
            // There has to be something for a hand to open.
            Hand::Wah if !MUTES[mute].hand => match mute {
                HARMON => STEM,
                _ => PLUNGER,
            },
            _ => mute,
        }
    }

    /// How deep and how fast this note shakes, against how it is set.
    fn shaking(&self) -> (f32, f32) {
        let s = &self.s;
        let m = &self.note.p.m;
        let deep = match m.vibrato {
            Some(false) => 0.0,
            Some(true) => s.vibrato.max(0.22),
            None => s.vibrato,
        };
        match m.shake {
            Shake::Usual => (deep, 1.0),
            Shake::Wide => (2.2 * deep.max(0.2), 0.86),
            Shake::Narrow => (0.45 * deep.max(0.25), 1.15),
        }
    }

    /// Where the pitch that is meant is by now.
    fn goes(&mut self, dt: f32) -> f32 {
        let s = self.s;
        let n = &mut self.note;
        let m = n.p.m;
        let mut to = n.p.pitch;
        let (lowest, odd) = (s.tube, s.make.bore.odd());
        // Up the series of the tube as it is fingered for the note.
        let had = fingered(to, lowest, s.span, odd);
        let partial = |up: i32| {
            let step = if odd { 2 } else { 1 };
            let k = (had.partial as i32 + step * up).max(1) as f32;
            had.tube + 12.0 * k.log2()
        };
        if m.crack && n.age < 0.09 {
            // A reed squeaks, lips and a flute go to the next one up.
            to = match s.make.blown {
                Blown::Reed => to + 19.0 + 2.0 * n.wanders,
                _ => partial(1) + n.wanders,
            };
            if n.age + dt >= 0.09 {
                self.jumps = Some(0.012);
            }
        }
        if n.above {
            to = match m.again {
                Again::Shake => partial(1).min(to + 5.0),
                _ if m.half => to + 1.0,
                _ => to + 2.0,
            };
        }
        if let Some(g) = &mut n.glide {
            g.t += dt;
            let t = (g.t / g.over).min(1.0);
            let at = g.from + (to - g.from) * rise(t);
            if t >= 1.0 {
                n.glide = None;
            } else {
                to = match g.by {
                    By::Itself => at,
                    By::Semitones => at.round() + (to - to.round()),
                    By::Partials => {
                        let k = 2f32.powf((at - had.tube) / 12.0).round().max(1.0);
                        (had.tube + 12.0 * k.log2()).min(to)
                    }
                };
            }
        }
        if m.into == Into::Bend {
            let long =
                n.p.lasts
                    .map_or(0.7, |l| (l as f32 / self.rate as f32).min(1.2));
            let t = ((n.age - 0.1) / (0.7 * long)).clamp(0.0, 1.0);
            to -= 1.3 * (std::f32::consts::PI * t).sin().powi(2);
        }
        if !n.blown && m.out != Out::Stop {
            let t = (n.gone / 0.42).min(1.0);
            let down = s.fall * t * (0.4 + 0.6 * t);
            let at = match m.out {
                Out::Doit => to + down,
                _ => to - down,
            };
            to = match s.moves {
                Moves::Slide | Moves::Holes | Moves::Nothing => at,
                _ => at.round() + (to - to.round()),
            };
        }
        if (to - n.step).abs() > 0.7 && self.jumps.is_none() {
            // One step of a run, or the way back from a wrong note.
            self.jumps = Some(0.008);
        }
        n.step = to;
        to
    }

    /// The partial it is in will do, if it reaches as far as that.
    fn stays(&self, new: Fingered, pitch: f32) -> Fingered {
        let old = self.note.had;
        let tube = pitch - 12.0 * (old.partial as f32).log2();
        let s = &self.s;
        match (s.tube - 0.6..=s.tube + s.span + 1.1).contains(&tube) && s.span >= 0.5 {
            true => Fingered {
                partial: old.partial,
                tube,
            },
            false => new,
        }
    }

    /// The hand over the bell.
    fn hand_is(&self, dt: f32) -> f32 {
        let n = &self.note;
        let rests = self.s.bell.hand;
        let moved = [self.s.wheel, self.s.pressure].contains(&Does::Hand);
        let at = match (n.p.m.hand, moved) {
            (Hand::Shut, _) => 0.0,
            (Hand::Wah, _) => {
                let open = rise(((n.age - 0.03) / 0.16).clamp(0.0, 1.0));
                let back = if n.blown {
                    0.0
                } else {
                    (n.gone / 0.08).min(1.0)
                };
                open * (1.0 - back)
            }
            (Hand::Usual, true) => self.does(Does::Hand),
            (Hand::Usual, false) => rests,
        };
        if n.age <= 2.0 * dt {
            return at;
        }
        let near = 1.0 - (-dt / 0.012).exp();
        let next = self.hand + (at - self.hand) * near;
        if (next - at).abs() < 1e-3 {
            at
        } else {
            next
        }
    }

    // -- what comes of it -----------------------------------------------------

    /// Nothing is heard yet of the next `n` samples, from `begun` on.
    fn start(&mut self, begun: u64, n: usize) {
        self.heard[..n].fill(0.0);
        self.now = begun;
        let asleep = self.asleep && self.orders.front().is_none_or(|o| o.0 >= begun + n as u64);
        self.plays = !asleep;
    }

    /// Do and think of what there is now. How many samples until that is to be
    /// done again, or until `end`.
    fn think(&mut self, end: u64) -> usize {
        while self.orders.front().is_some_and(|o| o.0 <= self.now) {
            if let Some((_, o)) = self.orders.pop_front() {
                self.heed(o);
            }
        }
        let tick = TICK as u64;
        if self.now.is_multiple_of(tick) {
            let long = f64::from(self.quiet) > 0.15 * self.rate;
            let idle = self.note.breath <= 0.0 && self.note.whisper <= 0.0;
            if long && idle && !self.note.blown && !self.asleep {
                self.sleep();
            }
            if !self.asleep {
                self.move_on((f64::from(TICK as u32) / self.rate) as f32);
            }
        }
        let next = self.now + tick - self.now % tick;
        let told = self.orders.front().map_or(end, |o| o.0);
        (told.min(end).min(next).max(self.now + 1) - self.now) as usize
    }

    /// The tube, and where what is heard of it is to be for the next `n`
    /// samples.
    fn tube(&mut self, n: usize) -> Blows<'_> {
        (&mut self.pipe, &mut self.wide[..n * self.times])
    }

    /// What the tube has done for `n` samples goes on its way out, and is what
    /// is heard from `at` on. Whether there is breath still to be added to it:
    /// that of several is worked out together, if it is all the noise they make.
    #[must_use]
    fn goes_out(&mut self, at: usize, n: usize) -> bool {
        let out = &mut self.heard[at..at + n];
        self.down.run(&self.wide[..n * self.times], out);
        for y in out.iter_mut() {
            self.loud += self.louder;
            *y *= self.loud;
        }
        self.bell.run(out);
        // Asked before anything is added: a knock may be over by the end of this,
        // and what came with it is not to be heard twice.
        let breathes = self.noises.breathes();
        if self.noises.on() && !breathes {
            self.noises.add(out);
        }
        breathes
    }

    /// Hear whether there was anything in it.
    fn is_out(&mut self, at: usize, n: usize) {
        let out = &self.heard[at..at + n];
        self.quiet = match out.iter().rposition(|y| y.abs() > SILENT) {
            Some(last) => (n - 1 - last) as u32,
            None => self.quiet.saturating_add(n as u32),
        };
    }

    /// What is heard of what was last [played](play), and how far off its
    /// pitch every sample of it is, and how deep it shakes. Nothing if there
    /// was nothing to play.
    pub fn heard(&self, n: usize) -> Option<(&[f32], &[[f32; 2]])> {
        self.plays.then(|| (&self.heard[..n], &self.bends[..n]))
    }

    /// Nothing to do until somebody says something.
    fn sleep(&mut self) {
        self.asleep = true;
        self.pipe.clear();
        self.down.clear();
        self.bell.clear();
        self.noises.clear();
        (self.loud, self.louder) = (0.0, 0.0);
        (self.bent, self.deep) = (0.0, 0.0);
        self.note = Note {
            p: self.note.p,
            ..Note::NONE
        };
    }

    /// Put it down at `at`, and begin nothing that was still to begin. How loud
    /// whoever plays is stays as it is.
    pub fn leave_off(&mut self, at: u64) {
        self.orders.retain_mut(|(t, o)| {
            let after = *t > at;
            *t = at.min(*t);
            !after
                || matches!(
                    o,
                    Order::Hear(NoteEvent::Cc {
                        controller: 2 | 11,
                        ..
                    })
                )
        });
        match self.asleep && self.orders.is_empty() {
            true => self.put_down(),
            false => self.order(at, Order::LeaveOff),
        }
    }

    fn put_down(&mut self) {
        self.n = 0;
        self.w = Wheels {
            louder: self.w.louder,
            breath: self.w.breath,
            ..Wheels::REST
        };
        self.note.p.m.out = Out::Stop;
        self.stop();
    }

    /// What anybody who looks is told of it.
    pub fn tell(&self, watch: &Watch) {
        let n = &self.note;
        if self.asleep || n.breath <= 0.0 && n.whisper <= 0.0 {
            return;
        }
        watch.tell(&[
            1.0,
            self.nth as f32,
            self.pitch,
            n.breath * self.loud,
            n.breath,
            self.hard,
            n.had.partial as f32,
            n.had.tube,
            self.hand,
        ]);
    }
}

/// How far a rolling tongue shuts the way: it is open longer than it is shut.
fn mostly_shut(x: f32) -> f32 {
    x.max(-0.4) * 1.2 - 0.2
}
