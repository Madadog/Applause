//! **Whoever plays it**: one person with one instrument, who gives each note to
//! a string and knows what a hand does to a string that is already doing
//! something. How many there are and which of them plays what is
//! [`ensemble`](super::ensemble)'s business.
//!
//! * **On a neck** notes that begin together are a chord and are given strings
//!   together, lowest note to lowest string, where the hand is and as near the
//!   nut as may be; a chord is strummed. A string sounds one note. A note that
//!   begins while another is held may be slurred: the finger comes down on the
//!   same string, or leaves it, and nothing is plucked.
//! * **With a string for every key** there is nothing to choose, and what
//!   matters is the dampers: which strings have them, and the pedal.
//! * **As many as they need** is for a section, or a thing with no hands.
//!
//! A strum, a tremolo and a rasgueado are a queue of strokes to come; a trill,
//! a slide, vibrato and everything a bow does are moved along a little at a
//! time, some fifteen hundred times a second.
//!
//! # What rings along
//!
//! What the played strings do to the bridge is sent on to those that nobody is
//! playing and nobody is damping: the open ones of a guitar, all of a piano's
//! with the pedal down, the thirteen under a sitar's. They answer and are
//! heard, and do not answer each other, so no setting of anything can make them
//! grow.

mod breaks;
mod riff;

use std::collections::VecDeque;

use applause_plugin::{NoteEvent, NoteExpr, Watch};

use crate::crowd::{Apart, Holding, Sway, Turn};
use crate::effects::common::fd;

use super::along::{self, Along, Open};
use super::body::Body;
use super::course::{Course, Damp, Make, Strand, STRANDS, TICK, TWICE_BELOW};
use super::params::{Does, Each, Hands, Neck, Overlap, Settings, EXTRAS, NECK_STRINGS};
use super::rub::Rubs;
use super::scale::{self, Keyed};
use super::scrape::Scrape;
use super::touch::Hiss;
use super::ways::{Again, Blow, Left, Length, Manner, Mute, Node, Place, Stroke, Tool};

use riff::{Doing, Past};

/// The strings of a neck, or the voices of something with no hands.
const FREE: usize = 16;
const KEYS_FROM: usize = FREE;
const COURSES: usize = KEYS_FROM + 128;
/// And of everybody but the first, who has no more than these for a string to
/// each key: the quietest is taken when they run out.
const FEWER: usize = 24;
/// Of those that only ring along: the neck's own, the others, and the keys'.
const OTHERS_FROM: usize = NECK_STRINGS;
const KEYS_ALONG: usize = OTHERS_FROM + EXTRAS;
const ALONG: usize = KEYS_ALONG + 128;
/// How many can be made of one who plays: more than this each is not heard as
/// anybody else.
pub(super) const MORE: usize = 2;
/// Notes that can begin before anybody asks what has.
const BEGUN: usize = 6;
/// Notes that begin together, and strokes waiting their turn.
pub(super) const CHORD: usize = 32;
const COMING: usize = 256;
/// What somebody has been told and not done yet.
const ORDERS: usize = 256;

/// How many numbers a reading has, for who watches: see [`Told`].
pub const TOLD: usize = 9;

/// What the instrument says of one sounding string, or of its key switches.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Told {
    String {
        /// Which: 0 for the first across the neck, or the key; from 128 on
        /// those that are there only to ring along.
        number: usize,
        /// Semitones, open and as it sounds.
        open: f32,
        pitch: f32,
        loud: f32,
        /// Where it is being played, from the bridge.
        place: f32,
        /// How fast a bow goes over it, down being more than nothing.
        bow: f32,
        /// Nobody plays it: it rings along.
        along: bool,
        /// Whose it is, 0 for the first player there is.
        who: usize,
    },
    /// The way of playing the last key switch chose, if any has.
    Way(Option<usize>),
}

impl Told {
    pub fn read(r: &[f32]) -> Option<Told> {
        let [kind, number, open, pitch, loud, place, bow, along, who] = *r.first_chunk::<TOLD>()?;
        Some(match kind as i32 {
            1 => Told::String {
                number: number as usize,
                open,
                pitch,
                loud,
                place,
                bow,
                along: along > 0.5,
                who: who as usize,
            },
            _ => Told::Way((number >= 0.0).then_some(number as usize)),
        })
    }
}

/// What a bow is in the middle of.
#[derive(Clone, Copy, Debug)]
struct Draw {
    /// 1 down, -1 up.
    way: f32,
    /// How fast it goes now.
    v: f32,
    /// Seconds into the stroke: less than none until the string has the bow.
    t: f32,
    /// Seconds since it began to leave the string.
    leaving: Option<f32>,
    /// It came from another string in the same stroke.
    joined: bool,
}

/// A finger on its way along the string.
#[derive(Clone, Copy, Debug)]
struct Glide {
    from: f32,
    t: f32,
    over: f32,
    /// One fret at a time.
    frets: bool,
    past: Past,
}

/// One string, as the player thinks of it.
#[derive(Clone, Copy, Debug)]
struct Hand {
    key: u8,
    /// The key is down; or it is up and the pedal is.
    on: bool,
    kept: bool,
    /// The middle pedal keeps its damper up.
    caught: bool,
    /// Its damper is on it, and nothing else has stopped it since.
    felted: bool,
    /// Where the finger is going.
    to: f32,
    open: f32,
    velocity: f32,
    m: Manner,
    down: bool,
    glide: Option<Glide>,
    bend: f32,
    wheel: f32,
    pressure: f32,
    /// Seconds since it was struck, and since it was let go.
    age: f32,
    gone: f32,
    phase: f32,
    /// Cents it is off by, being played by somebody.
    off: f32,
    /// Seconds to the next stroke of a tremolo or a trill.
    again: f32,
    above: bool,
    draw: Option<Draw>,
    /// What an electromagnet has to push it with to keep it going.
    drive: f32,
    /// Samples the note lasts, if anybody knows.
    lasts: Option<u32>,
    place: f32,
    born: u64,
    /// The same for all that one key or one chord has begun.
    began: u64,
    /// What whoever plays it makes of the note, being one of several.
    turn: Turn,
    beside: bool,
    /// The key it went on from, if it was to.
    from: Option<u8>,
    doing: Doing,
    /// Seconds since its string broke; less than nothing, until it does.
    broke: Option<f32>,
}

impl Hand {
    /// How much of what does `what` is done to this note alone.
    fn own(&self, s: &Settings, what: Does) -> f32 {
        let one = |does: Does, v: f32| if does == what { v } else { 0.0 };
        one(s.wheel, self.wheel).max(one(s.pressure, self.pressure))
    }
}

impl Default for Hand {
    fn default() -> Self {
        Hand {
            key: 0,
            on: false,
            kept: false,
            caught: false,
            felted: false,
            to: 60.0,
            open: 60.0,
            velocity: 0.0,
            m: Manner::default(),
            down: true,
            glide: None,
            bend: 0.0,
            wheel: 0.0,
            pressure: 0.0,
            age: 0.0,
            gone: 0.0,
            phase: 0.0,
            off: 0.0,
            again: 0.0,
            above: false,
            draw: None,
            drive: 0.0,
            lasts: None,
            place: 0.1,
            born: 0,
            began: 0,
            turn: Turn::PLAIN,
            beside: false,
            from: None,
            doing: Doing::default(),
            broke: None,
        }
    }
}

/// A note about to begin.
#[derive(Clone, Copy, Debug)]
pub(super) struct Press {
    pub key: u8,
    pub pitch: f32,
    pub velocity: f32,
    pub m: Manner,
    pub lasts: Option<u32>,
    /// What this player makes of it, being one of several.
    pub turn: Turn,
    /// And what those who are made of this one do.
    pub others: [Turn; MORE],
    /// It is to sound with what is held, and not instead of it.
    pub beside: bool,
    /// The key it goes on from, of a note that is one phrase with the one before
    /// it.
    pub from: Option<u8>,
    /// Semitones it is bent by itself, its own wheel, and how hard its own key
    /// is pressed.
    pub bend: f32,
    pub wheel: f32,
    pub pressure: f32,
}

impl Press {
    /// Something is said of this note alone.
    pub fn hear(&mut self, which: NoteExpr, value: f32) {
        match which {
            NoteExpr::Tuning => self.bend = value,
            NoteExpr::Modulation => self.wheel = value.clamp(0.0, 1.0),
            NoteExpr::Pressure => self.pressure = value.clamp(0.0, 1.0),
        }
    }
}

impl Default for Press {
    fn default() -> Self {
        Press {
            key: 0,
            pitch: 0.0,
            velocity: 0.0,
            m: Manner::default(),
            lasts: None,
            turn: Turn::PLAIN,
            others: [Turn::PLAIN; MORE],
            beside: false,
            from: None,
            bend: 0.0,
            wheel: 0.0,
            pressure: 0.0,
        }
    }
}

/// A key that is down, and what it was struck and is bent with.
#[derive(Clone, Copy, Debug)]
struct Held {
    key: u8,
    velocity: f32,
    bend: f32,
    wheel: f32,
    pressure: f32,
}

/// Something was begun: when, how late that was, and what those make of it who
/// are made of whoever began it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Begun {
    pub at: u64,
    pub late: f32,
    pub others: [Turn; MORE],
}

/// What a player is told to do, when its time comes.
#[derive(Clone, Copy, Debug)]
pub(super) enum Order {
    /// Those for one moment are a chord.
    Press(Press),
    Lift(u8),
    /// Anything that is not a note.
    Hear(NoteEvent),
    /// One string of a neck struck by the hand that strums
    /// ([`strum`](super::strum)): no key is down for it.
    Pluck(Pluck),
    /// That hand's fingers leave a string, or all of them.
    Release(u8),
    /// Everything is let go of.
    LeaveOff,
}

impl Order {
    /// Whether it is done all the same when everybody is to leave off: how
    /// loud it is to be from now on is not a note.
    fn stays(&self) -> bool {
        matches!(self, Order::Hear(NoteEvent::Cc { controller: 11, .. }))
    }
}

/// A string struck by itself, as part of a stroke over several.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pluck {
    pub string: u8,
    pub pitch: f32,
    pub velocity: f32,
    /// Times as hard as one string by itself.
    pub loud: f32,
    pub down: bool,
    pub m: Manner,
    pub turn: Turn,
    /// Being the first of its stroke: what those do who are made of this one.
    pub first: Option<[Turn; MORE]>,
}

/// The key of a string that the strumming hand has and no key.
const LED: u8 = 253;

/// What makes somebody one of several, and not the only one there is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Among {
    pub apart: Apart,
    /// Times the usual rate and depth of the vibrato.
    pub rate: f32,
    pub depth: f32,
}

/// A stroke to come.
#[derive(Clone, Copy, Debug)]
struct Coming {
    at: u64,
    hand: usize,
    born: u64,
    loud: f32,
    down: bool,
}

/// **How dark a bow is that goes slowly.** The model of the string is as bright
/// at any loudness: twice the speed with twice the weight is the same wave twice
/// as large. A real one rounds its corner off when it is played softly, and
/// that is most of how one hears whether somebody far away plays loud. So the
/// highs go here, by how fast the bow is going at the moment: a note opens as it
/// begins, and a swell as it grows.
#[derive(Clone, Copy, Debug, Default)]
struct Shade {
    /// Hertz from which on it is darker, going to where it should be.
    from: f32,
    was: [f32; 2],
}

impl Shade {
    /// Where it is for a bow at its usual speed, and the least it can be.
    const USUAL: f32 = 7000.0;
    const LEAST: f32 = 500.0;

    /// `fast` is how fast the bow goes, beside what is usual; `pitch` the
    /// highest note there is, which is never taken away itself.
    fn run(&mut self, much: f32, fast: f32, pitch: f32, rate: f32, l: &mut [f32], r: &mut [f32]) {
        let to = Self::USUAL * fast.max(1e-3).powf(1.3 * much);
        let to = to.max(Self::LEAST).max(2.5 * pitch).min(0.45 * rate);
        self.from += (to - self.from) * (1.0 - (-(l.len() as f32) / (0.03 * rate)).exp());
        let a = 1.0 - (-std::f32::consts::TAU * self.from / rate).exp();
        for (y, was) in [l, r].into_iter().zip(&mut self.was) {
            for y in y {
                *was = fd(*was + a * (*y - *was));
                *y = *was;
            }
        }
    }
}

/// What the player's hands and feet are doing that is not a note.
#[derive(Clone, Copy, Debug)]
struct Wheels {
    /// -1 to 1.
    bend: f32,
    wheel: f32,
    pressure: f32,
    louder: f32,
    pedal: bool,
    soft: bool,
    /// How far a pedal that can be anywhere has the dampers off the strings:
    /// not at all at 0, and from there to 1 the felt still brushes them.
    lifted: f32,
    /// The middle pedal: the dampers that were up when it went down stay up.
    sostenuto: bool,
}

impl Wheels {
    const REST: Wheels = Wheels {
        bend: 0.0,
        wheel: 0.0,
        pressure: 0.0,
        louder: 1.0,
        pedal: false,
        soft: false,
        lifted: 0.0,
        sostenuto: false,
    };

    /// How much of it whatever does `what` comes to.
    fn of(&self, s: &Settings, what: Does) -> f32 {
        let one = |does: Does, v: f32| if does == what { v } else { 0.0 };
        one(s.wheel, self.wheel).max(one(s.pressure, self.pressure))
    }
}

pub(super) struct Player {
    s: Settings,
    /// Others play too.
    among: Option<Among>,
    holding: Holding,
    sway: Sway,
    rate: f64,
    tick: u64,
    now: u64,
    courses: Vec<Course>,
    /// The first of them there may be anything on.
    free: usize,
    along: Along,
    along_is: usize,
    hands: Vec<Hand>,
    chord: [Option<Press>; CHORD],
    coming: Vec<Coming>,
    orders: VecDeque<(u64, Order)>,
    /// Keys that are down, in the order they went.
    held: Vec<Held>,
    w: Wheels,
    /// Which fret the hand is at.
    at: f32,
    /// Which way the last stroke went, and the string it was on.
    went_down: bool,
    went_at: u64,
    last: usize,
    born: u64,
    /// The last one born before the notes that began together.
    before: u64,
    dice: Hiss,
    /// Which of them it is: chance does not deal any two the same.
    nth: u32,
    shade: Shade,
    body: Body,
    level: Level,
    rubs: Rubs,
    /// The noises that shake the strings too: a pedal's.
    lifts: Rubs,
    /// When a key last went down.
    pressed: u64,
    /// What a string says as it breaks.
    cracks: Rubs<24>,
    scrape: Scrape,
    /// The mute is on the bridge of a bowed instrument.
    muted: bool,
    /// Samples since anything came out.
    quiet: u32,
    /// For so long that there is nothing to do until somebody says something.
    asleep: bool,
    /// Semitones the note last begun is off, by ear and by shaking, and how
    /// deep that goes.
    bent: f32,
    deep: f32,
    /// What has begun since anybody asked, being one of several.
    begun: [Option<Begun>; BEGUN],
}

/// How many times as much of the bridge the strings of a key that is held
/// down take up as one that only has the pedal's leave.
const HELD: f32 = 4.0;

/// What chance deals the `nth` of them.
fn dice(nth: u32) -> Hiss {
    Hiss(DICE ^ nth.wrapping_mul(0x9E37_79B9))
}

impl Player {
    /// Somebody with nothing in their hands: see [`prepare`](Self::prepare).
    /// Only the first has a string for every key.
    pub fn new(nth: u32) -> Self {
        let first = nth == 0;
        Player {
            nth,
            s: Settings::read(&Default::default()),
            among: None,
            holding: Holding::default(),
            sway: Sway::STILL,
            rate: 48_000.0,
            tick: 32,
            now: 0,
            courses: Vec::new(),
            free: if first { FREE } else { FEWER },
            along: Along::new(48_000.0, &[]),
            along_is: if first { ALONG } else { KEYS_ALONG },
            hands: vec![Hand::default(); if first { COURSES } else { FEWER }],
            chord: [None; CHORD],
            coming: Vec::with_capacity(COMING),
            orders: VecDeque::with_capacity(ORDERS),
            held: Vec::with_capacity(128),
            w: Wheels::REST,
            at: 3.0,
            went_down: false,
            went_at: 0,
            last: 0,
            born: 0,
            before: 0,
            dice: dice(nth),
            shade: Shade::default(),
            body: Body::new(48_000.0),
            level: Level::default(),
            rubs: Rubs::new(48_000.0),
            lifts: Rubs::new(48_000.0),
            pressed: 0,
            cracks: Rubs::exact(48_000.0),
            scrape: Scrape::new(48_000.0),
            muted: false,
            quiet: u32::MAX,
            asleep: true,
            bent: 0.0,
            deep: 0.0,
            begun: [None; BEGUN],
        }
    }

    /// The strings that sound: which, at what pitch, how loud.
    #[cfg(test)]
    pub fn all_there_is(&self) -> Vec<(usize, f32, f32)> {
        let all = self.courses.iter().enumerate();
        all.filter(|(_, c)| c.awake())
            .map(|(i, c)| (i, c.sounds(), c.loud))
            .collect()
    }

    /// Keys it takes to be down, and strings it has a hand on for a key: none
    /// of either once every key is up and the pedal is too.
    #[cfg(test)]
    pub fn holding(&self) -> (usize, usize) {
        let hands = self
            .hands
            .iter()
            .filter(|h| (h.on || h.kept) && h.key != 255);
        (self.held.len(), hands.count())
    }

    /// Whatever it still does as if a key were down, once every key is up and
    /// the pedal is too and it has had time to let go: nothing. A string that
    /// is let ring is not counted while it sounds, and nor are those that only
    /// ring along. Strings louder than `floor` are.
    #[cfg(test)]
    pub fn left_on(&self, floor: f32) -> Vec<String> {
        let mut out = Vec::new();
        if !self.held.is_empty() {
            let keys: Vec<u8> = self.held.iter().map(|h| h.key).collect();
            out.push(format!("keys {keys:?} down"));
        }
        if self.chord.iter().any(Option::is_some) {
            out.push("a chord waiting".into());
        }
        if !self.orders.is_empty() || !self.coming.is_empty() {
            out.push(format!(
                "{} orders, {} strokes",
                self.orders.len(),
                self.coming.len()
            ));
        }
        if self.scrape.on() {
            out.push("the pick on the windings".into());
        }
        let s = &self.s;
        for (i, (h, c)) in self.hands.iter().zip(&self.courses).enumerate() {
            let key = h.key;
            if h.on || h.kept {
                out.push(format!("string {i} held for key {key}"));
            }
            if h.draw.is_some() || c.bowing() {
                out.push(format!("a bow on string {i}, key {key}"));
            }
            if c.driven() {
                out.push(format!("string {i} driven, key {key}"));
            }
            let rings = h.m.length == Length::Ring || h.to >= s.undamped || s.release >= 29.0;
            if c.awake() && c.loud > floor && !rings {
                out.push(format!("string {i} at {:.1e}, key {key}", c.loud));
            }
        }
        out
    }

    /// Silence the strings that only ring along.
    #[cfg(test)]
    pub fn hush_along(&mut self) {
        self.along.clear();
    }

    /// Whether there is a string of its own for every key.
    fn whole(&self) -> bool {
        self.courses.len() > KEYS_FROM + 127
    }

    /// Be somebody, with an instrument that `s` says all of: alone, or among
    /// others.
    pub fn become_a(&mut self, s: Settings, among: Option<Among>) {
        self.among = among;
        // There are no strings yet to tell.
        if self.courses.is_empty() {
            self.s = s;
            return;
        }
        let was = std::mem::replace(&mut self.s, s);
        let same = was.hands == self.s.hands
            && was.strings == self.s.strings
            && (was.tool == Tool::Bow) == (self.s.tool == Tool::Bow);
        if !same {
            // Another instrument: what was ringing was not one of its strings.
            self.coming.clear();
            for c in &mut self.courses {
                c.silence();
            }
            self.along.clear();
            self.hands.fill(Hand::default());
            self.held.clear();
        }
        self.shape_body();
        self.lay_along();
        self.free_along();
        // Strings that are sounding become what they are now.
        for i in 0..self.courses.len() {
            if self.courses[i].awake() {
                let make = self.make(i, self.hands[i].open);
                self.courses[i].become_like(&make);
                self.fix(i);
            }
        }
    }

    fn shape_body(&mut self) {
        let mut shape = self.s.body;
        if self.muted && self.s.tool == Tool::Bow {
            shape.mute = shape.mute.max(0.85);
        }
        self.body.set(shape);
    }

    fn roll(&mut self) -> f32 {
        self.dice.draw() * self.s.human
    }

    // -- what a string is made of -------------------------------------------

    /// String `i`, that sounds `open` with nobody stopping it.
    fn make(&self, i: usize, open: f32) -> Make {
        let s = &self.s;
        let keyed = self.keyed(open);
        let up = (open - 60.0) / 12.0;
        let ring = s.ring * 2f32.powf(-up * s.ring_key);
        let ring = match keyed {
            Some(k) => ring * k.ring,
            None => ring,
        };
        let neck = s.hands == Hands::Neck;
        // What this one string is that the others are not, and how old it is:
        // an old string has lost its highs, rings less long, and is no longer
        // the same all along, so its partials are further from where they
        // belong.
        let each = match neck && i < NECK_STRINGS {
            true => s.strings.each[i],
            false => Each::default(),
        };
        let age = (s.age + each.age).min(1.0);
        let ring = (ring * (1.0 - 0.45 * age)).clamp(0.03, 90.0);
        let mut strand = [Strand::default(); STRANDS];
        // Where it is heard from: across the neck, or along the keys.
        let pan = match s.hands {
            Hands::Neck => 0.35 * ((i as f32 + 0.5) / s.strings.n as f32 - 0.5),
            _ => s.view * 0.8 * ((open - 60.0) / 60.0).clamp(-0.8, 0.8),
        } * s.width;
        let pan = match self.hands[i].doing.side {
            0.0 => (pan + each.side).clamp(-1.0, 1.0),
            side => side,
        };
        let louder = each.louder();
        let heard = |pan: f32, g: f32| [g * louder * (1.0 - pan), g * louder * (1.0 + pan)];
        let period = 1.0 / Course::hertz(open) as f32;
        let mut join = 0.0;
        let strands;
        if let Some(k) = keyed {
            // As many as the key has; what they have in common goes into the
            // bridge as fast as it was measured to.
            let most = if self.whole() { STRANDS } else { 2 };
            strands = k.waves.min(s.strands).min(most);
            for (n, x) in strand[..strands].iter_mut().enumerate() {
                *x = Strand {
                    off: k.off[n] * s.split,
                    share: k.share[n],
                    heard: heard(pan, 1.0 / strands as f32),
                    lasts: 1.0,
                    stiffer: 0.0,
                };
            }
            if strands > 1 {
                let all = 0.1151 * k.prompt * 2.0 * s.join * period;
                join = (all / strands as f32).min(0.2);
            }
        } else if s.strands > 1 && open >= s.single_below {
            strands = s.strands.min(if self.whole() { STRANDS } else { 2 });
            let g = (strands as f32).powf(-0.75);
            const OFF: [f32; STRANDS] = [0.0, 0.5, -0.45, 0.28];
            for (n, x) in strand[..strands].iter_mut().enumerate() {
                let octave = neck && n == 1 && i < s.octaves;
                *x = Strand {
                    off: OFF[n] * s.split + if octave { 12.0 } else { 0.0 },
                    share: [1.0, 0.93, 0.97, 0.9][n] * if octave { 0.6 } else { 1.0 },
                    heard: heard(pan, g),
                    lasts: if octave { 0.7 } else { 1.0 },
                    stiffer: 0.0,
                };
            }
            // What they have in common goes into the wood several times as
            // fast as it would by itself.
            join = (6.9 * period / ring * 7.0 * s.join / strands as f32).min(0.2);
        } else if s.swing > 0.0 && s.tool != Tool::Bow {
            // One string swinging two ways: across the board the bridge hardly
            // gives, so it is quieter and lasts longer.
            strands = 2;
            strand[0] = Strand {
                off: 0.0,
                share: 1.0,
                heard: heard(pan, 1.0),
                lasts: 1.0,
                stiffer: 0.0,
            };
            strand[1] = match s.electric {
                false => Strand {
                    off: 0.013,
                    share: s.swing,
                    heard: heard(pan, 0.35),
                    lasts: 2.2,
                    stiffer: 0.0,
                },
                // A solid body gives as little either way, and what holds the
                // two ends is not the same either way. That is why the high
                // partials of a real one waver by 3 to 6 dB, each at its own
                // pace, and the lowest hardly at all.
                true => Strand {
                    off: -0.02,
                    share: s.swing,
                    heard: heard(pan, 0.5),
                    lasts: 1.0,
                    stiffer: 0.25,
                },
            };
        } else {
            strands = 1;
            strand[0] = Strand {
                off: 0.0,
                share: 1.0,
                heard: heard(pan, 1.0),
                lasts: 1.0,
                stiffer: 0.0,
            };
        }
        let stiff = s.stiff * 2f32.powf(up.max(-1.5) * s.stiff_key) * (1.0 + 3.0 * age);
        // Wound strings rub against themselves, the thick ones most.
        let highs = s.highs * 2f32.powf(up.min(0.0) * s.highs_key) * (1.0 - age).powi(2).max(0.02);
        let (stiff, highs) = match keyed {
            Some(k) => (stiff * k.stiff, highs * k.high),
            None => (stiff, highs),
        };
        let twice = s.tool == Tool::Bow && self.rate < TWICE_BELOW;
        let sections = match stiff {
            b if b < 2e-6 => 0,
            // Too short a wave to have room for it, and too high a note for
            // anybody to hear where its third partial is.
            _ if self.rate / Course::hertz(open) < 17.5 => 0,
            // The wound strings of a piano: see `Wants::allpass`.
            _ if keyed.is_some() && open < 37.0 => 32,
            _ if keyed.is_some() && open < 49.0 => 16,
            _ if keyed.is_some() && open < 64.0 => 8,
            b if b > 2e-4 && open < 64.0 => 8,
            _ if open < 76.0 => 4,
            _ => 2,
        };
        // Nearer the bridge under the thin strings.
        let mut pickups = s.pickups;
        let across = (i as f32 / (s.strings.n as f32 - 1.0).max(1.0)).min(1.0);
        pickups[1].0 *= 1.0 - s.slant * across;
        Make {
            rate: self.rate,
            twice,
            open,
            stiff,
            ring,
            high: highs.max(0.01).min(ring),
            stopped: s.stopped,
            strands,
            strand,
            join,
            sections,
            pickups,
            electric: s.electric,
            magnet: s.magnet,
            sideways: s.swing > 0.0 && s.strands == 1 && strands == 2,
            slack: self.slack(open),
            above: match keyed {
                Some(_) => 0.55 * Course::hertz(open) as f32,
                None => 0.0,
            },
            thump: 0.32 * s.knock,
        }
    }

    /// What key `open` is beside middle C, on something strung as a piano.
    fn keyed(&self, open: f32) -> Option<Keyed> {
        match self.s.hands {
            Hands::Neck => None,
            _ => {
                let keyed = scale::keyed(self.s.strung, open)?;
                Some(match self.s.voiced {
                    true => scale::revoiced(keyed, open),
                    false => keyed,
                })
            }
        }
    }

    /// What is fixed to a string, or lies against it, all the time.
    fn fix(&mut self, i: usize) {
        self.walls(i);
        let s = &self.s;
        let c = &mut self.courses[i];
        // There is no room between the shortest strings for one.
        let fits = ((88.0 - c.make().open) / 16.0).clamp(0.0, 1.0);
        c.bolt(s.bolt * s.bolt * fits, s.bolt_place);
    }

    /// What string `i` lies against all the time, and nothing that a blow had
    /// it knock against.
    fn walls(&mut self, i: usize) {
        let s = &self.s;
        let c = &mut self.courses[i];
        match s.buzz > 0.0 {
            true => c.wall(s.buzz_place, s.buzz_gap, s.buzz, 0.0),
            // As high over the thick strings as over the thin ones, and those
            // do not swing as far.
            false if s.rattle > 0.0 && s.hands == Hands::Neck && s.neck == Neck::Frets => {
                let far = 2f32.powf((c.make().open - 50.0) / 12.0);
                c.frets(0.8, 0.12 * (1.25 - s.rattle) * far, 0.6, 0.3);
            }
            false => c.no_wall(),
        }
    }

    // -- who plays what -----------------------------------------------------

    /// A string's fret for `pitch`, and how little it suits: less is better.
    fn cost(&self, i: usize, pitch: f32, key: u8) -> f32 {
        let s = &self.s;
        let fret = pitch - s.strings.open[i];
        let mut cost = match fret {
            f if f < -0.01 => 80.0 - f,
            f if f > s.frets => 80.0 + f,
            f if f < 0.01 => match s.neck {
                Neck::Frets => 0.3,
                // Nobody plays an open string if there is another way: it
                // cannot be given vibrato.
                _ => 2.5,
            },
            f => {
                let reach = (f - self.at).abs();
                0.12 * f + 0.25 * reach + 2.0 * (reach - 4.0).max(0.0)
            }
        };
        let (h, c) = (&self.hands[i], &self.courses[i]);
        if h.on && h.key != key {
            cost += 30.0;
        } else if c.awake() && h.key != key {
            cost += (4.0 * c.loud).min(2.0);
        } else if h.key == key && c.awake() {
            cost -= 4.0;
        }
        cost
    }

    /// Give the notes, lowest first, a string each.
    fn choose(&self, notes: &[Press], out: &mut [usize; CHORD]) {
        let s = &self.s;
        let (first, m) = (s.strings.drones, s.strings.n - s.strings.drones);
        // The strings from the lowest, however they lie.
        let mut order = [0usize; NECK_STRINGS];
        for (n, o) in order[..m].iter_mut().enumerate() {
            *o = first + n;
        }
        order[..m].sort_unstable_by(|a, b| s.strings.open[*a].total_cmp(&s.strings.open[*b]));
        let n = notes.len().min(m);
        // best[j]: the least it costs to have given the notes so far strings
        // among the first j, and which one the last of them took.
        let mut took = [[0u8; NECK_STRINGS + 1]; NECK_STRINGS];
        let mut best = [0.0f32; NECK_STRINGS + 1];
        for (k, note) in notes[..n].iter().enumerate() {
            let mut next = [f32::INFINITY; NECK_STRINGS + 1];
            for j in k + 1..=m {
                let here = best[j - 1] + self.cost(order[j - 1], note.pitch, note.key);
                let (cost, at) = match here < next[j - 1] {
                    true => (here, j as u8),
                    false => (next[j - 1], took[k][j - 1]),
                };
                (next[j], took[k][j]) = (cost, at);
            }
            best = next;
        }
        let mut j = m;
        for k in (0..n).rev() {
            let at = usize::from(took[k][j]).max(1);
            out[k] = order[at - 1];
            j = at - 1;
        }
    }

    /// The voice nobody will miss.
    fn voice(&self, key: u8) -> usize {
        let missed = |i: &usize| {
            let (h, c) = (&self.hands[*i], &self.courses[*i]);
            match c.awake() {
                false => 0.0,
                true if h.key == key => 1.0,
                true if !h.on => 2.0 + c.loud.min(1.0),
                true => 4.0 + 1.0 / (1.0 + (self.born - h.born) as f32),
            }
        };
        (0..self.free)
            .min_by(|a, b| missed(a).total_cmp(&missed(b)))
            .unwrap_or(0)
    }

    /// The string for a key, of one who has not got one for each: the one that
    /// was it, if that can still be heard.
    fn key(&self, key: u8) -> usize {
        let was = |i: &usize| self.hands[*i].key == key && self.courses[*i].awake();
        (0..self.free).find(was).unwrap_or_else(|| self.voice(key))
    }

    /// The string a slur would be on: the one last played, if its note is still
    /// there.
    fn sounding(&self) -> Option<usize> {
        let (h, c) = (&self.hands[self.last], &self.courses.get(self.last)?);
        let there = h.on || h.kept || h.gone < 0.06;
        // What has broken is no string to go on along.
        let whole = h.broke.is_none_or(|t| t < 0.0);
        (there && whole && c.awake()).then_some(self.last)
    }

    /// The string that sounds the note of a key: of two, the older.
    fn string_of(&self, key: u8) -> Option<usize> {
        let whole = |h: &Hand| h.broke.is_none_or(|t| t < 0.0);
        let has = |(i, h): &(usize, &Hand)| {
            h.on && h.key == key && whole(h) && self.courses.get(*i).is_some_and(|c| c.awake())
        };
        let all = self.hands[..FREE].iter().enumerate();
        all.filter(has).min_by_key(|(_, h)| h.born).map(|(i, _)| i)
    }

    /// Every key that went down at this moment.
    fn begin(&mut self) {
        let mut notes = [Press::default(); CHORD];
        let mut n = 0;
        for p in self.chord.iter_mut().filter_map(Option::take) {
            notes[n] = p;
            n += 1;
        }
        self.tell_begun(notes[n - 1].turn.late, notes[n - 1].others);
        let others = self.held.len();
        for p in &notes[..n] {
            self.held.retain(|h| h.key != p.key);
            if self.held.len() < 127 {
                self.held.push(Held {
                    key: p.key,
                    velocity: p.velocity,
                    bend: p.bend,
                    wheel: p.wheel,
                    pressure: p.pressure,
                });
            }
        }
        notes[..n].sort_unstable_by(|a, b| a.pitch.total_cmp(&b.pitch));
        if self.s.hands == Hands::Neck {
            let room = self.s.strings.n - self.s.strings.drones;
            if n > room {
                // More notes than strings: the lowest, and the highest.
                notes.copy_within(n - room + 1..n, 1);
                n = room;
            }
        }
        let first = notes[0];
        let chug = self.chugs(&first);
        if n == 1 && first.m.blow == Blow::Scrape && self.s.hands == Hands::Neck {
            return self.scrape(&first);
        }
        let with = self.one_key(&mut notes, &mut n);
        let since = self.now.saturating_sub(self.pressed);
        let together = (since as f32) < self.s.slur_together * self.rate as f32;
        self.pressed = self.now;
        // The notes of phrases go on where they are.
        let mut left = 0;
        for k in 0..n {
            let p = notes[k];
            if chug || p.from.is_none() || !self.slur(&p, false, false) {
                notes[left] = p;
                left += 1;
            }
        }
        n = left;
        if n == 0 {
            return;
        }
        if n == 1 && !chug && self.slur(&notes[0], others > 0, together) {
            return;
        }
        self.before = self.born;
        let mut on = [0usize; CHORD];
        match self.s.hands {
            Hands::Neck => self.choose(&notes[..n], &mut on),
            Hands::Keys if self.whole() => {
                for (o, p) in on.iter_mut().zip(&notes[..n]) {
                    *o = KEYS_FROM + (p.pitch.round() as usize).min(127);
                }
            }
            _ => {}
        }
        // Where the hand is now: the middle of what it holds down.
        if self.s.hands == Hands::Neck {
            let open = &self.s.strings.open;
            let frets = on[..n].iter().zip(&notes).map(|(i, p)| p.pitch - open[*i]);
            let (sum, some) = frets
                .filter(|f| *f > 0.5)
                .fold((0.0, 0.0), |a, f| (a.0 + f, a.1 + 1.0));
            if some > 0.0 {
                self.at = sum / some;
            }
        }
        let m = notes[0].m;
        if self.muted != (m.mute == Mute::Palm) {
            self.muted = !self.muted;
            self.shape_body();
        }
        let plucked = self.tool(&m) != Tool::Bow && self.tool(&m) != Tool::Magnet;
        // Down is towards the highest string.
        let down = m.down.unwrap_or(match self.s.stroke {
            0 => true,
            1 => false,
            // Nobody goes up who has the time to go down again.
            3 if self.now - self.went_at > (0.17 * self.rate) as u64 => true,
            _ => !self.went_down,
        });
        (self.went_down, self.went_at) = (down, self.now);
        let gap = match m.again {
            Again::Roll => self.s.strum.max(0.012) * 5.0,
            Again::Rasgueado => self.s.strum * 0.6,
            Again::Sweep => self.s.riffs.sweep,
            _ if self.s.hands == Hands::Neck && plucked => self.s.strum,
            _ => 0.0,
        };
        // A hand that strikes six strings strikes none of them as hard as one, and
        // a bow has one arm for all it lies on.
        let share = (n as f32).powf(match self.tool(&m) {
            Tool::Bow => -0.35,
            _ if plucked => -0.25,
            _ => -0.1,
        });
        for k in 0..n {
            let p = notes[k];
            let i = match self.s.hands {
                Hands::Any => self.voice(p.key),
                Hands::Keys if !self.whole() => self.key(p.key),
                _ => on[k],
            };
            let before = if p.m.rake && k == 0 {
                self.rake(i, p.velocity)
            } else {
                0.0
            };
            self.take(i, &p, down);
            let d = &mut self.hands[i].doing;
            (d.by_itself, d.with) = (chug, with);
            if with && self.apart() {
                self.hands[i].doing.side = if p.pitch == first.pitch { -1.0 } else { 1.0 };
            }
            if chug {
                self.hands[i].m.mute = Mute::Palm;
            }
            let nth = if down { k } else { n - 1 - k } as f32;
            let uneven = 1.0 + 0.4 * self.roll();
            let after = |t: f32| before + t * gap * uneven;
            if m.again == Again::Rasgueado && n > 1 {
                for (pass, loud) in [0.4, 0.5, 0.6, 0.9].into_iter().enumerate() {
                    let way = down ^ (pass % 2 == 1);
                    let nth = if way { k } else { n - 1 - k } as f32;
                    self.expect(after(nth) + 0.045 * pass as f32, i, share * loud, way);
                }
            } else {
                self.expect(after(nth), i, share, down);
            }
        }
        self.drone(true);
    }

    /// The strings that only sound along begin when the first note does.
    fn drone(&mut self, on: bool) {
        let s = &self.s;
        if s.hands != Hands::Neck || s.strings.drones == 0 {
            return;
        }
        for i in 0..s.strings.drones {
            let open = self.s.strings.open[i];
            let bowed = self.s.tool == Tool::Bow;
            match on {
                // A bow stays on them; a finger strikes them again.
                true if !(bowed && self.hands[i].on) => {
                    let p = Press {
                        key: 255,
                        pitch: open,
                        velocity: 0.6,
                        ..Press::default()
                    };
                    self.take(i, &p, true);
                    self.strike(i, 0.8, true);
                }
                false if self.hands[i].on => {
                    self.hands[i].on = false;
                    self.let_go(i);
                }
                _ => {}
            }
        }
    }

    /// The string is this note's from now on.
    fn take(&mut self, i: usize, p: &Press, down: bool) {
        self.born += 1;
        let open = match self.s.hands {
            Hands::Neck => self.s.strings.open[i],
            _ => p.pitch,
        };
        let mut off = 3.0 * self.roll();
        if self.among.is_some() {
            // One pair of ears: what is held already says where the rest goes.
            let alone = !self.hands.iter().any(|h| h.on || h.kept);
            match alone || p.key == 255 {
                true => self.holding = Holding::begin(&p.turn),
                false => self.holding.go_on(&p.turn),
            }
            off = 0.0;
        }
        let was = self.hands[i];
        self.hands[i] = Hand {
            key: p.key,
            on: true,
            to: p.pitch,
            open,
            velocity: p.velocity,
            m: p.m,
            down,
            off,
            lasts: p.lasts,
            place: self.s.place,
            bend: p.bend,
            wheel: p.wheel,
            pressure: p.pressure,
            born: self.born,
            began: self.before,
            // The bow stays where it is until it is told otherwise.
            draw: was.draw,
            phase: was.phase,
            turn: p.turn,
            beside: p.beside,
            from: p.from,
            ..Hand::default()
        };
        self.last = i;
    }

    fn expect(&mut self, after: f32, hand: usize, loud: f32, down: bool) {
        let born = self.hands[hand].born;
        if after <= 0.0 {
            self.strike(hand, loud, down);
            return;
        }
        if self.coming.len() < COMING {
            let at = self.now + (f64::from(after) * self.rate) as u64;
            let c = Coming {
                at,
                hand,
                born,
                loud,
                down,
            };
            let place = self.coming.partition_point(|o| o.at <= at);
            self.coming.insert(place, c);
        }
    }

    /// Go to a note on the string that is sounding, without a new stroke, if
    /// that is how it is to be played. Whether it was.
    fn slur(&mut self, p: &Press, others: bool, together: bool) -> bool {
        if self.s.hands != Hands::Neck || p.beside {
            return false;
        }
        let asked = matches!(p.m.left, Left::Hammer | Left::Pull | Left::Slide);
        let usual = p.m.left == Left::Usual
            && p.m.blow == Blow::None
            && p.m.down.is_none()
            && !p.m.accent
            && !p.m.breaks
            && p.m.stroke == Stroke::Long;
        // Keys that go down almost together are a chord that a hand did not
        // put down all at once, and what is struck hard is struck.
        let soft = p.velocity <= self.s.slur_below;
        let overlaps = others && self.s.overlap != Overlap::Ring && usual && soft && !together;
        let on = match p.from {
            Some(key) => self.string_of(key),
            None => self.sounding(),
        };
        let phrase = p.from.is_some() && usual;
        let Some(i) = on.filter(|_| asked || overlaps || phrase) else {
            return false;
        };
        let fret = p.pitch - self.s.strings.open[i];
        let step = p.pitch - self.hands[i].to;
        let reach = match self.s.overlap {
            _ if phrase => 24.0,
            _ if self.s.slur_reach > 0.0 && !asked => self.s.slur_reach,
            Overlap::Line => 24.0,
            _ if asked => 12.0,
            _ => 7.0,
        };
        // What has all but died away is plucked again, unless it was said how.
        let plucked = self.hands[i].draw.is_none() && self.hands[i].drive == 0.0;
        let there = 0.16 * loudness(p.velocity, self.s.dynamics);
        if plucked && !asked && self.courses[i].loud < there {
            return false;
        }
        if !(-0.01..=self.s.frets).contains(&fret) || step.abs() > reach || step == 0.0 {
            return false;
        }
        if fret > 0.5 {
            self.at = fret;
        }
        let was = self.hands[i].to;
        let h = &mut self.hands[i];
        let begun = h.draw;
        (h.key, h.on, h.kept, h.felted) = (p.key, true, false, false);
        (h.to, h.velocity, h.lasts) = (p.pitch, p.velocity, p.lasts);
        (h.bend, h.wheel, h.pressure) = (p.bend, p.wheel, p.pressure);
        h.m = Manner {
            stroke: h.m.stroke,
            ..p.m
        };
        (h.draw, h.gone, h.glide) = (begun, 0.0, None);
        if let Some(d) = &mut h.draw {
            d.leaving = None;
        }
        h.turn = p.turn;
        self.last = i;
        self.holding.go_on(&p.turn);
        self.hands[i].began = self.born;
        self.born += 1;
        self.hands[i].born = self.born;
        self.open(i);
        if p.m.left == Left::Slide {
            self.slide(i, was);
        } else {
            self.finger(i, was, p.velocity);
        }
        true
    }

    /// The finger goes from where it was to where it should be now, on a
    /// string that is sounding: down on it, or off it with a little pluck.
    fn finger(&mut self, i: usize, was: f32, velocity: f32) {
        let h = self.hands[i];
        let stopped = h.to - h.open > 0.01;
        let bowed = h.draw.is_some();
        let soft = bowed || self.s.neck != Neck::Frets;
        let c = &mut self.courses[i];
        c.stop(h.to, stopped, if soft { 0.009 } else { 0.0025 });
        if !bowed {
            let size = loudness(velocity, self.s.dynamics);
            match h.to > was {
                // A fingertip is on its way down for some milliseconds.
                true => c.press(0.05 * size, 0.0026, 0.01),
                false => {
                    // The string is plucked where the finger was.
                    let at = 2f32.powf((h.to - was) / 12.0);
                    c.pluck(0.5 * size, at, 0.0007, 0.1, 1.0);
                }
            }
        }
        self.steer(i, 1);
    }

    fn slide(&mut self, i: usize, from: f32) {
        let h = &mut self.hands[i];
        let frets = self.s.neck == Neck::Frets;
        let over = self.s.slide * ((h.to - from).abs() / 4.0).clamp(0.6, 2.0);
        h.glide = Some(Glide {
            from,
            t: 0.0,
            over,
            frets,
            past: Past::default(),
        });
        // The winding goes past under the finger, so many to the millimetre
        // (Pakarinen and others 2007).
        let wound = self.s.scrape * (h.open < 56.0) as u8 as f32;
        let hz = 900.0 + 500.0 * (h.to - from).abs() / over.max(0.02) / 12.0;
        self.rubs
            .add(0.05 * wound, 0.6 * hz, hz, 3.0, over.max(0.04));
    }

    // -- setting it going ---------------------------------------------------

    fn tool(&self, m: &Manner) -> Tool {
        match (m.blow, m.stroke) {
            (Blow::Slap, _) | (_, Stroke::Wood) => Tool::Hammer,
            (Blow::Tap, _) => Tool::Tangent,
            (Blow::Pop | Blow::Snap, _) => Tool::Finger,
            _ => m.tool.unwrap_or(self.s.tool),
        }
    }

    /// Take the hand off the string, or lay on it what the way of playing asks
    /// for.
    fn open(&mut self, i: usize) {
        let m = self.hands[i].m;
        let up = (self.hands[i].to - 48.0) / 12.0;
        let palm = self.palm(i);
        let damp = match m.mute {
            Mute::Dead => Damp {
                ring: 0.045,
                high: 0.012,
            },
            _ if palm > 0.02 => {
                let firm = palm.clamp(0.02, 1.0);
                Damp {
                    ring: 1.8 * (0.06f32).powf(firm) * 2f32.powf(-0.4 * up),
                    high: 0.35 * (0.06f32).powf(firm),
                }
            }
            _ => Damp::NONE,
        };
        self.courses[i].damp(damp, 0.004);
    }

    /// Set string `i` going, as its hand says.
    fn strike(&mut self, i: usize, loud: f32, down: bool) {
        let h = self.hands[i];
        let tool = self.tool(&h.m);
        let make = self.make(i, h.open);
        self.courses[i].become_like(&make);
        if tool != Tool::Bow && h.draw.is_some() {
            self.hands[i].draw = None;
            self.courses[i].lift_bow();
        }
        self.hands[i].age = 0.0;
        self.hands[i].again = 1.0 / self.s.repeat;
        let [harder, along, rounder] = self.uneven(i, down);

        // Where the finger is as the string is struck.
        let last = self.hands[self.last_but(i)].to;
        let start = match h.m.left {
            Left::Slide if (last - h.to).abs() <= 12.0 && last >= h.open && last != h.to => last,
            Left::Slide => (h.to - 2.0).max(h.open.min(h.to - 0.5)),
            Left::Bend => h.to,
            _ => h.to,
        };
        let stopped = start - h.open > 0.01;
        let harmonic = h.m.node == Node::Harmonic;
        let (sounds, node) = match harmonic {
            true => self.harmonic(&h),
            false => (start, 0.0),
        };
        if !self.courses[i].awake() || (self.courses[i].pitch - sounds).abs() > 0.001 {
            let quick = if self.courses[i].loud > 1e-3 {
                0.005
            } else {
                0.0005
            };
            self.courses[i].stop(sounds, stopped, quick);
        }
        if harmonic {
            self.hands[i].open = h.open.min(sounds);
        }
        self.open(i);
        self.fix(i);
        if h.m.left == Left::Slide {
            self.slide(i, start);
        }
        if let Some(g) = self.bends(&h) {
            self.hands[i].glide = Some(g);
        }
        let velocity = (h.velocity * if h.m.accent { 1.25 } else { 1.0 }).min(1.0);
        let soft = h.m.soft || self.w.soft;
        let velocity = velocity * if soft { 0.75 } else { 1.0 };
        // As uneven as the hand on the recordings when it is all the way up: 3.5
        // dB from one note to the next, where a body would hide some of it.
        let (louder, nearer) = match self.s.electric {
            true => (0.3, 0.35),
            false => (0.08, 0.1),
        };
        let size = loud
            * loudness(velocity, self.s.dynamics)
            * 10f32.powf(louder * self.roll() + self.s.balance * (h.to - 60.0) / 240.0)
            * h.turn.loud
            * self.w.louder;
        // A bow is louder than a finger, and not by as much as a string is.
        let size = match self.s.tool == Tool::Bow && tool != Tool::Bow {
            true if h.m.stroke == Stroke::Wood => 4.5 * size,
            true => 2.6 * size,
            false => size,
        };
        let size = size * harder;
        let place = self.place(i) * (1.0 + nearer * self.roll()) * along;
        let place = place * (1.0 - 0.06 * h.turn.bright);
        // The thumb comes down on the node of a high partial, and the pick just
        // nearer the bridge: at the node itself it would not set that one going.
        // Not so high that it is gone as soon as it is there.
        let high = 2600.0 / Course::hertz(sounds) as f32;
        let squeals = match self.s.riffs.squeal {
            n if n >= 2.0 => n,
            _ => (1.0 / place.max(0.05)).min(high).round().clamp(3.0, 8.0),
        };
        let place = match h.m.node {
            Node::Pinch => 0.65 / squeals,
            _ => place,
        };
        self.hands[i].place = place;
        match tool {
            Tool::Bow => self.begin_bow(i, down),
            Tool::Magnet => {
                self.courses[i].bow(place);
                self.courses[i].lift_bow();
                self.courses[i].press(0.004 * size, 0.002, 0.2);
                let drive = self.drives(i, size);
                self.courses[i].drive(5.0 * drive, 0.02);
                self.hands[i].drive = drive;
            }
            Tool::Hammer => self.hammer(i, size, velocity, place, soft),
            Tool::Tangent => {
                let hard = self.s.hard + 0.3 * self.s.touch * (velocity - 0.7);
                let width = 0.0022 * 2f32.powf(-3.0 * hard);
                self.courses[i].press(0.06 * size, width, 0.3 * self.s.scrape);
            }
            _ => self.pluck(i, tool, size, velocity, [place, rounder], down, soft),
        }
        if h.m.breaks && self.hands[i].broke.is_none() {
            self.hands[i].broke = Some(-breaks::holds(tool));
        }
        if harmonic {
            // The finger leaves once it has done its work; under a bow it has
            // to stay.
            let long = match tool {
                Tool::Bow | Tool::Magnet => 1e6,
                _ => 0.12f32.max(10.0 / Course::hertz(sounds) as f32),
            };
            self.courses[i].node(node, 0.96, long);
        }
        if h.m.node == Node::Pinch {
            let long = 0.09f32.max(25.0 / Course::hertz(sounds) as f32);
            self.courses[i].node(1.0 / squeals, 0.75, long);
        }
        self.struck(i, size, down);
        self.steer(i, 1);
    }

    /// What keeps string `i` swinging as far as it would have been plucked:
    /// as much as it loses.
    fn drives(&self, i: usize, size: f32) -> f32 {
        let m = self.courses[i].make();
        // (Which is never more than all it has.)
        let all = 0.8 * size;
        (0.8 * size * 6.9 / (Course::hertz(self.hands[i].to) as f32 * m.ring)).min(all)
    }

    fn last_but(&self, i: usize) -> usize {
        // The neighbour it came from, if it was another string.
        if self.last == i {
            i
        } else {
            self.last
        }
    }

    /// What to stop a string at, and where to touch it, for a harmonic that
    /// sounds at the note: a natural one if the string has it, or stopped an
    /// octave below.
    fn harmonic(&self, h: &Hand) -> (f32, f32) {
        for n in 2..=6u32 {
            let open = h.to - 12.0 * (n as f32).log2();
            if (open - h.open).abs() < 0.2 {
                return (
                    h.open + (h.to - 12.0 * (n as f32).log2() - h.open),
                    1.0 / n as f32,
                );
            }
        }
        // No lower than a string can be and still be one: a wave that takes a
        // fifth of a second to go round is out of the reach of everything that
        // is timed by how long a string takes, the hand that stops it too.
        ((h.to - 12.0).max(8.0), 0.5)
    }

    /// Where along the string it is played, for now.
    fn place(&self, i: usize) -> f32 {
        let (s, h) = (&self.s, &self.hands[i]);
        let up = (h.open - 60.0) / 12.0;
        let place = s.place * 2f32.powf(-up * s.place_key);
        let place = match self.keyed(h.open) {
            Some(k) => place * k.place,
            None => place,
        };
        let place = match h.m.place {
            Place::Usual => place,
            Place::Bridge if s.tool == Tool::Bow => (0.45 * place).max(0.028),
            Place::Bridge => (0.35 * place).max(0.02),
            Place::Neck => (2.1 * place).min(0.46).max(place),
        };
        let place = match h.m.blow {
            Blow::Slap => 0.3,
            Blow::Pop | Blow::Snap => 0.22f32.max(place),
            _ => place,
        };
        let near = self.w.of(s, Does::Bridge);
        // The hand stays where it is when the string gets shorter.
        let shorter = match s.hands {
            Hands::Neck => 2f32.powf((h.to - h.open).clamp(0.0, 36.0) / 12.0 * 0.6),
            _ => 1.0,
        };
        // A bow is wider than a hair: nearer than this there is no room for it,
        // and it would need a force nobody has.
        let least = if s.tool == Tool::Bow { 0.025 } else { 0.005 };
        (place * shorter * (1.0 - 0.75 * near)).clamp(least, 0.5)
    }

    #[allow(clippy::too_many_arguments)]
    fn pluck(
        &mut self,
        i: usize,
        tool: Tool,
        size: f32,
        velocity: f32,
        [place, rounder]: [f32; 2],
        down: bool,
        soft: bool,
    ) {
        let h = self.hands[i];
        // How much of a nail the string slips off, and which way it is pulled.
        let (sharp, lean) = match self.s.electric {
            true => (2f32.powf(self.roll()), 1.0 + 0.6 * self.roll()),
            false => (1.0, 1.0),
        };
        let s = &self.s;
        // Seconds the corner takes: how soft the thing is that lets go.
        let corner = match tool {
            Tool::Nail => 0.000_42,
            Tool::Pick => 0.000_2,
            Tool::Quill => 0.000_13,
            Tool::Thumb => 0.001_9,
            _ => 0.001_05,
        };
        let soften = 3.0 * (0.5 - s.hard) + 2.2 * s.touch * (0.8 - velocity);
        let mut corner = sharp * corner * 2f32.powf(soften + if soft { 0.8 } else { 0.0 });
        // An upstroke is a little lighter, and catches the string's edge.
        let mut size = if down { size } else { 0.88 * size };
        corner *= if down { rounder } else { 0.8 * rounder };
        corner *= 1.0 - 0.15 * h.turn.bright;
        let mut hiss = s.scrape * 0.5;
        // A thicker string is slower to leave the finger.
        corner *= 2f32.powf((55.0 - h.open) / 24.0).clamp(0.5, 1.7);
        match h.m.mute {
            Mute::Palm => corner *= 1.5,
            Mute::Chug => corner *= 1.25,
            Mute::Half => corner *= 1.2,
            Mute::Dead => {
                hiss += 0.25;
                size *= 0.8;
            }
            Mute::Open => {}
        }
        let c = &mut self.courses[i];
        match h.m.blow {
            Blow::Pop => {
                c.wall(0.24, 0.10 * s.action, 0.55, 0.35);
                size *= 1.25;
                corner *= 0.6;
            }
            Blow::Snap => {
                c.wall(0.30, 0.05 * s.action, 0.7, 0.35);
                size *= 1.5;
                corner *= 0.7;
            }
            _ => {}
        }
        if h.m.node == Node::Pinch {
            hiss += 0.15;
            corner *= 0.6;
            size *= 1.6;
        }
        c.lean(lean);
        // A finger on the string stops what was there.
        c.pluck(size, place, corner, hiss, 0.12);
        if s.scrape > 0.0 && matches!(tool, Tool::Pick | Tool::Nail | Tool::Quill) {
            let hz = if tool == Tool::Quill { 5200.0 } else { 3600.0 };
            self.rubs
                .add(0.05 * s.scrape * size, hz, 0.8 * hz, 1.2, 0.006);
        }
    }

    fn hammer(&mut self, i: usize, size: f32, velocity: f32, place: f32, soft: bool) {
        let (s, h) = (&self.s, self.hands[i]);
        let up = (h.open - 60.0) / 12.0;
        let wood = h.m.stroke == Stroke::Wood;
        let slap = h.m.blow == Blow::Slap;
        let keyed = self.keyed(h.open);
        let weight = match () {
            () if wood => 0.5,
            () if slap => 1.6,
            () => s.weight * 2f32.powf(up * s.weight_key) * keyed.map_or(1.0, |k| k.weight),
        };
        // Seconds it touches the string, thrown as hard as is usual.
        let contact = match () {
            () if wood => 0.000_5,
            () if slap => 0.001_6,
            () => {
                0.00075
                    * 2f32.powf(4.0 * (0.5 - s.hard))
                    * 2f32.powf(-up * s.hard_key)
                    * if soft { 1.5 } else { 1.0 }
                    * keyed.map_or(1.0, |k| k.contact)
            }
        };
        let power = match keyed {
            _ if wood || slap => 1.6,
            // The felt of a piano is harder the higher the key.
            Some(k) => (k.power + s.touch - 0.6).max(1.2),
            None => 2.0 + s.touch,
        };
        // The pedal moves the hammers along, and one string of each key is not
        // struck: it rings all the same, set going by the others.
        let mut hit = [1.0; STRANDS];
        let strands = c_strands(&self.courses[i]);
        // And it is not as much quieter as a softer blow would be: 5 dB or so,
        // where the softer blow that every other instrument gets is 9.
        let mut shifted = 1.0;
        if let (Some(k), true, false) = (keyed, soft && strands > 1, wood || slap) {
            if k.strings > 1 {
                hit[strands - 1] = 0.0;
                shifted = 1.6;
            }
        }
        let c = &mut self.courses[i];
        if slap {
            c.wall(0.26, 0.035 * s.action, 0.6, 0.3);
        }
        // Harder is faster, and what is heard follows that.
        let speed = 1.1
            * size
            * shifted
            * if wood {
                0.35
            } else if slap {
                1.4
            } else {
                1.0
            };
        c.strike_some(speed, weight.clamp(0.004, 12.0), contact, power, place, hit);
        let knock = 0.02 * s.scrape * velocity * size;
        self.rubs.add(knock, 900.0, 500.0, 0.8, 0.012);
        // What the blow does to the frame and the key to its bed: a thud that
        // is no note. A short stiff string hands more of the blow on than a
        // long slack one, so it is under the note by forty dB in the middle
        // and by twenty-five two octaves up, where the notes are thin.
        if s.knock > 0.0 {
            let wobble = 1.0 + 0.08 * self.dice.draw();
            let up = ((self.hands[i].to - 60.0) / 12.0).clamp(-2.0, 4.0);
            let thud = 0.085 * s.knock * size * 2f32.powf(0.9 * up);
            self.rubs
                .thud(thud, 125.0 * wobble, 85.0 * wobble, 3.0, 0.09);
        }
    }

    fn begin_bow(&mut self, i: usize, down: bool) {
        let way = if down { 1.0 } else { -1.0 };
        let was = self.hands[i].draw;
        let place = self.hands[i].place;
        // In a slurred line the bow is already moving when it gets there.
        let from = |p: &Self, k: usize| {
            let h = &p.hands[k];
            let before = h.on && h.draw.is_some() && h.born <= p.before;
            let line = p.hands[i].from.is_none_or(|key| key == h.key);
            k != i && k >= p.s.strings.drones && before && line
        };
        let line = self.s.overlap != Overlap::Ring || self.hands[i].from.is_some();
        let line = line && self.s.hands == Hands::Neck;
        let joined = line && !self.hands[i].beside && (0..FREE).any(|k| from(self, k));
        self.hands[i].draw = Some(Draw {
            way: if joined {
                was.map_or(way, |d| d.way)
            } else {
                way
            },
            v: 0.0,
            t: 0.0,
            leaving: None,
            joined,
        });
        let c = &mut self.courses[i];
        c.rough = 0.35 * self.s.hair;
        c.bow(place);
        self.catch(i);
        if joined {
            // Off the string it came from.
            for k in 0..FREE {
                if from(self, k) {
                    self.hands[k].on = false;
                    self.let_go(k);
                }
            }
        }
    }

    /// How fast the bow goes for this note.
    fn bow_speed(&self, h: &Hand) -> f32 {
        let s = &self.s;
        let velocity = (h.velocity * if h.m.accent { 1.25 } else { 1.0 }).min(1.0)
            * if h.m.soft || self.w.soft { 0.7 } else { 1.0 };
        let louder = self.w.louder * (1.0 + 0.8 * self.w.of(s, Does::Louder));
        let swell = self.w.of(s, Does::Swell);
        let louder = match swell > 0.0 {
            true => louder * 10f32.powf(0.5 * swell),
            false => louder,
        };
        let mine = h.turn.loud * self.sway.loud;
        s.bow_speed * 10f32.powf((velocity - 0.75) * 1.3 * s.dynamics / 0.7) * louder * mine
    }

    /// Seconds the bow takes to get going: no string can be made to speak in
    /// less than some periods.
    fn soon(&self, i: usize) -> f32 {
        let h = &self.hands[i];
        let swell = match h.m.stroke {
            Stroke::Martele | Stroke::Staccato => 0.012,
            Stroke::Spiccato => 0.008,
            Stroke::Flautando => self.s.swell.max(0.09),
            _ if h.m.again == Again::Tremolo => 0.015,
            _ if h.draw.is_some_and(|d| d.joined) => 0.015,
            _ => self.s.swell,
        };
        (swell * h.turn.begins).max(4.0 / Course::hertz(h.to) as f32)
    }

    /// A new stroke: the string is caught by the bow.
    fn catch(&mut self, i: usize) {
        let h = self.hands[i];
        let Some(d) = h.draw else { return };
        // The slower it begins, and the more it is to bite, the less of the
        // note is there at once.
        let soon = self.soon(i);
        let seed = (0.5 * (0.05 / soon).powf(0.6)).clamp(0.08, 0.5);
        let seed = seed * (1.0 - 0.8 * self.s.bite * self.s.bite);
        let v = d.way * seed * self.bow_speed(&h);
        let apart = 0.02 + 0.06 * self.s.human;
        let wait = self.courses[i].catch(v, 0.3, apart);
        self.hands[i].draw = Some(Draw { v, t: -wait, ..d });
    }

    // -- letting go ---------------------------------------------------------

    fn lift(&mut self, key: u8) {
        self.held.retain(|h| h.key != key);
        self.scraped(key);
        for i in 0..self.hands.len() {
            let h = &self.hands[i];
            if !(h.on && h.key == key) {
                continue;
            }
            // Back to the note that is still held under it.
            let alone = !self.hands[i].doing.with;
            if alone && self.s.overlap != Overlap::Ring && self.s.hands == Hands::Neck {
                let open = self.s.strings.open[i];
                let under = self.held.iter().rev().find(|u| {
                    let p = f32::from(u.key) + self.s.transpose;
                    let elsewhere = self.hands[..FREE].iter().any(|o| o.on && o.key == u.key);
                    (0.0..=self.s.frets).contains(&(p - open)) && !elsewhere
                });
                if let Some(&u) = under {
                    let was = h.to;
                    let h = &mut self.hands[i];
                    (h.key, h.to) = (u.key, f32::from(u.key) + self.s.transpose);
                    (h.bend, h.wheel, h.pressure) = (u.bend, u.wheel, u.pressure);
                    h.glide = None;
                    self.finger(i, was, u.velocity);
                    continue;
                }
            }
            self.hands[i].on = false;
            self.hands[i].gone = 0.0;
            match self.w.pedal || self.hands[i].caught {
                true => self.hands[i].kept = true,
                false => self.let_go(i),
            }
        }
        if self.held.is_empty() && !self.w.pedal {
            self.drone(false);
        }
    }

    /// Nobody holds it any more.
    fn let_go(&mut self, i: usize) {
        self.hands[i].kept = false;
        let h = self.hands[i];
        if let Some(d) = &mut self.hands[i].draw {
            if d.leaving.is_none() {
                d.leaving = Some(0.0);
            }
            return;
        }
        // Nothing pushes it any more, whatever the finger does next.
        self.hands[i].drive = 0.0;
        self.courses[i].drive(0.0, 0.08);
        if self.falls(i) {
            return;
        }
        let s = &self.s;
        if h.m.length == Length::Ring || h.to >= s.undamped || s.release >= 29.0 {
            return;
        }
        self.stop(i);
        let loud = self.courses[i].loud.min(1.0);
        let s = &self.s;
        if s.tool == Tool::Quill && s.clatter > 0.0 {
            // The jack falls back and its quill touches the string again.
            let c = &mut self.courses[i];
            c.pluck(0.06 * s.clatter, s.place, 0.0003, 0.4, 1.0);
        }
        self.rubs
            .add(0.02 * s.clatter * (0.3 + loud), 420.0, 260.0, 0.8, 0.02);
    }

    /// The magnet that keeps string `i` going lets it be.
    fn unmagnet(&mut self, i: usize) {
        if std::mem::take(&mut self.hands[i].drive) > 0.0 {
            self.courses[i].drive(0.0, 0.08);
        }
    }

    /// Lay the hand, or the felt, on it.
    fn stop(&mut self, i: usize) {
        let felt = self.felt(&self.hands[i]);
        self.hands[i].felted = true;
        let was = self.courses[i].damped();
        let damp = Damp {
            ring: felt.ring.min(was.ring),
            high: felt.high.min(was.high),
        };
        self.courses[i].damp(damp, 0.012);
        // It no longer swings far enough to knock against the frets, and what
        // went on knocking there would be out of the hand's reach.
        self.walls(i);
    }

    // -- moving it along ----------------------------------------------------

    /// Everything that moves by itself, a little further. `n` samples.
    fn move_on(&mut self, n: usize) {
        let dt = n as f32 / self.rate as f32;
        self.free_along();
        if let Some(a) = &self.among {
            let (_, rate, _) = self.shaking(&self.hands[self.last], 0.0);
            let rate = rate * a.rate;
            self.sway = self.holding.go(dt, rate, &a.apart);
        }
        for i in 0..self.hands.len() {
            if self.courses[i].awake() {
                self.hand_on(i, dt, n);
            } else {
                self.hands[i].draw = None;
                self.passed(i);
            }
        }
    }

    fn hand_on(&mut self, i: usize, dt: f32, n: usize) {
        let h = &mut self.hands[i];
        h.age += dt;
        if !h.on {
            h.gone += dt;
        }
        // Again and again.
        if h.on && matches!(h.m.again, Again::Tremolo | Again::Trill) {
            h.again -= dt;
            if h.again <= 0.0 {
                let uneven = 1.0 + 0.15 * self.dice.draw() * self.s.human;
                let h = &mut self.hands[i];
                h.again += uneven / self.s.repeat;
                match h.m.again {
                    Again::Trill => {
                        h.above = !h.above;
                        let (was, h) = (h.to, *h);
                        let to = h.to + if h.above { self.s.trill } else { -self.s.trill };
                        self.hands[i].to = to;
                        self.finger(i, was, 0.7 * h.velocity);
                    }
                    _ if h.draw.is_some() => {
                        if let Some(d) = &mut h.draw {
                            d.way = -d.way;
                        }
                        self.catch(i);
                    }
                    _ => {
                        let (age, down) = (h.age, !h.down);
                        h.down = down;
                        self.strike(i, 0.85, down);
                        self.hands[i].age = age;
                    }
                }
            }
        }
        if self.hands[i].m.length == Length::Short
            && self.hands[i].on
            && self.hands[i].age > 0.1
            && self.hands[i].draw.is_none()
        {
            self.hands[i].on = false;
            self.stop(i);
            self.unmagnet(i);
        }
        self.riff_on(i, dt);
        if let Some(t) = self.hands[i].broke {
            self.hands[i].broke = Some(t + dt);
            if t < 0.0 && t + dt >= 0.0 {
                self.snap_in_two(i);
            }
        }
        // What pushed it for a note before this one, that this one took the
        // string from, stops when this one does.
        let h = &self.hands[i];
        if !(h.on || h.kept) && h.drive == 0.0 && self.courses[i].pushed() {
            self.courses[i].drive(0.0, 0.08);
        }
        // Once it swings as it is to, no more than it loses.
        let h = &self.hands[i];
        if h.drive > 0.0 && h.age > 0.25 && h.age - dt <= 0.25 {
            let drive = h.drive;
            self.courses[i].drive(drive, 0.3);
        }
        // The frets are out of reach again once it swings less.
        let struck = matches!(self.hands[i].m.blow, Blow::Slap | Blow::Pop | Blow::Snap);
        let age = self.hands[i].age;
        if struck && age > 0.06 && age - dt <= 0.06 {
            self.fix(i);
        }
        if self.hands[i].draw.is_some() {
            self.draw(i, dt, n);
        }
        self.steer(i, n);
    }

    /// Where the string's pitch is to be, `n` samples from now.
    fn steer(&mut self, i: usize, n: usize) {
        let h = self.hands[i];
        let s = &self.s;
        let by_itself = match h.m.vibrato {
            Some(false) => 0.0,
            Some(true) => s.vibrato.max(0.25),
            None => s.vibrato,
        };
        let (by_itself, rate, up) = self.shaking(&h, by_itself);
        let bar = self.bar(&h);
        let dt = n as f32 / self.rate as f32;
        let h = &mut self.hands[i];
        let harmonic = h.m.node == Node::Harmonic;
        let base = match harmonic {
            // It sounds where it was asked to; the string is lower, where the
            // hand stopped it and not where a bend has moved that to.
            true => self.courses[i].held_at(),
            false => h.to,
        };
        let mut pitch = base;
        if let Some(g) = &mut h.glide {
            g.t += dt;
            let x = g.past.at(g.t, g.over);
            let at = g.from + (base - g.from) * x;
            pitch = match g.frets {
                true => {
                    let fret = at.round();
                    if (self.courses[i].pitch - fret).abs() > 0.5 && fret != base {
                        self.courses[i].stop(fret, fret - h.open > 0.01, 0.002);
                        self.courses[i].press(0.002 * h.velocity, 0.0006, 0.4);
                    }
                    self.courses[i].pitch
                }
                false => at,
            };
            if g.t >= g.past.ends(g.over) {
                let frets = g.frets;
                h.glide = None;
                pitch = base;
                let stopped = base - h.open > 0.01;
                match frets {
                    true => self.courses[i].stop(base, stopped, 0.002),
                    false => self.courses[i].arrive(base, stopped),
                }
            }
        }
        // Vibrato, later and then more of it.
        let wait = h.turn.wait;
        let grown = ((h.age / wait - s.vibrato_wait) / s.vibrato_grow).clamp(0.0, 1.0);
        // One note's own wheel does what the wheel does, if that is a riff's.
        let own = match s.wheel {
            Does::Bar | Does::Howl | Does::Wah | Does::Mute => 0.0,
            _ => h.wheel,
        };
        let own = own.max(match s.pressure {
            Does::Vibrato | Does::Swell => h.pressure,
            _ => 0.0,
        });
        let swell = 0.5 * self.w.of(s, Does::Swell);
        let by_hand = self.w.of(s, Does::Vibrato).max(swell).max(own) * s.vibrato_most;
        // An open string has no finger on it to shake.
        let free = s.hands == Hands::Neck && h.to - h.open < 0.01 && s.neck != Neck::Slide;
        let depth = match free && !harmonic {
            true => by_hand,
            false => by_itself * grown * grown * (3.0 - 2.0 * grown) + by_hand,
        };
        let mut shake = 0.0;
        let mut off = 0.01 * h.off;
        if let Some(a) = &self.among {
            // Two strings under one hand shake together, and no two hands do.
            let turn = std::f32::consts::TAU * self.sway.turn;
            let depth = depth * a.depth * self.sway.deep;
            shake = match up {
                true => depth * (1.0 - turn.cos()),
                false => depth * turn.sin(),
            };
            off += self.sway.off;
            if i == self.last {
                (self.bent, self.deep) = (off + shake, depth);
            }
        } else if depth > 0.0 || h.phase != 0.0 {
            h.phase += dt * rate * (1.0 + 0.06 * s.human * self.dice.draw());
            h.phase -= h.phase.floor();
            let turn = std::f32::consts::TAU * h.phase;
            shake = match up {
                true => depth * (1.0 - turn.cos()),
                false => depth * turn.sin(),
            };
        }
        let range = match self.w.bend < 0.0 && s.riffs.bar > 0.0 {
            true => s.riffs.bar,
            false => s.bend_range,
        };
        let bend = self.w.bend * range + self.w.of(s, Does::Bend) * s.bend_range + bar
            - breaks::fallen(h.broke, h.open);
        let sharp = self.courses[i].pulled(s.give);
        let tuned = tuned(s, h.open)
            + match s.hands == Hands::Neck && i < NECK_STRINGS {
                true => s.strings.each[i].off,
                false => 0.0,
            };
        let to = pitch
            + s.tune
            + s.stretch * (pitch - 60.0) / 12.0
            + tuned
            + off
            + bend
            + h.bend
            + shake
            + sharp;
        let c = &mut self.courses[i];
        let over = n.max(1) as u32 * if c.make().twice { 2 } else { 1 };
        c.tune(to, over);
    }

    /// A bow's speed and weight, `n` samples from now.
    fn draw(&mut self, i: usize, dt: f32, n: usize) {
        let full = self.bow_speed(&self.hands[i]);
        let soon = self.soon(i);
        let s = &self.s;
        let h = &mut self.hands[i];
        let Some(d) = &mut h.draw else { return };
        d.t += dt;
        let place = self.courses[i].bow_place();
        let t = d.t.max(0.0);
        // How fast, and how heavy.
        let (speed, heavy) = match h.m.stroke {
            Stroke::Martele => (
                0.35 + 1.3 * (-t / 0.09).exp(),
                1.0 + 1.1 * (-t / 0.03).exp(),
            ),
            Stroke::Spiccato => (
                1.3,
                (std::f32::consts::PI * (t / 0.085).min(1.0)).sin() * 1.1,
            ),
            Stroke::Staccato => (1.0, 1.2),
            Stroke::Flautando => (1.5, 0.5),
            _ => (1.0, 1.0 + 0.9 * s.bite * (-t / 0.035).exp()),
        };
        let enough = match h.m.stroke {
            Stroke::Spiccato => 0.085,
            Stroke::Staccato => {
                let lasts = h.lasts.map_or(0.11, |n| n as f32 / self.rate as f32);
                (0.5 * lasts).clamp(0.05, 0.13)
            }
            _ if h.m.length == Length::Short => 0.13,
            _ => f32::INFINITY,
        };
        let bounced = h.m.stroke == Stroke::Spiccato;
        if t > enough && d.leaving.is_none() {
            d.leaving = Some(0.0);
        }
        let go = full * speed * d.way;
        let caught = d.t >= 0.0;
        if caught {
            let most = full * speed.max(0.5) / soon * dt;
            d.v += (go - d.v).clamp(-most, most);
        }
        // Between what is too little to hold the string for a whole period and
        // what is too much for the corner to shake it loose (Schelleng 1973):
        // both go with the speed, and against the distance from the bridge, and
        // the first with what the string loses in a period besides.
        let m = self.courses[i].make();
        let ring = m.ring * if h.to - h.open > 0.01 { m.stopped } else { 1.0 };
        // (No more than all of it: a string told to be over in a few periods
        // would ask for a bow twenty times as heavy, and be as loud.)
        let lost = (6.9 / (Course::hertz(h.to) as f32 * ring)).min(1.0);
        let mut weight = match caught {
            true => d.v.abs() / place * (0.6 + 0.4 * lost / place) * heavy,
            false => 0.0,
        };
        weight *= 10f32.powf((s.bow_pressure - 0.5) * 0.7);
        let mut done = false;
        if let Some(t) = &mut d.leaving {
            *t += dt;
            let lift = if bounced { 0.004 } else { s.lift };
            let x = (*t / lift).min(1.0);
            weight *= (1.0 - x) * (1.0 - x);
            done = x >= 1.0;
        }
        let v = d.v;
        let c = &mut self.courses[i];
        let over = n.max(1) as u32 * if c.make().twice { 2 } else { 1 };
        c.speed.go(v, over);
        c.force.go(weight, over);
        let to = self.place(i);
        if (to - place).abs() > 0.01 * place {
            self.hands[i].place = to;
            // A hand does not jump.
            self.courses[i].bow(place + (to - place) * (dt * 20.0).min(1.0));
        }
        if done {
            self.courses[i].lift_bow();
            self.hands[i].draw = None;
            let held = self.hands[i].on || self.hands[i].kept;
            let h = &self.hands[i];
            let stopped = h.m.stroke == Stroke::Staccato || h.m.length == Length::Short;
            if h.m.length != Length::Ring && (!held || stopped) {
                self.stop(i);
            }
        }
    }

    // -- sound --------------------------------------------------------------

    /// What is due now, and then the next `l.len()` samples.
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut shakes = false;
        for c in &mut self.courses {
            if c.awake() {
                c.render([&mut *l, &mut *r]);
                shakes = true;
            }
        }
        if self.lifts.on() {
            self.lifts.run(l, r);
            shakes = true;
        }
        let shakes = self.level.run(shakes, l, r);
        if shakes || self.along.on() {
            let mut bus = [0.0f32; TICK];
            for (b, (l, r)) in bus.iter_mut().zip(l.iter().zip(r.iter())) {
                *b = 0.5 * (l + r);
            }
            self.along.run(shakes.then_some(&bus[..n]), l, r);
        }
        let rubbing = self.rubs.on() | self.cracks.on();
        if self.rubs.on() {
            self.rubs.run(l, r);
        }
        if self.cracks.on() {
            self.cracks.run(l, r);
        }
        let scraping = self.scrape.on();
        if scraping {
            self.scrape.run(l, r);
        }
        let mut heard = shakes || rubbing || scraping || self.along.on();
        if self.s.bow_soft > 0.0 && self.s.tool == Tool::Bow && heard {
            let bowed = self.hands.iter().filter_map(|h| Some((h, h.draw?)));
            let (fast, pitch) = bowed.fold((0.0f32, 0.0f32), |(v, p), (h, d)| {
                (v.max(d.v.abs()), p.max(Course::hertz(h.to) as f32))
            });
            let fast = fast / self.s.bow_speed.max(1e-6);
            let much = self.s.bow_soft;
            self.shade.run(much, fast, pitch, self.rate as f32, l, r);
        }
        if self.s.body.kind > 0 || self.s.body.tilt != 0.0 || self.s.body.mute > 0.0 {
            heard |= match self.among {
                // One of several is one place, and heard from there.
                Some(_) => self.body.run_one(l, r),
                None => self.body.run(l, r),
            };
        }
        self.quiet = if heard {
            0
        } else {
            self.quiet.saturating_add(n as u32)
        };
    }

    /// What the strings that only ring along are, from the settings.
    fn lay_along(&mut self) {
        let s = &self.s;
        let own = s.sympathy > 0.0 && !s.electric;
        let others = s.extra > 0 && s.extra_level > 0.0;
        let open = |pitch: f32, ring: f32, level: f32, pan: f32, buzz: f32, close: f32| {
            let up = (pitch - 60.0) / 12.0;
            let ring = (ring * 2f32.powf(-up * s.ring_key)).clamp(0.05, 60.0);
            // As much as would bring it, in time, to so much of what the
            // partial that shakes it has.
            let lost = 6.9 / (Course::hertz(pitch) as f32 * ring);
            Open {
                pitch: pitch + s.tune + s.stretch * up + tuned(s, pitch),
                ring,
                high: s.highs.min(ring),
                takes: 0.5 * level * lost,
                heard: [1.0 - pan * s.width, 1.0 + pan * s.width],
                buzz,
                gap: close * s.buzz_gap,
                place: s.buzz_place,
            }
        };
        let range = f32::from(s.lowest)..=f32::from(s.highest);
        self.along.set((0..self.along_is).map(|i| match i {
            i if i < OTHERS_FROM => {
                let on = own && s.hands == Hands::Neck && i < s.strings.n;
                let pan = 0.35 * ((i as f32 + 0.5) / s.strings.n as f32 - 0.5);
                let pitch = s.strings.open[i] + s.strings.each[i].off;
                on.then(|| open(pitch, s.ring, s.sympathy, pan, s.buzz, 1.0))
            }
            i if i < KEYS_ALONG => {
                let k = i - OTHERS_FROM;
                let steps = s.extra_scale;
                let up = 12 * (k / steps.len()) + usize::from(steps[k % steps.len()]);
                let to = s.extra_from + up as f32;
                let pan = 0.4 * (k as f32 / s.extra.max(2) as f32 - 0.5);
                let on = others && k < s.extra && to < 110.0;
                // They swing less, and their bridge is as much closer.
                on.then(|| open(to, s.extra_ring, s.extra_level, pan, s.extra_buzz, 0.35))
            }
            i => {
                let p = (i - KEYS_ALONG) as f32;
                let on = own && s.hands == Hands::Keys && range.contains(&p);
                let pan = s.view * 0.8 * ((p - 60.0) / 60.0).clamp(-0.8, 0.8);
                on.then(|| open(p, s.ring, s.sympathy, pan, 0.0, 1.0))
            }
        }));
    }

    /// Which of them may ring: not one that is being played, nor one with a
    /// damper on it.
    ///
    /// A key that is down: struck an octave over a held one, a note leaves 40
    /// dB under itself ringing in the held one's strings when it is let go
    /// (`a_key_held_down_rings_along_with_what_is_struck_over_it`).
    fn free_along(&mut self) {
        let s = &self.s;
        match s.hands {
            Hands::Neck => {
                for i in 0..s.strings.n {
                    self.along.free(i, !self.courses[i].awake());
                }
            }
            Hands::Keys if self.whole() => {
                let up = self.w.pedal || s.release >= 29.0;
                // How loud everything struck is together, if any key is down
                // and its strings are to ring along. (Not under the pedal:
                // every other string of the piano rings along then, and ten
                // more are not heard among them and cost a twentieth more.)
                let all = match s.held_rings && !up && !self.held.is_empty() {
                    true => {
                        let awake = self.courses[KEYS_FROM..].iter().filter(|c| c.awake());
                        awake.map(|c| c.loud).sum::<f32>()
                    }
                    false => 0.0,
                };
                for k in usize::from(s.lowest)..=usize::from(s.highest) {
                    let free = up || k as f32 >= s.undamped;
                    let free = free && !self.courses[KEYS_FROM + k].awake();
                    // A key that is down has no damper on its strings, and
                    // they hear what the other keys do to the bridge: as
                    // much of it as is not their own, or a held note would
                    // be heard twice, and for longer than it lasts. (Below
                    // the strings that are only a few partials: those take
                    // what there is, whoever made it.)
                    let down = all > 0.0
                        && (k as f32) < along::PARTIALS_FROM
                        && self.held.iter().any(|h| usize::from(h.key) == k);
                    if down {
                        let own = &self.courses[KEYS_FROM + k];
                        let own = if own.awake() { own.loud } else { 0.0 };
                        let others = ((all - own) / all).clamp(0.0, 1.0);
                        self.along.more(KEYS_ALONG + k, HELD * others * others);
                    } else {
                        self.along.more(KEYS_ALONG + k, 1.0);
                    }
                    let free = free || down;
                    self.along.free(KEYS_ALONG + k, free);
                }
            }
            _ => {}
        }
        for i in OTHERS_FROM..KEYS_ALONG {
            self.along.free(i, true);
        }
    }

    /// Do this when `at` comes, after what was said before.
    pub fn order(&mut self, at: u64, o: Order) {
        let note = |o: &Order| matches!(o, Order::Press(_));
        // The note before this one is played before it, however late that is.
        let before = self.orders.iter().rev().find(|o| note(&o.1));
        let at = at.max(before.map_or(0, |o| o.0));
        if note(&o) {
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
                if self.chord[0].is_some() {
                    self.begin();
                }
            }
        }
        self.orders.push_back((at, o));
    }

    /// A note that was to begin and has not yet by `at` becomes another.
    /// Whether there was one. What waits here may be long begun by then: a
    /// block is told of all at once.
    pub fn instead(&mut self, key: u8, p: Press, at: u64) -> bool {
        let was = self.orders.iter_mut().rev().find_map(|(t, o)| match o {
            Order::Press(was) if was.key == key && *t > at => Some(was),
            _ => None,
        });
        match was {
            Some(was) => {
                *was = Press {
                    turn: was.turn,
                    others: was.others,
                    beside: was.beside,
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

    /// For those who are made of this one: something begins.
    fn tell_begun(&mut self, late: f32, others: [Turn; MORE]) {
        if self.among.is_none() {
            return;
        }
        let free = self.begun.iter().position(Option::is_none);
        if free.is_none() {
            // More than anybody plays: the first is as good as over.
            self.begun.rotate_left(1);
        }
        self.begun[free.unwrap_or(BEGUN - 1)] = Some(Begun {
            at: self.now,
            late,
            others,
        });
    }

    fn heed(&mut self, o: Order) {
        match o {
            Order::Press(p) => {
                // The same key twice at once is once.
                let same = |c: &Option<Press>| c.is_some_and(|c| c.key == p.key);
                if !self.chord.iter().any(same) {
                    if let Some(free) = self.chord.iter_mut().find(|c| c.is_none()) {
                        *free = Some(p);
                    }
                }
            }
            Order::Lift(key) => {
                // A key that comes up at the moment it went down, as two
                // messages from a keyboard between one block and the next do,
                // was played all the same: it begins, or it would never end. And
                // what goes on from this one does so before it is let go.
                if self.chord.iter().flatten().any(|c| c.key == key || c.from == Some(key)) {
                    self.begin();
                }
                self.lift(key);
            }
            Order::Hear(e) => self.event(&e),
            Order::Pluck(p) => self.plucked(&p),
            Order::Release(string) => self.released(string),
            Order::LeaveOff => self.put_down(),
        }
    }

    /// The strumming hand strikes one string.
    fn plucked(&mut self, p: &Pluck) {
        if let Some(others) = p.first {
            self.tell_begun(p.turn.late, others);
        }
        let i = usize::from(p.string);
        let s = &self.s;
        if s.hands != Hands::Neck || i >= s.strings.n || i < s.strings.drones {
            return;
        }
        let press = Press {
            key: LED,
            pitch: p.pitch,
            velocity: p.velocity,
            m: p.m,
            turn: p.turn,
            ..Press::default()
        };
        let fret = p.pitch - s.strings.open[i];
        if fret > 0.5 {
            self.at = fret;
        }
        if self.muted != (p.m.mute == Mute::Palm) {
            self.muted = !self.muted;
            self.shape_body();
        }
        self.before = self.born;
        self.take(i, &press, p.down);
        (self.went_down, self.went_at) = (p.down, self.now);
        self.strike(i, p.loud, p.down);
    }

    /// And lets go of one, or of every one it has.
    fn released(&mut self, string: u8) {
        for i in 0..self.hands.len().min(FREE) {
            let h = &self.hands[i];
            if h.key == LED && (h.on || h.kept) && (string == 255 || usize::from(string) == i) {
                self.hands[i].on = false;
                self.hands[i].gone = 0.0;
                self.let_go(i);
            }
        }
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On { .. } | NoteEvent::Off { .. } | NoteEvent::Lift { .. } => {}
            NoteEvent::PitchBend { value, .. } => self.w.bend = f32::from(value) / 8192.0,
            NoteEvent::ChannelPressure { value, .. } => {
                self.w.pressure = f32::from(value) / 127.0;
                self.hands_on();
            }
            NoteEvent::Cc {
                controller, value, ..
            } => {
                let v = f32::from(value) / 127.0;
                match controller {
                    1 => {
                        self.w.wheel = v;
                        self.hands_on();
                    }
                    11 => self.w.louder = v,
                    64 => self.pedal_to(v),
                    66 => self.sostenuto(value >= 64),
                    67 => self.w.soft = value >= 64,
                    _ => {}
                }
            }
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                let mut chord = self.chord.iter_mut().flatten();
                if let Some(p) = chord.find(|p| p.key == pitch) {
                    // It is to begin, and begins with it.
                    p.hear(which, value);
                    return;
                }
                let value = match which {
                    NoteExpr::Tuning => value,
                    NoteExpr::Modulation | NoteExpr::Pressure => value.clamp(0.0, 1.0),
                };
                if let Some(h) = self.held.iter_mut().find(|h| h.key == pitch) {
                    // Another may be on its string, and it comes back with it.
                    match which {
                        NoteExpr::Tuning => h.bend = value,
                        NoteExpr::Modulation => h.wheel = value,
                        NoteExpr::Pressure => h.pressure = value,
                    }
                }
                let ours = self.hands.iter().filter(|h| h.key == pitch);
                let Some(began) = ours.max_by_key(|h| h.born).map(|h| h.began) else {
                    return;
                };
                // Every string that the key has: it may play a chord.
                let all = self.hands.iter_mut();
                for h in all.filter(|h| h.key == pitch && h.began == began) {
                    match which {
                        NoteExpr::Tuning => h.bend = value,
                        NoteExpr::Modulation => h.wheel = value,
                        NoteExpr::Pressure => h.pressure = value,
                    }
                }
            }
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Slur { .. } => {}
            NoteEvent::ProgramChange { .. } => {}
        }
    }

    /// The hand that mutes is moved by a controller.
    fn hands_on(&mut self) {
        if self.s.wheel == Does::Mute || self.s.pressure == Does::Mute {
            for i in 0..self.hands.len() {
                if self.hands[i].on && self.courses[i].awake() {
                    self.open(i);
                }
            }
        }
    }

    fn pedal(&mut self, down: bool) {
        self.w.pedal = down;
        if !down {
            for i in 0..self.hands.len() {
                if self.hands[i].kept && !self.hands[i].caught {
                    self.let_go(i);
                }
            }
            if self.held.is_empty() {
                self.drone(false);
            }
        }
    }

    /// The pedal is `v` of the way down. One that is down or up is down from
    /// half way. One that can be anywhere between is up until half way too,
    /// so that nothing that takes a pedal under half for one that is up is ever
    /// wrong, and down from three quarters; between them the felt is still on
    /// the strings, less and less of it, and what is let go of there dies away
    /// later than under a damper and sooner than without one. A string that has not stopped yet when the pedal goes all
    /// the way down again rings on, which is how a chord is carried over a
    /// change of pedal.
    fn pedal_to(&mut self, v: f32) {
        if !self.s.half_pedal {
            return self.pedal(v >= 64.0 / 127.0);
        }
        let (was, had) = (self.w.pedal, self.w.lifted);
        let half = 64.0 / 127.0;
        let (down, lifted) = (v >= 0.75, ((v - half) / (0.75 - half)).clamp(0.0, 1.0));
        let lifted = if v < half { 0.0 } else { lifted.max(0.02) };
        self.w.lifted = lifted;
        if down != was {
            self.pedal(down);
        }
        for i in 0..self.hands.len() {
            let h = self.hands[i];
            if h.on || h.kept || h.key == 255 || h.draw.is_some() || !h.felted {
                continue;
            }
            if !self.courses[i].awake() || self.unfelt(&h) {
                continue;
            }
            match down {
                // Caught before the felt had stopped it.
                true => {
                    (self.hands[i].kept, self.hands[i].felted) = (true, false);
                    self.courses[i].damp(Damp::NONE, 0.03);
                }
                false if lifted != had => {
                    let damp = self.felt(&h);
                    self.courses[i].damp(damp, 0.03);
                }
                false => {}
            }
        }
        if (lifted > 0.0) != (had > 0.0) {
            self.pedal_noise(lifted > 0.0);
        }
    }

    /// Whether there is no damper for what this hand plays.
    fn unfelt(&self, h: &Hand) -> bool {
        h.m.length == Length::Ring || h.to >= self.s.undamped || self.s.release >= 29.0
    }

    /// What the felt does to what this hand played, with the pedal where it
    /// is: all of itself, or only brushing.
    fn felt(&self, h: &Hand) -> Damp {
        let up = (h.to - 60.0) / 12.0;
        let ring = self.s.release * 2f32.powf((-0.5 * up).clamp(-1.0, 1.5));
        // A hundred and fifty times as long by the time it is off.
        let ring = match self.s.half_pedal {
            true => ring * 150f32.powf(self.w.lifted.clamp(0.0, 1.0)),
            false => ring,
        };
        Damp {
            ring,
            high: 0.45 * ring,
        }
    }

    /// The dampers leaving the strings, all of them at once, and falling back.
    fn pedal_noise(&mut self, down: bool) {
        let size = 0.06 * self.s.pedal_noise;
        if size <= 0.0 || self.s.hands != Hands::Keys {
            return;
        }
        let wobble = 1.0 + 0.1 * self.dice.draw();
        match down {
            true => {
                self.lifts
                    .thud(size, 95.0 * wobble, 60.0 * wobble, 2.0, 0.12);
                self.lifts.add(0.05 * size, 250.0, 700.0, 0.5, 0.22);
            }
            false => {
                self.lifts
                    .thud(0.4 * size, 190.0 * wobble, 120.0 * wobble, 1.5, 0.08);
                self.lifts.add(0.04 * size, 600.0, 250.0, 0.6, 0.1);
            }
        }
    }

    /// The middle pedal: the notes that are held when it goes down are kept
    /// until it comes up, whatever the hands and the other pedal do.
    fn sostenuto(&mut self, down: bool) {
        if down == self.w.sostenuto {
            return;
        }
        self.w.sostenuto = down;
        for i in 0..self.hands.len() {
            match down {
                true => self.hands[i].caught = self.hands[i].on && self.s.hands == Hands::Keys,
                false => {
                    let h = &mut self.hands[i];
                    if std::mem::take(&mut h.caught) && h.kept && !self.w.pedal {
                        self.let_go(i);
                    }
                }
            }
        }
        if !down && self.held.is_empty() && !self.w.pedal {
            self.drone(false);
        }
    }

    // -- for whoever is watching --------------------------------------------

    /// What this one, `who` of them, has to say; `most` readings of it.
    pub fn tell(&self, watch: &Watch, who: usize, most: usize) {
        let mut told = 0;
        let mut tell = |r: [f32; TOLD]| {
            // As many as can be seen anyway.
            if told < most {
                watch.tell(&r);
                told += 1;
            }
        };
        let who = who as f32;
        let keys = self.s.hands == Hands::Keys;
        for (i, (c, h)) in self.courses.iter().zip(&self.hands).enumerate() {
            if c.awake() && c.loud > 2e-4 {
                let number = match keys {
                    true => h.to.round().max(0.0) as usize,
                    false => i,
                };
                let bow = h.draw.map_or(0.0, |d| d.v);
                let (n, sounds) = (number as f32, c.sounds());
                tell([1.0, n, h.open, sounds, c.loud, h.place, bow, 0.0, who]);
            }
        }
        for i in 0..self.along_is {
            let Some(p) = self.along.pitch(i) else {
                continue;
            };
            let loud = self.along.loud(i);
            if loud > 1e-3 {
                let number = match i {
                    i if i < OTHERS_FROM => i,
                    i if i < KEYS_ALONG => 128 + i - OTHERS_FROM,
                    i => i - KEYS_ALONG,
                };
                tell([1.0, number as f32, p, p, loud, 0.0, 0.0, 1.0, who]);
            }
        }
    }
}

/// A bow pulls at the bridge and goes on pulling: that moves nothing, and is
/// taken out before anything that would be pushed over by it, or take it for a
/// string to ring along with.
#[derive(Default)]
struct Level {
    keep: f32,
    was: [f32; 2],
    is: [f32; 2],
}

impl Level {
    fn new(rate: f64) -> Self {
        Level {
            keep: 1.0 - (std::f64::consts::TAU * 5.0 / rate) as f32,
            ..Level::default()
        }
    }

    /// Whether there is anything left of it.
    fn run(&mut self, heard: bool, l: &mut [f32], r: &mut [f32]) -> bool {
        if !heard && self.is == [0.0; 2] {
            return false;
        }
        for (side, x) in [l, r].into_iter().enumerate() {
            let (mut was, mut is) = (self.was[side], self.is[side]);
            for x in x {
                is = *x - was + self.keep * is;
                was = *x;
                *x = is;
            }
            self.was[side] = was;
            let least = if heard { 1e-20 } else { 1e-9 };
            self.is[side] = if is.abs() < least { 0.0 } else { is };
        }
        true
    }
}

/// Semitones the string that sounds `open` is tuned away from its note, on
/// something strung as a piano.
fn tuned(s: &Settings, open: f32) -> f32 {
    match s.hands {
        Hands::Neck => 0.0,
        _ => 0.01 * scale::tuned(s.strung, open),
    }
}

/// How many strands a string has going.
fn c_strands(c: &Course) -> usize {
    c.make().strands
}

/// What the unevenness of everybody's hands comes from.
pub(super) const DICE: u32 = 0x1234_5677;

/// How hard a string is plucked for a velocity: over `range` of 40 dB.
fn loudness(velocity: f32, range: f32) -> f32 {
    10f32.powf((velocity.clamp(0.0, 1.0) - 1.0) * 2.0 * range)
}

impl Player {
    pub fn prepare(&mut self, rate: f64) {
        self.rate = rate;
        self.tick = if self.rate < TWICE_BELOW { 32 } else { 64 };
        let first = self.hands.len() == COURSES;
        self.courses = (0..self.hands.len())
            .map(|i| {
                // As low as it will ever be asked for, and no lower, for what
                // it does not use is memory all the same.
                let (lowest, strands) = match i {
                    _ if !first => (19.0, 2),
                    i if i < FREE => (16.0, STRANDS),
                    i => (((i - KEYS_FROM) as f32).max(16.0), STRANDS),
                };
                let seed = self.nth * COURSES as u32 + i as u32 + 1;
                Course::with(self.rate, seed, lowest, strands)
            })
            .collect();
        let lowest: [f32; ALONG] = std::array::from_fn(|i| match i {
            i if i < OTHERS_FROM => 16.0,
            i if i < KEYS_ALONG => 22.0,
            i => ((i - KEYS_ALONG) as f32 - 1.0).max(16.0),
        });
        self.along = Along::new(self.rate, &lowest[..self.along_is]);
        self.hands.fill(Hand::default());
        self.chord = [None; CHORD];
        self.coming.clear();
        self.orders.clear();
        self.held.clear();
        self.w = Wheels::REST;
        // Counting starts again, and nothing went before.
        (self.now, self.went_at, self.pressed) = (0, 0, 0);
        (self.born, self.before) = (0, 0);
        (self.at, self.went_down, self.last) = (3.0, false, 0);
        self.dice = dice(self.nth);
        (self.holding, self.sway) = (Holding::default(), Sway::STILL);
        self.body = Body::new(rate as f32);
        self.shade = Shade::default();
        self.level = Level::new(self.rate);
        self.rubs = Rubs::new(rate as f32);
        self.lifts = Rubs::new(rate as f32);
        self.cracks = Rubs::exact(rate as f32);
        self.scrape = Scrape::new(rate as f32);
        (self.quiet, self.asleep) = (u32::MAX, true);
        (self.bent, self.deep) = (0.0, 0.0);
        self.begun = [None; BEGUN];
    }

    /// Whether a note that shakes only goes up, and how often a second it
    /// usually does.
    pub fn shakes(&self) -> (bool, f32) {
        (self.s.vibrato_up, self.s.vibrato_rate)
    }

    /// The next of it, in place of what is there, and for every sample how many
    /// semitones the note last begun is away from where it is written, and how
    /// deep it shakes. Whether there was anything.
    ///
    /// It begins at `begun`, counted by whoever counts for all of them.
    pub fn play(
        &mut self,
        begun: u64,
        l: &mut [f32],
        r: &mut [f32],
        mut bent: Option<&mut [[f32; 2]]>,
    ) -> bool {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len();
        self.now = begun;
        // Nothing sounds, nothing is to begin: nothing to do.
        let end = begun + n as u64;
        if self.asleep && self.orders.front().is_none_or(|o| o.0 >= end) {
            return false;
        }
        let mut at = 0;
        while at < n {
            while self.orders.front().is_some_and(|o| o.0 <= self.now) {
                if let Some((_, o)) = self.orders.pop_front() {
                    self.heed(o);
                    // From here on and not from where somebody began to count,
                    // so it is the same in blocks of any size.
                    (self.asleep, self.quiet) = (false, 0);
                }
            }
            if self.chord[0].is_some() {
                self.begin();
            }
            while self.coming.first().is_some_and(|c| c.at <= self.now) {
                let c = self.coming.remove(0);
                let h = &self.hands[c.hand];
                if h.born == c.born && (h.on || h.kept) {
                    self.strike(c.hand, c.loud, c.down);
                }
            }
            if self.now.is_multiple_of(self.tick) {
                self.asleep = self.coming.is_empty() && f64::from(self.quiet) > 0.5 * self.rate;
                if !self.asleep {
                    self.move_on(self.tick as usize);
                }
            }
            let until = |at: u64| (at - begun).min(n as u64) as usize;
            let mut to = self.orders.front().map_or(n, |o| until(o.0));
            if let Some(c) = self.coming.first() {
                to = to.min(until(c.at));
            }
            let next = self.tick - self.now % self.tick;
            let to = to.min(at + next as usize).max(at + 1);
            if !self.asleep {
                self.render(&mut l[at..to], &mut r[at..to]);
            }
            if let Some(bent) = &mut bent {
                bent[at..to].fill([self.bent, self.deep]);
            }
            self.now += (to - at) as u64;
            at = to;
        }
        true
    }

    /// Take the hands off everything, now.
    pub fn leave_off(&mut self) {
        while let Some((_, o)) = self.orders.pop_front() {
            if o.stays() {
                self.heed(o);
            }
        }
        self.put_down();
    }

    /// The same when `at` comes, whatever was to be played after it.
    pub fn leave_off_at(&mut self, at: u64) {
        self.orders.retain_mut(|(t, o)| {
            let after = *t > at;
            *t = at.min(*t);
            !after || o.stays()
        });
        match self.asleep && self.orders.is_empty() {
            true => self.put_down(),
            false => self.order(at, Order::LeaveOff),
        }
    }

    fn put_down(&mut self) {
        self.coming.clear();
        self.held.clear();
        self.chord = [None; CHORD];
        self.w = Wheels {
            louder: self.w.louder,
            ..Wheels::REST
        };
        self.along.clear();
        for i in 0..self.courses.len() {
            let c = &mut self.courses[i];
            self.hands[i].on = false;
            self.hands[i].kept = false;
            self.hands[i].caught = false;
            self.hands[i].felted = false;
            self.hands[i].draw = None;
            self.hands[i].drive = 0.0;
            if c.awake() {
                c.lift_bow();
                c.drive(0.0, 0.01);
                // What knocks against a fret, or has a finger resting on a
                // node, keeps what is between that and the bridge out of the
                // reach of anything that stops the string: on one tuned below
                // anything, for seconds.
                c.lift_node();
                c.no_wall();
                c.damp(
                    Damp {
                        ring: 0.08,
                        high: 0.04,
                    },
                    0.01,
                );
            }
        }
    }
}
