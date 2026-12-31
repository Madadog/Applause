//! **The drum machine does not allocate on the audio thread.**
//!
//! Its own binary, because it installs a counting global allocator. Inside the
//! measurement: more hits at once than there are voices, every note, every
//! kit, and every knob moved while drums are sounding — which is what
//! automation does, from inside the callback.

use applause_dsp::drums::{kits::KITS, param, DrumMachine};
use applause_plugin::{NoteEvent, NoteExpr, Plugin};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let mut d = DrumMachine::new();
    d.prepare(48_000.0, 256);
    let infos = d.params();
    let crowd: Vec<NoteEvent> = (0..128u8)
        .map(|k| NoteEvent::On {
            frame: k as u32,
            pitch: k,
            velocity: 0.8,
            channel: 0,
        })
        .collect();
    let bent = [
        NoteEvent::PitchBend {
            frame: 3,
            value: 2_000,
            channel: 0,
        },
        NoteEvent::Expression {
            frame: 9,
            pitch: 49,
            which: NoteExpr::Tuning,
            value: 1.5,
        },
        NoteEvent::Cc {
            frame: 200,
            controller: 123,
            value: 0,
            channel: 0,
        },
    ];
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let ((), report) = count_allocs(|| {
        for block in 0..300usize {
            let events: &[NoteEvent] = match block % 10 {
                0 => &crowd,
                7 => &bent,
                _ => &[],
            };
            if block % 10 == 3 {
                for info in &infos {
                    d.set_param(info.id, info.at((block / 10) as f32 / 30.0));
                }
                d.set_param(param::KIT, KITS[block / 10 % KITS.len()].id as f32);
            }
            d.process(&mut l, &mut r, events);
            if block == 250 {
                d.all_notes_off();
            }
        }
    });
    assert_eq!(report.count, 0, "the drum machine allocated: {report}");
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
}
