//! **The machinery does not allocate on the audio thread**, and says what it
//! costs.
//!
//! Its own binary, because it installs a counting global allocator. The costs
//! are tables, and limits that always run:
//!
//! ```text
//! cargo test -p applause-dsp --test machinery_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::machinery::params::param as p;
use applause_dsp::machinery::works::Kind;
use applause_dsp::machinery::{make, presets};
use applause_plugin::{NoteEvent, NoteExpr, SongPosition};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const BLOCK: usize = 256;
const RATE: f32 = 48_000.0;

fn on(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame,
        pitch,
        velocity: 0.8,
        channel: 0,
    }
}

fn cc(controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame: 7,
        controller,
        value,
        channel: 0,
    }
}

fn song(at: i64) -> SongPosition {
    SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample: at,
        beat: at as f64 / 24_000.0,
        tempo: 120.0,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
        looping: None,
    }
}

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut p = make();
    p.prepare(RATE, BLOCK);
    let watch = p.watch().unwrap();
    watch.look(true, 0);
    let infos = p.params();
    let hand: Vec<NoteEvent> = (0..40).map(|k| on(k * 3, 30 + 2 * k as u8)).collect();
    let every: Vec<NoteEvent> = (0..128).map(|k| on(0, k)).collect();
    let up: Vec<NoteEvent> = (0..128)
        .map(|pitch| NoteEvent::Off { frame: 9, pitch, channel: 0 })
        .collect();
    let bends = [
        NoteEvent::PitchBend {
            frame: 1,
            value: 5_000,
            channel: 0,
        },
        NoteEvent::Expression {
            frame: 3,
            pitch: 60,
            which: NoteExpr::Tuning,
            value: 1.5,
        },
        cc(1, 90),
        cc(11, 60),
        cc(64, 127),
    ];
    let let_go = [cc(64, 0), cc(1, 0), cc(11, 127)];
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    for preset in presets() {
        let ((), report) = count_allocs(|| {
            for &(id, v) in &preset.sets {
                p.set_param(id, v);
            }
            for block in 0..40 {
                let events: &[NoteEvent] = match block {
                    0 => &hand,
                    5 => &bends,
                    9 => &every,
                    20 => &up,
                    25 => &let_go,
                    _ => &[],
                };
                p.set_song(&[song(i64::from(block) * BLOCK as i64)]);
                p.process(&mut l, &mut r, events);
            }
            for info in &infos {
                for v in [info.max, info.min, f32::NAN, info.default] {
                    p.set_param(info.id, v);
                }
                p.process(&mut l, &mut r, &[on(0, 60)]);
            }
            p.all_notes_off();
            p.process(&mut l, &mut r, &[]);
        });
        assert_eq!(report.count, 0, "{}: {report:?}", preset.name);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
    }
    assert!(watch.written() > 0);
}

/// So many keys of it, held: the time this thread was given for them as a share
/// of the time they last, the least of a few, and how slow the machine was.
fn share(sets: &[(u32, f32)], keys: u8) -> (f64, f64) {
    let mut p = make();
    p.prepare(RATE, BLOCK);
    for &(id, v) in sets {
        p.set_param(id, v);
    }
    let chord: Vec<NoteEvent> = (0..keys).map(|k| on(0, 36 + 3 * k)).collect();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    p.process(&mut l, &mut r, &chord);
    let blocks = 60;
    let (best, slow) = clock::least(8, || {
        let start = clock::now();
        for _ in 0..blocks {
            p.process(&mut l, &mut r, &[]);
        }
        start.elapsed().as_secs_f64()
    });
    (best / (blocks * BLOCK) as f64 * f64::from(RATE), slow)
}

#[test]
fn sixteen_machines_are_a_part_of_a_core() {
    let mut table = String::new();
    for kind in Kind::ALL {
        // Both works the same, in a housing.
        let sets = [p::FIRST, p::SECOND].map(|base| (base + p::KIND, kind as u8 as f32));
        for keys in [4, 16] {
            let (share, slow) = share(&sets, keys);
            table += &format!(
                "{keys:2} of {:12} {:6.2}% of a core\n",
                kind.name(),
                100.0 * share
            );
            let most = if keys == 4 { 0.08 } else { 0.3 };
            assert!(share / slow < most, "{table}");
        }
    }
    let (share, slow) = share(&[], 0);
    table += &format!("nobody at it     {:6.3}% of a core\n", 100.0 * share);
    assert!(share / slow < 0.001, "{table}");
    println!("{table}");
}
