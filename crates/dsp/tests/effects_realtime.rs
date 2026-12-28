//! **No effect allocates on the audio thread, or says anything but numbers**,
//! with every knob swept over its whole range while it plays, its side-chain
//! fed, the song's tempo changing under it and an editor watching.
//!
//! Its own binary, because it installs a counting global allocator.

use applause_dsp::effects::{saturator::Saturator, transient::Transient};
use applause_plugin::{BuiltinId, PluginKind, SongPosition};
use applause_rt::alloc::{count_allocs, CountingAllocator};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::system();

#[test]
fn every_effect_takes_everything_without_allocating_or_running_away() {
    for id in BuiltinId::ALL {
        if applause_dsp::make(id).kind() == PluginKind::Effect {
            takes_everything(id, &[]);
        }
    }
}

/// Whether they are clean is settled before the first block, and is off unless
/// it is asked for.
#[test]
fn a_clean_bend_and_a_clean_clip_take_everything_too() {
    takes_everything(BuiltinId::Saturator, &[(Saturator::CLEAN, 1.0)]);
    takes_everything(
        BuiltinId::Transient,
        &[(Transient::CLIP, 1.0), (Transient::CLEAN, 1.0)],
    );
}

/// `id` with `sets`, which stay as they are, while every other knob is swept.
fn takes_everything(id: BuiltinId, sets: &[(u32, f32)]) {
    let mut p = applause_dsp::make(id);
    for &(param, value) in sets {
        p.set_param(param, value);
    }
    p.prepare(48_000.0, 256);
    let infos = p.params();
    let watch = p.watch();
    let mut song = SongPosition {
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
    let tone = |k: usize| 0.7 * (k as f32 * 0.05).sin() + 0.2 * ((k * 7919) % 101) as f32 / 101.0;
    let key: Vec<f32> = (0..256).map(|k| tone(k * 3)).collect();
    let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
    let mut most = 0.0f32;
    let mut wrong = false;
    let ((), report) = count_allocs(|| {
        for block in 0..2_000usize {
            for (k, (l, r)) in l.iter_mut().zip(&mut r).enumerate() {
                (*l, *r) = match block % 400 < 300 {
                    true => (tone(block * 256 + k), tone(block * 256 + k + 40)),
                    false => (0.0, 0.0),
                };
            }
            if let Some(watch) = &watch {
                watch.look(block % 300 > 100, (block / 50) as u32 % 10);
            }
            // One knob somewhere new every block, each in its turn, by
            // steps that share nothing with how many there are.
            let info = &infos[block % infos.len()];
            let to = info.at((block * 37 % 101) as f32 / 100.0);
            match block / infos.len() % 2 {
                _ if sets.iter().any(|s| s.0 == info.id) => {}
                0 => p.turn(info.id, to),
                _ => p.set_param(info.id, to),
            }
            if p.follows_song() {
                song.tempo = 60.0 + (block / 100) as f64 * 11.0;
                song.sample += 256;
                song.beat += 256.0 * song.tempo / (60.0 * 48_000.0);
                p.set_song(&[song]);
            }
            if block % 7 < 3 {
                p.set_sidechain(&key);
            }
            p.process(&mut l, &mut r, &[]);
            for x in l.iter().chain(&r) {
                wrong |= !x.is_finite();
                most = most.max(x.abs());
            }
        }
    });
    assert_eq!(report.count, 0, "{id:?} allocated: {report}");
    assert!(!wrong, "{id:?} gave something that is not a number");
    assert!(most < 1e5, "{id:?} ran away to {most}");
}
