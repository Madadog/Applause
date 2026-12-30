//! **The chip synth does not allocate on the audio thread**, and says what it
//! costs.
//!
//! Its own binary, because it installs a counting global allocator. Every
//! sound is played past its channels, every parameter is moved from inside the
//! callback, and drawings arrive while it plays, which is everything a session
//! does to one.
//!
//! The cost is a table to read and a loose limit that always runs. The table
//! means nothing unoptimised:
//!
//! ```text
//! CARGO_PROFILE_TEST_OPT_LEVEL=3 cargo test -p applause-dsp \
//!     --test retro_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::retro::draw::{Drawing, Wave};
use applause_dsp::retro::params::{param as p, wave as w};
use applause_dsp::retro::{presets::SOUNDS, ChipSynth, CHANNELS};
use applause_plugin::{NoteEvent, Plugin};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

fn on(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame,
        pitch,
        velocity: 0.8,
        channel: 0,
    }
}

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch, channel: 0 }
}

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut s = ChipSynth::new();
    s.prepare(48_000.0, 256);
    let desk = s.takes_state().unwrap();
    let infos = s.params();
    let crowd: Vec<NoteEvent> = (0..96u8).map(|k| on(u32::from(k), k + 20)).collect();
    let release: Vec<NoteEvent> = (0..96u8).map(|k| off(u32::from(k), k + 20)).collect();
    let sounds: Vec<_> = SOUNDS
        .iter()
        .map(|s| (s.params(), s.drawing().to_bytes()))
        .collect();
    // The longest drawing there can be.
    let most = Drawing {
        waves: vec![Wave::of(256, 8, |x| 1.0 - 2.0 * x); 32],
        ..Drawing::default()
    }
    .to_bytes();
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for (n, (params, drawing)) in sounds.iter().enumerate() {
        // What the session does, on its own thread.
        desk.put_state(Some(drawing));
        let ((), report) = count_allocs(|| {
            for &(id, v) in params {
                s.set_param(id, v);
            }
            for block in 0..60 {
                let events: &[NoteEvent] = match block % 30 {
                    0 => &crowd,
                    10 => &release,
                    _ => &[],
                };
                if block == 25 {
                    let t = (n % 11) as f32 / 10.0;
                    for info in &infos {
                        s.set_param(info.id, info.at(t));
                    }
                }
                s.process(&mut l, &mut r, events);
            }
        });
        assert_eq!(report.count, 0, "{}: {report}", SOUNDS[n].name);
        desk.put_state(Some(&most));
        let ((), report) = count_allocs(|| s.process(&mut l, &mut r, &[]));
        assert_eq!(report.count, 0, "the longest drawing: {report}");
        for info in &infos {
            s.set_param(info.id, info.default);
        }
    }
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
}

/// Nanoseconds a sample for sixteen notes that go on.
fn cost(params: &[(u32, f32)], drawing: &Drawing, seconds: f64) -> f64 {
    (0..3)
        .map(|_| {
            let mut s = ChipSynth::new();
            s.load(params, drawing);
            s.set_param(p::SUSTAIN, 100.0);
            s.prepare(48_000.0, 256);
            let keys: Vec<_> = (0..CHANNELS as u8).map(|k| on(0, 36 + 4 * k)).collect();
            let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
            s.process(&mut l, &mut r, &keys);
            let blocks = (seconds * 48_000.0 / 256.0) as usize;
            let t = clock::now();
            for _ in 0..blocks {
                s.process(&mut l, &mut r, &[]);
                std::hint::black_box((&l, &r));
            }
            t.elapsed().as_nanos() as f64 / (blocks * 256) as f64
        })
        .fold(f64::MAX, f64::min)
}

#[test]
fn sixteen_notes_are_a_small_part_of_a_core() {
    let (a, b) = (p::OSC_A + p::WAVE, p::OSC_B + p::WAVE);
    let pulse = f32::from(w::PULSE);
    let drawn = f32::from(w::DRAWN);
    let saw = f32::from(w::SAW);
    let cases: &[(&str, &[(u32, f32)])] = &[
        ("one pulse", &[]),
        ("one drawn wave", &[(a, drawn)]),
        ("two pulses and noise", &[(b, pulse), (p::NOISE, 1.0)]),
        (
            "2A03's fastest noise",
            &[(a, 0.0), (p::NOISE, 1.0), (p::NOISE_RATE, 447_000.0)],
        ),
        (
            "two saws, restarted",
            &[
                (a, saw),
                (b, saw),
                (p::SYNC, 1.0),
                (p::OSC_A + p::COARSE, 7.0),
            ],
        ),
        (
            "seven saws and a filter",
            &[(a, saw), (p::UNISON, 7.0), (p::FILTER, 1.0)],
        ),
    ];
    for (name, sets) in cases {
        let ns = cost(sets, &Drawing::default(), 0.25);
        let part = ns * 48_000.0 / 1e9;
        println!(
            "{name:26}{:7.1} ns a sample a note {:7.2} % of a core for sixteen",
            ns / CHANNELS as f64,
            part * 100.0
        );
        // Unoptimised, with everything else running at once, it still keeps up.
        assert!(part < 1.0, "{name}: {part}");
    }
}
