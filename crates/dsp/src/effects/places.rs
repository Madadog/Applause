//! **What the instruments stand in**, for anything else to stand in too: the
//! [room](Room) the strings and the winds play in, the [bus](DrumBus) the drum
//! machine's kit goes through, and the [chorus](Section) that makes a section
//! of the synthesiser.

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind};

use super::common::{db2lin, Glide, Pace};
use crate::drums::bus::{Bus, BusKnobs};
use crate::strings::room;
use crate::synth::ensemble::{Ensemble, Swayed, STEP as TICK};

/// The room, over the parameters it has in the instruments.
pub struct Room {
    kind: usize,
    amount: f32,
    ring: f32,
    far: f32,
    room: room::Room,
}

impl Room {
    pub const KIND: u32 = 0;
    pub const AMOUNT: u32 = 1;
    pub const RING: u32 = 2;
    pub const FAR: u32 = 3;

    pub const NAMES: [&'static str; 6] =
        ["Booth", "Room", "Chamber", "Hall", "Stage", "Concert Hall"];

    pub fn new() -> Self {
        Self {
            kind: 4,
            amount: 35.0,
            ring: 100.0,
            far: 10.0,
            room: room::Room::new(48_000.0),
        }
    }

    fn put(&mut self) {
        self.room.set(room::Shape {
            // The first of them is none at all.
            kind: self.kind + 1,
            amount: self.amount / 100.0,
            ring: self.ring / 100.0,
            far: self.far / 100.0,
        });
    }
}

impl Default for Room {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Room {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Room"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.room = room::Room::new(sr);
        self.put();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        // It glides over whatever it is given, so in pieces.
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            self.room.run(l, r);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let new = Self::new();
        let with = |mut info: ParamInfo, default: f32| {
            info.default = default;
            info
        };
        vec![
            with(
                ParamInfo::choice(Self::KIND, "room", &Self::NAMES, self.kind as f32),
                new.kind as f32,
            ),
            with(
                ParamInfo::new(Self::AMOUNT, "amount %", 0.0, 100.0, self.amount),
                new.amount,
            ),
            with(
                ParamInfo::new(Self::RING, "rings %", 30.0, 300.0, self.ring).log(),
                new.ring,
            ),
            with(
                ParamInfo::new(Self::FAR, "far off %", 0.0, 100.0, self.far),
                new.far,
            ),
        ]
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        match id {
            Self::KIND => self.kind = (value.max(0.0) as usize).min(Self::NAMES.len() - 1),
            Self::AMOUNT => self.amount = value.clamp(0.0, 100.0),
            Self::RING => self.ring = value.clamp(30.0, 300.0),
            Self::FAR => self.far = value.clamp(0.0, 100.0),
            _ => return,
        }
        self.put();
    }
}

/// The drum machine's bus. The room hears the middle of what comes in.
pub struct DrumBus {
    /// By their numbers.
    set: [f32; 6],
    bus: Bus,
}

impl DrumBus {
    pub const DRIVE: u32 = 0;
    pub const GLUE: u32 = 1;
    pub const ROOM: u32 = 2;
    pub const LENGTH: u32 = 3;
    pub const GATED: u32 = 4;
    pub const OUTPUT: u32 = 5;

    /// A little of each: enough to hear what it is for.
    const NEW: [f32; 6] = [15.0, 35.0, 12.0, 0.5, 0.0, 0.0];

    pub fn new() -> Self {
        Self {
            set: Self::NEW,
            bus: Bus::new(48_000.0),
        }
    }
}

impl Default for DrumBus {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for DrumBus {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Drum Bus"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.bus = Bus::new(sr.max(1.0));
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let [drive, glue, room, secs, gated, db] = self.set;
        let knobs = BusKnobs {
            volume: db2lin(db),
            drive: drive / 100.0,
            glue: glue / 100.0,
            room: room / 100.0,
            room_secs: secs,
            gated: gated >= 0.5,
        };
        let mut send = [0.0f32; 256];
        for (l, r) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            let send = &mut send[..l.len()];
            for (s, (l, r)) in send.iter_mut().zip(l.iter().zip(r.iter())) {
                *s = 0.5 * (l + r);
            }
            let sounding = l.iter().chain(r.iter()).any(|x| *x != 0.0);
            self.bus.run(l, r, send, knobs, sounding);
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let [drive, glue, room, secs, gated, db] = self.set;
        let mut out = vec![
            ParamInfo::new(Self::DRIVE, "drive %", 0.0, 100.0, drive),
            ParamInfo::new(Self::GLUE, "glue %", 0.0, 100.0, glue),
            ParamInfo::new(Self::ROOM, "room %", 0.0, 100.0, room),
            ParamInfo::new(Self::LENGTH, "room s", 0.08, 4.0, secs).log(),
            ParamInfo::choice(Self::GATED, "room is", &["Open", "Gated"], gated),
            ParamInfo::new(Self::OUTPUT, "output dB", -24.0, 24.0, db),
        ];
        for (info, new) in out.iter_mut().zip(Self::NEW) {
            info.default = new;
        }
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        let (min, max) = match id {
            Self::DRIVE | Self::GLUE | Self::ROOM => (0.0, 100.0),
            Self::LENGTH => (0.08, 4.0),
            Self::GATED => (0.0, 1.0),
            Self::OUTPUT => (-24.0, 24.0),
            _ => return,
        };
        if value.is_finite() {
            self.set[id as usize] = value.clamp(min, max);
        }
    }
}

/// The synthesiser's chorus: one knob, and a section of whatever goes in.
pub struct Section {
    much: f32,
    out_db: f32,
    out: Glide,
    pace: Pace,
    chorus: Ensemble,
    swayed: Swayed,
    /// How far into the sixteen samples `swayed` is about it is.
    at: usize,
    /// Something went in since those began.
    heard: bool,
}

impl Section {
    pub const AMOUNT: u32 = 0;
    pub const OUTPUT: u32 = 1;

    const NEW: f32 = 60.0;

    /// It is turned up, and there is nothing in it.
    fn waits(&self) -> bool {
        self.much > 0.0 && !self.swayed.on
    }

    pub fn new() -> Self {
        Self {
            much: Self::NEW,
            out_db: 0.0,
            out: Glide::at(1.0),
            pace: Pace::default(),
            chorus: Ensemble::new(),
            swayed: Swayed::default(),
            at: 0,
            heard: false,
        }
    }
}

impl Default for Section {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for Section {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Section Chorus"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.chorus.prepare(sr.max(1.0));
        self.swayed = Swayed::default();
        (self.at, self.heard) = (0, false);
        self.pace.prepare(sr.max(1.0));
        self.out.arrive();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let mut from = 0;
        while from < l.len() {
            // What is still to come of these sixteen may not be known yet, and
            // must not matter: it goes by the sixteen before, and at rest it
            // waits for a sound and begins with it.
            let begins = l[from] != 0.0 || r[from] != 0.0;
            if self.at == 0 || (self.waits() && begins) {
                self.at = 0;
                let sounding = std::mem::take(&mut self.heard) || begins;
                self.swayed = self.chorus.tick(self.much / 100.0, sounding);
            }
            let mut to = (from + TICK - self.at).min(l.len());
            let mut both = l[from..to].iter().zip(&r[from..to]);
            let first = both.position(|(l, r)| *l != 0.0 || *r != 0.0);
            self.heard |= first.is_some();
            if let (true, Some(first)) = (self.waits(), first) {
                to = from + first;
            }
            let (l, r) = (&mut l[from..to], &mut r[from..to]);
            if self.swayed.on {
                self.chorus.add(&self.swayed, self.at, l, r);
            }
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                let g = self.out.next();
                *l *= g;
                *r *= g;
            }
            self.at = (self.at + to - from) % TICK;
            from = to;
        }
        self.pace.begun();
    }

    fn params(&self) -> Vec<ParamInfo> {
        let mut much = ParamInfo::new(Self::AMOUNT, "amount %", 0.0, 100.0, self.much);
        much.default = Self::NEW;
        let mut out = ParamInfo::new(Self::OUTPUT, "output dB", -24.0, 24.0, self.out_db);
        out.default = 0.0;
        vec![much, out]
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        match id {
            Self::AMOUNT => self.much = value.clamp(0.0, 100.0),
            Self::OUTPUT => {
                self.out_db = value.clamp(-24.0, 24.0);
                self.out.go(db2lin(self.out_db), self.pace.over());
            }
            _ => {}
        }
    }
}
