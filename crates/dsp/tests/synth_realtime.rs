//! **The synth allocates nothing on the audio thread**, in either of its
//! engines and on the way from one to the other, with every knob turned while
//! it plays and an editor watching.
//!
//! Its own binary, because it installs a counting global allocator.

use applause_plugin::{BuiltinId, NoteEvent, NoteExpr, SongPosition};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

#[test]
fn nothing_is_allocated_whatever_is_played_and_turned() {
    let mut p = applause_dsp::make(BuiltinId::PolySynth);
    p.prepare(48_000.0, 256);
    let infos = p.params();
    let watch = p.watch().expect("it says what it is doing");
    let (mut l, mut r) = ([0.0f32; 256], [0.0f32; 256]);
    let mut most = 0.0f32;
    let mut wrong = false;
    let ((), report) = count_allocs(|| {
        for block in 0..6_000usize {
            watch.look(block % 300 > 100, 0);
            let info = &infos[block % infos.len()];
            let to = match block / infos.len() % 4 {
                // All back to where they rest now and then, and the old engine.
                3 => info.default,
                n => info.at(((block * 37 + n) % 101) as f32 / 100.0),
            };
            match block / infos.len() % 2 {
                0 => p.turn(info.id, to),
                _ => p.set_param(info.id, to),
            }
            p.set_song(&[SongPosition {
                frame: 0,
                playing: block % 500 > 50,
                recording: false,
                sample: block as i64 * 256,
                beat: block as f64 * 0.01,
                tempo: 60.0 + (block % 100) as f64,
                meter: (4, 4),
                bar: 0,
                bar_start: 0.0,
                looping: None,
            }]);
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
    let mut seen = 0;
    let mut told = 0;
    watch.read(&mut seen, |r| {
        told += 1;
        assert!(r.iter().all(|x| x.is_finite()), "{r:?}");
    });
    assert!(told > 500);
}
