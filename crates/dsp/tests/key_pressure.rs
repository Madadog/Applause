//! **One key pressed harder** does to its note what the whole keyboard's
//! pressure does: every built-in instrument that listens to channel pressure
//! hears a note's own as well, and one that does not is not moved by it.

use applause_dsp_shared as _;

use applause_dsp::{modular, shelf, spectral, strings, synth, winds};
use applause_plugin::{BuiltinId, NoteEvent, NoteExpr, EVERY_CHANNEL, MAX_BLOCK};

const RATE: f32 = 48_000.0;
/// The sounds of each instrument that are looked at.
const MOST: usize = 24;

type Sets = Vec<(u32, f32)>;

fn sounds(id: BuiltinId) -> Vec<Sets> {
    match id {
        BuiltinId::PolySynth => synth::presets::all().iter().map(|p| p.sets.clone()).collect(),
        BuiltinId::Strings => strings::instruments::INSTRUMENTS.iter().map(|i| i.params()).collect(),
        BuiltinId::Winds => winds::instruments::INSTRUMENTS.iter().map(|i| i.params()).collect(),
        BuiltinId::Modular => modular::presets::all().iter().map(|p| p.sets.clone()).collect(),
        BuiltinId::Spectral => spectral::presets::PRESETS.iter().map(|p| p.sets.clone()).collect(),
        _ => shelf::presets(id).iter().map(|p| p.sets.clone()).collect(),
    }
}

/// A note of `id` with `pressed` said a moment into it.
fn played(id: BuiltinId, sets: &Sets, pressed: Option<NoteEvent>) -> Vec<f32> {
    let mut p = applause_dsp::make(id);
    p.prepare(RATE, MAX_BLOCK);
    sets.iter().for_each(|(param, v)| p.set_param(*param, *v));
    let (mut l, mut r) = ([0.0; MAX_BLOCK], [0.0; MAX_BLOCK]);
    let on = NoteEvent::On {
        frame: 0,
        pitch: 57,
        velocity: 0.8,
        channel: 0,
    };
    let mut out = Vec::new();
    for block in 0..40 {
        (l.fill(0.0), r.fill(0.0));
        let said = match block {
            0 => Some(on),
            4 => pressed,
            _ => None,
        };
        p.process(&mut l, &mut r, said.as_slice());
        out.extend_from_slice(&l);
    }
    out
}

fn differ(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).any(|(a, b)| (a - b).abs() > 1e-4)
}

/// How many sounds of `id` pressure moves, each of which a key's own moves too.
fn moved(id: BuiltinId) -> usize {
    let whole = NoteEvent::ChannelPressure {
        frame: 0,
        value: 127,
        channel: EVERY_CHANNEL,
    };
    let key = |pitch| NoteEvent::Expression {
        frame: 0,
        pitch,
        which: NoteExpr::Pressure,
        value: 1.0,
    };
    let mut count = 0;
    for (n, sets) in sounds(id).iter().enumerate().take(MOST) {
        let plain = played(id, sets, None);
        if differ(&plain, &played(id, sets, None)) {
            // No two times it is played are the same.
            continue;
        }
        let by_all = differ(&plain, &played(id, sets, Some(whole)));
        let by_key = differ(&plain, &played(id, sets, Some(key(57))));
        assert_eq!(by_all, by_key, "{id:?}, sound {n}");
        assert!(!differ(&plain, &played(id, sets, Some(key(58)))), "{id:?}: another key's");
        count += usize::from(by_all);
    }
    count
}

#[test]
fn a_key_pressed_harder_is_heard_where_the_keyboards_pressure_is() {
    let all = [
        BuiltinId::PolySynth,
        BuiltinId::Fm,
        BuiltinId::Wavetable,
        BuiltinId::Sampler,
        BuiltinId::Spectral,
        BuiltinId::Modular,
        BuiltinId::Strings,
        BuiltinId::Winds,
        BuiltinId::Machinery,
        BuiltinId::Retro,
        BuiltinId::ElectricPiano,
        BuiltinId::Organ,
    ];
    let counts: Vec<_> = all.map(|id| (id, moved(id))).into();
    println!("{counts:?}");
    let heard = [
        BuiltinId::PolySynth,
        BuiltinId::Wavetable,
        BuiltinId::Strings,
        BuiltinId::Winds,
        BuiltinId::Machinery,
    ];
    for id in heard {
        assert!(counts.iter().any(|c| c.0 == id && c.1 > 0), "{id:?}: {counts:?}");
    }
}
