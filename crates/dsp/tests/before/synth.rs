//! **The synth as it was**, for the same reason as the effects beside it: one
//! oscillator, one filter, two envelopes and a sine, sample by sample.

use std::f32::consts::TAU;

use applause_plugin::{NoteEvent, NoteExpr, ParamInfo, Plugin, PluginKind};

use super::{biquad_coeffs, fd, BiquadState, FilterMode, Lfo};

// ---------------------------------------------------------------------------
// PolySynth — a 16-voice subtractive synth.
//
// Anti-aliased PolyBLEP oscillators (sine / saw / square / triangle / pulse-PWM)
// → a per-voice resonant RBJ biquad low-pass swept by its own filter ADSR (and
// velocity) → a per-voice amplitude ADSR. A sine LFO adds vibrato (pitch) and/or
// a filter wobble (cutoff). Everything per-voice lives in the pre-allocated
// `Voice`/`PolySynth` structs so `process` never allocates.
// ---------------------------------------------------------------------------

pub mod synth_param {
    // ids are STABLE — never renumber (saved sessions store them).
    pub const WAVE: u32 = 0; // 0 sine, 1 saw, 2 square, 3 triangle, 4 pulse(PWM)
    pub const ATTACK: u32 = 1; // amp env attack, seconds
    pub const DECAY: u32 = 2; // amp env decay, seconds
    pub const SUSTAIN: u32 = 3; // amp env sustain, 0..1
    pub const RELEASE: u32 = 4; // amp env release, seconds
    pub const CUTOFF: u32 = 5; // base filter cutoff, Hz
    pub const LEVEL: u32 = 6; // output level, 0..1
    pub const RESONANCE: u32 = 7; // filter Q, 0.5..18
    pub const ENV_AMOUNT: u32 = 8; // filter-env depth, octaves of cutoff (0..6)
    pub const FENV_ATTACK: u32 = 9; // filter env attack, seconds
    pub const FENV_DECAY: u32 = 10; // filter env decay, seconds
    pub const FENV_SUSTAIN: u32 = 11; // filter env sustain, 0..1
    pub const FENV_RELEASE: u32 = 12; // filter env release, seconds
    pub const VEL_FILTER: u32 = 13; // velocity → cutoff, octaves at full velocity (0..4)
    pub const PWM: u32 = 14; // pulse duty cycle, 0.05..0.95 (only wave 4)
    pub const LFO_RATE: u32 = 15; // vibrato/wobble LFO rate, Hz
    pub const LFO_PITCH: u32 = 16; // LFO → pitch depth, semitones (0..1)
    pub const LFO_CUTOFF: u32 = 17; // LFO → cutoff depth, octaves (0..2)
}

const N_VOICES: usize = 16;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy)]
struct Voice {
    pitch: u8,
    freq: f32,
    phase: f32,
    amp: f32, // velocity
    /// Amplitude envelope level + stage.
    env: f32,
    stage: Stage,
    /// Filter envelope level + stage (independent of the amp env so a note can
    /// open the filter on a different curve than it fades the volume).
    fenv: f32,
    fstage: Stage,
    /// Per-voice resonant low-pass — biquad coefficients recomputed each sample
    /// from the env/LFO-modulated cutoff. Per-voice (not shared) so polyphony and
    /// per-note filter sweeps stay independent. Lives in the voice so `process`
    /// never allocates.
    filt: BiquadState,
    /// Per-voice LFO phase, so vibrato is independent across stolen/retriggered
    /// voices.
    lfo: f32,
    /// Triangle-oscillator integrator state (the triangle is the running integral
    /// of a band-limited square — see [`osc`]).
    tri: f32,
    age: u64,
    /// Whether the physical key is still down (vs. only held by the sustain
    /// pedal) — lets CC64 release pedal-sustained voices but keep keyed ones.
    held: bool,
    /// This note's own bend in semitones, where it is heading and where it
    /// is — smoothed, because the curve arrives a few milliseconds at a time.
    tune: f32,
    tune_now: f32,
    /// This note's own modulation, `[0, 1]`.
    modulation: f32,
}

impl Voice {
    fn idle() -> Self {
        Self {
            pitch: 0,
            freq: 0.0,
            phase: 0.0,
            amp: 0.0,
            env: 0.0,
            stage: Stage::Idle,
            fenv: 0.0,
            fstage: Stage::Idle,
            filt: BiquadState::default(),
            lfo: 0.0,
            tri: 0.0,
            age: 0,
            held: false,
            tune: 0.0,
            tune_now: 0.0,
            modulation: 0.0,
        }
    }
}

/// How far the mod wheel takes the vibrato, in semitones, on top of the LFO's
/// own pitch depth: General MIDI's half a semitone.
const WHEEL_VIBRATO: f32 = 0.5;

/// Default pitch-bend range in semitones for a full-scale bend (±2 semis).
const BEND_SEMITONES: f32 = 2.0;

pub struct PolySynth {
    sr: f32,
    voices: [Voice; N_VOICES],
    clock: u64,
    wave: u32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    cutoff: f32,
    level: f32,
    /// Filter resonance (biquad Q).
    resonance: f32,
    /// Filter-env depth in octaves of cutoff (0 = filter env does nothing).
    env_amount: f32,
    /// Filter envelope ADSR (independent of the amp env).
    fenv_a: f32,
    fenv_d: f32,
    fenv_s: f32,
    fenv_r: f32,
    /// Velocity → cutoff in octaves at full velocity.
    vel_filter: f32,
    /// Pulse-wave duty cycle (only used by wave 4).
    pwm: f32,
    /// Vibrato/wobble LFO: rate, then depths into pitch (semitones) and cutoff
    /// (octaves).
    lfo_rate: f32,
    lfo_pitch: f32,
    lfo_cutoff: f32,
    /// Current pitch-bend multiplier on every voice's frequency (1.0 = centre).
    bend: f32,
    /// Whether the sustain pedal (CC64) is down.
    sustain_ped: bool,
    /// The mod wheel (CC1), `[0, 1]`: vibrato, as General MIDI has it.
    wheel: f32,
}

impl PolySynth {
    pub fn new() -> Self {
        Self {
            sr: 48_000.0,
            voices: [Voice::idle(); N_VOICES],
            clock: 0,
            wave: 1, // saw — a richer default than a sine
            attack: 0.005,
            decay: 0.15,
            sustain: 0.7,
            release: 0.25,
            cutoff: 6_000.0,
            level: 0.5,
            resonance: 0.8,
            env_amount: 0.0, // off by default → back-compat with the old plain LP
            fenv_a: 0.005,
            fenv_d: 0.2,
            fenv_s: 0.0,
            fenv_r: 0.25,
            vel_filter: 0.0,
            pwm: 0.5,
            lfo_rate: 5.0,
            lfo_pitch: 0.0,
            lfo_cutoff: 0.0,
            bend: 1.0,
            sustain_ped: false,
            wheel: 0.0,
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        // Prefer an idle voice; else steal the oldest.
        let mut slot = 0;
        let mut best_age = u64::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            if v.stage == Stage::Idle {
                slot = i;
                best_age = 0;
                break;
            }
            if v.age < best_age {
                best_age = v.age;
                slot = i;
            }
        }
        let _ = best_age;
        let v = &mut self.voices[slot];
        v.pitch = pitch;
        v.freq = pitch_to_freq(pitch as f32);
        v.amp = velocity.clamp(0.0, 1.0);
        v.stage = Stage::Attack;
        // Retrigger the filter envelope from the start; clear the per-voice biquad
        // memory so a stolen voice doesn't inherit the previous note's ringing.
        v.fstage = Stage::Attack;
        v.fenv = 0.0;
        v.filt = BiquadState::default();
        v.lfo = 0.0;
        v.tri = 0.0;
        v.age = self.clock;
        v.held = true;
        v.tune = 0.0;
        v.tune_now = 0.0;
        v.modulation = 0.0;
        self.clock += 1;
        // keep phase continuous to avoid clicks on voice steal
    }

    fn note_off(&mut self, pitch: u8) {
        let pedal = self.sustain_ped;
        for v in &mut self.voices {
            if v.pitch == pitch && v.stage != Stage::Idle && v.stage != Stage::Release {
                v.held = false;
                // While the pedal is down, defer the release until pedal-up.
                if !pedal {
                    v.stage = Stage::Release;
                    v.fstage = Stage::Release;
                }
            }
        }
    }

    /// One note's own bend or modulation: the newest voice still held on that
    /// key. A voice in its release has let go, and a curve for the next note
    /// on the same key must not bend its tail.
    fn expression(&mut self, pitch: u8, which: NoteExpr, value: f32) {
        let Some(v) = self
            .voices
            .iter_mut()
            .filter(|v| v.held && v.pitch == pitch && v.stage != Stage::Idle)
            .max_by_key(|v| v.age)
        else {
            return;
        };
        match which {
            NoteExpr::Tuning => v.tune = value,
            NoteExpr::Modulation => v.modulation = value.clamp(0.0, 1.0),
            NoteExpr::Pressure => {}
        }
    }

    /// Set the pitch-bend from a signed 14-bit value (-8192..=8191, 0 = centre).
    fn set_bend(&mut self, value: i16) {
        let norm = value as f32 / 8192.0; // -1..~1
        self.bend = 2f32.powf(norm * BEND_SEMITONES / 12.0);
    }

    /// Handle a control change: CC1 (the mod wheel) and CC64 (sustain); other
    /// CCs are inert (the substrate for MIDI-learn lives a layer up).
    fn handle_cc(&mut self, controller: u8, value: u8) {
        if controller == 1 {
            self.wheel = value as f32 / 127.0;
        }
        if controller == 64 {
            let down = value >= 64;
            if self.sustain_ped && !down {
                // Pedal released: release every voice whose key is already up.
                for v in &mut self.voices {
                    if !v.held && v.stage != Stage::Idle && v.stage != Stage::Release {
                        v.stage = Stage::Release;
                        v.fstage = Stage::Release;
                    }
                }
            }
            self.sustain_ped = down;
        }
    }
}

/// The 2-sample **PolyBLEP** (polynomial band-limited step) residual at a phase
/// discontinuity. `t` is the current phase in `[0,1)` and `dt` the per-sample
/// phase increment (`freq/sr`); the correction is non-zero only within one `dt`
/// of the step. Subtracting it from a naive saw (and from each edge of a square)
/// rounds off the discontinuity, killing the worst aliasing for cheap.
#[inline]
fn poly_blep(mut t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        return 0.0;
    }
    if t < dt {
        // just after the step: 2t/dt - (t/dt)^2 - 1
        t /= dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        // just before the step (wrap to negative side)
        t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

/// One oscillator sample. `wave` selects the shape, `phase` is `[0,1)`, `dt` is
/// the per-sample phase increment (drives the PolyBLEP correction width) and
/// `pwm` is the pulse duty cycle (only wave 4). Sine is exact; saw/square/pulse
/// are band-limited via PolyBLEP; triangle is a leaky-integrated band-limited
/// square (so it inherits the square's anti-aliasing).
///
/// `prev_tri` carries the triangle integrator state between samples (per voice).
fn osc(wave: u32, phase: f32, dt: f32, pwm: f32, prev_tri: &mut f32) -> f32 {
    match wave {
        0 => (phase * TAU).sin(),
        2 => square_blep(phase, dt, 0.5),
        3 => {
            // Triangle = leaky integral of a band-limited square, scaled back to
            // ~unit amplitude. The per-sample leak factor `(1 - dt*0.5)` (pitch-
            // dependent, always in (0,1)) keeps the integrator from drifting off to
            // a DC offset over a long held note.
            let sq = square_blep(phase, dt, 0.5);
            let tri = dt * 4.0 * sq + (1.0 - dt * 0.5) * *prev_tri;
            *prev_tri = tri;
            // 1/dt scaling would explode at low dt; clamp the makeup so the
            // amplitude is sane across the pitch range.
            (tri * 0.9).clamp(-1.0, 1.0)
        }
        4 => square_blep(phase, dt, pwm.clamp(0.05, 0.95)),
        _ => {
            // band-limited saw: naive ramp minus the PolyBLEP step at the wrap.
            2.0 * phase - 1.0 - poly_blep(phase, dt)
        }
    }
}

/// A band-limited square/pulse with duty cycle `duty`: a ±1 pulse with a PolyBLEP
/// correction at each edge, then DC-balanced. The raw pulse's mean is `2·duty − 1`
/// (the PolyBLEP residuals are each mean-zero, so they don't change it), so we
/// subtract that mean to keep the output AC-coupled at any duty — otherwise an
/// off-centre PWM setting would emit a per-note DC pedestal (a thump on attack/
/// release and lost headroom). At `duty == 0.5` the term is 0, so the symmetric
/// square is unchanged.
#[inline]
fn square_blep(phase: f32, dt: f32, duty: f32) -> f32 {
    let mut v = if phase < duty { 1.0 } else { -1.0 };
    // rising edge at phase 0
    v += poly_blep(phase, dt);
    // falling edge at phase == duty (shift the phase so the residual lands there)
    let t2 = (phase - duty).rem_euclid(1.0);
    v -= poly_blep(t2, dt);
    v - (2.0 * duty - 1.0) // remove the duty-dependent DC (no-op at duty 0.5)
}

/// Advance one ADSR by a sample, mutating `env`/`stage` in place. Free function
/// (and generic over which envelope) so the per-sample loop needn't borrow
/// `self`, and so the amp and filter envelopes share one tested code path.
fn advance_env(env: &mut f32, stage: &mut Stage, sr: f32, a: f32, d: f32, s: f32, rel: f32) {
    let per = 1.0 / sr;
    match *stage {
        Stage::Idle => *env = 0.0,
        Stage::Attack => {
            *env += per / a.max(1e-4);
            if *env >= 1.0 {
                *env = 1.0;
                *stage = Stage::Decay;
            }
        }
        Stage::Decay => {
            *env -= (per / d.max(1e-4)) * (1.0 - s);
            if *env <= s {
                *env = s;
                *stage = Stage::Sustain;
            }
        }
        Stage::Sustain => *env = s,
        Stage::Release => {
            *env -= per / rel.max(1e-4);
            if *env <= 0.0 {
                *env = 0.0;
                *stage = Stage::Idle;
            }
        }
    }
}

/// One sample through a transposed-Direct-Form-II-ish RBJ biquad given its
/// normalized coefficients `[b0,b1,b2,a1,a2]` and per-channel `state`. Mirrors
/// the slice-based [`run_biquad`] used by effects, but processes a single sample
/// — what the per-voice synth filter needs. Flushes denormals via [`fd`].
#[inline]
fn biquad_step(c: &[f32; 5], st: &mut BiquadState, xn: f32) -> f32 {
    let [b0, b1, b2, a1, a2] = *c;
    let y = b0 * xn + b1 * st.x1 + b2 * st.x2 - a1 * st.y1 - a2 * st.y2;
    st.x2 = st.x1;
    st.x1 = xn;
    st.y2 = st.y1;
    st.y1 = fd(y);
    st.y1
}

impl Default for PolySynth {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for PolySynth {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }
    fn name(&self) -> &str {
        "PolySynth"
    }
    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        self.sr = sample_rate.max(1.0);
        // Clear every voice's running state (biquad memory, envelopes, lfo) so a
        // re-activated synth starts from silence with no carried-over ringing.
        for v in &mut self.voices {
            *v = Voice::idle();
        }
        self.bend = 1.0;
        self.sustain_ped = false;
        self.wheel = 0.0;
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        let n = l.len();
        // hoist params into locals so the voice loop needn't borrow `self`
        let (sr, wave, level, pwm) = (self.sr, self.wave, self.level, self.pwm);
        let (atk, dec, sus, rel) = (self.attack, self.decay, self.sustain, self.release);
        let (fa, fd_, fs, fr) = (self.fenv_a, self.fenv_d, self.fenv_s, self.fenv_r);
        let (cutoff, q, env_oct) = (self.cutoff, self.resonance, self.env_amount);
        let (vel_oct, lfo_rate, lfo_pitch, lfo_cut) = (
            self.vel_filter,
            self.lfo_rate,
            self.lfo_pitch,
            self.lfo_cutoff,
        );
        let lfo_active = lfo_pitch > 0.0 || lfo_cut > 0.0 || self.wheel > 0.0;
        // A few milliseconds to reach a new per-note bend.
        let glide = 1.0 - (-1.0 / (0.004 * sr)).exp();
        let mut ni = 0;
        for i in 0..n {
            while ni < notes.len() && (notes[ni].frame() as usize) <= i {
                match notes[ni] {
                    NoteEvent::On {
                        pitch, velocity, ..
                    } => self.note_on(pitch, velocity),
                    NoteEvent::Off { pitch, .. } => self.note_off(pitch),
                    NoteEvent::PitchBend { value, .. } => self.set_bend(value),
                    NoteEvent::Cc {
                        controller, value, ..
                    } => self.handle_cc(controller, value),
                    // Program change / aftertouch aren't expressive on this simple
                    // synth — accepted and ignored (explicit so a new variant is flagged).
                    NoteEvent::ProgramChange { .. }
                    | NoteEvent::ChannelPressure { .. }
                    | NoteEvent::Mark { .. }
                    | NoteEvent::Slur { .. }
                    | NoteEvent::Length { .. }
                    | NoteEvent::Lift { .. } => {}
                    NoteEvent::Expression {
                        pitch,
                        which,
                        value,
                        ..
                    } => self.expression(pitch, which, value),
                }
                ni += 1;
            }
            let bend = self.bend;
            let wheel = self.wheel;
            let mut mix = 0.0f32;
            for v in self.voices.iter_mut() {
                if v.stage == Stage::Idle {
                    continue;
                }
                // --- LFO (only advanced/used when something is routed to it) ---
                let mut lfo_voice = Lfo { phase: v.lfo };
                let vibrato = lfo_pitch + WHEEL_VIBRATO * (wheel + v.modulation).min(1.0);
                let lfo = if lfo_active || v.modulation > 0.0 {
                    lfo_voice.next(lfo_rate, sr)
                } else {
                    0.0
                };
                v.lfo = lfo_voice.phase;

                // --- oscillator (band-limited; vibrato folds into the increment) ---
                v.tune_now += (v.tune - v.tune_now) * glide;
                let semis = lfo * vibrato + v.tune_now;
                let pitch_mul = bend
                    * if semis != 0.0 {
                        (semis / 12.0).exp2()
                    } else {
                        1.0
                    };
                let dt = (v.freq * pitch_mul / sr).clamp(0.0, 0.49);
                let raw = osc(wave, v.phase, dt, pwm, &mut v.tri);
                v.phase += dt;
                if v.phase >= 1.0 {
                    v.phase -= 1.0;
                }

                // --- per-voice cutoff: base × 2^(env·amount + vel·amount + lfo) ---
                let mut oct = v.fenv * env_oct + v.amp * vel_oct;
                if lfo_cut > 0.0 {
                    oct += lfo * lfo_cut;
                }
                // `.max(20.0)` floors the upper bound so the clamp can never invert
                // (f32::clamp panics if min > max) at a degenerately low sample rate.
                let fc = (cutoff * oct.exp2()).clamp(20.0, (sr * 0.45).max(20.0));
                let c = biquad_coeffs(FilterMode::LowPass, sr, fc, q, 0.0);
                let filtered = biquad_step(&c, &mut v.filt, raw);

                mix += filtered * v.env * v.amp;

                // advance both envelopes for the next sample
                advance_env(&mut v.env, &mut v.stage, sr, atk, dec, sus, rel);
                advance_env(&mut v.fenv, &mut v.fstage, sr, fa, fd_, fs, fr);
            }
            mix *= level * 0.3; // headroom for polyphony
            l[i] = mix;
            r[i] = mix; // synth is mono; the mixer pans it
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        use synth_param::*;
        vec![
            ParamInfo::stepped(WAVE, "wave", 0.0, 4.0, self.wave as f32),
            ParamInfo::new(ATTACK, "attack", 0.001, 2.0, self.attack).log(),
            ParamInfo::new(DECAY, "decay", 0.001, 2.0, self.decay).log(),
            ParamInfo::new(SUSTAIN, "sustain", 0.0, 1.0, self.sustain),
            ParamInfo::new(RELEASE, "release", 0.001, 3.0, self.release).log(),
            ParamInfo::new(CUTOFF, "cutoff", 50.0, 18_000.0, self.cutoff).log(),
            ParamInfo::new(LEVEL, "level", 0.0, 1.0, self.level),
            ParamInfo::new(RESONANCE, "resonance", 0.5, 18.0, self.resonance).log(),
            ParamInfo::new(ENV_AMOUNT, "filter env amt", 0.0, 6.0, self.env_amount),
            ParamInfo::new(FENV_ATTACK, "filter attack", 0.001, 2.0, self.fenv_a).log(),
            ParamInfo::new(FENV_DECAY, "filter decay", 0.001, 2.0, self.fenv_d).log(),
            ParamInfo::new(FENV_SUSTAIN, "filter sustain", 0.0, 1.0, self.fenv_s),
            ParamInfo::new(FENV_RELEASE, "filter release", 0.001, 3.0, self.fenv_r).log(),
            ParamInfo::new(VEL_FILTER, "vel->cutoff", 0.0, 4.0, self.vel_filter),
            ParamInfo::new(PWM, "pulse width", 0.05, 0.95, self.pwm),
            ParamInfo::new(LFO_RATE, "lfo rate", 0.05, 20.0, self.lfo_rate).log(),
            ParamInfo::new(LFO_PITCH, "lfo->pitch", 0.0, 1.0, self.lfo_pitch),
            ParamInfo::new(LFO_CUTOFF, "lfo->cutoff", 0.0, 2.0, self.lfo_cutoff),
        ]
    }

    fn all_notes_off(&mut self) {
        self.sustain_ped = false;
        for v in &mut self.voices {
            v.held = false;
            if v.stage != Stage::Idle {
                v.stage = Stage::Release;
                v.fstage = Stage::Release;
            }
        }
    }

    fn set_param(&mut self, id: u32, value: f32) {
        use synth_param::*;
        match id {
            WAVE => self.wave = (value.round() as u32).min(4),
            ATTACK => self.attack = value.max(0.001),
            DECAY => self.decay = value.max(0.001),
            SUSTAIN => self.sustain = value.clamp(0.0, 1.0),
            RELEASE => self.release = value.max(0.001),
            CUTOFF => self.cutoff = value.clamp(20.0, 20_000.0),
            LEVEL => self.level = value.clamp(0.0, 1.0),
            RESONANCE => self.resonance = value.clamp(0.5, 18.0),
            ENV_AMOUNT => self.env_amount = value.clamp(0.0, 6.0),
            FENV_ATTACK => self.fenv_a = value.max(0.001),
            FENV_DECAY => self.fenv_d = value.max(0.001),
            FENV_SUSTAIN => self.fenv_s = value.clamp(0.0, 1.0),
            FENV_RELEASE => self.fenv_r = value.max(0.001),
            VEL_FILTER => self.vel_filter = value.clamp(0.0, 4.0),
            PWM => self.pwm = value.clamp(0.05, 0.95),
            LFO_RATE => self.lfo_rate = value.clamp(0.0, 20.0),
            LFO_PITCH => self.lfo_pitch = value.clamp(0.0, 1.0),
            LFO_CUTOFF => self.lfo_cutoff = value.clamp(0.0, 2.0),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------

pub fn pitch_to_freq(pitch: f32) -> f32 {
    440.0 * 2f32.powf((pitch - 69.0) / 12.0)
}
