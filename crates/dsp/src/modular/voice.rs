//! **One voice**: a whole copy of the panel, made one sample at a time.
//!
//! What every module reads is worked out by [`Plan`] when a cable or a knob
//! changes: which modules anything listens to (the others are not made at
//! all), which of each oscillator's outputs are wanted, and whether anything
//! before the filter listens to the filter or the VCA. If nothing does, the
//! voice makes everything up to the filter for a stretch of samples, filters
//! the stretch in one call, then makes the VCA; if something does, it goes
//! round all three a sample at a time, as a feedback patch needs.

use super::jacks::{inp, out, Feed, Normal, Patch};
use super::params as p;
use super::parts::{self, Env, Func, Lfo, SampleHold, Slew};
use crate::analog::filters::{Filter, Job};
use crate::analog::osc::{self, noise::Noise, Drive, Osc, N_OUTS};
use crate::synth::fast;

/// The longest stretch the filter is given at once.
pub const STRETCH: usize = 64;

/// The modules, for what is listened to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Module {
    Lfo1,
    Lfo2,
    Env1,
    Env2,
    Func,
    Noise,
    Sh,
    Slew,
    AttA,
    AttB,
    Mult,
    Vco1,
    Vco2,
    Ring,
    Mixer,
    Folder,
    Filter,
    Vca,
}

pub const MODULES: usize = 18;

/// Which module an output is on; the keys' are always made.
pub fn module_of(o: u8) -> Option<Module> {
    use Module::*;
    Some(match o {
        out::LFO1 => Lfo1,
        out::LFO2 => Lfo2,
        out::ENV1 => Env1,
        out::ENV2 => Env2,
        out::FUNC => Func,
        out::NOISE => Noise,
        out::SH => Sh,
        out::SLEW => Slew,
        out::ATT_A => AttA,
        out::ATT_B => AttB,
        out::MULT => Mult,
        o if (out::VCO1..out::VCO1 + 5).contains(&o) => Vco1,
        o if (out::VCO2..out::VCO2 + 5).contains(&o) => Vco2,
        out::RING => Ring,
        out::MIXER => Mixer,
        out::FOLDER => Folder,
        out::FILTER => Filter,
        out::VCA => Vca,
        _ => return None,
    })
}

/// The inputs a module reads, and the knob that must not be at 0 for it to
/// matter (none if it always does).
fn inputs(m: Module) -> &'static [(u8, Option<u32>)] {
    use Module::*;
    const V1: u32 = p::VCO1;
    const V2: u32 = p::VCO2;
    match m {
        Lfo1 => &[(inp::LFO1_RATE, None)],
        Lfo2 => &[(inp::LFO2_RATE, None)],
        Env1 => &[(inp::ENV1_GATE, None)],
        Env2 => &[(inp::ENV2_GATE, None)],
        Func => &[(inp::FUNC_TRIG, None)],
        Noise => &[],
        Sh => &[(inp::SH_IN, None), (inp::SH_CLOCK, None)],
        Slew => &[(inp::SLEW_IN, None)],
        AttA => &[(inp::ATT_A, Some(p::ATT_A))],
        AttB => &[(inp::ATT_B, Some(p::ATT_B))],
        Mult => &[(inp::MULT, None)],
        Vco1 => &[
            (inp::VCO1, None),
            (inp::VCO1 + 1, Some(V1 + p::LIN_FM)),
            (inp::VCO1 + 2, Some(V1 + p::EXP_FM)),
            (inp::VCO1 + 3, Some(V1 + p::PWM)),
            (inp::VCO1 + 4, Some(V1 + p::SYNC)),
        ],
        Vco2 => &[
            (inp::VCO2, None),
            (inp::VCO2 + 1, Some(V2 + p::LIN_FM)),
            (inp::VCO2 + 2, Some(V2 + p::EXP_FM)),
            (inp::VCO2 + 3, Some(V2 + p::PWM)),
            (inp::VCO2 + 4, Some(V2 + p::SYNC)),
        ],
        Ring => &[(inp::RING_A, None), (inp::RING_B, None)],
        Mixer => &[
            (inp::MIX, Some(p::MIX)),
            (inp::MIX + 1, Some(p::MIX + 1)),
            (inp::MIX + 2, Some(p::MIX + 2)),
            (inp::MIX + 3, Some(p::MIX + 3)),
            (inp::MIX + 4, Some(p::MIX + 4)),
            (inp::MIX + 5, Some(p::MIX + 5)),
        ],
        Folder => &[(inp::FOLD_IN, None), (inp::FOLD_CV, None)],
        Filter => &[
            (inp::FILTER_IN, None),
            (inp::CUTOFF, Some(p::FILTER_ENV)),
            (inp::CUTOFF + 1, Some(p::FILTER_LFO)),
            (inp::CUTOFF + 2, Some(p::FILTER_KEY)),
            (inp::RESONANCE, None),
        ],
        Vca => &[(inp::VCA_IN, None), (inp::VCA_CV, None)],
    }
}

const ALL_MODULES: [Module; MODULES] = {
    use Module::*;
    [
        Lfo1, Lfo2, Env1, Env2, Func, Noise, Sh, Slew, AttA, AttB, Mult, Vco1, Vco2, Ring, Mixer,
        Folder, Filter, Vca,
    ]
};

/// What the voices do with the patch as it is: worked out between blocks.
#[derive(Clone, Debug)]
pub struct Plan {
    pub patch: Patch,
    /// Where each input reads from, worked out once.
    routes: [Route; inp::COUNT],
    /// Whether anything is plugged into the effects' sends or the pan.
    sends: bool,
    pub need: [bool; MODULES],
    /// Which outputs of each oscillator are wanted.
    pub wants: [osc::Wanted; 2],
    /// Something before the filter listens to the filter or the VCA.
    pub feedback: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self::new(Patch::default(), &|_| 1.0)
    }
}

/// Where an input reads from: one of a voice's [`SLOTS`] when nothing is
/// plugged in, or `len` cables from `start` when something is.
#[derive(Clone, Copy, Debug, Default)]
struct Route {
    from: u8,
    start: u8,
    len: u8,
}

/// A voice's outputs, and after them what a normal can be that is not an
/// output: a steady one and each oscillator's main wave. Slot 0 is always 0.
/// There are 256 so that a `u8` never reads past the end.
const SLOTS: usize = 256;
const ONE: usize = out::COUNT;
const MAIN: usize = out::COUNT + 1;

impl Plan {
    fn routes(patch: &Patch) -> [Route; inp::COUNT] {
        let mut routes = [Route::default(); inp::COUNT];
        for (i, r) in routes.iter_mut().enumerate() {
            *r = match patch.feeds[i] {
                Feed::Normal(Normal::Jack(o)) => Route {
                    from: o,
                    ..Route::default()
                },
                Feed::Normal(Normal::Main(v)) => Route {
                    from: (MAIN + v as usize) as u8,
                    ..Route::default()
                },
                Feed::Normal(Normal::One) => Route {
                    from: ONE as u8,
                    ..Route::default()
                },
                Feed::Normal(_) => Route::default(),
                Feed::Cables { start, len } => Route {
                    from: 0,
                    start,
                    len,
                },
            };
        }
        routes
    }

    /// Whether input `i` can hear anything at all.
    #[inline]
    fn live(&self, i: u8) -> bool {
        let r = self.routes[i as usize];
        r.len > 0 || r.from != 0
    }
}

impl Plan {
    /// From the patch and the knobs. Allocates nothing.
    pub fn new(patch: Patch, knob: &impl Fn(u32) -> f32) -> Self {
        let mut need = [false; MODULES];
        let mut wants = [0u8; 2];
        need[Module::Vca as usize] = true;
        need[Module::Filter as usize] = true;
        let live = |i: u8, gate: Option<u32>| gate.is_none_or(|k| knob(k) != 0.0) || i == 0;
        // Until nothing new is listened to.
        loop {
            let mut more = false;
            let mut hear = |o: u8, need: &mut [bool; MODULES], wants: &mut [u8; 2]| {
                if let Some(m) = module_of(o) {
                    if !need[m as usize] {
                        need[m as usize] = true;
                        more = true;
                    }
                    for (v, first) in [out::VCO1, out::VCO2].into_iter().enumerate() {
                        if (first..first + 5).contains(&o) {
                            wants[v] |= 1 << (o - first);
                        }
                    }
                }
            };
            for m in ALL_MODULES {
                if !need[m as usize] {
                    continue;
                }
                for &(i, gate) in inputs(m) {
                    if !live(i, gate) {
                        continue;
                    }
                    match patch.feeds[i as usize] {
                        Feed::Normal(Normal::Main(v)) => {
                            let wave = knob(p::vco(v as usize, p::WAVE)) as u8;
                            hear(
                                [out::VCO1, out::VCO2][v as usize] + wave.min(3),
                                &mut need,
                                &mut wants,
                            );
                        }
                        _ => patch.reads(i, |o| hear(o, &mut need, &mut wants)),
                    }
                }
            }
            // The effects and the pan listen whatever the voice does.
            for i in [inp::FX, inp::FX + 1, inp::FX + 2, inp::PAN] {
                patch.reads(i, |o| hear(o, &mut need, &mut wants));
            }
            if !more {
                break;
            }
        }
        // The oscillators' main waves, for the ring and the other one's FM,
        // are listened to through `Main` above; the second's sync through the
        // first's reset needs nothing made.
        let mut feedback = false;
        for m in ALL_MODULES {
            if !need[m as usize] || m == Module::Vca {
                continue;
            }
            for &(i, gate) in inputs(m) {
                if live(i, gate) {
                    patch.reads(i, |o| feedback |= o == out::FILTER || o == out::VCA);
                }
            }
        }
        let sends = [inp::FX, inp::FX + 1, inp::FX + 2, inp::PAN]
            .into_iter()
            .any(|i| patch.patched(i));
        Self {
            routes: Self::routes(&patch),
            sends,
            patch,
            need,
            wants,
            feedback,
        }
    }

    #[inline]
    pub fn needs(&self, m: Module) -> bool {
        self.need[m as usize]
    }
}

/// The knobs as the voices use them, in their units: worked out between
/// blocks.
#[derive(Clone, Debug, Default)]
pub struct Dial {
    pub rate: f32,
    /// Each oscillator's offset in octaves, wave, width, and how far each of
    /// its inputs moves it.
    pub shift: [f32; 2],
    pub wave: [u8; 2],
    pub width: [f32; 2],
    pub pwm: [f32; 2],
    pub lin: [f32; 2],
    pub exp: [f32; 2],
    pub sync: [u8; 2],
    pub mix: [f32; 6],
    pub drive: f32,
    pub ring: u8,
    pub leak: f32,
    /// How much of the VCA's bleed is left a sample after the key is let go.
    pub sleep: f32,
    pub fold: f32,
    pub symmetry: f32,
    pub fold_kind: u8,
    pub folding: bool,
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_drive: f32,
    pub env_amt: f32,
    pub lfo_amt: f32,
    pub key_amt: f32,
    pub exp_vca: bool,
    pub velocity: f32,
    pub base: f32,
    pub lfo_inc: [f32; 2],
    pub lfo_shape: [u8; 2],
    pub att: [f32; 2],
    pub vibrato: f32,
    pub bend: f32,
    pub wheel: f32,
    pub pressure: f32,
    /// The glide: per sample, how much of the way (RC) or 0 for none; and
    /// whether it is linear, with its time in samples.
    pub glide_k: f32,
    pub linear_glide: bool,
    pub glide_samples: f32,
}

/// One voice.
#[derive(Clone, Debug)]
pub struct Voice {
    /// What each output jack has on it now.
    pub out: [f32; SLOTS],
    /// The pan's gains while nothing moves it.
    gains: [f32; 2],
    pub vco: [Osc; 2],
    noise: Noise,
    lfo: [Lfo; 2],
    pub env: [Env; 2],
    pub func: Func,
    sh: SampleHold,
    pub slew: Slew,
    pub filter: Filter,
    fold_last: f32,
    sync_last: [f32; 2],
    // -- the note --
    pub key: u8,
    pub held: bool,
    pub gate: bool,
    /// Struck again while its gate was up, by a key struck again or a second
    /// note of one pitch, or let go and struck on one sample: the gate goes
    /// down for a sample, so that what waits for it to rise, the envelopes
    /// first, begins again.
    regate: bool,
    /// Whether the gate was up at the last sample.
    was_up: bool,
    pub velocity: f32,
    /// Where the pitch is, in octaves from middle C, and where it is going.
    pub pitch: f32,
    pub target: f32,
    glide_step: f32,
    /// The note's own bend, in semitones, and modulation.
    pub tune: f32,
    pub note_mod: f32,
    pub chance: f32,
    /// When it was struck, to find the oldest.
    pub age: u64,
    /// 1 while a key is down, falling away after: how much the VCA bleeds.
    /// A real one bleeds for ever, but an instrument that never falls silent
    /// is never at rest.
    awake: f32,
    /// How loud it has been lately, to find a quiet one.
    pub loud: f32,
    pub pan: f32,
    /// What it sends to the effects and its pan, this sample.
    pub sends: [f32; 4],
    // -- a stretch --
    filter_in: [f32; STRETCH],
    cut: [f32; STRETCH],
    res: [f32; STRETCH],
}

impl Voice {
    pub fn new(seed: u32) -> Self {
        let mut vco = [Osc::new(), Osc::new()];
        vco[1].set_model(1);
        Self {
            out: rested(),
            gains: [0.0; 2],
            vco,
            noise: Noise::new(seed.wrapping_add(17)),
            lfo: [
                Lfo::new(seed.wrapping_add(3)),
                Lfo::new(seed.wrapping_add(5)),
            ],
            env: Default::default(),
            func: Func::default(),
            sh: SampleHold::default(),
            slew: Slew::default(),
            filter: Filter::new(),
            fold_last: 0.0,
            sync_last: [0.0; 2],
            key: 60,
            held: false,
            gate: false,
            regate: false,
            was_up: false,
            velocity: 0.0,
            pitch: 0.0,
            target: 0.0,
            glide_step: 0.0,
            tune: 0.0,
            note_mod: 0.0,
            chance: 0.0,
            age: 0,
            awake: 0.0,
            loud: 0.0,
            pan: 0.0,
            sends: [0.0; 4],
            filter_in: [0.0; STRETCH],
            cut: [0.0; STRETCH],
            res: [0.0; STRETCH],
        }
    }

    pub fn prepare(&mut self, rate: f32) {
        self.noise.prepare(rate);
    }

    /// A new note: `glide` whether it slides from where the last one was.
    pub fn strike(
        &mut self,
        key: u8,
        velocity: f32,
        chance: f32,
        glide: bool,
        dial: &Dial,
        lfo_key: [bool; 2],
    ) {
        self.key = key;
        self.held = true;
        self.regate = self.was_up;
        self.gate = true;
        self.velocity = velocity;
        self.chance = chance;
        self.tune = 0.0;
        self.note_mod = 0.0;
        self.set_target(key, glide, dial);
        for (l, &k) in self.lfo.iter_mut().zip(&lfo_key) {
            if k {
                l.phase = 0.0;
            }
        }
    }

    /// The pitch goes to `key`, sliding if asked and there is a glide.
    pub fn set_target(&mut self, key: u8, glide: bool, dial: &Dial) {
        self.key = key;
        self.target = (key as f32 - 60.0) / 12.0;
        if !glide || dial.glide_k >= 1.0 {
            self.pitch = self.target;
            self.glide_step = 0.0;
        } else if dial.linear_glide {
            self.glide_step = (self.target - self.pitch) / dial.glide_samples.max(1.0);
        }
    }

    /// Everything goes back to rest, at once.
    pub fn silence(&mut self) {
        self.gate = false;
        self.held = false;
        for e in &mut self.env {
            e.reset();
        }
        self.func.reset();
        self.filter.reset();
        self.out = rested();
        self.loud = 0.0;
    }

    #[inline]
    fn input(&self, plan: &Plan, i: u8) -> f32 {
        let r = plan.routes[i as usize];
        if r.len == 0 {
            return self.out[r.from as usize];
        }
        let mut sum = 0.0;
        let cables = &plan.patch.cables[r.start as usize..(r.start + r.len) as usize];
        for &(o, amount) in cables {
            sum += self.out[o as usize] * amount;
        }
        sum
    }

    /// Makes `n` samples (at most [`STRETCH`]) into `l` and `r`, added.
    pub fn run(&mut self, plan: &Plan, dial: &Dial, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        self.gains = gains(self.pan);
        if plan.feedback {
            for i in 0..n {
                self.before(plan, dial, 0);
                let (x, c, q) = (self.filter_in[0], self.cut[0], self.res[0]);
                let mut y = [x];
                self.filter.process(&mut y, &[c], &[q], dial.filter_drive);
                self.out[out::FILTER as usize] = y[0];
                let v = self.after(plan, dial);
                self.put(plan, v, &mut l[i], &mut r[i]);
            }
        } else {
            self.up_to_filter(plan, dial, n);
            let mut y = self.filter_in;
            self.filter.process(
                &mut y[..n],
                &self.cut[..n],
                &self.res[..n],
                dial.filter_drive,
            );
            self.from_filter(plan, dial, &y, l, r);
        }
    }

    /// Two voices at once, where neither is patched back into itself: what
    /// [`run`](Self::run) makes of the first and then of the second.
    pub fn run_two(
        [a, b]: [&mut Voice; 2],
        plan: &Plan,
        dial: &Dial,
        l: &mut [f32],
        r: &mut [f32],
    ) {
        let n = l.len();
        for v in [&mut *a, &mut *b] {
            v.gains = gains(v.pan);
            v.up_to_filter(plan, dial, n);
        }
        let (mut y, mut z) = (a.filter_in, b.filter_in);
        let (one, two) = (
            Job {
                io: &mut y[..n],
                cutoff: &a.cut[..n],
                resonance: &a.res[..n],
            },
            Job {
                io: &mut z[..n],
                cutoff: &b.cut[..n],
                resonance: &b.res[..n],
            },
        );
        Filter::beside(
            [(&mut a.filter, one), (&mut b.filter, two)],
            dial.filter_drive,
        );
        a.from_filter(plan, dial, &y, l, r);
        b.from_filter(plan, dial, &z, l, r);
    }

    fn up_to_filter(&mut self, plan: &Plan, dial: &Dial, n: usize) {
        for i in 0..n {
            self.before(plan, dial, i);
        }
    }

    fn from_filter(
        &mut self,
        plan: &Plan,
        dial: &Dial,
        y: &[f32; STRETCH],
        l: &mut [f32],
        r: &mut [f32],
    ) {
        for (y, (l, r)) in y.iter().zip(l.iter_mut().zip(r)) {
            self.out[out::FILTER as usize] = *y;
            let v = self.after(plan, dial);
            self.put(plan, v, l, r);
        }
    }

    #[inline]
    fn put(&mut self, plan: &Plan, v: f32, l: &mut f32, r: &mut f32) {
        self.loud += 0.001 * (v.abs() - self.loud);
        if plan.sends {
            self.gains = gains(self.pan + self.sends[3]);
        }
        *l += v * self.gains[0];
        *r += v * self.gains[1];
    }

    /// Everything before the filter, for sample `i` of the stretch.
    #[inline]
    fn before(&mut self, plan: &Plan, dial: &Dial, i: usize) {
        // The keys.
        if self.glide_step != 0.0 {
            self.pitch += self.glide_step;
            if (self.glide_step > 0.0) == (self.pitch >= self.target) {
                self.pitch = self.target;
                self.glide_step = 0.0;
            }
        } else if !dial.linear_glide && self.pitch != self.target {
            self.pitch += dial.glide_k * (self.target - self.pitch);
            if (self.pitch - self.target).abs() < 1e-5 {
                self.pitch = self.target;
            }
        }
        let vibrato = dial.wheel * dial.vibrato * self.out[out::LFO2 as usize] / 12.0;
        let o = &mut self.out;
        o[out::PITCH as usize] = self.pitch + dial.bend + self.tune / 12.0 + vibrato;
        let gate = self.gate && !std::mem::take(&mut self.regate);
        self.was_up = gate;
        o[out::GATE as usize] = if gate { 1.0 } else { 0.0 };
        o[out::VELOCITY as usize] = self.velocity;
        o[out::PRESSURE as usize] = dial.pressure;
        o[out::WHEEL as usize] = dial.wheel;
        o[out::NOTE_MOD as usize] = self.note_mod;
        o[out::CHANCE as usize] = self.chance;
        // What moves things.
        for (k, m) in [Module::Lfo1, Module::Lfo2].into_iter().enumerate() {
            if plan.needs(m) {
                let rate = inp::LFO1_RATE + k as u8;
                let mut inc = dial.lfo_inc[k];
                if plan.live(rate) {
                    inc *= fast::exp2(4.0 * self.input(plan, rate));
                }
                self.out[(out::LFO1 + k as u8) as usize] = self.lfo[k].tick(inc, dial.lfo_shape[k]);
            }
        }
        for (k, m) in [Module::Env1, Module::Env2].into_iter().enumerate() {
            if plan.needs(m) {
                let gate = self.input(plan, inp::ENV1_GATE + k as u8) > 0.5;
                self.out[(out::ENV1 + k as u8) as usize] = self.env[k].tick(gate);
            }
        }
        if plan.needs(Module::Func) {
            let t = self.input(plan, inp::FUNC_TRIG) > 0.5;
            self.out[out::FUNC as usize] = self.func.tick(t);
        }
        if plan.needs(Module::Noise) {
            self.out[out::NOISE as usize] = self.noise.tick() * 2.5;
        }
        if plan.needs(Module::Sh) {
            let (x, c) = (
                self.input(plan, inp::SH_IN),
                self.input(plan, inp::SH_CLOCK),
            );
            self.out[out::SH as usize] = self.sh.tick(x, c);
        }
        if plan.needs(Module::Slew) {
            let x = self.input(plan, inp::SLEW_IN);
            self.out[out::SLEW as usize] = self.slew.tick(x);
        }
        if plan.needs(Module::AttA) {
            self.out[out::ATT_A as usize] = self.input(plan, inp::ATT_A) * dial.att[0];
        }
        if plan.needs(Module::AttB) {
            self.out[out::ATT_B as usize] = self.input(plan, inp::ATT_B) * dial.att[1];
        }
        if plan.needs(Module::Mult) {
            self.out[out::MULT as usize] = self.input(plan, inp::MULT);
        }
        // The oscillators.
        for (v, m) in [Module::Vco1, Module::Vco2].into_iter().enumerate() {
            if !plan.needs(m) {
                continue;
            }
            let base = [inp::VCO1, inp::VCO2][v];
            let pitch = self.input(plan, base + inp::PITCH) + dial.shift[v];
            let mut d = Drive {
                pitch,
                ..Drive::default()
            };
            if dial.exp[v] != 0.0 {
                d.pitch += 2.0 * dial.exp[v] * self.input(plan, base + inp::EXP_FM);
            }
            if dial.lin[v] != 0.0 {
                d.linear = dial.lin[v] * self.input(plan, base + inp::LIN_FM);
            }
            d.width = dial.width[v];
            if dial.pwm[v] != 0.0 {
                d.width += 0.5 * dial.pwm[v] * self.input(plan, base + inp::PWM);
            }
            if dial.sync[v] != 0 {
                d.soft = dial.sync[v] == 2;
                d.sync = match plan.patch.feeds[(base + inp::SYNC) as usize] {
                    Feed::Normal(Normal::Reset) => self.vco[0].reset_ago(),
                    Feed::Normal(_) => -1.0,
                    _ => {
                        // A rise through 0 of whatever is plugged in.
                        let x = self.input(plan, base + inp::SYNC);
                        let last = std::mem::replace(&mut self.sync_last[v], x);
                        if last <= 0.0 && x > 0.0 {
                            (x / (x - last)).clamp(0.0, 1.0)
                        } else {
                            -1.0
                        }
                    }
                };
            }
            let y = self.vco[v].tick(&d, plan.wants[v]);
            let first = [out::VCO1, out::VCO2][v] as usize;
            self.out[first..first + N_OUTS].copy_from_slice(&y);
            self.out[MAIN + v] = y[dial.wave[v] as usize];
        }
        if plan.needs(Module::Ring) {
            let (a, b) = (self.input(plan, inp::RING_A), self.input(plan, inp::RING_B));
            self.out[out::RING as usize] = parts::ring(a, b, dial.ring, dial.leak);
        }
        // The mixer, the folder, and what goes to the filter.
        let mut sum = 0.0;
        for (c, &level) in dial.mix.iter().enumerate() {
            if level != 0.0 {
                sum += level * self.input(plan, inp::MIX + c as u8);
            }
        }
        self.out[out::MIXER as usize] = parts::overdrive(sum, dial.drive);
        let x = self.input(plan, inp::FOLD_IN);
        self.out[out::FOLDER as usize] = if dial.folding || plan.patch.patched(inp::FOLD_CV) {
            let amount = (dial.fold + self.input(plan, inp::FOLD_CV)).clamp(0.0, 1.5);
            let g = 1.0 + 9.0 * amount;
            parts::fold(x * g + dial.symmetry, &mut self.fold_last, dial.fold_kind)
        } else {
            x
        };
        self.filter_in[i] = self.input(plan, inp::FILTER_IN);
        let mut octaves = 0.0;
        if dial.env_amt != 0.0 {
            octaves += 6.0 * dial.env_amt * self.input(plan, inp::CUTOFF);
        }
        if dial.lfo_amt != 0.0 {
            octaves += 3.0 * dial.lfo_amt * self.input(plan, inp::CUTOFF + 1);
        }
        if dial.key_amt != 0.0 {
            octaves += dial.key_amt * self.input(plan, inp::CUTOFF + 2);
        }
        self.cut[i] =
            (dial.cutoff * fast::exp2(octaves.clamp(-12.0, 12.0))).clamp(10.0, 0.45 * dial.rate);
        self.res[i] = (dial.resonance + self.input(plan, inp::RESONANCE)).clamp(0.0, 1.0);
    }

    /// The VCA and what is sent on, once the filter has spoken.
    #[inline]
    fn after(&mut self, plan: &Plan, dial: &Dial) -> f32 {
        let x = self.input(plan, inp::VCA_IN);
        let cv = self.input(plan, inp::VCA_CV).max(0.0);
        let cv = cv * (1.0 - dial.velocity + dial.velocity * self.velocity);
        let shaped = if dial.exp_vca {
            // 60 dB over the travel.
            (fast::exp2(10.0 * (cv.min(1.2) - 1.0)) - 0.000_976_6).max(0.0) / (1.0 - 0.000_976_6)
        } else {
            cv
        };
        match self.gate {
            true => self.awake = 1.0,
            false => self.awake *= dial.sleep,
        }
        let leak = dial.leak * 0.03 * self.awake;
        let y = parts::vca(x, (shaped + dial.base).min(1.5), leak);
        self.out[out::VCA as usize] = y;
        if plan.sends {
            for k in 0..self.sends.len() {
                self.sends[k] = self.input(plan, inp::FX + k as u8);
            }
        }
        y
    }
}

/// A voice's slots as they are before it has made anything.
fn rested() -> [f32; SLOTS] {
    let mut out = [0.0; SLOTS];
    out[ONE] = 1.0;
    out
}

/// Equal power, near enough, from -1 (left) to 1 (right).
fn gains(pan: f32) -> [f32; 2] {
    let pan = pan.clamp(-1.0, 1.0);
    let a = 0.5 * (1.0 - pan);
    let b = 0.5 * (1.0 + pan);
    [(a * (2.0 - a)).sqrt(), (b * (2.0 - b)).sqrt()]
}
