//! **The SoundFont player** — `.sf2` and `.sf3` sample playback with a synth's
//! voice section on top.
//!
//! The file supplies the *sound*: samples, key and velocity zones, loop points,
//! tuning, pan, and each zone's own volume envelope. Everything after that is
//! this module's: an amp envelope that can follow the file or be set by hand,
//! poly / mono / legato voicing with portamento, a resonant multimode filter
//! with its own envelope and key tracking, and a modulation section of one
//! envelope and two LFOs routed through a four-slot matrix.
//!
//! # What is taken from the file, and what is not
//!
//! Parsing is `rustysynth`'s (its reader, not its synthesizer), which knows no
//! packed samples: an `.sf3` is unpacked for it first. The SF2
//! generators this player honours are the ones that decide what a note *is*:
//! key/velocity ranges, sample addresses and loops (including loop-until-
//! release), root key, coarse/fine/scale tuning, initial attenuation, pan,
//! exclusive class, and the whole volume envelope with its key scaling.
//!
//! The file's own modulation — its vibrato and modulation LFOs, modulation
//! envelope and filter — plays underneath this module's, unless
//! [`param::BANK_MOD`] is off.
//!
//! What a bank says of its own about how hard a key is struck, and about which
//! key it is, is followed too: its *modulators*, which the parser skips and
//! [`applause_audio_file::soundfont::layers`] reads. They are worked out once,
//! as a note starts. A piano whose filter rests nearly closed and is opened by
//! the velocity is dull and all but silent without them. Those that follow a
//! controller are not played; the wheel and the pressure deepen the vibrato, as
//! the format has it for a bank that says nothing.
//!
//! # Loading
//!
//! [`load`] reads a file once per process: instances of the same file share
//! one [`Bank`] through an `Arc`, so a GM set on eight tracks is in memory
//! once. Reading happens wherever the instance is built — off the audio
//! thread, always — and the last reference is dropped wherever the engine
//! retires the processor, which is its disposal thread, never the callback.
//!
//! # Realtime
//!
//! Like every processor in this crate, nothing in [`Plugin::process`]
//! allocates: the voices, the held-key stack and the mod routing are sized at
//! construction, and the sample data is only ever read.

use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::SystemTime;

pub use applause_audio_file::soundfont::is_named as is_bank;
use applause_audio_file::soundfont::layers::{number, Layer, Mod};
use applause_audio_file::soundfont::SoundFont;
use applause_plugin::{NoteEvent, NoteExpr, Outs, ParamInfo, Plugin, PluginKind, Slurs};

use crate::parts::care::Care;
use crate::parts::read::{read_at, Kernel, Sound, SPAN};
use crate::parts::wide::{on_path, Eight, Path as Sums};
use crate::synth::fast::{exp2, tan};

/// How many notes' worth of layers can sound at once. A GM piano note is two
/// voices (a stereo pair), so this is about thirty keys with their releases.
pub const N_VOICES: usize = 64;

/// Modulation is computed once per this many samples, per voice — pitch,
/// cutoff, pan and gain. The envelopes and the audio path run every sample;
/// the gain is ramped across the interval so nothing steps audibly.
const CTRL: u32 = 16;

/// As many times as fast as it was recorded a sample may be read and nothing of
/// it fold back down: two octaves up. Past that some of it does.
const FASTEST: f64 = 4.0;

/// The most samples of the source looked at at once.
const STRETCH: usize = 640;

/// Below this a voice is silence (-80 dB).
const SILENCE: f32 = 1e-4;

/// `ln(SILENCE)`: a multiplicative segment of `t` seconds falls this far.
const LN_SILENCE: f32 = -9.21;

/// The output trim. A GM bank's loudest voice is near full scale on its own.
const HEADROOM: f32 = 0.5;

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

/// Parameter ids. **Stable** — a saved project stores them, so never renumber.
pub mod param {
    // --- source ---
    /// Which preset: `bank × 128 + program`. Sparse; see `ParamInfo::choices`.
    pub const PRESET: u32 = 0;
    /// Output level, dB.
    pub const VOLUME: u32 = 1;
    /// Semitones of transpose; what it moves is [`TRANSPOSE_MODE`]'s choice.
    pub const TRANSPOSE: u32 = 2;
    /// Fine tune, cents.
    pub const TUNE: u32 = 3;
    /// 0 = every note plays at full level; 1 = the bank's velocity curve,
    /// which is SF2's unless it says otherwise.
    pub const VEL_SENS: u32 = 4;

    // --- voicing ---
    /// 0 poly, 1 mono (each note retriggers), 2 legato (overlaps glide).
    pub const VOICE_MODE: u32 = 5;
    /// 0 off, 1 always, 2 only between overlapping notes.
    pub const GLIDE_MODE: u32 = 6;
    /// Portamento time, seconds, whatever the interval.
    pub const GLIDE_TIME: u32 = 7;
    /// Pitch-bend range, semitones.
    pub const BEND_RANGE: u32 = 8;

    // --- amp envelope ---
    /// 0 = each zone's own envelope from the file, 1 = the four below.
    pub const AMP_SOURCE: u32 = 9;
    pub const AMP_ATTACK: u32 = 10;
    pub const AMP_DECAY: u32 = 11;
    pub const AMP_SUSTAIN: u32 = 12;
    pub const AMP_RELEASE: u32 = 13;

    // --- filter ---
    /// 0 off, 1 LP 12, 2 LP 24, 3 HP 12, 4 HP 24, 5 BP.
    pub const FILTER_MODE: u32 = 14;
    pub const CUTOFF: u32 = 15;
    /// 0..1.
    pub const RESONANCE: u32 = 16;
    /// Filter envelope depth, octaves (bipolar).
    pub const FILTER_ENV: u32 = 17;
    /// 0..1: how far the cutoff follows the key, 1 = an octave per octave
    /// around middle C.
    pub const KEYTRACK: u32 = 18;
    /// Velocity → cutoff, octaves at full velocity.
    pub const FILTER_VEL: u32 = 19;
    pub const FENV_ATTACK: u32 = 20;
    pub const FENV_DECAY: u32 = 21;
    pub const FENV_SUSTAIN: u32 = 22;
    pub const FENV_RELEASE: u32 = 23;

    // --- modulation envelope ---
    pub const MENV_ATTACK: u32 = 24;
    pub const MENV_DECAY: u32 = 25;
    pub const MENV_SUSTAIN: u32 = 26;
    pub const MENV_RELEASE: u32 = 27;

    // --- LFOs: `LFO1_* + 4` is the same knob on LFO 2 ---
    /// 0 sine, 1 triangle, 2 saw, 3 square, 4 sample & hold.
    pub const LFO1_SHAPE: u32 = 28;
    pub const LFO1_RATE: u32 = 29;
    /// Seconds to fade in from the start of the note.
    pub const LFO1_DELAY: u32 = 30;
    /// 0 = free-running (every voice in phase), 1 = restarts with each note.
    pub const LFO1_SYNC: u32 = 31;
    pub const LFO2_SHAPE: u32 = 32;
    pub const LFO2_RATE: u32 = 33;
    pub const LFO2_DELAY: u32 = 34;
    pub const LFO2_SYNC: u32 = 35;

    // --- mod matrix: slot `n` is `MOD_SOURCE + 3n`, `MOD_DEST + 3n`, `MOD_AMOUNT + 3n` ---
    pub const MOD_SOURCE: u32 = 36;
    pub const MOD_DEST: u32 = 37;
    pub const MOD_AMOUNT: u32 = 38;
    /// How many matrix slots there are.
    pub const MOD_SLOTS: u32 = 4;

    // --- added later, so numbered after the matrix ---
    /// 1 (default) = the bank's own LFOs, modulation envelope and filter play,
    /// under everything this player adds; 0 = only this player's.
    pub const BANK_MOD: u32 = 48;
    /// 0 (default) = transpose moves the key *before* a zone is chosen, so a
    /// multisampled instrument plays its other samples; 1 = the same zones as
    /// untransposed, repitched, like a coarse tune.
    pub const TRANSPOSE_MODE: u32 = 49;
    /// How carefully the samples are read between, as [`Care`](super::Care) has
    /// it: 2 (default) is the most.
    pub const QUALITY: u32 = 50;
}

const VOICE_MODES: &[&str] = &["Poly", "Mono", "Legato"];
const GLIDE_MODES: &[&str] = &["Off", "Always", "Legato"];
const AMP_SOURCES: &[&str] = &["SoundFont", "Custom"];
const FILTER_MODES: &[&str] = &["Off", "LP 12", "LP 24", "HP 12", "HP 24", "BP"];
const LFO_SHAPES: &[&str] = &["Sine", "Triangle", "Saw", "Square", "S&H"];
const LFO_SYNCS: &[&str] = &["Free", "Retrigger"];
const OFF_ON: &[&str] = &["Off", "On"];
const TRANSPOSE_MODES: &[&str] = &["Remap keys", "Pitch shift"];

/// Modulation sources, in matrix order.
const SOURCES: &[&str] = &[
    "Mod Env",
    "LFO 1",
    "LFO 2",
    "Velocity",
    "Mod Wheel",
    "Aftertouch",
    "Key",
    "Random",
];
/// Modulation destinations, in matrix order.
const DESTS: &[&str] = &[
    "Off",
    "Pitch",
    "Cutoff",
    "Resonance",
    "Volume",
    "Pan",
    "LFO 1 depth",
    "LFO 2 depth",
];

mod src {
    pub const MOD_ENV: usize = 0;
    pub const LFO1: usize = 1;
    pub const LFO2: usize = 2;
    pub const VELOCITY: usize = 3;
    pub const WHEEL: usize = 4;
    pub const PRESSURE: usize = 5;
    pub const KEY: usize = 6;
    pub const RANDOM: usize = 7;
    pub const COUNT: usize = 8;
}

mod dest {
    pub const OFF: usize = 0;
    pub const PITCH: usize = 1;
    pub const CUTOFF: usize = 2;
    pub const RESONANCE: usize = 3;
    pub const VOLUME: usize = 4;
    pub const PAN: usize = 5;
    pub const LFO1_DEPTH: usize = 6;
    pub const LFO2_DEPTH: usize = 7;
    pub const COUNT: usize = 8;
}

/// What a full-scale matrix amount means at each destination: semitones,
/// octaves, resonance, dB, pan, depth.
const DEST_SCALE: [f32; dest::COUNT] = [0.0, 24.0, 8.0, 1.0, 24.0, 1.0, 1.0, 1.0];

/// A matrix amount as it acts: `a·|a|`, so the small amounts — a vibrato is a
/// fraction of a semitone of a 24-semitone range — get most of the travel.
fn curve(amount: f32) -> f32 {
    amount * amount.abs()
}

// ---------------------------------------------------------------------------
// The file
// ---------------------------------------------------------------------------

/// How a zone's sample loops.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Looping {
    No,
    /// Round the loop for as long as the voice sounds.
    Always,
    /// Round the loop until the key is released, then on to the end.
    UntilRelease,
}

/// One zone's volume envelope, as the file describes it: seconds and a linear
/// sustain level, plus the key scaling of hold and decay (timecents per key
/// away from middle C).
#[derive(Clone, Copy, Debug)]
struct ZoneEnv {
    delay: f32,
    attack: f32,
    hold: f32,
    decay: f32,
    sustain: f32,
    release: f32,
    key_to_hold: i32,
    key_to_decay: i32,
}

impl ZoneEnv {
    const NONE: ZoneEnv = ZoneEnv {
        delay: 0.0,
        attack: 0.0,
        hold: 0.0,
        decay: 0.0,
        sustain: 0.0,
        release: 0.0,
        key_to_hold: 0,
        key_to_decay: 0,
    };
}

/// What a zone's own generators do besides play its sample: SF2's two LFOs,
/// its modulation envelope and its low-pass filter. Played under this
/// player's own modulation when [`param::BANK_MOD`] is on.
#[derive(Clone, Copy, Debug)]
struct BankMod {
    /// Delay (seconds) and rate (Hz) of the modulation LFO and the vibrato LFO.
    mod_lfo: (f32, f32),
    vib_lfo: (f32, f32),
    /// Semitones at full excursion.
    mod_lfo_pitch: f32,
    vib_lfo_pitch: f32,
    mod_env_pitch: f32,
    /// The filter's cutoff in absolute cents (8.176 Hz × 2^(c/1200)), its
    /// resonance in dB, and how far the LFO and envelope move it, in cents.
    fc: f32,
    q_db: f32,
    mod_lfo_fc: f32,
    mod_env_fc: f32,
    /// dB at full excursion.
    mod_lfo_vol: f32,
    menv: ZoneEnv,
    /// Whether the filter does anything: SF2's "off" is a cutoff of 13500
    /// cents (about 20 kHz), which most zones leave it at.
    filtered: bool,
}

impl BankMod {
    /// Nothing: what a zone with none of these generators means.
    const NONE: BankMod = BankMod {
        mod_lfo: (0.0, 8.176),
        vib_lfo: (0.0, 8.176),
        mod_lfo_pitch: 0.0,
        vib_lfo_pitch: 0.0,
        mod_env_pitch: 0.0,
        fc: 13_500.0,
        q_db: 0.0,
        mod_lfo_fc: 0.0,
        mod_env_fc: 0.0,
        mod_lfo_vol: 0.0,
        menv: ZoneEnv::NONE,
        filtered: false,
    };

    fn is_filtered(&self) -> bool {
        self.fc < 13_499.0 || self.mod_lfo_fc != 0.0 || self.mod_env_fc != 0.0
    }
}

/// A preset zone and an instrument zone, merged: everything one voice needs
/// to know about its sample, flattened so starting a note is a copy.
#[derive(Clone, Copy, Debug)]
struct Zone {
    key_lo: u8,
    key_hi: u8,
    vel_lo: u8,
    vel_hi: u8,
    start: u32,
    end: u32,
    loop_start: u32,
    loop_end: u32,
    looping: Looping,
    /// The key the sample sounds at unrepitched.
    root: f32,
    /// Semitones, coarse + fine + the sample's own correction.
    tune: f32,
    /// Semitones of pitch per key: 1.0 normally, 0 for a drum that should not
    /// follow the keyboard.
    scale: f32,
    /// The sample's own rate, Hz.
    rate: f32,
    /// Linear gain from the zone's initial attenuation.
    gain: f32,
    /// -1 (left) to 1 (right).
    pan: f32,
    env: ZoneEnv,
    bm: BankMod,
    /// Nonzero: starting a note in this class cuts any other note in it (an
    /// open hi-hat choked by a closed one).
    exclusive: i32,
    /// Which sample of the file it plays.
    sample: usize,
    /// What a note moves of all this: which of [`Bank::mods`].
    mods: usize,
    /// How many samples in a note begins, which only those say.
    skip: u32,
}

impl Zone {
    /// Move the setting of this number by so much, counted as the file counts
    /// it. What has no place here is let be.
    ///
    /// Everything is kept to what the format allows, as a damaged file may ask
    /// for anything.
    fn push(&mut self, setting: usize, by: f32) {
        let times = |x: &mut f32| *x = (*x * (by / 1200.0).exp2()).min(10_000.0);
        let add = |x: &mut f32, by: f32, most: f32| *x = (*x + by).clamp(-most, most);
        let keyed = |x: &mut i32| *x = x.saturating_add(by as i32).clamp(-1200, 1200);
        let bm = &mut self.bm;
        match setting {
            number::START => self.skip = self.skip.saturating_add_signed(by as i32),
            number::START_COARSE => {
                self.skip = self.skip.saturating_add_signed((by * 32_768.0) as i32);
            }
            number::WOBBLE_PITCH => add(&mut bm.mod_lfo_pitch, by * 0.01, 120.0),
            number::VIBRATO_PITCH => add(&mut bm.vib_lfo_pitch, by * 0.01, 120.0),
            number::SECOND_PITCH => add(&mut bm.mod_env_pitch, by * 0.01, 120.0),
            number::CUTOFF => bm.fc = (bm.fc + by).clamp(1_500.0, 13_500.0),
            number::RESONANCE => bm.q_db = (bm.q_db + by * 0.1).clamp(0.0, 96.0),
            number::WOBBLE_CUTOFF => add(&mut bm.mod_lfo_fc, by, 12_000.0),
            number::SECOND_CUTOFF => add(&mut bm.mod_env_fc, by, 12_000.0),
            number::WOBBLE_VOLUME => add(&mut bm.mod_lfo_vol, by * 0.1, 96.0),
            number::PAN => add(&mut self.pan, by / 500.0, 1.0),
            number::WOBBLE => times(&mut bm.mod_lfo.0),
            number::WOBBLE_HERTZ => times(&mut bm.mod_lfo.1),
            number::VIBRATO => times(&mut bm.vib_lfo.0),
            number::VIBRATO_HERTZ => times(&mut bm.vib_lfo.1),
            number::ATTENUATION => self.gain *= db_to_gain(-by * 0.1),
            number::COARSE => add(&mut self.tune, by, 120.0),
            number::FINE => add(&mut self.tune, by * 0.01, 120.0),
            _ => {
                let (env, part, is_amp) = match setting {
                    n if (number::SECOND..number::SECOND + 8).contains(&n) => {
                        (&mut bm.menv, n - number::SECOND, false)
                    }
                    n if (number::AMP..number::AMP + 8).contains(&n) => {
                        (&mut self.env, n - number::AMP, true)
                    }
                    _ => return,
                };
                match part {
                    0 => times(&mut env.delay),
                    1 => times(&mut env.attack),
                    2 => times(&mut env.hold),
                    3 => times(&mut env.decay),
                    4 if is_amp => {
                        env.sustain = (env.sustain * db_to_gain(-by * 0.1)).min(1.0);
                    }
                    4 => env.sustain = (env.sustain - by * 0.001).clamp(0.0, 1.0),
                    5 => times(&mut env.release),
                    6 => keyed(&mut env.key_to_hold),
                    _ => keyed(&mut env.key_to_decay),
                }
            }
        }
        self.bm.filtered = self.bm.is_filtered();
    }

    /// As `mods` have it for a key struck at `velocity`, of which `sens` is how
    /// much it is to count for how loud a note is. Also whether they have a
    /// velocity curve of their own, in place of the usual one.
    fn struck(&self, mods: &[Mod], key: u8, velocity: u8, sens: f32) -> (Zone, bool) {
        let (mut zone, mut own_curve) = (*self, false);
        for m in mods {
            let mut by = m.at(key, velocity);
            let to = usize::from(m.to);
            if to == number::ATTENUATION && m.is_touch() {
                let full = m.at(key, 127);
                by = full + sens * (by - full);
                own_curve |= m.is_usual();
            }
            zone.push(to, by);
        }
        // A sound may be made softer than it was recorded, and no louder.
        zone.gain = zone.gain.min(1.0);
        zone.env.release = zone.env.release.max(0.01);
        (zone, own_curve)
    }

    fn contains(&self, key: u8, vel: u8) -> bool {
        (self.key_lo..=self.key_hi).contains(&key) && (self.vel_lo..=self.vel_hi).contains(&vel)
    }

    /// Samples once round its loop.
    fn round(&self) -> i64 {
        i64::from(self.loop_end) - i64::from(self.loop_start)
    }

    /// The source from its sample `at` on, going round the loop as often as it
    /// takes if it is to go `round`. Before it and after it is silence.
    fn unroll(&self, wave: &[i16], mut at: i64, round: bool, mut to: &mut [f32]) {
        let (start, end) = (i64::from(self.start), i64::from(self.end));
        let turn = i64::from(self.loop_end);
        while !to.is_empty() {
            if round && at >= turn {
                at = i64::from(self.loop_start) + (at - turn) % self.round();
            }
            let stop = if round { end.min(turn) } else { end };
            let left = to.len();
            let n = match at {
                at if at < start => left.min((start - at) as usize),
                at if at < stop => left.min((stop - at) as usize),
                _ => left,
            };
            let (now, rest) = to.split_at_mut(n);
            match at >= start && at < stop {
                true => {
                    let from = &wave[at as usize..at as usize + n];
                    let each = now.iter_mut().zip(from);
                    each.for_each(|(to, x)| *to = heard(*x));
                }
                false => now.fill(0.0),
            }
            at += n as i64;
            to = rest;
        }
    }
}

/// A sample as the file has it, as sound.
#[inline(always)]
fn heard(x: i16) -> f32 {
    f32::from(x) * (1.0 / 32_768.0)
}

/// One preset in a file: what a GM program number names.
#[derive(Debug)]
pub struct Preset {
    pub bank: u16,
    pub program: u8,
    pub name: String,
    zones: Vec<Zone>,
}

impl Preset {
    /// The value of [`param::PRESET`] that selects this preset.
    pub fn number(&self) -> u32 {
        self.bank as u32 * 128 + self.program as u32
    }

    /// How it reads in a list: `000:000 Acoustic Grand Piano`.
    pub fn label(&self) -> String {
        format!("{:03}:{:03} {}", self.bank, self.program, self.name)
    }
}

/// A SoundFont file, read and ready to play from.
pub struct Bank {
    name: String,
    file: rustysynth::SoundFont,
    /// Sorted by [`Preset::number`].
    presets: Vec<Preset>,
    /// What a note's key and velocity move in its zones, every list of it once.
    /// The first is empty.
    mods: Vec<Vec<Mod>>,
}

impl std::fmt::Debug for Bank {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bank")
            .field("name", &self.name)
            .field("presets", &self.presets.len())
            .finish()
    }
}

impl Bank {
    /// Read and check a file. Off the audio thread: a GM set is a hundred
    /// megabytes.
    pub fn read(path: &Path) -> Result<Self, String> {
        let shown = path.display();
        // Read whole, then parsed from memory: the parser reads the sample
        // data a value at a time, which through a `BufReader` took a GM bank
        // over a second and from a slice takes a fraction of that.
        let font = SoundFont::open(path).ok();
        let bytes = plain(path, font.as_ref()).map_err(|e| format!("{shown}: {e}"))?;
        let sf = rustysynth::SoundFont::new(&mut bytes.as_slice())
            .map_err(|e| format!("{shown} is not a SoundFont this player can read: {e}"))?;
        let name = match sf.get_info().get_bank_name().trim() {
            "" => path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            n => n.to_string(),
        };
        let mut presets = merge(&sf);
        if presets.is_empty() {
            return Err(format!("{shown} has no playable presets"));
        }
        let mods = moved(font.as_ref(), &mut presets);
        Ok(Self {
            name,
            file: sf,
            presets,
            mods,
        })
    }

    /// The name the file gives itself, or its file name.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn presets(&self) -> &[Preset] {
        &self.presets
    }

    /// The preset a [`param::PRESET`] value selects: that number exactly, or
    /// the nearest one below it, or the first. Total, so an automation lane or
    /// a preset number from another file always lands on *something*.
    pub fn preset_index(&self, number: f32) -> usize {
        let n = number.max(0.0).round() as u32;
        self.presets
            .iter()
            .rposition(|p| p.number() <= n)
            .unwrap_or(0)
    }

    fn wave(&self) -> &[i16] {
        self.file.get_wave_data()
    }
}

/// The bank as the parser takes it: with none of its samples packed, as they are
/// in an `.sf3`.
fn plain(path: &Path, font: Option<&SoundFont>) -> std::io::Result<Vec<u8>> {
    match font {
        Some(font) if font.is_packed() => font.unpacked(),
        // One that cannot be read here either is for the parser to speak of.
        _ => std::fs::read(path),
    }
}

/// Give each zone what moves it when a note starts, and all of that as a list.
///
/// The parser knows nothing of it, so it is read apart. Both go through the file
/// in its order, but may not agree on what in it is too damaged to play: the
/// zone that is meant is the next that plays the same sample over the same keys.
fn moved(font: Option<&SoundFont>, presets: &mut [Preset]) -> Vec<Vec<Mod>> {
    let mut all = vec![Vec::new()];
    let Some(font) = font.filter(|f| f.has_mods()) else {
        return all;
    };
    let mut places = HashMap::from([(Vec::new(), 0)]);
    for preset in presets {
        let Some(n) = font.numbered(preset.number()) else {
            continue;
        };
        let layers = font.layers(n);
        let mut left = layers.as_slice();
        for zone in &mut preset.zones {
            let is_it = |l: &Layer| {
                l.sample == zone.sample
                    && l.keys == [zone.key_lo, zone.key_hi]
                    && l.velocities == [zone.vel_lo, zone.vel_hi]
            };
            let Some(at) = left.iter().position(is_it) else {
                continue;
            };
            // One of nothing still says that there is none of what is usual.
            let told = |m: &&Mod| m.is_the_notes() && (m.amount != 0 || m.is_usual());
            let mods: Vec<Mod> = left[at].mods.iter().filter(told).copied().collect();
            left = &left[at + 1..];
            zone.mods = *places.entry(mods).or_insert_with_key(|mods| {
                all.push(mods.clone());
                all.len() - 1
            });
        }
    }
    all
}

/// Every preset in `sf` with its zones merged — the preset layer's generators
/// applied on top of the instrument layer's, which is the SF2 rule: preset
/// values are *offsets*. Time generators come out of `rustysynth` already as
/// multipliers on the preset side, so they multiply.
fn merge(sf: &rustysynth::SoundFont) -> Vec<Preset> {
    let headers = sf.get_sample_headers();
    let wave_len = sf.get_wave_data().len() as i64;
    let mut out = Vec::new();
    for p in sf.get_presets() {
        let mut zones = Vec::new();
        for pr in p.get_regions() {
            let Some(inst) = sf.get_instruments().get(pr.get_instrument_id()) else {
                continue;
            };
            for ir in inst.get_regions() {
                let key_lo = ir.get_key_range_start().max(pr.get_key_range_start());
                let key_hi = ir.get_key_range_end().min(pr.get_key_range_end());
                let vel_lo = ir
                    .get_velocity_range_start()
                    .max(pr.get_velocity_range_start());
                let vel_hi = ir.get_velocity_range_end().min(pr.get_velocity_range_end());
                if key_lo > key_hi || vel_lo > vel_hi {
                    continue;
                }
                let Some(h) = headers.get(ir.get_sample_id()) else {
                    continue;
                };
                let (start, end) = (ir.get_sample_start() as i64, ir.get_sample_end() as i64);
                if start < 0 || end > wave_len || end <= start {
                    continue;
                }
                let (ls, le) = (
                    ir.get_sample_start_loop() as i64,
                    ir.get_sample_end_loop() as i64,
                );
                // A loop must lie inside the sample and be at least two samples
                // long; otherwise the zone plays through once, which is what
                // rustysynth does too.
                let loop_ok = start <= ls && ls + 2 <= le && le <= end;
                let looping = match ir.get_sample_modes() {
                    _ if !loop_ok => Looping::No,
                    rustysynth::LoopMode::Continuous => Looping::Always,
                    rustysynth::LoopMode::LoopUntilNoteOff => Looping::UntilRelease,
                    rustysynth::LoopMode::NoLoop => Looping::No,
                };
                // Attenuation at 40%, as Polyphone and rustysynth do: most
                // banks were voiced on hardware that applied it that way.
                let atten_db = 0.4 * (ir.get_initial_attenuation() + pr.get_initial_attenuation());
                let sustain_db =
                    ir.get_sustain_volume_envelope() + pr.get_sustain_volume_envelope();
                zones.push(Zone {
                    key_lo: key_lo.clamp(0, 127) as u8,
                    key_hi: key_hi.clamp(0, 127) as u8,
                    vel_lo: vel_lo.clamp(0, 127) as u8,
                    vel_hi: vel_hi.clamp(0, 127) as u8,
                    start: start as u32,
                    end: end as u32,
                    loop_start: ls.max(0) as u32,
                    loop_end: le.max(0) as u32,
                    looping,
                    root: ir.get_root_key() as f32,
                    tune: (ir.get_coarse_tune() + pr.get_coarse_tune()) as f32
                        + 0.01 * (ir.get_fine_tune() + pr.get_fine_tune()) as f32,
                    scale: 0.01 * (ir.get_scale_tuning() + pr.get_scale_tuning()) as f32,
                    rate: h.get_sample_rate().max(1) as f32,
                    gain: db_to_gain(-atten_db.max(0.0)),
                    pan: ((ir.get_pan() + pr.get_pan()) / 50.0).clamp(-1.0, 1.0),
                    env: ZoneEnv {
                        delay: ir.get_delay_volume_envelope() * pr.get_delay_volume_envelope(),
                        attack: ir.get_attack_volume_envelope() * pr.get_attack_volume_envelope(),
                        hold: ir.get_hold_volume_envelope() * pr.get_hold_volume_envelope(),
                        decay: ir.get_decay_volume_envelope() * pr.get_decay_volume_envelope(),
                        sustain: db_to_gain(-sustain_db.max(0.0)),
                        // Clamped like rustysynth's: a release under 10 ms
                        // clicks.
                        release: (ir.get_release_volume_envelope()
                            * pr.get_release_volume_envelope())
                        .max(0.01),
                        key_to_hold: ir.get_key_number_to_volume_envelope_hold()
                            + pr.get_key_number_to_volume_envelope_hold(),
                        key_to_decay: ir.get_key_number_to_volume_envelope_decay()
                            + pr.get_key_number_to_volume_envelope_decay(),
                    },
                    bm: bank_mod(ir, pr),
                    exclusive: ir.get_exclusive_class(),
                    sample: ir.get_sample_id(),
                    mods: 0,
                    skip: 0,
                });
            }
        }
        if zones.is_empty() {
            continue;
        }
        out.push(Preset {
            bank: p.get_bank_number().clamp(0, u16::MAX as i32) as u16,
            program: p.get_patch_number().clamp(0, 127) as u8,
            name: p.get_name().trim().to_string(),
            zones,
        });
    }
    out.sort_by_key(|p| p.number());
    // Two presets claiming one number: the first wins, as in every player.
    out.dedup_by_key(|p| p.number());
    out
}

/// A zone's own modulation, instrument and preset level combined the way SF2
/// combines them: rustysynth hands back the instrument's times and
/// frequencies in seconds and hertz and the preset's as multipliers of them;
/// depths add.
fn bank_mod(ir: &rustysynth::InstrumentRegion, pr: &rustysynth::PresetRegion) -> BankMod {
    let cents = |hz: f32| 1200.0 * (hz.max(1e-3) / 8.176).log2();
    let fc = cents(ir.get_initial_filter_cutoff_frequency())
        + 1200.0 * pr.get_initial_filter_cutoff_frequency().max(1e-6).log2();
    let mod_lfo_fc = (ir.get_modulation_lfo_to_filter_cutoff_frequency()
        + pr.get_modulation_lfo_to_filter_cutoff_frequency()) as f32;
    let mod_env_fc = (ir.get_modulation_envelope_to_filter_cutoff_frequency()
        + pr.get_modulation_envelope_to_filter_cutoff_frequency()) as f32;
    // Per mille of full scale, as a tenth: 100 here is all the way down.
    let sustain = ir.get_sustain_modulation_envelope() + pr.get_sustain_modulation_envelope();
    let mut bm = BankMod {
        mod_lfo: (
            ir.get_delay_modulation_lfo() * pr.get_delay_modulation_lfo(),
            ir.get_frequency_modulation_lfo() * pr.get_frequency_modulation_lfo(),
        ),
        vib_lfo: (
            ir.get_delay_vibrato_lfo() * pr.get_delay_vibrato_lfo(),
            ir.get_frequency_vibrato_lfo() * pr.get_frequency_vibrato_lfo(),
        ),
        mod_lfo_pitch: 0.01
            * (ir.get_modulation_lfo_to_pitch() + pr.get_modulation_lfo_to_pitch()) as f32,
        vib_lfo_pitch: 0.01
            * (ir.get_vibrato_lfo_to_pitch() + pr.get_vibrato_lfo_to_pitch()) as f32,
        mod_env_pitch: 0.01
            * (ir.get_modulation_envelope_to_pitch() + pr.get_modulation_envelope_to_pitch())
                as f32,
        fc,
        q_db: (ir.get_initial_filter_q() + pr.get_initial_filter_q()).clamp(0.0, 96.0),
        mod_lfo_fc,
        mod_env_fc,
        mod_lfo_vol: ir.get_modulation_lfo_to_volume() + pr.get_modulation_lfo_to_volume(),
        menv: ZoneEnv {
            delay: ir.get_delay_modulation_envelope() * pr.get_delay_modulation_envelope(),
            attack: ir.get_attack_modulation_envelope() * pr.get_attack_modulation_envelope(),
            hold: ir.get_hold_modulation_envelope() * pr.get_hold_modulation_envelope(),
            decay: ir.get_decay_modulation_envelope() * pr.get_decay_modulation_envelope(),
            sustain: (1.0 - sustain / 100.0).clamp(0.0, 1.0),
            release: ir.get_release_modulation_envelope() * pr.get_release_modulation_envelope(),
            key_to_hold: ir.get_key_number_to_modulation_envelope_hold()
                + pr.get_key_number_to_modulation_envelope_hold(),
            key_to_decay: ir.get_key_number_to_modulation_envelope_decay()
                + pr.get_key_number_to_modulation_envelope_decay(),
        },
        filtered: false,
    };
    bm.filtered = bm.is_filtered();
    bm
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Read `path`, or hand back the copy already in memory.
///
/// Keyed by the canonical path *and* the file's modification time, so saving
/// a new version of a bank in an editor and reloading it gets the new one
/// rather than the copy every other instance is still holding.
pub fn load(path: &Path) -> Result<Arc<Bank>, String> {
    type Cache = Mutex<Vec<((PathBuf, Option<SystemTime>), Weak<Bank>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let key = (
        path.clone(),
        std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
    );
    let cache = CACHE.get_or_init(Default::default);
    {
        let mut held = cache.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|(_, w)| w.strong_count() > 0);
        if let Some(bank) = held
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, w)| w.upgrade())
        {
            return Ok(bank);
        }
    }
    let bank = Arc::new(Bank::read(&path)?);
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((key, Arc::downgrade(&bank)));
    Ok(bank)
}

// ---------------------------------------------------------------------------
// Envelopes
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Stage {
    Idle,
    Delay,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
}

/// A DAHDSR envelope, advanced a sample at a time.
///
/// Attack is a straight line. Decay and release are exponential, in one of
/// two shapes: the SF2 shape *multiplies* down at a constant number of dB per
/// second until it reaches the sustain level, and the analog shape
/// *approaches* the sustain level the way a capacitor charges. Release is the
/// same in both: down 80 dB, to silence, in the release time.
#[derive(Clone, Copy, Debug)]
struct Env {
    stage: Stage,
    level: f32,
    /// Samples left in the delay or hold stage.
    count: u32,
    attack: f32,
    hold: u32,
    decay: f32,
    sustain: f32,
    release: f32,
    analog: bool,
    /// What it falls to in one sample, two and so on up to eight, in the stage
    /// it is in or comes to next: see [`Env::falls`].
    fall: [f32; 8],
}

impl Env {
    const IDLE: Env = Env {
        stage: Stage::Idle,
        level: 0.0,
        count: 0,
        attack: 1.0,
        hold: 0,
        decay: 0.0,
        sustain: 0.0,
        release: 0.0,
        analog: true,
        fall: [0.0; 8],
    };

    /// Begin a note. Times in seconds; `sustain` 0..1.
    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        sr: f32,
        delay: f32,
        attack: f32,
        hold: f32,
        decay: f32,
        sustain: f32,
        release: f32,
        analog: bool,
    ) {
        self.attack = 1.0 / (attack.max(1e-4) * sr);
        self.hold = (hold.max(0.0) * sr) as u32;
        // The analog decay reaches 99% of the way to sustain in `decay`
        // seconds; the SF2 one falls 80 dB in that time, as rustysynth's does.
        let k = if analog { -4.6 } else { LN_SILENCE };
        self.decay = (k / (decay.max(1e-4) * sr)).exp();
        self.sustain = sustain.clamp(0.0, 1.0);
        self.release = (LN_SILENCE / (release.max(1e-4) * sr)).exp();
        self.analog = analog;
        self.count = (delay.max(0.0) * sr) as u32;
        self.stage = Stage::Delay;
        self.level = 0.0;
        self.falls(self.decay);
    }

    /// From now on it falls `by` that much a sample.
    fn falls(&mut self, by: f32) {
        let mut all = by;
        for fall in &mut self.fall {
            *fall = all;
            all *= by;
        }
    }

    /// Where it is over the next samples, as many as `out` has: at most
    /// [`CTRL`]. Nothing here waits for the sample before, but for the few in
    /// which one stage becomes another.
    #[inline(always)]
    fn along(&mut self, out: &mut [f32]) {
        debug_assert!(out.len() <= CTRL as usize);
        let Some(last) = self.ahead(out.len()) else {
            out.iter_mut().for_each(|out| *out = self.next());
            return;
        };
        match self.stage {
            Stage::Attack => {
                for (out, k) in out.iter_mut().zip(1u8..) {
                    *out = self.level + self.attack * f32::from(k);
                }
            }
            Stage::Decay | Stage::Release => {
                let to = self.falls_to();
                let mut high = self.level - to;
                for out in out.chunks_mut(8) {
                    for (out, fall) in out.iter_mut().zip(&self.fall) {
                        *out = to + high * fall;
                    }
                    high *= self.fall[7];
                }
            }
            _ => out.fill(last),
        }
        self.count = self.count.saturating_sub(out.len() as u32);
        self.level = last;
    }

    /// The same, for one that is only looked at now and then.
    #[inline(always)]
    fn skip(&mut self, n: usize) {
        match self.ahead(n) {
            Some(last) => {
                self.count = self.count.saturating_sub(n as u32);
                self.level = last;
            }
            None => (0..n).for_each(|_| _ = self.next()),
        }
    }

    /// Where it falls towards: the decay of a capacitor to where it rests, and
    /// anything else to nothing.
    #[inline(always)]
    fn falls_to(&self) -> f32 {
        match self.stage == Stage::Decay && self.analog {
            true => self.sustain,
            false => 0.0,
        }
    }

    /// Where it is `n` samples on, at most [`CTRL`], if it is still in the stage
    /// it is in now.
    #[inline(always)]
    fn ahead(&self, n: usize) -> Option<f32> {
        if n == 0 {
            return Some(self.level);
        }
        let there = match self.stage {
            Stage::Idle => return Some(0.0),
            Stage::Sustain => return (self.sustain >= SILENCE).then_some(self.sustain),
            Stage::Delay | Stage::Hold => {
                return (self.count as usize >= n).then_some(self.level);
            }
            Stage::Attack => {
                let level = self.level + self.attack * n as f32;
                return (level < 1.0).then_some(level);
            }
            Stage::Decay | Stage::Release => {
                let to = self.falls_to();
                let (eights, last) = ((n - 1) / 8, (n - 1) % 8);
                let high = (self.level - to) * [1.0, self.fall[7]][eights];
                to + high * self.fall[last]
            }
        };
        let over = match self.stage {
            Stage::Decay if self.analog => there - self.sustain < SILENCE,
            Stage::Decay => there <= self.sustain,
            _ => false,
        };
        (!over && there >= SILENCE).then_some(there)
    }

    fn next(&mut self) -> f32 {
        match self.stage {
            Stage::Idle => self.level = 0.0,
            Stage::Delay => {
                if self.count == 0 {
                    self.stage = Stage::Attack;
                } else {
                    self.count -= 1;
                }
            }
            Stage::Attack => {
                self.level += self.attack;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Hold;
                    self.count = self.hold;
                }
            }
            Stage::Hold => {
                if self.count == 0 {
                    self.stage = Stage::Decay;
                } else {
                    self.count -= 1;
                }
            }
            Stage::Decay => {
                if self.analog {
                    self.level = self.sustain + (self.level - self.sustain) * self.decay;
                    if self.level - self.sustain < SILENCE {
                        self.level = self.sustain;
                        self.stage = Stage::Sustain;
                    }
                } else {
                    self.level *= self.decay;
                    if self.level <= self.sustain {
                        self.level = self.sustain;
                        self.stage = Stage::Sustain;
                    }
                }
                // Decayed to nothing: a sound with no sustain is over.
                if self.level < SILENCE {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
            Stage::Sustain => {
                self.level = self.sustain;
                if self.level < SILENCE {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
            Stage::Release => {
                self.level *= self.release;
                if self.level < SILENCE {
                    self.level = 0.0;
                    self.stage = Stage::Idle;
                }
            }
        }
        self.level
    }

    /// Key up: fall from wherever it is now.
    fn release(&mut self) {
        if self.stage != Stage::Idle {
            self.stage = Stage::Release;
            self.falls(self.release);
        }
    }

    /// Get out of the way of another note: a 5 ms release.
    fn cut(&mut self, sr: f32) {
        self.release = (LN_SILENCE / (0.005 * sr)).exp();
        self.release();
    }

    fn done(&self) -> bool {
        self.stage == Stage::Idle
    }
}

// ---------------------------------------------------------------------------
// Filter: Andrew Simper's trapezoidal state-variable filter
// ---------------------------------------------------------------------------

/// One 12 dB/oct stage. Stable under fast modulation — the reason for it over
/// a biquad, whose coefficients would be recomputed per voice per control tick.
#[derive(Clone, Copy, Default, Debug)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

/// What one [`Svf`] stage multiplies by.
#[derive(Clone, Copy, Default, Debug)]
struct SvfCoef {
    k: f32,
    /// What is left of the first state after a sample.
    stays: f32,
    /// How much of what is left between the input and the second state gets
    /// into the first, and into the second.
    first: f32,
    second: f32,
}

impl SvfCoef {
    const NONE: SvfCoef = SvfCoef {
        k: 1.0,
        stays: -1.0,
        first: 0.0,
        second: 0.0,
    };

    fn new(g: f32, q: f32) -> Self {
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        Self {
            k,
            stays: 2.0 * a1 - 1.0,
            first: 2.0 * g * a1,
            second: 2.0 * g * (g * a1),
        }
    }
}

impl Svf {
    /// Filter `x` in place: what `pick` makes of the input, the band and the low.
    /// Written so that a sample waits as little as it can for the one before.
    #[inline(always)]
    fn run(&mut self, c: &SvfCoef, x: &mut [f32], pick: impl Fn(f32, f32, f32) -> f32) {
        let (mut one, mut two) = (self.ic1, self.ic2);
        for x in x {
            let first = (c.stays * one + c.first * *x) - c.first * two;
            let second = two + ((c.first * one + c.second * *x) - c.second * two);
            let (band, low) = (0.5 * (one + first), 0.5 * (two + second));
            (one, two) = (first, second);
            *x = pick(*x, band, low);
        }
        (self.ic1, self.ic2) = (one, two);
    }

    #[inline(always)]
    fn low(&mut self, c: &SvfCoef, x: &mut [f32]) {
        self.run(c, x, |_, _, low| low);
    }

    #[inline(always)]
    fn high(&mut self, c: &SvfCoef, x: &mut [f32]) {
        self.run(c, x, |x, band, low| x - c.k * band - low);
    }

    /// Scaled so that the peak is unity whatever the Q.
    #[inline(always)]
    fn band(&mut self, c: &SvfCoef, x: &mut [f32]) {
        self.run(c, x, |_, band, _| c.k * band);
    }

    /// Too small to hear, and slow to work with: a filter that rings on in
    /// silence must not cost a hundred times what it should.
    #[inline(always)]
    fn flush(&mut self) {
        for x in [&mut self.ic1, &mut self.ic2] {
            if x.abs() < 1e-15 {
                *x = 0.0;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FilterMode {
    Off,
    Lp12,
    Lp24,
    Hp12,
    Hp24,
    Bp,
}

impl FilterMode {
    fn from(v: f32) -> Self {
        match v.round() as i32 {
            1 => FilterMode::Lp12,
            2 => FilterMode::Lp24,
            3 => FilterMode::Hp12,
            4 => FilterMode::Hp24,
            5 => FilterMode::Bp,
            _ => FilterMode::Off,
        }
    }
    fn index(self) -> f32 {
        match self {
            FilterMode::Off => 0.0,
            FilterMode::Lp12 => 1.0,
            FilterMode::Lp24 => 2.0,
            FilterMode::Hp12 => 3.0,
            FilterMode::Hp24 => 4.0,
            FilterMode::Bp => 5.0,
        }
    }
    fn two_stage(self) -> bool {
        matches!(self, FilterMode::Lp24 | FilterMode::Hp24)
    }
}

/// Resonance 0..1 as a Q: 0.707 (no peak) to about 21.
fn resonance_q(res: f32) -> f32 {
    0.707 * 30f32.powf(res.clamp(0.0, 1.0))
}

// ---------------------------------------------------------------------------
// LFOs
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
struct LfoSettings {
    shape: u32,
    rate: f32,
    delay: f32,
    retrigger: bool,
}

/// One cycle of `shape` at `phase` in 0..1, bipolar. `held` is the
/// sample-and-hold's current value.
fn lfo_shape(shape: u32, phase: f32, held: f32) -> f32 {
    match shape {
        1 => 1.0 - 4.0 * (phase - 0.5).abs(),
        2 => 2.0 * phase - 1.0,
        3 => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        4 => held,
        _ => (phase * TAU).sin(),
    }
}

/// A fixed bipolar value for a whole number — the free-running
/// sample-and-hold's level for cycle `n`, identical in every voice.
fn hash_bipolar(n: u64, salt: u64) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ salt;
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// xorshift32, for the per-note random source and per-voice S&H.
fn rand_bipolar(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    (x >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

// ---------------------------------------------------------------------------
// Voices
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Voice {
    active: bool,
    /// The incoming note number — what a note-off names.
    note: u8,
    /// The key that chose the zone: `note` plus the transpose.
    key: u8,
    /// Every layer one note-on started shares a group; mono voicing moves a
    /// whole group at once.
    group: u32,
    /// The physical key is down (rather than only the sustain pedal).
    held: bool,
    released: bool,
    zone: Zone,
    looping: bool,
    pos: u32,
    /// How far past that, in 2³²ths.
    frac: u32,
    /// How often it has gone round its loop.
    turns: u32,
    /// The pitch now and where it is gliding to, as fractional keys.
    pitch: f32,
    target: f32,
    /// Keys per sample.
    glide: f32,
    velocity: f32,
    /// Zone gain × velocity curve.
    gain: f32,
    random: f32,
    amp: Env,
    fenv: Env,
    menv: Env,
    lfo_phase: [f32; 2],
    lfo_held: [f32; 2],
    /// Samples since the note began, for the LFO fade-in.
    age: u32,
    filt: [Svf; 2],
    coef: [SvfCoef; 2],
    /// The bank's own: its modulation and vibrato LFOs' phases (they run from
    /// the end of their delay, so a phase rather than a clock), its
    /// modulation envelope, and its filter.
    bank_lfo: [f32; 2],
    bank_menv: Env,
    bank_filt: Svf,
    bank_coef: SvfCoef,
    /// Samples until the next control tick.
    tick: u32,
    /// The amp envelope from the last tick to the next.
    loud: [f32; CTRL as usize],
    /// It as it was so many samples after the last tick, should it be sent another
    /// way before the next.
    before: (Env, u32),
    /// How far the other three envelopes have been worked out since the last tick:
    /// they are only looked at then.
    others: u32,
    /// The playback increment, in samples of the source per sample out.
    inc: f32,
    /// What it is read with at that speed, and how carefully that is.
    kernel: Option<&'static Kernel>,
    care: Care,
    /// What the last pitch, filters and gain were worked out from: most notes
    /// stay where they are for most of the time.
    semis: f32,
    bank_from: f32,
    filter_from: (FilterMode, [f32; 3]),
    bank_q: f32,
    db: (f32, f32),
    /// Left/right gain at the last tick, and how much a sample it goes on by.
    gain_now: [f32; 2],
    gain_by: [f32; 2],
    fresh: bool,
    /// This note's own bend, in semitones, and its own modulation — added to
    /// the channel's bend and wheel. See [`NoteEvent::Expression`].
    tune: f32,
    wheel: f32,
    /// How hard its own key is pressed, `[0, 1]`.
    pressure: f32,
}

impl Voice {
    const IDLE: Voice = Voice {
        active: false,
        note: 0,
        key: 0,
        group: 0,
        held: false,
        released: false,
        zone: Zone {
            key_lo: 0,
            key_hi: 0,
            vel_lo: 0,
            vel_hi: 0,
            start: 0,
            end: 0,
            loop_start: 0,
            loop_end: 0,
            looping: Looping::No,
            root: 60.0,
            tune: 0.0,
            scale: 1.0,
            rate: 44_100.0,
            gain: 0.0,
            pan: 0.0,
            env: ZoneEnv::NONE,
            bm: BankMod::NONE,
            exclusive: 0,
            sample: 0,
            mods: 0,
            skip: 0,
        },
        looping: false,
        pos: 0,
        frac: 0,
        turns: 0,
        pitch: 60.0,
        target: 60.0,
        glide: 0.0,
        velocity: 0.0,
        gain: 0.0,
        random: 0.0,
        amp: Env::IDLE,
        fenv: Env::IDLE,
        menv: Env::IDLE,
        lfo_phase: [0.0; 2],
        lfo_held: [0.0; 2],
        age: 0,
        filt: [Svf { ic1: 0.0, ic2: 0.0 }; 2],
        coef: [SvfCoef::NONE; 2],
        bank_lfo: [0.0; 2],
        bank_menv: Env::IDLE,
        bank_filt: Svf { ic1: 0.0, ic2: 0.0 },
        bank_coef: SvfCoef::NONE,
        tick: 0,
        loud: [0.0; CTRL as usize],
        before: (Env::IDLE, 0),
        others: CTRL,
        inc: 0.0,
        kernel: None,
        care: Care::Best,
        semis: f32::NAN,
        bank_from: f32::NAN,
        filter_from: (FilterMode::Off, [f32::NAN; 3]),
        bank_q: 0.0,
        db: (0.0, 1.0),
        gain_now: [0.0; 2],
        gain_by: [0.0; 2],
        fresh: true,
        tune: 0.0,
        wheel: 0.0,
        pressure: 0.0,
    };

    fn release(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        self.catch_up();
        self.fenv.release();
        self.menv.release();
        self.bank_menv.release();
        self.reshape(Env::release);
        if self.zone.looping == Looping::UntilRelease {
            self.looping = false;
        }
    }

    /// Fade out fast and stop answering to its note: stolen, choked, or
    /// replaced by the next note of a mono line.
    fn cut(&mut self, sr: f32) {
        self.released = true;
        self.held = false;
        self.note = u8::MAX;
        self.group = 0;
        self.reshape(|amp| amp.cut(sr));
    }

    /// Bring the envelopes that are only looked at once a tick to where the note is.
    #[inline(always)]
    fn catch_up(&mut self) {
        let n = CTRL - self.tick - self.others;
        self.others += n;
        for env in [&mut self.fenv, &mut self.menv, &mut self.bank_menv] {
            env.skip(n as usize);
        }
    }

    /// Send the amp envelope another way from here on: up to the next tick it is
    /// worked out already.
    fn reshape(&mut self, change: impl FnOnce(&mut Env)) {
        let done = CTRL - self.tick;
        if self.tick > 0 {
            let (amp, at) = self.before;
            self.amp = amp;
            self.amp.skip((done - at) as usize);
        }
        change(&mut self.amp);
        self.before = (self.amp, done);
        self.amp.along(&mut self.loud[done as usize..]);
    }

    /// Glide (or jump) to `key`.
    fn retarget(&mut self, note: u8, key: u8, glide_samples: Option<f32>) {
        self.note = note;
        self.key = key;
        self.target = key as f32;
        match glide_samples {
            Some(n) => self.glide = (self.target - self.pitch).abs() / n.max(1.0),
            None => self.pitch = self.target,
        }
    }

    /// The next `n` samples of the source, or as many as can be read at once,
    /// which it gives: `n` is no more than the [`CTRL`] from one look at what
    /// moves to the next. `near` is room to lay the source out in.
    fn read(
        &self,
        wave: &[i16],
        path: Sums,
        n: usize,
        near: &mut [f32; STRETCH],
        out: &mut [[f32; SPAN]; 2],
    ) -> usize {
        let step = self.step();
        let kernel = self
            .kernel
            .unwrap_or_else(|| kernel_for(self.care, self.inc));
        let half = kernel.taps() / 2;
        let room = ((STRETCH - 2 * half) as u64) << 32;
        let n = n.min((room / step.max(1)).max(1) as usize);

        let far = (u64::from(self.frac) + step * (n as u64 - 1)) >> 32;
        let long = half + far as usize + half;
        let (pos, back) = (i64::from(self.pos), half as i64 - 1);
        let first = pos - back;
        let z = &self.zone;
        let from = i64::from(z.loop_start);
        let low = i64::from(if self.turns > 0 {
            z.loop_start
        } else {
            z.start
        });
        let high = i64::from(if self.looping {
            z.loop_end.min(z.end)
        } else {
            z.end
        });
        let near = &mut near[..long];
        if first >= low && first + long as i64 <= high {
            // Nearly always: all of it in one piece.
            let from = &wave[first as usize..][..long];
            near.iter_mut()
                .zip(from)
                .for_each(|(to, x)| *to = heard(*x));
        } else {
            let (before, after) = near.split_at_mut(back as usize);
            // What was played before the loop's beginning came round again was
            // the end of it, as often as it has, and before that the sound's own
            // beginning.
            let others = match self.turns {
                0 => 0,
                _ => (from - first).clamp(0, back),
            };
            let (earlier, last) = before.split_at_mut(others as usize);
            let round = i64::from(self.turns) * z.round();
            z.unroll(wave, first + round, true, earlier);
            z.unroll(wave, first + others, false, last);
            z.unroll(wave, pos, self.looping, after);
        }

        // As it was recorded, on its samples: nothing to work out.
        if step == 1 << 32 && self.frac == 0 {
            out[0][..n].copy_from_slice(&near[back as usize..][..n]);
            return n;
        }
        let mut places = [0i64; SPAN];
        for (k, p) in places[..n].iter_mut().enumerate() {
            *p = (back << 32) + (u64::from(self.frac) + step * k as u64) as i64;
        }
        read_at(kernel, Sound::one(near), &places[..n], out, path);
        n
    }

    /// How far on each sample is, in 2³²ths of one of the source's.
    #[inline]
    fn step(&self) -> u64 {
        (f64::from(self.inc) * 4_294_967_296.0) as u64
    }

    /// Move `n` samples along the sample.
    #[inline(always)]
    fn advance(&mut self, step: u64, n: usize) {
        let on = u64::from(self.frac) + step * n as u64;
        self.frac = on as u32;
        self.pos = self.pos.saturating_add((on >> 32) as u32);
        let z = &self.zone;
        if self.looping && self.pos >= z.loop_end {
            let (past, round) = (self.pos - z.loop_end, z.loop_end - z.loop_start);
            self.pos = z.loop_start + past % round;
            self.turns = self.turns.saturating_add(1 + past / round);
        }
    }

    /// How many of the next `n` samples there are until it has run off the end.
    #[inline(always)]
    fn left(&self, step: u64, n: usize) -> usize {
        let on = u64::from(self.frac) + step * n as u64;
        if self.looping || u64::from(self.pos) + (on >> 32) < u64::from(self.zone.end) {
            return n;
        }
        let left = u64::from(self.zone.end.saturating_sub(self.pos)) << 32;
        let left = left.saturating_sub(self.frac.into()).div_ceil(step.max(1));
        (left.max(1) as usize).min(n)
    }
}

/// What a sample is read with at `inc` of its own to one of ours.
fn kernel_for(care: Care, inc: f32) -> &'static Kernel {
    care.kernel(f64::from(inc).min(FASTEST))
}

/// Everything a control tick reads that is the same for every voice.
struct Ctl<'a> {
    sr: f32,
    p: &'a Params,
    /// Semitones of bend now.
    bend: f32,
    wheel: f32,
    pressure: f32,
    /// The free-running LFOs, in cycles, at the start of the chunk.
    clock: [f64; 2],
    path: Sums,
    /// Whether the matrix moves anything, and whether with that LFO.
    moves: bool,
    lfos: [bool; 2],
}

impl Voice {
    /// The control tick: glide, LFOs, the matrix, and from those the pitch,
    /// the filter coefficients and the gain. `at` is the tick's offset into
    /// the current chunk, for the free-running LFOs.
    #[inline(always)]
    fn control(&mut self, c: &Ctl, at: usize) {
        self.catch_up();
        self.others = 0;
        self.before = (self.amp, 0);
        self.amp.along(&mut self.loud);
        self.filt.iter_mut().for_each(Svf::flush);
        self.bank_filt.flush();

        let p = c.p;
        let sr = c.sr;
        let n = CTRL as f32;

        if self.pitch != self.target {
            let step = self.glide * n;
            if (self.target - self.pitch).abs() <= step || self.glide <= 0.0 {
                self.pitch = self.target;
            } else if self.target > self.pitch {
                self.pitch += step;
            } else {
                self.pitch -= step;
            }
        }

        // --- the LFOs, raw ---
        let mut lfo = [0.0f32; 2];
        for (k, out) in lfo.iter_mut().enumerate() {
            let s = &p.lfo[k];
            let value = if s.retrigger {
                let ph = self.lfo_phase[k] + s.rate * n / sr;
                if ph >= 1.0 {
                    // A new cycle: the sample-and-hold takes a new value.
                    self.lfo_held[k] =
                        hash_bipolar(self.age as u64 ^ (self.group as u64) << 20, k as u64 + 1);
                }
                self.lfo_phase[k] = ph.fract();
                match c.lfos[k] {
                    true => lfo_shape(s.shape, self.lfo_phase[k], self.lfo_held[k]),
                    false => 0.0,
                }
            } else if !c.lfos[k] {
                0.0
            } else {
                let cycles = c.clock[k] + at as f64 * s.rate as f64 / sr as f64;
                let held = hash_bipolar(cycles.floor() as u64, k as u64 + 1);
                lfo_shape(s.shape, cycles.fract() as f32, held)
            };
            let fade = if s.delay > 0.0 {
                (self.age as f32 / (s.delay * sr)).min(1.0)
            } else {
                1.0
            };
            *out = value * fade;
        }
        self.age = self.age.saturating_add(CTRL);

        // --- the matrix ---
        // The note's own modulation is more wheel, for this voice alone.
        let wheel = (c.wheel + self.wheel).min(1.0);
        let pressure = c.pressure.max(self.pressure);
        let mut sum = [0.0f32; dest::COUNT];
        if c.moves {
            let mut source = [0.0f32; src::COUNT];
            source[src::MOD_ENV] = self.menv.level;
            source[src::LFO1] = lfo[0];
            source[src::LFO2] = lfo[1];
            source[src::VELOCITY] = self.velocity;
            source[src::WHEEL] = wheel;
            source[src::PRESSURE] = pressure;
            source[src::KEY] = (self.pitch - 60.0) / 60.0;
            source[src::RANDOM] = self.random;

            // An LFO's depth first: a slot aimed at it makes that LFO silent
            // unless the slot opens it, so "mod wheel → LFO 1 depth" is a vibrato
            // that only the wheel brings in.
            let mut depth = [0.0f32; 2];
            let mut gated = [false; 2];
            for slot in &p.slots {
                let k = match slot.dest {
                    dest::LFO1_DEPTH => 0,
                    dest::LFO2_DEPTH => 1,
                    _ => continue,
                };
                if slot.amount != 0.0 {
                    gated[k] = true;
                    depth[k] += source[slot.source] * curve(slot.amount);
                }
            }
            for k in 0..2 {
                if gated[k] {
                    source[src::LFO1 + k] *= depth[k].clamp(0.0, 1.0);
                }
            }
            for slot in &p.slots {
                if slot.dest != dest::OFF && slot.amount != 0.0 {
                    sum[slot.dest] +=
                        source[slot.source] * curve(slot.amount) * DEST_SCALE[slot.dest];
                }
            }
        }

        // --- the bank's own, if it is playing ---
        let (bank_semis, bank_db) = if p.bank_mod {
            let bm = self.zone.bm;
            let age = (self.age - CTRL) as f32 / sr;
            let mut tri = [0.0f32; 2];
            for (k, (delay, rate)) in [bm.mod_lfo, bm.vib_lfo].into_iter().enumerate() {
                if age >= delay {
                    self.bank_lfo[k] = (self.bank_lfo[k] + rate * n / sr).fract();
                    // SF2's LFOs are triangles that start at zero, rising.
                    tri[k] = 1.0 - 4.0 * ((self.bank_lfo[k] + 0.25).fract() - 0.5).abs();
                }
            }
            // The default modulators SF2 asks every player to apply: the mod
            // wheel and channel pressure each deepen the vibrato by up to 50
            // cents.
            let vib = bm.vib_lfo_pitch + 0.5 * wheel + 0.5 * pressure;
            let env = self.bank_menv.level;
            if bm.filtered {
                let cents = bm.fc + tri[0] * bm.mod_lfo_fc + env * bm.mod_env_fc;
                if self.bank_from.is_nan() {
                    // The resonance as a peak height, with the correction
                    // rustysynth uses to make the peak land where the file says.
                    let res = db_to_gain(bm.q_db);
                    self.bank_q = (res - 0.293 / (1.0 + 6.0 * (res - 1.0))).max(0.5);
                }
                if cents != self.bank_from {
                    self.bank_from = cents;
                    let fc = (8.176 * exp2(cents / 1200.0)).clamp(20.0, sr * 0.45);
                    self.bank_coef = SvfCoef::new(tan(PI * fc / sr), self.bank_q);
                }
            }
            (
                tri[0] * bm.mod_lfo_pitch + tri[1] * vib + env * bm.mod_env_pitch,
                tri[0] * bm.mod_lfo_vol,
            )
        } else {
            (0.0, 0.0)
        };

        // --- pitch ---
        let z = &self.zone;
        let shift = if p.pitch_transpose {
            p.transpose as f32
        } else {
            0.0
        };
        let semis = z.scale * (self.pitch - z.root)
            + z.tune
            + shift
            + p.tune / 100.0
            + c.bend
            + self.tune
            + bank_semis
            + sum[dest::PITCH];
        if semis != self.semis || self.care != p.care {
            self.semis = semis;
            self.inc = (semis / 12.0).exp2() * z.rate / sr;
            self.care = p.care;
            self.kernel = Some(kernel_for(p.care, self.inc));
        }

        // --- filter ---
        if p.filter != FilterMode::Off {
            let oct = p.filter_env * self.fenv.level
                + p.keytrack * (self.pitch - 60.0) / 12.0
                + p.filter_vel * self.velocity
                + sum[dest::CUTOFF];
            let from = (
                p.filter,
                [p.cutoff, oct, p.resonance + sum[dest::RESONANCE]],
            );
            if from != self.filter_from {
                self.filter_from = from;
                let [cutoff, oct, resonance] = from.1;
                let g = tan(PI * (cutoff * exp2(oct)).clamp(20.0, sr * 0.49) / sr);
                let q = resonance_q(resonance);
                // A fourth-order Butterworth's two sections, with the resonance
                // on the second.
                self.coef = match p.filter.two_stage() {
                    true => [
                        SvfCoef::new(g, 0.541),
                        SvfCoef::new(g, (q * 1.848).min(40.0)),
                    ],
                    false => [SvfCoef::new(g, q); 2],
                };
            }
        }

        // --- gain and pan ---
        let db = sum[dest::VOLUME] + bank_db;
        if db != self.db.0 {
            self.db = (db, db_to_gain(db));
        }
        let gain = self.gain * p.volume * self.db.1;
        let pan = (z.pan + sum[dest::PAN]).clamp(-1.0, 1.0);
        // A balance law: centred is full level on both sides, so a mono zone
        // is as loud as the file meant, and a stereo pair panned hard apart
        // puts each half on its own side at full level.
        let to = [gain * (1.0 - pan).min(1.0), gain * (1.0 + pan).min(1.0)];
        for ((now, by), to) in self.gain_now.iter_mut().zip(&mut self.gain_by).zip(to) {
            // It has got where it was going, and goes on from there.
            *now = if self.fresh { to } else { *now + *by * n };
            *by = (to - *now) / n;
        }
        self.fresh = false;
    }

    /// Render into `l`/`r` (adding), until the chunk ends or the voice does.
    fn render(&mut self, c: &Ctl, wave: &[i16], l: &mut [f32], r: &mut [f32]) {
        let voice = self;
        on_path!(
            c.path,
            play(voice: &mut Voice, c: &Ctl, wave: &[i16], l: &mut [f32], r: &mut [f32])
        );
    }
}

/// [`Voice::render`], with whatever this machine has for it: from tick to tick, or
/// as much of that as there is, one thing after the other over all of its samples.
/// Whatever is worked out in one go for several of them counts from the last tick,
/// so that it is the same to the last bit wherever a block is cut.
#[inline(always)]
fn play<E: Eight>(voice: &mut Voice, c: &Ctl, wave: &[i16], l: &mut [f32], r: &mut [f32]) {
    let mode = c.p.filter;
    let bank_filter = c.p.bank_mod && voice.zone.bm.filtered;
    let mut source = [[0.0; SPAN]; 2];
    let mut near = [0.0; STRETCH];
    let mut done = 0;
    while done < l.len() {
        if voice.tick == 0 {
            if voice.amp.done() {
                voice.active = false;
                return;
            }
            voice.control(c, done);
            voice.tick = CTRL;
        }
        let step = voice.step();
        let most = (voice.tick as usize).min(l.len() - done);
        let n = voice.read(wave, c.path, most, &mut near, &mut source);
        let there = voice.left(step, n);
        let x = &mut source[0][..there];
        if bank_filter {
            voice.bank_filt.low(&voice.bank_coef, x);
        }
        let ([first, second], [a, b]) = (&mut voice.filt, &voice.coef);
        match mode {
            FilterMode::Off => {}
            FilterMode::Lp12 => first.low(a, x),
            FilterMode::Hp12 => first.high(a, x),
            FilterMode::Bp => first.band(a, x),
            FilterMode::Lp24 => {
                first.low(a, x);
                second.low(b, x);
            }
            FilterMode::Hp24 => {
                first.high(a, x);
                second.high(b, x);
            }
        }
        let at = (CTRL - voice.tick) as usize;
        let loud = &voice.loud[at..][..there];
        for (c, out) in [&mut *l, &mut *r].into_iter().enumerate() {
            let (now, by) = (voice.gain_now[c], voice.gain_by[c]);
            let out = &mut out[done..][..there];
            for (((out, x), loud), k) in out.iter_mut().zip(&*x).zip(loud).zip(&ALONG[at..]) {
                *out += x * loud * (now + by * k);
            }
        }
        if there < n {
            voice.active = false;
            return;
        }
        voice.advance(step, n);
        voice.tick -= n as u32;
        done += n;
        if !voice.looping && voice.pos >= voice.zone.end || voice.tick == 0 && voice.amp.done() {
            voice.active = false;
            return;
        }
    }
}

/// How many samples past a tick each after it is.
const ALONG: [f32; CTRL as usize] = {
    let mut along = [0.0; CTRL as usize];
    let mut k = 0;
    while k < along.len() {
        along[k] = (k + 1) as f32;
        k += 1;
    }
    along
};

// ---------------------------------------------------------------------------
// The player
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
struct Slot {
    source: usize,
    dest: usize,
    amount: f32,
}

impl Slot {
    fn acts(&self) -> bool {
        self.dest != dest::OFF && self.amount != 0.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VoiceMode {
    Poly,
    Mono,
    Legato,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GlideMode {
    Off,
    Always,
    Legato,
}

/// The parameter values, as the voices use them.
#[derive(Clone, Debug)]
struct Params {
    preset: f32,
    volume_db: f32,
    /// `volume_db` as a gain, with the headroom trim.
    volume: f32,
    transpose: i32,
    /// Transpose repitches the zones rather than choosing others.
    pitch_transpose: bool,
    care: Care,
    /// The bank's own LFOs, modulation envelope and filter play.
    bank_mod: bool,
    tune: f32,
    vel_sens: f32,
    voice_mode: VoiceMode,
    glide_mode: GlideMode,
    glide_time: f32,
    bend_range: f32,
    custom_amp: bool,
    amp: [f32; 4],
    filter: FilterMode,
    cutoff: f32,
    resonance: f32,
    filter_env: f32,
    keytrack: f32,
    filter_vel: f32,
    fenv: [f32; 4],
    menv: [f32; 4],
    lfo: [LfoSettings; 2],
    slots: [Slot; param::MOD_SLOTS as usize],
}

impl Default for Params {
    fn default() -> Self {
        Self {
            preset: 0.0,
            volume_db: 0.0,
            volume: HEADROOM,
            transpose: 0,
            pitch_transpose: false,
            care: Care::Best,
            bank_mod: true,
            tune: 0.0,
            vel_sens: 1.0,
            voice_mode: VoiceMode::Poly,
            glide_mode: GlideMode::Off,
            glide_time: 0.1,
            bend_range: 2.0,
            custom_amp: false,
            amp: [0.005, 1.0, 1.0, 0.3],
            filter: FilterMode::Lp12,
            cutoff: 20_000.0,
            resonance: 0.0,
            filter_env: 0.0,
            keytrack: 0.0,
            filter_vel: 0.0,
            fenv: [0.005, 0.5, 0.0, 0.3],
            menv: [0.005, 0.5, 0.0, 0.3],
            lfo: [
                LfoSettings {
                    shape: 0,
                    rate: 5.0,
                    delay: 0.0,
                    retrigger: true,
                },
                LfoSettings {
                    shape: 1,
                    rate: 0.5,
                    delay: 0.0,
                    retrigger: false,
                },
            ],
            // Wired, at zero: the four routings a player reaches for first are
            // already there, waiting for an amount.
            slots: [
                Slot {
                    source: src::LFO1,
                    dest: dest::PITCH,
                    amount: 0.0,
                },
                Slot {
                    source: src::WHEEL,
                    dest: dest::LFO1_DEPTH,
                    amount: 0.0,
                },
                Slot {
                    source: src::MOD_ENV,
                    dest: dest::CUTOFF,
                    amount: 0.0,
                },
                Slot {
                    source: src::LFO2,
                    dest: dest::VOLUME,
                    amount: 0.0,
                },
            ],
        }
    }
}

/// The SoundFont player. Build one with [`SoundFontPlayer::open`] (or
/// [`new`](SoundFontPlayer::new) on a [`Bank`] already loaded).
pub struct SoundFontPlayer {
    bank: Arc<Bank>,
    /// Index into the bank's presets of the one [`Params::preset`] selects.
    preset: usize,
    p: Params,
    sr: f32,
    voices: Vec<Voice>,
    serial: u32,
    rng: u32,
    /// Keys held down, oldest first: where a mono line goes back to when the
    /// top one is lifted. With each key's velocity, for a retrigger.
    stack: [(u8, f32); 128],
    depth: usize,
    /// The group a mono line is sounding, and its note (0 = none).
    line: u32,
    /// The last key played, for glide.
    last: Option<u8>,
    pedal: bool,
    slurs: Slurs,
    bend: f32,
    wheel: f32,
    pressure: f32,
    clock: [f64; 2],
    path: Sums,
}

impl SoundFontPlayer {
    /// Load `path` (through the shared cache) and make a player for it.
    pub fn open(path: &Path) -> Result<Self, String> {
        load(path).map(Self::new)
    }

    pub fn new(bank: Arc<Bank>) -> Self {
        Self {
            bank,
            preset: 0,
            p: Params::default(),
            sr: 48_000.0,
            voices: vec![Voice::IDLE; N_VOICES],
            serial: 0,
            rng: 0x2545_F491,
            stack: [(0, 0.0); 128],
            depth: 0,
            line: 0,
            last: None,
            pedal: false,
            slurs: Slurs::default(),
            bend: 0.0,
            wheel: 0.0,
            pressure: 0.0,
            clock: [0.0; 2],
            path: Sums::best(),
        }
    }

    pub fn bank(&self) -> &Bank {
        &self.bank
    }

    /// The preset that is selected.
    pub fn preset(&self) -> &Preset {
        &self.bank.presets[self.preset]
    }

    /// How many voices are sounding.
    pub fn voices_active(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    fn glide_samples(&self) -> f32 {
        self.p.glide_time.max(0.0) * self.sr
    }

    /// Start every layer of `key` that answers to `velocity`, as one group.
    /// `from` is the pitch to glide in from, if any.
    fn start(&mut self, note: u8, key: u8, velocity: f32, from: Option<f32>) -> u32 {
        self.serial = self.serial.wrapping_add(1).max(1);
        let group = self.serial;
        let vel127 = (velocity * 127.0).round().clamp(1.0, 127.0) as u8;
        let sr = self.sr;
        let glide = self.glide_samples();
        let p = &self.p;
        let random = rand_bipolar(&mut self.rng);
        let preset = &self.bank.presets[self.preset];
        for zone in preset.zones.iter().filter(|z| z.contains(key, vel127)) {
            if zone.exclusive != 0 {
                for v in self.voices.iter_mut() {
                    if v.active && v.zone.exclusive == zone.exclusive && v.group != group {
                        v.cut(sr);
                    }
                }
            }
            let mods = &self.bank.mods[zone.mods];
            let (zone, own_curve) = zone.struck(mods, key, vel127, p.vel_sens);
            let slot = allocate(&self.voices);
            let v = &mut self.voices[slot];
            *v = Voice::IDLE;
            v.active = true;
            v.note = note;
            v.key = key;
            v.group = group;
            v.held = true;
            v.zone = zone;
            v.looping = zone.looping != Looping::No;
            v.pos = zone.start.saturating_add(zone.skip).min(zone.end - 1);
            v.target = key as f32;
            v.pitch = from.unwrap_or(v.target);
            v.glide = if from.is_some() {
                (v.target - v.pitch).abs() / glide.max(1.0)
            } else {
                0.0
            };
            v.velocity = velocity;
            v.gain = match own_curve {
                true => zone.gain,
                false => zone.gain * velocity.max(1e-3).powf(2.0 * p.vel_sens),
            };
            v.random = random;
            if p.custom_amp {
                let [a, d, s, r] = p.amp;
                v.amp.start(sr, 0.0, a, 0.0, d, s, r, true);
            } else {
                let e = &zone.env;
                let keyed = |cents: i32| (cents as f32 * (60.0 - key as f32) / 1200.0).exp2();
                v.amp.start(
                    sr,
                    e.delay,
                    e.attack,
                    e.hold * keyed(e.key_to_hold),
                    e.decay * keyed(e.key_to_decay),
                    e.sustain,
                    e.release,
                    false,
                );
            }
            let [a, d, s, r] = p.fenv;
            v.fenv.start(sr, 0.0, a, 0.0, d, s, r, true);
            let [a, d, s, r] = p.menv;
            v.menv.start(sr, 0.0, a, 0.0, d, s, r, true);
            let e = &zone.bm.menv;
            let keyed = |cents: i32| (cents as f32 * (60.0 - key as f32) / 1200.0).exp2();
            v.bank_menv.start(
                sr,
                e.delay,
                e.attack,
                e.hold * keyed(e.key_to_hold),
                e.decay * keyed(e.key_to_decay),
                e.sustain,
                e.release,
                true,
            );
            for held in &mut v.lfo_held {
                *held = rand_bipolar(&mut self.rng);
            }
        }
        group
    }

    fn note_on(&mut self, note: u8, velocity: f32) {
        // Remapping chooses the zones of another key; a pitch shift plays this
        // key's zones and moves them at the control tick.
        let key = if self.p.pitch_transpose {
            note as i32
        } else {
            note as i32 + self.p.transpose
        };
        if !(0..=127).contains(&key) {
            return;
        }
        let key = key as u8;
        let others_held = self.depth > 0;
        let glide = match self.p.glide_mode {
            GlideMode::Off => false,
            GlideMode::Always => true,
            GlideMode::Legato => others_held,
        };
        // Poly glide comes in from the last key played; a mono line glides
        // from wherever its pitch actually is, which mid-glide is neither key.
        let line_pitch = self
            .voices
            .iter()
            .find(|v| v.active && v.group == self.line && self.line != 0)
            .map(|v| v.pitch);
        self.push(note, velocity);
        match self.p.voice_mode {
            VoiceMode::Poly => {
                let from = glide.then_some(self.last).flatten().map(|k| k as f32);
                self.start(note, key, velocity, from);
            }
            VoiceMode::Legato if others_held && line_pitch.is_some() => {
                let samples = (self.p.glide_mode != GlideMode::Off).then(|| self.glide_samples());
                let line = self.line;
                for v in self
                    .voices
                    .iter_mut()
                    .filter(|v| v.active && v.group == line)
                {
                    v.retarget(note, key, samples);
                }
            }
            VoiceMode::Mono | VoiceMode::Legato => {
                let from = if glide {
                    line_pitch.or(self.last.map(|k| k as f32))
                } else {
                    None
                };
                self.cut_line();
                self.line = self.start(note, key, velocity, from);
            }
        }
        self.last = Some(key);
    }

    /// Go on to `note` with the voices that have `from`, as one key after another
    /// does in legato. Whether there were any.
    fn slur(&mut self, from: u8, note: u8, velocity: f32) -> bool {
        let moved = match self.p.pitch_transpose {
            true => note as i32,
            false => note as i32 + self.p.transpose,
        };
        let Some(key) = u8::try_from(moved).ok().filter(|k| *k < 128) else {
            return false;
        };
        let has = self.voices.iter().filter(|v| v.active && v.held && v.note == from);
        let Some(group) = has.map(|v| v.group).min() else {
            return false;
        };
        let samples = (self.p.glide_mode != GlideMode::Off).then(|| self.glide_samples());
        // The newest there is, as if it had been struck.
        self.serial = self.serial.wrapping_add(1).max(1);
        for v in self.voices.iter_mut().filter(|v| v.active && v.group == group) {
            // Bent up to this note it has got there.
            v.pitch += std::mem::take(&mut v.tune);
            (v.wheel, v.pressure) = (0.0, 0.0);
            v.retarget(note, key, samples);
            v.group = self.serial;
        }
        if self.line == group {
            self.line = self.serial;
        }
        self.push(note, velocity);
        self.last = Some(key);
        true
    }

    fn note_off(&mut self, note: u8) {
        self.pull(note);
        let poly = self.p.voice_mode == VoiceMode::Poly;
        // Every voice of the key; but a mono line goes back to a key still
        // held, below. What a poly sound left sounding when it was made mono
        // is not the line's.
        let (pedal, line) = (self.pedal, if poly { 0 } else { self.line });
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.active && v.note == note && v.held && (line == 0 || v.group != line))
        {
            v.held = false;
            if !pedal {
                v.release();
            }
        }
        if poly {
            return;
        }
        // A mono line: only the note it is sounding matters.
        let sounding = self
            .voices
            .iter()
            .any(|v| v.active && v.group == line && line != 0 && v.note == note);
        if !sounding {
            return;
        }
        match self.top() {
            // Back to the key still held underneath.
            Some((prev, vel)) => {
                let key = prev as i32 + self.p.transpose;
                if !(0..=127).contains(&key) {
                    return;
                }
                let key = key as u8;
                let glide = self.p.glide_mode != GlideMode::Off;
                if self.p.voice_mode == VoiceMode::Legato {
                    let samples = glide.then(|| self.glide_samples());
                    for v in self
                        .voices
                        .iter_mut()
                        .filter(|v| v.active && v.group == line)
                    {
                        v.retarget(prev, key, samples);
                    }
                } else {
                    let from = self
                        .voices
                        .iter()
                        .find(|v| v.active && v.group == line)
                        .map(|v| v.pitch)
                        .filter(|_| glide);
                    self.cut_line();
                    self.line = self.start(prev, key, vel, from);
                }
                self.last = Some(key);
            }
            None => {
                let pedal = self.pedal;
                for v in self
                    .voices
                    .iter_mut()
                    .filter(|v| v.active && v.group == line)
                {
                    v.held = false;
                    if !pedal {
                        v.release();
                    }
                }
            }
        }
    }

    /// Cut the mono line short, for the note replacing it.
    fn cut_line(&mut self) {
        let (line, sr) = (self.line, self.sr);
        if line == 0 {
            return;
        }
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.active && v.group == line)
        {
            v.cut(sr);
        }
        self.line = 0;
    }

    fn push(&mut self, note: u8, velocity: f32) {
        self.pull(note);
        if self.depth < self.stack.len() {
            self.stack[self.depth] = (note, velocity);
            self.depth += 1;
        }
    }

    fn pull(&mut self, note: u8) {
        if let Some(i) = self.stack[..self.depth]
            .iter()
            .position(|(n, _)| *n == note)
        {
            self.stack.copy_within(i + 1..self.depth, i);
            self.depth -= 1;
        }
    }

    fn top(&self) -> Option<(u8, f32)> {
        self.depth.checked_sub(1).map(|i| self.stack[i])
    }

    fn cc(&mut self, controller: u8, value: u8) {
        match controller {
            1 => self.wheel = value as f32 / 127.0,
            64 => {
                let down = value >= 64;
                if self.pedal && !down {
                    for v in self.voices.iter_mut().filter(|v| v.active && !v.held) {
                        v.release();
                    }
                }
                self.pedal = down;
            }
            // All sound off / all notes off.
            120 | 123 => self.all_notes_off(),
            _ => {}
        }
    }

    /// One note's own bend or modulation: every layer of the newest note
    /// still held on that key. A note in its release has let go, and a curve
    /// for the next note on the same key must not bend its tail.
    fn expression(&mut self, note: u8, which: NoteExpr, value: f32) {
        let Some(group) = self
            .voices
            .iter()
            .filter(|v| v.active && v.held && v.note == note)
            .map(|v| v.group)
            .max()
        else {
            return;
        };
        for v in self
            .voices
            .iter_mut()
            .filter(|v| v.active && v.group == group)
        {
            match which {
                NoteExpr::Tuning => v.tune = value,
                NoteExpr::Modulation => v.wheel = value.clamp(0.0, 1.0),
                NoteExpr::Pressure => v.pressure = value.clamp(0.0, 1.0),
            }
        }
    }

    fn event(&mut self, e: NoteEvent) {
        match e {
            NoteEvent::On {
                pitch, velocity, ..
            } => {
                let from = self.slurs.arrives(pitch);
                if velocity <= 0.0 {
                    self.note_off(pitch)
                } else if !from.is_some_and(|from| self.slur(from, pitch, velocity)) {
                    self.note_on(pitch, velocity)
                }
            }
            NoteEvent::Off { pitch, .. } if self.slurs.leaves(pitch) => self.pull(pitch),
            NoteEvent::Off { pitch, .. } => self.note_off(pitch),
            NoteEvent::Slur { .. } => self.slurs.hear(&e),
            NoteEvent::Cc {
                controller, value, ..
            } => self.cc(controller, value),
            NoteEvent::PitchBend { value, .. } => {
                self.bend = value as f32 / 8192.0 * self.p.bend_range;
            }
            NoteEvent::ChannelPressure { value, .. } => self.pressure = value as f32 / 127.0,
            NoteEvent::Expression {
                pitch,
                which,
                value,
                ..
            } => self.expression(pitch, which, value),
            // The preset is a parameter, so that the document knows which one
            // is playing; a program change inside a clip would change the sound
            // behind its back.
            NoteEvent::ProgramChange { .. } => {}
            NoteEvent::Mark { .. } | NoteEvent::Length { .. } | NoteEvent::Lift { .. } => {}
        }
    }

    fn render(&mut self, [l, r]: [&mut [f32]; 2], outs: &mut Outs<'_>, from: usize) {
        let ctl = Ctl {
            sr: self.sr,
            p: &self.p,
            bend: self.bend,
            wheel: self.wheel,
            pressure: self.pressure,
            clock: self.clock,
            path: self.path,
            moves: self.p.slots.iter().any(Slot::acts),
            lfos: [src::LFO1, src::LFO2].map(|from| {
                let mut slots = self.p.slots.iter();
                slots.any(|s| s.acts() && s.source == from)
            }),
        };
        let wave = self.bank.wave();
        for v in self.voices.iter_mut().filter(|v| v.active) {
            let [l, r] = outs.or(v.note.into(), from, [l, r]);
            v.render(&ctl, wave, l, r);
        }
        for k in 0..2 {
            let cycles = l.len() as f64 * self.p.lfo[k].rate as f64 / self.sr as f64;
            // Kept small, so an f64 never runs out of fraction over a long
            // session; the S&H's cycle count only needs to change, not count.
            self.clock[k] = (self.clock[k] + cycles) % 1_048_576.0;
        }
    }
}

/// A voice to start a note in: a free one; else the quietest one already
/// releasing; else the oldest.
fn allocate(voices: &[Voice]) -> usize {
    if let Some(i) = voices.iter().position(|v| !v.active) {
        return i;
    }
    let releasing = voices
        .iter()
        .enumerate()
        .filter(|(_, v)| v.released)
        .min_by(|a, b| a.1.amp.level.total_cmp(&b.1.amp.level))
        .map(|(i, _)| i);
    releasing.unwrap_or_else(|| {
        voices
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.group)
            .map_or(0, |(i, _)| i)
    })
}

impl Plugin for SoundFontPlayer {
    fn kind(&self) -> PluginKind {
        PluginKind::Instrument
    }

    fn name(&self) -> &str {
        "SoundFont"
    }

    fn prepare(&mut self, sample_rate: f32, _max_block: usize) {
        for care in Care::ALL {
            care.ready(FASTEST);
        }
        self.path = Sums::best();
        self.sr = sample_rate.max(1.0);
        self.voices.fill(Voice::IDLE);
        self.depth = 0;
        self.line = 0;
        self.pedal = false;
        self.bend = 0.0;
    }

    fn has_outs(&self) -> bool {
        true
    }

    fn process(&mut self, l: &mut [f32], r: &mut [f32], notes: &[NoteEvent]) {
        self.process_outs(l, r, notes, &mut Outs::none());
    }

    /// Every key is an output that can be had by itself, as the drums of a kit are.
    fn process_outs(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        notes: &[NoteEvent],
        outs: &mut Outs<'_>,
    ) {
        l.fill(0.0);
        r.fill(0.0);
        let n = l.len();
        let mut i = 0;
        let mut ni = 0;
        while i < n {
            while ni < notes.len() && notes[ni].frame() as usize <= i {
                self.event(notes[ni]);
                ni += 1;
            }
            let next = notes
                .get(ni)
                .map_or(n, |e| (e.frame() as usize).clamp(i + 1, n));
            self.render([&mut l[i..next], &mut r[i..next]], outs, i);
            i = next;
        }
        // Events stamped past the block's end still count, now.
        while ni < notes.len() {
            self.event(notes[ni]);
            ni += 1;
        }
    }

    fn params(&self) -> Vec<ParamInfo> {
        use param::*;
        let p = &self.p;
        let presets: Vec<(f32, String)> = self
            .bank
            .presets
            .iter()
            .map(|pr| (pr.number() as f32, pr.label()))
            .collect();
        let max_preset = presets.last().map_or(0.0, |(v, _)| *v);
        // One group per bank, so a front end can show them a bank at a time.
        let mut banks: Vec<(f32, String)> = Vec::new();
        for pr in &self.bank.presets {
            let start = (pr.bank as u32 * 128) as f32;
            if banks.last().is_none_or(|(s, _)| *s != start) {
                let name = match pr.bank {
                    128 => "Bank 128 · percussion".to_string(),
                    b => format!("Bank {b}"),
                };
                banks.push((start, name));
            }
        }
        let selected = self.preset().number() as f32;
        let section = |s: &str, mut infos: Vec<ParamInfo>| {
            for i in &mut infos {
                i.section = Some(s.to_string());
            }
            infos
        };
        let adsr = |ids: [u32; 4], label: &str, v: [f32; 4]| {
            vec![
                ParamInfo::new(ids[0], format!("{label} attack"), 0.001, 10.0, v[0]).log(),
                ParamInfo::new(ids[1], format!("{label} decay"), 0.001, 20.0, v[1]).log(),
                ParamInfo::new(ids[2], format!("{label} sustain"), 0.0, 1.0, v[2]),
                ParamInfo::new(ids[3], format!("{label} release"), 0.001, 20.0, v[3]).log(),
            ]
        };
        let lfo = |k: u32, s: &LfoSettings| {
            let base = LFO1_SHAPE + 4 * k;
            let n = k + 1;
            section(
                &format!("LFO {n}"),
                vec![
                    ParamInfo::choice(base, format!("lfo {n} shape"), LFO_SHAPES, s.shape as f32),
                    ParamInfo::new(base + 1, format!("lfo {n} rate"), 0.01, 40.0, s.rate).log(),
                    ParamInfo::new(base + 2, format!("lfo {n} fade in"), 0.0, 5.0, s.delay),
                    ParamInfo::choice(
                        base + 3,
                        format!("lfo {n} sync"),
                        LFO_SYNCS,
                        s.retrigger as u8 as f32,
                    ),
                ],
            )
        };

        let mut out = section(
            "Source",
            vec![
                ParamInfo::stepped(PRESET, "preset", 0.0, max_preset, selected)
                    .named(presets)
                    .grouped(banks)
                    .with_default(self.bank.presets[0].number() as f32),
                ParamInfo::choice(BANK_MOD, "bank modulation", OFF_ON, p.bank_mod as u8 as f32),
                ParamInfo::new(VOLUME, "volume (dB)", -48.0, 12.0, p.volume_db),
                ParamInfo::stepped(TRANSPOSE, "transpose", -48.0, 48.0, p.transpose as f32),
                ParamInfo::choice(
                    TRANSPOSE_MODE,
                    "transpose mode",
                    TRANSPOSE_MODES,
                    p.pitch_transpose as u8 as f32,
                ),
                ParamInfo::new(TUNE, "tune (cents)", -100.0, 100.0, p.tune),
                ParamInfo::new(VEL_SENS, "velocity", 0.0, 1.0, p.vel_sens),
                ParamInfo::choice(QUALITY, "quality", &Care::NAMES, p.care as u8 as f32)
                    .saying(&Care::SAID)
                    .with_default(Care::Best as u8 as f32),
            ],
        );
        out.extend(section(
            "Voice",
            vec![
                ParamInfo::choice(VOICE_MODE, "voices", VOICE_MODES, p.voice_mode as u8 as f32),
                ParamInfo::choice(GLIDE_MODE, "glide", GLIDE_MODES, p.glide_mode as u8 as f32),
                ParamInfo::new(GLIDE_TIME, "glide time", 0.001, 5.0, p.glide_time).log(),
                ParamInfo::stepped(BEND_RANGE, "bend range", 0.0, 24.0, p.bend_range),
            ],
        ));
        let mut amp = vec![ParamInfo::choice(
            AMP_SOURCE,
            "amp envelope",
            AMP_SOURCES,
            p.custom_amp as u8 as f32,
        )];
        amp.extend(adsr(
            [AMP_ATTACK, AMP_DECAY, AMP_SUSTAIN, AMP_RELEASE],
            "amp",
            p.amp,
        ));
        out.extend(section("Amp Envelope", amp));
        let mut filter = vec![
            ParamInfo::choice(FILTER_MODE, "filter", FILTER_MODES, p.filter.index()),
            ParamInfo::new(CUTOFF, "cutoff", 20.0, 20_000.0, p.cutoff).log(),
            ParamInfo::new(RESONANCE, "resonance", 0.0, 1.0, p.resonance),
            ParamInfo::new(FILTER_ENV, "env amount (oct)", -8.0, 8.0, p.filter_env),
            ParamInfo::new(KEYTRACK, "keytrack", 0.0, 1.0, p.keytrack),
            ParamInfo::new(FILTER_VEL, "velocity (oct)", 0.0, 4.0, p.filter_vel),
        ];
        filter.extend(adsr(
            [FENV_ATTACK, FENV_DECAY, FENV_SUSTAIN, FENV_RELEASE],
            "filter",
            p.fenv,
        ));
        out.extend(section("Filter", filter));
        out.extend(section(
            "Mod Envelope",
            adsr(
                [MENV_ATTACK, MENV_DECAY, MENV_SUSTAIN, MENV_RELEASE],
                "mod",
                p.menv,
            ),
        ));
        out.extend(lfo(0, &p.lfo[0]));
        out.extend(lfo(1, &p.lfo[1]));
        let mut matrix = Vec::new();
        for (i, s) in p.slots.iter().enumerate() {
            let base = 3 * i as u32;
            let n = i + 1;
            matrix.push(ParamInfo::choice(
                MOD_SOURCE + base,
                format!("mod {n} from"),
                SOURCES,
                s.source as f32,
            ));
            matrix.push(ParamInfo::choice(
                MOD_DEST + base,
                format!("mod {n} to"),
                DESTS,
                s.dest as f32,
            ));
            matrix.push(ParamInfo::new(
                MOD_AMOUNT + base,
                format!("mod {n} amount"),
                -1.0,
                1.0,
                s.amount,
            ));
        }
        out.extend(section("Modulation", matrix));
        out
    }

    fn set_param(&mut self, id: u32, value: f32) {
        use param::*;
        if !value.is_finite() {
            return;
        }
        let p = &mut self.p;
        let pick = |v: f32, n: usize| (v.round().max(0.0) as usize).min(n - 1);
        match id {
            PRESET => {
                p.preset = value;
                self.preset = self.bank.preset_index(value);
            }
            VOLUME => {
                p.volume_db = value.clamp(-96.0, 24.0);
                p.volume = HEADROOM * db_to_gain(p.volume_db);
            }
            TRANSPOSE => p.transpose = value.round().clamp(-48.0, 48.0) as i32,
            TRANSPOSE_MODE => p.pitch_transpose = pick(value, 2) == 1,
            QUALITY => p.care = Care::ALL[pick(value, Care::ALL.len())],
            BANK_MOD => p.bank_mod = pick(value, 2) == 1,
            TUNE => p.tune = value.clamp(-100.0, 100.0),
            VEL_SENS => p.vel_sens = value.clamp(0.0, 1.0),
            VOICE_MODE => {
                p.voice_mode = [VoiceMode::Poly, VoiceMode::Mono, VoiceMode::Legato][pick(value, 3)]
            }
            GLIDE_MODE => {
                p.glide_mode =
                    [GlideMode::Off, GlideMode::Always, GlideMode::Legato][pick(value, 3)]
            }
            GLIDE_TIME => p.glide_time = value.clamp(0.0, 10.0),
            BEND_RANGE => p.bend_range = value.round().clamp(0.0, 48.0),
            AMP_SOURCE => p.custom_amp = pick(value, 2) == 1,
            AMP_ATTACK..=AMP_RELEASE => set_adsr(&mut p.amp, (id - AMP_ATTACK) as usize, value),
            FILTER_MODE => p.filter = FilterMode::from(value),
            CUTOFF => p.cutoff = value.clamp(20.0, 20_000.0),
            RESONANCE => p.resonance = value.clamp(0.0, 1.0),
            FILTER_ENV => p.filter_env = value.clamp(-8.0, 8.0),
            KEYTRACK => p.keytrack = value.clamp(0.0, 1.0),
            FILTER_VEL => p.filter_vel = value.clamp(0.0, 4.0),
            FENV_ATTACK..=FENV_RELEASE => set_adsr(&mut p.fenv, (id - FENV_ATTACK) as usize, value),
            MENV_ATTACK..=MENV_RELEASE => set_adsr(&mut p.menv, (id - MENV_ATTACK) as usize, value),
            LFO1_SHAPE..=LFO2_SYNC => {
                let s = &mut p.lfo[((id - LFO1_SHAPE) / 4) as usize];
                match (id - LFO1_SHAPE) % 4 {
                    0 => s.shape = pick(value, LFO_SHAPES.len()) as u32,
                    1 => s.rate = value.clamp(0.0, 100.0),
                    2 => s.delay = value.clamp(0.0, 10.0),
                    _ => s.retrigger = pick(value, 2) == 1,
                }
            }
            _ if (MOD_SOURCE..MOD_SOURCE + 3 * MOD_SLOTS).contains(&id) => {
                let s = &mut p.slots[((id - MOD_SOURCE) / 3) as usize];
                match (id - MOD_SOURCE) % 3 {
                    0 => s.source = pick(value, src::COUNT),
                    1 => s.dest = pick(value, dest::COUNT),
                    _ => s.amount = value.clamp(-1.0, 1.0),
                }
            }
            _ => {}
        }
    }

    fn all_notes_off(&mut self) {
        self.slurs.forget();
        self.pedal = false;
        self.depth = 0;
        self.line = 0;
        for v in self.voices.iter_mut().filter(|v| v.active) {
            v.held = false;
            v.release();
        }
    }
}

/// One stage of an ADSR's settings: times floored at a millisecond, the
/// sustain level clamped to 0..1.
fn set_adsr(adsr: &mut [f32; 4], stage: usize, value: f32) {
    adsr[stage] = match stage {
        2 => value.clamp(0.0, 1.0),
        _ => value.clamp(0.001, 60.0),
    };
}

// ---------------------------------------------------------------------------
// Test banks
// ---------------------------------------------------------------------------

/// **A SoundFont writer, for tests** — enough of the format to make a file
/// with known samples, zones and generators, so a test can assert what the
/// player does with them rather than what some installed bank happens to
/// contain.
#[doc(hidden)]
pub mod testing {
    use std::io::{self, Write};
    use std::path::Path;

    /// SF2 generator numbers, for [`Zone::gens`].
    pub mod gen {
        pub const MOD_LFO_TO_PITCH: u16 = 5;
        pub const VIB_LFO_TO_PITCH: u16 = 6;
        pub const MOD_ENV_TO_PITCH: u16 = 7;
        pub const INITIAL_FILTER_FC: u16 = 8;
        pub const INITIAL_FILTER_Q: u16 = 9;
        pub const MOD_LFO_TO_FILTER_FC: u16 = 10;
        pub const MOD_ENV_TO_FILTER_FC: u16 = 11;
        pub const MOD_LFO_TO_VOLUME: u16 = 13;
        pub const PAN: u16 = 17;
        pub const DELAY_MOD_LFO: u16 = 21;
        pub const FREQ_MOD_LFO: u16 = 22;
        pub const DELAY_VIB_LFO: u16 = 23;
        pub const FREQ_VIB_LFO: u16 = 24;
        pub const ATTACK_MOD_ENV: u16 = 26;
        pub const DECAY_MOD_ENV: u16 = 28;
        pub const SUSTAIN_MOD_ENV: u16 = 29;
        pub const ATTACK_VOL_ENV: u16 = 34;
        pub const HOLD_VOL_ENV: u16 = 35;
        pub const DECAY_VOL_ENV: u16 = 36;
        pub const SUSTAIN_VOL_ENV: u16 = 37;
        pub const RELEASE_VOL_ENV: u16 = 38;
        pub const INITIAL_ATTENUATION: u16 = 48;
        pub const COARSE_TUNE: u16 = 51;
        pub const FINE_TUNE: u16 = 52;
        pub const SCALE_TUNING: u16 = 56;
        pub const EXCLUSIVE_CLASS: u16 = 57;
    }
    const KEY_RANGE: u16 = 43;
    const VEL_RANGE: u16 = 44;
    const INSTRUMENT: u16 = 41;
    const SAMPLE_ID: u16 = 53;
    const SAMPLE_MODES: u16 = 54;
    const ROOT_KEY: u16 = 58;

    pub struct Sample {
        pub name: String,
        pub data: Vec<i16>,
        pub rate: u32,
        /// Loop points, relative to the sample's own start.
        pub loop_: Option<(u32, u32)>,
    }

    pub struct Zone {
        pub keys: (u8, u8),
        pub vels: (u8, u8),
        pub sample: usize,
        pub root: u8,
        /// Generators as `(number, amount)`, see [`gen`].
        pub gens: Vec<(u16, i16)>,
    }

    impl Zone {
        /// The whole keyboard, every velocity, `sample` at `root`.
        pub fn full(sample: usize, root: u8) -> Self {
            Self {
                keys: (0, 127),
                vels: (0, 127),
                sample,
                root,
                gens: Vec::new(),
            }
        }
    }

    /// One preset, which gets an instrument of its own holding `zones`.
    pub struct Preset {
        pub name: String,
        pub bank: u16,
        pub program: u16,
        pub zones: Vec<Zone>,
    }

    /// `len` samples of a sine at `freq`, full scale-ish.
    pub fn sine(rate: u32, freq: f32, len: usize) -> Vec<i16> {
        (0..len)
            .map(|i| {
                let t = i as f32 / rate as f32;
                ((t * freq * std::f32::consts::TAU).sin() * 20_000.0) as i16
            })
            .collect()
    }

    /// A sine sample whose loop is a whole number of cycles, so it can sound
    /// for as long as a test likes without a click at the seam.
    pub fn looped_sine(name: &str, rate: u32, period: u32, cycles: u32) -> Sample {
        let len = (period * cycles) as usize;
        let data = sine(rate, rate as f32 / period as f32, len);
        Sample {
            name: name.into(),
            data,
            rate,
            loop_: Some((period, period * (cycles - 1))),
        }
    }

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(body.len() + 9);
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn list(kind: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut body = kind.to_vec();
        for c in chunks {
            body.extend_from_slice(c);
        }
        chunk(b"LIST", &body)
    }

    fn name20(s: &str) -> [u8; 20] {
        let mut out = [0u8; 20];
        for (o, b) in out.iter_mut().zip(s.bytes().take(19)) {
            *o = b;
        }
        out
    }

    /// Write a SoundFont holding `samples` and `presets` to `path`.
    pub fn write(path: &Path, samples: &[Sample], presets: &[Preset]) -> io::Result<()> {
        // --- sdta: every sample followed by the 46 zeros the format asks for ---
        let mut smpl = Vec::new();
        let mut placed = Vec::new();
        let mut at = 0u32;
        for s in samples {
            placed.push(at);
            for v in &s.data {
                smpl.extend_from_slice(&v.to_le_bytes());
            }
            smpl.extend_from_slice(&[0u8; 92]);
            at += s.data.len() as u32 + 46;
        }

        // --- pdta ---
        let (mut phdr, mut pbag, mut pgen) = (Vec::new(), Vec::new(), Vec::new());
        let (mut inst, mut ibag, mut igen) = (Vec::new(), Vec::new(), Vec::new());
        let gen = |out: &mut Vec<u8>, op: u16, amount: [u8; 2]| {
            out.extend_from_slice(&op.to_le_bytes());
            out.extend_from_slice(&amount);
        };
        let range = |lo: u8, hi: u8| [lo, hi];
        for (pi, p) in presets.iter().enumerate() {
            // The preset: one zone, pointing at instrument `pi`.
            phdr.extend_from_slice(&name20(&p.name));
            phdr.extend_from_slice(&p.program.to_le_bytes());
            phdr.extend_from_slice(&p.bank.to_le_bytes());
            phdr.extend_from_slice(&((pbag.len() / 4) as u16).to_le_bytes());
            phdr.extend_from_slice(&[0u8; 12]);
            pbag.extend_from_slice(&((pgen.len() / 4) as u16).to_le_bytes());
            pbag.extend_from_slice(&0u16.to_le_bytes());
            gen(&mut pgen, INSTRUMENT, (pi as u16).to_le_bytes());

            inst.extend_from_slice(&name20(&p.name));
            inst.extend_from_slice(&((ibag.len() / 4) as u16).to_le_bytes());
            for z in &p.zones {
                ibag.extend_from_slice(&((igen.len() / 4) as u16).to_le_bytes());
                ibag.extend_from_slice(&0u16.to_le_bytes());
                // The order the format requires: key range, velocity range,
                // the rest, the sample last.
                gen(&mut igen, KEY_RANGE, range(z.keys.0, z.keys.1));
                gen(&mut igen, VEL_RANGE, range(z.vels.0, z.vels.1));
                gen(&mut igen, ROOT_KEY, (z.root as i16).to_le_bytes());
                if samples[z.sample].loop_.is_some() {
                    gen(&mut igen, SAMPLE_MODES, 1i16.to_le_bytes());
                }
                for &(op, amount) in &z.gens {
                    gen(&mut igen, op, amount.to_le_bytes());
                }
                gen(&mut igen, SAMPLE_ID, (z.sample as u16).to_le_bytes());
            }
        }
        // Terminal records.
        phdr.extend_from_slice(&name20("EOP"));
        phdr.extend_from_slice(&[0u8; 4]);
        phdr.extend_from_slice(&((pbag.len() / 4) as u16).to_le_bytes());
        phdr.extend_from_slice(&[0u8; 12]);
        pbag.extend_from_slice(&((pgen.len() / 4) as u16).to_le_bytes());
        pbag.extend_from_slice(&0u16.to_le_bytes());
        pgen.extend_from_slice(&[0u8; 4]);
        inst.extend_from_slice(&name20("EOI"));
        inst.extend_from_slice(&((ibag.len() / 4) as u16).to_le_bytes());
        ibag.extend_from_slice(&((igen.len() / 4) as u16).to_le_bytes());
        ibag.extend_from_slice(&0u16.to_le_bytes());
        igen.extend_from_slice(&[0u8; 4]);

        let mut shdr = Vec::new();
        for (s, &start) in samples.iter().zip(&placed) {
            let end = start + s.data.len() as u32;
            let (ls, le) = s.loop_.unwrap_or((0, 0));
            shdr.extend_from_slice(&name20(&s.name));
            for v in [start, end, start + ls, start + le, s.rate] {
                shdr.extend_from_slice(&v.to_le_bytes());
            }
            shdr.extend_from_slice(&[60, 0]); // original pitch, correction
            shdr.extend_from_slice(&0u16.to_le_bytes()); // link
            shdr.extend_from_slice(&1u16.to_le_bytes()); // mono
        }
        shdr.extend_from_slice(&name20("EOS"));
        shdr.extend_from_slice(&[0u8; 26]);

        let info = list(
            b"INFO",
            &[
                chunk(b"ifil", &[2, 0, 1, 0]),
                chunk(b"isng", b"EMU8000\0"),
                chunk(b"INAM", b"Applause Test\0"),
            ],
        );
        let sdta = list(b"sdta", &[chunk(b"smpl", &smpl)]);
        let pdta = list(
            b"pdta",
            &[
                chunk(b"phdr", &phdr),
                chunk(b"pbag", &pbag),
                chunk(b"pmod", &[0u8; 10]),
                chunk(b"pgen", &pgen),
                chunk(b"inst", &inst),
                chunk(b"ibag", &ibag),
                chunk(b"imod", &[0u8; 10]),
                chunk(b"igen", &igen),
                chunk(b"shdr", &shdr),
            ],
        );
        let mut body = b"sfbk".to_vec();
        body.extend(info);
        body.extend(sdta);
        body.extend(pdta);
        std::fs::File::create(path)?.write_all(&chunk(b"RIFF", &body))
    }

    /// The bank most tests want: "Sine" at bank 0 program 0, a looped sine
    /// with a 480-sample period — 100 Hz at 48 kHz — rooted at key 60, so key
    /// 72 sounds 200 Hz; and "Drum" at bank 128 program 0, a 1 kHz burst a
    /// tenth of a second long that does not loop.
    pub fn basic(path: &Path) -> io::Result<()> {
        let samples = vec![
            looped_sine("sine", 48_000, 480, 40),
            Sample {
                name: "burst".into(),
                data: sine(48_000, 1_000.0, 4_800),
                rate: 48_000,
                loop_: None,
            },
        ];
        let presets = vec![
            Preset {
                name: "Sine".into(),
                bank: 0,
                program: 0,
                zones: vec![Zone::full(0, 60)],
            },
            Preset {
                name: "Drum".into(),
                bank: 128,
                program: 0,
                zones: vec![Zone::full(1, 60)],
            },
        ];
        write(path, &samples, &presets)
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{self, gen, Preset as TPreset, Sample, Zone as TZone};
    use super::*;

    const SR: f32 = 48_000.0;

    fn bank_at(dir: &tempfile::TempDir) -> PathBuf {
        let path = dir.path().join("basic.sf2");
        testing::basic(&path).unwrap();
        path
    }

    fn player() -> (tempfile::TempDir, SoundFontPlayer) {
        let dir = tempfile::tempdir().unwrap();
        let mut p = SoundFontPlayer::open(&bank_at(&dir)).unwrap();
        p.prepare(SR, 512);
        (dir, p)
    }

    fn on(pitch: u8) -> NoteEvent {
        NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 1.0,
            channel: 0,
        }
    }

    fn off(pitch: u8) -> NoteEvent {
        NoteEvent::Off { frame: 0, pitch, channel: 0 }
    }

    /// Run `seconds` of audio with `events` at the very start. Left channel.
    fn run(p: &mut SoundFontPlayer, events: &[NoteEvent], seconds: f32) -> Vec<f32> {
        let mut out = Vec::new();
        let frames = (seconds * SR) as usize;
        let mut first = true;
        while out.len() < frames {
            let n = (frames - out.len()).min(256);
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            p.process(&mut l, &mut r, if first { events } else { &[] });
            first = false;
            out.extend(l);
        }
        out
    }

    /// Frequency by upward zero crossings.
    fn freq(x: &[f32]) -> f32 {
        let ups = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        ups as f32 / (x.len() as f32 / SR)
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn set(p: &mut SoundFontPlayer, id: u32, v: f32) {
        p.set_param(id, v);
    }

    #[test]
    fn a_file_reads_as_its_presets_in_number_order() {
        let dir = tempfile::tempdir().unwrap();
        let bank = Bank::read(&bank_at(&dir)).unwrap();
        assert_eq!(bank.name(), "Applause Test");
        let labels: Vec<String> = bank.presets().iter().map(Preset::label).collect();
        assert_eq!(labels, ["000:000 Sine", "128:000 Drum"]);
        // Exact, between (rounds down to the one below), below everything.
        assert_eq!(bank.preset_index(16_384.0), 1);
        assert_eq!(bank.preset_index(200.0), 0);
        assert_eq!(bank.preset_index(-5.0), 0);
    }

    #[test]
    fn a_file_that_is_not_a_soundfont_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nope.sf2");
        std::fs::write(&path, b"RIFF\0\0\0\0WAVEfmt ").unwrap();
        let err = Bank::read(&path).unwrap_err();
        assert!(err.contains("not a SoundFont"), "{err}");
        let gone = Bank::read(&dir.path().join("missing.sf2")).unwrap_err();
        assert!(gone.contains("missing.sf2"), "{gone}");
    }

    #[test]
    fn two_players_of_one_file_share_one_copy_of_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = bank_at(&dir);
        let a = load(&path).unwrap();
        let b = load(&path).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn a_key_sounds_at_its_pitch_relative_to_the_root() {
        let (_d, mut p) = player();
        // Root 60 is 100 Hz; an octave up is 200.
        let x = run(&mut p, &[on(72)], 0.6);
        let f = freq(&x[4_800..]);
        assert!((f - 200.0).abs() < 2.0, "{f}");
    }

    #[test]
    fn transpose_moves_the_key_and_tune_moves_the_pitch() {
        let (_d, mut p) = player();
        set(&mut p, param::TRANSPOSE, 12.0);
        let f = freq(&run(&mut p, &[on(60)], 0.6)[4_800..]);
        assert!((f - 200.0).abs() < 2.0, "{f}");
        p.all_notes_off();
        run(&mut p, &[], 1.0);
        set(&mut p, param::TRANSPOSE, 0.0);
        set(&mut p, param::TUNE, 100.0); // a semitone
        let f = freq(&run(&mut p, &[on(60)], 0.6)[4_800..]);
        let want = 100.0 * 2f32.powf(1.0 / 12.0);
        assert!((f - want).abs() < 2.0, "{f} vs {want}");
    }

    #[test]
    fn a_looped_sample_sustains_and_an_unlooped_one_runs_out() {
        let (_d, mut p) = player();
        let held = run(&mut p, &[on(60)], 2.0);
        assert!(rms(&held[90_000..]) > 0.05, "the loop keeps going");
        assert_eq!(p.voices_active(), 1);

        let (_d, mut p) = player();
        set(&mut p, param::PRESET, 16_384.0);
        assert_eq!(p.preset().name, "Drum");
        let x = run(&mut p, &[on(60)], 0.3);
        assert!(rms(&x[..4_000]) > 0.05);
        assert_eq!(p.voices_active(), 0, "4800 samples and done");
        assert!(rms(&x[6_000..]) < 1e-6);
    }

    #[test]
    fn a_custom_amp_envelope_shapes_the_note() {
        let (_d, mut p) = player();
        set(&mut p, param::AMP_SOURCE, 1.0);
        set(&mut p, param::AMP_ATTACK, 0.2);
        set(&mut p, param::AMP_SUSTAIN, 0.5);
        set(&mut p, param::AMP_DECAY, 0.05);
        set(&mut p, param::AMP_RELEASE, 0.1);
        let x = run(&mut p, &[on(60)], 0.6);
        let early = rms(&x[..960]); // the first 20 ms of a 200 ms attack
        let sustained = rms(&x[19_200..]);
        assert!(early < sustained * 0.3, "{early} vs {sustained}");
        // Sustain 0.5 of the attack's peak, and the peak is a full voice.
        let full = {
            let (_d, mut q) = player();
            rms(&run(&mut q, &[on(60)], 0.6)[19_200..])
        };
        assert!(
            (sustained / full - 0.5).abs() < 0.05,
            "{sustained} / {full}"
        );
        // A 100 ms release is silent 150 ms after the key comes up.
        let tail = run(&mut p, &[off(60)], 0.2);
        assert!(rms(&tail[7_200..]) < 1e-4);
        assert_eq!(p.voices_active(), 0);
    }

    #[test]
    fn the_soundfont_envelope_comes_from_the_zone() {
        // A zone with a half-second attack (-1200 timecents) and a fast
        // release, which "SoundFont" plays and "Custom" ignores.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("env.sf2");
        let mut zone = TZone::full(0, 60);
        zone.gens = vec![(gen::ATTACK_VOL_ENV, -1200)];
        testing::write(
            &path,
            &[testing::looped_sine("s", 48_000, 480, 40)],
            &[TPreset {
                name: "Slow".into(),
                bank: 0,
                program: 0,
                zones: vec![zone],
            }],
        )
        .unwrap();
        let mut p = SoundFontPlayer::open(&path).unwrap();
        p.prepare(SR, 512);
        let x = run(&mut p, &[on(60)], 0.8);
        assert!(rms(&x[..2_400]) < rms(&x[30_000..]) * 0.2, "slow attack");
        p.all_notes_off();
        run(&mut p, &[], 1.0);
        set(&mut p, param::AMP_SOURCE, 1.0);
        let x = run(&mut p, &[on(60)], 0.8);
        assert!(
            rms(&x[..2_400]) > rms(&x[30_000..]) * 0.7,
            "custom: 5 ms attack"
        );
    }

    #[test]
    fn mono_keeps_one_note_and_goes_back_to_the_one_underneath() {
        let (_d, mut p) = player();
        set(&mut p, param::VOICE_MODE, 1.0);
        run(&mut p, &[on(60)], 0.2);
        let x = run(&mut p, &[on(72)], 0.4);
        assert!((freq(&x[4_800..]) - 200.0).abs() < 2.0);
        assert_eq!(p.voices_active(), 1, "the first note was cut");
        // Lifting the top key returns to the one still held.
        let x = run(&mut p, &[off(72)], 0.4);
        assert!(
            (freq(&x[4_800..]) - 100.0).abs() < 2.0,
            "{}",
            freq(&x[4_800..])
        );
        // A key that is not sounding changes nothing when it is lifted.
        let x = run(&mut p, &[on(67), off(60)], 0.4);
        let want = 100.0 * 2f32.powf(7.0 / 12.0);
        assert!((freq(&x[4_800..]) - want).abs() < 2.0);
        // And lifting the last one releases it.
        run(&mut p, &[off(67)], 1.0);
        assert_eq!(p.voices_active(), 0);
    }

    #[test]
    fn legato_does_not_restart_the_envelope_and_mono_does() {
        let attack = |mode: f32| {
            let (_d, mut p) = player();
            set(&mut p, param::VOICE_MODE, mode);
            set(&mut p, param::AMP_SOURCE, 1.0);
            set(&mut p, param::AMP_ATTACK, 0.3);
            run(&mut p, &[on(60)], 0.4); // past the attack
            let x = run(&mut p, &[on(72)], 0.05);
            rms(&x[..1_200])
        };
        let legato = attack(2.0);
        let mono = attack(1.0);
        assert!(legato > 0.1, "{legato}");
        assert!(mono < legato * 0.3, "mono retriggers: {mono} vs {legato}");
    }

    #[test]
    fn glide_slides_from_the_last_note_in_the_glide_time() {
        let (_d, mut p) = player();
        set(&mut p, param::VOICE_MODE, 2.0);
        set(&mut p, param::GLIDE_MODE, 1.0);
        set(&mut p, param::GLIDE_TIME, 0.4);
        run(&mut p, &[on(60)], 0.2);
        let x = run(&mut p, &[on(72)], 0.8);
        // Halfway through a 400 ms glide is halfway in semitones: 141 Hz.
        let mid = freq(&x[8_400..10_800]);
        assert!((mid - 141.0).abs() < 15.0, "{mid}");
        let end = freq(&x[24_000..]);
        assert!((end - 200.0).abs() < 2.0, "{end}");
    }

    #[test]
    fn legato_only_glide_waits_for_an_overlap() {
        let (_d, mut p) = player();
        set(&mut p, param::GLIDE_MODE, 2.0);
        set(&mut p, param::GLIDE_TIME, 0.5);
        run(&mut p, &[on(60), off(60)], 0.5);
        // Detached: no glide, straight to pitch.
        let x = run(&mut p, &[on(72)], 0.2);
        assert!((freq(&x[2_400..]) - 200.0).abs() < 3.0);
    }

    #[test]
    fn poly_glide_brings_each_new_note_in_from_the_last() {
        let (_d, mut p) = player();
        set(&mut p, param::GLIDE_MODE, 1.0);
        set(&mut p, param::GLIDE_TIME, 0.4);
        run(&mut p, &[on(60), off(60)], 0.6);
        let x = run(&mut p, &[on(72)], 0.1);
        assert!(freq(&x) < 150.0, "starts low, {}", freq(&x));
    }

    #[test]
    fn the_filter_cuts_and_keytracking_opens_it_with_the_key() {
        let level = |key: u8, keytrack: f32| {
            let (_d, mut p) = player();
            set(&mut p, param::FILTER_MODE, 2.0); // LP 24
            set(&mut p, param::CUTOFF, 200.0);
            set(&mut p, param::KEYTRACK, keytrack);
            rms(&run(&mut p, &[on(key)], 0.4)[9_600..])
        };
        let open = {
            let (_d, mut p) = player();
            set(&mut p, param::FILTER_MODE, 0.0);
            rms(&run(&mut p, &[on(84)], 0.4)[9_600..])
        };
        // 400 Hz through a 200 Hz 24 dB low-pass: two octaves, ~-24 dB.
        let shut = level(84, 0.0);
        assert!(shut < open * 0.15, "{shut} vs {open}");
        // Full keytracking moves the cutoff two octaves up with the key.
        let tracked = level(84, 1.0);
        assert!(tracked > open * 0.6, "{tracked} vs {open}");
    }

    #[test]
    fn a_highpass_passes_what_a_lowpass_stops() {
        let level = |mode: f32| {
            let (_d, mut p) = player();
            set(&mut p, param::FILTER_MODE, mode);
            set(&mut p, param::CUTOFF, 1_000.0);
            rms(&run(&mut p, &[on(60)], 0.3)[4_800..])
        };
        assert!(level(4.0) < level(1.0) * 0.1, "100 Hz under a 1 kHz HP 24");
    }

    #[test]
    fn the_filter_envelope_sweeps_the_cutoff() {
        let (_d, mut p) = player();
        set(&mut p, param::FILTER_MODE, 2.0);
        set(&mut p, param::CUTOFF, 50.0);
        set(&mut p, param::FILTER_ENV, 5.0); // up to 1.6 kHz at the peak
        set(&mut p, param::FENV_ATTACK, 0.001);
        set(&mut p, param::FENV_DECAY, 0.2);
        set(&mut p, param::FENV_SUSTAIN, 0.0);
        let x = run(&mut p, &[on(60)], 0.8);
        let opened = rms(&x[240..1_200]);
        let closed = rms(&x[28_800..]);
        assert!(opened > closed * 5.0, "{opened} vs {closed}");
    }

    #[test]
    fn an_lfo_on_pitch_is_a_vibrato_and_the_wheel_can_gate_it() {
        let spread = |wheel: Option<u8>| {
            let (_d, mut p) = player();
            // Slot 1 is LFO 1 → pitch; slot 2 is the wheel → LFO 1 depth.
            set(&mut p, param::MOD_AMOUNT, 0.3); // 0.09 × 24 = 2.2 semitones
            set(&mut p, param::LFO1_RATE, 4.0);
            if wheel.is_some() {
                set(&mut p, param::MOD_AMOUNT + 3, 1.0);
            }
            let mut events = vec![on(72)];
            if let Some(v) = wheel {
                events.insert(
                    0,
                    NoteEvent::Cc {
                        frame: 0,
                        controller: 1,
                        value: v,
                        channel: 0,
                    },
                );
            }
            let x = run(&mut p, &events, 1.0);
            let windows: Vec<f32> = x.chunks(2_400).map(freq).collect();
            let (lo, hi) = windows
                .iter()
                .fold((f32::MAX, 0.0f32), |(lo, hi), &f| (lo.min(f), hi.max(f)));
            hi - lo
        };
        assert!(spread(None) > 30.0, "vibrato: {}", spread(None));
        assert!(spread(Some(0)) < 25.0, "wheel down: {}", spread(Some(0)));
        assert!(spread(Some(127)) > 30.0, "wheel up: {}", spread(Some(127)));
    }

    #[test]
    fn the_mod_envelope_can_bend_the_pitch() {
        let (_d, mut p) = player();
        // Slot 3 is the mod envelope → cutoff; point it at pitch instead.
        set(&mut p, param::MOD_DEST + 6, dest::PITCH as f32);
        set(&mut p, param::MOD_AMOUNT + 6, (0.5f32).sqrt()); // 0.5 × 24 = an octave
        set(&mut p, param::MENV_ATTACK, 0.001);
        set(&mut p, param::MENV_DECAY, 0.5);
        set(&mut p, param::MENV_SUSTAIN, 0.0);
        let x = run(&mut p, &[on(60)], 1.2);
        // The first 50 ms are most of an octave up, and it settles at 100 Hz.
        let start = freq(&x[..2_400]);
        assert!(start > 150.0, "starts near an octave up: {start}");
        assert!((freq(&x[38_400..]) - 100.0).abs() < 2.0);
    }

    #[test]
    fn the_sustain_pedal_holds_released_keys_until_it_lifts() {
        let (_d, mut p) = player();
        set(&mut p, param::AMP_SOURCE, 1.0);
        set(&mut p, param::AMP_RELEASE, 0.05);
        let pedal = |v: u8| NoteEvent::Cc {
            frame: 0,
            controller: 64,
            value: v,
            channel: 0,
        };
        run(&mut p, &[pedal(127), on(60), off(60)], 0.5);
        assert_eq!(p.voices_active(), 1, "held by the pedal");
        run(&mut p, &[pedal(0)], 0.3);
        assert_eq!(p.voices_active(), 0);
    }

    #[test]
    fn a_note_in_an_exclusive_class_chokes_the_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hats.sf2");
        let hat = |key: u8| TZone {
            keys: (key, key),
            vels: (0, 127),
            sample: 0,
            root: key,
            gens: vec![(gen::EXCLUSIVE_CLASS, 1)],
        };
        testing::write(
            &path,
            &[testing::looped_sine("s", 48_000, 480, 40)],
            &[TPreset {
                name: "Hats".into(),
                bank: 128,
                program: 0,
                zones: vec![hat(42), hat(46)],
            }],
        )
        .unwrap();
        let mut p = SoundFontPlayer::open(&path).unwrap();
        p.prepare(SR, 512);
        run(&mut p, &[on(46)], 0.1);
        run(&mut p, &[on(42)], 0.1);
        assert_eq!(p.voices_active(), 1, "the open hat was choked");
    }

    #[test]
    fn a_stereo_pair_lands_on_its_own_sides() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pair.sf2");
        let side = |pan: i16| TZone {
            gens: vec![(gen::PAN, pan)],
            ..TZone::full(0, 60)
        };
        testing::write(
            &path,
            &[testing::looped_sine("s", 48_000, 480, 40)],
            &[TPreset {
                name: "Pair".into(),
                bank: 0,
                program: 0,
                zones: vec![side(-500)],
            }],
        )
        .unwrap();
        let mut p = SoundFontPlayer::open(&path).unwrap();
        p.prepare(SR, 512);
        let (mut l, mut r) = (vec![0.0; 4_800], vec![0.0; 4_800]);
        p.process(&mut l, &mut r, &[on(60)]);
        assert!(rms(&l) > 0.05);
        assert!(rms(&r) < 1e-6, "hard left is only left");
    }

    #[test]
    fn every_parameter_reads_back_what_it_was_set_to() {
        let (_d, mut p) = player();
        let infos = p.params();
        let mut ids: Vec<u32> = infos.iter().map(|i| i.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), infos.len(), "ids are unique");
        assert!(
            infos.iter().all(|i| i.section.is_some()),
            "every knob is under a heading"
        );
        // Move every knob to a value of its own, and read it back.
        for info in &infos {
            let v = if info.choices.len() > 1 {
                info.choices[1].0
            } else {
                info.at(0.37)
            };
            p.set_param(info.id, v);
            let back = p.params().into_iter().find(|i| i.id == info.id).unwrap();
            assert!(
                (back.value - v).abs() <= 1e-4 * v.abs().max(1.0),
                "{}: set {v}, read {}",
                info.name,
                back.value
            );
        }
    }

    #[test]
    fn the_preset_parameter_names_every_preset() {
        let (_d, p) = player();
        let info = &p.params()[0];
        assert_eq!(info.id, param::PRESET);
        assert_eq!(info.choices.len(), 2);
        assert_eq!(info.choice_at(16_384.0).unwrap().1, "128:000 Drum");
        assert_eq!(info.choice_at(5.0).unwrap().1, "000:000 Sine");
    }

    #[test]
    fn a_note_mid_block_starts_on_its_frame() {
        let (_d, mut p) = player();
        let (mut l, mut r) = (vec![0.0; 256], vec![0.0; 256]);
        p.process(
            &mut l,
            &mut r,
            &[NoteEvent::On {
                frame: 100,
                pitch: 60,
                velocity: 1.0,
                channel: 0,
            }],
        );
        assert!(l[..100].iter().all(|&v| v == 0.0));
        assert!(l[100..].iter().any(|&v| v != 0.0));
    }

    #[test]
    fn more_notes_than_voices_steals_rather_than_failing() {
        let (_d, mut p) = player();
        let events: Vec<NoteEvent> = (0..100u8).map(|k| on(k + 10)).collect();
        let x = run(&mut p, &events, 0.1);
        assert_eq!(p.voices_active(), N_VOICES);
        assert!(x.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn samples_never_read_past_the_end_of_a_sample_however_fast() {
        // Key 127 on a root of 0 is over a thousand times the sample rate.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fast.sf2");
        testing::write(
            &path,
            &[Sample {
                name: "s".into(),
                data: testing::sine(48_000, 100.0, 100),
                rate: 48_000,
                loop_: Some((10, 90)),
            }],
            &[TPreset {
                name: "Fast".into(),
                bank: 0,
                program: 0,
                zones: vec![TZone::full(0, 0)],
            }],
        )
        .unwrap();
        let mut p = SoundFontPlayer::open(&path).unwrap();
        p.prepare(SR, 512);
        let x = run(&mut p, &[on(127)], 0.1);
        assert!(x.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn far_from_its_key_a_sample_is_itself_faster_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        // How loud it is, and how loud what is left with the tone taken out.
        let play = |period: u32, cycles: u32, key: u8| {
            let path = dir.path().join(format!("{period}-{cycles}.sf2"));
            testing::write(
                &path,
                &[testing::looped_sine("sine", 48_000, period, cycles)],
                &[TPreset {
                    name: "One".into(),
                    bank: 0,
                    program: 0,
                    zones: vec![TZone::full(0, 60)],
                }],
            )
            .unwrap();
            let mut p = SoundFontPlayer::open(&path).unwrap();
            p.prepare(SR, 512);
            let x = &run(&mut p, &[on(key)], 0.5)[12_000..14_400];
            let up = ((f64::from(key) - 60.0) / 12.0).exp2();
            let turn = std::f64::consts::TAU * up / f64::from(period);
            // More than once, for what a stretch that is no whole number of turns
            // leaves.
            let mut left: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
            for _ in 0..4 {
                let part = |f: fn(f64) -> f64| {
                    let each = left.iter().enumerate();
                    let sum: f64 = each.map(|(i, x)| x * f(turn * i as f64)).sum();
                    2.0 * sum / left.len() as f64
                };
                let (a, b) = (part(f64::sin), part(f64::cos));
                for (i, x) in left.iter_mut().enumerate() {
                    let t = turn * i as f64;
                    *x -= a * t.sin() + b * t.cos();
                }
            }
            let loud = |x: f64| 10.0 * x.max(1e-20).log10();
            let power = |x: &[f64]| x.iter().map(|x| x * x).sum::<f64>() / x.len() as f64;
            let all: Vec<f64> = x.iter().map(|x| f64::from(*x)).collect();
            (loud(power(&all)), loud(power(&left)))
        };
        // A loop longer than what is read at once, and one of a single turn: 4.8
        // kHz, up and down.
        for cycles in [40, 3] {
            for key in [48, 57, 61, 66, 71, 79] {
                let (loud, left) = play(10, cycles, key);
                assert!(
                    left < loud - 75.0,
                    "{cycles} cycles, key {key}: {left}, {loud}"
                );
            }
        }
        // 16 kHz has no place left to be, an octave up or two.
        let (heard, _) = play(3, 40, 60);
        for key in [72, 84] {
            let (loud, _) = play(3, 40, key);
            assert!(loud < heard - 70.0, "key {key}: {loud} of {heard}");
        }
    }

    #[test]
    fn a_loop_of_a_few_samples_does_not_care_how_the_blocks_are_cut() {
        let dir = tempfile::tempdir().unwrap();
        // Nothing before the loop is like what is in it, and it is shorter than
        // what is read at once: seven samples, and two.
        for (from, to) in [(9, 16), (6, 8)] {
            let path = dir.path().join(format!("{from}.sf2"));
            let data = (0..40).map(|k: i32| ((k * k * 7_919) % 40_000 - 20_000) as i16);
            let short = testing::Sample {
                name: "short".into(),
                data: data.collect(),
                rate: 22_050,
                loop_: Some((from, to)),
            };
            let one = TPreset {
                name: "One".into(),
                bank: 0,
                program: 0,
                zones: vec![TZone::full(0, 60)],
            };
            testing::write(&path, &[short], &[one]).unwrap();
            let play = |size: usize, key: u8| {
                let mut p = SoundFontPlayer::open(&path).unwrap();
                p.prepare(SR, 512);
                let (mut l, mut r) = (vec![0.0f32; 4_096], vec![0.0f32; 4_096]);
                for (k, (l, r)) in l.chunks_mut(size).zip(r.chunks_mut(size)).enumerate() {
                    let events = [on(key)];
                    p.process(l, r, &events[..usize::from(k == 0)]);
                }
                l
            };
            for key in [36, 60, 67, 96] {
                let whole = play(512, key);
                assert!(whole.iter().any(|x| *x != 0.0));
                for size in [1, 7, 64] {
                    assert!(play(size, key) == whole, "{from} to {to}, {key}, {size}");
                }
            }
        }
    }

    #[test]
    fn an_envelope_worked_out_ahead_is_the_one_worked_out_step_by_step() {
        for analog in [false, true] {
            // Attacks that end between two samples, so that the last bit does not say
            // on which.
            for (delay, attack, hold, decay, sustain) in [
                (0.001, 0.003_01, 0.002, 0.04, 0.3),
                (0.0, 0.0, 0.0, 0.2, 0.0),
                (0.0, 0.010_01, 0.01, 0.001, 1.0),
            ] {
                let mut env = Env::IDLE;
                env.start(SR, delay, attack, hold, decay, sustain, 0.05, analog);
                let (mut ahead, mut skipped) = (env, env);
                for k in 0..1_500 {
                    // Of every length, and let go of in the middle.
                    let n = k % (CTRL as usize + 1);
                    if k == 600 {
                        [&mut env, &mut ahead, &mut skipped].map(Env::release);
                    }
                    let mut all = [0.0; CTRL as usize];
                    ahead.along(&mut all[..n]);
                    skipped.skip(n);
                    for (i, x) in all[..n].iter().enumerate() {
                        let is = env.next();
                        assert!((is - x).abs() < 3e-5, "{analog} {k} {i}: {is} {x}");
                    }
                    let off = (ahead.level - skipped.level).abs();
                    assert!(off < 1e-6, "{analog} {k}: {off}");
                }
                assert!(env.done() && ahead.done() && skipped.done());
            }
        }
    }

    /// A bank of one preset with one zone over the whole keyboard: the 100 Hz
    /// looped sine at root 60, with `gens`.
    fn one_zone(dir: &tempfile::TempDir, gens: Vec<(u16, i16)>) -> SoundFontPlayer {
        let path = dir.path().join("one.sf2");
        let mut zone = TZone::full(0, 60);
        zone.gens = gens;
        testing::write(
            &path,
            &[testing::looped_sine("sine", 48_000, 480, 40)],
            &[TPreset {
                name: "One".into(),
                bank: 0,
                program: 0,
                zones: vec![zone],
            }],
        )
        .unwrap();
        let mut p = SoundFontPlayer::open(&path).unwrap();
        p.prepare(SR, 512);
        p
    }

    #[test]
    fn a_key_by_itself_and_the_rest_are_the_whole() {
        let dir = tempfile::tempdir().unwrap();
        let notes = [40, 47, 54].map(|pitch| NoteEvent::On {
            frame: 7 * u32::from(pitch),
            pitch,
            velocity: 0.8,
            channel: 0,
        });
        let sound = |ids: &[u16]| {
            let mut p = one_zone(&dir, Vec::new());
            let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
            let mut to: Vec<_> = ids.iter().map(|_| [l.clone(), r.clone()]).collect();
            p.process_outs(&mut l, &mut r, &notes, &mut Outs::new(ids, &mut to));
            (l, to)
        };
        let (whole, (rest, one)) = (sound(&[]).0, sound(&[47]));
        assert!(one[0][0][300..].iter().any(|x| x.abs() > 1e-3) && rest != whole);
        for i in 0..512 {
            assert!((rest[i] + one[0][0][i] - whole[i]).abs() < 1e-6, "{i}");
        }
    }

    /// SF2's absolute cents for a frequency.
    fn cents(hz: f32) -> i16 {
        (1200.0 * (hz / 8.176).log2()).round() as i16
    }

    /// How far the pitch wanders, in Hz, over 50 ms windows.
    fn wander(x: &[f32]) -> f32 {
        let windows: Vec<f32> = x.chunks(2_400).map(freq).collect();
        let (lo, hi) = windows
            .iter()
            .fold((f32::MAX, 0.0f32), |(lo, hi), &f| (lo.min(f), hi.max(f)));
        hi - lo
    }

    fn wheel(value: u8) -> NoteEvent {
        NoteEvent::Cc {
            frame: 0,
            controller: 1,
            value,
            channel: 0,
        }
    }

    #[test]
    fn the_banks_own_vibrato_plays_until_bank_modulation_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let gens = vec![
            (gen::VIB_LFO_TO_PITCH, 200),
            (gen::FREQ_VIB_LFO, cents(4.0)),
        ];
        let mut p = one_zone(&dir, gens.clone());
        assert_eq!(p.params()[1].id, param::BANK_MOD, "next to the preset");
        assert_eq!(p.params()[1].value, 1.0, "on out of the box");
        let on_ = wander(&run(&mut p, &[on(72)], 1.0));
        assert!(on_ > 30.0, "the bank's vibrato: {on_}");

        let mut p = one_zone(&dir, gens);
        set(&mut p, param::BANK_MOD, 0.0);
        let off_ = wander(&run(&mut p, &[on(72)], 1.0));
        assert!(off_ < 5.0, "switched off: {off_}");
    }

    #[test]
    fn the_banks_own_filter_plays_until_bank_modulation_is_off() {
        let dir = tempfile::tempdir().unwrap();
        // A cutoff of 200 Hz, and key 96 is 800: two octaves above it.
        let gens = vec![(gen::INITIAL_FILTER_FC, cents(200.0))];
        let mut p = one_zone(&dir, gens.clone());
        let dark = rms(&run(&mut p, &[on(96)], 0.5)[4_800..]);
        let mut p = one_zone(&dir, gens);
        set(&mut p, param::BANK_MOD, 0.0);
        let open = rms(&run(&mut p, &[on(96)], 0.5)[4_800..]);
        assert!(dark < 0.25 * open, "filtered {dark} vs open {open}");
    }

    #[test]
    fn one_notes_own_bend_and_modulation_leave_the_others_alone() {
        // Two notes an octave apart; only the upper one is bent up a fifth
        // and given the wheel's vibrato.
        let dir = tempfile::tempdir().unwrap();
        let gens = vec![(gen::FREQ_VIB_LFO, cents(4.0))];
        let expr = |pitch, which, value| NoteEvent::Expression {
            frame: 0,
            pitch,
            which,
            value,
        };
        let solo = |events: &[NoteEvent], keep: u8| {
            // Render both notes, then the one we listen to alone, by sending
            // the other's off first.
            let mut p = one_zone(&dir, gens.clone());
            let other = if keep == 72 { 60 } else { 72 };
            let mut evs = vec![on(60), on(72)];
            evs.extend_from_slice(events);
            evs.push(off(other));
            run(&mut p, &evs, 0.05);
            // Past the other's release.
            run(&mut p, &[], 1.0);
            run(&mut p, &[], 1.0)
        };
        let plain = freq(&solo(&[], 72));
        let bent = solo(
            &[
                expr(72, NoteExpr::Tuning, 7.0),
                expr(72, NoteExpr::Modulation, 1.0),
            ],
            72,
        );
        let ratio = freq(&bent) / plain;
        assert!((ratio - 1.498).abs() < 0.02, "a fifth up: {ratio}");
        assert!(
            wander(&bent) > 15.0,
            "with the wheel's vibrato: {}",
            wander(&bent)
        );
        let lower = solo(
            &[
                expr(72, NoteExpr::Tuning, 7.0),
                expr(72, NoteExpr::Modulation, 1.0),
            ],
            60,
        );
        let unbent = solo(&[], 60);
        assert!((freq(&lower) / freq(&unbent) - 1.0).abs() < 0.01);
        assert!(wander(&lower) < 5.0, "{}", wander(&lower));
    }

    #[test]
    fn the_wheel_deepens_the_banks_vibrato_as_sf2_says_it_should() {
        // A vibrato LFO with no depth of its own: only the wheel's default
        // 50 cents brings it in — and only while the bank's modulation plays.
        let dir = tempfile::tempdir().unwrap();
        let gens = vec![(gen::FREQ_VIB_LFO, cents(4.0))];
        let spread = |value: u8, bank: bool| {
            let mut p = one_zone(&dir, gens.clone());
            set(&mut p, param::BANK_MOD, bank as u8 as f32);
            wander(&run(&mut p, &[wheel(value), on(84)], 1.0))
        };
        assert!(spread(0, true) < 5.0, "{}", spread(0, true));
        assert!(spread(127, true) > 15.0, "{}", spread(127, true));
        assert!(spread(127, false) < 5.0, "{}", spread(127, false));
    }

    #[test]
    fn the_banks_mod_envelope_can_bend_the_pitch() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = one_zone(
            &dir,
            vec![
                (gen::MOD_ENV_TO_PITCH, 1200),
                (gen::DECAY_MOD_ENV, (1200.0 * 0.3f32.log2()) as i16),
                (gen::SUSTAIN_MOD_ENV, 1000),
            ],
        );
        let x = run(&mut p, &[on(60)], 1.2);
        let start = freq(&x[..2_400]);
        assert!(start > 150.0, "starts near an octave up: {start}");
        assert!((freq(&x[38_400..]) - 100.0).abs() < 2.0);
    }

    #[test]
    fn transpose_can_remap_the_keys_or_shift_the_pitch() {
        // Two zones: below key 64 the 100 Hz sine, from 64 up a 1 kHz one,
        // both rooted at 60. Up an octave from key 60, remapping lands in
        // the upper zone (2 kHz) and shifting stays in the lower (200 Hz).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.sf2");
        let mut lo = TZone::full(0, 60);
        lo.keys = (0, 63);
        let mut hi = TZone::full(1, 60);
        hi.keys = (64, 127);
        testing::write(
            &path,
            &[
                testing::looped_sine("lo", 48_000, 480, 40),
                testing::looped_sine("hi", 48_000, 48, 400),
            ],
            &[TPreset {
                name: "Split".into(),
                bank: 0,
                program: 0,
                zones: vec![lo, hi],
            }],
        )
        .unwrap();
        let pitch = |mode: f32| {
            let mut p = SoundFontPlayer::open(&path).unwrap();
            p.prepare(SR, 512);
            set(&mut p, param::TRANSPOSE, 12.0);
            set(&mut p, param::TRANSPOSE_MODE, mode);
            freq(&run(&mut p, &[on(60)], 0.5)[4_800..])
        };
        let remapped = pitch(0.0);
        assert!((remapped - 2_000.0).abs() < 20.0, "{remapped}");
        let shifted = pitch(1.0);
        assert!((shifted - 200.0).abs() < 2.0, "{shifted}");
    }

    #[test]
    fn the_preset_parameter_groups_its_presets_by_bank() {
        let (_d, p) = player();
        let preset = &p.params()[0];
        assert_eq!(
            preset.groups,
            [
                (0.0, "Bank 0".to_string()),
                (16_384.0, "Bank 128 · percussion".to_string())
            ]
        );
        assert_eq!(preset.group_of(16_384.0), Some(1));
    }

    #[test]
    fn a_chord_let_go_after_the_player_went_mono_ends() {
        for mode in [1.0, 2.0] {
            let (_dir, mut p) = player();
            let chord = [on(60), on(64), on(67)];
            let y = run(&mut p, &chord, 0.2);
            assert!(rms(&y) > 0.05);
            p.set_param(param::VOICE_MODE, mode);
            run(&mut p, &[off(60), off(64), off(67)], 0.5);
            assert_eq!(p.voices_active(), 0, "mode {mode}");
        }
    }

    #[test]
    fn a_note_that_sounds_goes_over_to_another_way_of_being_read_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let played = |first: Care, then: Care, key: u8| {
            let mut p = one_zone(&dir, Vec::new());
            set(&mut p, param::QUALITY, first as u8 as f32);
            run(&mut p, &[on(key)], 0.1);
            set(&mut p, param::QUALITY, then as u8 as f32);
            run(&mut p, &[], 0.1)
        };
        let usual = {
            let mut p = one_zone(&dir, Vec::new());
            run(&mut p, &[on(67)], 0.1);
            run(&mut p, &[], 0.1)
        };
        for care in Care::ALL {
            // As it would have been if it had been read so from its beginning, but
            // for the few samples in which the zone's own filter forgets.
            let after = played(Care::Best, care, 67);
            let before = played(care, care, 67);
            assert!(after[256..] == before[256..], "{care:?}");
            assert_eq!(after == usual, care == Care::Best, "{care:?}");
            // At the key it was recorded at it is a copy, whichever it is.
            assert!(played(care, care, 60) == played(Care::Best, Care::Best, 60));
        }
    }

    #[test]
    fn how_it_is_read_is_the_last_of_the_source_and_says_what_it_costs() {
        let (_dir, p) = player();
        let all = p.params();
        let quality = all.iter().find(|i| i.id == param::QUALITY).unwrap();
        assert_eq!(quality.section.as_deref(), Some("Source"));
        assert_eq!((quality.value, quality.default), (2.0, 2.0));
        assert_eq!(quality.listed()[0].1, "Vintage");
        assert_eq!(quality.choices[3].1, "Vintage");
    }
}
