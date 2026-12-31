//! **Old projects sound the same**, for the synth: bit for bit against the
//! code it had when it was one oscillator and one filter
//! (`before/synth.rs`), over a part with everything in it an instrument can
//! be sent, at any setting, and while any of them moves.

mod before;
mod measure;

use applause_dsp_shared as _;

use applause_plugin::{NoteEvent, NoteExpr, Plugin};
use before::SYNTH;

const SECONDS: f32 = 2.0;

/// What is played: single notes, chords, more notes at once than there are
/// voices, the same key again while it sounds, the pedal, the wheel, both kinds
/// of bend, and things this synth takes no notice of. Frames are counted from
/// the beginning.
fn part(rate: f32) -> Vec<NoteEvent> {
    let at = |seconds: f32| (seconds * rate) as u32;
    let mut out = Vec::new();
    let mut note = |from: f32, to: f32, pitch: u8, velocity: f32| {
        out.push(NoteEvent::On {
            frame: at(from),
            pitch,
            velocity,
            channel: 0,
        });
        out.push(NoteEvent::Off {
            frame: at(to),
            pitch,
            channel: 0,
        });
    };
    note(0.0, 0.12, 33, 1.0);
    note(0.1, 0.3, 57, 0.6);
    note(0.1001, 0.3, 64, 0.5);
    note(0.2, 0.22, 64, 1.0);
    note(0.35, 0.4, 108, 0.9);
    note(0.35, 0.4, 127, 0.9);
    for k in 0..20 {
        note(
            0.5 + k as f32 * 0.007,
            0.9,
            36 + 3 * k as u8,
            0.4 + 0.03 * k as f32,
        );
    }
    note(1.0, 1.1, 48, 0.8);
    note(1.05, 1.5, 55, 0.8);
    let mut say = |seconds: f32, what: fn(u32, f32) -> NoteEvent, v: f32| {
        out.push(what(at(seconds), v));
    };
    let bend = |frame, v: f32| NoteEvent::PitchBend {
        frame,
        value: v as i16,
        channel: 0,
    };
    let wheel = |frame, v: f32| NoteEvent::Cc {
        frame,
        controller: 1,
        value: v as u8,
        channel: 0,
    };
    let pedal = |frame, v: f32| NoteEvent::Cc {
        frame,
        controller: 64,
        value: v as u8,
        channel: 0,
    };
    for k in 0..30 {
        let k = k as f32;
        say(0.62 + k * 0.004, bend, 8191.0 * (k * 0.2).sin());
        say(1.05 + k * 0.004, wheel, k * 4.0);
        say(
            1.3 + k * 0.003,
            |frame, v| NoteEvent::Expression {
                frame,
                pitch: 55,
                which: NoteExpr::Tuning,
                value: v,
            },
            (k * 0.3).sin() * 3.0,
        );
        say(
            1.3 + k * 0.005,
            |frame, v| NoteEvent::Expression {
                frame,
                pitch: 55,
                which: NoteExpr::Modulation,
                value: v,
            },
            k / 29.0,
        );
        say(
            1.3 + k * 0.005,
            |frame, v| NoteEvent::ChannelPressure {
                frame,
                value: v as u8,
                channel: 0,
            },
            k * 4.0,
        );
    }
    say(0.85, bend, 0.0);
    say(1.02, pedal, 127.0);
    say(1.2, wheel, 0.0);
    say(1.7, pedal, 0.0);
    say(
        1.75,
        |frame, _| NoteEvent::ProgramChange { frame, program: 4, channel: 0 },
        0.0,
    );
    // Whatever was pushed at one sample stays in the order it was pushed.
    out.sort_by_key(NoteEvent::frame);
    out
}

fn moved(e: NoteEvent, back: u32) -> NoteEvent {
    let mut e = e;
    match &mut e {
        NoteEvent::On { frame, .. }
        | NoteEvent::Off { frame, .. }
        | NoteEvent::Cc { frame, .. }
        | NoteEvent::PitchBend { frame, .. }
        | NoteEvent::ProgramChange { frame, .. }
        | NoteEvent::ChannelPressure { frame, .. }
        | NoteEvent::Expression { frame, .. }
        | NoteEvent::Mark { frame, .. }
        | NoteEvent::Slur { frame, .. }
        | NoteEvent::Length { frame, .. }
        | NoteEvent::Lift { frame, .. } => *frame -= back,
    }
    e
}

/// Play the part through `p` in `blocks`, `before` being called at the start of
/// each with its number.
fn play(
    p: &mut dyn Plugin,
    rate: f32,
    blocks: &[usize],
    mut before: impl FnMut(&mut dyn Plugin, usize),
) -> Vec<f32> {
    let part = part(rate);
    let n = (SECONDS * rate) as usize;
    let (mut l, mut r) = (vec![0.5; n], vec![0.5; n]);
    let (mut from, mut next) = (0, 0);
    for (k, len) in blocks.iter().cycle().enumerate() {
        before(p, k);
        let to = (from + len).min(n);
        let here = part[next..]
            .iter()
            .take_while(|e| (e.frame() as usize) < to)
            .count();
        let notes: Vec<_> = part[next..next + here]
            .iter()
            .map(|e| moved(*e, from as u32))
            .collect();
        next += here;
        p.process(&mut l[from..to], &mut r[from..to], &notes);
        from = to;
        if from == n {
            break;
        }
    }
    l.extend(r);
    l
}

fn old() -> Box<dyn Plugin> {
    SYNTH.1()
}

fn new() -> Box<dyn Plugin> {
    applause_dsp::make(SYNTH.0)
}

#[track_caller]
fn same(was: &[f32], is: &[f32], what: std::fmt::Arguments<'_>) {
    assert!(
        measure::peak(was) > 1e-4,
        "{what}: there is nothing to compare"
    );
    let off = was
        .iter()
        .zip(is)
        .position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(
        off,
        None,
        "{what}: {:?} is now {:?}",
        off.map(|k| was[k]),
        off.map(|k| is[k])
    );
}

/// Blocks that are not all as long as each other.
const UNEVEN: [usize; 6] = [512, 64, 128, 1, 333, 480];

#[test]
fn what_stands_still_is_what_it_was() {
    let sets: &[&[(u32, f32)]] = &[
        &[],
        // A pluck: every envelope short, the filter swept.
        &[
            (0, 2.0),
            (2, 0.1),
            (3, 0.0),
            (5, 300.0),
            (7, 4.0),
            (8, 4.0),
            (10, 0.08),
        ],
        // A pad: slow, wobbling, thin.
        &[
            (0, 4.0),
            (1, 0.4),
            (4, 1.5),
            (14, 0.15),
            (15, 0.7),
            (17, 1.5),
        ],
        &[(0, 3.0), (6, 1.0), (13, 4.0), (16, 1.0), (15, 20.0)],
        &[(0, 0.0), (5, 18_000.0), (7, 18.0), (3, 1.0)],
        &[
            (1, 2.0),
            (2, 2.0),
            (4, 3.0),
            (9, 2.0),
            (11, 1.0),
            (12, 3.0),
            (8, 6.0),
        ],
    ];
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        for set in sets {
            let [was, is] = [old(), new()].map(|mut p| {
                p.prepare(rate, 512);
                for &(id, v) in *set {
                    p.set_param(id, v);
                }
                play(&mut *p, rate, &UNEVEN, |_, _| {})
            });
            same(&was, &is, format_args!("{set:?} at {rate}"));
        }
    }
}

/// How a parameter moves, from 0 to 1 and back, before block `k`.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// Somewhere new every few blocks: held points, an undo, a preset.
    Steps,
    /// A little every block, with a rest now and then: a line in a lane.
    Ramps,
}

impl Way {
    fn at(self, k: usize, knob: usize) -> f32 {
        match self {
            Way::Steps => ((k / (5 + knob)) * (37 + knob) % 101) as f32 / 100.0,
            Way::Ramps if k % 90 > 70 => 0.4,
            Way::Ramps => (k as f32 * 0.011 * (knob + 1) as f32).fract(),
        }
    }
}

/// Every parameter there was, each alone and then all of them together, over a
/// sound with every part of the synth at work.
#[test]
fn what_moves_is_what_it_was() {
    const BUSY: [(u32, f32); 7] = [
        (5, 800.0),
        (7, 3.0),
        (8, 2.0),
        (13, 1.0),
        (15, 4.0),
        (16, 0.3),
        (17, 0.5),
    ];
    let knobs = old().params();
    let each = knobs.iter().map(std::slice::from_ref);
    for moves in each.chain([&knobs[..]]) {
        for base in [&[][..], &BUSY] {
            for blocks in [&[64][..], &[256], &[256, 64, 333, 1, 512]] {
                for way in [Way::Steps, Way::Ramps] {
                    let [was, is] = [old(), new()].map(|mut p| {
                        p.prepare(48_000.0, 512);
                        for &(id, v) in base {
                            p.set_param(id, v);
                        }
                        play(&mut *p, 48_000.0, blocks, |p, k| {
                            for (i, info) in moves.iter().enumerate() {
                                p.set_param(info.id, info.at(way.at(k, i)));
                            }
                        })
                    });
                    let names: Vec<_> = moves.iter().map(|m| &m.name).collect();
                    same(&was, &is, format_args!("{names:?}, {way:?}, {blocks:?}"));
                }
            }
        }
    }
}

/// Stopped in the middle, started again, and prepared for another rate while
/// it sounds.
#[test]
fn stopped_and_prepared_again_it_is_what_it_was() {
    let [was, is] = [old(), new()].map(|mut p| {
        p.prepare(44_100.0, 512);
        p.set_param(4, 0.8);
        play(&mut *p, 44_100.0, &[256], |p, k| match k {
            100 => p.all_notes_off(),
            150 => p.prepare(48_000.0, 256),
            _ => {}
        })
    });
    same(&was, &is, format_args!("stopped"));
}

/// A knob let go of leaves nothing behind it: once it has arrived, what moves
/// lands at once again.
#[test]
fn after_a_hand_has_been_on_it_a_lane_lands_as_it_did() {
    let knobs = old().params();
    let [was, is] = [(old(), false), (new(), true)].map(|(mut p, by_hand)| {
        p.prepare(48_000.0, 512);
        let mut quiet = [0.0; 512];
        p.process(&mut quiet, &mut [0.0; 512], &[]);
        for k in &knobs {
            match by_hand {
                true => p.turn(k.id, k.at(0.7)),
                false => p.set_param(k.id, k.at(0.7)),
            }
        }
        for _ in 0..40 {
            p.process(&mut quiet, &mut [0.0; 512], &[]);
        }
        play(&mut *p, 48_000.0, &[256], |p, k| {
            for (i, info) in knobs.iter().enumerate() {
                p.set_param(info.id, info.at(Way::Ramps.at(k, i)));
            }
        })
    });
    same(&was, &is, format_args!("after a hand"));
}

/// Every parameter it had is there under its number, named the same, starting
/// where it did. What it can be is the same too, but for how long the envelopes
/// may take, which is longer now: a controller bound to one of those before has
/// the range it was bound with. And a release is put back to what a new one has.
#[test]
fn every_knob_is_where_it_was() {
    let now = new().params();
    for was in old().params() {
        let is = now.iter().find(|p| p.id == was.id);
        let is = is.unwrap_or_else(|| panic!("it lost {}", was.name));
        assert_eq!(is.name, was.name);
        assert_eq!((is.value, is.min), (was.value, was.min), "{}", was.name);
        match was.id {
            1 | 2 | 4 | 9 | 10 | 12 => assert!(is.max >= 10.0, "{}", was.name),
            _ => assert_eq!(is.max, was.max, "{}", was.name),
        }
        let rest = if was.id == 4 { 0.05 } else { was.default };
        assert_eq!(is.default, rest, "{}", was.name);
        assert_eq!((is.stepped, is.logarithmic), (was.stepped, was.logarithmic));
    }
    let mut ids: Vec<u32> = now.iter().map(|p| p.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), now.len(), "two parameters of one number");
}

/// Nanoseconds a sample with `voices` notes held, the best of a few runs.
fn cost(p: &mut dyn Plugin, voices: u8) -> f64 {
    p.prepare(48_000.0, 512);
    let on: Vec<_> = (0..voices)
        .map(|k| NoteEvent::On {
            frame: 0,
            pitch: 40 + 3 * k,
            velocity: 0.8,
            channel: 0,
        })
        .collect();
    let (mut l, mut r) = ([0.0; 512], [0.0; 512]);
    p.process(&mut l, &mut r, &on);
    let mut best = f64::MAX;
    for _ in 0..8 {
        let began = measure::clock::now();
        for _ in 0..20 {
            p.process(&mut l, &mut r, &[]);
        }
        best = best.min(began.elapsed().as_nanos() as f64 / (20.0 * 512.0));
        std::hint::black_box((&l, &r));
    }
    best
}

/// Read it from `CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp
/// --test synth_unchanged -- --nocapture cost`.
#[test]
fn what_it_costs_is_no_more_than_it_was() {
    let sets: [(&str, &[(u32, f32)]); 3] = [
        ("as it comes", &[]),
        ("swept", &[(8, 3.0), (10, 2.0), (11, 0.5)]),
        (
            "with everything",
            &[(0, 4.0), (8, 3.0), (10, 2.0), (16, 0.2), (17, 1.0)],
        ),
    ];
    for (name, set) in sets {
        for voices in [0, 1, 16] {
            let [was, is] = [old(), new()].map(|mut p| {
                for &(id, v) in set {
                    p.set_param(id, v);
                }
                cost(&mut *p, voices)
            });
            println!("cost: {name}, {voices} notes: {was:.1} ns a sample before, {is:.1} now");
            assert!(
                is < was * 1.5 + 10.0,
                "{name}, {voices}: {was} and now {is}"
            );
        }
    }
}
