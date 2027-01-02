//! **Another sound like this one**, played: as far as the knobs go by chance, it is
//! about as loud as the one it was, on that note and an octave over it.

use applause_dsp_shared as _;

use applause_dsp::another::{another, can};
use applause_dsp::{fm, make, synth, wavetable};
use applause_plugin::{BuiltinId, NoteEvent};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;

type Sets = Vec<(u32, f32)>;

/// Most of a second of a note: how loud, in dB.
fn played(id: BuiltinId, state: Option<&[u8]>, key: u8, sets: &[(u32, f32)]) -> f32 {
    let mut synth = make(id);
    for (id, v) in sets {
        synth.set_param(*id, *v);
    }
    if let Some(desk) = synth.takes_state().filter(|_| state.is_some()) {
        desk.put_state(state);
    }
    synth.prepare(RATE, BLOCK);
    let on = [NoteEvent::On { frame: 0, pitch: key, velocity: 0.8, channel: 0 }];
    let mut sum = 0.0f64;
    for k in 0..150 {
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        synth.process(&mut l, &mut r, if k == 0 { &on } else { &[] });
        sum += l.iter().chain(&r).map(|x| f64::from(*x).powi(2)).sum::<f64>();
    }
    assert!(sum.is_finite());
    (10.0 * (sum / (300 * BLOCK) as f64).max(1e-12).log10()) as f32
}

/// How much louder or softer each of every sound of `id` comes out.
fn off(id: BuiltinId, all: &[(String, Sets, Option<Vec<u8>>)]) -> Vec<(f32, String)> {
    assert!(can(id));
    let infos = make(id).params();
    let mut off: Vec<(f32, String)> = Vec::new();
    for (k, (sound, sets, state)) in all.iter().enumerate() {
        let state = state.as_deref();
        let key = if k % 2 == 0 { 48 } else { 60 };
        let was = played(id, state, key, sets);
        let at = |id: u32| {
            let set = sets.iter().rev().find(|s| s.0 == id).map(|s| s.1);
            set.or(infos.iter().find(|i| i.id == id).map(|i| i.default)).unwrap_or(0.0)
        };
        for seed in [7, 77] {
            let mut sets = sets.clone();
            sets.extend(another(id, state, &at, 1.0, seed));
            off.push((played(id, state, key, &sets) - was, format!("{sound} {seed}")));
        }
    }
    off.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = off.len();
    println!("{id:?}: {:.1} {:.1}", off[n / 20].0, off[n - n / 20 - 1].0);
    println!("{:?}\n{:?}", &off[..4], &off[n - 4..]);
    off
}

#[test]
fn what_comes_by_chance_is_about_as_loud_as_what_was_there() {
    let polys = synth::presets::all().iter().map(|p| (p.name.to_string(), p.sets.clone(), None));
    let fms = fm::presets().iter().map(|p| (p.name.to_string(), p.sets.clone(), None));
    let tables = wavetable::presets().iter();
    let tables = tables.map(|p| (p.name.to_string(), p.sets.clone(), p.state.clone()));
    for (id, all) in [
        (BuiltinId::PolySynth, polys.collect::<Vec<_>>()),
        (BuiltinId::Fm, fms.collect()),
        (BuiltinId::Wavetable, tables.collect()),
    ] {
        let off = off(id, &all);
        let far = off.iter().filter(|(by, _)| by.abs() > 6.0).count();
        assert!(far * 20 < off.len(), "{id:?}: {far} of {}", off.len());
        let (least, most) = (&off[0], &off[off.len() - 1]);
        assert!(least.0 > -24.0 && most.0 < 12.0, "{id:?}: {least:?} {most:?}");
    }
    assert!(!can(BuiltinId::Reverb));
}
