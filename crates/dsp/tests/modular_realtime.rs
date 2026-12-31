//! **The semi-modular allocates nothing on the audio thread**, with every knob
//! turned while it plays: models, quality, voices, cables and all, and every
//! sound it comes with loaded in the middle of a note.
//!
//! Its own binary, because it installs a counting global allocator.

use applause_dsp::modular::presets;
use applause_plugin::{BuiltinId, NoteEvent, NoteExpr};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

#[test]
fn nothing_is_allocated_whatever_is_played_and_turned() {
    let mut p = applause_dsp::make(BuiltinId::Modular);
    p.prepare(48_000.0, 256);
    let infos = p.params();
    let sounds = presets::all();
    let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
    let mut most = 0.0f32;
    let mut wrong = false;
    let ((), report) = count_allocs(|| {
        for block in 0..8_000usize {
            let info = &infos[block % infos.len()];
            let to = match block / infos.len() % 4 {
                // All back to where they rest now and then.
                3 => info.default,
                n => info.at(((block * 37 + n) % 101) as f32 / 100.0),
            };
            p.set_param(info.id, to);
            if block % 211 == 0 {
                for &(id, v) in &sounds[block / 211 % sounds.len()].sets {
                    p.set_param(id, v);
                }
            }
            let pitch = 30 + (block * 7 % 70) as u8;
            let notes = [
                NoteEvent::On {
                    frame: 3,
                    pitch,
                    velocity: 0.8,
                    channel: 0,
                },
                NoteEvent::Expression {
                    frame: 40,
                    pitch,
                    which: NoteExpr::Tuning,
                    value: 1.5,
                },
                NoteEvent::Cc {
                    frame: 90,
                    controller: if block % 3 == 0 { 64 } else { 1 },
                    value: (block * 5 % 128) as u8,
                    channel: 0,
                },
                NoteEvent::Off {
                    frame: 200,
                    pitch: pitch.wrapping_sub(7),
                    channel: 0,
                },
            ];
            p.process(&mut l, &mut r, &notes[..1 + block % 4]);
            if block % 777 == 0 {
                p.all_notes_off();
            }
            for x in l.iter().chain(&r) {
                wrong |= !x.is_finite();
                most = most.max(x.abs());
            }
        }
    });
    assert_eq!(report.count, 0, "{report:?}");
    assert!(!wrong && most < 60.0, "{most}");
}
