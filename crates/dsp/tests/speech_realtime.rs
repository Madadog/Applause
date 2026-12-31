//! **The speech synth does not allocate on the audio thread**, and says what it
//! costs.
//!
//! Its own binary, because it installs a counting global allocator. Every voice
//! that comes with it speaks and sings past how many there can be, every
//! parameter is moved from inside the callback, and words and songs arrive while
//! it plays.
//!
//! The costs are a table to read and loose limits that always run. The table
//! means nothing unoptimised:
//!
//! ```text
//! CARGO_PROFILE_TEST_OPT_LEVEL=2 cargo test -p applause-dsp \
//!     --test speech_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::speech::params::param as p;
use applause_dsp::speech::presets::SOUNDS;
use applause_dsp::speech::script::{Phrase, Script};
use applause_dsp::speech::throat::GENERATORS;
use applause_dsp::speech::SpeechSynth;
use applause_plugin::{mark_events, Foretold, NoteEvent, NoteExpr, Plugin};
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

fn script(text: &str, words: &str) -> Script {
    let mut s = Script::default();
    s.phrases = vec![Phrase {
        key: 60,
        text: text.into(),
    }];
    s.words = words.into();
    s
}

const LONG: &str = "She had your dark suit in greasy wash water all year. Don't ask me to \
    carry an oily rag like that! How many times must 1,742 people be told?";

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut s = SpeechSynth::new();
    s.prepare(48_000.0, 256);
    let desk = s.takes_state().unwrap();
    let infos = s.params();
    let crowd: Vec<NoteEvent> = (0..48u8)
        .flat_map(|k| {
            let word = ["strength", "Ma-", "ry", "-", "さくら", "[HH AH0 L OW1]", ""];
            let marks = mark_events(k + 40, word[usize::from(k) % word.len()]);
            let frame = u32::from(k);
            marks
                .map(move |e| e.on_frame(frame))
                .chain([
                    NoteEvent::Length {
                        frame,
                        pitch: k + 40,
                        samples: 9000,
                    },
                    on(frame, k + 40),
                ])
                .collect::<Vec<_>>()
        })
        .collect();
    let bends = [
        NoteEvent::PitchBend {
            frame: 3,
            value: 4000,
            channel: 0,
        },
        NoteEvent::Expression {
            frame: 9,
            pitch: 60,
            which: NoteExpr::Tuning,
            value: 1.5,
        },
        NoteEvent::Cc {
            frame: 11,
            controller: 1,
            value: 115,
            channel: 0,
        },
    ];
    let release: Vec<NoteEvent> = (0..48u8)
        .map(|k| NoteEvent::Off {
            frame: u32::from(k),
            pitch: k + 40,
            channel: 0,
        })
        .collect();
    let scripts = [
        script(LONG, "la la lu-"),
        script("Hello.", ""),
        script("", "Twinkle twinkle little star"),
    ]
    .map(|s| s.to_bytes());
    let song: Vec<Foretold> = (0..40u32)
        .map(|k| Foretold {
            at: u64::from(k) * 7000,
            pitch: 60 + (k % 12) as u8,
            samples: 6000,
            mark: ["won- /breath", "der /legato /growl", "ful /fall", "- /scoop3 /soft"][k as usize % 4].into(),
            slurred: false,
        })
        .collect();
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    for (n, sound) in SOUNDS.iter().enumerate() {
        // What the session does, on its own thread.
        desk.put_state(Some(&scripts[n % 3]));
        desk.foretell(if n % 2 == 0 { &song } else { &[] });
        let params = sound.params();
        let ((), report) = count_allocs(|| {
            for &(id, v) in &params {
                s.set_param(id, v);
            }
            s.set_param(p::MODE, (n % 2) as f32);
            for block in 0..60 {
                let events: &[NoteEvent] = match block % 30 {
                    0 => &crowd,
                    5 => &bends,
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
        assert_eq!(report.count, 0, "{}: {report}", sound.name);
        for info in &infos {
            s.set_param(info.id, info.default);
        }
    }
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
}

/// Nanoseconds a sample with `keys` notes that go on, singing "ah".
fn cost(generator: usize, rate: f32, keys: u8, seconds: f64) -> f64 {
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut s = SpeechSynth::new();
        let sets = [
            (p::GENERATOR, generator as f32),
            (p::MODE, 1.0),
            (p::VOICES, 32.0),
        ];
        s.prepare(rate, 256);
        s.load(&sets, &script("", "la"));
        let keys: Vec<_> = (0..keys).map(|k| on(0, 36 + 2 * k)).collect();
        let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
        for b in 0..40 {
            s.process(&mut l, &mut r, if b == 0 { &keys } else { &[] });
        }
        let blocks = (seconds * f64::from(rate) / 256.0) as usize;
        let t = clock::now();
        for _ in 0..blocks {
            s.process(&mut l, &mut r, &[]);
            std::hint::black_box((&l, &r));
        }
        best = best.min(t.elapsed().as_nanos() as f64 / (blocks * 256) as f64);
    }
    best
}

#[test]
fn every_generator_is_a_small_part_of_a_core() {
    for g in GENERATORS {
        let (one, ten) = (
            cost(g.number, 48e3, 1, 0.25),
            cost(g.number, 48e3, 10, 0.25),
        );
        let high = cost(g.number, 192e3, 1, 0.1);
        let part = ten * 48_000.0 / 1e9;
        println!(
            "{:20}{one:7.1} ns a sample for one, {:6.1} each for ten, {high:6.1} at 192 kHz, {:5.2} % of a core for ten",
            g.name,
            ten / 10.0,
            part * 100.0
        );
        // Unoptimised, with everything else running at once, it still keeps up.
        assert!(part < 1.0, "{}: {part}", g.name);
    }
    let idle = cost(0, 48e3, 0, 0.5);
    println!("nothing playing      {idle:7.2} ns a sample");
    assert!(idle < 60.0, "{idle}");
}

#[test]
fn a_paragraph_is_ready_before_anybody_notices() {
    let s = SpeechSynth::new();
    let desk = s.takes_state().unwrap();
    let text = LONG.repeat(5);
    let state = script(&text, "").to_bytes();
    let t = std::time::Instant::now();
    for _ in 0..5 {
        desk.put_state(Some(&state));
    }
    let each = t.elapsed().as_secs_f64() / 5.0;
    let words = text.split_whitespace().count();
    println!("{words} words: {:.2} ms", each * 1e3);
    assert!(each < 0.5, "{each}");
}
