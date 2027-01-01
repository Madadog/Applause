//! **Sounds that are alike, among real ones**: the drums of every kit there is, each put
//! beside those of all the others; and the key of chords on a synth.

use applause_dsp_shared as _;

use applause_dsp::drums::{kits::KITS, param, DrumMachine};
use applause_dsp::likeness::{key, Key, Like};
use applause_dsp::synth::PolySynth;
use applause_plugin::{NoteEvent, Plugin};

const RATE: f32 = 48_000.0;

fn played(p: &mut dyn Plugin, notes: &[(usize, u8)], blocks: usize) -> Vec<f32> {
    let mut out = Vec::new();
    for block in 0..blocks {
        let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
        let on = |&(_, pitch): &(usize, u8)| NoteEvent::On { frame: 0, pitch, velocity: 0.8, channel: 0 };
        let mut events = Vec::new();
        if notes.iter().any(|n| n.0 == block) {
            p.all_notes_off();
        }
        events.extend(notes.iter().filter(|n| n.0 == block).map(on));
        p.process(&mut l, &mut r, &events);
        out.extend(l.iter().zip(r).map(|(l, r)| (l + r) * 0.5));
    }
    out
}

#[test]
fn most_drums_are_nearest_to_the_same_drum_of_another_kit() {
    let drums = [("kick", 36), ("snare", 38), ("clap", 39), ("hat", 42), ("open", 46), ("tom", 45)];
    let mut all = Vec::new();
    for kit in KITS {
        for (what, note) in drums {
            let mut d = DrumMachine::new();
            d.prepare(RATE, 512);
            d.set_param(param::KIT, kit.id as f32);
            if let Some(like) = Like::of(&played(&mut d, &[(0, note)], 150), RATE) {
                all.push((kit.id, what, like));
            }
        }
    }
    let (mut right, mut wrong) = (0, Vec::new());
    for (kit, what, like) in &all {
        let others = all.iter().filter(|o| o.0 != *kit);
        let near = others.min_by(|a, b| like.from(&a.2).total_cmp(&like.from(&b.2))).unwrap();
        match near.1 == *what {
            true => right += 1,
            false => wrong.push(format!("{what} of {kit} is a {} of {}", near.1, near.0)),
        }
    }
    println!("{right} of {}: {wrong:#?}", all.len());
    assert!(right * 10 >= all.len() * 8, "{right} of {}: {wrong:#?}", all.len());
}

#[test]
fn chords_on_a_synth_are_in_their_key() {
    for root in [0u8, 3, 7, 10] {
        let chord = |at: usize, up: u8, minor: bool| {
            let base = 48 + root + up;
            [(at, base), (at, base + if minor { 3 } else { 4 }), (at, base + 7)]
        };
        // I vi IV V, and i VI iv v.
        let major = [chord(0, 0, false), chord(40, 9, true), chord(80, 5, false), chord(120, 7, false)];
        let minor = [chord(0, 0, true), chord(40, 8, false), chord(80, 5, true), chord(120, 7, true)];
        for (notes, is_minor) in [(major, false), (minor, true)] {
            let mut p = PolySynth::new();
            p.prepare(RATE, 512);
            let x = played(&mut p, notes.as_flattened(), 170);
            let got = key(&x, RATE).expect("it has a key");
            let want = Key { root, minor: is_minor };
            assert_eq!(got.apart(want), 0, "{got:?} for {want:?}");
        }
    }
}
