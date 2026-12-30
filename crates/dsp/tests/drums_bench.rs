//! **What the drum machine costs.** A table to read, and one loose limit that
//! always runs.
//!
//! The table is ignored by default and means nothing unoptimised:
//!
//! ```text
//! CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp \
//!     --test drums_bench -- --ignored --nocapture --test-threads=1
//! ```

use applause_dsp_shared as _;

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::drums::{kits::KITS, param, DrumMachine, Slot, INFO};
use applause_dsp::soundfont::{testing, SoundFontPlayer};
use applause_dsp::PolySynth;
use applause_music::Piece;
use applause_plugin::{NoteEvent, Plugin};

const SR: f32 = 48_000.0;
const BLOCK: usize = 256;

fn on(pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity: 0.9,
        channel: 0,
    }
}

/// Nanoseconds a sample over `blocks`, with `events(block)` played into it.
/// The best of several, because the question is what it costs and not what else
/// the computer is doing.
fn cost(
    make: &dyn Fn() -> Box<dyn Plugin>,
    blocks: usize,
    events: &dyn Fn(usize) -> Vec<NoteEvent>,
) -> f64 {
    let script: Vec<_> = (0..blocks).map(events).collect();
    (0..match blocks {
        STRIKE => 25,
        _ => 4,
    })
        .map(|_| {
            let mut p = make();
            p.prepare(SR, BLOCK);
            let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
            let t = clock::now();
            for notes in &script {
                p.process(&mut l, &mut r, notes);
                std::hint::black_box((&l, &r));
            }
            t.elapsed().as_nanos() as f64 / (blocks * BLOCK) as f64
        })
        .fold(f64::MAX, f64::min)
}

/// A machine whose every drum rings five times as long, so that a voice is
/// sounding for as long as it is being timed.
fn ringing(kit: f32) -> DrumMachine {
    let mut d = DrumMachine::new();
    d.set_param(param::KIT, kit);
    d.set_param(param::DECAY, 500.0);
    d
}

/// Sixteen different drums.
const SIXTEEN: [u8; 16] = [
    36, 35, 38, 40, 39, 46, 41, 47, 50, 49, 51, 57, 56, 54, 64, 81,
];

/// Blocks in the first quarter of a second of a strike.
const STRIKE: usize = 47;
const LEFT_TO_RING: usize = 750;

const BUDGET: f64 = 1e9 / SR as f64;

#[test]
#[ignore = "a benchmark; see the top of the file"]
fn what_it_costs() {
    let silent = |_: usize| Vec::new();
    println!("one sample at 48 kHz is {BUDGET:.0} ns");
    println!("\nnothing playing, ns/sample:");
    let idle = |make: &dyn Fn() -> Box<dyn Plugin>| cost(make, 2_000, &silent);
    println!("  drum machine {:6.2}", idle(&|| Box::new(ringing(17.0))));
    println!(
        "  poly synth   {:6.2}",
        idle(&|| Box::new(PolySynth::new()))
    );

    // What every voice shares: the room, the glue, the volume. Two kicks less
    // one kick is a voice; one kick less a voice is the rest.
    let kicks = |notes: &'static [u8]| {
        let hit = move |b: usize| match b {
            0 => notes.iter().copied().map(on).collect(),
            _ => vec![],
        };
        cost(&|| Box::new(ringing(0.0)), STRIKE, &hit)
    };
    let (one, two) = (kicks(&[36]), kicks(&[36, 35]));
    let bus = 2.0 * one - two;
    println!("\nthe room and the rest of the bus: {bus:.0} ns/sample");

    println!("\none voice and no bus, ns/sample by model:");
    let (mut worst, mut rung) = (Vec::new(), Vec::new());
    for info in &INFO {
        // Slots that share their models need timing once.
        if matches!(
            info.slot,
            Slot::Kick2
                | Slot::Snare2
                | Slot::ClosedHat
                | Slot::MidTom
                | Slot::HighTom
                | Slot::Splash
        ) {
            continue;
        }
        let mut ours = Piece::ALL.iter().filter(|p| Slot::of(**p) == info.slot);
        let note = ours.next().unwrap().gm();
        let mut line = format!("  {:12}", info.name);
        for (m, name) in info.models.iter().enumerate().skip(1) {
            let make = || -> Box<dyn Plugin> {
                let mut d = ringing(0.0);
                d.set_param(param::of(info.slot, param::MODEL), m as f32);
                Box::new(d)
            };
            let ns = cost(&make, STRIKE, &|b| match b {
                0 => vec![on(note)],
                _ => vec![],
            }) - bus;
            line += &format!(" {name} {ns:.0},");
            worst.push((ns, format!("{} {name}", info.name)));
            // And over four seconds, most of which is tail: this is where
            // something that fades for ever turns into denormals.
            let ns = cost(&make, LEFT_TO_RING, &|b| match b {
                0 => vec![on(note)],
                _ => vec![],
            });
            rung.push((ns, format!("{} {name}", info.name)));
        }
        println!("{}", line.trim_end_matches(','));
    }
    for (what, list) in [("dearest", &mut worst), ("left to ring", &mut rung)] {
        list.sort_by(|a, b| b.0.total_cmp(&a.0));
        let top: Vec<_> = list[..6]
            .iter()
            .map(|(ns, n)| format!("{n} {ns:.0}"))
            .collect();
        println!("  {what}: {}", top.join(", "));
    }

    println!("\nsixteen at once, ns/sample (and of real time):");
    let chord = |b: usize| match b % 60 {
        0 => SIXTEEN.map(on).to_vec(),
        _ => vec![],
    };
    for kit in &KITS {
        let ns = cost(&|| Box::new(ringing(kit.id as f32)), 180, &chord);
        println!("  {:14} {ns:6.0}  {:5.2} %", kit.name, 100.0 * ns / BUDGET);
    }

    println!("\na busy beat at 120, ns/sample (and of real time):");
    for kit in &KITS {
        let make = || -> Box<dyn Plugin> {
            let mut d = DrumMachine::new();
            d.set_param(param::KIT, kit.id as f32);
            Box::new(d)
        };
        // Two bars, of which the first fills the room.
        let ns = cost(&make, 750, &busy);
        println!("  {:14} {ns:6.0}  {:5.2} %", kit.name, 100.0 * ns / BUDGET);
    }

    let held = |b: usize| match b {
        0 => (48..64).map(on).collect(),
        _ => vec![],
    };
    let ns = cost(&|| Box::new(PolySynth::new()), 180, &held);
    println!(
        "  {:14} {ns:6.0}  {:5.2} %",
        "PolySynth",
        100.0 * ns / BUDGET
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bank.sf2");
    testing::basic(&path).unwrap();
    let ns = cost(
        &|| Box::new(SoundFontPlayer::open(&path).unwrap()),
        180,
        &held,
    );
    println!(
        "  {:14} {ns:6.0}  {:5.2} %",
        "SoundFont",
        100.0 * ns / BUDGET
    );
}

/// Sixteenths on the ride and the hats, a kick and a snare, a tom fill at the
/// end and a crash at the top: a sixteenth is 23.4 blocks.
fn busy(block: usize) -> Vec<NoteEvent> {
    let at = |step: usize| (step as f64 * 23.4375) as usize;
    let step = (block as f64 / 23.4375).ceil() as usize;
    if at(step) != block {
        return vec![];
    }
    let mut notes = vec![if step % 4 == 2 { 46 } else { 42 }, 51];
    match step % 16 {
        0 => notes.extend([36, 49]),
        4 | 12 => notes.push(38),
        3 | 6 | 10 => notes.push(36),
        13 => notes.push(48),
        14 => notes.push(45),
        15 => notes.extend([41, 38]),
        _ => {}
    }
    notes.into_iter().map(on).collect()
}

/// Sixteen drums ringing at once in the dearest kit, unoptimised, in less than
/// the time they take to play; and with nothing ringing, next to nothing. The
/// limits are several times what was measured: they are here to catch a
/// mistake, not a slow afternoon.
#[test]
fn it_keeps_up_and_it_rests() {
    let chord = |b: usize| match b % 60 {
        0 => SIXTEEN.map(on).to_vec(),
        _ => vec![],
    };
    let crowd = cost(&|| Box::new(ringing(17.0)), 120, &chord);
    println!("{:.1} % of real time, unoptimised", 100.0 * crowd / BUDGET);
    assert!(crowd < BUDGET, "{crowd:.0} ns of {BUDGET:.0}");
    // And the dearest kind of kit there is on a beat with something on every
    // sixteenth. Measured at 2 % optimised.
    let beat = cost(
        &|| {
            let mut d = DrumMachine::new();
            d.set_param(param::KIT, 21.0);
            Box::new(d)
        },
        375,
        &busy,
    );
    println!("{:.1} % for a struck one", 100.0 * beat / BUDGET);
    assert!(beat < BUDGET / 2.0, "{beat:.0} ns of {BUDGET:.0}");
    let idle = cost(&|| Box::new(ringing(17.0)), 2_000, &|_| Vec::new());
    assert!(idle < BUDGET / 100.0, "{idle:.1} ns for nothing");
}
