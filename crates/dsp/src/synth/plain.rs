//! **The synth as it was**: one oscillator, one filter, two envelopes and a
//! sine, sample by sample.
//!
//! A project made before there was anything else is played by this, and comes
//! out bit for bit as it did (`tests/synth_unchanged.rs` holds it to a frozen
//! copy). So the sums here are not to be improved, only arranged better: a
//! voice goes through a whole stretch at once, and what would come out the same
//! as a sample ago is not worked out again, which is most of it while a filter
//! stands still.

use std::f32::consts::TAU;

use applause_plugin::NoteExpr;

use super::env::Stage;
use super::voice::Adopted;
use super::{Bend, N_VOICES};
use crate::effects::common::{fd, poly_blep, square_blep, BiquadState, Lfo};
use crate::pitch_to_freq;

#[derive(Clone, Copy)]
pub(super) struct Voice {
    pitch: u8,
    freq: f32,
    phase: f32,
    /// How hard it was struck.
    amp: f32,
    env: f32,
    stage: Stage,
    fenv: f32,
    fstage: Stage,
    filt: BiquadState,
    lfo: f32,
    /// The triangle is the running sum of a square.
    tri: f32,
    age: u64,
    held: bool,
    tune: f32,
    tune_now: f32,
    modulation: f32,
}

impl Voice {
    const IDLE: Self = Self {
        pitch: 0,
        freq: 0.0,
        phase: 0.0,
        amp: 0.0,
        env: 0.0,
        stage: Stage::Idle,
        fenv: 0.0,
        fstage: Stage::Idle,
        filt: BiquadState {
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        },
        lfo: 0.0,
        tri: 0.0,
        age: 0,
        held: false,
        tune: 0.0,
        tune_now: 0.0,
        modulation: 0.0,
    };
}

/// How far the mod wheel takes the vibrato, in semitones, on top of the LFO's
/// own depth: General MIDI's half a semitone.
pub(super) const WHEEL_VIBRATO: f32 = 0.5;

/// The knobs, at this moment.
#[derive(Clone, Copy)]
pub(super) struct Set {
    pub(super) sr: f32,
    pub(super) wave: u32,
    pub(super) pwm: f32,
    /// Attack, decay, sustain and release.
    pub(super) amp: [f32; 4],
    pub(super) filt: [f32; 4],
    pub(super) cutoff: f32,
    pub(super) q: f32,
    pub(super) env_amount: f32,
    pub(super) vel_filter: f32,
    pub(super) lfo_rate: f32,
    pub(super) lfo_pitch: f32,
    pub(super) lfo_cutoff: f32,
}

/// What the old engine keeps.
pub(super) struct Plain {
    voices: [Voice; N_VOICES],
    clock: u64,
    /// Whether the LFO was wanted when this block began.
    lfo_on: bool,
}

impl Plain {
    pub(super) fn new() -> Self {
        Self {
            voices: [Voice::IDLE; N_VOICES],
            clock: 0,
            lfo_on: false,
        }
    }

    /// Forget every note, but not how many there have been.
    pub(super) fn clear(&mut self) {
        self.voices = [Voice::IDLE; N_VOICES];
    }

    pub(super) fn sounding(&self) -> bool {
        self.voices.iter().any(|v| v.stage != Stage::Idle)
    }

    pub(super) fn note_on(&mut self, pitch: u8, velocity: f32) {
        // One with nothing to do, or the oldest.
        let idle = self.voices.iter().position(|v| v.stage == Stage::Idle);
        let oldest = || (0..N_VOICES).min_by_key(|k| self.voices[*k].age);
        let slot = idle.or_else(oldest).unwrap_or(0);
        let v = &mut self.voices[slot];
        *v = Voice {
            pitch,
            freq: pitch_to_freq(pitch as f32),
            amp: velocity.clamp(0.0, 1.0),
            stage: Stage::Attack,
            fstage: Stage::Attack,
            age: self.clock,
            held: true,
            // The wave goes on from where it was, and so does the envelope.
            phase: v.phase,
            env: v.env,
            ..Voice::IDLE
        };
        self.clock += 1;
    }

    /// Go on to `pitch` with the voice that has `from`. Whether there was one.
    pub(super) fn slur(&mut self, from: u8, pitch: u8) -> bool {
        let has = |v: &&mut Voice| v.held && v.pitch == from && v.stage != Stage::Idle;
        let Some(v) = self.voices.iter_mut().filter(has).min_by_key(|v| v.age) else {
            return false;
        };
        (v.pitch, v.freq) = (pitch, pitch_to_freq(pitch as f32));
        // A bend that ends at this pitch has got there: it is not slid out of.
        (v.tune, v.tune_now, v.modulation) = (0.0, 0.0, 0.0);
        v.age = self.clock;
        self.clock += 1;
        true
    }

    pub(super) fn note_off(&mut self, pitch: u8, pedal: bool) {
        for v in &mut self.voices {
            if v.pitch == pitch && !matches!(v.stage, Stage::Idle | Stage::Release) {
                v.held = false;
                if !pedal {
                    v.stage = Stage::Release;
                    v.fstage = Stage::Release;
                }
            }
        }
    }

    /// The pedal is up: what it was holding goes.
    pub(super) fn pedal_up(&mut self) {
        for v in &mut self.voices {
            if !v.held && !matches!(v.stage, Stage::Idle | Stage::Release) {
                v.stage = Stage::Release;
                v.fstage = Stage::Release;
            }
        }
    }

    pub(super) fn all_off(&mut self) {
        for v in &mut self.voices {
            v.held = false;
            if v.stage != Stage::Idle {
                v.stage = Stage::Release;
                v.fstage = Stage::Release;
            }
        }
    }

    /// One note's own bend or modulation: the newest voice still held on that
    /// key. One in its release has let go, and a curve for the next note on the
    /// same key must not bend its tail.
    pub(super) fn expression(&mut self, pitch: u8, which: NoteExpr, value: f32) {
        let held = |v: &&mut Voice| v.held && v.pitch == pitch && v.stage != Stage::Idle;
        let Some(v) = self.voices.iter_mut().filter(held).max_by_key(|v| v.age) else {
            return;
        };
        match which {
            NoteExpr::Tuning => v.tune = value,
            NoteExpr::Modulation => v.modulation = value.clamp(0.0, 1.0),
            // It has nothing that listens to pressure.
            NoteExpr::Pressure => {}
        }
    }

    /// A block is about to be played. Whether there is an LFO in it is decided
    /// here, and not where the wheel moves.
    pub(super) fn begin(&mut self, set: &Set, wheel: f32) {
        self.lfo_on = set.lfo_pitch > 0.0 || set.lfo_cutoff > 0.0 || wheel > 0.0;
    }

    /// Add every voice into `mix`, which no note begins or ends in.
    pub(super) fn add(&mut self, mix: &mut [f32], set: &Set, bend: &Bend, wheel: f32) {
        let glide = 1.0 - (-1.0 / (0.004 * set.sr)).exp();
        for v in &mut self.voices {
            if v.stage != Stage::Idle {
                v.add(mix, set, bend.times, wheel, self.lfo_on, glide);
            }
        }
    }

    /// Every note there is, for the new engine to go on with, and none left.
    pub(super) fn hand_over(&mut self, wave: u32) -> [Option<Adopted>; N_VOICES] {
        // Where the new waves are when the old ones begin: its saw jumps half
        // way round, and its triangle is a quarter behind.
        let ahead = [0.0, 0.5, 0.0, 0.75, 0.0][wave.min(4) as usize];
        let old = std::mem::replace(&mut self.voices, [Voice::IDLE; N_VOICES]);
        old.map(|v| {
            (v.stage != Stage::Idle).then(|| Adopted {
                pitch: v.pitch,
                velocity: v.amp,
                held: v.held,
                age: v.age,
                tune: v.tune,
                modulation: v.modulation,
                amp: (v.stage, v.env),
                filt: (v.fstage, v.fenv),
                phase: (v.phase + ahead).fract(),
                lfo: v.lfo,
                filtered: [v.filt.y1, v.filt.y2],
            })
        })
    }

    /// Take the notes back.
    pub(super) fn adopt(&mut self, notes: [Option<Adopted>; N_VOICES], wave: u32) {
        let ahead = [0.0, 0.5, 0.0, 0.25, 0.0][wave.min(4) as usize];
        for (v, n) in self.voices.iter_mut().zip(notes) {
            *v = Voice::IDLE;
            let Some(n) = n else { continue };
            let [y1, y2] = n.filtered;
            *v = Voice {
                pitch: n.pitch,
                freq: pitch_to_freq(n.pitch as f32),
                phase: (n.phase + ahead).fract(),
                amp: n.velocity,
                env: n.amp.1,
                stage: n.amp.0,
                fenv: n.filt.1,
                fstage: n.filt.0,
                filt: BiquadState {
                    x1: y1,
                    x2: y2,
                    y1,
                    y2,
                },
                lfo: n.lfo,
                tri: 0.0,
                age: n.age,
                held: n.held,
                tune: n.tune,
                tune_now: n.tune,
                modulation: n.modulation,
            };
            self.clock = self.clock.max(n.age + 1);
        }
    }

    /// What the newest note is doing, for whoever draws it.
    pub(super) fn newest(&self) -> Option<Seen> {
        let on = self.voices.iter().filter(|v| v.stage != Stage::Idle);
        let sounding = on.clone().count();
        let v = on.max_by_key(|v| v.age)?;
        Some(Seen {
            sounding,
            pitch: f32::from(v.pitch) + v.tune_now,
            velocity: v.amp,
            amp: (v.stage, v.env),
            filt: (v.fstage, v.fenv),
            lfo: (v.lfo * TAU).sin(),
        })
    }
}

/// What is worth showing of a note.
pub(super) struct Seen {
    pub(super) sounding: usize,
    pub(super) pitch: f32,
    pub(super) velocity: f32,
    pub(super) amp: (Stage, f32),
    pub(super) filt: (Stage, f32),
    pub(super) lfo: f32,
}

impl Voice {
    fn add(&mut self, mix: &mut [f32], set: &Set, bend: f32, wheel: f32, lfo_on: bool, glide: f32) {
        let v = self;
        let sr = set.sr;
        let vibrato = set.lfo_pitch + WHEEL_VIBRATO * (wheel + v.modulation).min(1.0);
        let lfo_on = lfo_on || v.modulation > 0.0;
        let highest = (sr * 0.45).max(20.0);
        // What the last sample's pitch and filter came from, and what they came
        // to.
        let (mut semis_was, mut pitch_mul) = (0.0f32, 1.0f32);
        let (mut oct_was, mut c) = (f32::NAN, [0.0; 5]);
        for out in mix {
            let mut lfo_voice = Lfo { phase: v.lfo };
            let lfo = if lfo_on {
                lfo_voice.next(set.lfo_rate, sr)
            } else {
                0.0
            };
            v.lfo = lfo_voice.phase;

            v.tune_now += (v.tune - v.tune_now) * glide;
            let semis = lfo * vibrato + v.tune_now;
            if semis != semis_was {
                semis_was = semis;
                pitch_mul = if semis != 0.0 {
                    (semis / 12.0).exp2()
                } else {
                    1.0
                };
            }
            let dt = (v.freq * (bend * pitch_mul) / sr).clamp(0.0, 0.49);
            let raw = osc(set.wave, v.phase, dt, set.pwm, &mut v.tri);
            v.phase += dt;
            if v.phase >= 1.0 {
                v.phase -= 1.0;
            }

            let mut oct = v.fenv * set.env_amount + v.amp * set.vel_filter;
            if set.lfo_cutoff > 0.0 {
                oct += lfo * set.lfo_cutoff;
            }
            if oct != oct_was {
                oct_was = oct;
                // The floor under the upper bound is for a sample rate so low
                // that the two would change places.
                let fc = (set.cutoff * oct.exp2()).clamp(20.0, highest);
                c = low_pass(sr, fc, set.q);
            }
            let filtered = biquad_step(&c, &mut v.filt, raw);

            *out += filtered * v.env * v.amp;

            advance_env(&mut v.env, &mut v.stage, sr, set.amp);
            advance_env(&mut v.fenv, &mut v.fstage, sr, set.filt);
            if v.stage == Stage::Idle {
                break;
            }
        }
    }
}

#[inline]
fn osc(wave: u32, phase: f32, dt: f32, pwm: f32, prev_tri: &mut f32) -> f32 {
    match wave {
        0 => (phase * TAU).sin(),
        2 => square_blep(phase, dt, 0.5),
        3 => {
            // It leaks a little, or it would drift off over a long note.
            let sq = square_blep(phase, dt, 0.5);
            let tri = dt * 4.0 * sq + (1.0 - dt * 0.5) * *prev_tri;
            *prev_tri = tri;
            (tri * 0.9).clamp(-1.0, 1.0)
        }
        4 => square_blep(phase, dt, pwm.clamp(0.05, 0.95)),
        _ => 2.0 * phase - 1.0 - poly_blep(phase, dt),
    }
}

#[inline]
fn advance_env(env: &mut f32, stage: &mut Stage, sr: f32, [a, d, s, rel]: [f32; 4]) {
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

/// The cookbook's low pass: what `biquad_coeffs` says of one, without the gain
/// that only its other filters have, which takes as long as the rest.
#[inline]
fn low_pass(sr: f32, freq: f32, q: f32) -> [f32; 5] {
    let w0 = TAU * (freq / sr.max(1.0)).clamp(1e-5, 0.49);
    let (sn, cs) = (w0.sin(), w0.cos());
    let alpha = sn / (2.0 * q.max(1e-3));
    let k = (1.0 - cs) * 0.5;
    let a0 = 1.0 + alpha;
    [
        k / a0,
        (1.0 - cs) / a0,
        k / a0,
        -2.0 * cs / a0,
        (1.0 - alpha) / a0,
    ]
}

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
