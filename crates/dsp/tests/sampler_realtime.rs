//! **The sampler neither allocates nor frees on the audio thread**, and says
//! what it costs.
//!
//! Its own binary, because it installs a counting global allocator. Each sound
//! it comes with, and recordings of somebody's own, are played with chords,
//! the wheels, the pedal and each note's own expression, while new maps and new
//! recordings are left for it between blocks and the old ones let go of; and
//! every parameter is moved from inside the callback. Half of the time an LFO in
//! tune with the notes and the sound itself push all that can be pushed.
//!
//! ```text
//! cargo test -p applause-dsp --test sampler_realtime -- --nocapture --test-threads=1
//! ```

#[path = "measure/clock.rs"]
mod clock;

use std::sync::Arc;

use applause_dsp::sampler::filter::Kind;
use applause_dsp::sampler::kernel::Care;
use applause_dsp::sampler::levels::Owned;
use applause_dsp::sampler::made;
use applause_dsp::sampler::map::{Looped, Map, Zone};
use applause_dsp::sampler::matrix::{Dest, Source};
use applause_dsp::sampler::params::{param as p, NOTE};
use applause_dsp::sampler::synth::Sampler;
use applause_plugin::{NoteEvent, NoteExpr, Plugin, Recording};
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

/// A recording of its own, stereo, half a second long.
fn sound(k: usize) -> Option<Arc<dyn Recording>> {
    let side = |phase: f32| {
        let each = |i: usize| 0.3 * (i as f32 * 0.03 * (1.0 + k as f32 * 0.1) + phase).sin();
        (0..24_000).map(each).collect()
    };
    Some(Arc::new(Owned {
        channels: vec![side(0.0), side(1.0)],
        rate: 44_100.0,
    }))
}

fn zones(n: u64) -> Map {
    let mut map = Map::default();
    for k in 0..6u16 {
        map.add(Zone {
            sound: k % 3,
            low: 20 * k as u8,
            high: 20 * k as u8 + 30,
            looped: [Looped::Forward, Looped::Both, Looped::Held][usize::from(k % 3)],
            loop_start: 4_000 + n * 10,
            loop_end: 9_000,
            cross: 1_000,
            back: k == 4,
            on_release: k == 5,
            turn: if k == 3 { [1, 2] } else { [0; 2] },
            ..Zone::default()
        });
    }
    map
}

/// Slots with something in them that goes at the speed of sound.
fn quick() -> Vec<(u32, f32)> {
    let slots = [
        (Source::Lfo1, Dest::Pitch),
        (Source::Sound, Dest::Pitch),
        (Source::Filtered, Dest::Cutoff),
        (Source::Lfo1, Dest::Resonance),
        (Source::Sound, Dest::Volume),
        (Source::Filtered, Dest::Pan),
        (Source::Sound, Dest::Lfo2),
        (Source::Wheel, Dest::Vibrato),
    ];
    let mut sets = vec![
        (p::lfo(0, p::LFO_TIME), NOTE as f32),
        (p::FILTER, Kind::Low24 as u8 as f32),
    ];
    for (n, (from, to)) in slots.into_iter().enumerate() {
        let id = p::MATRIX + 3 * n as u32;
        let to = to as u8 as f32;
        sets.extend([(id, from as u8 as f32), (id + 1, to), (id + 2, 0.3)]);
    }
    sets
}

#[test]
fn process_neither_allocates_nor_frees_whatever_it_is_asked_to_do() {
    let mut s = Sampler::new();
    s.prepare(RATE, BLOCK);
    let watch = s.watch().unwrap();
    watch.look(true, 0);
    let desk = s.takes_state().unwrap();
    let infos = s.params();
    let chord: Vec<NoteEvent> = (0..40).map(|k| on(k * 5, 24 + 2 * k as u8)).collect();
    let release: Vec<NoteEvent> = (0..128).map(|n| off(0, n)).chain([cc(64, 0)]).collect();
    let moves = [
        cc(1, 100),
        cc(64, 127),
        NoteEvent::PitchBend {
            frame: 30,
            value: 5_000,
            channel: 0,
        },
        NoteEvent::Expression {
            frame: 40,
            pitch: 60,
            which: NoteExpr::Tuning,
            value: 1.5,
        },
        NoteEvent::ChannelPressure {
            frame: 50,
            value: 90,
            channel: 0,
        },
    ];
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    let mut freed = 0;
    for round in 0..made::NAMES.len() * 2 {
        // Off the audio thread, as the session does it: recordings nobody but
        // the sampler holds, so that whoever lets go of them last frees them.
        let own = round % 2 == 1;
        let block = |s: &mut Sampler, l: &mut [f32], r: &mut [f32], events: &[NoteEvent]| {
            let ((), report) = count_allocs(|| s.process(l, r, events));
            assert_eq!(report.count, 0, "round {round}: {report:?}");
        };
        s.set_param(p::SOUND, (round / 2) as f32);
        if round % 4 < 2 {
            for (id, v) in quick() {
                s.set_param(id, v);
            }
        }
        for k in 0..60u64 {
            if k % 6 == 0 && own {
                if k % 18 == 0 {
                    desk.put_sounds(&[sound(round), sound(round + k as usize), sound(3)]);
                    freed += 1;
                }
                desk.put_state(Some(&zones(k).to_bytes()));
            } else if k == 30 {
                desk.put_state(None);
            }
            let events: &[NoteEvent] = match k {
                0 | 20 | 36 => &chord,
                10 => &moves,
                30 | 50 => &release,
                _ => &[],
            };
            block(&mut s, &mut l, &mut r, events);
        }
        let ((), report) = count_allocs(|| {
            for info in &infos {
                for v in [info.max, info.min, info.default] {
                    s.turn(info.id, v);
                    s.process(&mut l, &mut r, &chord[..2]);
                    s.set_param(info.id, v);
                }
            }
            s.process(&mut l, &mut r, &release);
            s.all_notes_off();
            for _ in 0..400 {
                s.process(&mut l, &mut r, &[]);
            }
        });
        assert_eq!(report.count, 0, "round {round}: {report:?}");
        assert!(
            l.iter().chain(&r).all(|x| *x == 0.0),
            "round {round} rings on"
        );
    }
    assert!(watch.written() > 0 && freed > 0);
}

/// `count` notes of a stereo loop, spread over three octaves about where it was
/// recorded: what they cost, as a share of the time they last, and how slow the
/// machine was.
fn share(count: usize, care: Care, filter: f32, wide: bool) -> (f64, f64) {
    let mut s = Sampler::new();
    s.prepare(RATE, BLOCK);
    s.set_wide(wide);
    s.set_param(p::QUALITY, care as usize as f32);
    s.set_param(p::FILTER, filter);
    let desk = s.takes_state().unwrap();
    desk.put_sounds(&[sound(0)]);
    let mut map = Map::default();
    for _ in 0..count.div_ceil(32) {
        map.add(Zone {
            looped: Looped::Forward,
            loop_start: 2_000,
            loop_end: 22_000,
            cross: 1_000,
            ..Zone::default()
        });
    }
    desk.put_state(Some(&map.to_bytes()));
    let chord: Vec<NoteEvent> = (0..32).map(|k| on(k, 44 + k as u8)).collect();
    let (mut l, mut r) = (vec![0.0f32; BLOCK], vec![0.0f32; BLOCK]);
    s.process(&mut l, &mut r, &chord);
    assert_eq!(s.sounding(), count);
    let blocks = RATE as usize / BLOCK;
    let (best, slow) = clock::least(4, || {
        let start = clock::now();
        for _ in 0..blocks {
            s.process(&mut l, &mut r, &[]);
        }
        start.elapsed().as_secs_f64()
    });
    (best / (blocks * BLOCK) as f64 * f64::from(RATE), slow)
}

#[test]
fn thirty_two_and_sixty_four_voices_are_a_small_part_of_a_core() {
    let mut table =
        String::from("                       32 voices   64 voices   64 without AVX2\n");
    let mut worst = 0.0f64;
    for care in Care::ALL {
        for (filter, name) in [(0.0, "no filter"), (3.0, "24 dB filter")] {
            let mut row = Vec::new();
            for (count, wide) in [(32, true), (64, true), (64, false)] {
                let (share, slow) = share(count, care, filter, wide);
                worst = worst.max(share / slow);
                row.push(format!("{:6.2} %", 100.0 * share / slow));
            }
            let care = Care::NAMES[care as usize];
            table += &format!("{care:8} {name:13} {}\n", row.join("    "));
        }
    }
    println!("{table}");
    // 17 % without AVX2 and with the filter, on the machine this was written
    // on, and 1.7 times that.
    assert!(worst < 0.3, "{table}");
}
