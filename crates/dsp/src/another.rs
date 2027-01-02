//! **Another sound like this one**, of a synthesiser that can think of one:
//! its knobs are turned a little by chance ([`crate::synth::vary`],
//! [`crate::fm::vary`], [`crate::wavetable::vary`]), and then it is played, so
//! that it comes out about as loud as the one before. What is twice as loud
//! always seems the better one, and what is silent is of no use.

use applause_plugin::{BuiltinId, NoteEvent, ParamInfo};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;
/// The note it is tried on, and for how many blocks: about half a second.
const KEY: u8 = 48;
const BLOCKS: usize = 96;
/// How far off one may be, in dB, before another is looked for, and how many are.
const FAR: f32 = 9.0;
const TRIES: u32 = 4;

/// Whether `id` can.
pub fn can(id: BuiltinId) -> bool {
    vary_of(id).is_some()
}

type Vary = fn(&dyn Fn(u32) -> f32, f32, u32) -> Vec<(u32, f32)>;

/// How it does it, and the knob for how loud it is: whether that is in dB.
fn vary_of(id: BuiltinId) -> Option<(Vary, u32, bool)> {
    Some(match id {
        BuiltinId::PolySynth => (crate::synth::vary, crate::synth::param::LEVEL, false),
        BuiltinId::Fm => (crate::fm::vary, crate::fm::params::VOLUME, true),
        BuiltinId::Wavetable => (crate::wavetable::vary, crate::wavetable::params::VOLUME, true),
        _ => return None,
    })
}

/// What to put which knobs at, the others being where `at` says, and what it keeps
/// besides them being `state`. `much` is how far they may go, 0 to 1, and another
/// `seed` is another sound. Takes some thirty milliseconds.
pub fn another(
    id: BuiltinId,
    state: Option<&[u8]>,
    at: &dyn Fn(u32) -> f32,
    much: f32,
    seed: u32,
) -> Vec<(u32, f32)> {
    let Some((vary, volume, in_db)) = vary_of(id) else {
        return Vec::new();
    };
    let infos = crate::make(id).params();
    let was = loudness(id, state, &infos, at, &[]);
    let mut best: Option<(f32, Vec<(u32, f32)>)> = None;
    for k in 0..TRIES {
        let sets = vary(at, much, seed.wrapping_add(k.wrapping_mul(0x9e37_79b9)));
        let off = loudness(id, state, &infos, at, &sets) - was;
        if best.as_ref().is_none_or(|(b, _)| off.abs() < b.abs()) {
            best = Some((off, sets));
        }
        // One that was silent, which a bass drum can be on this note, says nothing.
        if off.abs() < FAR || was < -80.0 {
            break;
        }
    }
    let Some((off, mut sets)) = best else {
        return Vec::new();
    };
    let info = infos.iter().find(|p| p.id == volume);
    if let Some(info) = info.filter(|_| off.abs() > 1.0 && was > -80.0) {
        let by = -off.clamp(-FAR, FAR);
        let to = match in_db {
            true => at(volume) + by,
            false => at(volume) * 10f32.powf(by / 20.0),
        };
        sets.push((volume, to.clamp(info.min, info.max)));
    }
    sets
}

/// How loud a note is, in dB.
fn loudness(
    id: BuiltinId,
    state: Option<&[u8]>,
    infos: &[ParamInfo],
    at: &dyn Fn(u32) -> f32,
    sets: &[(u32, f32)],
) -> f32 {
    let mut plugin = crate::make(id);
    for p in infos {
        let set = sets.iter().find(|s| s.0 == p.id).map(|s| s.1);
        let to = set.unwrap_or(at(p.id));
        if to != p.default {
            plugin.set_param(p.id, to);
        }
    }
    if let Some(desk) = plugin.takes_state().filter(|_| state.is_some()) {
        desk.put_state(state);
    }
    plugin.prepare(RATE, BLOCK);
    let strike = [NoteEvent::On {
        frame: 0,
        pitch: KEY,
        velocity: 0.8,
        channel: 0,
    }];
    let mut sum = 0.0f64;
    for k in 0..BLOCKS {
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        plugin.process(&mut l, &mut r, if k == 0 { &strike } else { &[] });
        sum += l.iter().chain(&r).map(|x| f64::from(*x).powi(2)).sum::<f64>();
    }
    let mean = sum / (2 * BLOCKS * BLOCK) as f64;
    (10.0 * mean.max(1e-12).log10()) as f32
}
