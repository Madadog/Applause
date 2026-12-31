//! **A voice**: one note, its envelopes and LFOs, and its spectrum, worked
//! out once a frame from the layers, shaped partial by partial and handed to
//! the [`Engine`].
//!
//! # Once a frame
//!
//! 1. **The layers**: one, two or four spectra from [`super::sources`], each
//!    kept until what it depends on changes, mixed by where the morph stands
//!    (across between two; across and up between four). Their levels mix as
//!    amplitudes, their partials' frequencies as a weighted mean, so a morph
//!    from a bell to a saw slides the bell's partials onto the harmonics.
//! 2. **The formant**: the mixed spectrum read further up or down its own
//!    partials, which moves its peaks and dips and leaves the pitch.
//! 3. **Each partial**: stretched (its multiple raised to a power), shifted
//!    (a constant added: a frequency shifter's inharmonic sound), odd or even
//!    ones taken down, tilted by so many dB an octave, through both filters at
//!    its own frequency, and dying away in its own time, the higher sooner.
//! 4. **Blur and freeze**: each partial following what it was told slowly, or
//!    not at all.
//! 5. **Breath, unison and stereo**: some of each partial's power made noise
//!    around it; each partial as one to eight copies, detuned in cents and
//!    spread out; each copy panned by whether its partial is odd or even, by a
//!    place of its own, and by its copy.
//! 6. **Noise**: the breath, and two bands of their own, each with an
//!    envelope, as a spectrum of power for the noise's own transform.
//!
//! # Once every 32 samples
//!
//! The modulation: envelopes 2 and 3, the LFOs, the matrix, and the pitch,
//! which the engine then draws sample by sample as a line from one reading to
//! the next. The amplitude envelope runs every sample.

use super::draw::Drawn;
use super::engine::{Engine, Tools, CHUNK};
use super::filters::{Filter, Ready as FilterReady, Type};
use super::modulate::{cents, Adsr, Dest, Env, Lfo, Source};
use super::params::{param as p, Values};
use super::quality::{Setup, PARTIALS};
use super::rough::{chance, exp2, log2, sin_turns};
use super::sources::{self, Kind};

/// Partials an editor is shown the levels of.
pub const SHOWN: usize = 64;

/// Everything comes out this much quieter, so that a sawtooth of 64 partials,
/// struck hard, is about −20 dB before the volume.
const SCALE: f32 = 0.25;

/// Middle C, which the key follows from.
const MIDDLE: f32 = 261.63;

/// The envelopes' numbers at the rate: worked out when a parameter changes.
pub struct Envelopes {
    pub amp: Adsr,
    pub env2: Adsr,
    pub env3: Adsr,
    pub air: Adsr,
    pub chiff: Adsr,
}

impl Envelopes {
    pub fn new(v: &Values, rate: f32) -> Envelopes {
        let chunk = CHUNK as f32;
        let env = |at: u32| {
            Adsr::new(
                v.get(at),
                v.get(at + 1),
                v.get(at + 2),
                v.get(at + 3),
                rate,
                chunk,
            )
        };
        Envelopes {
            amp: Adsr::new(
                v.get(p::ATTACK),
                v.get(p::AMP_DECAY),
                v.get(p::SUSTAIN),
                v.get(p::RELEASE),
                rate,
                1.0,
            ),
            env2: env(p::ENV),
            env3: env(p::ENV + 4),
            air: Adsr::new(
                v.get(p::AIR_ATTACK),
                1.0,
                1.0,
                v.get(p::AIR_RELEASE),
                rate,
                chunk,
            ),
            chiff: Adsr::new(
                0.0005,
                v.get(p::CHIFF_DECAY),
                0.0,
                v.get(p::CHIFF_DECAY),
                rate,
                chunk,
            ),
        }
    }
}

/// What every voice reads.
pub struct Shared<'a> {
    pub values: &'a Values,
    pub drawn: &'a Drawn,
    /// Which drawing that is: a new one is a new number.
    pub edition: u32,
    pub envelopes: &'a Envelopes,
    pub rate: f32,
    pub wheel: f32,
    pub pressure: f32,
    /// The bend, −1 to 1.
    pub bend: f32,
}

/// What a layer's spectrum was made from, so it is made again only when that
/// changes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    kind: Kind,
    which: usize,
    shape: f32,
    position: f32,
    count: usize,
    edition: u32,
}

struct Layer {
    amp: Vec<f32>,
    ratio: Vec<f32>,
    made: Option<Made>,
}

impl Layer {
    fn new() -> Layer {
        Layer {
            amp: vec![0.0; PARTIALS],
            ratio: (1..=PARTIALS).map(|k| k as f32).collect(),
            made: None,
        }
    }
}

pub struct Voice {
    pub engine: Engine,
    /// Which of the three qualities it was begun at.
    pub quality: usize,
    pub note: u8,
    pub velocity: f32,
    /// Its key is down.
    pub down: bool,
    /// Its key was let go while the pedal was down.
    pub sustained: bool,
    /// When it began, for choosing which to take for a new note.
    pub born: u64,
    pub active: bool,
    /// The note's own bend, in semitones, and its own modulation.
    pub tune: f32,
    pub modulation: f32,
    /// How hard its own key is pressed, `[0, 1]`: the most of this and of the
    /// whole keyboard's counts.
    pub pressure: f32,
    seed: u32,
    chance: f32,
    amp: Env,
    env2: Env,
    env3: Env,
    air: Env,
    chiff: Env,
    lfo: [Lfo; 2],
    vibrato: f32,
    /// Seconds since the note began, and those the partials have been
    /// dying (which a freeze stops).
    seconds: f32,
    dying: f32,
    /// Semitones the glide still has to go, and the seconds it has to go
    /// them in.
    glide: f32,
    glide_left: f32,
    till_control: usize,
    hz: f32,
    next_hz: f32,
    gain: f32,
    next_gain: f32,
    mods: [f32; Dest::COUNT],
    layers: [Layer; 4],
    amp_mix: Vec<f32>,
    ratio_mix: Vec<f32>,
    spare: Vec<f32>,
    held_amp: Vec<f32>,
    held_ratio: Vec<f32>,
    power: Vec<f32>,
    /// The air's and the chiff's.
    humps: [Hump; 2],
    noisy: bool,
    first: bool,
    /// What the partials are now, for an editor to show.
    pub shown: [f32; SHOWN],
    pub count: usize,
    pub morph: [f32; 2],
    pub vowel: f32,
    pub cutoffs: [f32; 2],
    /// How much is left of a note being cut off, from 1 down to nothing, and
    /// how far it goes in a sample: 0 when it is not being cut.
    fade: f32,
    fade_step: f32,
}

/// A hump of noise: how much of it there is in each bin, and what that comes to.
/// Its bins are worked out again only when it has moved.
struct Hump {
    /// The bin its middle is at, how narrow it is, and how many bins there are.
    place: (f32, f32, usize),
    shape: Vec<f32>,
    sum: f32,
}

impl Hump {
    fn new(most: usize) -> Hump {
        Hump {
            place: (0.0, 0.0, 0),
            shape: vec![0.0; most],
            sum: 0.0,
        }
    }

    /// Have it there: in all bins but the first, which is what does not sound.
    fn is_at(&mut self, bin: f32, narrow: f32, bins: usize) {
        if self.place == (bin, narrow, bins) {
            return;
        }
        self.place = (bin, narrow, bins);
        for (j, to) in self.shape[..bins].iter_mut().enumerate().skip(1) {
            let x = log2(j as f32 / bin) * narrow;
            *to = exp2(-x * x);
        }
        self.sum = self.shape[1..bins].iter().sum();
    }
}

impl Voice {
    pub fn new(rate: f32) -> Voice {
        let most_hop = Setup::of(super::quality::Quality::Eco, rate).hop;
        Voice {
            engine: Engine::new(rate),
            quality: 1,
            note: 60,
            velocity: 1.0,
            down: false,
            sustained: false,
            born: 0,
            active: false,
            tune: 0.0,
            modulation: 0.0,
            pressure: 0.0,
            seed: 1,
            chance: 0.0,
            amp: Env::default(),
            env2: Env::default(),
            env3: Env::default(),
            air: Env::default(),
            chiff: Env::default(),
            lfo: [Lfo::default(); 2],
            vibrato: 0.0,
            seconds: 0.0,
            dying: 0.0,
            glide: 0.0,
            glide_left: 0.0,
            till_control: 0,
            hz: 261.63,
            next_hz: 261.63,
            gain: 0.0,
            next_gain: 0.0,
            mods: [0.0; Dest::COUNT],
            layers: [Layer::new(), Layer::new(), Layer::new(), Layer::new()],
            amp_mix: vec![0.0; PARTIALS],
            ratio_mix: vec![0.0; PARTIALS],
            spare: vec![0.0; PARTIALS],
            held_amp: vec![0.0; PARTIALS],
            held_ratio: vec![0.0; PARTIALS],
            power: vec![0.0; most_hop + 1],
            humps: [Hump::new(most_hop + 1), Hump::new(most_hop + 1)],
            noisy: false,
            first: true,
            shown: [0.0; SHOWN],
            count: 0,
            morph: [0.0; 2],
            vowel: 0.0,
            cutoffs: [0.0; 2],
            fade: 1.0,
            fade_step: 0.0,
        }
    }

    /// Begin `note` afresh, gliding from `glide` semitones away.
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        sh: &Shared,
        setup: Setup,
        quality: usize,
        note: u8,
        velocity: f32,
        born: u64,
        seed: u32,
        glide: f32,
    ) {
        let v = sh.values;
        let unison = (v.get(p::UNISON) as usize).clamp(1, 8);
        let partials = (v.get(p::PARTIALS) as usize).max(1);
        let mode = v.pick(p::PHASES);
        self.engine.start(
            setup,
            |c| {
                let (k, u) = (c / unison, c % unison);
                let random = chance(seed ^ (c as u32).wrapping_mul(0x9e37_79b9));
                match (mode, u) {
                    (0, 0) => 0.0,
                    // M. R. Schroeder's phases, which keep the peaks of a
                    // full spectrum as low as they go.
                    (2, 0) => {
                        let k = (k + 1) as f32;
                        k * k / (2.0 * partials as f32)
                    }
                    _ => random,
                }
            },
            seed,
        );
        self.quality = quality;
        self.note = note;
        self.velocity = velocity;
        self.down = true;
        self.sustained = false;
        self.born = born;
        self.active = true;
        self.tune = 0.0;
        (self.modulation, self.pressure) = (0.0, 0.0);
        self.seed = seed;
        self.chance = 2.0 * chance(seed ^ 0x51ed) - 1.0;
        for e in [
            &mut self.amp,
            &mut self.env2,
            &mut self.env3,
            &mut self.air,
            &mut self.chiff,
        ] {
            *e = Env::default();
            e.strike();
        }
        for (n, l) in self.lfo.iter_mut().enumerate() {
            l.start(seed.wrapping_add(n as u32));
        }
        for l in &mut self.layers {
            l.made = None;
        }
        self.vibrato = 0.0;
        self.seconds = 0.0;
        self.dying = 0.0;
        self.set_glide(sh, glide);
        self.till_control = 0;
        self.mods = [0.0; Dest::COUNT];
        self.next_hz = self.pitch(sh);
        self.next_gain = self.level(sh);
        self.first = true;
        self.noisy = false;
        self.fade = 1.0;
        self.fade_step = 0.0;
    }

    /// Fade away to nothing in `seconds` whatever its envelope says: for a
    /// note whose voice another note has taken.
    pub fn cut(&mut self, seconds: f32, rate: f32) {
        self.down = false;
        self.sustained = false;
        self.fade_step = 1.0 / (seconds * rate).max(1.0);
    }

    /// How much of it is left, if it is being cut off: 1 when it is not.
    pub fn left(&self) -> f32 {
        self.fade
    }

    /// Go on to `note` without beginning again: a legato step, or a held note
    /// taken back up. `strike` starts the envelopes over from where they are.
    pub fn go_to(&mut self, sh: &Shared, note: u8, velocity: f32, strike: bool) {
        let from = self.semitones_now(sh);
        self.note = note;
        self.down = true;
        self.sustained = false;
        if strike {
            self.velocity = velocity;
            for e in [
                &mut self.amp,
                &mut self.env2,
                &mut self.env3,
                &mut self.air,
                &mut self.chiff,
            ] {
                e.strike();
            }
            self.dying = 0.0;
        }
        let to = self.semitones_now(sh);
        self.set_glide(sh, from - to);
    }

    /// The same for a note that is one phrase with this one: from where it is,
    /// and if it was bent up to that note, it has got there.
    pub fn slur(&mut self, sh: &Shared, note: u8) {
        let from = self.semitones_now(sh) + std::mem::take(&mut self.tune);
        (self.modulation, self.pressure) = (0.0, 0.0);
        self.go_to(sh, note, self.velocity, false);
        (self.glide, self.glide_left) = (0.0, 0.0);
        let to = self.semitones_now(sh);
        self.set_glide(sh, from - to);
    }

    fn set_glide(&mut self, sh: &Shared, semitones: f32) {
        let time = sh.values.get(p::GLIDE);
        (self.glide, self.glide_left) = match time > 0.0 && semitones != 0.0 {
            true => (semitones, time),
            false => (0.0, 0.0),
        };
    }

    /// The note's pitch, in semitones, as it now stands, without the
    /// modulation.
    pub fn semitones_now(&self, sh: &Shared) -> f32 {
        let v = sh.values;
        let time = v.get(p::GLIDE).max(1e-6);
        f32::from(self.note)
            + 12.0 * v.get(p::OCTAVE)
            + v.get(p::TUNE) / 100.0
            + self.glide * (self.glide_left / time).min(1.0)
    }

    pub fn release(&mut self) {
        self.down = false;
        for e in [
            &mut self.amp,
            &mut self.env2,
            &mut self.env3,
            &mut self.air,
            &mut self.chiff,
        ] {
            e.release();
        }
    }

    /// How loud it is now, to choose the quietest to take for a new note.
    pub fn loudness(&self) -> f32 {
        self.amp.level * self.gain
    }

    pub fn is_released(&self) -> bool {
        !self.down && !self.sustained
    }

    fn pitch(&self, sh: &Shared) -> f32 {
        let v = sh.values;
        let semis = self.semitones_now(sh)
            + sh.bend * v.get(p::BEND)
            + self.tune
            + self.mods[Dest::Pitch as usize]
            + self.vibrato;
        let hz = 440.0 * exp2((semis - 69.0) / 12.0);
        hz.clamp(1.0, 0.45 * sh.rate)
    }

    fn level(&self, sh: &Shared) -> f32 {
        let v = sh.values;
        let touch = v.get(p::VELOCITY) * (self.velocity - 1.0) * 5.0;
        let db = v.get(p::VOLUME) + self.mods[Dest::Volume as usize];
        SCALE * exp2(touch + db * (std::f32::consts::LOG2_10 / 20.0))
    }

    /// The next 32 samples' modulation, and where the pitch and level will be
    /// at their end.
    fn control(&mut self, sh: &Shared) {
        let v = sh.values;
        let dt = CHUNK as f32 / sh.rate;
        let e = sh.envelopes;
        let env2 = self.env2.next(&e.env2);
        let env3 = self.env3.next(&e.env3);
        self.air.next(&e.air);
        self.chiff.next(&e.chiff);
        let mut lfo = [0.0; 2];
        for (n, l) in self.lfo.iter_mut().enumerate() {
            let at = p::LFO + 4 * n as u32;
            lfo[n] = l.next(
                v.pick(at + p::LFO_SHAPE),
                v.get(at + p::LFO_RATE),
                v.get(at + p::LFO_DELAY),
                dt,
            );
        }
        let source = |s: Source| match s {
            Source::Off => 0.0,
            Source::Env2 => env2,
            Source::Env3 => env3,
            Source::Lfo1 => lfo[0],
            Source::Lfo2 => lfo[1],
            Source::Velocity => self.velocity,
            Source::Key => (f32::from(self.note) - 60.0) / 60.0,
            Source::Wheel => sh.wheel,
            Source::Pressure => sh.pressure.max(self.pressure),
            Source::NoteMod => self.modulation,
            Source::Chance => self.chance,
            Source::AmpEnv => self.amp.level,
        };
        let mut mods = [0.0; Dest::COUNT];
        for slot in 0..p::SLOTS {
            let at = p::MATRIX + 3 * slot as u32;
            let from = Source::at(v.pick(at));
            let amount = v.get(at + 2);
            if from == Source::Off || amount == 0.0 {
                continue;
            }
            let to = Dest::at(v.pick(at + 1));
            mods[to as usize] += to.reach(amount) * source(from);
        }
        self.mods = mods;
        // The vibrato, faded in after its delay.
        let depth = (v.get(p::VIB_DEPTH) + mods[Dest::Vibrato as usize]).max(0.0);
        let delay = v.get(p::VIB_DELAY);
        let fade = match delay > 0.0 {
            true => ((self.seconds - delay) / delay.max(0.1)).clamp(0.0, 1.0),
            false => 1.0,
        };
        let turn = v.get(p::VIB_RATE) * self.seconds;
        self.vibrato = depth / 100.0 * fade * sin_turns(turn - turn.floor());
        self.glide_left = (self.glide_left - dt).max(0.0);
        self.seconds += dt;
        if v.pick(p::FREEZE) == 0 {
            self.dying += dt;
        }
        self.hz = self.next_hz;
        self.next_hz = self.pitch(sh);
        self.gain = self.next_gain;
        self.next_gain = self.level(sh);
    }

    /// Add the next `l.len()` samples to `l` and `r`.
    pub fn play(&mut self, sh: &Shared, tools: &mut Tools, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let mut done = 0;
        let mut pl = [0.0f32; CHUNK];
        let mut pr = [0.0f32; CHUNK];
        let mut nl = [0.0f32; CHUNK];
        let mut nr = [0.0f32; CHUNK];
        while done < n && self.active {
            if self.till_control == 0 {
                self.control(sh);
                self.till_control = CHUNK;
            }
            if self.engine.due() {
                self.frame(sh, tools);
            }
            let m = (n - done)
                .min(self.till_control)
                .min(self.engine.left_in_hop());
            let into = (CHUNK - self.till_control) as f32 / CHUNK as f32;
            let step = 1.0 / CHUNK as f32;
            let hz = |t: f32| self.hz + (self.next_hz - self.hz) * t;
            let (from, to) = (hz(into), hz(into + m as f32 * step));
            pl[..m].fill(0.0);
            pr[..m].fill(0.0);
            nl[..m].fill(0.0);
            nr[..m].fill(0.0);
            self.engine.play(
                tools,
                from,
                to,
                &mut pl[..m],
                &mut pr[..m],
                &mut nl[..m],
                &mut nr[..m],
            );
            let g0 = self.gain + (self.next_gain - self.gain) * into;
            let dg = (self.next_gain - self.gain) * step;
            let a = &sh.envelopes.amp;
            let (ol, or) = (&mut l[done..done + m], &mut r[done..done + m]);
            if self.fade_step > 0.0 {
                for i in 0..m {
                    self.fade = (self.fade - self.fade_step).max(0.0);
                    // Smoothly: neither its beginning nor its end a corner.
                    let f = self.fade;
                    let g = (g0 + dg * i as f32) * f * f * (3.0 - 2.0 * f);
                    let e = self.amp.next(a);
                    ol[i] += g * (e * pl[i] + nl[i]);
                    or[i] += g * (e * pr[i] + nr[i]);
                }
            } else {
                for i in 0..m {
                    let g = g0 + dg * i as f32;
                    let e = self.amp.next(a);
                    ol[i] += g * (e * pl[i] + nl[i]);
                    or[i] += g * (e * pr[i] + nr[i]);
                }
            }
            self.till_control -= m;
            done += m;
            if self.fade <= 0.0 {
                self.active = false;
            }
            let airless = sh.values.get(p::AIR) + self.mods[Dest::Air as usize] <= -59.9;
            if self.amp.is_idle() && (airless || self.air.is_idle()) {
                self.active = false;
            }
        }
    }

    /// The next frame: the spectrum as it now stands, for the engine.
    fn frame(&mut self, sh: &Shared, tools: &mut Tools) {
        let v = sh.values;
        let setup = *self.engine.setup();
        let pitch = self.hz;
        let unison = (v.get(p::UNISON) as usize).clamp(1, 8);
        let slope = (self.next_hz - self.hz).abs() / CHUNK as f32;
        let reach = ((pitch + 2.0 * setup.hop as f32 * slope) / pitch).clamp(1.0, 4.0) * 1.03;
        let hop = setup.hop;
        let frozen = v.pick(p::FREEZE) == 1 && !self.first;
        if !frozen {
            let n = self.shape(sh, pitch, unison, &setup);
            self.spread(sh, n, unison);
            self.noise(sh, n, pitch, hop);
        }
        let apart = v.get(p::NOISE_WIDTH);
        let noise = match self.noisy {
            true => Some((&self.power[..=hop], apart)),
            false => None,
        };
        self.engine
            .frame(tools, self.count * unison, pitch, reach, noise);
        self.first = false;
    }

    /// The partials' levels and multiples, into `held_amp` and `held_ratio`.
    /// How many there are.
    fn shape(&mut self, sh: &Shared, pitch: f32, unison: usize, setup: &Setup) -> usize {
        let v = sh.values;
        let m = self.mods;
        let md = |d: Dest| m[d as usize];
        let want = (v.get(p::PARTIALS) * exp2(md(Dest::Partials))).round() as usize;
        let mut n = want.clamp(1, setup.partials).min(setup.components / unison);
        // The layers, mixed.
        let layers = [1, 2, 4][v.pick(p::LAYERS).min(2)];
        let x = (v.get(p::MORPH_X) + md(Dest::MorphX)).clamp(0.0, 1.0);
        let y = (v.get(p::MORPH_Y) + md(Dest::MorphY)).clamp(0.0, 1.0);
        self.morph = [x, y];
        let weights = match layers {
            1 => [1.0, 0.0, 0.0, 0.0],
            2 => [1.0 - x, x, 0.0, 0.0],
            _ => [(1.0 - x) * (1.0 - y), x * (1.0 - y), (1.0 - x) * y, x * y],
        };
        // Partials over the top are left out early, when it is sure where
        // they are.
        let top = 0.5 * sh.rate / pitch;
        let mut harmonic = true;
        for (k, &w) in weights.iter().enumerate().take(layers) {
            if w > 1e-4 {
                harmonic &= self.layer_is_harmonic(sh, k);
            }
        }
        let plain = v.get(p::STRETCH) + md(Dest::Stretch) <= 0.0
            && v.get(p::SHIFT) + md(Dest::Shift) <= 0.0;
        if harmonic && plain {
            n = n.min(top.ceil() as usize + 1).max(1);
        }
        let amp = &mut self.amp_mix[..n];
        let ratio = &mut self.ratio_mix[..n];
        amp.fill(0.0);
        ratio.fill(0.0);
        let mut sum = 0.0;
        for (k, &w) in weights.iter().enumerate().take(layers) {
            if w <= 1e-4 {
                continue;
            }
            self.make_layer(sh, k, n, pitch);
            let layer = &self.layers[k];
            let level = super::draw::amplitude(v.get(p::layer(k, p::LEVEL))) * w;
            let amp = &mut self.amp_mix[..n];
            let ratio = &mut self.ratio_mix[..n];
            for i in 0..n {
                amp[i] += level * layer.amp[i];
                ratio[i] += w * layer.ratio[i];
            }
            sum += w;
        }
        let per = 1.0 / sum.max(1e-6);
        self.ratio_mix[..n].iter_mut().for_each(|r| *r *= per);
        // The formant: the spectrum read from further down or up itself.
        let formant = v.get(p::FORMANT) + md(Dest::Formant);
        let moved = cents(100.0 * formant);
        if formant.abs() > 0.01 {
            let from = &self.amp_mix[..n];
            let to = &mut self.spare[..n];
            let per = 1.0 / moved;
            for (i, t) in to.iter_mut().enumerate() {
                let x = ((i + 1) as f32 * per - 1.0).max(0.0);
                let j = x as usize;
                let f = x - j as f32;
                let a = from.get(j).copied().unwrap_or(0.0);
                let b = from.get(j + 1).copied().unwrap_or(0.0);
                *t = a + (b - a) * f;
            }
            self.amp_mix[..n].copy_from_slice(&self.spare[..n]);
        }
        // Each partial.
        let stretch = (v.get(p::STRETCH) + md(Dest::Stretch)).clamp(-1.0, 1.0);
        let shift = (v.get(p::SHIFT) + md(Dest::Shift)).clamp(-1.0, 1.0);
        let odd_even = (v.get(p::ODD_EVEN) + md(Dest::OddEven)).clamp(-1.0, 1.0);
        let tilt = (v.get(p::TILT) + md(Dest::Tilt)) / 6.0206;
        let decay = v.get(p::DECAY);
        let damp = (v.get(p::DAMP) + md(Dest::Damp)).max(0.0);
        let dying = decay < 29.9 || damp > 0.0;
        let fade = -self.dying * std::f32::consts::LOG2_E / decay;
        let (odd, even) = (1.0 - odd_even.max(0.0), 1.0 + odd_even.min(0.0));
        let filters = [0, 1].map(|f| self.filter(sh, f, pitch, moved));
        self.vowel = (v.get(p::VOWEL) + md(Dest::Vowel)).clamp(0.0, 4.0);
        let amp = &mut self.amp_mix[..n];
        let ratio = &mut self.ratio_mix[..n];
        let lr = &mut self.spare[..n];
        for i in 0..n {
            lr[i] = log2(ratio[i].max(1e-6));
        }
        if stretch != 0.0 {
            let power = 1.0 + 0.1 * stretch;
            for i in 0..n {
                lr[i] *= power;
                ratio[i] = exp2(lr[i]);
            }
        }
        if shift != 0.0 {
            for i in 0..n {
                ratio[i] = (ratio[i] + shift).max(0.0);
                lr[i] = log2(ratio[i].max(1e-6));
            }
        }
        if odd_even != 0.0 {
            for (i, a) in amp.iter_mut().enumerate().skip(1) {
                *a *= if i % 2 == 0 { odd } else { even };
            }
        }
        if tilt != 0.0 {
            let (mut before, mut after) = (0.0f32, 0.0f32);
            for i in 0..n {
                before += amp[i] * amp[i];
                amp[i] *= exp2(lr[i] * tilt);
                after += amp[i] * amp[i];
            }
            // Brighter, and no more than twice as loud: the hundredth partial
            // at +12 dB an octave is 80 dB up. Darker is as quiet as it gets.
            if after > 4.0 * before {
                let level = (4.0 * before / after).sqrt();
                amp.iter_mut().for_each(|a| *a *= level);
            }
        }
        if dying {
            for i in 0..n {
                amp[i] *= exp2(fade * exp2(damp * lr[i]));
            }
        }
        for f in filters.iter().flatten() {
            let curve = &sh.drawn.curve;
            for i in 0..n {
                amp[i] *= f.gain(ratio[i] * pitch, curve);
            }
        }
        // Blur: each partial following slowly.
        let blur = (v.get(p::BLUR) + md(Dest::Blur)).clamp(0.0, 1.0);
        let follow = match self.first || blur <= 0.0 {
            true => 1.0,
            false => {
                let time = 3.0 * blur * blur;
                1.0 - exp2(-(setup.hop as f32) / (time * sh.rate) * std::f32::consts::LOG2_E)
            }
        };
        let (ha, hr) = (&mut self.held_amp[..n], &mut self.held_ratio[..n]);
        // Partials newly come are where they are told at once.
        for i in self.count.min(n)..n {
            ha[i] = 0.0;
            hr[i] = ratio[i];
        }
        for i in 0..n {
            ha[i] += (amp[i] - ha[i]) * follow;
            hr[i] += (ratio[i] - hr[i]) * follow;
        }
        if self.first {
            ha.copy_from_slice(amp);
            hr.copy_from_slice(ratio);
        }
        let shown = n.min(SHOWN);
        self.shown[..shown].copy_from_slice(&ha[..shown]);
        self.shown[shown..].fill(0.0);
        self.count = n;
        n
    }

    fn layer_is_harmonic(&self, sh: &Shared, k: usize) -> bool {
        let v = sh.values;
        match Kind::at(v.pick(p::layer(k, p::KIND))) {
            Kind::Formula => v.pick(p::layer(k, p::FORMULA)) < 7,
            _ => true,
        }
    }

    /// Layer `k`'s first `n` partials, made again only if they have changed.
    fn make_layer(&mut self, sh: &Shared, k: usize, n: usize, pitch: f32) {
        let v = sh.values;
        let m = self.mods;
        let kind = Kind::at(v.pick(p::layer(k, p::KIND)));
        let shape = (v.get(p::layer(k, p::SHAPE)) + m[Dest::Shape as usize]).clamp(0.0, 1.0);
        let position =
            (v.get(p::layer(k, p::POSITION)) + m[Dest::Position as usize]).clamp(0.0, 1.0);
        let which = match kind {
            Kind::Formula => v.pick(p::layer(k, p::FORMULA)),
            Kind::Table => v.pick(p::layer(k, p::TABLE)),
            _ => k,
        };
        let made = Made {
            kind,
            which,
            shape: if kind == Kind::Formula { shape } else { 0.0 },
            position: if kind == Kind::Table { position } else { 0.0 },
            count: n,
            edition: sh.edition,
        };
        let layer = &mut self.layers[k];
        if kind != Kind::Sound && layer.made == Some(made) {
            return;
        }
        let (amp, ratio) = (&mut layer.amp[..n], &mut layer.ratio[..n]);
        let harmonic = match kind {
            Kind::Formula => sources::formula(which, shape, amp, ratio),
            Kind::Table => {
                sources::table(which, position, amp);
                true
            }
            Kind::Drawn => {
                amp.copy_from_slice(&sh.drawn.spectra[k][..n]);
                true
            }
            Kind::Sound => {
                match &sh.drawn.sound {
                    // Through it at its own speed times the shape, from the
                    // position; each partial read where the sound had that
                    // frequency, so its resonances stay where they were.
                    Some(h) => {
                        let last = (h.moments - 1) as f32;
                        let t = (position * last + self.seconds * shape / h.step).min(last);
                        let a = t as usize;
                        let b = (a + 1).min(h.moments - 1);
                        let f = t - a as f32;
                        let per = pitch / h.pitch;
                        let row = |m: usize, x: f32| {
                            let j = x as usize;
                            let g = x - j as f32;
                            let at = |j: usize| match j < h.partials {
                                true => h.amps[m * h.partials + j],
                                false => 0.0,
                            };
                            at(j) + (at(j + 1) - at(j)) * g
                        };
                        for (i, out) in amp.iter_mut().enumerate() {
                            let x = ((i + 1) as f32 * per - 1.0).max(0.0);
                            *out = row(a, x) + (row(b, x) - row(a, x)) * f;
                        }
                    }
                    None => amp.fill(0.0),
                }
                true
            }
        };
        if harmonic {
            for (i, r) in ratio.iter_mut().enumerate() {
                *r = (i + 1) as f32;
            }
        }
        layer.made = Some(made);
    }

    /// Filter `f` as it stands, if it is on.
    fn filter(&mut self, sh: &Shared, f: usize, pitch: f32, formant: f32) -> Option<FilterReady> {
        let v = sh.values;
        let m = self.mods;
        let id = |what| p::filter(f, what);
        let kind = Type::at(v.pick(id(p::TYPE)));
        let moved = m[[Dest::Cutoff1, Dest::Cutoff2][f] as usize];
        let follow = v.get(id(p::TRACK));
        let cutoff = v.get(id(p::CUTOFF)) * exp2(moved + follow * log2(pitch / MIDDLE));
        let cutoff = cutoff.clamp(10.0, 24_000.0);
        self.cutoffs[f] = cutoff;
        let resonance = match f {
            0 => v.get(id(p::RESONANCE)) + m[Dest::Resonance1 as usize],
            _ => v.get(id(p::RESONANCE)),
        };
        let ready = FilterReady::new(Filter {
            kind,
            cutoff,
            resonance: resonance.clamp(0.0, 1.0),
            order: [1, 2, 4][v.pick(id(p::SLOPE)).min(2)],
            depth: v.get(id(p::DEPTH)),
            vowel: (v.get(p::VOWEL) + m[Dest::Vowel as usize]).clamp(0.0, 4.0),
            formant,
        });
        (!ready.is_off()).then_some(ready)
    }

    /// The partials, as copies with their places, into the engine.
    fn spread(&mut self, sh: &Shared, n: usize, unison: usize) {
        let v = sh.values;
        let m = self.mods;
        let breath = (v.get(p::BREATH) + m[Dest::Breath as usize]).clamp(0.0, 1.0);
        let pan = (v.get(p::PAN) + m[Dest::Pan as usize]).clamp(-1.0, 1.0);
        let width = v.get(p::WIDTH);
        let odd_pan = v.get(p::ODD_PAN) * width;
        let spread = (v.get(p::SPREAD) + m[Dest::Spread as usize]).clamp(0.0, 1.0) * width;
        let detune = (v.get(p::DETUNE) + m[Dest::Detune as usize]).max(0.0);
        let apart = v.get(p::UNISON_WIDTH) * width;
        let mut tune = [1.0f32; 8];
        let mut place = [0.0f32; 8];
        if unison > 1 {
            for u in 0..unison {
                let x = 2.0 * u as f32 / (unison - 1) as f32 - 1.0;
                tune[u] = cents(detune * x);
                // Alternately, so that the outermost are not the most detuned.
                place[u] = apart * if u % 2 == 0 { x } else { -x };
            }
        }
        let sine = (1.0 - breath).sqrt() / (unison as f32).sqrt();
        let plain = pan == 0.0 && odd_pan == 0.0 && spread == 0.0 && apart == 0.0;
        let (ha, hr) = (&self.held_amp[..n], &self.held_ratio[..n]);
        let e = &mut self.engine;
        for k in 0..n {
            let a = ha[k] * sine;
            let side = if k % 2 == 0 { -odd_pan } else { odd_pan };
            let own = match spread > 0.0 {
                true => {
                    spread * (2.0 * chance(self.seed ^ (k as u32).wrapping_mul(0x2545_f491)) - 1.0)
                }
                false => 0.0,
            };
            for u in 0..unison {
                let c = k * unison + u;
                e.ratio[c] = hr[k] * tune[u];
                if plain {
                    (e.left[c], e.right[c]) = (a, a);
                } else {
                    let p = (pan + side + own + place[u]).clamp(-1.0, 1.0);
                    e.left[c] = a * (1.0 - p).sqrt();
                    e.right[c] = a * (1.0 + p).sqrt();
                }
            }
        }
    }

    /// The noise's power in each bin: the breath, the air and the chiff.
    fn noise(&mut self, sh: &Shared, n: usize, pitch: f32, hop: usize) {
        let v = sh.values;
        let m = self.mods;
        let rate = sh.rate;
        let power = &mut self.power[..=hop];
        power.fill(0.0);
        let mut any = false;
        let per_bin = 2.0 * hop as f32 / rate;
        let breath = (v.get(p::BREATH) + m[Dest::Breath as usize]).clamp(0.0, 1.0);
        let level = self.amp.level;
        if breath > 0.0 && level > 0.0 {
            any = true;
            let width = (v.get(p::BREATH_WIDTH) * pitch * per_bin).max(1.0);
            let half = 0.5 * width;
            let share = 0.5 * breath * level * level;
            let (ha, hr) = (&self.held_amp[..n], &self.held_ratio[..n]);
            for k in 0..n {
                let at = hr[k] * pitch * per_bin;
                if at >= hop as f32 {
                    continue;
                }
                let p = share * ha[k] * ha[k];
                // A triangle `width` bins across, all of it in the bins.
                let from = (at - half).ceil().max(0.0) as usize;
                let to = ((at + half).floor() as usize).min(hop);
                let mut sum = 0.0;
                for j in from..=to {
                    sum += 1.0 - (j as f32 - at).abs() / half;
                }
                if sum <= 0.0 {
                    continue;
                }
                let each = p / sum;
                for (j, x) in power[from..=to].iter_mut().enumerate() {
                    *x += each * (1.0 - ((from + j) as f32 - at).abs() / half);
                }
            }
        }
        let band = |power: &mut [f32], hump: &mut Hump, db: f32, place: [f32; 2], level: f32| {
            if db <= -59.9 || level <= 0.0 {
                return false;
            }
            let total = 0.5 * exp2(db * (std::f32::consts::LOG2_10 / 10.0)) * level * level;
            let [at, octaves] = place;
            let inv = 2.0 / octaves.max(0.05);
            hump.is_at(at * per_bin, inv, power.len());
            if hump.sum <= 0.0 {
                return false;
            }
            let each = total / hump.sum;
            for (p, x) in power.iter_mut().zip(&hump.shape) {
                *p += each * x;
            }
            true
        };
        let air_at = v.get(p::AIR_FREQ) * exp2(v.get(p::AIR_FOLLOW) * log2(pitch / MIDDLE));
        let air_db = v.get(p::AIR) + m[Dest::Air as usize];
        let [air, struck] = &mut self.humps;
        let place = [air_at, v.get(p::AIR_WIDTH)];
        any |= band(power, air, air_db, place, self.air.level);
        let chiff = v.get(p::CHIFF);
        let place = [v.get(p::CHIFF_FREQ), v.get(p::CHIFF_WIDTH)];
        any |= band(power, struck, chiff, place, self.chiff.level);
        self.noisy = any;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectral::quality::Quality;

    #[test]
    fn a_voice_plays_and_ends_after_it_is_let_go() {
        let rate = 48_000.0;
        let values = Values::default();
        let drawn = Drawn::default();
        let envelopes = Envelopes::new(&values, rate);
        let sh = Shared {
            values: &values,
            drawn: &drawn,
            edition: 0,
            envelopes: &envelopes,
            rate,
            wheel: 0.0,
            pressure: 0.0,
            bend: 0.0,
        };
        let mut tools = Tools::new(Quality::Good, rate);
        let mut voice = Voice::new(rate);
        voice.start(&sh, tools.setup, 1, 57, 1.0, 0, 7, 0.0);
        let (mut l, mut r) = (vec![0.0; 4800], vec![0.0; 4800]);
        voice.play(&sh, &mut tools, &mut l, &mut r);
        let rms = (l.iter().map(|x| x * x).sum::<f32>() / l.len() as f32).sqrt();
        assert!(rms > 0.01 && rms < 0.5, "{rms}");
        assert!(l
            .iter()
            .zip(&r)
            .all(|(a, b)| a.is_finite() && b.is_finite()));
        voice.release();
        for _ in 0..40 {
            voice.play(&sh, &mut tools, &mut l, &mut r);
        }
        assert!(!voice.active);
    }
}
