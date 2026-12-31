//! **The electric piano and the organ do not allocate on the audio thread**, and
//! say what they cost.
//!
//! Its own binary, because it installs a counting global allocator. The costs
//! are tables, and limits that always run:
//!
//! ```text
//! cargo test -p applause-dsp --test keys_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::keys::electric::params::param as piano;
use applause_dsp::keys::organ::params::param as organ;
use applause_dsp::shelf::presets;
use applause_plugin::{BuiltinId, NoteEvent, NoteExpr, SongPosition};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const BLOCK: usize = 256;
const RATE: f32 = 48_000.0;
const BOTH: [BuiltinId; 2] = [BuiltinId::ElectricPiano, BuiltinId::Organ];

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
    for id in BOTH {
        let mut p = applause_dsp::make(id);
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
        for preset in presets(id) {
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
            assert_eq!(report.count, 0, "{id:?}, {}: {report:?}", preset.name);
            assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
        }
        assert!(watch.written() > 0);
    }
}

/// So many keys of it, held: the time this thread was given for them as a share
/// of the time they last, the least of a few, and how slow the machine was.
fn share(id: BuiltinId, sets: &[(u32, f32)], keys: u8) -> (f64, f64) {
    let mut p = applause_dsp::make(id);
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
fn sixteen_keys_of_either_are_a_small_part_of_a_core() {
    use BuiltinId::{ElectricPiano as Piano, Organ};
    let full: Vec<(u32, f32)> = (0..9)
        .map(|k| (k, 8.0))
        .chain([
            (organ::PERCUSSION, 1.0),
            (organ::VIBRATO_UPPER, 1.0),
            (organ::SPEED, 2.0),
        ])
        .collect();
    let mut dry = full.clone();
    dry.extend([(organ::ROTARY, 0.0), (organ::VIBRATO_UPPER, 0.0)]);
    let tines = vec![(piano::KIND, 0.0)];
    let reeds = vec![(piano::KIND, 1.0)];
    let strings = vec![(piano::KIND, 2.0)];
    let mut amplified = tines.clone();
    amplified.extend([
        (piano::EFFECT, 1.0),
        (piano::AMP, 2.0),
        (piano::CABINET, 4.0),
    ]);
    let mut table = String::new();
    for (name, id, sets, keys, most) in [
        ("sixteen tines", Piano, &tines, 16, 0.05),
        ("sixteen reeds", Piano, &reeds, 16, 0.05),
        (
            "sixteen strings from the bottom up",
            Piano,
            &strings,
            16,
            0.12,
        ),
        (
            "sixteen tines, phased and amplified",
            Piano,
            &amplified,
            16,
            0.12,
        ),
        ("one tine", Piano, &tines, 1, 0.02),
        ("organ, all out, ten keys, rotary", Organ, &full, 10, 0.05),
        (
            "organ, all out, thirty keys, rotary",
            Organ,
            &full,
            30,
            0.05,
        ),
        ("organ, all out, ten keys, no rotary", Organ, &dry, 10, 0.04),
        ("the organ with nobody at it", Organ, &full, 0, 0.002),
        ("the piano with nobody at it", Piano, &tines, 0, 0.001),
    ] {
        let (share, slow) = share(id, sets, keys);
        table += &format!("{name:38} {:6.2}% of a core\n", 100.0 * share);
        assert!(share / slow < most, "{name}:\n{table}");
    }
    println!("{table}");
}
