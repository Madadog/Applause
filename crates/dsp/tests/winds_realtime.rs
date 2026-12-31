//! **The winds do not allocate on the audio thread**, and say what they cost.
//!
//! Its own binary, because it installs a counting global allocator. Every
//! instrument is given more notes than it has players, with every way of playing
//! written on its notes, and every parameter is moved from inside the callback,
//! which is everything a session does to one.
//!
//! The cost is a table to read and a loose limit that always runs. `applause-dsp`
//! is optimised in every build of the program, so the table means something as it
//! is; on a machine with nothing else to do it means more:
//!
//! ```text
//! cargo test -p applause-dsp --test winds_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::winds::instruments::{Instrument, INSTRUMENTS};
use applause_dsp::winds::{WindPlayer, WAYS};
use applause_plugin::{mark_events, NoteEvent, Plugin};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

const BLOCK: usize = 256;

fn on(pitch: u8, velocity: f32) -> NoteEvent {
    NoteEvent::On {
        frame: 0,
        pitch,
        velocity,
        channel: 0,
    }
}

fn off(pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame: 0, pitch, channel: 0 }
}

fn pedal(value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame: 0,
        controller: 64,
        value,
        channel: 0,
    }
}

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut s = WindPlayer::new();
    s.prepare(48_000.0, BLOCK);
    let watch = s.watch().unwrap();
    let infos = s.params();
    let sounds: Vec<_> = INSTRUMENTS.iter().map(|i| i.params()).collect();
    // More keys than there are people, each with another way of playing it.
    let crowd: Vec<Vec<NoteEvent>> = (0..4)
        .map(|part| {
            (0..24u8)
                .flat_map(|k| {
                    let pitch = 24 + 3 * k + part;
                    let way = &WAYS[(usize::from(k) + 24 * usize::from(part)) % WAYS.len()];
                    let mark = mark_events(pitch, way.word);
                    mark.into_iter().chain([on(pitch, 0.8)])
                })
                .collect()
        })
        .collect();
    let release: Vec<NoteEvent> = (24..100).map(off).chain([pedal(0)]).collect();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    for (n, params) in sounds.iter().enumerate() {
        let ((), report) = count_allocs(|| {
            for &(id, v) in params {
                s.set_param(id, v);
            }
            for block in 0..40 {
                let events: &[NoteEvent] = match block {
                    0 | 6 | 12 | 18 => &crowd[block / 6],
                    22 => &[pedal(127)],
                    28 => &release,
                    _ => &[],
                };
                if block == 24 {
                    let t = (n % 11) as f32 / 10.0;
                    for info in &infos {
                        s.set_param(info.id, info.at(t));
                    }
                }
                s.process(&mut l, &mut r, events);
            }
        });
        assert_eq!(report.count, 0, "{}: {report}", INSTRUMENTS[n].name);
        let ((), report) = count_allocs(|| s.all_notes_off());
        assert_eq!(report.count, 0, "{report}");
        for info in &infos {
            s.set_param(info.id, info.default);
        }
    }
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    drop(watch);
}

/// The part of a core an instrument takes at 48 kHz for a second and a half
/// after so many keys go down: each little while at its best of five, because
/// whatever else the machine is doing comes and goes.
fn cost(name: &str, keys: &[u8]) -> f64 {
    let params = Instrument::named(name).unwrap().params();
    const WHILES: usize = 14;
    let mut best = [f64::MAX; WHILES];
    for _ in 0..5 {
        let mut s = WindPlayer::new();
        s.load(&params);
        s.prepare(48_000.0, BLOCK);
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        let keys: Vec<_> = keys.iter().map(|k| on(*k, 0.8)).collect();
        s.process(&mut l, &mut r, &keys);
        let blocks = 20;
        for best in &mut best {
            let t = clock::now();
            for _ in 0..blocks {
                s.process(&mut l, &mut r, &[]);
                std::hint::black_box((&l, &r));
            }
            *best = best.min(t.elapsed().as_nanos() as f64 / (blocks * BLOCK) as f64);
        }
    }
    let nanos = best.iter().sum::<f64>() / WHILES as f64;
    nanos * 48_000.0 / 1e9
}

#[test]
fn an_instrument_is_a_small_part_of_a_core() {
    let cases: &[(&str, &str, &[u8])] = &[
        ("nothing at all", "Flute", &[]),
        ("a flute", "Flute", &[72]),
        ("a clarinet", "Clarinet", &[65]),
        ("a saxophone", "Alto Saxophone", &[62]),
        ("a trumpet", "Trumpet", &[67]),
        ("four trumpets, one key each", "Trumpet", &[60, 64, 67, 72]),
        (
            "a woodwind quintet, five notes",
            "Woodwind Quintet",
            &[46, 58, 65, 70, 77],
        ),
        (
            "sixteen, and a chord",
            "Wind Band",
            &[41, 48, 55, 60, 65, 72],
        ),
        ("sixteen with nothing to do", "Wind Band", &[]),
    ];
    for (what, name, keys) in cases {
        let part = cost(name, keys);
        println!("{what:34}{:6.2} % of a core", 100.0 * part);
        // With everything else running at once it still keeps up with ease.
        assert!(part < 0.5, "{what}: {part}");
    }
}
