//! **Oversampling does not allocate on the audio thread**, and says what it
//! costs besides what the processor does as many times over.
//!
//! Its own binary, because it installs a counting global allocator.

use std::time::Instant;

use applause_dsp::oversampled::{Oversampled, TIMES};
use applause_plugin::{BuiltinId, NoteEvent, Plugin, SongPosition, MAX_BLOCK};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

fn made(id: BuiltinId, times: usize) -> Oversampled {
    let mut p = applause_dsp::make(id);
    p.prepare(48_000.0 * times as f32, MAX_BLOCK);
    Oversampled::new(p, times, 48_000.0)
}

#[test]
fn it_allocates_nothing_however_much_it_is_told() {
    let (mut l, mut r) = ([0.1f32; 512], [0.1f32; 512]);
    let song = SongPosition {
        frame: 0,
        playing: true,
        recording: false,
        sample: 0,
        beat: 0.0,
        tempo: 120.0,
        meter: (4, 4),
        bar: 0,
        bar_start: 0.0,
        looping: None,
    };
    let (pitch, channel) = (60, 0);
    let notes: Vec<NoteEvent> = (0..512)
        .map(|frame| match frame % 2 {
            0 => NoteEvent::On {
                frame,
                pitch,
                velocity: 0.5,
                channel,
            },
            _ => NoteEvent::Off {
                frame,
                pitch,
                channel,
            },
        })
        .collect();
    for id in [
        BuiltinId::PolySynth,
        BuiltinId::Compressor,
        BuiltinId::Vocoder,
    ] {
        for times in TIMES {
            let mut p = made(id, times);
            let ((), report) = count_allocs(|| {
                for _ in 0..40 {
                    p.set_sidechain(&[0.5; 512]);
                    p.set_song(&[song; 8]);
                    p.set_param(0, 0.5);
                    p.process(&mut l, &mut r, &notes);
                }
                p.all_notes_off();
            });
            assert_eq!(report.count, 0, "{id:?} at {times}");
        }
    }
}

#[test]
fn it_costs_little_by_itself() {
    let (mut l, mut r) = ([0.1f32; 512], [0.1f32; 512]);
    for times in TIMES {
        let mut p = made(BuiltinId::Gain, times);
        // The quickest of several, so that whatever else the machine does is not in it.
        let took = (0..60).map(|_| {
            let t = Instant::now();
            p.process(&mut l, &mut r, &[]);
            t.elapsed().as_secs_f64()
        });
        let share = took.fold(f64::MAX, f64::min) / (512.0 / 48_000.0);
        println!("{times} times: {:.2} % of a core", share * 100.0);
        assert!(share < 0.05, "{times} times: {share}");
    }
}
