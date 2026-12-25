//! **The SoundFont player does not allocate on the audio thread.**
//!
//! Its own binary, because it installs a counting global allocator. Everything
//! a session can do to a running player is done inside the measurement: notes
//! past the voice count (so voices are stolen), every voicing mode with glide,
//! the pedal, bend, wheel and pressure, a program change, and every parameter
//! moved — which is what automation does, from inside the callback.

use applause_dsp::soundfont::{testing, SoundFontPlayer};
use applause_plugin::{NoteEvent, Plugin};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

fn on(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::On {
        frame,
        pitch,
        velocity: 0.8,
    }
}

fn off(frame: u32, pitch: u8) -> NoteEvent {
    NoteEvent::Off { frame, pitch }
}

fn cc(frame: u32, controller: u8, value: u8) -> NoteEvent {
    NoteEvent::Cc {
        frame,
        controller,
        value,
    }
}

#[test]
fn process_allocates_nothing_whatever_it_is_asked_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bank.sf2");
    testing::basic(&path).unwrap();
    let mut p = SoundFontPlayer::open(&path).unwrap();
    p.prepare(48_000.0, 256);

    // Built outside the measurement: the host owns these buffers.
    let infos = p.params();
    let crowd: Vec<NoteEvent> = (0..96u8).map(|k| on(k as u32, k + 20)).collect();
    let release: Vec<NoteEvent> = (0..96u8).map(|k| off(k as u32, k + 20)).collect();
    let line = [
        cc(0, 64, 127),
        on(0, 60),
        on(10, 64),
        off(20, 60),
        on(30, 67),
        off(40, 64),
        NoteEvent::PitchBend {
            frame: 50,
            value: 4_000,
        },
        cc(60, 1, 90),
        NoteEvent::ChannelPressure {
            frame: 70,
            value: 100,
        },
        NoteEvent::ProgramChange {
            frame: 80,
            program: 5,
        },
        off(90, 67),
        cc(100, 64, 0),
    ];
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);

    let ((), report) = count_allocs(|| {
        for block in 0..400 {
            let events: &[NoteEvent] = match block % 40 {
                0 => &crowd,
                10 => &release,
                20 => &line,
                _ => &[],
            };
            // Every so often, move every knob — including the voicing, the
            // filter mode and the preset — somewhere along its travel.
            if block % 40 == 5 {
                let t = (block / 40) as f32 / 10.0;
                for info in &infos {
                    p.set_param(info.id, info.at(t));
                }
            }
            p.process(&mut l, &mut r, events);
        }
    });
    assert_eq!(report.count, 0, "the player allocated: {report}");
    assert!(l.iter().chain(&r).all(|v| v.is_finite()));
}
