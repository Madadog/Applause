//! **The machines** of [`analog::fx`](crate::analog::fx) as effects of their
//! own: the choruses, echoes, springs, phasers and the rest that the
//! semi-modular synthesiser has after its voices, for whatever is on a track.
//!
//! One struct is all of them. Which it is is settled when it is made, so each
//! has a name in the list and no more parameters than it has knobs: those of
//! its model, by their index, and after them how hard it works and how loud it
//! comes out.

use applause_plugin::{MachineId, NoteEvent, ParamInfo, Plugin, PluginKind};

use super::common::{db2lin, Glide, Pace};
use crate::analog::fx::{Effect, MODELS};
use crate::analog::{Knob, Model, Quality};

pub struct Machine {
    id: MachineId,
    fx: Effect,
    /// The knobs, which it forgets when it is made ready again.
    knobs: Vec<f32>,
    quality: Quality,
    out_db: f32,
    out: Glide,
    pace: Pace,
    rate: f32,
    /// Samples in a row with nothing going in or coming out.
    quiet: u32,
}

/// Under this nothing goes in: 120 dB down. And under the other nothing comes
/// out that anybody hears: a tape is never quite rid of what was on it, and
/// stays 89 dB down for ever.
const NOTHING: f32 = 1e-6;
const LEFT: f32 = 5e-5;

impl Machine {
    /// Past any knob a model may come to have.
    pub const QUALITY: u32 = 100;
    pub const OUTPUT: u32 = 101;

    pub fn new(id: MachineId) -> Self {
        let mut fx = Effect::new();
        fx.set_model(Self::index(id));
        Self {
            id,
            fx,
            knobs: Self::model(id).knobs.iter().map(rest).collect(),
            quality: Quality::Good,
            out_db: 0.0,
            out: Glide::at(1.0),
            pace: Pace::default(),
            rate: 48_000.0,
            quiet: 0,
        }
    }

    /// Where it is in [`MODELS`].
    fn index(id: MachineId) -> usize {
        let at = MODELS.iter().position(|m| m.name == id.name());
        at.expect("every machine is a model")
    }

    /// What it is modelled on, and its knobs.
    pub fn model(id: MachineId) -> &'static Model {
        &MODELS[Self::index(id)]
    }

    fn hisses(&self) -> bool {
        let mut knobs = Self::model(self.id).knobs.iter().zip(&self.knobs);
        knobs.any(|(k, v)| k.name == "Hiss" && *v > 0.0)
    }

    fn put(&mut self) {
        for (k, v) in self.knobs.iter().enumerate() {
            self.fx.set_knob(k, *v);
        }
    }
}

/// Where a knob stands on one that is new. As in the synthesiser, but that
/// nothing is heard on a track that is silent until it is asked for.
fn rest(knob: &Knob) -> f32 {
    match knob.name {
        "Hiss" | "Leak" => 0.0,
        _ => knob.default,
    }
}

impl Plugin for Machine {
    fn kind(&self) -> PluginKind {
        PluginKind::Effect
    }

    fn name(&self) -> &str {
        self.id.name()
    }

    fn prepare(&mut self, sr: f32, _block: usize) {
        self.rate = sr.max(1.0);
        self.quiet = 0;
        self.fx.prepare(self.rate, self.quality);
        self.put();
        self.fx.reset();
        self.pace.prepare(sr.max(1.0));
        self.out.arrive();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], _notes: &[NoteEvent]) {
        let loud = |l: &[f32], r: &[f32], over| l.iter().chain(r).any(|x| x.abs() > over);
        let heard = loud(l, r, NOTHING) || self.hisses();
        // A second is longer than the longest of them is late. One that hisses
        // is never quiet, and never rests.
        if !heard && self.quiet as f32 > self.rate {
            l.fill(0.0);
            r.fill(0.0);
            self.out.arrive();
            self.pace.begun();
            return;
        }
        self.fx.process(l, r);
        self.quiet = match heard || loud(l, r, LEFT) {
            true => 0,
            false => self.quiet.saturating_add(l.len() as u32),
        };
        if !self.out.still() || self.out.now() != 1.0 {
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                let g = self.out.next();
                *l *= g;
                *r *= g;
            }
        }
        self.pace.begun();
    }

    fn params(&self) -> Vec<ParamInfo> {
        let model = Self::model(self.id);
        let mut out: Vec<ParamInfo> = (model.knobs.iter().zip(&self.knobs).enumerate())
            .map(|(id, (k, v))| {
                let name = match k.unit {
                    "" => k.name.to_lowercase(),
                    unit => format!("{} {unit}", k.name.to_lowercase()),
                };
                let mut info = match k.steps {
                    [] => ParamInfo::new(id as u32, name, k.min, k.max, *v),
                    steps => ParamInfo::choice(id as u32, name, steps, *v),
                };
                info.logarithmic = k.log;
                info.default = rest(k);
                info
            })
            .collect();
        let quality = self.quality as u8 as f32;
        let mut info = ParamInfo::choice(Self::QUALITY, "quality", &Quality::NAMES, quality);
        info.default = Quality::Good as u8 as f32;
        out.push(info);
        let mut info = ParamInfo::new(Self::OUTPUT, "output dB", -24.0, 24.0, self.out_db);
        info.default = 0.0;
        out.push(info);
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        self.turn(id, value);
    }

    fn turn(&mut self, id: u32, value: f32) {
        if !value.is_finite() {
            return;
        }
        match id {
            Self::QUALITY => {
                self.quality = Quality::at(value);
                self.fx.set_quality(self.quality);
            }
            Self::OUTPUT => {
                self.out_db = value.clamp(-24.0, 24.0);
                self.out.go(db2lin(self.out_db), self.pace.over());
            }
            _ => {
                let Some(k) = Self::model(self.id).knobs.get(id as usize) else {
                    return;
                };
                let value = value.clamp(k.min, k.max);
                self.knobs[id as usize] = value;
                // It may be one that makes a sound out of nothing.
                self.quiet = 0;
                self.fx.set_knob(id as usize, value);
            }
        }
    }
}
