//! **The pedals, the amplifier and the cabinet** of the string instrument, for
//! a guitar that was recorded, or anything else that is to go through them.
//!
//! It is the same [`Chain`], and the parameters are the same ones, by the same
//! numbers and names as [`strings::params`](crate::strings::params) has them:
//! whatever can draw the instrument's page of them can draw this.

use applause_plugin::{NoteEvent, ParamInfo, Plugin, PluginKind};

use super::common::{db2lin, Glide, Pace};
use crate::strings::course::TICK;
use crate::strings::params::{param as p, Settings, Values};
use crate::strings::rig::Chain;

/// Under this nothing is heard of it: 120 dB down.
const NOTHING: f32 = 1e-6;

pub struct GuitarAmp {
    values: Values,
    chain: Chain,
    in_db: f32,
    out_db: f32,
    into: Glide,
    out: Glide,
    pace: Pace,
    rate: f32,
    stale: bool,
    /// Samples in a row with nothing going in or coming out.
    quiet: u32,
}

impl GuitarAmp {
    /// Past anything the instrument has.
    pub const INPUT: u32 = 10_000;
    pub const OUTPUT: u32 = 10_001;

    /// Those of the instrument's parameters that are about this, in the order
    /// the sound goes through what they set.
    pub const RIG: &'static [u32] = &[
        p::GATE,
        p::SHUTS,
        p::UNDER,
        p::WAH,
        p::TREADLE,
        p::BOOST,
        p::TIGHT,
        p::DIRT,
        p::DIRT_MUCH,
        p::DIRT_TONE,
        p::AMP,
        p::DRIVE,
        p::BASS,
        p::MIDDLE,
        p::TREBLE,
        p::PRESENCE,
        p::AMP_DEPTH,
        p::MASTER,
        p::SAG,
        p::CLEAN,
        p::CABINET,
        p::MIC_EDGE,
        p::MIC_FAR,
        p::MIC_OTHER,
    ];

    /// What a new one is, where the instrument has none: an amplifier that
    /// begins to give, and four loudspeakers.
    const NEW: &'static [(u32, f32)] = &[(p::AMP, 2.0), (p::DRIVE, 35.0), (p::CABINET, 5.0)];

    /// So that a new one is about as loud as what it was put on.
    const LEVEL: f32 = -8.0;

    pub fn new() -> Self {
        Self {
            values: Self::fresh(),
            chain: Chain::new(48_000.0),
            in_db: 0.0,
            out_db: Self::LEVEL,
            into: Glide::at(1.0),
            out: Glide::at(db2lin(Self::LEVEL)),
            pace: Pace::default(),
            rate: 48_000.0,
            stale: true,
            quiet: u32::MAX,
        }
    }

    fn fresh() -> Values {
        let mut v = Values::default();
        for (id, x) in Self::NEW {
            v.set(*id, *x);
        }
        v
    }

    /// How long nothing has to have been there for it to rest: until the
    /// supply has come back and the lows have rung out.
    fn rests_after(&self) -> u32 {
        (0.5 * self.rate) as u32
    }
}

impl Default for GuitarAmp {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for GuitarAmp {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        "Guitar Amp"
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.rate = sr.max(1.0);
        self.chain = Chain::new(self.rate);
        self.stale = true;
        self.quiet = u32::MAX;
        self.pace.prepare(self.rate);
        self.into.arrive();
        self.out.arrive();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        if std::mem::take(&mut self.stale) {
            self.chain.set(Settings::read(&self.values).rig);
        }
        self.pace.begun();
        let rest = self.rests_after();
        for (l, r) in l.chunks_mut(TICK).zip(r.chunks_mut(TICK)) {
            let mut loud = 0.0f32;
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                loud = loud.max(l.abs()).max(r.abs());
                let g = self.into.next();
                *l *= g;
                *r *= g;
            }
            if loud < NOTHING && self.quiet >= rest {
                // Resting, and it begins again from nothing.
                if self.quiet != u32::MAX {
                    self.chain.clear();
                    self.quiet = u32::MAX;
                }
                l.fill(0.0);
                r.fill(0.0);
                self.out.arrive();
                continue;
            }
            if self.chain.on() {
                self.chain.run(l, r, None);
            }
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                loud = loud.max(l.abs()).max(r.abs());
                let g = self.out.next();
                *l *= g;
                *r *= g;
            }
            self.quiet = match loud < NOTHING {
                true => self.quiet.saturating_add(l.len() as u32).min(u32::MAX - 1),
                false => 0,
            };
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        let all = self.values.infos();
        let new = Self::fresh();
        let level = |id, name, v, new| {
            let mut info = ParamInfo::new(id, name, -24.0, 24.0, v);
            info.default = new;
            info
        };
        let mut out = vec![level(Self::INPUT, "input dB", self.in_db, 0.0)];
        out.extend(Self::RIG.iter().map(|id| {
            let mut info = all[(all.iter().position(|i| i.id == *id)).expect("it has it")].clone();
            info.default = new.get(*id);
            info
        }));
        out.push(level(Self::OUTPUT, "output dB", self.out_db, Self::LEVEL));
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        let over = self.pace.over();
        match id {
            Self::INPUT => {
                self.in_db = value.clamp(-24.0, 24.0);
                self.into.go(db2lin(self.in_db), over);
            }
            Self::OUTPUT => {
                self.out_db = value.clamp(-24.0, 24.0);
                self.out.go(db2lin(self.out_db), over);
            }
            _ if Self::RIG.contains(&id) => {
                self.values.set(id, value);
                self.stale = true;
            }
            _ => {}
        }
    }
}
