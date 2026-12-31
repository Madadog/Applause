//! **The semi-modular synthesiser**: a panel of modules that sounds with no
//! cables, as a semi-modular does, and a jack field to patch it otherwise.
//!
//! | module | |
//! |---|---|
//! | Keys | pitch (with an RC or a linear glide), gate, velocity, pressure, wheel, each note's own modulation, and a new chance every note |
//! | VCO 1, VCO 2 | any of the [oscillators](crate::analog::osc), each with its five outputs, linear and exponential FM, pulse width, hard and soft sync |
//! | Noise | white, pink, red or a noise transistor's |
//! | Ring | a diode ring or a transistor multiplier |
//! | Mixer | six channels, the last fed back from the output, and a drive that overloads it |
//! | Folder | a sine or a triangle folder, with symmetry |
//! | Filter | any of the [`filters`], its cutoff moved by an envelope, an LFO and the key |
//! | VCA | linear or exponential, an OTA that bends and leaks a little |
//! | Env 1, Env 2, Function | two ADSRs of capacitors, and a rise-and-fall that can loop |
//! | LFO 1, LFO 2, S&H, Slew, Utility | two LFOs, sample and hold, a lag, two attenuverters and a mult |
//! | Effects | three slots of [effects](crate::analog::fx) after the voices |
//!
//! [`jacks`] says what is normalled where and how cables replace it; every
//! voice is a whole copy of the panel ([`voice`]). With one voice it is a mono
//! synth: legato, glide and which held key wins. The **Analog** knob is how
//! worn the machine is, and reaches every part's drift and spread. The
//! **Quality** switch reaches every part: the oscillators and the whole voice
//! run at 1, 2 or 4 times the rate ([`osc::times`]), and the filters and
//! effects are told it.
//!
//! The cables are parameters, three each (where from, where to, how much),
//! not state: so a preset, undo, automation and the generic editor have a
//! cable as they have any knob, and there are as many as a jack field has
//! room for (32), which is a fixed list as parameters are.
//!
//! Nothing is allocated after [`Plugin::prepare`]: the voices, the patch and
//! every buffer are made in [`Modular::new`] and `prepare`.
//!
//! # What it costs
//!
//! At 48 kHz, optimised (`tests/modular.rs`, `table_of_costs`), in nanoseconds
//! a sample and the share of one core, with the plain filter:
//!
//! | | one voice | eight voices |
//! |---|---|---|
//! | Eco | 70 (0.3 %) | 490 (2.4 %) |
//! | Good | 150 (0.7 %) | 980 (4.7 %) |
//! | Best | 290 (1.4 %) | 1,970 (9.5 %) |
//!
//! A voice nobody plays costs nothing, nor does an effect once its tail has
//! died away. The filters of up to eight voices are worked out side by side
//! ([`filters::Filter::beside`]), so a real filter model does not cost much more than
//! the plain one: eight voices at Good take 4.9 % (Low-pass gate) to 6.4 %
//! (Slewing) of a core. An effect adds 0.1 to 0.8 %. These move by a third with
//! whatever else the machine is doing. Half of what the voice itself once cost
//! went on finding what each input reads, so that is worked out once a patch
//! ([`voice::Plan`]), and an oscillator remembers the frequency of the pitch
//! it was last given.

pub mod jacks;
pub mod params;
pub mod parts;
pub mod presets;
pub mod voice;

use std::sync::atomic::{AtomicU32, Ordering};

use applause_plugin::{NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind, Slurs, MAX_BLOCK};

use self::jacks::{Cable, Patch, CABLES};
use self::params as p;
use self::voice::{Dial, Plan, Voice, STRETCH};
use crate::analog::filters::{self, ABREAST};
use crate::analog::fx::{self, Effect};
use crate::analog::osc::{self, Down};
use crate::analog::Quality;

/// The most voices.
pub const N_VOICES: usize = 16;

/// Every copy of the instrument draws its own chances.
static COPIES: AtomicU32 = AtomicU32::new(1);

pub struct Modular {
    rate: f32,
    quality: Quality,
    times: usize,
    knobs: Vec<f32>,
    /// What was last told to each part, to tell it only what changed.
    told: Vec<f32>,
    stale: bool,
    plan: Plan,
    dial: Dial,
    voices: Vec<Voice>,
    count: usize,
    seed: u32,
    clock: u64,
    dice: u32,
    /// The keys held down, oldest first, for a mono synth.
    keys: Vec<u8>,
    pedal: bool,
    slurs: Slurs,
    wheel: f32,
    pressure: f32,
    bend: f32,
    effects: Vec<Effect>,
    amounts: [f32; p::FX_SLOTS],
    /// How long each slot has heard nothing, in seconds: once that is past
    /// its tail it is not run, so a sound with a reverb rests as one
    /// without does (and a chorus stops hissing).
    unheard: [f32; p::FX_SLOTS],
    down: [Down; 2],
    inner: [Vec<f32>; 2],
    dry: [Vec<f32>; 2],
}

impl Default for Modular {
    fn default() -> Self {
        Self::new()
    }
}

impl Modular {
    pub fn new() -> Self {
        Self::with_chances(COPIES.fetch_add(0x9E37_79B9, Ordering::Relaxed))
    }

    /// A copy that draws the chances `seed` gives: two with one seed drift,
    /// hiss and spread alike. What is measured is measured on one of these,
    /// for which copy [`Modular::new`] makes depends on how many were made
    /// before it, by anybody in the program.
    pub fn with_chances(seed: u32) -> Self {
        let knobs = p::defaults();
        let voices = (0..N_VOICES)
            .map(|i| Voice::new(seed.wrapping_mul(31).wrapping_add(i as u32 * 7919)))
            .collect();
        let mut m = Self {
            rate: 48_000.0,
            quality: Quality::Good,
            times: 2,
            told: vec![f32::NAN; knobs.len()],
            knobs,
            stale: true,
            plan: Plan::default(),
            dial: Dial::default(),
            voices,
            count: 8,
            seed,
            clock: 0,
            dice: seed | 1,
            keys: Vec::with_capacity(128),
            pedal: false,
            slurs: Slurs::default(),
            wheel: 0.0,
            pressure: 0.0,
            bend: 0.0,
            effects: (0..p::FX_SLOTS)
                .map(|slot| {
                    // Each slot of each copy hisses and wobbles its own way.
                    let mut e = Effect::new();
                    e.set_seed(seed ^ (slot as u32 + 1).wrapping_mul(0x6F4F_2A1D));
                    e
                })
                .collect(),
            amounts: [1.0; p::FX_SLOTS],
            unheard: [0.0; p::FX_SLOTS],
            down: [Down::new(2), Down::new(2)],
            inner: [vec![0.0; MAX_BLOCK * 4], vec![0.0; MAX_BLOCK * 4]],
            dry: [vec![0.0; MAX_BLOCK], vec![0.0; MAX_BLOCK]],
        };
        m.requalify();
        m
    }

    fn knob(&self, id: u32) -> f32 {
        self.knobs[id as usize]
    }

    /// The parameters it is set to now, for a test or a preset.
    pub fn load(&mut self, sets: &[(u32, f32)]) {
        for &(id, v) in sets {
            self.set_param(id, v);
        }
    }

    /// The cables plugged in now.
    pub fn cables(&self) -> Vec<Cable> {
        (0..CABLES)
            .map(|c| Cable {
                from: self.knob(p::cable_from(c)) as u8,
                to: self.knob(p::cable_to(c)) as u8,
                amount: self.knob(p::cable_amount(c)),
            })
            .filter(Cable::plugged)
            .collect()
    }

    /// How many times the rate the voices run at.
    pub fn times(&self) -> usize {
        self.times
    }

    /// Whether the voices go round the filter a sample at a time.
    pub fn feeds_back(&self) -> bool {
        self.plan.feedback
    }

    /// The rate, quality or oversampling changed: every part is told.
    fn requalify(&mut self) {
        self.quality = Quality::at(self.knob(p::QUALITY));
        self.times = osc::times(self.quality);
        let inner = self.rate * self.times as f32;
        for v in &mut self.voices {
            for o in &mut v.vco {
                o.prepare(inner, self.quality);
            }
            v.filter.prepare(inner, self.quality);
            v.prepare(inner);
        }
        for e in &mut self.effects {
            e.set_quality(self.quality);
        }
        for d in &mut self.down {
            d.set_times(self.times);
        }
        self.told.iter_mut().for_each(|t| *t = f32::NAN);
        self.stale = true;
    }

    /// Everything that follows from the knobs: the patch, what the voices are
    /// told, the models. Allocates nothing.
    fn apply(&mut self) {
        self.stale = false;
        let k = |id: u32| self.knobs[id as usize];
        if Quality::at(k(p::QUALITY)) != self.quality {
            self.requalify();
        }
        let k = |id: u32| self.knobs[id as usize];
        let inner = self.rate * self.times as f32;
        let mut cables = [Cable::default(); CABLES];
        for (c, cable) in cables.iter_mut().enumerate() {
            *cable = Cable {
                from: k(p::cable_from(c)) as u8,
                to: k(p::cable_to(c)) as u8,
                amount: k(p::cable_amount(c)),
            };
        }
        self.plan = Plan::new(Patch::new(&cables), &k);
        let d = &mut self.dial;
        d.rate = inner;
        d.sleep = (-1.0 / (0.3 * inner)).exp();
        for n in 0..2 {
            d.shift[n] = k(p::vco(n, p::OCTAVE))
                + k(p::vco(n, p::SEMI)) / 12.0
                + k(p::vco(n, p::FINE)) / 1200.0;
            d.wave[n] = (k(p::vco(n, p::WAVE)) as u8).min(3);
            d.width[n] = k(p::vco(n, p::WIDTH));
            d.pwm[n] = k(p::vco(n, p::PWM));
            d.lin[n] = k(p::vco(n, p::LIN_FM));
            d.exp[n] = k(p::vco(n, p::EXP_FM));
            d.sync[n] = (k(p::vco(n, p::SYNC)) as u8).min(2);
        }
        for (c, level) in d.mix.iter_mut().enumerate() {
            *level = k(p::MIX + c as u32);
        }
        d.drive = k(p::MIX_DRIVE);
        d.ring = k(p::RING_KIND) as u8;
        let analog = k(p::ANALOG);
        d.leak = 0.003 + 0.02 * analog;
        d.fold = k(p::FOLD);
        d.folding = d.fold > 0.0;
        d.symmetry = k(p::FOLD_SYMMETRY);
        d.fold_kind = k(p::FOLD_KIND) as u8;
        d.cutoff = k(p::CUTOFF);
        d.resonance = k(p::RESONANCE);
        // From the level the circuit was made for to as hard as the
        // hard-edged ones take at Good without folding back.
        d.filter_drive = 1.0 + 3.0 * k(p::FILTER_DRIVE) * k(p::FILTER_DRIVE);
        d.env_amt = k(p::FILTER_ENV);
        d.lfo_amt = k(p::FILTER_LFO);
        d.key_amt = k(p::FILTER_KEY);
        d.exp_vca = k(p::VCA_MODE) >= 0.5;
        d.velocity = k(p::VCA_VELOCITY);
        d.base = k(p::VCA_BASE);
        for n in 0..2 {
            let base = [p::LFO1, p::LFO2][n];
            d.lfo_inc[n] = k(base) / inner;
            d.lfo_shape[n] = k(base + 1) as u8;
        }
        d.att = [k(p::ATT_A), k(p::ATT_B)];
        d.vibrato = k(p::VIBRATO);
        d.bend = self.bend * k(p::BEND) / 12.0;
        d.wheel = self.wheel;
        d.pressure = self.pressure;
        let glide = k(p::GLIDE);
        d.linear_glide = k(p::GLIDE_KIND) >= 0.5;
        d.glide_k = if glide <= 0.0 {
            1.0
        } else {
            parts::pole(glide / 3.0, inner)
        };
        d.glide_samples = glide * inner;
        self.count = (k(p::VOICES) as usize).clamp(1, N_VOICES);
        // The parts of every voice.
        let changed = |id: u32, told: &[f32]| {
            let t = told[id as usize];
            t.is_nan() || t != self.knobs[id as usize]
        };
        let env_changed = (p::ENV1..p::ENV2 + 4).any(|id| changed(id, &self.told));
        let func_changed = (p::FUNC_RISE..=p::FUNC_LOOP).any(|id| changed(id, &self.told));
        let spread_changed = changed(p::ANALOG, &self.told);
        let models = [
            changed(p::vco(0, p::MODEL), &self.told),
            changed(p::vco(1, p::MODEL), &self.told),
            changed(p::FILTER_MODEL, &self.told),
        ];
        let spread = k(p::SPREAD);
        for (i, v) in self.voices.iter_mut().enumerate() {
            if env_changed {
                for (n, base) in [p::ENV1, p::ENV2].into_iter().enumerate() {
                    v.env[n].set(k(base), k(base + 1), k(base + 2), k(base + 3), inner);
                }
            }
            if func_changed {
                v.func.set(
                    k(p::FUNC_RISE),
                    k(p::FUNC_FALL),
                    k(p::FUNC_SHAPE),
                    k(p::FUNC_LOOP) >= 0.5,
                    inner,
                );
            }
            v.slew.up = parts::pole(k(p::SLEW_RISE) / 3.0, inner);
            v.slew.down = parts::pole(k(p::SLEW_FALL) / 3.0, inner);
            for n in 0..2 {
                let model = k(p::vco(n, p::MODEL)) as usize;
                if models[n] {
                    v.vco[n].set_model(model);
                }
                let own = osc::MODELS[model.min(osc::MODELS.len() - 1)].knobs;
                for (j, knob) in own.iter().enumerate() {
                    let at = k(p::vco(n, p::OSC_KNOBS + j as u32));
                    v.vco[n].set_knob(j, p::knob_value(knob, at));
                }
                if spread_changed || models[n] {
                    let seed = self.seed ^ (i as u32 * 0x0101_0101) ^ (n as u32 * 0x55);
                    v.vco[n].set_spread(seed, analog);
                }
            }
            let fmodel = (k(p::FILTER_MODEL) as usize).min(filters::MODELS.len() - 1);
            if models[2] {
                v.filter.set_model(fmodel);
            }
            for (j, knob) in filters::MODELS[fmodel].knobs.iter().enumerate() {
                v.filter
                    .set_knob(j, p::knob_value(knob, k(p::FILTER_KNOBS + j as u32)));
            }
            if spread_changed || models[2] {
                v.filter
                    .set_spread(self.seed ^ (i as u32).wrapping_mul(0x2F0F_3F1F), analog);
            }
            // Where each voice stands: from one side to the other in turn.
            let seat = if N_VOICES > 1 {
                let x = (i % self.count) as f32 / (self.count.max(2) - 1) as f32 * 2.0 - 1.0;
                if i % 2 == 0 {
                    x
                } else {
                    -x
                }
            } else {
                0.0
            };
            v.pan = seat * spread;
        }
        for slot in 0..p::FX_SLOTS {
            let model = (k(p::fx(slot, p::FX_MODEL)) as usize).min(fx::MODELS.len() - 1);
            if changed(p::fx(slot, p::FX_MODEL), &self.told) {
                self.effects[slot].set_model(model);
            }
            for (j, knob) in fx::MODELS[model].knobs.iter().enumerate() {
                let at = k(p::fx(slot, p::FX_KNOBS + j as u32));
                self.effects[slot].set_knob(j, p::knob_value(knob, at));
            }
        }
        for v in &mut self.voices[self.count..] {
            if v.gate || v.loud > 0.0 {
                v.silence();
            }
        }
        self.told.copy_from_slice(&self.knobs);
    }

    fn chance(&mut self) -> f32 {
        self.dice ^= self.dice << 13;
        self.dice ^= self.dice >> 17;
        self.dice ^= self.dice << 5;
        self.dice as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn lfo_keyed(&self) -> [bool; 2] {
        [self.knob(p::LFO1 + 2) >= 0.5, self.knob(p::LFO2 + 2) >= 0.5]
    }

    fn note_on(&mut self, key: u8, velocity: f32) {
        self.keys.retain(|&k| k != key);
        if self.keys.len() < self.keys.capacity() {
            self.keys.push(key);
        }
        let chance = self.chance();
        let keyed = self.lfo_keyed();
        let restart = self.knob(p::KEY_RESET) >= 0.5;
        self.clock += 1;
        if self.count == 1 {
            let key = self.mono_key().unwrap_or(key);
            let legato = self.knob(p::LEGATO) >= 0.5;
            let v = &mut self.voices[0];
            let sounding = v.gate;
            if sounding && legato {
                v.held = true;
                v.velocity = velocity;
                v.set_target(key, true, &self.dial);
            } else {
                v.strike(
                    key,
                    velocity,
                    chance,
                    sounding || v.loud > 1e-4,
                    &self.dial,
                    keyed,
                );
                v.age = self.clock;
                if restart {
                    v.vco.iter_mut().for_each(osc::Osc::restart);
                }
            }
            return;
        }
        let count = self.count;
        let voices = &mut self.voices[..count];
        // The same key again takes its own voice; otherwise the one let go of
        // longest ago, or, if every one is held, the oldest.
        let pick = voices
            .iter()
            .position(|v| v.key == key && (v.gate || v.loud > 1e-4))
            .or_else(|| {
                voices
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| !v.gate)
                    .min_by(|a, b| a.1.loud.total_cmp(&b.1.loud).then(a.1.age.cmp(&b.1.age)))
                    .map(|(i, _)| i)
            })
            .unwrap_or_else(|| {
                voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });
        let v = &mut voices[pick];
        let glide = self.knobs[p::GLIDE as usize] > 0.0 && v.age > 0;
        v.strike(key, velocity, chance, glide, &self.dial, keyed);
        v.age = self.clock;
        if restart {
            v.vco.iter_mut().for_each(osc::Osc::restart);
        }
    }

    /// Which held key a mono synth plays.
    fn mono_key(&self) -> Option<u8> {
        match self.knob(p::PRIORITY) as u8 {
            1 => self.keys.iter().min().copied(),
            2 => self.keys.iter().max().copied(),
            _ => self.keys.last().copied(),
        }
    }

    /// Go on to `key` with the voice that has `from`, as one key after another
    /// does in legato. Whether there was one.
    fn slur(&mut self, from: u8, key: u8) -> bool {
        let voices = self.voices[..self.count].iter_mut();
        let has = |v: &&mut Voice| v.held && v.gate && v.key == from;
        let Some(v) = voices.filter(has).min_by_key(|v| v.age) else {
            return false;
        };
        self.clock += 1;
        v.age = self.clock;
        // Bent up to this key it has got there.
        v.pitch += std::mem::take(&mut v.tune) / 12.0;
        (v.note_mod, v.pressure) = (0.0, 0.0);
        v.set_target(key, true, &self.dial);
        self.keys.retain(|&k| k != key);
        if self.keys.len() < self.keys.capacity() {
            self.keys.push(key);
        }
        true
    }

    fn note_off(&mut self, key: u8) {
        self.keys.retain(|&k| k != key);
        if self.count == 1 {
            let next = self.mono_key();
            let legato = self.knob(p::LEGATO) >= 0.5;
            let pedal = self.pedal;
            let v = &mut self.voices[0];
            match next {
                Some(k) if v.key == key => {
                    if legato {
                        v.set_target(k, true, &self.dial);
                    } else {
                        let (vel, chance) = (v.velocity, v.chance);
                        v.strike(k, vel, chance, true, &self.dial, [false; 2]);
                    }
                }
                Some(_) => {}
                None => {
                    v.held = false;
                    if !pedal {
                        v.gate = false;
                    }
                }
            }
            return;
        }
        for v in &mut self.voices[..self.count] {
            if v.key == key && v.held {
                v.held = false;
                if !self.pedal {
                    v.gate = false;
                }
            }
        }
    }

    fn hear(&mut self, e: &NoteEvent) {
        match *e {
            NoteEvent::On {
                pitch, velocity, ..
            } => {
                let from = self.slurs.arrives(pitch);
                if velocity > 0.0 && from.is_some_and(|from| self.slur(from, pitch)) {
                    // It has gone on.
                } else if velocity > 0.0 {
                    self.note_on(pitch, velocity)
                } else {
                    self.note_off(pitch)
                }
            }
            NoteEvent::Off { pitch, .. } if self.slurs.leaves(pitch) => {
                self.keys.retain(|&k| k != pitch);
            }
            NoteEvent::Off { pitch, .. } => self.note_off(pitch),
            NoteEvent::Slur { .. } => self.slurs.hear(e),
            NoteEvent::PitchBend { value, .. } => {
                self.bend = value as f32 / 8192.0;
                self.dial.bend = self.bend * self.knob(p::BEND) / 12.0;
            }
            NoteEvent::Cc {
                controller: 1,
                value,
                ..
            } => {
                self.wheel = value as f32 / 127.0;
                self.dial.wheel = self.wheel;
            }
            NoteEvent::Cc {
                controller: 64,
                value,
                ..
            } => {
                let was = std::mem::replace(&mut self.pedal, value >= 64);
                if was && !self.pedal {
                    for v in &mut self.voices {
                        if !v.held {
                            v.gate = false;
                        }
                    }
                }
            }
            // All sound off, all notes off: what a keyboard's panic button
            // sends.
            NoteEvent::Cc {
                controller: 120 | 123,
                ..
            } => self.all_notes_off(),
            NoteEvent::ChannelPressure { value, .. } => {
                self.pressure = value as f32 / 127.0;
                self.dial.pressure = self.pressure;
            }
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => {
                let newest = self.voices[..self.count]
                    .iter_mut()
                    .filter(|v| v.held && v.key == pitch)
                    .max_by_key(|v| v.age);
                if let Some(v) = newest {
                    match which {
                        NoteExpr::Tuning => v.tune = value,
                        NoteExpr::Modulation => v.note_mod = value.clamp(0.0, 1.0),
                        NoteExpr::Pressure => v.pressure = value.clamp(0.0, 1.0),
                    }
                }
            }
            _ => {}
        }
    }

    /// The voices from `from` to `to` of the block, into `l` and `r`.
    fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        if n == 0 {
            return;
        }
        let m = n * self.times;
        let [il, ir] = &mut self.inner;
        il[..m].iter_mut().for_each(|x| *x = 0.0);
        ir[..m].iter_mut().for_each(|x| *x = 0.0);
        let open = self.dial.base > 0.0;
        // A voice that is let go of and quiet is not worked, unless the VCA is
        // held open: then every voice that has been played drones on, and the
        // first one even before.
        let mut sounding = (self.voices[..self.count].iter_mut().enumerate())
            .filter(|(k, v)| {
                let quiet = !v.gate && v.loud < 1e-6;
                !quiet || (open && (v.age > 0 || *k == 0))
            })
            .map(|(_, v)| v);
        // What is patched back into itself goes sample by sample, one voice
        // after another; the others go up to eight at a time.
        if self.plan.feedback {
            for v in sounding {
                for at in (0..m).step_by(STRETCH) {
                    let to = m.min(at + STRETCH);
                    v.run_fed_back(&self.plan, &self.dial, &mut il[at..to], &mut ir[at..to]);
                }
            }
        } else {
            loop {
                let mut voices: [_; ABREAST] = std::array::from_fn(|_| sounding.next());
                if voices[0].is_none() {
                    break;
                }
                for at in (0..m).step_by(STRETCH) {
                    let to = m.min(at + STRETCH);
                    let (l, r) = (&mut il[at..to], &mut ir[at..to]);
                    Voice::run(&mut voices, &self.plan, &self.dial, l, r);
                }
            }
        }
        self.down[0].run(&il[..m], l);
        self.down[1].run(&ir[..m], r);
    }
}

impl Plugin for Modular {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "Semi-Modular"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        // As new but for its knobs and its chances: no note still ringing, no
        // LFO where it had got to.
        let knobs = std::mem::take(&mut self.knobs);
        *self = Self {
            knobs,
            ..Self::with_chances(self.seed)
        };
        self.rate = sample_rate;
        for e in &mut self.effects {
            e.prepare(sample_rate, self.quality);
        }
        for v in &mut self.voices {
            for o in &mut v.vco {
                o.switch_on();
            }
        }
        self.requalify();
        self.apply();
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        if self.stale {
            self.apply();
        }
        let n = l.len().min(r.len());
        let mut at = 0;
        let mut i = 0;
        while at < n {
            // Up to the next note, or a stretch at most.
            let mut end = n.min(at + MAX_BLOCK);
            while i < notes.len() && (notes[i].frame() as usize) <= at {
                self.hear(&notes[i]);
                i += 1;
            }
            if let Some(e) = notes.get(i) {
                end = end.min(e.frame() as usize);
            }
            if end <= at {
                continue;
            }
            self.render(&mut l[at..end], &mut r[at..end]);
            at = end;
        }
        while i < notes.len() {
            self.hear(&notes[i]);
            i += 1;
        }
        let level = self.knob(p::LEVEL);
        let gain = 2.0 * level * level;
        for x in l[..n].iter_mut().chain(r[..n].iter_mut()) {
            *x *= gain;
        }
        // The effects, each as much as its knob and what the voices send it.
        let count = self.count.max(1) as f32;
        for slot in 0..p::FX_SLOTS {
            let sent: f32 = self.voices[..self.count]
                .iter()
                .map(|v| v.sends[slot])
                .sum::<f32>()
                / count;
            self.amounts[slot] = (self.knob(p::fx(slot, p::FX_AMOUNT)) + sent).clamp(0.0, 1.0);
            if self.effects[slot].model() == 0 {
                continue;
            }
            let silent = l[..n].iter().chain(&r[..n]).all(|x| *x == 0.0);
            if !silent {
                self.unheard[slot] = 0.0;
            } else if self.unheard[slot] > self.effects[slot].tail() + 0.1 {
                continue;
            } else {
                self.unheard[slot] += n as f32 / self.rate;
            }
            let a = self.amounts[slot];
            self.dry[0][..n].copy_from_slice(&l[..n]);
            self.dry[1][..n].copy_from_slice(&r[..n]);
            self.effects[slot].process(&mut l[..n], &mut r[..n]);
            if a < 1.0 {
                for (x, d) in l[..n].iter_mut().zip(&self.dry[0][..n]) {
                    *x = d + a * (*x - d);
                }
                for (x, d) in r[..n].iter_mut().zip(&self.dry[1][..n]) {
                    *x = d + a * (*x - d);
                }
            }
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        p::infos(|id| self.knob(id))
    }

    fn set_param(&mut self, id: u32, value: f32) {
        if let Some(k) = self.knobs.get_mut(id as usize) {
            if *k != value {
                *k = value;
                self.stale = true;
            }
        }
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        // A pedal whose release will not come now, as the transport has
        // stopped, would hold every note played after.
        self.pedal = false;
        self.keys.clear();
        for v in &mut self.voices {
            v.held = false;
            v.gate = false;
        }
    }
}

#[cfg(test)]
mod tests;
