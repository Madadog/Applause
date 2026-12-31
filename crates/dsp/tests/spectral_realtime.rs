//! **The spectral synth does not allocate on the audio thread**, and says what
//! it costs.
//!
//! Its own binary, because it installs a counting global allocator. Every
//! preset is played with chords, bends, the wheel, the pedal, each note's own
//! expression and a new drawing handed over mid-note, and every parameter is
//! moved from inside the callback.
//!
//! The cost is a table and a limit that always runs; `applause-dsp` is
//! optimised in every build, so the table means something as it is:
//!
//! ```text
//! cargo test -p applause-dsp --test spectral_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use applause_dsp::spectral::draw::{Drawing, Sound};
use applause_dsp::spectral::params::param as p;
use applause_dsp::spectral::presets::PRESETS;
use applause_dsp::spectral::SpectralSynth;
use applause_plugin::{NoteEvent, NoteExpr, Plugin};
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

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch, channel: 0 }
}

fn cc(controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame: 7,
        controller,
        value,
        channel: 0,
    }
}

/// A drawing with a sound in it, so that layers of every kind have
/// something to play.
fn drawing() -> Vec<u8> {
    let mut d = Drawing {
        sound: Some(Sound {
            pitch: 220.0,
            step: 0.05,
            partials: 40,
            levels: (0..40 * 20).map(|i| -((i % 40) as f32) * 1.5).collect(),
        }),
        ..Drawing::default()
    };
    d.curve[20] = -24.0;
    d.to_bytes()
}

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut s = SpectralSynth::new();
    s.prepare(RATE, BLOCK);
    let watch = s.watch().unwrap();
    watch.look(true, 0);
    let desk = s.takes_state().unwrap();
    let infos = s.params();
    let chord: Vec<NoteEvent> = [36, 48, 55, 60, 64, 67, 72, 79, 84, 91]
        .iter()
        .enumerate()
        .map(|(k, &n)| on(k as u32 * 13, n))
        .collect();
    let more: Vec<NoteEvent> = (0..10).map(|k| on(k * 5, 40 + 3 * k as u8)).collect();
    let release: Vec<NoteEvent> = (0..128).map(|n| off(0, n)).chain([cc(64, 0)]).collect();
    let bends: Vec<NoteEvent> = (0..8)
        .map(|k| NoteEvent::PitchBend {
            frame: k * 30,
            value: (k as i16 - 4) * 2000,
            channel: 0,
        })
        .chain([
            NoteEvent::Expression {
                frame: 3,
                pitch: 60,
                which: NoteExpr::Tuning,
                value: 1.5,
            },
            NoteEvent::Expression {
                frame: 4,
                pitch: 64,
                which: NoteExpr::Modulation,
                value: 0.7,
            },
            NoteEvent::ChannelPressure {
                frame: 9,
                value: 90,
                channel: 0,
            },
        ])
        .collect();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let sound = drawing();
    for (n, preset) in PRESETS.iter().enumerate() {
        // Off the audio thread, as the session does it.
        desk.put_state(if n % 2 == 0 { Some(&sound) } else { None });
        let ((), report) = count_allocs(|| {
            for &(id, v) in &preset.sets {
                s.set_param(id, v);
            }
            // Every layer some other kind, so all four are heard.
            for k in 0..4 {
                s.set_param(p::layer(k, p::KIND), ((n + k) % 4) as f32);
            }
            s.set_param(p::LAYERS, 2.0);
            s.set_param(p::QUALITY, (n % 3) as f32);
            for block in 0..24 {
                let events: &[NoteEvent] = match block {
                    0 => &chord,
                    3 => &[cc(1, 100), cc(64, 127)],
                    5 => &bends,
                    8 => &more,
                    14 => &release,
                    _ => &[],
                };
                s.process(&mut l, &mut r, events);
            }
            for info in &infos {
                s.set_param(info.id, info.max);
                s.set_param(info.id, info.min);
                s.set_param(info.id, info.default);
            }
            s.process(&mut l, &mut r, &chord);
            s.process(&mut l, &mut r, &release);
            s.all_notes_off();
            for _ in 0..200 {
                s.process(&mut l, &mut r, &[]);
            }
        });
        assert_eq!(report.count, 0, "{} allocated {report:?}", preset.name);
        assert!(l.iter().chain(&r).all(|x| x.is_finite()), "{}", preset.name);
        for info in &infos {
            s.set_param(info.id, info.default);
        }
    }
    assert!(watch.written() > 0);
}

/// Sixteen voices of a pad: what a block costs, as a share of the time the
/// block lasts, and how slow the machine was while it was measured.
fn pad_share(quality: f32, partials: f32, unison: f32) -> (f64, f64) {
    let pad = PRESETS.iter().find(|p| p.name == "Warm Pad").unwrap();
    let mut sets = pad.sets.clone();
    sets.extend([
        (p::QUALITY, quality),
        (p::PARTIALS, partials),
        (p::UNISON, unison),
    ]);
    share(&sets, 2.0)
}

/// Sixteen voices of these, held for `seconds`: the time this thread was
/// given for them, the least of three, and how slow the machine was.
fn share(sets: &[(u32, f32)], seconds: f32) -> (f64, f64) {
    let mut s = SpectralSynth::new();
    s.prepare(RATE, BLOCK);
    for &(id, v) in sets {
        s.set_param(id, v);
    }
    let chord: Vec<NoteEvent> = (0..16).map(|k| on(k, 36 + 3 * k as u8)).collect();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    s.process(&mut l, &mut r, &chord);
    let blocks = (seconds * RATE) as usize / BLOCK;
    let (best, slow) = clock::least(3, || {
        let start = clock::now();
        for _ in 0..blocks {
            s.process(&mut l, &mut r, &[]);
        }
        start.elapsed().as_secs_f64()
    });
    (best / (blocks * BLOCK) as f64 * f64::from(RATE), slow)
}

#[test]
fn sixteen_voices_of_a_pad_are_a_small_part_of_a_core() {
    let mut table = String::new();
    let mut worst = 0.0f64;
    for (quality, name) in [(0.0, "Eco"), (1.0, "Good"), (2.0, "Best")] {
        for (partials, unison) in [(32.0, 1.0), (96.0, 3.0), (256.0, 1.0)] {
            let (share, slow) = pad_share(quality, partials, unison);
            worst = worst.max(share / slow);
            table += &format!(
                "{name:5} {partials:4} partials x{unison}: {:5.1}% of a core\n",
                100.0 * share
            );
        }
    }
    println!("{table}");
    // 10.5 % on the machine this was written on, and 1.7 times that: twice
    // as slow is over it. A busy machine is not: `share` is in the thread's
    // own time, against the pace of the machine as it was measured.
    assert!(worst < 0.18, "{table}");
}

#[test]
fn sixteen_voices_of_every_sound_fit_in_a_core() {
    let mut table = String::new();
    let mut worst = (0.0f64, "");
    for preset in PRESETS.iter() {
        let (share, slow) = share(&preset.sets, 0.5);
        let share = share / slow;
        table += &format!("{:24} {:5.1}%\n", preset.name, 100.0 * share);
        if share > worst.0 {
            worst = (share, preset.name);
        }
    }
    println!("{table}");
    // The dearest is a choir at 12.4 % on the machine this was written on.
    assert!(worst.0 < 0.22, "{} is twice what it was\n{table}", worst.1);
}

/// Sixteen voices of these, every one taken for a new note every `every`
/// seconds, so that as many are always fading away: what a block costs.
fn share_taken(sets: &[(u32, f32)], seconds: f32, every: f32) -> f64 {
    let mut s = SpectralSynth::new();
    s.prepare(RATE, BLOCK);
    for &(id, v) in sets {
        s.set_param(id, v);
    }
    let chord = |round: usize| -> Vec<NoteEvent> {
        (0..16)
            .map(|k| on(k, 36 + 3 * k as u8 + (round % 2) as u8))
            .collect()
    };
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    s.process(&mut l, &mut r, &chord(0));
    let blocks = (seconds * RATE) as usize / BLOCK;
    let gap = ((every * RATE) as usize / BLOCK).max(1);
    let mut round = 1;
    let (best, slow) = clock::least(3, || {
        let start = clock::now();
        for b in 0..blocks {
            match b % gap {
                0 => {
                    s.process(&mut l, &mut r, &chord(round));
                    round += 1;
                }
                _ => s.process(&mut l, &mut r, &[]),
            }
        }
        start.elapsed().as_secs_f64()
    });
    best / (blocks * BLOCK) as f64 * f64::from(RATE) / slow
}

#[test]
fn sixteen_voices_taken_for_new_notes_over_and_over_still_fit() {
    let pad = PRESETS.iter().find(|p| p.name == "Warm Pad").unwrap();
    let mut table = String::new();
    let mut worst = 0.0f64;
    for (quality, name) in [(0.0, "Eco"), (1.0, "Good"), (2.0, "Best")] {
        let mut sets = pad.sets.clone();
        sets.push((p::QUALITY, quality));
        let (held, slow) = share(&sets, 1.0);
        let held = held / slow;
        let taken = share_taken(&sets, 1.0, 0.03);
        worst = worst.max(taken);
        table += &format!(
            "{name:5} held {:5.1}%, all sixteen taken every 30 ms {:5.1}%\n",
            100.0 * held,
            100.0 * taken
        );
    }
    println!("{table}");
    // 12.8 % at Best on the machine this was written on, and 1.7 times it.
    assert!(worst < 0.22, "{table}");
}
