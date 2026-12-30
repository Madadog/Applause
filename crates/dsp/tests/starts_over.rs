//! **Started over, everything built in plays what it played the first time**,
//! to the bit.
//!
//! A bounce plays the processors that have been playing all along, and has only
//! [`Plugin::prepare`] to make them forget it. Whatever one of them keeps past
//! that (where an LFO is, a seed that has moved on, a level that was being
//! followed) is in the file, and the same song bounced twice is two files. The
//! engine says so where it does it (`Engine::settle`).
//!
//! So each is played, with each sound it comes with, then played something
//! else for a while that is no whole number of anything, started over, and
//! played the first thing again.

use applause_dsp_shared as _;

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use applause_dsp::{
    drums, modular, retro, shelf, soundfont, spectral, speech, strings, synth, winds,
};
use applause_plugin::{BuiltinId, NoteEvent, Plugin, PluginKind, SongPosition};

const RATE: f32 = 48_000.0;
const BLOCK: usize = 256;
/// Long enough for every slow LFO to have gone somewhere.
const LONG: usize = 48_000 / BLOCK;

struct Sound {
    id: BuiltinId,
    name: String,
    sets: Vec<(u32, f32)>,
    state: Option<Vec<u8>>,
}

fn sounds() -> Vec<Sound> {
    let mut all = Vec::new();
    for id in BuiltinId::ALL {
        let mut add = |name: &str, sets: Vec<(u32, f32)>, state: Option<Vec<u8>>| {
            all.push(Sound {
                id,
                name: name.to_string(),
                sets,
                state,
            })
        };
        add("as it starts", Vec::new(), None);
        for p in shelf::presets(id) {
            add(p.name, p.sets.clone(), p.state.clone());
        }
        match id {
            BuiltinId::PolySynth => {
                (synth::presets::all().iter()).for_each(|p| add(p.name, p.sets.clone(), None))
            }
            BuiltinId::Retro => {
                (retro::presets::SOUNDS.iter()).for_each(|s| add(s.name, s.params(), None))
            }
            BuiltinId::Strings => (strings::instruments::INSTRUMENTS.iter())
                .for_each(|i| add(i.name, i.params(), None)),
            BuiltinId::Winds => {
                (winds::instruments::INSTRUMENTS.iter()).for_each(|i| add(i.name, i.params(), None))
            }
            BuiltinId::Modular => {
                (modular::presets::all().iter()).for_each(|p| add(p.name, p.sets.clone(), None))
            }
            BuiltinId::Spectral => {
                (spectral::presets::PRESETS.iter()).for_each(|p| add(p.name, p.sets.clone(), None))
            }
            BuiltinId::Speech => {
                (speech::presets::SOUNDS.iter()).for_each(|s| add(s.name, s.params(), None))
            }
            BuiltinId::DrumMachine => {
                let infos = applause_dsp::make(id).params();
                let kits = infos.iter().find(|i| i.id == drums::param::KIT).unwrap();
                (kits.choices.iter())
                    .for_each(|(v, name)| add(name, vec![(drums::param::KIT, *v)], None))
            }
            _ => {}
        }
    }
    all
}

/// Until nothing is being worked out beside it, as a bounce waits.
fn wait(p: &dyn Plugin) {
    let Some(desk) = p.takes_state() else { return };
    let began = Instant::now();
    while desk.catching_up() || desk.waiting() > 0 {
        assert!(began.elapsed() < Duration::from_secs(60), "{}", p.name());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// `blocks` of it from the beginning of the song: a chord for an instrument, a
/// tone with hits in it for an effect, and notes for the few that hear some.
fn play(p: &mut dyn Plugin, blocks: usize, pitches: &[u8]) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(blocks * BLOCK);
    for block in 0..blocks {
        let at = block * BLOCK;
        let beat = at as f64 / f64::from(RATE) * 2.0;
        if p.follows_song() {
            p.set_song(&[SongPosition {
                frame: 0,
                playing: true,
                recording: false,
                sample: at as i64,
                beat,
                tempo: 120.0,
                meter: (4, 4),
                bar: (beat / 4.0) as i32,
                bar_start: (beat / 4.0).floor() * 4.0,
                looping: None,
            }]);
        }
        let mut notes = Vec::new();
        if p.kind() == PluginKind::Instrument || p.hears_notes() {
            for (k, &pitch) in pitches.iter().enumerate() {
                if block == 1 + 7 * k {
                    notes.push(NoteEvent::On {
                        frame: 3,
                        pitch,
                        velocity: 0.8,
                        channel: 0,
                    });
                }
                if block == LONG / 2 + 5 * k {
                    notes.push(NoteEvent::Off { frame: 9, pitch, channel: 0 });
                }
            }
        }
        let tone = |k: usize| {
            let hit = (-((k % 12_000) as f32) / 900.0).exp();
            0.3 * (k as f32 * 0.021).sin() + 0.3 * hit * (k as f32 * 0.37).sin()
        };
        let (mut l, mut r) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        if p.kind() == PluginKind::Effect {
            for k in 0..BLOCK {
                (l[k], r[k]) = (tone(at + k), tone(at + k + 50));
            }
            let key: [f32; BLOCK] = std::array::from_fn(|k| tone(at + k + 777));
            p.set_sidechain(&key);
        }
        p.process(&mut l, &mut r, &notes);
        wait(p);
        out.extend(l.iter().zip(&r).map(|(l, r)| [*l, *r]));
    }
    out
}

/// What of it is not the same the second time, if anything.
fn differs(sound: &Sound) -> Option<String> {
    let mut p = applause_dsp::make(sound.id);
    let said = again(&mut *p, sound)?;
    Some(format!(
        "{}, {}: {said}",
        sound.id.display_name(),
        sound.name
    ))
}

fn again(p: &mut dyn Plugin, sound: &Sound) -> Option<String> {
    for &(id, value) in &sound.sets {
        p.set_param(id, value);
    }
    if let Some(desk) = p.takes_state() {
        desk.put_state(sound.state.as_deref());
    }
    p.prepare(RATE, BLOCK);
    wait(p);
    let first = play(p, LONG, &[50, 57, 65]);
    play(p, 61, &[43, 71]);
    p.all_notes_off();
    p.prepare(RATE, BLOCK);
    wait(p);
    let again = play(p, LONG, &[50, 57, 65]);

    let same = |a: &[f32; 2], b: &[f32; 2]| a.map(f32::to_bits) == b.map(f32::to_bits);
    let from = first.iter().zip(&again).position(|(a, b)| !same(a, b))?;
    let most = (first.iter().zip(&again))
        .map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs()))
        .fold(0.0f32, f32::max);
    Some(format!("from sample {from}, by as much as {most:.1e}"))
}

#[test]
fn started_over_everything_plays_what_it_played_the_first_time() {
    let all = sounds();
    let (next, wrong) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
            s.spawn(|| {
                while let Some(sound) = all.get(next.fetch_add(1, Relaxed)) {
                    wrong.lock().unwrap().extend(differs(sound));
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort();
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        all.len(),
        wrong.join("\n")
    );
}

#[test]
fn and_so_does_a_soundfont() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bank.sf2");
    soundfont::testing::basic(&path).unwrap();
    let mut p = soundfont::SoundFontPlayer::new(soundfont::load(&path).unwrap());
    let as_it_starts = Sound {
        id: BuiltinId::Gain,
        name: String::new(),
        sets: Vec::new(),
        state: None,
    };
    assert_eq!(again(&mut p, &as_it_starts), None);
}
