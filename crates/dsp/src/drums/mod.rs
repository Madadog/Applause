//! **The drum machine** — every drum General MIDI names, made from scratch.
//!
//! No samples: a kick is a falling sine, a hat is six squares or a spread of
//! ringing modes, a clap is noise let through three times. There are eighteen
//! [`Slot`]s, each holding a drum or a small family of them, and each slot has
//! several *models* — different ways of making that drum, not presets of one.
//!
//! | | |
//! |---|---|
//! | [`parts`] | envelopes, swept oscillators, modes, squares, noise |
//! | [`voice`] | one hit sounding: one of every part, and a short chain |
//! | [`models`] | the recipes: which parts, set how |
//! | [`kits`] | which model each slot plays, and where its knobs are |
//! | [`trims`] | how loud each recipe came out, measured, so they can match |
//! | [`bus`] | what the whole kit goes through: room, drive, glue |
//! | [`struck`] | the other kind of voice: a real object, with hundreds of modes |
//! | [`specs`] | those objects as numbers, and where the numbers are from |
//! | [`acoustic`] | which of them each model is, and what the knobs do to it |
//! | [`mics`] | what makes them one kit: overheads, a room, the snare's buzz |
//! | [`glimpse`] | one hit by itself, for whoever draws it |
//!
//! # Two kinds of drum
//!
//! The first models of every slot are machines: a few parts each, as a drum
//! synthesiser is built, and cheap. The last ones, from "Studio" on, are drums.
//! They cost more and have three knobs the others have not (where it is hit,
//! its size, its other head). A kit may use either anywhere.
//!
//! # Kits and knobs
//!
//! A kit is one parameter, and it never moves another. It names a model for
//! every slot and an offset for every knob; a slot's own knobs rest at neutral
//! and are *added* to it. A slot's model starts at "Kit", meaning whatever the
//! kit says. Choose a model by name and the slot gets that model plain — the
//! same 808 kick in every kit — keeping only the kit's level and place in the
//! picture.
//!
//! # The same thing twice
//!
//! Two hits are never quite alike (the noise is new each time, and Humanise
//! moves the pitch, level and tone a little), but two *renders* are: what
//! varies is drawn from the number of hits since the transport last stopped.
//! Everything a hit does is counted from its own first sample, so the result
//! does not depend on how the host cuts up its blocks either. Timing is never
//! touched: a note sounds on the sample it was written on.
//!
//! # Notes
//!
//! The General MIDI percussion map, notes 35 to 82, by way of
//! [`applause_music::Piece`]. Drums are struck, not held, so a note-off means
//! nothing here. Pieces that are one object in the real world cut each other
//! off ([`choke_group`]): a closed hat ends an open one.

pub mod acoustic;
pub mod bus;
pub mod glimpse;
pub mod kits;
pub mod mics;
pub mod models;
pub mod parts;
pub mod specs;
pub mod struck;
pub mod trims;
pub mod voice;

use applause_music::Piece;
use applause_plugin::{MAX_BLOCK, NoteEvent, NoteExpr, Outs, ParamInfo, Plugin, PluginKind, Watch};
use std::sync::Arc;

use crate::{db2lin, equal_power_pan};
use bus::{Alone, Bus, BusKnobs};
use kits::{kit_at, Cell, Kit, GROUPS, KITS};
use mics::{MicKnobs, Mics};
use models::Knobs;
use parts::Rng;
use struck::Struck;
use voice::{Live, Voice};

/// How many hits can sound at once. A struck piece fades its own last hit, so
/// this is every piece of a busy bar with its tail.
pub const N_VOICES: usize = 40;
/// The same for the [struck](struck) ones. A piece hit again goes on with what
/// was ringing, so this is more than there are pieces in any bar.
pub const N_STRUCK: usize = 24;

pub const SLOTS: usize = 18;

/// One channel of the machine. The order is the order of the parameters, so it
/// is **permanent**: add at the end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Slot {
    Kick,
    Kick2,
    Snare,
    Snare2,
    Rim,
    Clap,
    ClosedHat,
    OpenHat,
    LowTom,
    MidTom,
    HighTom,
    Crash,
    Ride,
    Splash,
    Bells,
    Shakers,
    Hands,
    Latin,
}

/// What a slot is called and what its knobs are.
pub struct SlotInfo {
    pub slot: Slot,
    pub name: &'static str,
    /// "Kit", then the models. A model's number is **permanent**: add at the
    /// end.
    pub models: &'static [&'static str],
    /// What the attack knob is on this drum, and the two that are its own.
    pub snap: &'static str,
    pub x: &'static str,
    pub y: &'static str,
    /// The three that only its struck models have.
    pub strike: &'static str,
    pub size: &'static str,
    pub head: &'static str,
    /// The peak a full-velocity hit is trimmed to.
    peak: f32,
    /// Seconds a hit takes to make way for the next one on the same piece.
    yields: f32,
    /// How much of it the room hears.
    room: f32,
}

macro_rules! slots {
    ($($slot:ident $name:literal $models:ident: $snap:literal $x:literal $y:literal,
       $strike:literal $size:literal $head:literal, $peak:literal $yields:literal $room:literal;)+) => {
        pub static INFO: [SlotInfo; SLOTS] = [$(SlotInfo {
            slot: Slot::$slot, name: $name, models: models::$models,
            snap: $snap, x: $x, y: $y,
            strike: $strike, size: $size, head: $head, peak: $peak, yields: $yields, room: $room,
        },)+];
    };
}

slots! {
    Kick      "Kick"         KICKS:   "click"  "sweep"   "sweep time", "beater" "size" "front head", 0.60 0.006 0.15;
    Kick2     "Kick 2"       KICKS:   "click"  "sweep"   "sweep time", "beater" "size" "front head", 0.56 0.006 0.15;
    Snare     "Snare"        SNARES:  "snap"   "wires"   "wire decay", "position" "size" "lower head", 0.50 0.015 1.0;
    Snare2    "Snare 2"      SNARES:  "snap"   "wires"   "wire decay", "position" "size" "lower head", 0.48 0.015 1.0;
    Rim       "Rim"          RIMS:    "click"  "body"    "", "" "" "", 0.34 0.008 0.8;
    Clap      "Clap"         CLAPS:   "snap"   "spread"  "room", "" "" "", 0.42 0.020 1.0;
    ClosedHat "Closed Hat"   HATS:    "stick"  "metal"   "pedal decay", "open" "size" "", 0.20 0.008 0.3;
    OpenHat   "Open Hat"     HATS:    "stick"  "metal"   "choke", "open" "size" "", 0.22 0.030 0.3;
    LowTom    "Low Tom"      TOMS:    "stick"  "sweep"   "sweep time", "position" "size" "lower head", 0.50 0.020 0.8;
    MidTom    "Mid Tom"      TOMS:    "stick"  "sweep"   "sweep time", "position" "size" "lower head", 0.47 0.020 0.8;
    HighTom   "High Tom"     TOMS:    "stick"  "sweep"   "sweep time", "position" "size" "lower head", 0.44 0.020 0.8;
    Crash     "Crash"        CYMBALS: "stick"  "hiss"    "swell", "" "size" "", 0.32 0.120 0.5;
    Ride      "Ride"         RIDES:   "stick"  "ping"    "bell", "edge" "size" "", 0.22 0.120 0.35;
    Splash    "Splash/China" CYMBALS: "stick"  "hiss"    "swell", "" "size" "", 0.28 0.080 0.5;
    Bells     "Bells"        BELLS:   "stick"  "spread"  "", "" "" "", 0.28 0.015 0.6;
    Shakers   "Shakers"      SHAKERS: "attack" "coarse"  "jingle", "" "" "", 0.18 0.015 0.6;
    Hands     "Hand Drums"   HANDS:   "stick"  "slap"    "bend", "position" "" "", 0.38 0.015 0.8;
    Latin     "Latin"        LATINS:  "stick"  "speed"   "depth", "" "" "", 0.28 0.015 0.7;
}

impl Slot {
    /// Which slot plays a piece.
    pub fn of(piece: Piece) -> Slot {
        use Piece as P;
        match piece {
            P::Kick => Slot::Kick,
            P::KickAlt => Slot::Kick2,
            P::Snare => Slot::Snare,
            P::SnareAlt => Slot::Snare2,
            P::SideStick => Slot::Rim,
            P::Clap => Slot::Clap,
            P::HatClosed | P::HatPedal => Slot::ClosedHat,
            P::HatOpen => Slot::OpenHat,
            P::TomFloorLow | P::TomFloorHigh => Slot::LowTom,
            P::TomLow | P::TomLowMid => Slot::MidTom,
            P::TomHighMid | P::TomHigh => Slot::HighTom,
            P::Crash | P::CrashAlt => Slot::Crash,
            P::Ride | P::RideAlt | P::RideBell => Slot::Ride,
            P::Splash | P::China => Slot::Splash,
            P::Cowbell | P::AgogoHigh | P::AgogoLow | P::TriangleMute | P::TriangleOpen => {
                Slot::Bells
            }
            P::Shaker | P::Maracas | P::Cabasa | P::Tambourine => Slot::Shakers,
            P::BongoHigh
            | P::BongoLow
            | P::CongaMute
            | P::CongaHigh
            | P::CongaLow
            | P::TimbaleHigh
            | P::TimbaleLow => Slot::Hands,
            P::Claves
            | P::WoodblockHigh
            | P::WoodblockLow
            | P::GuiroShort
            | P::GuiroLong
            | P::Vibraslap
            | P::CuicaMute
            | P::CuicaOpen
            | P::WhistleShort
            | P::WhistleLong => Slot::Latin,
        }
    }

    pub fn info(self) -> &'static SlotInfo {
        &INFO[self as usize]
    }

    /// The first note that plays it, and the piece that is.
    pub fn note(self) -> (u8, Piece) {
        let mut all = (35..=82).filter_map(|n| Some((n, Piece::from_gm(n)?)));
        let found = all.find(|(_, p)| Slot::of(*p) == self);
        found.expect("every slot has a note")
    }
}

/// The pieces that cut each other off, as General MIDI's exclusive classes:
/// they are one object, and it can only be doing one thing.
pub fn choke_group(piece: Piece) -> Option<u8> {
    use Piece as P;
    match piece {
        P::HatClosed | P::HatPedal | P::HatOpen => Some(1),
        P::WhistleShort | P::WhistleLong => Some(2),
        P::GuiroShort | P::GuiroLong => Some(3),
        P::CuicaMute | P::CuicaOpen => Some(4),
        P::TriangleMute | P::TriangleOpen => Some(5),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

/// Parameter ids. **Stable** — a saved project stores them, so never renumber.
///
/// Sixteen to a block: the master's is the first, and slot `n`'s is the one
/// after `n` more. What is unused in a block is room to grow.
pub mod param {
    /// A kit's [`id`](super::kits::Kit::id): sparse, sixteen to a group.
    pub const KIT: u32 = 0;
    /// dB.
    pub const VOLUME: u32 = 1;
    /// Semitones, for every drum at once.
    pub const TUNE: u32 = 2;
    /// Percent of every decay.
    pub const DECAY: u32 = 3;
    /// These four are percent, added to the kit's own.
    pub const DRIVE: u32 = 4;
    pub const GLUE: u32 = 5;
    pub const ROOM: u32 = 6;
    pub const ROOM_SIZE: u32 = 7;
    /// Percent: how much of a hit's strength is heard.
    pub const VELOCITY: u32 = 8;
    /// Percent: how unlike each other two hits are.
    pub const HUMANISE: u32 = 9;
    /// Percent, added to the kit's own: how much the microphones over the kit
    /// hear, and how much the snare buzzes along.
    pub const OVERHEADS: u32 = 10;
    pub const BUZZ: u32 = 11;

    /// A block's size.
    pub const BLOCK: u32 = 16;

    /// The id of knob `knob` (one of the constants below) on a slot.
    pub const fn of(slot: super::Slot, knob: u32) -> u32 {
        (slot as u32 + 1) * BLOCK + knob
    }

    /// 0 is the kit's; then the slot's models in order.
    pub const MODEL: u32 = 0;
    /// dB. The bottom of its travel is off.
    pub const LEVEL: u32 = 1;
    /// `-100..100`, added to where the kit puts it.
    pub const PAN: u32 = 2;
    /// Semitones.
    pub const SLOT_TUNE: u32 = 3;
    /// Percent of the kit's.
    pub const SLOT_DECAY: u32 = 4;
    /// The rest are `-100..100`, added to the kit's.
    pub const TONE: u32 = 5;
    pub const SNAP: u32 = 6;
    pub const SLOT_DRIVE: u32 = 7;
    pub const X: u32 = 8;
    pub const Y: u32 = 9;
    /// These three are a struck drum's: where it is hit, how big it is, and
    /// its other head.
    pub const STRIKE: u32 = 10;
    pub const SIZE: u32 = 11;
    pub const HEAD: u32 = 12;
    /// How many knobs a slot has.
    pub const KNOBS: u32 = 13;
    /// And two switches: not heard, and only those that have this one heard.
    pub const MUTE: u32 = 13;
    pub const SOLO: u32 = 14;
}

/// A slot's level knob at the bottom: silence, not very quiet.
const OFF_DB: f32 = -48.0;
/// The decay knobs' reach either way, in percent: a fifth to five times.
const DECAY_RANGE: (f32, f32) = (20.0, 500.0);

/// The range and resting value of one slot knob.
fn slot_range(info: &SlotInfo, knob: u32) -> (f32, f32, f32) {
    match knob {
        param::MODEL => (0.0, (info.models.len() - 1) as f32, 0.0),
        param::LEVEL => (OFF_DB, 12.0, 0.0),
        param::SLOT_TUNE => (-24.0, 24.0, 0.0),
        param::SLOT_DECAY => (DECAY_RANGE.0, DECAY_RANGE.1, 100.0),
        _ => (-100.0, 100.0, 0.0),
    }
}

fn master_range(knob: u32) -> (f32, f32, f32) {
    match knob {
        param::KIT => (0.0, KITS[KITS.len() - 1].id as f32, 0.0),
        param::VOLUME => (-48.0, 12.0, 0.0),
        param::TUNE => (-12.0, 12.0, 0.0),
        param::DECAY => (DECAY_RANGE.0, DECAY_RANGE.1, 100.0),
        param::VELOCITY => (0.0, 100.0, 75.0),
        param::HUMANISE => (0.0, 100.0, 20.0),
        _ => (-100.0, 100.0, 0.0),
    }
}

const MASTER_KNOBS: u32 = 12;

// ---------------------------------------------------------------------------

/// The model a slot plays with the kit and its own model knob here, and where
/// the kit has its other knobs.
pub fn in_force(kit: f32, model: f32, slot: Slot) -> Cell {
    let kit = kit_at(kit).cells[slot as usize];
    match model as u8 {
        0 => kit,
        model => Cell {
            model,
            tune: 0.0,
            decay: 1.0,
            tone: 0.0,
            snap: 0.0,
            drive: 0.0,
            x: 0.0,
            y: 0.0,
            strike: 0.0,
            size: 0.0,
            level: kit.level,
            pan: kit.pan,
        },
    }
}

pub struct DrumMachine {
    sr: f32,
    master: [f32; param::BLOCK as usize],
    slots: [[f32; param::BLOCK as usize]; SLOTS],
    /// Each slot's level and pan knobs as the voices want them, worked out
    /// when they move.
    live: [(f32, f32); SLOTS],
    voices: Vec<Voice>,
    struck: Vec<Struck>,
    mics: Mics,
    /// One struck drum at a time, on its way to the microphones.
    alone: Vec<f32>,
    /// Hits since the transport last stopped: what each hit's noise and its
    /// humanising are drawn from.
    hits: u32,
    bend: f32,
    bus: Bus,
    /// For each drum that is heard by itself.
    outs: [Alone; SLOTS],
    /// What the room hears, gathered over a block.
    room: Vec<f32>,
    /// The last sample of a voice cut off to make way, letting go.
    orphan: [f32; 2],
    /// How loud each slot is, once a block: see [`Plugin::watch`].
    watch: Arc<Watch>,
}

impl DrumMachine {
    pub fn new() -> Self {
        let mut d = Self {
            sr: 48_000.0,
            master: [0.0; 16],
            slots: [[0.0; 16]; SLOTS],
            live: [(1.0, 0.0); SLOTS],
            voices: vec![Voice::OFF; N_VOICES],
            struck: vec![Struck::OFF; N_STRUCK],
            mics: Mics::new(48_000.0, MAX_BLOCK),
            alone: vec![0.0; MAX_BLOCK],
            hits: 0,
            bend: 1.0,
            bus: Bus::new(48_000.0),
            outs: [Alone::default(); SLOTS],
            room: vec![0.0; MAX_BLOCK],
            orphan: [0.0; 2],
            watch: Watch::new(SLOTS),
        };
        for k in 0..MASTER_KNOBS {
            d.master[k as usize] = master_range(k).2;
        }
        for (info, knobs) in INFO.iter().zip(&mut d.slots) {
            for k in 0..param::KNOBS {
                knobs[k as usize] = slot_range(info, k).2;
            }
        }
        d
    }

    /// What every slot's level, pan and switches make of it.
    fn balance(&mut self) {
        let on = |knobs: &[f32; 16], k: u32| knobs[k as usize] >= 0.5;
        let alone = self.slots.iter().any(|k| on(k, param::SOLO));
        for (live, knobs) in self.live.iter_mut().zip(&self.slots) {
            let level = knobs[param::LEVEL as usize];
            let heard = !on(knobs, param::MUTE) && (!alone || on(knobs, param::SOLO));
            *live = (
                match heard && level > OFF_DB {
                    true => db2lin(level),
                    false => 0.0,
                },
                knobs[param::PAN as usize] / 100.0,
            );
        }
    }

    /// Whether any drum is, its room aside.
    fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.active) || self.struck.iter().any(|v| v.active)
    }

    /// How loud each slot is now, a full hit being one.
    fn tell(&self) {
        let mut say = [0.0f32; SLOTS];
        let machines = self.voices.iter().filter(|v| v.active);
        let machines = machines.map(|v| (v.slot, v.loudness()));
        let struck = self.struck.iter().filter(|v| v.active);
        let struck = struck.map(|v| (v.slot, v.loudness()));
        for (slot, loud) in machines.chain(struck) {
            let slot = slot as usize;
            let loud = loud * self.live[slot].0 / INFO[slot].peak;
            // Nothing, under 60 dB: a tail nobody sees is no reason to draw.
            if loud > 1e-3 {
                say[slot] = say[slot].max(loud);
            }
        }
        self.watch.tell(&say);
    }

    fn kit(&self) -> &'static Kit {
        kit_at(self.master[param::KIT as usize])
    }

    fn cell(&self, slot: Slot) -> Cell {
        let model = self.slots[slot as usize][param::MODEL as usize];
        in_force(self.master[param::KIT as usize], model, slot)
    }

    fn hit(&mut self, note: u8, velocity: f32) {
        let Some(piece) = Piece::from_gm(note) else {
            return;
        };
        let slot = Slot::of(piece);
        let info = slot.info();
        self.make_way(piece, note, info);

        let cell = self.cell(slot);
        if cell.model > acoustic::machines(slot) {
            return self.strike(piece, note, velocity, cell);
        }
        let knob = |k: u32| self.slots[slot as usize][k as usize];
        let percent = |k: u32| knob(k) / 100.0;
        self.hits = self.hits.wrapping_add(1);
        let mut rng = Rng::new(self.hits.wrapping_mul(0x9e37).wrapping_add(note as u32));
        let human = self.master[param::HUMANISE as usize] / 100.0;
        let mut about = |most: f32| rng.white() * most * human;

        let velocity = velocity.clamp(0.0, 1.0);
        let heard = self.master[param::VELOCITY as usize] / 100.0;
        let knobs = Knobs {
            tune: cell.tune
                + knob(param::SLOT_TUNE)
                + self.master[param::TUNE as usize]
                + about(0.35),
            decay: cell.decay
                * percent(param::SLOT_DECAY)
                * (self.master[param::DECAY as usize] / 100.0)
                * (1.0 + about(0.12)),
            tone: cell.tone + percent(param::TONE) + about(0.15),
            snap: cell.snap + percent(param::SNAP) + about(0.25),
            drive: cell.drive + percent(param::SLOT_DRIVE),
            x: cell.x + percent(param::X),
            y: cell.y + percent(param::Y),
            strike: 0.0,
            size: 0.0,
            head: 0.0,
            velocity: 1.0 - heard * (1.0 - velocity),
        };
        let wobble = about(2.0);
        let seed = rng.draw();

        let mut v = Voice::OFF;
        v.active = true;
        v.sr = self.sr;
        v.slot = slot as u8;
        v.note = note;
        v.born = self.hits;
        models::build(&mut v, piece, slot, cell.model, knobs, seed);
        if let Some((hz, bits)) = self.kit().crush {
            v.crush_if_clean(hz, bits);
        }
        v.level *= info.peak * db2lin(cell.level + wobble) * velocity.powf(2.4 * heard);
        v.pan = cell.pan;
        v.room = info.room;
        let at = self.free_voice();
        self.voices[at] = v;
    }

    /// The same for a drum that is struck. What varies is not what varies in a
    /// machine: a drum keeps its pitch, and the stick does not fall twice on one
    /// spot.
    fn strike(&mut self, piece: Piece, note: u8, velocity: f32, cell: Cell) {
        let slot = Slot::of(piece);
        let info = slot.info();
        let percent = |k: u32| self.slots[slot as usize][k as usize] / 100.0;
        let master = |k: u32| self.master[k as usize] / 100.0;
        self.hits = self.hits.wrapping_add(1);
        let mut rng = Rng::new(self.hits.wrapping_mul(0x9e37).wrapping_add(note as u32));
        let human = master(param::HUMANISE);
        let mut about = |most: f32| rng.white() * most * human;

        let velocity = velocity.clamp(0.0, 1.0);
        let heard = master(param::VELOCITY);
        let knobs = Knobs {
            tune: cell.tune
                + self.slots[slot as usize][param::SLOT_TUNE as usize]
                + self.master[param::TUNE as usize],
            decay: cell.decay * percent(param::SLOT_DECAY) * master(param::DECAY),
            tone: cell.tone + percent(param::TONE) + about(0.12),
            snap: cell.snap + percent(param::SNAP) + about(0.4),
            drive: cell.drive + percent(param::SLOT_DRIVE),
            x: cell.x + percent(param::X),
            y: cell.y + percent(param::Y),
            strike: cell.strike + percent(param::STRIKE),
            size: cell.size + percent(param::SIZE),
            head: percent(param::HEAD),
            velocity: 1.0 - heard * (1.0 - velocity),
        };
        let nearer = about(0.25);
        let wobble = about(2.0);
        let seed = rng.draw();
        let Some((mut spec, touch)) = acoustic::build(piece, slot, cell.model, &knobs) else {
            return;
        };
        spec.strike = (spec.strike + nearer * 0.5).clamp(0.0, 0.95);

        let at = self.free_struck();
        let (before, rest) = self.struck.split_at_mut(at);
        let (v, after) = rest.split_first_mut().expect("a free one");
        v.strike(&spec, &touch, self.sr, seed);
        (v.slot, v.note, v.born) = (slot as u8, note, self.hits);
        let trim = db2lin(trims::db(note, cell.model));
        let drive = knobs.drive.clamp(0.0, 1.0);
        v.distort(drive, trim);
        v.level =
            info.peak * db2lin(cell.level + wobble - 6.0 * drive) * velocity.powf(2.4 * heard);
        v.pan = cell.pan;
        for old in before.iter_mut().chain(after) {
            if old.active && old.note == note && !old.fading() && !v.take_over(old) {
                old.choke(info.yields);
            }
        }
    }

    fn free_struck(&mut self) -> usize {
        if let Some(i) = self.struck.iter().position(|v| !v.active) {
            return i;
        }
        let quietest = (0..self.struck.len())
            .min_by(|&a, &b| {
                let of = |i: usize| self.struck[i].loudness();
                of(a).total_cmp(&of(b))
            })
            .unwrap_or(0);
        let last = self.struck[quietest].last_out();
        self.orphan[0] += last[0];
        self.orphan[1] += last[1];
        quietest
    }

    /// Fade what this hit replaces: its own last hit, and anything it chokes.
    fn make_way(&mut self, piece: Piece, note: u8, info: &SlotInfo) {
        let group = choke_group(piece);
        // The open hat's own knob: 5 ms to a quarter of a second.
        let hat = self.cell(Slot::OpenHat).y
            + self.slots[Slot::OpenHat as usize][param::Y as usize] / 100.0;
        let hat = 0.022 * 11f32.powf(hat.clamp(-1.0, 1.0) * if hat < 0.0 { 0.62 } else { 1.0 });
        for v in self.voices.iter_mut().filter(|v| v.active) {
            if v.note == note {
                v.choke(info.yields);
            } else if group.is_some() && Piece::from_gm(v.note).and_then(choke_group) == group {
                v.choke(if group == Some(1) { hat } else { 0.012 });
            }
        }
        // A struck piece deals with its own last hit, by going on from it.
        for v in self
            .struck
            .iter_mut()
            .filter(|v| v.active && v.note != note)
        {
            if group.is_some() && Piece::from_gm(v.note).and_then(choke_group) == group {
                v.choke(if group == Some(1) { hat } else { 0.012 });
            }
        }
    }

    /// Somewhere to put a hit: an empty voice, or failing that the quietest.
    fn free_voice(&mut self) -> usize {
        if let Some(i) = self.voices.iter().position(|v| !v.active) {
            return i;
        }
        let quietest = (0..self.voices.len())
            .min_by(|&a, &b| {
                let of = |i: usize| self.voices[i].loudness();
                of(a).total_cmp(&of(b))
            })
            .unwrap_or(0);
        let last = self.voices[quietest].last_out();
        self.orphan[0] += last[0];
        self.orphan[1] += last[1];
        quietest
    }

    fn event(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } if velocity > 0.0 => self.hit(pitch, velocity),
            // Two semitones either way, as the other instruments.
            NoteEvent::PitchBend { value, .. } => {
                self.bend = 2f32.powf(value as f32 / 8192.0 * 2.0 / 12.0)
            }
            NoteEvent::Cc {
                controller: 120 | 123,
                ..
            } => self.silence(),
            NoteEvent::Expression {
                pitch,
                which: NoteExpr::Tuning,
                value,
                ..
            } => {
                let sounding = self.voices.iter_mut();
                let ours = sounding.filter(|v| v.active && !v.fading() && v.note == pitch);
                if let Some(v) = ours.max_by_key(|v| v.born) {
                    v.tuning = 2f32.powf(value / 12.0);
                }
                let struck = self.struck.iter_mut();
                let ours = struck.filter(|v| v.active && !v.fading() && v.note == pitch);
                if let Some(v) = ours.max_by_key(|v| v.born) {
                    v.tuning = 2f32.powf(value / 12.0);
                }
            }
            // A drum is struck, not held, and the kit is the document's.
            _ => {}
        }
    }

    fn silence(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.choke(0.06);
        }
        for v in self.struck.iter_mut().filter(|v| v.active) {
            v.choke(0.06);
        }
    }

    /// Add the voices to `l`/`r`, which begin `from` samples into the block.
    /// Those with an output of their own go there instead, which begins `start` samples
    /// before.
    fn sound(
        &mut self,
        [l, r]: [&mut [f32]; 2],
        room: &mut [f32],
        from: usize,
        (outs, start): (&mut Outs<'_>, usize),
    ) {
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let (gain, pan) = self.live[v.slot as usize];
            let live = Live {
                gain,
                pan,
                bend: self.bend,
            };
            v.add(outs.or(v.slot.into(), start + from, [l, r]), room, live);
        }
        // In a kit without microphones a struck drum goes to the booth, as the
        // others do, and to the overheads only if they are turned up.
        let booth = self.kit().mics.is_none();
        let over = !booth || self.master[param::OVERHEADS as usize] > 0.0;
        for v in self.struck.iter_mut().filter(|v| v.active) {
            let (gain, pan) = self.live[v.slot as usize];
            let live = Live {
                gain,
                pan,
                bend: self.bend,
            };
            let alone = &mut self.alone[..l.len()];
            alone.fill(0.0);
            v.add(outs.or(v.slot.into(), start + from, [l, r]), alone, live);
            let slot = INFO[v.slot as usize].slot;
            if over {
                self.mics.hear(slot, alone, from);
            }
            if booth {
                let much = slot.info().room * std::f32::consts::SQRT_2;
                room.iter_mut()
                    .zip(&*alone)
                    .for_each(|(o, x)| *o += x * much);
            }
        }
        if self.orphan != [0.0; 2] {
            let k = parts::relax(0.0007, self.sr);
            for i in 0..l.len() {
                self.orphan = self.orphan.map(|x| x * k);
                l[i] += self.orphan[0];
                r[i] += self.orphan[1];
            }
            if self.orphan.iter().all(|x| x.abs() < 1e-6) {
                self.orphan = [0.0; 2];
            }
        }
    }
}

impl Default for DrumMachine {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for DrumMachine {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "Drum Machine"
    }
    fn prepare(&mut self, sample_rate: f32, max_block: usize) {
        self.sr = sample_rate.max(1.0);
        self.voices.fill(Voice::OFF);
        self.struck.fill(Struck::OFF);
        self.hits = 0;
        self.bend = 1.0;
        self.orphan = [0.0; 2];
        self.bus = Bus::new(self.sr);
        self.outs = [Alone::default(); SLOTS];
        self.room = vec![0.0; max_block.max(MAX_BLOCK)];
        self.alone = vec![0.0; max_block.max(MAX_BLOCK)];
        self.mics = Mics::new(self.sr, max_block.max(MAX_BLOCK));
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }

    /// A drum by itself is what is near it, as loud as the kit is: what the whole kit
    /// goes through (the room, the overheads, the drive and the glue) stays with the rest.
    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        l.fill(0.0);
        r.fill(0.0);
        let mut room = std::mem::take(&mut self.room);
        let most = room.len().max(1);
        let mut events = notes.iter().peekable();
        let mut start = 0;
        while start < l.len() {
            let end = (start + most).min(l.len());
            let room = &mut room[..end - start];
            room.fill(0.0);
            let mut at = start;
            while at < end {
                while let Some(e) = events.next_if(|e| e.frame() as usize <= at) {
                    self.event(e);
                }
                let next = events.peek().map_or(end, |e| (e.frame() as usize).min(end));
                let (from, to) = (at - start, next - start);
                let sides = [&mut l[at..next], &mut r[at..next]];
                self.sound(sides, &mut room[from..to], from, (&mut *outs, start));
                at = next;
            }
            let kit = self.kit();
            let percent = |k: u32| self.master[k as usize] / 100.0;
            if kit.mics.is_some() {
                // The machines in it are heard from where a clap would be.
                if room.iter().any(|x| *x != 0.0) {
                    self.mics.hear(Slot::Clap, room, 0);
                    room.fill(0.0);
                }
            }
            let (over, squash, buzz) = kit.mics.unwrap_or_default();
            let own = kit.mics.is_some() as u8 as f32;
            self.mics.run(
                &mut l[start..end],
                &mut r[start..end],
                MicKnobs {
                    over: (over + percent(param::OVERHEADS)).clamp(0.0, 1.5),
                    room: (kit.room + percent(param::ROOM)).clamp(0.0, 1.0) * own,
                    secs: kit.room_secs * 5f32.powf(percent(param::ROOM_SIZE)),
                    squash,
                    buzz: (buzz + percent(param::BUZZ)).clamp(0.0, 1.5),
                },
            );
            let knobs = BusKnobs {
                volume: db2lin(self.master[param::VOLUME as usize]),
                drive: (kit.drive + percent(param::DRIVE)).clamp(0.0, 1.0),
                glue: (kit.glue + percent(param::GLUE)).clamp(0.0, 1.0),
                room: (kit.room + percent(param::ROOM)).clamp(0.0, 1.0) * (1.0 - own),
                room_secs: kit.room_secs * 5f32.powf(percent(param::ROOM_SIZE)),
                gated: kit.gated,
            };
            let sounding = self.sounding() || self.mics.awake() || self.orphan != [0.0; 2];
            self.bus.run(
                &mut l[start..end],
                &mut r[start..end],
                room,
                knobs,
                sounding,
            );
            start = end;
        }
        self.room = room;
        let volume = db2lin(self.master[param::VOLUME as usize]);
        for k in 0..outs.ids().len() {
            let drum = usize::from(outs.ids()[k]).min(SLOTS - 1);
            let sides = outs.at(k).map(|x| &mut x[..l.len()]);
            self.outs[drum].run(sides, volume, self.sr);
        }
        if self.watch.on() {
            self.tell();
        }
    }

    fn has_outs(&self) -> bool {
        true
    }

    fn watch(&self) -> Option<Arc<Watch>> {
        Some(Arc::clone(&self.watch))
    }

    fn params(&self) -> Vec<ParamInfo> {
        let mut out = Vec::with_capacity((MASTER_KNOBS + SLOTS as u32 * param::KNOBS) as usize);
        // What only the struck drums have is listed after everything else and
        // under headings of its own, rather than beside each drum, where it
        // would do nothing in most kits and push half the drums off the screen.
        let mut last: [Vec<ParamInfo>; 5] = Default::default();
        for k in 0..MASTER_KNOBS {
            let (min, max, rest) = master_range(k);
            let name = [
                "kit",
                "volume",
                "tune",
                "decay",
                "drive",
                "glue",
                "room",
                "room size",
                "velocity",
                "humanise",
                "overheads",
                "snare buzz",
            ][k as usize];
            let mut info = ParamInfo::new(k, name, min, max, self.master[k as usize])
                .with_default(rest)
                .in_section("Master");
            if k == param::KIT {
                info = info.step().named(
                    KITS.iter()
                        .map(|k| (k.id as f32, k.name.to_string()))
                        .collect(),
                );
                info = info.grouped(
                    GROUPS
                        .iter()
                        .map(|(from, name)| (*from as f32, name.to_string()))
                        .collect(),
                );
            }
            if k == param::DECAY {
                info = info.log();
            }
            if k >= param::OVERHEADS {
                last[0].push(info.in_section("Microphones"));
                continue;
            }
            out.push(info);
        }
        for (info, knobs) in INFO.iter().zip(&self.slots) {
            for k in 0..param::KNOBS {
                let what = match k {
                    param::MODEL => "model",
                    param::LEVEL => "level",
                    param::PAN => "pan",
                    param::SLOT_TUNE => "tune",
                    param::SLOT_DECAY => "decay",
                    param::TONE => "tone",
                    param::SNAP => info.snap,
                    param::SLOT_DRIVE => "drive",
                    param::X => info.x,
                    param::Y => info.y,
                    param::STRIKE => info.strike,
                    param::SIZE => info.size,
                    _ => info.head,
                };
                // Not every drum has all of them.
                if what.is_empty() {
                    continue;
                }
                let (min, max, rest) = slot_range(info, k);
                let id = param::of(info.slot, k);
                // Named in full, because an automation lane shows the name
                // with no heading over it.
                let name = format!("{} {what}", info.name);
                let value = knobs[k as usize];
                let mut p = match k {
                    param::MODEL => ParamInfo::choice(id, name, info.models, value),
                    param::SLOT_DECAY => ParamInfo::new(id, name, min, max, value).log(),
                    _ => ParamInfo::new(id, name, min, max, value),
                };
                p = p.with_default(rest);
                match k.checked_sub(param::STRIKE) {
                    None => out.push(p.in_section(info.name)),
                    Some(i) => {
                        let heading = ["Struck: where", "Struck: size", "Struck: other head"];
                        last[1 + i as usize].push(p.in_section(heading[i as usize]));
                    }
                }
            }
            for (k, what) in [(param::MUTE, "mute"), (param::SOLO, "solo")] {
                let name = format!("{} {what}", info.name);
                let id = param::of(info.slot, k);
                let p = ParamInfo::choice(id, name, &["Off", "On"], knobs[k as usize]);
                last[4].push(p.with_default(0.0).in_section("Mute and solo"));
            }
        }
        out.extend(last.into_iter().flatten());
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        let (block, knob) = (id / param::BLOCK, id % param::BLOCK);
        if block == 0 {
            if knob < MASTER_KNOBS {
                let (min, max, _) = master_range(knob);
                self.master[knob as usize] = value.clamp(min, max);
            }
            return;
        }
        let slot = block as usize - 1;
        if slot >= SLOTS || knob > param::SOLO {
            return;
        }
        if knob >= param::KNOBS {
            self.slots[slot][knob as usize] = value.clamp(0.0, 1.0).round();
            return self.balance();
        }
        let (min, max, _) = slot_range(&INFO[slot], knob);
        let value = value.clamp(min, max);
        let knobs = &mut self.slots[slot];
        knobs[knob as usize] = if knob == param::MODEL {
            value.round()
        } else {
            value
        };
        if matches!(knob, param::LEVEL | param::PAN) {
            self.balance();
        }
    }

    fn all_notes_off(&mut self) {
        self.silence();
        self.hits = 0;
    }
}

/// Left and right gains for a place in the picture.
fn place(pan: f32) -> [f32; 2] {
    let (l, r) = equal_power_pan(pan.clamp(-1.0, 1.0));
    [l, r]
}

#[cfg(test)]
mod tests;
