//! What the synth says to whoever has its sequences on screen.

use applause_plugin::{NoteEvent, Plugin};

use super::super::draw::{Drawing, Lane, Sequence, LANES};
use super::super::ChipSynth;

const SR: f32 = 48_000.0;
/// A sixtieth of a second, which is the tick there is at rest.
const TICK: usize = 800;

fn note(on: bool, pitch: u8) -> NoteEvent {
    match on {
        true => NoteEvent::On {
            frame: 0,
            pitch,
            velocity: 0.8,
            channel: 0,
        },
        false => NoteEvent::Off { frame: 0, pitch, channel: 0 },
    }
}

#[test]
fn the_step_that_sounds_is_told_to_whoever_looks_and_to_nobody_else() {
    let mut d = Drawing::default();
    *d.lane_mut(Lane::Arpeggio) = Sequence::of(&[0, 4, 7]).speed(2).repeat(0);
    *d.lane_mut(Lane::Volume) = Sequence::of(&[64, 40, 20, 10]);
    let mut s = ChipSynth::new();
    s.prepare(SR, TICK);
    s.load(&[], &d);
    let watch = s.watch().expect("something to look at");
    let (mut l, mut r) = ([0.0; TICK], [0.0; TICK]);
    let mut go = |s: &mut ChipSynth, notes: &[NoteEvent]| s.process(&mut l, &mut r, notes);

    go(&mut s, &[note(true, 60)]);
    go(&mut s, &[note(false, 60)]);
    (0..60).for_each(|_| go(&mut s, &[]));
    assert_eq!(watch.written(), 0, "nobody looked");

    watch.look(true, 0);
    go(&mut s, &[note(true, 60)]);
    (0..11).for_each(|_| go(&mut s, &[]));
    let mut seen = 0;
    let mut told: Vec<Vec<f32>> = Vec::new();
    watch.read(&mut seen, |r| told.push(r.to_vec()));
    let of = |told: &[Vec<f32>], lane: Lane| -> Vec<i32> {
        told.iter().map(|r| r[lane as usize] as i32).collect()
    };
    assert_eq!(told.len(), 12);
    assert_eq!(told[0].len(), LANES);
    // Two ticks a step, round and round; and one that ends stays at its end.
    let arpeggio = of(&told, Lane::Arpeggio);
    let mut steps = arpeggio.clone();
    steps.dedup();
    assert!(
        steps.windows(2).all(|w| w[1] == (w[0] + 1) % 3),
        "{steps:?}"
    );
    assert!(steps.len() >= 6, "{steps:?}");
    let volume = of(&told, Lane::Volume);
    assert_eq!(volume[volume.len() - 1], 3);
    assert!(volume.windows(2).all(|w| w[1] >= w[0]));
    // Nothing is drawn in these.
    assert!(of(&told, Lane::Pitch).iter().all(|s| *s == -1));

    // Silence says the same thing over and over, so that the window can rest.
    go(&mut s, &[note(false, 60)]);
    (0..60).for_each(|_| go(&mut s, &[]));
    told.clear();
    watch.read(&mut seen, |r| told.push(r.to_vec()));
    assert!(told[told.len() - 20..].iter().all(|r| *r == [-1.0; LANES]));
}
