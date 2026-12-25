//! **The kits.** A kit is a [`Cell`] per slot — a model, and where that model's
//! knobs are set — plus the bus and the room it is played in.
//!
//! The knobs in a cell are the same knobs the user has, in the same units, and
//! the two are added up when a drum is hit. So a kit never writes to a
//! parameter: changing it leaves every knob where it was, undo and automation
//! of the kit are undo and automation of one number, and a patch saved with a
//! kit and three moved knobs is four numbers.

use super::models::*;
use super::Slot::{self, *};
use super::SLOTS;

/// One drum of one kit.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// 1-based, into the slot's model list.
    pub model: u8,
    pub tune: f32,
    /// A factor.
    pub decay: f32,
    pub tone: f32,
    pub snap: f32,
    pub drive: f32,
    pub x: f32,
    pub y: f32,
    pub strike: f32,
    pub size: f32,
    /// dB.
    pub level: f32,
    /// `-1..=1`.
    pub pan: f32,
}

/// Model `name` from `list`, with its knobs at rest. Looked up while this file
/// compiles: a name that is not in the list is a build error, not a wrong drum.
const fn c(list: &[&str], name: &str) -> Cell {
    let mut i = 1;
    while !same(list[i], name) {
        i += 1;
    }
    Cell {
        model: i as u8,
        tune: 0.0,
        decay: 1.0,
        tone: 0.0,
        snap: 0.0,
        drive: 0.0,
        x: 0.0,
        y: 0.0,
        strike: 0.0,
        size: 0.0,
        level: 0.0,
        pan: 0.0,
    }
}

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

macro_rules! knobs {
    ($($knob:ident)+) => { $(const fn $knob(mut self, v: f32) -> Cell { self.$knob = v; self })+ };
}
impl Cell {
    knobs!(tune decay tone snap drive x y strike size level pan);
}

const fn kick(name: &str) -> Cell {
    c(KICKS, name)
}
const fn snare(name: &str) -> Cell {
    c(SNARES, name)
}
const fn rim(name: &str) -> Cell {
    c(RIMS, name)
}
const fn clap(name: &str) -> Cell {
    c(CLAPS, name)
}
const fn hat(name: &str) -> Cell {
    c(HATS, name)
}
const fn tom(name: &str) -> Cell {
    c(TOMS, name)
}
const fn cym(name: &str) -> Cell {
    c(CYMBALS, name)
}
const fn ride(name: &str) -> Cell {
    c(RIDES, name)
}
const fn bell(name: &str) -> Cell {
    c(BELLS, name)
}
const fn shake(name: &str) -> Cell {
    c(SHAKERS, name)
}
const fn hand(name: &str) -> Cell {
    c(HANDS, name)
}
const fn latin(name: &str) -> Cell {
    c(LATINS, name)
}

#[derive(Clone, Copy, Debug)]
pub struct Kit {
    /// What the parameter stores. **Stable**; a kit's group is `id / 16`.
    pub id: u32,
    pub name: &'static str,
    pub cells: [Cell; SLOTS],
    /// `0..=1` each, and the master knobs of the same names are added.
    pub drive: f32,
    pub glue: f32,
    pub room: f32,
    /// Seconds for the room to fall 60 dB.
    pub room_secs: f32,
    /// Whether the room is cut off a moment after each hit.
    pub gated: bool,
    /// A sample rate and a bit depth everything is played back at.
    pub crush: Option<(f32, f32)>,
    /// Heard through overheads and a room of its own, rather than the booth of
    /// [`super::bus`]: how much of the overheads, how hard the room is leaned
    /// on, and how much the snare buzzes when something else is hit.
    pub mics: Option<(f32, f32, f32)>,
}

impl Kit {
    const fn new(id: u32, name: &'static str, cells: [Cell; SLOTS]) -> Kit {
        Kit {
            id,
            name,
            cells,
            drive: 0.0,
            glue: 0.0,
            room: 0.0,
            room_secs: 0.5,
            gated: false,
            crush: None,
            mics: None,
        }
    }
    /// The same kit under another name, to change some drums of.
    const fn based_on(mut self, id: u32, name: &'static str) -> Kit {
        self.id = id;
        self.name = name;
        self
    }
    const fn with(mut self, slot: Slot, cell: Cell) -> Kit {
        self.cells[slot as usize] = cell;
        self
    }
    /// All three toms at once: the same drum, spread across the picture.
    const fn toms(self, cell: Cell, spread: f32) -> Kit {
        self.with(LowTom, cell.pan(-spread))
            .with(MidTom, cell)
            .with(HighTom, cell.pan(spread))
    }
    const fn bus(mut self, drive: f32, glue: f32) -> Kit {
        self.drive = drive;
        self.glue = glue;
        self
    }
    const fn room(mut self, amount: f32, secs: f32) -> Kit {
        self.room = amount;
        self.room_secs = secs;
        self
    }
    const fn mics(mut self, over: f32, squash: f32, buzz: f32) -> Kit {
        self.mics = Some((over, squash, buzz));
        self
    }
    const fn gated(mut self) -> Kit {
        self.gated = true;
        self
    }
    const fn crush(mut self, hz: f32, bits: f32) -> Kit {
        self.crush = Some((hz, bits));
        self
    }
}

/// The headings of the picker, and the first id under each. Sixteen to a
/// heading at most; the first acoustic kits came before there were struck drums
/// ([`super::struck`]) and stay for the projects that use them.
pub const GROUPS: &[(u32, &str)] = &[
    (0, "Machines"),
    (16, "Simple Acoustic"),
    (20, "Acoustic"),
    (32, "Electronic"),
    (48, "Digital"),
];

const K808: Kit = Kit::new(
    0,
    "808",
    [
        kick("808"),
        kick("808").tune(2.0).decay(0.4).snap(0.4),
        snare("808"),
        snare("808").tune(3.0).x(0.5).tone(0.3),
        rim("808"),
        clap("808"),
        hat("808"),
        hat("808"),
        tom("808").pan(-0.2),
        tom("808"),
        tom("808").pan(0.2),
        cym("808"),
        ride("808"),
        cym("808"),
        bell("808"),
        shake("808"),
        hand("808"),
        latin("808"),
    ],
);

const K909: Kit = Kit::new(
    1,
    "909",
    [
        kick("909"),
        kick("909").tune(1.5).decay(0.65).snap(0.5),
        snare("909"),
        snare("909").tune(3.0).snap(0.4).decay(0.8),
        rim("909"),
        clap("909"),
        hat("909"),
        hat("909"),
        tom("909").pan(-0.2),
        tom("909"),
        tom("909").pan(0.2),
        cym("909"),
        ride("909"),
        cym("909"),
        bell("808").tone(0.2),
        shake("808").tone(0.2),
        hand("808"),
        latin("808"),
    ],
)
.bus(0.08, 0.0);

const K606: Kit = Kit::new(
    2,
    "606",
    [
        kick("Electro").tune(-1.0).decay(1.2),
        kick("Electro").tune(2.0),
        snare("808").tune(4.0).decay(0.65).x(0.45).tone(0.35),
        snare("Noise").tone(0.2).decay(0.7),
        rim("808").tune(2.0),
        clap("808").tone(0.3).decay(0.7),
        hat("606"),
        hat("606"),
        tom("808").tune(4.0).decay(0.6).tone(-0.3).pan(-0.2),
        tom("808").tune(4.0).decay(0.6).tone(-0.3),
        tom("808").tune(4.0).decay(0.6).tone(-0.3).pan(0.2),
        cym("808").tune(3.0).decay(0.6).tone(0.4),
        ride("808").tune(3.0).decay(0.7),
        cym("808").tune(3.0).decay(0.6),
        bell("808").tune(2.0),
        shake("808").tone(0.3),
        hand("808").tune(3.0),
        latin("808"),
    ],
);

const CR78: Kit = Kit::new(
    3,
    "CR-78",
    [
        kick("808").tune(5.0).decay(0.28).tone(-0.4).snap(-0.3),
        kick("808").tune(8.0).decay(0.2).tone(-0.4),
        snare("Noise").tone(0.15).decay(0.75),
        snare("808").tune(5.0).decay(0.5).x(-0.2),
        rim("808").tune(1.0).x(0.3),
        clap("808").decay(0.6).tone(-0.2),
        hat("CR-78"),
        hat("CR-78").decay(1.2),
        tom("808").tune(3.0).decay(0.45).x(-0.5).pan(-0.15),
        tom("808").tune(3.0).decay(0.45).x(-0.5),
        tom("808").tune(3.0).decay(0.45).x(-0.5).pan(0.15),
        cym("Noise").decay(0.55).tone(0.1),
        ride("808").decay(0.5).tone(0.3),
        cym("Noise").decay(0.5).tone(0.4),
        bell("808").tune(1.0).decay(0.6),
        shake("808").decay(0.8),
        hand("808").decay(0.8).y(-0.5),
        latin("808"),
    ],
);

const ACOUSTIC: Kit = Kit::new(
    16,
    "Acoustic",
    [
        kick("Acoustic"),
        kick("Acoustic").tune(-2.0).decay(1.4).snap(-0.4),
        snare("Acoustic"),
        snare("Acoustic").tune(3.0).decay(0.8).snap(0.3).tone(0.25),
        rim("Cross Stick"),
        clap("Hands"),
        hat("Acoustic").pan(0.25),
        hat("Acoustic").pan(0.25),
        tom("Acoustic").pan(-0.35),
        tom("Acoustic").pan(-0.02),
        tom("Acoustic").pan(0.3),
        cym("Acoustic").pan(0.35),
        ride("Acoustic").pan(-0.4),
        cym("Acoustic").pan(-0.2),
        bell("Struck").pan(0.15),
        shake("Beads").pan(-0.25),
        hand("Skin").pan(0.1),
        latin("Wood").pan(0.2),
    ],
)
.room(0.22, 0.45);

const ROCK: Kit = ACOUSTIC
    .based_on(17, "Rock")
    .with(
        Kick,
        kick("Acoustic")
            .tune(-1.0)
            .snap(0.45)
            .tone(0.35)
            .decay(1.1)
            .drive(0.12),
    )
    .with(
        Kick2,
        kick("Acoustic").snap(0.6).tone(0.5).decay(0.8).drive(0.12),
    )
    .with(
        Snare,
        snare("Acoustic")
            .tune(-1.5)
            .decay(1.35)
            .snap(0.4)
            .tone(0.2)
            .drive(0.14),
    )
    .with(
        Snare2,
        snare("Acoustic")
            .tune(1.5)
            .decay(1.2)
            .snap(0.7)
            .tone(0.4)
            .drive(0.14),
    )
    .with(
        ClosedHat,
        hat("Acoustic")
            .tune(-1.5)
            .decay(1.35)
            .x(0.2)
            .pan(0.3)
            .level(1.0),
    )
    .with(
        OpenHat,
        hat("Acoustic")
            .tune(-1.5)
            .decay(1.4)
            .x(0.2)
            .pan(0.3)
            .level(1.0),
    )
    .with(
        LowTom,
        tom("Acoustic").tune(-2.0).decay(1.25).snap(0.4).pan(-0.45),
    )
    .with(
        MidTom,
        tom("Acoustic").tune(-2.0).decay(1.25).snap(0.4).pan(-0.05),
    )
    .with(
        HighTom,
        tom("Acoustic").tune(-2.0).decay(1.25).snap(0.4).pan(0.35),
    )
    .with(Crash, cym("Acoustic").decay(1.2).pan(0.4).level(1.0))
    .bus(0.14, 0.35)
    .room(0.36, 0.85);

const BRUSHES: Kit = ACOUSTIC
    .based_on(18, "Jazz Brushes")
    .with(
        Kick,
        kick("Acoustic")
            .tune(3.0)
            .decay(1.5)
            .snap(-0.7)
            .tone(-0.5)
            .level(-4.0),
    )
    .with(
        Kick2,
        kick("Acoustic")
            .tune(5.0)
            .decay(1.3)
            .snap(-0.5)
            .tone(-0.3)
            .level(-4.0),
    )
    .with(Snare, snare("Brush"))
    .with(
        Snare2,
        snare("Brush").decay(0.45).snap(0.8).tone(0.3).x(-0.1),
    )
    .with(Rim, rim("Cross Stick").tone(-0.2).level(-2.0))
    .with(
        ClosedHat,
        hat("Acoustic")
            .tone(-0.35)
            .snap(-0.5)
            .decay(0.7)
            .pan(0.25)
            .level(-3.0),
    )
    .with(
        OpenHat,
        hat("Acoustic")
            .tone(-0.35)
            .snap(-0.5)
            .decay(0.8)
            .pan(0.25)
            .level(-3.0),
    )
    .with(
        LowTom,
        tom("Acoustic")
            .tune(3.0)
            .decay(1.2)
            .snap(-0.6)
            .tone(-0.4)
            .pan(-0.35)
            .level(-3.0),
    )
    .with(
        MidTom,
        tom("Acoustic")
            .tune(3.0)
            .decay(1.2)
            .snap(-0.6)
            .tone(-0.4)
            .level(-3.0),
    )
    .with(
        HighTom,
        tom("Acoustic")
            .tune(3.0)
            .decay(1.2)
            .snap(-0.6)
            .tone(-0.4)
            .pan(0.3)
            .level(-3.0),
    )
    .with(
        Crash,
        cym("Acoustic")
            .tone(-0.4)
            .snap(-0.8)
            .y(0.5)
            .pan(0.35)
            .level(-3.0),
    )
    .with(
        Ride,
        ride("Acoustic")
            .tone(-0.2)
            .x(0.35)
            .decay(1.3)
            .pan(-0.4)
            .level(1.0),
    )
    .room(0.30, 0.6);

const LATIN: Kit = ACOUSTIC
    .based_on(19, "Latin")
    .with(
        Kick,
        kick("Acoustic").tune(4.0).decay(0.8).snap(-0.2).tone(-0.2),
    )
    .with(Snare, snare("Acoustic").tune(5.0).decay(0.6).x(-0.35))
    .with(Snare2, snare("Tight").tune(1.0).x(-0.3))
    .with(LowTom, hand_tom(-0.4))
    .with(MidTom, hand_tom(0.0))
    .with(HighTom, hand_tom(0.35))
    .with(Crash, cym("Acoustic").decay(0.7).tune(2.0).pan(0.35))
    .with(Ride, ride("Acoustic").y(0.6).pan(-0.4))
    .with(Bells, bell("Struck").level(1.5).pan(0.2))
    .with(Shakers, shake("Beads").level(1.5).pan(-0.35))
    .with(Hands, hand("Skin").level(2.0).x(0.2))
    .with(Latin, latin("Wood").level(1.5).pan(0.3))
    .room(0.26, 0.5);

const fn hand_tom(pan: f32) -> Cell {
    tom("Acoustic")
        .tune(5.0)
        .decay(0.6)
        .x(-0.4)
        .tone(0.3)
        .pan(pan)
}

const TECHNO: Kit = K909
    .based_on(32, "Techno")
    .with(Kick, kick("Techno"))
    .with(Kick2, kick("909").tune(-1.0).decay(0.7).drive(0.2))
    .with(Snare, snare("909").tune(2.0).decay(0.7).drive(0.15))
    .with(Rim, rim("909").tune(3.0).drive(0.1))
    .with(Clap, clap("909").decay(1.3).y(0.3))
    .with(ClosedHat, hat("909").tone(0.35).decay(0.6).snap(0.3))
    .with(OpenHat, hat("909").tone(0.25).decay(0.7))
    .with(Ride, ride("909").tone(0.3).x(-0.3).drive(0.2))
    .toms(tom("FM").tune(-3.0).decay(0.8), 0.25)
    .bus(0.22, 0.45)
    .room(0.10, 0.9);

const HOUSE: Kit = K909
    .based_on(33, "House")
    .with(Kick, kick("909").tune(1.0).decay(0.8).tone(-0.15).x(-0.2))
    .with(Clap, clap("909").tone(0.2).y(0.5))
    .with(Snare, snare("909").tune(1.0).x(0.2))
    .with(ClosedHat, hat("808").tone(-0.15).snap(0.5))
    .with(OpenHat, hat("909").decay(0.75))
    .with(Shakers, shake("Beads").tone(0.2).level(1.0))
    .with(Hands, hand("Skin").tone(0.2))
    .bus(0.10, 0.40)
    .room(0.12, 0.6);

const TRAP: Kit = K808
    .based_on(34, "Trap")
    .with(
        Kick,
        kick("808").tune(-2.0).decay(1.7).drive(0.28).snap(0.5),
    )
    .with(Kick2, kick("Sub").decay(1.2).drive(0.2))
    .with(Snare, snare("Tight"))
    .with(Snare2, snare("Tight").tune(4.0).x(0.4).decay(0.8))
    .with(Clap, clap("808").tone(0.35).snap(0.3).level(1.0))
    .with(Rim, rim("808").tune(3.0))
    .with(
        ClosedHat,
        hat("808").tune(2.0).tone(0.3).decay(0.55).snap(0.4),
    )
    .with(OpenHat, hat("808").tune(2.0).tone(0.3).decay(0.8))
    .with(Latin, latin("Wood").tune(2.0))
    .bus(0.12, 0.2);

const DUBSTEP: Kit = TRAP
    .based_on(35, "Dubstep")
    .with(
        Kick,
        kick("Sub")
            .tune(2.0)
            .decay(0.35)
            .snap(0.8)
            .x(0.9)
            .tone(0.4)
            .drive(0.35),
    )
    .with(Kick2, kick("Sub").decay(1.5))
    .with(
        Snare,
        snare("Gated")
            .tune(3.0)
            .decay(0.8)
            .snap(0.5)
            .tone(0.3)
            .drive(0.15),
    )
    .with(Snare2, snare("Metal").tune(2.0).drive(-0.2))
    .with(ClosedHat, hat("Noise").tone(0.2).decay(0.8))
    .with(OpenHat, hat("909").tone(0.2))
    .toms(tom("FM").tune(-5.0).decay(1.3).x(0.5), 0.3)
    .bus(0.30, 0.5)
    .room(0.18, 1.1);

const ELECTRO: Kit = K808
    .based_on(36, "Electro")
    .with(Kick, kick("Electro").decay(1.3).drive(0.1))
    .with(Kick2, kick("808").tune(1.0).decay(0.6))
    .with(Snare, snare("808").tune(2.0).x(0.4).decay(0.8).drive(0.12))
    .with(Snare2, snare("FM"))
    .with(Clap, clap("808").decay(1.3).y(0.4))
    .with(ClosedHat, hat("606").tone(0.1))
    .with(OpenHat, hat("606").decay(1.2))
    .toms(tom("Hexagon").decay(0.7).x(0.3), 0.35)
    .with(Bells, bell("808").level(1.5))
    .with(Hands, hand("FM"))
    .bus(0.14, 0.25)
    .room(0.08, 0.5);

const SYNTHWAVE: Kit = K909
    .based_on(37, "Synthwave")
    .with(Kick, kick("909").tune(1.5).decay(0.75).snap(0.5).x(-0.2))
    .with(Kick2, kick("Acoustic").snap(0.6).tone(0.4))
    .with(Snare, snare("Gated"))
    .with(Snare2, snare("Gated").tune(3.0).decay(0.7).snap(0.4))
    .with(Rim, rim("FM"))
    .with(Clap, clap("Gated"))
    .with(ClosedHat, hat("909").tone(-0.1))
    .toms(tom("Hexagon"), 0.5)
    .with(Crash, cym("Acoustic").pan(0.3))
    .bus(0.10, 0.45)
    .room(0.50, 1.4)
    .gated();

const INDUSTRIAL: Kit = K909
    .based_on(38, "Industrial")
    .with(Kick, kick("Hardcore").decay(0.6).tune(-1.0).tone(-0.3))
    .with(Kick2, kick("FM").drive(0.5).tone(0.5))
    .with(Snare, snare("Metal"))
    .with(Snare2, snare("Noise").drive(0.6).decay(1.4))
    .with(Rim, rim("FM").tone(0.6).drive(0.5).x(0.5))
    .with(Clap, clap("909").drive(0.6).x(0.3))
    .with(ClosedHat, hat("FM").drive(0.4).tone(-0.2))
    .with(OpenHat, hat("FM").drive(0.4).tone(-0.2).x(0.5))
    .toms(tom("FM").drive(0.5).tone(0.6).tune(-4.0), 0.4)
    .with(Crash, cym("FM").drive(0.35))
    .with(Ride, ride("FM").drive(0.3))
    .with(Splash, cym("FM").drive(0.35).tune(-3.0))
    .with(Bells, bell("Struck").drive(0.5).tune(-7.0).decay(1.6))
    .with(Shakers, shake("Metal").drive(0.3))
    .with(Hands, hand("FM").drive(0.5).tone(0.5))
    .with(Latin, latin("FM").drive(0.4))
    .bus(0.42, 0.5)
    .room(0.28, 1.2);

const HARDCORE: Kit = K909
    .based_on(39, "Hardcore")
    .with(Kick, kick("Hardcore"))
    .with(Kick2, kick("Hardcore").tune(3.0).decay(0.6).tone(0.5))
    .with(Snare, snare("909").tune(4.0).drive(0.45).snap(0.6))
    .with(Snare2, snare("Noise").drive(0.5).tone(0.3))
    .with(Clap, clap("909").drive(0.45).tone(0.2))
    .with(ClosedHat, hat("909").drive(0.35).tone(0.1))
    .with(OpenHat, hat("909").drive(0.35).tone(0.1).decay(0.8))
    .toms(tom("909").drive(0.5).tune(3.0), 0.3)
    .with(Crash, cym("909").drive(0.3))
    .with(Ride, ride("909").drive(0.35))
    .bus(0.38, 0.5)
    .room(0.06, 0.6);

const LOFI: Kit = ACOUSTIC
    .based_on(48, "Lo-Fi")
    .with(Kick, kick("Lo-Fi"))
    .with(Kick2, kick("Lo-Fi").tune(-3.0).decay(1.3))
    .with(
        Snare,
        snare("Acoustic")
            .tune(-2.0)
            .decay(0.8)
            .tone(-0.45)
            .drive(0.25),
    )
    .with(Snare2, snare("Noise").tone(-0.3))
    .with(Clap, clap("Snap").tone(-0.3))
    .with(
        ClosedHat,
        hat("Acoustic").tone(-0.6).x(-0.4).decay(0.8).pan(0.1),
    )
    .with(
        OpenHat,
        hat("Acoustic").tone(-0.6).x(-0.4).decay(0.7).pan(0.1),
    )
    .with(Ride, ride("Acoustic").tone(-0.6).pan(-0.15))
    .with(Crash, cym("Acoustic").tone(-0.5).decay(0.7).pan(0.15))
    .bus(0.24, 0.5)
    .room(0.14, 0.4)
    .crush(15_000.0, 8.0);

const CHIP: Kit = Kit::new(
    49,
    "8-Bit",
    [
        kick("8-Bit"),
        kick("8-Bit").tune(4.0).decay(0.6),
        snare("8-Bit"),
        snare("8-Bit").tone(0.5).decay(0.7),
        rim("8-Bit"),
        clap("8-Bit"),
        hat("8-Bit"),
        hat("8-Bit"),
        tom("8-Bit"),
        tom("8-Bit"),
        tom("8-Bit"),
        cym("8-Bit"),
        ride("8-Bit"),
        cym("8-Bit"),
        bell("8-Bit"),
        shake("8-Bit"),
        hand("8-Bit"),
        latin("8-Bit"),
    ],
);

const GLASS: Kit = Kit::new(
    50,
    "FM",
    [
        kick("FM"),
        kick("FM").tune(3.0).decay(0.7).snap(0.6).tone(0.3),
        snare("FM"),
        snare("FM").tune(5.0).tone(0.3).decay(0.7),
        rim("FM"),
        clap("Snap").tone(0.2),
        hat("FM"),
        hat("FM"),
        tom("FM").pan(-0.3),
        tom("FM"),
        tom("FM").pan(0.3),
        cym("FM").pan(0.2),
        ride("FM").pan(-0.2),
        cym("FM").pan(-0.2),
        bell("FM"),
        shake("Metal"),
        hand("FM"),
        latin("FM"),
    ],
)
.room(0.08, 0.7);

const MINIMAL: Kit = GLASS
    .based_on(51, "Minimal")
    .with(Kick, kick("Electro").tune(-3.0).tone(-0.3).decay(1.1))
    .with(Kick2, kick("Sub").decay(0.3))
    .with(Snare, snare("Noise").decay(0.45).tone(0.3).x(-0.2))
    .with(Snare2, snare("Tight").decay(0.5).x(-0.5))
    .with(Rim, rim("808").decay(0.7))
    .with(Clap, clap("Snap").decay(0.7))
    .with(ClosedHat, hat("CR-78").decay(0.6).tone(0.4))
    .with(OpenHat, hat("Noise").decay(0.5))
    .toms(tom("808").decay(0.5).tone(-0.5), 0.45)
    .with(Crash, cym("Noise").decay(0.5))
    .with(Shakers, shake("Beads").decay(0.7).x(0.4))
    .bus(0.0, 0.1)
    .room(0.07, 0.35);

// --- the struck ones ---------------------------------------------------------
//
// Close microphones panned a little, overheads that hear each drum where it
// stands, and one room around all of it.

/// Tight and even: what a song that has not said otherwise wants.
const STUDIO: Kit = Kit::new(
    20,
    "Studio",
    [
        kick("Studio"),
        kick("Big").decay(0.85),
        snare("Studio"),
        snare("Rimshot"),
        rim("Studio"),
        clap("Hands"),
        hat("Studio").pan(0.3),
        hat("Studio").pan(0.3),
        tom("Studio").pan(-0.35),
        tom("Studio").pan(-0.05),
        tom("Studio").pan(0.22),
        cym("Studio").pan(0.4),
        ride("Studio").pan(-0.4),
        cym("Studio").pan(-0.2),
        bell("Studio").pan(0.15),
        shake("Studio").pan(-0.3),
        hand("Studio").pan(0.25),
        latin("Wood").pan(0.2),
    ],
)
.bus(0.0, 0.15)
.room(0.22, 0.4)
.mics(0.5, 0.15, 0.25);

/// Hit hard in a big room, with the room pushed up until it breathes.
const BIG_ROCK: Kit = STUDIO
    .based_on(21, "Big Rock")
    .with(Kick, kick("Big").snap(0.15).level(2.5))
    .with(Kick2, kick("Big").tune(-2.0).decay(1.2).level(1.5))
    .with(Snare, snare("Big"))
    .with(Snare2, snare("Rimshot").tune(-1.5).decay(1.2))
    .with(ClosedHat, hat("Studio").size(0.25).pan(0.3))
    .with(OpenHat, hat("Studio").size(0.25).strike(0.15).pan(0.3))
    .toms(tom("Big"), 0.4)
    .with(Crash, cym("Studio").size(0.25).decay(1.15).pan(0.4))
    .with(Ride, ride("Studio").size(0.2).snap(0.2).pan(-0.4))
    .bus(0.06, 0.3)
    .room(0.34, 0.9)
    .mics(0.55, 0.6, 0.3);

/// Small drums tuned up and left to ring, dark cymbals, mostly overheads.
const JAZZ: Kit = STUDIO
    .based_on(22, "Jazz")
    .with(Kick, kick("Jazz"))
    .with(Kick2, kick("Jazz").tune(3.0).decay(1.2))
    .with(Snare, snare("Jazz"))
    .with(Snare2, snare("Jazz").tune(2.0).x(-0.3).strike(0.4))
    .with(ClosedHat, hat("Dark").pan(0.25))
    .with(OpenHat, hat("Dark").pan(0.25))
    .toms(tom("Jazz"), 0.3)
    .with(Crash, cym("Dark").pan(0.35))
    .with(Ride, ride("Dark").pan(-0.35))
    .with(Splash, cym("Dark").pan(-0.15))
    .bus(0.0, 0.0)
    .room(0.3, 0.65)
    .mics(0.85, 0.0, 0.35);

/// The same drums, with wire brushes: one taps on 38, the other goes round on
/// 40.
const SOFT_BRUSHES: Kit = JAZZ
    .based_on(23, "Brushes")
    .with(Kick, kick("Jazz").strike(-0.6).snap(-0.5))
    .with(Snare, snare("Brush Tap"))
    .with(Snare2, snare("Brush Swirl"))
    .with(ClosedHat, hat("Dark").snap(-0.6).tone(-0.15).pan(0.25))
    .with(OpenHat, hat("Dark").snap(-0.6).tone(-0.15).pan(0.25))
    .toms(tom("Jazz").snap(-0.6).tone(-0.2), 0.3)
    .with(Crash, cym("Dark").snap(-0.6).tone(-0.2).pan(0.35))
    .with(Ride, ride("Dark").snap(-0.7).x(-0.4).pan(-0.35));

/// Everything taped, close, and in the middle: no room to speak of.
const DRY_FUNK: Kit = STUDIO
    .based_on(24, "Dry Funk")
    .with(Kick, kick("Dry"))
    .with(Kick2, kick("Dry").tune(2.0).decay(0.8))
    .with(Snare, snare("Dry").tune(1.5))
    .with(Snare2, snare("Rimshot").tune(2.0).decay(0.6))
    .with(ClosedHat, hat("Studio").size(-0.2).strike(-0.25).pan(0.2))
    .with(OpenHat, hat("Studio").size(-0.2).decay(0.8).pan(0.2))
    .toms(tom("Dry"), 0.25)
    .with(Crash, cym("Studio").size(-0.15).decay(0.75).pan(0.3))
    .with(Ride, ride("Studio").decay(0.8).pan(-0.3))
    .bus(0.05, 0.35)
    .room(0.06, 0.2)
    .mics(0.3, 0.0, 0.15);

/// Hands, sticks and metal up front, with a small kit behind them.
const PERCUSSION: Kit = STUDIO
    .based_on(25, "Percussion")
    .with(Kick, kick("Jazz").level(-2.0))
    .with(Snare, snare("Jazz").level(-2.0))
    .toms(tom("Jazz"), 0.3)
    .with(Bells, bell("Studio").level(1.0).pan(0.2))
    .with(Shakers, shake("Studio").level(2.0).pan(-0.35))
    .with(Hands, hand("Studio").level(2.0).pan(0.1))
    .with(Latin, latin("Wood").level(1.0).pan(0.3))
    .bus(0.0, 0.1)
    .room(0.3, 0.6)
    .mics(0.6, 0.0, 0.2);

/// Every kit, in the order a menu shows them.
pub static KITS: [Kit; 26] = [
    K808,
    K909,
    K606,
    CR78,
    ACOUSTIC,
    ROCK,
    BRUSHES,
    LATIN,
    STUDIO,
    BIG_ROCK,
    JAZZ,
    SOFT_BRUSHES,
    DRY_FUNK,
    PERCUSSION,
    TECHNO,
    HOUSE,
    TRAP,
    DUBSTEP,
    ELECTRO,
    SYNTHWAVE,
    INDUSTRIAL,
    HARDCORE,
    LOFI,
    CHIP,
    GLASS,
    MINIMAL,
];

/// The kit a parameter value stands for: the one at or just below it, which is
/// how a chooser reads a value with no name of its own.
pub fn kit_at(value: f32) -> &'static Kit {
    let below = KITS.iter().rev().find(|k| k.id as f32 <= value + 1e-3);
    below.unwrap_or(&KITS[0])
}
