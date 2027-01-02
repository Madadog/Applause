//! **The notes that are heard in a voice that sings words**, with all that is in one
//! besides its notes: consonants, a waver, and the way from one note to the next.

mod speaking;

use applause_dsp_shared as _;

use applause_dsp::tune::hand::{voice, Voice};
use speaking::*;

/// When, for how long, which key and what is sung.
const LONG: &[Sung] = &[
    Sung(0.5, 0.45, 60, "dai-"),
    Sung(1.0, 0.45, 57, "sy"),
    Sung(1.5, 0.9, 53, "bell"),
    Sung(2.6, 0.3, 55, "stop"),
    Sung(3.0, 0.5, 62, "mine"),
    Sung(3.5, 1.0, 64, "ah"),
];
/// The same kind of thing as fast as somebody raps or runs.
const QUICK: &[Sung] = &[
    Sung(0.5, 0.11, 60, "ta"),
    Sung(0.625, 0.11, 62, "ka"),
    Sung(0.75, 0.11, 64, "ta"),
    Sung(0.875, 0.11, 60, "pa"),
    Sung(1.0, 0.07, 57, "la"),
    Sung(1.083, 0.07, 60, "la"),
    Sung(1.166, 0.07, 64, "la"),
    Sung(1.25, 0.4, 62, "la"),
    Sung(2.0, 0.06, 60, "ta"),
    Sung(2.3, 0.05, 64, "ba"),
];

fn heard(notes: &[Sung]) -> Voice {
    let stage = Stage { long: 5.0, ..Stage::default() };
    let y = stage.play(&[(applause_dsp::speech::params::param::MODE, 1.0)], notes);
    voice(&[&y], stage.rate as f32)
}

/// Each that is sung is one that can be taken hold of, and there is little else.
fn are_there(name: &str, notes: &[Sung]) {
    let v = heard(notes);
    for Sung(at, long, key, mark) in notes {
        let middle = at + 0.5 * long;
        let here: Vec<_> = v.notes.iter().filter(|n| n.from <= middle && middle < n.to).collect();
        assert!(here.len() == 1, "{name}: {mark} at {at} is {here:?}");
        let off = (here[0].pitch - f32::from(*key)).abs();
        // One of less than a tenth of a second is hardly there before it goes on.
        let near = if *long < 0.08 { 1.0 } else { 0.5 };
        assert!(off < near, "{name}: {mark} at {at} is heard at {}", here[0].pitch);
    }
    let (found, sung) = (v.notes.len(), notes.len());
    assert!(found <= sung + sung / 5, "{name}: {found} notes for {sung}: {:#?}", v.notes);
    for two in v.notes.windows(2) {
        assert!(two[0].to <= two[1].from + 0.01, "{name}: one over the other: {two:?}");
        for n in two {
            assert!(n.to - n.from > 0.04, "{name}: a splinter: {two:?}");
        }
    }
}

#[test]
fn the_notes_of_a_slow_song_are_heard() {
    are_there("slow", LONG);
}

#[test]
fn and_those_of_a_quick_one() {
    are_there("quick", QUICK);
}
